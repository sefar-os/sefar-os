// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! VirtIO block device, legacy (0.9.5) PCI interface. Completions raise
//! an MSI-X interrupt on the disk vector when the device supports it.
//!
//! One request in flight at a time: header, data and status descriptors
//! chained in a single split virtqueue. Data goes through a bounce buffer
//! of physically contiguous frames.

use super::block::{BlockDevice, SECTOR};
use crate::arch::port::{inl, inw, outb, outl, outw};
use crate::errno::{Errno, KResult};
use crate::memory::{PAGE_SIZE, phys_to_virt, pmm};
use crate::pci;
use crate::sync::Mutex;
use alloc::sync::Arc;
use core::sync::atomic::{Ordering, fence};

const VENDOR: u16 = 0x1AF4;
const DEVICE_LEGACY_BLK: u16 = 0x1001;

// Legacy register offsets in BAR0 (I/O space).
const REG_DEVICE_FEATURES: u16 = 0x00;
const REG_GUEST_FEATURES: u16 = 0x04;
const REG_QUEUE_PFN: u16 = 0x08;
const REG_QUEUE_SIZE: u16 = 0x0C;
const REG_QUEUE_SELECT: u16 = 0x0E;
const REG_QUEUE_NOTIFY: u16 = 0x10;
const REG_STATUS: u16 = 0x12;
const REG_CAPACITY: u16 = 0x14;
const REG_MSIX_CONFIG: u16 = 0x14;
const REG_MSIX_QUEUE: u16 = 0x16;
const NO_VECTOR: u16 = 0xFFFF;

const STATUS_ACK: u8 = 1;
const STATUS_DRIVER: u8 = 2;
const STATUS_DRIVER_OK: u8 = 4;
const STATUS_FAILED: u8 = 128;
const FEATURE_RO: u32 = 1 << 5;

const DESC_NEXT: u16 = 1;
const DESC_WRITE: u16 = 2;
const AVAIL_NO_INTERRUPT: u16 = 1;

const BOUNCE_PAGES: u64 = 16; // 64 KiB per request
const MAX_SECTORS: usize = (BOUNCE_PAGES * PAGE_SIZE) as usize / SECTOR;

#[repr(C)]
struct Desc {
    addr: u64,
    len: u32,
    flags: u16,
    next: u16,
}

struct Queue {
    size: u16,
    desc: u64, // virtual addresses (HHDM) of the ring parts
    avail: u64,
    used: u64,
    last_used: u16,
    req_phys: u64, // header (16 bytes) + status (1 byte) page
    bounce_phys: u64,
}

pub struct VirtioBlk {
    io: u16,
    sectors: u64,
    read_only: bool,
    /// The device interrupts on completion (MSI-X).
    irq: bool,
    q: Mutex<Queue>,
}

fn align(x: u64, a: u64) -> u64 {
    x.div_ceil(a) * a
}

impl VirtioBlk {
    fn w8(&self, r: u16, v: u8) {
        // SAFETY: BAR0 I/O window of our device.
        unsafe { outb(self.io + r, v) }
    }

