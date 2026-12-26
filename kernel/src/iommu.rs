// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! A device reaches only the memory it was given (Intel VT-d).
//!
//! A display driver is a program outside the kernel, and its card reads and
//! writes memory by itself. Before the kernel gives such a driver memory
//! for its card, the card goes behind its remapping unit with a table of
//! its own: the memory the firmware keeps for it (its picture), the pages
//! the driver was given, nothing else. All other devices keep working as
//! before. No unit, or one that cannot do this: no memory, and the driver
//! shows the picture without an engine (docs/gpu-generic-plan.md).
//!
//! Nothing here knows what kind of card it is.

mod vtd;

use crate::memory::{PAGE_SIZE, phys_to_virt, pmm, vmm};
use crate::pci::{self, Device};
use crate::shm::Shm;
use crate::sync::Mutex;
use alloc::{format, string::String, sync::Arc, vec::Vec};
use vtd::{Caps, Check, Frames, Space};

// Registers of a unit.
const VERSION: u64 = 0x00;
const CAP: u64 = 0x08;
const ECAP: u64 = 0x10;
const COMMAND: u64 = 0x18;
const STATUS: u64 = 0x1c;
const ROOT: u64 = 0x20;
const CONTEXT: u64 = 0x28;
const FAULTS: u64 = 0x34;
const PROTECTED: u64 = 0x64;
// Bits of COMMAND and STATUS.
const TRANSLATE: u32 = 1 << 31;
const SET_ROOT: u32 = 1 << 30;
const FLUSH_BUFFER: u32 = 1 << 27;
const QUEUED: u32 = 1 << 26;
const REMAP_INTERRUPTS: u32 = 1 << 25;
/// STATUS bits that are one-time commands and must not be sent again.
const LASTING: u32 = !(SET_ROOT | 1 << 29 | FLUSH_BUFFER | 1 << 24);

struct Tables;
impl Frames for Tables {
    fn alloc(&mut self) -> Option<u64> {
        let f = pmm::alloc_zeroed()?;
        for i in (0..512).step_by(8) {
            flush(f, i);
        }
        Some(f)
    }
    fn get(&self, frame: u64, index: usize) -> u64 {
        assert!(index < 512);
        // SAFETY: a whole frame of ours, reached through the HHDM.
        unsafe {
            (phys_to_virt(frame) as *const u64)
                .add(index)
                .read_volatile()
        }
    }
    fn set(&mut self, frame: u64, index: usize, value: u64) {
        assert!(index < 512);
        // SAFETY: as above.
        unsafe {
            (phys_to_virt(frame) as *mut u64)
                .add(index)
                .write_volatile(value)
        };
        flush(frame, index);
    }
}

/// Some units read their tables from memory past the CPU's caches.
fn flush(frame: u64, index: usize) {
    // SAFETY: CLFLUSH and MFENCE on a mapped address; every x86_64 CPU.
    unsafe {
        core::arch::x86_64::_mm_clflush((phys_to_virt(frame) as *const u64).add(index).cast());
        core::arch::x86_64::_mm_mfence();
    }
}

struct Unit {
    regs: u64,
    caps: Caps,
}

impl Unit {
    fn r32(&self, r: u64) -> u32 {
        // SAFETY: a register inside the mapped unit (see `open`).
        unsafe { ((self.regs + r) as *const u32).read_volatile() }
    }
    fn w32(&self, r: u64, v: u32) {
        // SAFETY: as above.
        unsafe { ((self.regs + r) as *mut u32).write_volatile(v) }
    }
    fn r64(&self, r: u64) -> u64 {
        // SAFETY: as above.
        unsafe { ((self.regs + r) as *const u64).read_volatile() }
    }
    fn w64(&self, r: u64, v: u64) {
        // SAFETY: as above.
        unsafe { ((self.regs + r) as *mut u64).write_volatile(v) }
    }

    fn until(&self, done: impl Fn() -> bool) -> Check {
        let end = crate::time::now_us() + 100_000;
        while !done() {
            if crate::time::now_us() > end {
                return Err("the unit did not finish in time");
            }
            core::hint::spin_loop();
        }
        Ok(())
    }

