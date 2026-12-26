// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! VirtIO network device (legacy PCI interface), polled.

use super::virtio::*;
use crate::errno::{Errno, KResult};
use crate::memory::{PAGE_SIZE, phys_to_virt, pmm};
use crate::pci;
use crate::sync::Mutex;
use alloc::sync::Arc;
use alloc::vec::Vec;

const DEVICE_LEGACY_NET: u16 = 0x1000;
const FEATURE_MAC: u32 = 1 << 5;
const HDR: usize = 10; // virtio_net_hdr without mergeable buffers
const BUF: usize = 2048;
const SLOTS: u16 = 64;
pub const MTU: usize = 1500;

pub trait NetDevice: Send + Sync {
    fn mac(&self) -> [u8; 6];
    /// Does the device raise an interrupt when frames arrive?
    fn has_interrupts(&self) -> bool {
        false
    }
    /// Send one Ethernet frame (without FCS).
    fn send(&self, frame: &[u8]) -> KResult<()>;
    /// Next received frame, if any.
    fn recv(&self) -> Option<Vec<u8>>;
    /// Is a cable connected with a link partner? None: not known.
    fn link(&self) -> Option<bool> {
        None
    }
    /// Changes when the device joins another network (Wi-Fi), so the
    /// stack asks DHCP again.
    fn network_id(&self) -> u64 {
        0
    }
}

struct Rings {
    rx: Queue,
    tx: Queue,
    rx_buf: u64, // phys, SLOTS * BUF
    tx_buf: u64,
    tx_next: u16,
    tx_in_flight: u16,
}

pub struct VirtioNet {
    io: Io,
    mac: [u8; 6],
    interrupts: bool,
    rings: Mutex<Rings>,
}

impl VirtioNet {
    fn init(dev: &pci::Device) -> KResult<Self> {
        let bar0 = pci::bar(dev, 0);
        if bar0 & 1 == 0 {
            return Err(Errno::Inval);
        }
        pci::enable(dev);
        let io = Io((bar0 & !3) as u16);
        io.w8(REG_STATUS, 0);
        io.w8(REG_STATUS, STATUS_ACK | STATUS_DRIVER);
        let features = io.r32(REG_DEVICE_FEATURES);
        io.w32(REG_GUEST_FEATURES, features & FEATURE_MAC);
        let mut mac = [0u8; 6];
        for (i, m) in mac.iter_mut().enumerate() {
            *m = io.r8(REG_CONFIG + i as u16);
        }

        let mut rx = Queue::setup(io, 0)?;
        let mut tx = Queue::setup(io, 1)?;
        let pages = (SLOTS as u64 * BUF as u64).div_ceil(PAGE_SIZE);
        let rx_buf = pmm::alloc_contiguous(pages).ok_or(Errno::NoMem)?;
        let tx_buf = pmm::alloc_contiguous(pages).ok_or(Errno::NoMem)?;
        rx.no_interrupts();
        tx.no_interrupts();
        for i in 0..SLOTS.min(rx.size) {
            rx.set_desc(i, rx_buf + i as u64 * BUF as u64, BUF as u32, DESC_WRITE, 0);
            rx.push(i);
        }
        // MSI-X: receive interrupts on VECTOR_NET (falls back to polling).
        let mut interrupts = false;
        if pci::enable_msix(dev, crate::arch::apic::VECTOR_NET) {
            io.w16(REG_MSIX_CONFIG, NO_VECTOR);
            io.w16(REG_QUEUE_SELECT, 0);
            io.w16(REG_MSIX_QUEUE, 0);
            interrupts = io.r16(REG_MSIX_QUEUE) == 0;
            io.w16(REG_QUEUE_SELECT, 1);
            io.w16(REG_MSIX_QUEUE, NO_VECTOR);
            if interrupts {
                rx.enable_interrupts();
            }
        }
        io.w8(REG_STATUS, STATUS_ACK | STATUS_DRIVER | STATUS_DRIVER_OK);
        rx.notify(io);
        Ok(Self {
            io,
            mac,
            interrupts,
            rings: Mutex::new(Rings {
                rx,
                tx,
                rx_buf,
                tx_buf,
                tx_next: 0,
                tx_in_flight: 0,
            }),
        })
    }
}

impl NetDevice for VirtioNet {
    fn mac(&self) -> [u8; 6] {
        self.mac
    }

    fn has_interrupts(&self) -> bool {
        self.interrupts
    }

    fn send(&self, frame: &[u8]) -> KResult<()> {
        if frame.len() > MTU + 14 {
            return Err(Errno::Inval);
        }
        let mut r = self.rings.lock();
        let slots = SLOTS.min(r.tx.size);
        // Reclaim finished transmissions; wait if every slot is busy.
        loop {
            while r.tx.pop_used().is_some() {
                r.tx_in_flight -= 1;
            }
            if r.tx_in_flight < slots {
                break;
            }
            core::hint::spin_loop();
        }
        let i = r.tx_next;
        r.tx_next = (i + 1) % slots;
        let phys = r.tx_buf + i as u64 * BUF as u64;
        // SAFETY: slot `i` is not in flight; the buffer is ours (HHDM).
        unsafe {
            let p = phys_to_virt(phys) as *mut u8;
            core::ptr::write_bytes(p, 0, HDR);
            core::ptr::copy_nonoverlapping(frame.as_ptr(), p.add(HDR), frame.len());
        }
        r.tx.set_desc(i, phys, (HDR + frame.len()) as u32, 0, 0);
        r.tx.push(i);
        r.tx_in_flight += 1;
        r.tx.notify(self.io);
        Ok(())
    }

    fn recv(&self) -> Option<Vec<u8>> {
        let mut r = self.rings.lock();
        let (id, len) = r.rx.pop_used()?;
        let len = (len as usize).clamp(HDR, BUF);
        let phys = r.rx_buf + id as u64 * BUF as u64;
        let mut frame = alloc::vec![0u8; len - HDR];
        // SAFETY: the device finished writing this buffer.
        unsafe {
            core::ptr::copy_nonoverlapping(
                (phys_to_virt(phys) as *const u8).add(HDR),
                frame.as_mut_ptr(),
                len - HDR,
            )
        };
        r.rx.push(id); // give the buffer back
        r.rx.notify(self.io);
        Some(frame)
    }
}

pub fn probe(devs: &[pci::Device]) -> Option<Arc<dyn NetDevice>> {
    let d = devs
        .iter()
        .find(|d| d.vendor == 0x1AF4 && d.device == DEVICE_LEGACY_NET)?;
    match VirtioNet::init(d) {
        Ok(n) => {
            let m = n.mac;
            crate::kprintln!(
                "[net] virtio-net: MAC {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}, {}",
                m[0],
                m[1],
                m[2],
                m[3],
                m[4],
                m[5],
                if n.has_interrupts() {
                    "MSI-X interrupts"
                } else {
                    "polled"
                }
            );
            Some(Arc::new(n))
        }
        Err(e) => {
            crate::kprintln!("[net] virtio-net init failed: {:?}", e);
            None
        }
    }
}
