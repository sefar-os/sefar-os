// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Realtek RTL8168/8111 (gigabit) and RTL8101/8102 (fast Ethernet) driver,
//! polled, with C+ mode descriptors (ADR 0028). The commonest wired
//! Ethernet in desktops and laptops besides Intel's.
//!
//! The start follows the order of OpenBSD's re(4); register and bit values
//! are from Realtek's register headers as used by OpenBSD and Linux's
//! r8169 (facts only, no code taken). Linux also loads per-chip PHY
//! settings and firmware; without them most chips still get a link, some
//! may not. QEMU has no RTL8168, so this has not run yet; the chip version
//! is logged to make reports useful.

use super::virtio_net::{MTU, NetDevice};
use crate::errno::{Errno, KResult};
use crate::memory::{PAGE_SIZE, phys_to_virt, pmm, vmm::map_mmio};
use crate::pci;
use crate::sync::{Mutex, SpinLock};
use alloc::sync::Arc;
use alloc::vec::Vec;

const RING: usize = 64;
const BUF: usize = 2048;

const IDR0: u64 = 0x00;
const MAR0: u64 = 0x08;
const TX_DESC: u64 = 0x20;
const CHIP_CMD: u64 = 0x37;
const TX_POLL: u64 = 0x38;
const INTR_MASK: u64 = 0x3C;
const INTR_STATUS: u64 = 0x3E;
const TX_CONFIG: u64 = 0x40;
const RX_CONFIG: u64 = 0x44;
const CFG9346: u64 = 0x50;
const PHY_STATUS: u64 = 0x6C;
const RX_MAX_SIZE: u64 = 0xDA;
const CPLUS_CMD: u64 = 0xE0;
const RX_DESC: u64 = 0xE4;
const MAX_TX_PACKET: u64 = 0xEC;
const MISC: u64 = 0xF0;

const CMD_RESET: u8 = 0x10;
const CMD_RX: u8 = 0x08;
const CMD_TX: u8 = 0x04;

const OWN: u32 = 1 << 31;
const RING_END: u32 = 1 << 30;
const FIRST: u32 = 1 << 29;
const LAST: u32 = 1 << 28;
/// Receive error summary (gigabit layout).
const RX_RES: u32 = 1 << 21;

/// Devices: 10ec:8168 (8111/8168), 8161, 8162, 8167 (8169SC), 8169,
/// 8136 (8101/8102 fast Ethernet). The 2.5 Gb/s 8125 family differs and is
/// not handled.
const IDS: [u16; 6] = [0x8168, 0x8161, 0x8162, 0x8167, 0x8169, 0x8136];

/// The chip version, from TxConfig bits 30-20 (masked), and a name.
fn chip_name(xid: u32) -> &'static str {
    const TABLE: [(u32, u32, &str); 22] = [
        (0x7cf, 0x54b, "RTL8168fp/8117"),
        (0x7cf, 0x54a, "RTL8168fp"),
        (0x7cf, 0x502, "RTL8168ep/8111ep"),
        (0x7cf, 0x541, "RTL8168h/8111h"),
        (0x7cf, 0x6c0, "RTL8168M"),
        (0x7cf, 0x5c8, "RTL8411b"),
        (0x7cf, 0x509, "RTL8168gu/8111gu"),
        (0x7cf, 0x4c0, "RTL8168g/8111g"),
        (0x7c8, 0x488, "RTL8411"),
        (0x7cf, 0x481, "RTL8168f/8111f"),
        (0x7cf, 0x480, "RTL8168f/8111f"),
        (0x7c8, 0x2c8, "RTL8168evl/8111evl"),
        (0x7c8, 0x2c0, "RTL8168e/8111e"),
        (0x7c8, 0x280, "RTL8168d/8111d"),
        (0x7cf, 0x28a, "RTL8168dp/8111dp"),
        (0x7c8, 0x3c8, "RTL8168cp/8111cp"),
        (0x7c8, 0x3c0, "RTL8168c/8111c"),
        (0x7c8, 0x380, "RTL8168b/8111b"),
        (0x7c8, 0x448, "RTL8106e"),
        (0x7c8, 0x440, "RTL8402"),
        (0x7c8, 0x408, "RTL8105e"),
        (0x7c8, 0x340, "RTL8101e/8102e"),
    ];
    TABLE
        .iter()
        .find(|(m, v, _)| xid & m == *v)
        .map_or("unknown Realtek", |(_, _, n)| n)
}