    fn command(&self, bit: u32, on: bool) -> Check {
        let lasting = self.r32(STATUS) & LASTING;
        let v = if on { lasting | bit } else { lasting & !bit };
        self.w32(COMMAND, v);
        // The buffer flush clears its bit when done, the others set theirs.
        let want = if on && bit != FLUSH_BUFFER { bit } else { 0 };
        self.until(|| self.r32(STATUS) & bit == want)
    }

    /// Forget everything read from the tables, after the accesses that
    /// used it have ended.
    fn forget(&self) -> Check {
        if self.caps.write_buffer() {
            self.command(FLUSH_BUFFER, true)?;
        }
        self.w64(CONTEXT, 1 << 63 | 1 << 61);
        self.until(|| self.r64(CONTEXT) >> 63 == 0)?;
        let iotlb = self.caps.iotlb();
        self.w64(iotlb, 1 << 63 | 1 << 60 | self.caps.drains());
        self.until(|| self.r64(iotlb) >> 63 == 0)
    }
}

/// Device memory: where the device sees it and the pages, kept until the
/// device can no longer reach them.
struct Given {
    at: u64,
    pages: Arc<Shm>,
    kind: Kind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The driver's own.
    Own,
    /// Goes with the picture it belongs to (`take_banks`).
    Bank,
    /// Shared with a program (gfx/apps.rs).
    Program,
}

struct Active {
    dev: Device,
    base: u64,
    alone: bool,
    unit: Unit,
    space: Space,
    reserved: Vec<(u64, u64)>,
    given: Vec<Given>,
    faults: u64,
    last_fault: Option<(u16, u64, u8)>,
    /// The unit stopped answering: nothing is given or taken back again.
    broken: bool,
}

static ACTIVE: Mutex<Option<Active>> = Mutex::new(None);

fn same(a: &Device, b: &Device) -> bool {
    (a.bus, a.dev, a.func) == (b.bus, b.dev, b.func)
}

/// The ranges the firmware keeps for `dev`, which it will still reach once
/// `open` has put it behind its unit. Changes nothing: a card that shows a
/// picture from anywhere else must not be opened, or the screen goes dark.
pub fn look(dev: &Device) -> Check<Vec<(u64, u64)>> {
    match ACTIVE.lock().as_ref() {
        Some(a) if !same(&a.dev, dev) => Err("another card has the unit"),
        Some(a) if a.broken => Err("the unit stopped answering"),
        Some(a) => Ok(a.reserved.clone()),
        None => survey(dev).map(|(_, place)| place.reserved),
    }
}

/// Put `dev` behind its unit (once per boot) and let it use memory.
pub fn open(dev: &Device) -> Check {
    let mut active = ACTIVE.lock();
    if active.is_none() {
        let a = start(dev)?;
        crate::kprintln!("[iommu] {}", describe(&a));
        *active = Some(a);
    }
    match active.as_ref() {
        Some(a) if !same(&a.dev, dev) => Err("another card has the unit"),
        Some(a) if a.broken => Err("the unit stopped answering"),
        Some(_) => {
            pci::enable_mmio(dev);
            Ok(())
        }
        None => Err("no unit"),
    }
}

/// Find the unit of `dev` and check that it can be used. Only reads.
fn survey(dev: &Device) -> Check<(Unit, vtd::Place)> {
    let table = crate::acpi::dmar()?.ok_or("this computer reports no VT-d")?;
    // Behind an old PCI bridge the card's requests carry the bridge's name.
    if dev.bus != 0 && pci::find_capability(dev, 0x10).is_none() {
        return Err("not a PCI Express card");
    }
    let card = (dev.bus, dev.dev, dev.func);
    let place = vtd::place(&vtd::parse(table)?, card, &|(b, d, f)| {
        pci::bridge_buses(b, d, f)
    })?;
    if crate::gfx::touches_ram(place.base, PAGE_SIZE) {
        return Err("the unit's registers are in RAM");
    }
    let mut unit = Unit {
        regs: vmm::map_mmio(place.base, PAGE_SIZE),
        caps: Caps(0, 0),
    };
    unit.caps = Caps(unit.r64(CAP), unit.r64(ECAP));
    unit.caps.usable()?;
    let (first, n) = unit.caps.fault_records();
    let end = (first + n * 16).max(unit.caps.iotlb() + 8);
    if end > PAGE_SIZE {
        unit.regs = vmm::map_mmio(place.base, end.next_multiple_of(PAGE_SIZE));
    }
    let status = unit.r32(STATUS);
    if unit.r32(VERSION) >> 4 & 15 == 0 || status == u32::MAX {
        return Err("the unit does not answer");
    }
    // The firmware's own use of the unit is left alone.
    if status & (TRANSLATE | QUEUED | REMAP_INTERRUPTS) != 0 {
        return Err("the firmware uses the unit");
    }
    if unit.caps.0 & (3 << 5) != 0 && unit.r32(PROTECTED) & (1 << 31 | 1) != 0 {
        return Err("the firmware protects memory with the unit");
    }
    if !place.alone && !unit.caps.passes_through() {
        return Err("the unit cannot let other devices through");
    }
    for &(base, end) in &place.reserved {
        if end - base > 1 << 30 || crate::gfx::touches_ram(base, end - base) {
            return Err("the card's reserved memory overlaps the system's");
        }
    }
    Ok((unit, place))
}

