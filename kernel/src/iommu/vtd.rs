// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Intel VT-d without the hardware: the ACPI DMAR table, and the tables in
//! memory that say which addresses a device reaches. Written from the
//! "Intel Virtualization Technology for Directed I/O" specification
//! (chapters 3, 8, 9 and 10), legacy mode with second-level tables only.
extern crate alloc;
use alloc::vec::Vec;

pub type Check<T = ()> = Result<T, &'static str>;
pub const PAGE: u64 = 4096;

/// A PCI function: bus, device, function.
pub type Bdf = (u8, u8, u8);

#[derive(Clone, Debug, PartialEq)]
pub struct Scope {
    pub kind: u8,
    pub bus: u8,
    pub path: Vec<(u8, u8)>,
}

/// One remapping unit (DRHD): the devices it lists, or all the others.
#[derive(Clone, Debug, PartialEq)]
pub struct Unit {
    pub base: u64,
    pub rest: bool,
    pub scopes: Vec<Scope>,
}

/// Memory the firmware keeps for a device (RMRR), end not included. A
/// built-in card shows its picture from here.
#[derive(Clone, Debug, PartialEq)]
pub struct Reserved {
    pub base: u64,
    pub end: u64,
    pub scopes: Vec<Scope>,
}

#[derive(Default, Debug)]
pub struct Table {
    pub units: Vec<Unit>,
    pub reserved: Vec<Reserved>,
}

fn u16_at(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}
fn u64_at(b: &[u8], i: usize) -> u64 {
    u64::from_le_bytes(b[i..i + 8].try_into().unwrap())
}

fn scopes(mut b: &[u8]) -> Check<Vec<Scope>> {
    let mut out = Vec::new();
    while !b.is_empty() {
        let len = usize::from(*b.get(1).ok_or("bad DMAR scope")?);
        if len < 8 || len > b.len() || len % 2 != 0 {
            return Err("bad DMAR scope");
        }
        out.push(Scope {
            kind: b[0],
            bus: b[5],
            path: b[6..len].chunks(2).map(|p| (p[0], p[1])).collect(),
        });
        b = &b[len..];
    }
    Ok(out)
}

/// Read a whole checksummed DMAR table. Other PCI segments are left out.
pub fn parse(table: &[u8]) -> Check<Table> {
    let mut rest = table.get(48..).ok_or("short DMAR table")?;
    let mut out = Table::default();
    while !rest.is_empty() {
        if rest.len() < 4 {
            return Err("bad DMAR record");
        }
        let (kind, len) = (u16_at(rest, 0), usize::from(u16_at(rest, 2)));
        if len < 4 || len > rest.len() {
            return Err("bad DMAR record");
        }
        let (r, tail) = rest.split_at(len);
        rest = tail;
        match kind {
            0 if len >= 16 => {
                let base = u64_at(r, 8);
                if base == 0 || !base.is_multiple_of(PAGE) {
                    return Err("bad DMAR unit address");
                }
                if u16_at(r, 6) == 0 {
                    out.units.push(Unit {
                        base,
                        rest: r[4] & 1 != 0,
                        scopes: scopes(&r[16..])?,
                    });
                }
            }
            1 if len >= 24 => {
                let (base, last) = (u64_at(r, 8), u64_at(r, 16));
                let end = last.checked_add(1).ok_or("bad DMAR reserved range")?;
                if base >= end || base % PAGE != 0 || end % PAGE != 0 {
                    return Err("bad DMAR reserved range");
                }
                if u16_at(r, 6) == 0 {
                    out.reserved.push(Reserved {
                        base,
                        end,
                        scopes: scopes(&r[24..])?,
                    });
                }
            }
            0 | 1 => return Err("bad DMAR record"),
            _ => {}
        }
    }
    Ok(out)
}

/// Does `scope` name `card`? `buses` gives a bridge's secondary and
/// subordinate bus numbers.
fn names(scope: &Scope, card: Bdf, buses: &dyn Fn(Bdf) -> Option<(u8, u8)>) -> bool {
    let Some((&last, bridges)) = scope.path.split_last() else {
        return false;
    };
    let mut bus = scope.bus;
    for &(dev, func) in bridges {
        match buses((bus, dev, func)) {
            Some((below, _)) => bus = below,
            None => return false,
        }
    }
    let at = (bus, last.0, last.1);
    match scope.kind {
        1 => at == card,
        2 => at == card || buses(at).is_some_and(|(a, b)| (a..=b).contains(&card.0)),
        _ => false,
    }
}

