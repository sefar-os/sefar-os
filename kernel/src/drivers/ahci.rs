// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! AHCI (SATA) disk driver, command slot 0 only. Completions raise an
//! MSI interrupt on the disk vector when the controller supports MSI.
//!
//! For each implemented port with an attached SATA disk (ATAPI drives such
//! as the boot CD are skipped): stop the port, give it a command list,
//! FIS area and command table, start it, IDENTIFY, then READ/WRITE DMA EXT
//! through a 64 KiB bounce buffer.

use super::block::{BlockDevice, SECTOR};
use crate::errno::{Errno, KResult};
use crate::memory::{PAGE_SIZE, phys_to_virt, pmm, vmm::map_mmio};
use crate::pci;
use crate::sync::Mutex;
use alloc::string::String;
use alloc::sync::Arc;

const HBA_CAP: u64 = 0x00;
const HBA_GHC: u64 = 0x04;
const HBA_IS: u64 = 0x08;
const HBA_PI: u64 = 0x0C;
const HBA_VS: u64 = 0x10;
const HBA_CAP2: u64 = 0x24;
const HBA_BOHC: u64 = 0x28;
const SIG_SATA: u32 = 0x0000_0101;
/// Not a disk: ATAPI (CD/DVD), port multiplier, enclosure processor.
const SIG_OTHER: [u32; 3] = [0xEB14_0101, 0x9669_0101, 0xC33C_0101];
/// How long a spinning disk may stay busy after power or a reset while it
/// spins up (a 3.5" drive takes several seconds).
const SPIN_UP_MS: u64 = 15_000;
const BOUNCE_PAGES: u64 = 16;
const MAX_SECTORS: usize = (BOUNCE_PAGES * PAGE_SIZE) as usize / SECTOR;

// Port register offsets.
const P_CLB: u64 = 0x00;
const P_FB: u64 = 0x08;
const P_IS: u64 = 0x10;
const P_IE: u64 = 0x14;
const P_CMD: u64 = 0x18;
const P_TFD: u64 = 0x20;
const P_SIG: u64 = 0x24;
const P_SSTS: u64 = 0x28;
const P_SCTL: u64 = 0x2C;
const P_SERR: u64 = 0x30;
const P_CI: u64 = 0x38;

struct Port {
    regs: u64,
    clb: u64,  // command list (phys), slot 0 header used
    ctba: u64, // command table (phys)
    buf: u64,  // bounce buffer (phys)
    hba: u64,  // controller registers (virtual)
    bit: u32,  // this port's bit in HBA_IS
    irq: bool, // completions interrupt (MSI)
}

pub struct Ahci {
    name: String,
    sectors: u64,
    port: Mutex<Port>,
}

fn rd(a: u64) -> u32 {
    // SAFETY: inside the mapped AHCI register window (ABAR).
    unsafe { (a as *const u32).read_volatile() }
}
fn wr(a: u64, v: u32) {
    // SAFETY: as above.
    unsafe { (a as *mut u32).write_volatile(v) }
}

fn wait(mut f: impl FnMut() -> bool) -> KResult<()> {
    for i in 0..5_000_000u32 {
        if f() {
            return Ok(());
        }
        if i % 4096 == 4095 {
            crate::sched::yield_now();
        }
    }
    Err(Errno::Io)
}

/// Wait without the scheduler (probing runs at boot).
fn delay_ms(ms: u64) {
    let end = crate::time::now_us() + ms * 1000;
    while crate::time::now_us() < end {
        core::hint::spin_loop();
    }
}

/// Wait up to `ms` milliseconds for `f`; true if it became true.
fn wait_ms(ms: u64, mut f: impl FnMut() -> bool) -> bool {
    let end = crate::time::now_us() + ms * 1000;
    loop {
        if f() {
            return true;
        }
        if crate::time::now_us() >= end {
            return false;
        }
        core::hint::spin_loop();
    }
}

/// Link state (SStatus.DET): 0 nothing, 1 device but no link, 3 link up.
fn det(regs: u64) -> u32 {
    rd(regs + P_SSTS) & 0xF
}

/// Stop command processing and FIS receive.
fn stop(regs: u64) -> KResult<()> {
    wr(regs + P_CMD, rd(regs + P_CMD) & !(1 | 1 << 4));
    if wait_ms(500, || rd(regs + P_CMD) & (1 << 15 | 1 << 14) == 0) {
        Ok(())
    } else {
        Err(Errno::Io)
    }
}

