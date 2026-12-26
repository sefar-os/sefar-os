// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Intel gigabit Ethernet driver, polled, with legacy descriptors (ADR
//! 0028). Three families share the register interface:
//! - classic 8254x (QEMU's `e1000`, 82540EM);
//! - 82574/82583 (QEMU's `e1000e`);
//! - PCH LAN, the MAC inside Intel chipsets with an I217/I218/I219 PHY
//!   (most Intel desktops and laptops since 2013): the management engine
//!   may hold the PHY in ultra-low-power mode, the reset includes the PHY,
//!   and a few chipset bits must be set. Not tested on hardware yet.
//!
//! Register values come from Intel's documentation as used by OpenBSD's
//! em(4) and Linux's e1000e (facts only, no code taken).

use super::virtio_net::{MTU, NetDevice};
use crate::errno::{Errno, KResult};
use crate::memory::{PAGE_SIZE, phys_to_virt, pmm, vmm::map_mmio};
use crate::pci;
use crate::sync::{Mutex, SpinLock};
use alloc::sync::Arc;
use alloc::vec::Vec;

const RING: usize = 64;
const BUF: usize = 2048;

const CTRL: u64 = 0x0000;
const STATUS: u64 = 0x0008;
const EECD: u64 = 0x0010;
const EERD: u64 = 0x0014;
const CTRL_EXT: u64 = 0x0018;
const IOSFPC: u64 = 0x0F28;
const TXDCTL: u64 = 0x3828;
const TARC0: u64 = 0x3840;
const TARC1: u64 = 0x3940;
const H2ME: u64 = 0x5B50;
const FWSM: u64 = 0x5B54;
const IMC: u64 = 0x00D8;
const RCTL: u64 = 0x0100;
const TCTL: u64 = 0x0400;
const TIPG: u64 = 0x0410;
const RDBAL: u64 = 0x2800;
const RDLEN: u64 = 0x2808;
const RDH: u64 = 0x2810;
const RDT: u64 = 0x2818;
const TDBAL: u64 = 0x3800;
const TDLEN: u64 = 0x3808;
const TDH: u64 = 0x3810;
const TDT: u64 = 0x3818;
const MTA: u64 = 0x5200;
const RAL0: u64 = 0x5400;
const RAH0: u64 = 0x5404;

const DESC_DD: u8 = 1;

struct Rings {
    rx_desc: u64, // virtual
    tx_desc: u64,
    rx_buf: u64, // physical
    tx_buf: u64,
    rx_next: usize,
    tx_next: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Classic,
    /// 82574L/LA, 82583V.
    E82574,
    /// PCH LAN (I217, I218, I219); `spt`: the first I219 generation, which
    /// needs the transmit arbitration fix of the I218/I219 specification
    /// update (1.5.4.5).
    Pch {
        spt: bool,
    },
}

const CLASSIC: [u16; 9] = [
    0x100E, 0x100F, 0x1004, 0x100C, 0x1015, 0x1016, 0x1017, 0x101E, 0x107C,
];
const E82574: [u16; 3] = [0x10D3, 0x10F6, 0x150C];
/// I219 of the Sunrise Point generation (and Lewisburg).
const PCH_SPT: [u16; 9] = [
    0x156F, 0x1570, 0x15B7, 0x15B8, 0x15B9, 0x15D7, 0x15D8, 0x15E3, 0x15D6,
];
/// I217, I218 and the later I219 generations (Cannon Point to Nova Lake).
const PCH_OTHER: [u16; 52] = [
    0x153A, 0x153B, 0x155A, 0x1559, 0x15A0, 0x15A1, 0x15A2, 0x15A3, // I217, I218
    0x15BD, 0x15BE, 0x15BB, 0x15BC, 0x15DF, 0x15E0, 0x15E1, 0x15E2, // CNP, ICP
    0x0D4E, 0x0D4F, 0x0D4C, 0x0D4D, 0x0D53, 0x0D55, // CMP
    0x15FB, 0x15FC, 0x15F9, 0x15FA, 0x15F4, 0x15F5, // TGP
    0x1A1E, 0x1A1F, 0x1A1C, 0x1A1D, 0x0DC7, 0x0DC8, 0x0DC5, 0x0DC6, // ADP, RPL
    0x550A, 0x550B, 0x550C, 0x550D, 0x550E, 0x550F, 0x5510, 0x5511, // MTP, LNP
    0x57A0, 0x57A1, 0x57B3, 0x57B4, 0x57B7, 0x57B8, 0x57B9, 0x57BA, // ARL, PTP, NVL
];

