// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! PCI configuration space access (legacy 0xCF8/0xCFC mechanism) and a
//! bus scan.

use crate::arch::port::{inl, outl};
use alloc::vec::Vec;

#[derive(Debug, Clone, Copy)]
pub struct Device {
    pub bus: u8,
    pub dev: u8,
    pub func: u8,
    pub vendor: u16,
    pub device: u16,
    pub class: u8,
    pub subclass: u8,
}

fn addr(bus: u8, dev: u8, func: u8, off: u8) -> u32 {
    0x8000_0000 | (bus as u32) << 16 | (dev as u32) << 11 | (func as u32) << 8 | (off as u32 & 0xFC)
}

pub fn read32(d: &Device, off: u8) -> u32 {
    // SAFETY: the PCI configuration ports are owned by this module.
    unsafe {
        outl(0xCF8, addr(d.bus, d.dev, d.func, off));
        inl(0xCFC)
    }
}

pub fn write32(d: &Device, off: u8, v: u32) {
    // SAFETY: as for `read32`.
    unsafe {
        outl(0xCF8, addr(d.bus, d.dev, d.func, off));
        outl(0xCFC, v);
    }
}

/// Do not echo a neighbouring write-one-to-clear status word.
pub fn write16(d: &Device, off: u8, v: u16) {
    assert_eq!(off & 1, 0);
    // SAFETY: as for write32, selecting just the addressed word.
    unsafe {
        outl(0xCF8, addr(d.bus, d.dev, d.func, off));
        crate::arch::port::outw(0xCFC + u16::from(off & 2), v);
    }
}

/// The function at bus:dev.func, if present.
pub fn function(bus: u8, dev: u8, func: u8) -> Option<Device> {
    probe(bus, dev & 0x1f, func & 7)
}

fn probe(bus: u8, dev: u8, func: u8) -> Option<Device> {
    let mut d = Device {
        bus,
        dev,
        func,
        vendor: 0,
        device: 0,
        class: 0,
        subclass: 0,
    };
    let id = read32(&d, 0);
    if id & 0xFFFF == 0xFFFF {
        return None;
    }
    d.vendor = id as u16;
    d.device = (id >> 16) as u16;
    let class = read32(&d, 8);
    d.class = (class >> 24) as u8;
    d.subclass = (class >> 16) as u8;
    Some(d)
}

/// What the boot scan found (for `lspci`; config space is not read again,
/// so no driver's access is raced).
pub static FOUND: crate::sync::Mutex<Vec<Device>> = crate::sync::Mutex::new(Vec::new());

/// The boot scan as text, one device per line:
/// `bus:dev.fn vendor:device class subclass`.
pub fn listing(only: Option<u16>) -> alloc::string::String {
    let mut s = alloc::string::String::new();
    let screen = screen_card();
    for d in FOUND.lock().iter() {
        let bdf = (d.bus as u16) << 8 | (d.dev as u16) << 3 | d.func as u16;
        if only.is_some_and(|allowed| allowed != bdf) {
            continue;
        }
        s.push_str(&alloc::format!(
            "{:02x}:{:02x}.{} {:04x}:{:04x} {:02x} {:02x}{}\n",
            d.bus,
            d.dev,
            d.func,
            d.vendor,
            d.device,
            d.class,
            d.subclass,
            if screen == Some((d.bus, d.dev, d.func)) {
                " screen"
            } else {
                ""
            }
        ));
    }
    s
}

/// The display card the firmware's picture is on, so the one with the
/// screen: its memory begins closest below the picture.
pub fn screen_card() -> Option<(u8, u8, u8)> {
    let at =
        (crate::boot::framebuffer()?.address as u64).checked_sub(crate::memory::phys_to_virt(0))?;
    let found = FOUND.lock();
    let cards = found.iter().filter(|d| d.class == 0x03);
    cards
        .flat_map(|d| (0..6).filter_map(move |n| Some((mem_bar(d, n)?, d))))
        .filter(|&(base, _)| base != 0 && base <= at)
        .max_by_key(|&(base, _)| base)
        .map(|(_, d)| (d.bus, d.dev, d.func))
}

/// All functions on all buses.
pub fn scan() -> Vec<Device> {
    let mut out = Vec::new();
    for bus in 0..=255u8 {
        for dev in 0..32u8 {
            let Some(d0) = probe(bus, dev, 0) else {
                continue;
            };
            let multi = (read32(&d0, 0x0C) >> 16) & 0x80 != 0;
            out.push(d0);
            if multi {
                out.extend((1..8).filter_map(|f| probe(bus, dev, f)));
            }
        }
    }
    out
}

/// The buses behind the bridge at bus:dev.func: (secondary, subordinate).
pub fn bridge_buses(bus: u8, dev: u8, func: u8) -> Option<(u8, u8)> {
    let d = function(bus, dev, func)?;
    if (read32(&d, 0x0C) >> 16) & 0x7f != 1 {
        return None;
    }
    let buses = read32(&d, 0x18);
    Some(((buses >> 8) as u8, (buses >> 16) as u8))
}