    fn init(dev: &pci::Device) -> KResult<Self> {
        let bar0 = pci::bar(dev, 0);
        if bar0 & 1 == 0 {
            return Err(Errno::Inval); // legacy interface needs an I/O BAR
        }
        pci::enable(dev);
        let io = (bar0 & !3) as u16;
        let mut d = Self {
            io,
            sectors: 0,
            read_only: false,
            irq: false,
            q: Mutex::new(empty_queue()),
        };
        d.w8(REG_STATUS, 0); // reset
        d.w8(REG_STATUS, STATUS_ACK | STATUS_DRIVER);
        // SAFETY: device registers in our I/O window.
        let features = unsafe { inl(io + REG_DEVICE_FEATURES) };
        d.read_only = features & FEATURE_RO != 0;
        // SAFETY: as above. We accept no optional features.
        unsafe { outl(io + REG_GUEST_FEATURES, 0) };

        // SAFETY: as above.
        let size = unsafe {
            outw(io + REG_QUEUE_SELECT, 0);
            inw(io + REG_QUEUE_SIZE)
        };
        if size == 0 {
            d.w8(REG_STATUS, STATUS_FAILED);
            return Err(Errno::Inval);
        }
        let n = size as u64;
        let avail_off = 16 * n;
        let used_off = align(avail_off + 6 + 2 * n, PAGE_SIZE);
        let pages = (used_off + align(6 + 8 * n, PAGE_SIZE)) / PAGE_SIZE;
        let ring = pmm::alloc_contiguous(pages).ok_or(Errno::NoMem)?;
        let req = pmm::alloc_zeroed().ok_or(Errno::NoMem)?;
        let bounce = pmm::alloc_contiguous(BOUNCE_PAGES).ok_or(Errno::NoMem)?;
        let base = phys_to_virt(ring);
        // SAFETY: legacy interface takes the ring's page frame number.
        unsafe { outl(io + REG_QUEUE_PFN, (ring / PAGE_SIZE) as u32) };
        // SAFETY: ring memory is ours, zeroed, mapped via HHDM.
        unsafe { ((base + avail_off) as *mut u16).write_volatile(AVAIL_NO_INTERRUPT) };
        d.q = Mutex::new(Queue {
            size,
            desc: base,
            avail: base + avail_off,
            used: base + used_off,
            last_used: 0,
            req_phys: req,
            bounce_phys: bounce,
        });
        // MSI-X: completions interrupt on VECTOR_DISK (else we poll). With
        // MSI-X on, two vector registers move device config up by 4 bytes.
        let mut cfg = REG_CAPACITY;
        if pci::enable_msix(dev, crate::arch::apic::VECTOR_DISK) {
            cfg += 4;
            // SAFETY: MSI-X vector registers of our device.
            d.irq = unsafe {
                outw(io + REG_MSIX_CONFIG, NO_VECTOR);
                outw(io + REG_QUEUE_SELECT, 0);
                outw(io + REG_MSIX_QUEUE, 0);
                inw(io + REG_MSIX_QUEUE) == 0
            };
            if d.irq {
                // SAFETY: avail ring flags; the ring is ours (see above).
                unsafe { ((base + avail_off) as *mut u16).write_volatile(0) };
            }
        }
        d.w8(REG_STATUS, STATUS_ACK | STATUS_DRIVER | STATUS_DRIVER_OK);

        // SAFETY: device config space follows the common header.
        d.sectors = unsafe { inl(io + cfg) as u64 | (inl(io + cfg + 4) as u64) << 32 };
        Ok(d)
    }

    /// Run one request: `kind` 0 = read, 1 = write; `count` sectors.
    fn request(&self, kind: u32, lba: u64, count: usize, data: &mut [u8]) -> KResult<()> {
        let mut q = self.q.lock();
        let len = (count * SECTOR) as u32;
        let hdr = phys_to_virt(q.req_phys);
        // SAFETY: the request page and bounce buffer are owned by this
        // device and only touched under the queue mutex; ring addresses
        // come from `init`. Volatile accesses + fences order them against
        // the device's DMA.
        unsafe {
            (hdr as *mut u32).write_volatile(kind);
            ((hdr + 4) as *mut u32).write_volatile(0);
            ((hdr + 8) as *mut u64).write_volatile(lba);
            ((hdr + 16) as *mut u8).write_volatile(0xFF); // status, set by device
            let bounce = phys_to_virt(q.bounce_phys) as *mut u8;
            if kind == 1 {
                core::ptr::copy_nonoverlapping(data.as_ptr(), bounce, len as usize);
            }
            let desc = q.desc as *mut Desc;
            desc.add(0).write_volatile(Desc {
                addr: q.req_phys,
                len: 16,
                flags: DESC_NEXT,
                next: 1,
            });
            let dflags = DESC_NEXT | if kind == 0 { DESC_WRITE } else { 0 };
            desc.add(1).write_volatile(Desc {
                addr: q.bounce_phys,
                len,
                flags: dflags,
                next: 2,
            });
            desc.add(2).write_volatile(Desc {
                addr: q.req_phys + 16,
                len: 1,
                flags: DESC_WRITE,
                next: 0,
            });

            let idx_ptr = (q.avail + 2) as *mut u16;
            let idx = idx_ptr.read_volatile();
            ((q.avail + 4 + 2 * (idx % q.size) as u64) as *mut u16).write_volatile(0);
            fence(Ordering::SeqCst);
            idx_ptr.write_volatile(idx.wrapping_add(1));
            fence(Ordering::SeqCst);
            let issued = crate::time::now_us();
            outw(self.io + REG_QUEUE_NOTIFY, 0);

            let used_idx = (q.used + 2) as *const u16;
            let last = q.last_used;
            // SAFETY: the used index is written by the device (volatile).
            super::block::wait_done(self.irq, 10_000, || used_idx.read_volatile() != last)?;
            crate::stalls::disk(
                if kind == 1 {
                    crate::stalls::Disk::Write
                } else {
                    crate::stalls::Disk::Read
                },
                crate::time::now_us().saturating_sub(issued),
            );
            fence(Ordering::SeqCst);
            q.last_used = q.last_used.wrapping_add(1);
            let status = ((hdr + 16) as *const u8).read_volatile();
            if status != 0 {
                return Err(Errno::Inval);
            }
            if kind == 0 {
                core::ptr::copy_nonoverlapping(bounce, data.as_mut_ptr(), len as usize);
            }
        }
        Ok(())
    }