/// Which family an Intel device id belongs to, if it is one of ours.
pub fn family_of(device: u16) -> Option<Family> {
    if CLASSIC.contains(&device) {
        Some(Family::Classic)
    } else if E82574.contains(&device) {
        Some(Family::E82574)
    } else if PCH_SPT.contains(&device) {
        Some(Family::Pch { spt: true })
    } else if PCH_OTHER.contains(&device) {
        Some(Family::Pch { spt: false })
    } else {
        None
    }
}

/// Busy-wait (drivers start before the scheduler).
fn delay_us(us: u64) {
    let end = crate::time::now_us() + us;
    while crate::time::now_us() < end {
        core::hint::spin_loop();
    }
}

pub struct E1000 {
    regs: u64,
    mac: [u8; 6],
    pub family: Family,
    rings: Mutex<Rings>,
}

impl E1000 {
    fn rd(&self, r: u64) -> u32 {
        // SAFETY: inside the mapped 128 KiB register window.
        unsafe { ((self.regs + r) as *const u32).read_volatile() }
    }
    fn wr(&self, r: u64, v: u32) {
        // SAFETY: as above.
        unsafe { ((self.regs + r) as *mut u32).write_volatile(v) }
    }

    fn eeprom(&self, word: u32) -> Option<u16> {
        self.wr(EERD, (word << 8) | 1);
        for _ in 0..100_000 {
            let v = self.rd(EERD);
            if v & (1 << 4) != 0 {
                return Some((v >> 16) as u16);
            }
        }
        None
    }

    /// PCH: ask the management engine to take the PHY out of
    /// ultra-low-power mode (it enters it with no cable or when the system
    /// slept). Without the engine, the PHY's own registers would have to be
    /// changed (not done; logged).
    fn pch_leave_ulp(&self) {
        const FW_VALID: u32 = 0x8000;
        const ULP_CFG_DONE: u32 = 0x400;
        const ULP: u32 = 0x800;
        const ENFORCE: u32 = 0x1000;
        if self.rd(FWSM) & FW_VALID == 0 {
            crate::kprintln!("[net] e1000: no management firmware; PHY low-power exit not done");
            return;
        }
        self.wr(H2ME, (self.rd(H2ME) & !ULP) | ENFORCE);
        // The engine clears "configuration done" when it has finished
        // (up to 2.5 s).
        for _ in 0..250 {
            if self.rd(FWSM) & ULP_CFG_DONE == 0 {
                break;
            }
            delay_us(10_000);
        }
        if self.rd(FWSM) & ULP_CFG_DONE != 0 {
            crate::kprintln!("[net] e1000: PHY did not leave low-power mode");
        }
        self.wr(H2ME, self.rd(H2ME) & !ENFORCE);
    }

    /// Reset the MAC (and on PCH the PHY with it), as each family needs.
    fn reset(&self) {
        const RST: u32 = 1 << 26;
        const PHY_RST: u32 = 1 << 31;
        self.wr(IMC, u32::MAX);
        self.wr(RCTL, 0);
        self.wr(TCTL, 1 << 3); // pad short packets, everything else off
        delay_us(10_000);
        match self.family {
            Family::Pch { .. } => {
                // The PHY may be reset only when the engine allows it.
                const RSPCIPHY: u32 = 0x40;
                let mut ctrl = self.rd(CTRL) | RST;
                if self.rd(FWSM) & RSPCIPHY != 0 {
                    ctrl |= PHY_RST;
                }
                // No read straight after: that can hang this hardware.
                self.wr(CTRL, ctrl);
                delay_us(20_000);
                // LAN_INIT_DONE: the MAC has loaded its configuration.
                for _ in 0..1500 {
                    if self.rd(STATUS) & 0x200 != 0 {
                        break;
                    }
                    delay_us(100);
                }
                self.wr(STATUS, self.rd(STATUS) & !0x200);
            }
            _ => {
                self.wr(CTRL, self.rd(CTRL) | RST);
                for _ in 0..1000 {
                    delay_us(10);
                    if self.rd(CTRL) & RST == 0 {
                        break;
                    }
                }
                if self.family == Family::E82574 {
                    // Wait for the EEPROM to be read again (10 ms at most).
                    for _ in 0..100 {
                        if self.rd(EECD) & 0x200 != 0 {
                            break;
                        }
                        delay_us(100);
                    }
                }
            }
        }
        self.wr(IMC, u32::MAX);
        let _ = self.rd(0x00C0); // ICR: clear anything pending
    }

