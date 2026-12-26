// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Legacy (0.9.5) VirtIO PCI helpers: register access and split virtqueues.

use crate::arch::port::{inb, inl, inw, outb, outl, outw};
use crate::errno::{Errno, KResult};
use crate::memory::{PAGE_SIZE, phys_to_virt, pmm};
use core::sync::atomic::{Ordering, fence};

pub const REG_DEVICE_FEATURES: u16 = 0x00;
pub const REG_GUEST_FEATURES: u16 = 0x04;
pub const REG_QUEUE_PFN: u16 = 0x08;
pub const REG_QUEUE_SIZE: u16 = 0x0C;
pub const REG_QUEUE_SELECT: u16 = 0x0E;
pub const REG_QUEUE_NOTIFY: u16 = 0x10;
pub const REG_STATUS: u16 = 0x12;
/// Device-specific configuration (no MSI-X).
pub const REG_CONFIG: u16 = 0x14;
/// With MSI-X enabled: vector for config changes / for the selected queue.
pub const REG_MSIX_CONFIG: u16 = 0x14;
pub const REG_MSIX_QUEUE: u16 = 0x16;
pub const NO_VECTOR: u16 = 0xFFFF;

pub const STATUS_ACK: u8 = 1;
pub const STATUS_DRIVER: u8 = 2;
pub const STATUS_DRIVER_OK: u8 = 4;

pub const DESC_WRITE: u16 = 2;

#[derive(Clone, Copy)]
pub struct Io(pub u16);

impl Io {
    pub fn r8(self, r: u16) -> u8 {
        // SAFETY: legacy VirtIO I/O BAR owned by the driver using it.
        unsafe { inb(self.0 + r) }
    }
    pub fn w8(self, r: u16, v: u8) {
        // SAFETY: as above.
        unsafe { outb(self.0 + r, v) }
    }
    pub fn r16(self, r: u16) -> u16 {
        // SAFETY: as above.
        unsafe { inw(self.0 + r) }
    }
    pub fn w16(self, r: u16, v: u16) {
        // SAFETY: as above.
        unsafe { outw(self.0 + r, v) }
    }
    pub fn r32(self, r: u16) -> u32 {
        // SAFETY: as above.
        unsafe { inl(self.0 + r) }
    }
    pub fn w32(self, r: u16, v: u32) {
        // SAFETY: as above.
        unsafe { outl(self.0 + r, v) }
    }
}

#[repr(C)]
struct Desc {
    addr: u64,
    len: u32,
    flags: u16,
    next: u16,
}

/// One split virtqueue in physically contiguous memory.
pub struct Queue {
    pub index: u16,
    pub size: u16,
    desc: u64,
    avail: u64,
    used: u64,
    last_used: u16,
}

impl Queue {
    /// Allocate and register queue `index` with the device.
    pub fn setup(io: Io, index: u16) -> KResult<Queue> {
        io.w16(REG_QUEUE_SELECT, index);
        let size = io.r16(REG_QUEUE_SIZE);
        if size == 0 {
            return Err(Errno::Inval);
        }
        let n = size as u64;
        let avail_off = 16 * n;
        let used_off = (avail_off + 6 + 2 * n).div_ceil(PAGE_SIZE) * PAGE_SIZE;
        let pages = (used_off + (6 + 8 * n).div_ceil(PAGE_SIZE) * PAGE_SIZE) / PAGE_SIZE;
        let ring = pmm::alloc_contiguous(pages).ok_or(Errno::NoMem)?;
        io.w32(REG_QUEUE_PFN, (ring / PAGE_SIZE) as u32);
        let base = phys_to_virt(ring);
        Ok(Queue {
            index,
            size,
            desc: base,
            avail: base + avail_off,
            used: base + used_off,
            last_used: 0,
        })
    }

    pub fn set_desc(&mut self, i: u16, addr: u64, len: u32, flags: u16, next: u16) {
        assert!(i < self.size);
        // SAFETY: descriptor table entry inside our ring.
        unsafe {
            (self.desc as *mut Desc)
                .add(i as usize)
                .write_volatile(Desc {
                    addr,
                    len,
                    flags,
                    next,
                })
        };
    }

    /// Make descriptor chain `head` available (call `notify` afterwards).
    pub fn push(&mut self, head: u16) {
        // SAFETY: avail ring inside our memory; fences order the entry
        // before the index the device reads.
        unsafe {
            let idx_ptr = (self.avail + 2) as *mut u16;
            let idx = idx_ptr.read_volatile();
            ((self.avail + 4 + 2 * (idx % self.size) as u64) as *mut u16).write_volatile(head);
            fence(Ordering::SeqCst);
            idx_ptr.write_volatile(idx.wrapping_add(1));
            fence(Ordering::SeqCst);
        }
    }

    pub fn notify(&self, io: Io) {
        io.w16(REG_QUEUE_NOTIFY, self.index);
    }

    /// Next completed chain: (head id, bytes written by the device).
    pub fn pop_used(&mut self) -> Option<(u16, u32)> {
        // SAFETY: used ring inside our memory, written by the device.
        unsafe {
            let idx = ((self.used + 2) as *const u16).read_volatile();
            if idx == self.last_used {
                return None;
            }
            fence(Ordering::SeqCst);
            let e = self.used + 4 + 8 * (self.last_used % self.size) as u64;
            let id = (e as *const u32).read_volatile();
            let len = ((e + 4) as *const u32).read_volatile();
            self.last_used = self.last_used.wrapping_add(1);
            Some((id as u16, len))
        }
    }

    /// Allow the device to interrupt us when it uses buffers.
    pub fn enable_interrupts(&mut self) {
        // SAFETY: avail.flags inside our memory.
        unsafe { (self.avail as *mut u16).write_volatile(0) };
    }

    /// Ask the device not to interrupt us (we poll).
    pub fn no_interrupts(&mut self) {
        // SAFETY: avail.flags inside our memory.
        unsafe { (self.avail as *mut u16).write_volatile(1) };
    }
}