    fn check(&self, lba: u64, bytes: usize) -> KResult<usize> {
        if !bytes.is_multiple_of(SECTOR) {
            return Err(Errno::Inval);
        }
        let n = (bytes / SECTOR) as u64;
        if lba.checked_add(n).is_none_or(|end| end > self.sectors) {
            return Err(Errno::Inval);
        }
        Ok(n as usize)
    }
}

/// Placeholder before the real queue is set up in `init`.
fn empty_queue() -> Queue {
    Queue {
        size: 1,
        desc: 0,
        avail: 0,
        used: 0,
        last_used: 0,
        req_phys: 0,
        bounce_phys: 0,
    }
}

impl BlockDevice for VirtioBlk {
    fn name(&self) -> &str {
        "virtio-blk0"
    }
    fn sectors(&self) -> u64 {
        self.sectors
    }
    fn read_only(&self) -> bool {
        self.read_only
    }

    fn read(&self, lba: u64, buf: &mut [u8]) -> KResult<()> {
        self.check(lba, buf.len())?;
        super::block::count(false, buf.len());
        for (i, chunk) in buf.chunks_mut(MAX_SECTORS * SECTOR).enumerate() {
            self.request(
                0,
                lba + (i * MAX_SECTORS) as u64,
                chunk.len() / SECTOR,
                chunk,
            )?;
        }
        Ok(())
    }

    fn write(&self, lba: u64, buf: &[u8]) -> KResult<()> {
        if self.read_only {
            return Err(Errno::RoFs);
        }
        self.check(lba, buf.len())?;
        super::block::count(true, buf.len());
        let mut tmp = alloc::vec![0u8; buf.len().min(MAX_SECTORS * SECTOR)];
        for (i, chunk) in buf.chunks(MAX_SECTORS * SECTOR).enumerate() {
            tmp[..chunk.len()].copy_from_slice(chunk);
            self.request(
                1,
                lba + (i * MAX_SECTORS) as u64,
                chunk.len() / SECTOR,
                &mut tmp[..chunk.len()],
            )?;
        }
        Ok(())
    }
}

/// Find and register all legacy VirtIO block devices.
pub fn probe(devs: &[pci::Device]) {
    for d in devs
        .iter()
        .filter(|d| d.vendor == VENDOR && d.device == DEVICE_LEGACY_BLK)
    {
        match VirtioBlk::init(d) {
            Ok(b) => super::block::register(Arc::new(b)),
            Err(e) => crate::kprintln!(
                "[virtio] block device at {:02x}:{:02x}: init failed {:?}",
                d.bus,
                d.dev,
                e
            ),
        }
    }
}