    /// Chipset bits the PCH family needs (Linux sets the same).
    fn pch_bits(&self, spt: bool) {
        self.wr(CTRL_EXT, self.rd(CTRL_EXT) | 1 << 22 | 1 << 20);
        self.wr(TXDCTL, self.rd(TXDCTL) | 1 << 22);
        self.wr(
            TARC0,
            self.rd(TARC0) | 1 << 23 | 1 << 24 | 1 << 26 | 1 << 27,
        );
        // TCTL's MULR is off: bit 28 of TARC1 set.
        self.wr(
            TARC1,
            self.rd(TARC1) | 1 << 24 | 1 << 26 | 1 << 28 | 1 << 30,
        );
        if spt {
            // Specification update 1.5.4.5: transmit arbitration.
            self.wr(IOSFPC, self.rd(IOSFPC) | 0x0001_0000);
            self.wr(TARC0, (self.rd(TARC0) & !(3 << 28)) | 1 << 29);
        }
    }

    fn init(dev: &pci::Device, family: Family) -> KResult<E1000> {
        pci::enable_mmio(dev);
        let bar = pci::mem_bar(dev, 0).ok_or(Errno::Inval)?;
        let mut nic = E1000 {
            regs: map_mmio(bar, 0x20000),
            mac: [0; 6],
            family,
            rings: Mutex::new(empty_rings()),
        };
        if matches!(family, Family::Pch { .. }) {
            nic.pch_leave_ulp();
        }
        nic.reset();
        if let Family::Pch { spt } = family {
            nic.pch_bits(spt);
        }
        // Link up, auto speed; clear link reset, PHY reset, invert loss-of-signal.
        nic.wr(
            CTRL,
            (nic.rd(CTRL) | 1 << 6 | 1 << 5) & !(1 << 3 | 1 << 31 | 1 << 7),
        );

        let (ral, rah) = (nic.rd(RAL0), nic.rd(RAH0));
        if rah & 1 << 31 != 0 {
            nic.mac[..4].copy_from_slice(&ral.to_le_bytes());
            nic.mac[4..].copy_from_slice(&(rah as u16).to_le_bytes());
        } else if matches!(family, Family::Pch { .. }) {
            // The address lives in the chipset's flash, which the MAC loads
            // into RAL0/RAH0 at reset; reading the flash is not done.
            return Err(Errno::Io);
        } else {
            for i in 0..3 {
                let w = nic.eeprom(i).ok_or(Errno::Io)?;
                nic.mac[2 * i as usize..2 * i as usize + 2].copy_from_slice(&w.to_le_bytes());
            }
            let m = nic.mac;
            nic.wr(RAL0, u32::from_le_bytes([m[0], m[1], m[2], m[3]]));
            nic.wr(RAH0, u16::from_le_bytes([m[4], m[5]]) as u32 | 1 << 31);
        }
        for i in 0..128 {
            nic.wr(MTA + 4 * i, 0);
        }

        let desc_pages = (RING as u64 * 16).div_ceil(PAGE_SIZE);
        let buf_pages = (RING * BUF) as u64 / PAGE_SIZE;
        let rx_desc = pmm::alloc_contiguous(desc_pages).ok_or(Errno::NoMem)?;
        let tx_desc = pmm::alloc_contiguous(desc_pages).ok_or(Errno::NoMem)?;
        let rx_buf = pmm::alloc_contiguous(buf_pages).ok_or(Errno::NoMem)?;
        let tx_buf = pmm::alloc_contiguous(buf_pages).ok_or(Errno::NoMem)?;
        for i in 0..RING {
            // SAFETY: descriptor i inside the freshly allocated ring.
            unsafe {
                let d = (phys_to_virt(rx_desc) + i as u64 * 16) as *mut u64;
                d.write_volatile(rx_buf + (i * BUF) as u64);
                d.add(1).write_volatile(0);
                let t = (phys_to_virt(tx_desc) + i as u64 * 16) as *mut u8;
                (t as *mut u64).write_volatile(tx_buf + (i * BUF) as u64);
                t.add(12).write_volatile(DESC_DD); // free
            }
        }
        nic.wr(RDBAL, rx_desc as u32);
        nic.wr(RDBAL + 4, (rx_desc >> 32) as u32);
        nic.wr(RDLEN, (RING * 16) as u32);
        nic.wr(RDH, 0);
        nic.wr(RDT, RING as u32 - 1);
        // Enable, accept broadcast, strip CRC, 2 KiB buffers.
        nic.wr(RCTL, 1 << 1 | 1 << 15 | 1 << 26);
        nic.wr(TDBAL, tx_desc as u32);
        nic.wr(TDBAL + 4, (tx_desc >> 32) as u32);
        nic.wr(TDLEN, (RING * 16) as u32);
        nic.wr(TDH, 0);
        nic.wr(TDT, 0);
        // Enable, pad short packets, collision threshold/distance.
        nic.wr(TCTL, 1 << 1 | 1 << 3 | 0x0F << 4 | 0x40 << 12);
        nic.wr(TIPG, 0x0060_200A);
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

fn empty_rings() -> Rings {
    Rings {
        rx_desc: 0,
        tx_desc: 0,
        rx_buf: 0,
        tx_buf: 0,
        rx_next: 0,
        tx_next: 0,
    }
}

impl NetDevice for E1000 {
    fn mac(&self) -> [u8; 6] {
        self.mac
    }

    fn send(&self, frame: &[u8]) -> KResult<()> {
        if frame.len() > MTU + 14 {
            return Err(Errno::Inval);
        }
        let mut r = self.rings.lock();
        let i = r.tx_next;
        let d = (r.tx_desc + i as u64 * 16) as *mut u8;
        // Wait until the card has finished with this descriptor.
        let mut spins = 0u32;
        // SAFETY: descriptor i of our TX ring; status written by the card.
        while unsafe { d.add(12).read_volatile() } & DESC_DD == 0 {
            spins += 1;
            if spins > 10_000_000 {
                return Err(Errno::Io);
            }
            core::hint::spin_loop();
        }
        // SAFETY: the buffer and descriptor are free (DD set) and ours.
        unsafe {
            core::ptr::copy_nonoverlapping(
                frame.as_ptr(),
                phys_to_virt(r.tx_buf + (i * BUF) as u64) as *mut u8,
                frame.len(),
            );
            (d.add(8) as *mut u16).write_volatile(frame.len() as u16);
            d.add(11).write_volatile(0b1011); // EOP | IFCS | RS
            d.add(12).write_volatile(0);
        }
        r.tx_next = (i + 1) % RING;
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        self.wr(TDT, r.tx_next as u32);
        Ok(())
    }

    fn link(&self) -> Option<bool> {
        Some(self.rd(STATUS) & 2 != 0)
    }

    fn recv(&self) -> Option<Vec<u8>> {
        let mut r = self.rings.lock();
        let i = r.rx_next;
        let d = (r.rx_desc + i as u64 * 16) as *mut u8;
        // SAFETY: descriptor i of our RX ring; status written by the card.
        if unsafe { d.add(12).read_volatile() } & DESC_DD == 0 {
            return None;
        }
        // SAFETY: the card finished this buffer (DD set).
        let frame = unsafe {
            let len = ((d.add(8) as *const u16).read_volatile() as usize).min(BUF);
            let mut f = alloc::vec![0u8; len];
            core::ptr::copy_nonoverlapping(
                phys_to_virt(r.rx_buf + (i * BUF) as u64) as *const u8,
                f.as_mut_ptr(),
                len,
            );
            d.add(12).write_volatile(0);
            f
        };
        r.rx_next = (i + 1) % RING;
        self.wr(RDT, i as u32); // hand the buffer back
        Some(frame)
    }
}

/// e1000 cards found at boot (also usable when not the main NIC, e.g. tests).
pub static DEVICES: SpinLock<Vec<Arc<E1000>>> = SpinLock::new(Vec::new());

/// Initialise every Intel card of the three families.
pub fn probe(devs: &[pci::Device]) -> Option<Arc<dyn NetDevice>> {
    let mut first: Option<Arc<dyn NetDevice>> = None;
    for (d, family) in devs
        .iter()
        .filter(|d| d.vendor == 0x8086)
        .filter_map(|d| Some((d, family_of(d.device)?)))
    {
        match E1000::init(d, family) {
            Ok(n) => {
                let m = n.mac;
                crate::kprintln!(
                    "[net] e1000 ({:04x}, {:?}): MAC {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}, link {}, polled",
                    d.device,
                    family,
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
                "[net] e1000 at {:02x}:{:02x}: init failed {:?}",
                d.bus,
                d.dev,
                e
            ),
        }
    }
    first
}