/// 8168g and later gate the receiver after reset (RXDV_GATED) until the
/// driver opens it.
fn rxdv_gated(xid: u32) -> bool {
    matches!(
        xid & 0x7cf,
        0x4c0 | 0x509 | 0x5c8 | 0x541 | 0x6c0 | 0x502 | 0x54a | 0x54b
    )
}

struct Rings {
    rx_desc: u64, // virtual
    tx_desc: u64,
    rx_buf: u64, // physical
    tx_buf: u64,
    rx_next: usize,
    tx_next: usize,
}

pub struct Rtl8168 {
    regs: u64,
    mac: [u8; 6],
    pub xid: u32,
    rings: Mutex<Rings>,
}

fn delay_us(us: u64) {
    let end = crate::time::now_us() + us;
    while crate::time::now_us() < end {
        core::hint::spin_loop();
    }
}

impl Rtl8168 {
    fn r8(&self, r: u64) -> u8 {
        // SAFETY: inside the mapped 256-byte register window.
        unsafe { ((self.regs + r) as *const u8).read_volatile() }
    }
    fn w8(&self, r: u64, v: u8) {
        // SAFETY: as above.
        unsafe { ((self.regs + r) as *mut u8).write_volatile(v) }
    }
    fn w16(&self, r: u64, v: u16) {
        // SAFETY: as above.
        unsafe { ((self.regs + r) as *mut u16).write_volatile(v) }
    }
    fn r32(&self, r: u64) -> u32 {
        // SAFETY: as above.
        unsafe { ((self.regs + r) as *const u32).read_volatile() }
    }
    fn w32(&self, r: u64, v: u32) {
        // SAFETY: as above.
        unsafe { ((self.regs + r) as *mut u32).write_volatile(v) }
    }