fn start(dev: &Device) -> Check<Active> {
    let (unit, place) = survey(dev)?;
    let card = (dev.bus, dev.dev, dev.func);
    let f = &mut Tables;
    let levels = unit.caps.levels().ok_or("no usable tables")?;
    let mut space = Space::new(f, levels).ok_or("no memory for tables")?;
    for &(base, end) in &place.reserved {
        for at in (base..end).step_by(PAGE_SIZE as usize) {
            space.map(f, at, at)?;
        }
    }
    let root = vtd::root(f, unit.caps, card, place.alone, &space)?;
    unit.w64(ROOT, root);
    unit.command(SET_ROOT, true)?;
    unit.forget()?;
    if let Err(e) = unit.command(TRANSLATE, true) {
        let _ = unit.command(TRANSLATE, false);
        return Err(e);
    }
    Ok(Active {
        dev: *dev,
        base: place.base,
        alone: place.alone,
        unit,
        space,
        reserved: place.reserved,
        given: Vec::new(),
        faults: 0,
        last_fault: None,
        broken: false,
    })
}

/// Let `dev` reach `pages`; returns where it sees them.
pub fn give(dev: &Device, pages: Arc<Shm>, kind: Kind) -> Check<u64> {
    let mut active = ACTIVE.lock();
    let a = active
        .as_mut()
        .filter(|a| same(&a.dev, dev) && !a.broken)
        .ok_or("the card has no unit")?;
    let mut used = a.reserved.clone();
    used.extend(a.given.iter().map(|g| (g.at, g.at + size(&g.pages))));
    let at = vtd::find_room(&used, size(&pages)).ok_or("no device addresses left")?;
    let mut result = Ok(at);
    for (i, &frame) in pages.frames.iter().enumerate() {
        if let Err(e) = a.space.map(&mut Tables, at + i as u64 * PAGE_SIZE, frame) {
            result = Err(e);
            break;
        }
    }
    a.given.push(Given { at, pages, kind });
    if result.is_err() {
        a.take(|g| g.at == at);
    } else if let Err(e) = a.unit.forget() {
        // Some units also remember that a page was not there.
        a.broken = true;
        return Err(e);
    }
    result
}

fn size(s: &Shm) -> u64 {
    s.frames.len() as u64 * PAGE_SIZE
}

impl Active {
    /// Take memory back: out of the table, the unit told, its accesses
    /// ended, and only then may the pages be used for something else.
    fn take(&mut self, which: impl Fn(&Given) -> bool) -> usize {
        let gone: Vec<Given> = self.given.extract_if(.., |g| which(g)).collect();
        if gone.is_empty() {
            return 0;
        }
        for g in &gone {
            for i in 0..g.pages.frames.len() as u64 {
                self.space.unmap(&mut Tables, g.at + i * PAGE_SIZE);
            }
        }
        let n = gone.len();
        if self.broken || self.unit.forget().is_err() {
            // The device may still write there: never use the pages again.
            self.broken = true;
            crate::kprintln!("[iommu] the unit stopped answering; {n} ranges kept");
            core::mem::forget(gone);
        }
        n
    }

    fn collect_faults(&mut self) {
        let status = self.unit.r32(FAULTS);
        if status == u32::MAX || status & 3 == 0 {
            return;
        }
        let (first, n) = self.unit.caps.fault_records();
        for r in (0..n).map(|i| first + i * 16) {
            let high = self.unit.r64(r + 8);
            if high >> 63 == 0 {
                continue;
            }
            self.faults += 1;
            self.last_fault = Some((high as u16, self.unit.r64(r) & !4095, (high >> 32) as u8));
            self.unit.w64(r + 8, 1 << 63);
        }
        self.unit.w32(FAULTS, 1); // the overflow bit
    }
}

