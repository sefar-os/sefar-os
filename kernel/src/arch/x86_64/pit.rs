// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! 8254 PIT, used only as a reference clock to calibrate the LAPIC timer.

use super::port::{inb, outb};

pub const FREQUENCY_HZ: u64 = 1_193_182;

/// Busy-wait for `ms` milliseconds (max ~54) using PIT channel 2,
/// calling `start` right before the wait begins.
pub fn wait_ms(ms: u64, start: impl FnOnce()) {
    let count = (FREQUENCY_HZ * ms / 1000) as u16;
    // SAFETY: channel 2 and port 0x61 are standard PC hardware not used by
    // anything else in the kernel.
    unsafe {
        let gate = inb(0x61) & !0b10; // speaker off
        outb(0x61, gate & !1); // gate low while programming
        outb(0x43, 0b1011_0000); // channel 2, lo/hi byte, mode 0
        outb(0x42, count as u8);
        outb(0x42, (count >> 8) as u8);
        start();
        outb(0x61, gate | 1); // gate high: start counting
        while inb(0x61) & 0x20 == 0 {
            core::hint::spin_loop();
        }
        outb(0x61, gate & !1);
    }
}
