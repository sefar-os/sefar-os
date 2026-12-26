// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The firmware's memory map, turned into the kernel's.

use alloc::vec::Vec;
use boot_info::{MemmapEntry, memtype};

/// The kernel's kind for a type of UEFI memory, once boot services ended.
/// The loader's own memory (types 1 and 2) holds the page tables, the stack
/// and the boot information. Boot services memory (3 and 4) is free by the
/// specification, but some firmwares go on using it from their runtime
/// services; Limine, which this system ran on first, keeps it back too.
fn kind(efi_type: u32) -> u64 {
    match efi_type {
        1..=4 => memtype::BOOTLOADER_RECLAIMABLE,
        7 => memtype::USABLE,
        8 => memtype::BAD,
        9 => memtype::ACPI_RECLAIMABLE,
        10 => memtype::ACPI_NVS,
        // Reserved, runtime services, device memory and types newer than
        // this program.
        _ => memtype::RESERVED,
    }
}

/// Is this type of UEFI memory RAM that the direct map holds?
pub fn mapped(efi_type: u32) -> bool {
    !matches!(kind(efi_type), memtype::RESERVED | memtype::BAD)
}

/// One firmware descriptor: type, first address, pages.
pub type Descriptor = (u32, u64, u64);

/// Fill `out` with the map of `firmware`, then lay the regions of `ours`
/// (base, length, kind) over it. Returns false if `out` is too small: it
/// never allocates, since boot services are gone by then.
pub fn build(
    out: &mut Vec<MemmapEntry>,
    firmware: impl Iterator<Item = Descriptor> + Clone,
    ours: &[MemmapEntry],
) -> bool {
    out.clear();
    // Usable memory first: where a firmware's descriptors overlap, the
    // other one wins.
    let entry = |(t, base, pages): Descriptor| MemmapEntry {
        base,
        length: pages.saturating_mul(4096).min(u64::MAX - base),
        kind: kind(t),
    };
    let all = firmware.map(entry);
    let usable = |e: &MemmapEntry| e.kind == memtype::USABLE;
    let ok = all.clone().filter(usable).all(|e| paint(out, e))
        && all.filter(|e| !usable(e)).all(|e| paint(out, e))
        && ours.iter().all(|e| paint(out, *e));
    out.dedup_by(|next, prev| {
        let joins = prev.kind == next.kind && prev.base + prev.length == next.base;
        if joins {
            prev.length += next.length;
        }
        joins
    });
    ok
}

/// Give `new`'s range its kind, cutting what was there.
fn paint(map: &mut Vec<MemmapEntry>, new: MemmapEntry) -> bool {
    if new.length == 0 {
        return true;
    }
    if map.capacity() - map.len() < 2 {
        return false;
    }
    let end = new.base + new.length;
    let mut i = 0;
    while i < map.len() && map[i].base < end {
        let old = map[i];
        let old_end = old.base + old.length;
        if old_end <= new.base {
            i += 1;
            continue;
        }
        let right = MemmapEntry {
            base: end,
            length: old_end.saturating_sub(end),
            kind: old.kind,
        };
        if old.base < new.base {
            map[i].length = new.base - old.base;
            i += 1;
            if right.length > 0 {
                map.insert(i, right);
            }
        } else if right.length > 0 {
            map[i] = right;
            break;
        } else {
            map.remove(i);
        }
    }
    let at = map.partition_point(|e| e.base < new.base);
    map.insert(at, new);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use memtype::*;
    use std::vec;

    fn e(base: u64, length: u64, kind: u64) -> MemmapEntry {
        MemmapEntry { base, length, kind }
    }

    #[test]
    fn types_and_joining() {
        let mut out = Vec::with_capacity(16);
        // Out of order, as some firmwares give it.
        let fw = [
            (7, 0x4000, 1),
            (7, 0, 2),
            (7, 0x2000, 1),
            (6, 0x3000, 1),
            (2, 0x5000, 1),
            (4, 0x6000, 1),
        ];
        assert!(build(&mut out, fw.into_iter(), &[]));
        assert_eq!(
            out,
            [
                e(0, 0x3000, USABLE),
                e(0x3000, 0x1000, RESERVED),
                e(0x4000, 0x1000, USABLE),
                e(0x5000, 0x2000, BOOTLOADER_RECLAIMABLE)
            ]
        );
    }

    #[test]
    fn against_a_page_by_page_model() {
        // Small random maps, compared with painting page by page.
        let mut seed = 1u64;
        let mut next = |n: u64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        for _ in 0..3000 {
            let fw: Vec<Descriptor> = (0..next(8))
                .map(|_| (next(15) as u32, next(40) * 4096, next(9)))
                .collect();
            let ours: Vec<_> = (0..next(4))
                .map(|_| e(next(40) * 4096, next(9) * 4096, 6 + next(2)))
                .collect();
            let mut out = Vec::with_capacity(64);
            assert!(build(&mut out, fw.iter().copied(), &ours));
            let mut model = [None; 64];
            let mut set = |base: u64, length: u64, k: u64| {
                for p in base / 4096..(base + length) / 4096 {
                    model[p as usize] = Some(k);
                }
            };
            for pass in [true, false] {
                for d in fw.iter().filter(|d| (kind(d.0) == USABLE) == pass) {
                    set(d.1, d.2 * 4096, kind(d.0));
                }
            }
            for o in &ours {
                set(o.base, o.length, o.kind);
            }
            let mut got = [None; 64];
            let mut last = 0;
            for r in &out {
                assert!(r.base >= last && r.length > 0, "sorted, no overlap");
                last = r.base + r.length;
                for p in r.base / 4096..last / 4096 {
                    got[p as usize] = Some(r.kind);
                }
            }
            assert_eq!(got, model);
        }
    }

    #[test]
    fn never_allocates() {
        let mut out = Vec::with_capacity(4);
        let fw = vec![
            (7, 0, 1),
            (6, 0x2000, 1),
            (7, 0x4000, 1),
            (6, 0x6000, 1),
            (7, 0x8000, 1),
        ];
        assert!(!build(&mut out, fw.into_iter(), &[]));
        assert_eq!(out.capacity(), 4);
    }
}