/// COMRESET: the device restarts its link and sends its signature again.
/// The port must be stopped. True if the link came up.
fn comreset(regs: u64) -> bool {
    // Keep the speed limit; no partial/slumber power states.
    let sctl = (rd(regs + P_SCTL) & !0x0F0F) | 0x300;
    wr(regs + P_SCTL, sctl | 1);
    delay_ms(2); // DET=1 must be held at least 1 ms
    wr(regs + P_SCTL, sctl);
    // A device shows itself within milliseconds; then the link trains.
    let up = wait_ms(50, || det(regs) != 0) && wait_ms(1000, || det(regs) == 3);
    wr(regs + P_SERR, u32::MAX);
    up
}

/// Power the port's device up and spin it up, as firmware may leave it
/// off; if no link is up then, a COMRESET. True if a device is linked.
fn link_up(regs: u64, cap: u32) -> bool {
    let mut cmd = rd(regs + P_CMD);
    if cap & 1 << 27 != 0 {
        cmd |= 1 << 1; // staggered spin-up supported: spin up device
    }
    if cmd & 1 << 20 != 0 {
        cmd |= 1 << 2; // cold presence detection: power on device
    }
    wr(regs + P_CMD, cmd);
    if wait_ms(20, || det(regs) == 3) {
        return true;
    }
    stop(regs).is_ok() && comreset(regs)
}

impl Port {
    /// Run one ATA command (`cmd`) on `count` sectors at `lba`; `write`
    /// means host -> device. Data is in the bounce buffer; `count` 0 is a
    /// command without data (FLUSH CACHE EXT).
    fn ata(&mut self, cmd: u8, lba: u64, count: usize, write: bool) -> KResult<()> {
        let prdtl = (count > 0) as u32;
        let bytes = (count * SECTOR).max(512) as u32;
        let hdr = phys_to_virt(self.clb) as *mut u32;
        let tbl = phys_to_virt(self.ctba);
        // SAFETY: command header 0, the command table and its PRDT are
        // owned by this port and only used under its lock.
        unsafe {
            // DW0: CFL = 5 dwords, W bit, PRDTL = 1. DW1: PRDBC. DW2-3: CTBA.
            hdr.write_volatile(5 | (write as u32) << 6 | prdtl << 16);
            hdr.add(1).write_volatile(0);
            hdr.add(2).write_volatile(self.ctba as u32);
            hdr.add(3).write_volatile((self.ctba >> 32) as u32);
            core::ptr::write_bytes(tbl as *mut u8, 0, 0x80 + 16);
            let fis = tbl as *mut u8;
            fis.write_volatile(0x27); // register FIS, host to device
            fis.add(1).write_volatile(0x80); // command
            fis.add(2).write_volatile(cmd);
            for (i, b) in [lba, lba >> 8, lba >> 16].iter().enumerate() {
                fis.add(4 + i).write_volatile(*b as u8);
            }
            fis.add(7).write_volatile(1 << 6); // LBA mode
            for (i, b) in [lba >> 24, lba >> 32, lba >> 40].iter().enumerate() {
                fis.add(8 + i).write_volatile(*b as u8);
            }
            fis.add(12).write_volatile(count as u8);
            fis.add(13).write_volatile((count >> 8) as u8);
            let prd = (tbl + 0x80) as *mut u32;
            prd.write_volatile(self.buf as u32);
            prd.add(1).write_volatile((self.buf >> 32) as u32);
            prd.add(3).write_volatile(bytes - 1);
        }
        wr(self.regs + P_IS, u32::MAX);
        wr(self.hba + HBA_IS, self.bit); // so the next completion interrupts
        wait(|| rd(self.regs + P_TFD) & 0x88 == 0)?; // not BSY / DRQ
        let issued = crate::time::now_us();
        wr(self.regs + P_CI, 1);
        let regs = self.regs;
        // A spinning disk may take many seconds to write a full cache.
        let limit = if cmd == FLUSH_CACHE_EXT {
            30_000
        } else {
            10_000
        };
        super::block::wait_done(self.irq, limit, || {
            rd(regs + P_CI) & 1 == 0 || rd(regs + P_IS) & (1 << 30) != 0
        })?;
        let kind = match cmd {
            READ_DMA_EXT => Some(crate::stalls::Disk::Read),
            WRITE_DMA_EXT => Some(crate::stalls::Disk::Write),
            FLUSH_CACHE_EXT => Some(crate::stalls::Disk::Flush),
            _ => None, // IDENTIFY
        };
        if let Some(k) = kind {
            crate::stalls::disk(k, crate::time::now_us().saturating_sub(issued));
        }
        if rd(self.regs + P_IS) & (1 << 30) != 0 || rd(self.regs + P_TFD) & 1 != 0 {
            return Err(Errno::Io); // task file error
        }
        Ok(())
    }
}