    fn init(dev: &pci::Device) -> KResult<Rtl8168> {
        pci::enable_mmio(dev);
        // The registers are memory BAR 2 on PCIe chips (BAR 0 is I/O),
        // BAR 1 on the older PCI ones.
        let bar = pci::mem_bar(dev, 2)
            .filter(|&b| b != 0)
            .or_else(|| pci::mem_bar(dev, 1).filter(|&b| b != 0))
            .ok_or(Errno::Inval)?;
        let mut nic = Rtl8168 {
            regs: map_mmio(bar, 0x100),
            mac: [0; 6],
            xid: 0,
            rings: Mutex::new(Rings {
                rx_desc: 0,
                tx_desc: 0,
                rx_buf: 0,
                tx_buf: 0,
                rx_next: 0,
                tx_next: 0,
            }),
        };
        if nic.r32(TX_CONFIG) == u32::MAX {
            return Err(Errno::Io); // nothing answers
        }
        nic.xid = (nic.r32(TX_CONFIG) >> 20) & 0x7cf;
        nic.w16(INTR_MASK, 0);
        nic.w16(INTR_STATUS, 0xFFFF);
        // Reset: at most 100 x 100 us.
        nic.w8(CHIP_CMD, CMD_RESET);
        for _ in 0..100 {
            delay_us(100);
            if nic.r8(CHIP_CMD) & CMD_RESET == 0 {
                break;
            }
        }
        if nic.r8(CHIP_CMD) & CMD_RESET != 0 {
            return Err(Errno::Io);
        }
        // The address the chip loaded from its EEPROM or eFuse.
        for i in 0..6 {
            nic.mac[i] = nic.r8(IDR0 + i as u64);
        }

        let desc_pages = (RING as u64 * 16).div_ceil(PAGE_SIZE);
        let buf_pages = (RING * BUF) as u64 / PAGE_SIZE;
        let rx_desc = pmm::alloc_contiguous(desc_pages).ok_or(Errno::NoMem)?;
        let tx_desc = pmm::alloc_contiguous(desc_pages).ok_or(Errno::NoMem)?;
        let rx_buf = pmm::alloc_contiguous(buf_pages).ok_or(Errno::NoMem)?;
        let tx_buf = pmm::alloc_contiguous(buf_pages).ok_or(Errno::NoMem)?;
        for i in 0..RING {
            let end = if i == RING - 1 { RING_END } else { 0 };
            // SAFETY: descriptor i of the freshly allocated rings.
            unsafe {
                let r = (phys_to_virt(rx_desc) + i as u64 * 16) as *mut u32;
                r.add(1).write_volatile(0);
                (r.add(2) as *mut u64).write_volatile(rx_buf + (i * BUF) as u64);
                r.write_volatile(OWN | end | BUF as u32);
                let t = (phys_to_virt(tx_desc) + i as u64 * 16) as *mut u32;
                t.add(1).write_volatile(0);
                (t.add(2) as *mut u64).write_volatile(tx_buf + (i * BUF) as u64);
                t.write_volatile(end); // ours (OWN clear)
            }
        }

        // Configuration registers writable.
        nic.w8(CFG9346, 0xC0);
        // C+ mode: transmit and receive on, PCI multiple read/write.
        nic.w16(CPLUS_CMD, 0x0001 | 0x0002 | 0x0008);
        nic.w16(RX_MAX_SIZE, BUF as u16);
        // Early transmit off: whole frames only.
        nic.w8(MAX_TX_PACKET, 0x3F);
        nic.w32(TX_DESC, tx_desc as u32);
        nic.w32(TX_DESC + 4, (tx_desc >> 32) as u32);
        nic.w32(RX_DESC, rx_desc as u32);
        nic.w32(RX_DESC + 4, (rx_desc >> 32) as u32);
        if rxdv_gated(nic.xid) {
            nic.w32(MISC, nic.r32(MISC) & !(1 << 19));
        }
        nic.w8(CHIP_CMD, CMD_TX | CMD_RX);
        // Transmit: standard inter-frame gap, unlimited DMA burst.
        nic.w32(TX_CONFIG, 0x0300_0700);
        // Receive: our address, broadcast, multicast; DMA burst unlimited;
        // the old 8168b also wants "no FIFO threshold".
        let fifo = if nic.xid & 0x7c8 == 0x380 {
            0xE000
        } else {
            0xC000
        };
        nic.w32(RX_CONFIG, fifo | 0x0700 | 0x08 | 0x04 | 0x02);
        nic.w32(MAR0, u32::MAX);
        nic.w32(MAR0 + 4, u32::MAX);
        nic.w8(CFG9346, 0x00);
        nic.w16(INTR_STATUS, 0xFFFF);
        nic.rings = Mutex::new(Rings {
            rx_desc: phys_to_virt(rx_desc),
            tx_desc: phys_to_virt(tx_desc),
            rx_buf,
            tx_buf,
            rx_next: 0,
            tx_next: 0,
        });
        Ok(nic)
    }
}

impl NetDevice for Rtl8168 {
    fn mac(&self) -> [u8; 6] {
        self.mac
    }

    fn link(&self) -> Option<bool> {
        Some(self.r8(PHY_STATUS) & 0x02 != 0)
    }