/// How the card is reached: its unit, whether it is the only device there,
/// and the memory the firmware keeps for it.
#[derive(Debug, PartialEq)]
pub struct Place {
    pub base: u64,
    pub alone: bool,
    pub reserved: Vec<(u64, u64)>,
}

pub fn place(t: &Table, card: Bdf, buses: &dyn Fn(Bdf) -> Option<(u8, u8)>) -> Check<Place> {
    let named = |s: &[Scope]| s.iter().any(|s| names(s, card, buses));
    let unit = t
        .units
        .iter()
        .find(|u| named(&u.scopes))
        .or_else(|| t.units.iter().find(|u| u.rest))
        .ok_or("no unit covers the card")?;
    if t.units.iter().filter(|u| u.base == unit.base).count() != 1 {
        return Err("two units share an address");
    }
    Ok(Place {
        base: unit.base,
        alone: !unit.rest && unit.scopes.len() == 1 && unit.scopes[0].kind == 1,
        reserved: t
            .reserved
            .iter()
            .filter(|r| named(&r.scopes))
            .map(|r| (r.base, r.end))
            .collect(),
    })
}

// ---- The unit's registers that say what it can do ----

/// CAP and ECAP.
#[derive(Clone, Copy, Debug)]
pub struct Caps(pub u64, pub u64);

impl Caps {
    /// Domain ids wanted: 1 (the card) and 2 (the others).
    pub fn usable(self) -> Check {
        if self.0 == u64::MAX || self.0 == 0 {
            return Err("the unit does not answer");
        }
        if self.levels().is_none() {
            return Err("no 3- or 4-level tables");
        }
        Ok(())
    }
    /// Table levels: 3 (39 address bits) where possible, else 4.
    pub fn levels(self) -> Option<u32> {
        match (self.0 >> 8) & 0x1f {
            s if s & 2 != 0 => Some(3),
            s if s & 4 != 0 => Some(4),
            _ => None,
        }
    }
    /// The widest address-width code, for devices that pass through.
    fn widest(self) -> u64 {
        let s = (self.0 >> 8) & 0x1f;
        63 - u64::from(s.max(1).leading_zeros())
    }
    pub fn write_buffer(self) -> bool {
        self.0 & (1 << 4) != 0
    }
    pub fn drains(self) -> u64 {
        // IOTLB_REG DR and DW, where the unit has them (CAP DRD, DWD).
        ((self.0 >> 55) & 1) << 49 | ((self.0 >> 54) & 1) << 48
    }
    pub fn fault_records(self) -> (u64, u64) {
        (((self.0 >> 24) & 0x3ff) * 16, ((self.0 >> 40) & 0xff) + 1)
    }
    pub fn iotlb(self) -> u64 {
        ((self.1 >> 8) & 0x3ff) * 16 + 8
    }
    pub fn passes_through(self) -> bool {
        self.1 & (1 << 6) != 0
    }
}

// ---- The tables ----

/// Zeroed 4 KiB frames by physical address, read by the unit: a write must
/// reach memory before the unit is told.
pub trait Frames {
    fn alloc(&mut self) -> Option<u64>;
    fn get(&self, frame: u64, index: usize) -> u64;
    fn set(&mut self, frame: u64, index: usize, value: u64);
}

const READ_WRITE: u64 = 3;
const ADDRESS: u64 = 0x000f_ffff_ffff_f000;

/// The addresses one device sees.
pub struct Space {
    pub top: u64,
    levels: u32,
}

impl Space {
    pub fn new(f: &mut impl Frames, levels: u32) -> Option<Self> {
        Some(Self {
            top: f.alloc()?,
            levels,
        })
    }

    fn slot(&self, f: &mut impl Frames, at: u64, make: bool) -> Check<(u64, usize)> {
        if !at.is_multiple_of(PAGE) || at >> (12 + 9 * self.levels) != 0 {
            return Err("device address out of range");
        }
        let mut table = self.top;
        for level in (1..self.levels).rev() {
            let i = (at >> (12 + 9 * level)) as usize & 511;
            let e = f.get(table, i);
            table = if e & READ_WRITE != 0 {
                e & ADDRESS
            } else if make {
                let t = f.alloc().ok_or("no memory for tables")?;
                f.set(table, i, t | READ_WRITE);
                t
            } else {
                return Err("not mapped");
            };
        }
        Ok((table, (at >> 12) as usize & 511))
    }

