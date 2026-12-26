// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! DesignWare I2C controller, master mode, polled (ADR 0029). The I2C
//! controller of Intel's chipsets (LPSS, on PCI) and AMD's (described in
//! ACPI), which laptop touchpads are on.
//!
//! Register values from Synopsys' documentation as used by OpenBSD's
//! dwiic(4) (facts only). Not tested on hardware yet: QEMU has none.

use crate::sync::Mutex;
use hid::Error;

const CON: u64 = 0x00;
const TAR: u64 = 0x04;
const DATA_CMD: u64 = 0x10;
const SS_SCL_HCNT: u64 = 0x14;
const SS_SCL_LCNT: u64 = 0x18;
const FS_SCL_HCNT: u64 = 0x1C;
const FS_SCL_LCNT: u64 = 0x20;
const INTR_MASK: u64 = 0x30;
const RAW_INTR_STAT: u64 = 0x34;
const RX_TL: u64 = 0x38;
const TX_TL: u64 = 0x3C;
const CLR_INTR: u64 = 0x40;
const ENABLE: u64 = 0x6C;
const STATUS: u64 = 0x70;
const TXFLR: u64 = 0x74;
const RXFLR: u64 = 0x78;
const SDA_HOLD: u64 = 0x7C;
const ENABLE_STATUS: u64 = 0x9C;
const COMP_PARAM_1: u64 = 0xF4;
const COMP_VERSION: u64 = 0xF8;
const COMP_TYPE: u64 = 0xFC;
/// Intel LPSS private registers next to the controller's.
const LPSS_RESETS: u64 = 0x204;
const LPSS_CAPS: u64 = 0x2FC;

const DW_TYPE: u32 = 0x4457_0140;
const CMD_READ: u32 = 0x100;
const CMD_STOP: u32 = 0x200;
const CMD_RESTART: u32 = 0x400;
const INTR_TX_ABRT: u32 = 0x40;
const INTR_STOP_DET: u32 = 0x200;

/// Timing from ACPI's SSCN/FMCN (high count, low count, SDA hold).
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub standard: Option<(u32, u32)>,
    pub fast: Option<(u32, u32, u32)>,
}

pub struct Controller {
    regs: u64,
    tx_depth: u32,
    rx_depth: u32,
    /// One transfer at a time.
    lock: Mutex<()>,
}

fn now() -> u64 {
    crate::time::now_us()
}

impl Controller {
    fn rd(&self, r: u64) -> u32 {
        // SAFETY: inside the mapped controller window.
        unsafe { ((self.regs + r) as *const u32).read_volatile() }
    }
    fn wr(&self, r: u64, v: u32) {
        // SAFETY: as above.
        unsafe { ((self.regs + r) as *mut u32).write_volatile(v) }
    }

    /// Set up the controller at virtual address `regs` (mapped, 4 KiB).
    /// `lpss`: an Intel LPSS function, whose reset is released first.
    pub fn new(regs: u64, lpss: bool, timing: Timing) -> Result<Controller, Error> {
        let mut c = Controller {
            regs,
            tx_depth: 32,
            rx_depth: 32,
            lock: Mutex::new(()),
        };
        if lpss && (c.rd(LPSS_CAPS) >> 4) & 0xF == 0 {
            c.wr(LPSS_RESETS, 0x7); // function and DMA out of reset
        }
        if c.rd(COMP_TYPE) != DW_TYPE {
            return Err(Error::BadDevice);
        }
        c.set_enabled(false)?;
        if let Some((h, l)) = timing.standard {
            c.wr(SS_SCL_HCNT, h);
            c.wr(SS_SCL_LCNT, l);
        }
        if let Some((h, l, hold)) = timing.fast {
            c.wr(FS_SCL_HCNT, h);
            c.wr(FS_SCL_LCNT, l);
            if c.rd(COMP_VERSION) >= 0x3131_312A && hold != 0 {
                c.wr(SDA_HOLD, hold);
            }
        }
        let p = c.rd(COMP_PARAM_1);
        let (tx, rx) = (((p >> 16) & 0xFF) + 1, ((p >> 8) & 0xFF) + 1);
        if p != 0 && tx > 1 && rx > 1 {
            c.tx_depth = tx;
            c.rx_depth = rx;
        }
        c.wr(TX_TL, c.tx_depth / 2);
        c.wr(RX_TL, 0);
        // Master, fast mode (400 kHz), restarts allowed, no slave.
        c.wr(CON, 0x01 | 0x04 | 0x20 | 0x40);
        c.wr(INTR_MASK, 0);
        let _ = c.rd(CLR_INTR);
        Ok(c)
    }