    fn send(&self, frame: &[u8]) -> KResult<()> {
        if frame.len() > MTU + 14 {
            return Err(Errno::Inval);
        }
        let mut r = self.rings.lock();
        let i = r.tx_next;
        let d = (r.tx_desc + i as u64 * 16) as *mut u32;
        let mut spins = 0u32;
        // SAFETY: descriptor i of our TX ring; OWN cleared by the chip.
        while unsafe { d.read_volatile() } & OWN != 0 {
            spins += 1;
            if spins > 10_000_000 {
                return Err(Errno::Io);
            }
            core::hint::spin_loop();
        }
        let end = if i == RING - 1 { RING_END } else { 0 };
        // SAFETY: the buffer and descriptor are ours (OWN clear).
        unsafe {
            core::ptr::copy_nonoverlapping(
                frame.as_ptr(),
                phys_to_virt(r.tx_buf + (i * BUF) as u64) as *mut u8,
                frame.len(),
            );
            // Short frames are padded by us: the chip does not.
            let len = frame.len().max(60);
            if len > frame.len() {
                core::ptr::write_bytes(
                    phys_to_virt(r.tx_buf + (i * BUF) as u64 + frame.len() as u64) as *mut u8,
                    0,
                    len - frame.len(),
                );
            }
            d.add(1).write_volatile(0);
            core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
            // OWN last, so the chip sees a complete descriptor.
            d.write_volatile(OWN | end | FIRST | LAST | len as u32);
        }
        r.tx_next = (i + 1) % RING;
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        self.w8(TX_POLL, 0x40); // normal priority queue
        Ok(())
    }

    fn recv(&self) -> Option<Vec<u8>> {
        let mut r = self.rings.lock();
        loop {
            let i = r.rx_next;
            let d = (r.rx_desc + i as u64 * 16) as *mut u32;
            // SAFETY: descriptor i of our RX ring; OWN cleared by the chip.
            let st = unsafe { d.read_volatile() };
            if st & OWN != 0 {
                return None;
            }
            // The length includes the 4-byte CRC.
            let len = (st & 0x3FFF) as usize;
            let good = st & (FIRST | LAST) == FIRST | LAST
                && st & RX_RES == 0
                && (18..=BUF).contains(&len);
            let frame = good.then(|| {
                let mut f = alloc::vec![0u8; len - 4];
                // SAFETY: the chip finished this buffer (OWN clear).
                unsafe {
                    core::ptr::copy_nonoverlapping(
                        phys_to_virt(r.rx_buf + (i * BUF) as u64) as *const u8,
                        f.as_mut_ptr(),
                        len - 4,
                    );
                }
                f
            });
            let end = if i == RING - 1 { RING_END } else { 0 };
            // SAFETY: hand descriptor i back to the chip.
            unsafe { d.write_volatile(OWN | end | BUF as u32) };
            r.rx_next = (i + 1) % RING;
            if let Some(f) = frame {
                return Some(f);
            }
            // A bad frame: dropped, try the next.
        }
    }
}

/// Realtek cards found at boot.
pub static DEVICES: SpinLock<Vec<Arc<Rtl8168>>> = SpinLock::new(Vec::new());

pub fn probe(devs: &[pci::Device]) -> Option<Arc<dyn NetDevice>> {
    let mut first: Option<Arc<dyn NetDevice>> = None;
    for d in devs
        .iter()
        .filter(|d| d.vendor == 0x10EC && IDS.contains(&d.device))
    {
        match Rtl8168::init(d) {
            Ok(n) => {
                let m = n.mac;
                crate::kprintln!(
                    "[net] {} ({:04x}, version {:#05x}): MAC {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}, link {}, polled",
                    chip_name(n.xid),
                    d.device,
                    n.xid,
                    m[0],
                    m[1],
                    m[2],
                    m[3],
                    m[4],
                    m[5],
                    if n.link() == Some(true) {
                        "up"
                    } else {
                        "not yet up"
                    }
                );
                let n = Arc::new(n);
                DEVICES.lock().push(n.clone());
                if first.is_none() {
                    first = Some(n);
                }
            }
            Err(e) => crate::kprintln!(
                "[net] Realtek {:04x} at {:02x}:{:02x}: init failed {:?}",
                d.device,
                d.bus,
                d.dev,
                e
            ),
        }
    }
    first
}