/// Enable I/O space and bus mastering (needed for DMA).
pub fn enable(d: &Device) {
    let cmd = read32(d, 0x04);
    write32(d, 0x04, cmd | 0b101);
}

/// Enable memory-space decoding and bus mastering (MMIO devices with DMA).
pub fn enable_mmio(d: &Device) {
    let cmd = read32(d, 0x04);
    write32(d, 0x04, cmd | 0b110);
}

/// Enable memory-space decoding only (no bus mastering: no DMA).
pub fn enable_mmio_only(d: &Device) {
    let cmd = read32(d, 0x04);
    write32(d, 0x04, cmd | 0b10);
}

/// Base address register `n`.
pub fn bar(d: &Device, n: u8) -> u32 {
    read32(d, 0x10 + 4 * n)
}

/// Offset of capability `id` in configuration space, if present.
pub fn find_capability(d: &Device, id: u8) -> Option<u8> {
    if (read32(d, 0x04) >> 16) & 0x10 == 0 {
        return None; // no capability list
    }
    let mut off = (read32(d, 0x34) & 0xFC) as u8;
    for _ in 0..48 {
        if off == 0 {
            return None;
        }
        let v = read32(d, off);
        if v as u8 == id {
            return Some(off);
        }
        off = ((v >> 8) & 0xFC) as u8;
    }
    None
}

/// Physical base of memory BAR `n` (handles 64-bit BARs).
pub fn mem_bar(d: &Device, n: u8) -> Option<u64> {
    let lo = bar(d, n);
    if lo & 1 != 0 {
        return None; // I/O BAR
    }
    let base = (lo & !0xF) as u64;
    Some(if (lo >> 1) & 3 == 2 {
        base | (bar(d, n + 1) as u64) << 32
    } else {
        base
    })
}

/// Enable MSI-X and route table entry 0 to `vector` on this CPU.
/// Returns false if the device has no usable MSI-X capability.
pub fn enable_msix(d: &Device, vector: u8) -> bool {
    let Some(cap) = find_capability(d, 0x11) else {
        return false;
    };
    let table = read32(d, cap + 4);
    let Some(bar_base) = mem_bar(d, (table & 7) as u8) else {
        return false;
    };
    let entry = crate::memory::vmm::map_mmio(bar_base + (table & !7) as u64, 16);
    let (addr, data) = crate::arch::apic::msi_message(vector);
    // SAFETY: entry 0 of the MSI-X table, mapped uncached just above.
    unsafe {
        let e = entry as *mut u32;
        e.add(0).write_volatile(addr as u32);
        e.add(1).write_volatile((addr >> 32) as u32);
        e.add(2).write_volatile(data);
        e.add(3).write_volatile(0); // unmasked
    }
    let ctrl = read32(d, cap);
    // Message control: bit 31 = MSI-X enable, bit 30 = function mask (clear).
    write32(d, cap, (ctrl | 1 << 31) & !(1 << 30));
    // Disable legacy INTx so the device does not raise both.
    write32(d, 0x04, read32(d, 0x04) | 1 << 10);
    true
}

/// Enable plain MSI (one message) on `vector`; false if the device has no
/// MSI capability. Legacy INTx is turned off.
pub fn enable_msi(d: &Device, vector: u8) -> bool {
    let Some(cap) = find_capability(d, 0x05) else {
        return false;
    };
    let ctrl = read32(d, cap) >> 16;
    let (addr, data) = crate::arch::apic::msi_message(vector);
    write32(d, cap + 4, addr as u32);
    let data_off = if ctrl & (1 << 7) != 0 {
        write32(d, cap + 8, (addr >> 32) as u32); // 64-bit capable
        cap + 12
    } else {
        cap + 8
    };
    write32(d, data_off, data);
    // Message control: enable (bit 0), one message (MME = 0).
    let new_ctrl = (ctrl | 1) & !(0b111 << 4);
    write32(d, cap, (read32(d, cap) & 0xFFFF) | new_ctrl << 16);
    write32(d, 0x04, read32(d, 0x04) | 1 << 10);
    true
}

/// Name the network controllers in the boot log (wired and wireless), with
/// their vendor and device ids: which Wi-Fi chip a computer has decides
/// which driver it needs.
pub fn log_network(devs: &[Device]) {
    for d in devs.iter().filter(|d| d.class == 0x02) {
        let kind = match d.subclass {
            0x00 => "wired",
            0x80 => "wireless (or other)",
            _ => "other",
        };
        let vendor = match d.vendor {
            0x8086 => "Intel",
            0x168C => "Atheros/Qualcomm",
            0x14E4 => "Broadcom",
            0x10EC => "Realtek",
            0x14C3 => "MediaTek",
            0x1814 => "Ralink",
            0x1AF4 => "virtio",
            _ => "",
        };
        crate::kprintln!(
            "[pci] network {}: {:04x}:{:04x} {} at {:02x}:{:02x}.{}",
            kind,
            d.vendor,
            d.device,
            vendor,
            d.bus,
            d.dev,
            d.func
        );
    }
}