    fn set_enabled(&self, on: bool) -> Result<(), Error> {
        self.wr(ENABLE, on as u32);
        for _ in 0..100 {
            if self.rd(ENABLE_STATUS) & 1 == on as u32 {
                return Ok(());
            }
            let t = now() + 25;
            while now() < t {
                core::hint::spin_loop();
            }
        }
        Err(Error::Timeout)
    }

    /// Write `w`, then read `r` with a repeated start; stop at the end.
    pub fn transfer(&self, addr: u16, w: &[u8], r: &mut [u8]) -> Result<(), Error> {
        if w.is_empty() && r.is_empty() {
            return Ok(());
        }
        let _g = self.lock.lock();
        // The bus idle (100 ms at most).
        let end = now() + 100_000;
        while self.rd(STATUS) & 1 != 0 {
            if now() > end {
                return Err(Error::Timeout);
            }
        }
        self.set_enabled(false)?;
        self.wr(CON, self.rd(CON) & !0x10); // 7-bit addresses
        self.wr(TAR, addr as u32 & 0x3FF);
        let _ = self.rd(CLR_INTR);
        self.set_enabled(true)?;
        let result = self.run(w, r);
        let _ = self.set_enabled(false);
        result
    }

    fn run(&self, w: &[u8], r: &mut [u8]) -> Result<(), Error> {
        let deadline = now() + 50_000 + 200 * (w.len() + r.len()) as u64;
        let abort = || self.rd(RAW_INTR_STAT) & INTR_TX_ABRT != 0;
        let mut sent = 0; // commands queued (writes, then read requests)
        let total = w.len() + r.len();
        let mut got = 0;
        while got < r.len() || sent < total {
            if abort() {
                let _ = self.rd(CLR_INTR);
                return Err(Error::Io); // no answer at that address (NACK)
            }
            if now() > deadline {
                return Err(Error::Timeout);
            }
            // Queue while the TX FIFO has room and the reads asked for
            // fit in the RX FIFO.
            while sent < total
                && self.rd(TXFLR) < self.tx_depth
                && (sent < w.len() || sent - w.len() - got < self.rx_depth as usize)
            {
                let last = sent + 1 == total;
                let cmd = if sent < w.len() {
                    w[sent] as u32
                } else {
                    let first_read = sent == w.len() && !w.is_empty();
                    CMD_READ | if first_read { CMD_RESTART } else { 0 }
                };
                self.wr(DATA_CMD, cmd | if last { CMD_STOP } else { 0 });
                sent += 1;
            }
            while got < r.len() && self.rd(RXFLR) > 0 {
                r[got] = self.rd(DATA_CMD) as u8;
                got += 1;
            }
        }
        if r.is_empty() {
            // A write only: wait for the stop condition.
            while self.rd(RAW_INTR_STAT) & INTR_STOP_DET == 0 {
                if abort() {
                    let _ = self.rd(CLR_INTR);
                    return Err(Error::Io);
                }
                if now() > deadline {
                    return Err(Error::Timeout);
                }
            }
        }
        Ok(())
    }
}

/// A device on a controller, as the HID code sees it.
pub struct Device<'a> {
    pub controller: &'a Controller,
    pub addr: u16,
}

impl hid::i2c::Bus for Device<'_> {
    fn transfer(&mut self, w: &[u8], r: &mut [u8]) -> hid::Result<()> {
        self.controller.transfer(self.addr, w, r)
    }
    fn sleep_ms(&mut self, ms: u64) {
        crate::time::sleep_ms(ms);
    }
}