    /// Let the device reach `frame` at `at`. Never replaces a mapping.
    pub fn map(&mut self, f: &mut impl Frames, at: u64, frame: u64) -> Check {
        if frame & !ADDRESS != 0 {
            return Err("bad frame");
        }
        let (table, i) = self.slot(f, at, true)?;
        if f.get(table, i) != 0 {
            return Err("already mapped");
        }
        f.set(table, i, frame | READ_WRITE);
        Ok(())
    }

    /// The page is out of reach once the unit has been told to forget it.
    pub fn unmap(&mut self, f: &mut impl Frames, at: u64) {
        if let Ok((table, i)) = self.slot(f, at, false) {
            f.set(table, i, 0);
        }
    }
}

const OWN: u64 = 1 << 8;
const OTHERS: u64 = 2 << 8;

/// Root and context tables: `card` sees only `space`. Every other device
/// goes through unchanged, or is not listed when the card is alone.
pub fn root(f: &mut impl Frames, caps: Caps, card: Bdf, alone: bool, space: &Space) -> Check<u64> {
    if !alone && !caps.passes_through() {
        return Err("the unit cannot let other devices through");
    }
    const NONE: &str = "no memory for tables";
    let root = f.alloc().ok_or(NONE)?;
    let own = f.alloc().ok_or(NONE)?;
    let devfn = usize::from(card.1) << 3 | usize::from(card.2);
    if !alone {
        let through = f.alloc().ok_or(NONE)?;
        for i in 0..256 {
            for table in [through, own] {
                if table == own && i == devfn {
                    continue;
                }
                f.set(table, i * 2 + 1, OTHERS | caps.widest());
                f.set(table, i * 2, 2 << 2 | 1); // pass-through, present
            }
            f.set(root, i * 2, through | 1);
        }
    }
    f.set(own, devfn * 2 + 1, OWN | u64::from(space.levels - 2));
    f.set(own, devfn * 2, space.top | 1);
    f.set(root, usize::from(card.0) * 2, own | 1);
    Ok(root)
}