impl Ahci {
    fn init(regs: u64, hba: u64, port_no: u64, irq: bool, name: String) -> KResult<Ahci> {
        stop(regs)?;
        let clb = pmm::alloc_zeroed().ok_or(Errno::NoMem)?; // 1 KiB list + 256 B FIS
        let ctba = pmm::alloc_zeroed().ok_or(Errno::NoMem)?;
        let buf = pmm::alloc_contiguous(BOUNCE_PAGES).ok_or(Errno::NoMem)?;
        wr(regs + P_CLB, clb as u32);
        wr(regs + P_CLB + 4, (clb >> 32) as u32);
        wr(regs + P_FB, (clb + 0x400) as u32);
        wr(regs + P_FB + 4, ((clb + 0x400) >> 32) as u32);
        wr(regs + P_SERR, u32::MAX);
        wr(regs + P_IS, u32::MAX);
        // Interrupt on a D2H register FIS (command done) or a task file error.
        wr(regs + P_IE, if irq { 1 | 1 << 30 } else { 0 });
        wr(regs + P_CMD, rd(regs + P_CMD) | 1 << 4); // FRE
        // The signature comes in the device's first FIS: if firmware had
        // FIS receive off, it was never stored; a COMRESET sends it again.
        if rd(regs + P_SIG) != SIG_SATA && !comreset(regs) {
            return Err(Errno::Io);
        }
        // Busy until spun up (a drive powered on just now, or reset).
        if !wait_ms(SPIN_UP_MS, || rd(regs + P_TFD) & 0x89 == 0) {
            crate::kprintln!(
                "[ahci] {}: device stays busy (task file {:#x})",
                name,
                rd(regs + P_TFD)
            );
            return Err(Errno::Io);
        }
        let sig = rd(regs + P_SIG);
        if sig != SIG_SATA {
            crate::kprintln!("[ahci] {}: not a disk (signature {:#x})", name, sig);
            return Err(Errno::NoDev);
        }
        wr(regs + P_SERR, u32::MAX);
        wr(regs + P_CMD, rd(regs + P_CMD) | 1); // ST
        let mut port = Port {
            regs,
            clb,
            ctba,
            buf,
            hba,
            bit: 1 << port_no,
            irq,
        };
        port.ata(0xEC, 0, 1, false)?; // IDENTIFY DEVICE
        let id = phys_to_virt(buf) as *const u16;
        // SAFETY: IDENTIFY returned 256 words into the bounce buffer.
        let sectors = unsafe {
            (0..4).fold(0u64, |a, i| {
                a | (id.add(100 + i).read_volatile() as u64) << (16 * i)
            })
        };
        if sectors == 0 {
            return Err(Errno::Inval); // no LBA48
        }
        Ok(Ahci {
            name,
            sectors,
            port: Mutex::new(port),
        })
    }

    fn rw(&self, write: bool, lba: u64, data: &mut [u8]) -> KResult<()> {
        if !data.len().is_multiple_of(SECTOR)
            || lba
                .checked_add((data.len() / SECTOR) as u64)
                .is_none_or(|e| e > self.sectors)
        {
            return Err(Errno::Inval);
        }
        let mut p = self.port.lock();
        let bounce = phys_to_virt(p.buf) as *mut u8;
        for (i, chunk) in data.chunks_mut(MAX_SECTORS * SECTOR).enumerate() {
            let at = lba + (i * MAX_SECTORS) as u64;
            if write {
                // SAFETY: bounce buffer owned by the port, under its lock.
                unsafe { core::ptr::copy_nonoverlapping(chunk.as_ptr(), bounce, chunk.len()) };
            }
            p.ata(
                if write { WRITE_DMA_EXT } else { READ_DMA_EXT },
                at,
                chunk.len() / SECTOR,
                write,
            )?;
            if !write {
                // SAFETY: as above; the DMA transfer is complete.
                unsafe { core::ptr::copy_nonoverlapping(bounce, chunk.as_mut_ptr(), chunk.len()) };
            }
        }
        Ok(())
    }
}