/// The driver gives back the memory of this kind at `at`.
pub fn take(dev: &Device, at: u64, kind: Kind) -> bool {
    let mut active = ACTIVE.lock();
    active
        .as_mut()
        .filter(|a| same(&a.dev, dev))
        .is_some_and(|a| a.take(|g| g.at == at && g.kind == kind) != 0)
}

/// The picture changes: its banks go.
pub fn take_banks() {
    if let Some(a) = ACTIVE.lock().as_mut() {
        let n = a.take(|g| g.kind == Kind::Bank);
        let left: u64 = a.given.iter().map(|g| size(&g.pages)).sum();
        crate::kprintln!(
            "[iommu] {n} banks taken back, {} KiB still given",
            left >> 10
        );
    }
}

/// The driver is gone: its card keeps the firmware's memory only, so the
/// picture stays on the screen.
pub fn take_all() {
    if let Some(a) = ACTIVE.lock().as_mut() {
        a.take(|_| true);
    }
}

/// Bytes the driver itself holds for its card.
pub fn held() -> u64 {
    ACTIVE.lock().as_ref().map_or(0, |a| {
        a.given
            .iter()
            .filter(|g| g.kind == Kind::Own)
            .map(|g| size(&g.pages))
            .sum()
    })
}

fn describe(a: &Active) -> String {
    let mut s = format!(
        "VT-d unit {:#x}: {:02x}:{:02x}.{} {}, {} KiB reserved, {} KiB given, {} stopped",
        a.base,
        a.dev.bus,
        a.dev.dev,
        a.dev.func,
        if a.alone { "alone" } else { "beside others" },
        a.reserved.iter().map(|r| r.1 - r.0).sum::<u64>() >> 10,
        a.given.iter().map(|g| size(&g.pages)).sum::<u64>() >> 10,
        a.faults
    );
    if let Some((who, at, why)) = a.last_fault {
        s.push_str(&format!(
            " (last: {:02x}:{:02x}.{} at {at:#x}, reason {why})",
            who >> 8,
            who >> 3 & 31,
            who & 7
        ));
    }
    if a.broken {
        s.push_str(", NOT ANSWERING");
    }
    s
}

/// For /proc/sefar-display: the unit in use, or what the computer has.
pub fn report() -> String {
    if let Some(a) = ACTIVE.lock().as_mut() {
        a.collect_faults();
        return describe(a) + "\n";
    }
    let table = match crate::acpi::dmar().and_then(|t| t.map(vtd::parse).transpose()) {
        Ok(Some(t)) => t,
        Ok(None) => return String::from("VT-d: not reported by this computer\n"),
        Err(e) => return format!("VT-d: {e}\n"),
    };
    let mut s = String::from("VT-d: off;");
    for u in &table.units {
        s.push_str(&format!(
            " unit {:#x} ({}{} listed",
            u.base,
            if u.rest { "all others, " } else { "" },
            u.scopes.len()
        ));
        if !crate::gfx::touches_ram(u.base, PAGE_SIZE) {
            let unit = Unit {
                regs: vmm::map_mmio(u.base, PAGE_SIZE),
                caps: Caps(0, 0),
            };
            s.push_str(&format!(
                ", cap {:#x} ecap {:#x} status {:#x}",
                unit.r64(CAP),
                unit.r64(ECAP),
                unit.r32(STATUS)
            ));
        }
        s.push(')');
    }
    for r in &table.reserved {
        s.push_str(&format!(" reserved {:#x}-{:#x}", r.base, r.end));
    }
    s + "\n"
}

/// Kernel tests: leave the unit as the firmware had it.
#[cfg(feature = "ktest")]
pub fn stop() {
    if let Some(mut a) = ACTIVE.lock().take() {
        a.take(|_| true);
        a.unit.command(TRANSLATE, false).expect("translation off");
    }
}

/// Kernel tests: accesses stopped so far.
#[cfg(feature = "ktest")]
pub fn faults() -> u64 {
    ACTIVE.lock().as_mut().map_or(0, |a| {
        a.collect_faults();
        a.faults
    })
}