/// The first free stretch of `bytes` for a device's memory, between the
/// ranges in `used`. Below 4 GiB for cards with 32-bit addresses, and away
/// from page 0 and the interrupt addresses at 0xFEExxxxx.
pub fn find_room(used: &[(u64, u64)], bytes: u64) -> Option<u64> {
    const LOW: u64 = 1 << 20;
    const HIGH: u64 = 0xfe00_0000;
    if bytes == 0 || !bytes.is_multiple_of(PAGE) {
        return None;
    }
    let mut at = LOW;
    loop {
        let end = at.checked_add(bytes).filter(|&e| e <= HIGH)?;
        // One page stays free on each side: a run past the end is stopped.
        match used
            .iter()
            .filter(|&&(a, b)| at < b + PAGE && a < end + PAGE)
            .map(|&(_, b)| b + PAGE)
            .max()
        {
            Some(next) => at = next,
            None => return Some(at),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct Fake {
        frames: BTreeMap<u64, [u64; 512]>,
        next: u64,
        limit: usize,
    }
    impl Frames for Fake {
        fn alloc(&mut self) -> Option<u64> {
            if self.limit != 0 && self.frames.len() >= self.limit {
                return None;
            }
            self.next += PAGE;
            self.frames.insert(self.next, [0; 512]);
            Some(self.next)
        }
        fn get(&self, f: u64, i: usize) -> u64 {
            self.frames[&f][i]
        }
        fn set(&mut self, f: u64, i: usize, v: u64) {
            self.frames.get_mut(&f).unwrap()[i] = v;
        }
    }

    /// What the unit does with an address, from the root table down.
    fn walk(f: &Fake, root: u64, (bus, dev, func): Bdf, at: u64) -> Option<u64> {
        let r = f.get(root, usize::from(bus) * 2);
        if r & 1 == 0 {
            return None;
        }
        let i = usize::from(dev) << 3 | usize::from(func);
        let c = f.get(r & ADDRESS, i * 2);
        if c & 1 == 0 {
            return None;
        }
        if (c >> 2) & 3 == 2 {
            return Some(at);
        }
        let levels = (f.get(r & ADDRESS, i * 2 + 1) & 7) + 2;
        let mut e = c & ADDRESS | 3;
        for l in (0..levels).rev() {
            e = f.get(e & ADDRESS, (at >> (12 + 9 * l)) as usize & 511);
            if e & 3 != 3 {
                return None;
            }
        }
        Some(e & ADDRESS | at & 4095)
    }

    fn scope(kind: u8, bus: u8, path: &[(u8, u8)]) -> Vec<u8> {
        let mut b = vec![kind, 6 + 2 * path.len() as u8, 0, 0, 0, bus];
        path.iter().for_each(|p| b.extend([p.0, p.1]));
        b
    }
    fn unit(base: u64, flags: u8, s: &[u8]) -> Vec<u8> {
        let mut b = vec![0, 0, 16 + s.len() as u8, 0, flags, 0, 0, 0];
        b.extend(base.to_le_bytes());
        b.extend(s);
        b
    }
    fn kept(base: u64, last: u64, s: &[u8]) -> Vec<u8> {
        let mut b = vec![1, 0, 24 + s.len() as u8, 0, 0, 0, 0, 0];
        b.extend(base.to_le_bytes());
        b.extend(last.to_le_bytes());
        b.extend(s);
        b
    }
    /// The usual layout of an Intel laptop: the built-in card has a unit
    /// of its own, everything else shares the second.
    fn laptop() -> Vec<u8> {
        let mut t = vec![0; 48];
        t.extend(unit(0xfed9_0000, 0, &scope(1, 0, &[(2, 0)])));
        t.extend(unit(0xfed9_1000, 1, &scope(3, 240, &[(31, 0)])));
        t.extend(kept(0xda00_0000, 0xda0f_ffff, &scope(1, 0, &[(29, 0)])));
        t.extend(kept(0xdb80_0000, 0xdf9f_ffff, &scope(1, 0, &[(2, 0)])));
        t
    }
    fn bridges(at: Bdf) -> Option<(u8, u8)> {
        (at == (0, 1, 0)).then_some((1, 2))
    }

    #[test]
    fn built_in_card_is_alone_and_keeps_its_memory() {
        let t = parse(&laptop()).unwrap();
        assert_eq!(
            place(&t, (0, 2, 0), &bridges),
            Ok(Place {
                base: 0xfed9_0000,
                alone: true,
                reserved: vec![(0xdb80_0000, 0xdfa0_0000)],
            })
        );
        // A card in a slot shares the other unit.
        let p = place(&t, (1, 0, 0), &bridges).unwrap();
        assert_eq!((p.base, p.alone, p.reserved.len()), (0xfed9_1000, false, 0));
    }

    #[test]
    fn scopes_follow_bridges() {
        let mut t = vec![0; 48];
        t.extend(unit(0x1000, 0, &scope(2, 0, &[(1, 0)])));
        t.extend(unit(0x2000, 0, &scope(1, 0, &[(1, 0), (3, 1)])));
        let t = parse(&t).unwrap();
        let of = |c| place(&t, c, &bridges).map(|p| (p.base, p.alone));
        assert_eq!(of((2, 5, 0)), Ok((0x1000, false)));
        assert_eq!(of((0, 1, 0)), Ok((0x1000, false)));
        assert!(of((3, 0, 0)).is_err());
        let only = Table {
            units: t.units[1..].to_vec(),
            reserved: vec![],
        };
        assert!(place(&only, (1, 3, 1), &bridges).unwrap().alone);
        assert!(place(&only, (1, 3, 1), &|_| None).is_err());
    }

    #[test]
    fn damaged_tables_are_refused() {
        let good = laptop();
        for cut in 49..good.len() {
            // Cutting at a record's end leaves a shorter valid table.
            if ![72, 96, 128].contains(&cut) {
                assert!(parse(&good[..cut]).is_err(), "{cut}");
            }
        }
        for (i, v) in [(50, 3), (65, 0), (65, 200), (56, 1), (104, 1)] {
            let mut bad = good.clone();
            bad[i] = v;
            assert!(parse(&bad).is_err(), "{i}");
        }
        assert!(parse(&good[..40]).is_err());
        assert!(place(&parse(&good[..48]).unwrap(), (0, 2, 0), &bridges).is_err());
    }

    // Typical values: a built-in card's own unit (39 bits, no pass-through)
    // and a shared unit with pass-through.
    const CARD: Caps = Caps(0x00c0_0000_20e6_0262, 0xf0101a);
    const SHARED: Caps = Caps(0x00d2_0080_6f_0646, 0xf0_f05a);

    #[test]
    fn reads_the_capabilities() {
        assert_eq!(CARD.levels(), Some(3));
        assert_eq!(CARD.widest(), 1);
        assert_eq!(CARD.drains(), 3 << 48);
        assert_eq!(CARD.fault_records(), (0x200, 1));
        assert_eq!(CARD.iotlb(), 0x108);
        assert!(!CARD.passes_through() && !CARD.write_buffer());
        assert!(SHARED.passes_through());
        assert!(Caps(u64::MAX, 0).usable().is_err());
        assert!(Caps(1, 0).usable().is_err());
    }

    #[test]
    fn card_reaches_its_pages_and_nothing_else() {
        for (caps, alone) in [(CARD, true), (SHARED, false)] {
            let mut f = Fake::default();
            let mut s = Space::new(&mut f, caps.levels().unwrap()).unwrap();
            s.map(&mut f, 0x10_0000, 0x7_1234_5000).unwrap();
            s.map(&mut f, 0xdb80_0000, 0xdb80_0000).unwrap();
            assert!(s.map(&mut f, 0x10_0000, 0x9000).is_err());
            assert!(s.map(&mut f, 0x10_0001, 0x9000).is_err());
            assert!(s.map(&mut f, 1 << 39, 0x9000).is_err());
            assert!(s.map(&mut f, 0x20_0000, 0x9001).is_err());
            let card = (0, 2, 0);
            let r = root(&mut f, caps, card, alone, &s).unwrap();
            assert_eq!(walk(&f, r, card, 0x10_0abc), Some(0x7_1234_5abc));
            assert_eq!(walk(&f, r, card, 0xdb80_0010), Some(0xdb80_0010));
            for at in [0, 0x10_1000, 0x9000, 0x7_1234_5000] {
                assert_eq!(walk(&f, r, card, at), None);
            }
            // The disk, the network: as before, or not under this unit.
            for other in [(0, 31, 2), (5, 0, 0), (0, 2, 1), (255, 31, 7)] {
                assert_eq!(walk(&f, r, other, 0x9000), (!alone).then_some(0x9000));
            }
            s.unmap(&mut f, 0x10_0000);
            s.unmap(&mut f, 0x7000_0000);
            assert_eq!(walk(&f, r, card, 0x10_0000), None);
            s.map(&mut f, 0x10_0000, 0xa000).unwrap();
            assert_eq!(walk(&f, r, card, 0x10_0000), Some(0xa000));
        }
    }

    #[test]
    fn refuses_what_it_cannot_protect() {
        let mut f = Fake::default();
        let s = Space::new(&mut f, 3).unwrap();
        assert!(root(&mut f, CARD, (0, 2, 0), false, &s).is_err());
        f.limit = f.frames.len() + 1;
        assert!(root(&mut f, CARD, (0, 2, 0), true, &s).is_err());
        let mut s = Space {
            top: s.top,
            levels: 3,
        };
        f.limit = f.frames.len();
        assert_eq!(s.map(&mut f, 0x1000, 0x1000), Err("no memory for tables"));
    }

    #[test]
    fn room_between_the_used_ranges() {
        assert_eq!(find_room(&[], 4096), Some(1 << 20));
        let used = [(1 << 20, (1 << 20) + 8192), (0xdb80_0000, 0xdfa0_0000)];
        assert_eq!(find_room(&used, 4096), Some((1 << 20) + 12288));
        // Too large for the space before the card's own memory.
        assert_eq!(find_room(&used, 0xdb80_0000), None);
        let big = 0xdb80_0000 - (1 << 20) - 12288 - 4096;
        assert_eq!(find_room(&used, big), Some((1 << 20) + 12288));
        assert_eq!(find_room(&used, big + 4096), None);
        assert_eq!(
            find_room(&[(1 << 20, 0xdb80_0000)], 4096),
            Some(0xdb80_1000)
        );
        for bad in [0, 1, u64::MAX & !4095] {
            assert_eq!(find_room(&[], bad), None);
        }
    }
}