impl BlockDevice for Ahci {
    fn name(&self) -> &str {
        &self.name
    }
    fn sectors(&self) -> u64 {
        self.sectors
    }
    fn read_only(&self) -> bool {
        false
    }
    fn read(&self, lba: u64, buf: &mut [u8]) -> KResult<()> {
        super::block::count(false, buf.len());
        self.rw(false, lba, buf)
    }
    fn write(&self, lba: u64, buf: &[u8]) -> KResult<()> {
        super::block::count(true, buf.len());
        let mut tmp = alloc::vec::Vec::from(buf);
        self.rw(true, lba, &mut tmp)
    }
    fn flush(&self) -> KResult<()> {
        self.port.lock().ata(FLUSH_CACHE_EXT, 0, 0, false)
    }
}

/// ATA FLUSH CACHE EXT: the drive writes its cache to the medium.
const FLUSH_CACHE_EXT: u8 = 0xEA;
/// ATA READ DMA EXT and WRITE DMA EXT (48-bit addresses).
const READ_DMA_EXT: u8 = 0x25;
const WRITE_DMA_EXT: u8 = 0x35;

/// Take the controller from the firmware if it says it owns it (BIOS/OS
/// handoff), so its SMM code stops touching the ports.
fn take_from_firmware(hba: u64) {
    if rd(hba + HBA_CAP2) & 1 == 0 {
        return;
    }
    wr(hba + HBA_BOHC, rd(hba + HBA_BOHC) | 1 << 1); // OS owned
    let released = wait_ms(25, || rd(hba + HBA_BOHC) & 1 == 0);
    // Busy: the firmware is finishing a command; it may take 2 s.
    let idle = wait_ms(2000, || rd(hba + HBA_BOHC) & 1 << 4 == 0);
    if !released || !idle {
        crate::kprintln!(
            "[ahci] firmware did not release the controller (BOHC {:#x})",
            rd(hba + HBA_BOHC)
        );
    }
}

/// Register SATA disks on every AHCI controller: PCI class 01:06, and
/// Intel controllers in RAID mode (01:04), which keep the AHCI registers.
/// Every storage controller and port is logged (`/proc/kmsg`), so a disk
/// that is not found on a real machine can be explained.
pub fn probe(devs: &[pci::Device]) {
    let mut n = 0;
    for d in devs.iter().filter(|d| d.class == 0x01) {
        let what = match d.subclass {
            0x01 => "IDE",
            0x04 => "RAID",
            0x06 => "SATA (AHCI)",
            0x08 => "NVMe",
            _ => "other",
        };
        crate::kprintln!(
            "[pci] storage {:02x}:{:02x}.{} {:04x}:{:04x} class 01:{:02x} {}",
            d.bus,
            d.dev,
            d.func,
            d.vendor,
            d.device,
            d.subclass,
            what
        );
        if !(d.subclass == 0x06 || d.subclass == 0x04 && d.vendor == 0x8086) {
            continue;
        }
        pci::enable_mmio(d);
        let Some(abar) = pci::mem_bar(d, 5).filter(|&a| a != 0) else {
            crate::kprintln!("[ahci] no register window (BAR 5): skipped");
            continue;
        };
        let hba = map_mmio(abar, 0x1100);
        take_from_firmware(hba);
        wr(hba + HBA_GHC, rd(hba + HBA_GHC) | 1 << 31); // AHCI enable
        let cap = rd(hba + HBA_CAP);
        let implemented = rd(hba + HBA_PI);
        crate::kprintln!(
            "[ahci] version {:#x}, capabilities {:#x}, ports {:#x}",
            rd(hba + HBA_VS),
            cap,
            implemented
        );
        let irq = pci::enable_msi(d, crate::arch::apic::VECTOR_DISK);
        if irq {
            wr(hba + HBA_GHC, rd(hba + HBA_GHC) | 1 << 1); // interrupt enable
        }
        for port in 0..32u64 {
            if implemented & (1 << port) == 0 {
                continue;
            }
            let regs = hba + 0x100 + port * 0x80;
            let up = link_up(regs, cap);
            let sig = rd(regs + P_SIG);
            crate::kprintln!(
                "[ahci] port {}: {} (status {:#x}, signature {:#x})",
                port,
                if up { "link up" } else { "nothing attached" },
                rd(regs + P_SSTS),
                sig
            );
            if !up || SIG_OTHER.contains(&sig) {
                continue; // nothing attached, or ATAPI (CD-ROM)
            }
            let name = alloc::format!("sata{}", n);
            match Ahci::init(regs, hba, port, irq, name.clone()) {
                Ok(disk) => {
                    crate::kprintln!("[ahci] port {}: {} {} MiB", port, name, disk.sectors / 2048);
                    super::block::register(Arc::new(disk));
                    n += 1;
                }
                Err(e) => crate::kprintln!("[ahci] port {}: init failed {:?}", port, e),
            }
        }
    }
}
