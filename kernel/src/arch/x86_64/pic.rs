// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Legacy 8259 PIC: remapped away from exception vectors, then fully masked.
//! All device interrupts go through the IOAPIC instead.

use super::port::outb;

pub fn disable() {
    // SAFETY: standard 8259 init sequence on the fixed PC ports.
    unsafe {
        outb(0x20, 0x11); // ICW1: init, expect ICW4
        outb(0xA0, 0x11);
        outb(0x21, 0xF0); // ICW2: master base 0xF0
        outb(0xA1, 0xF8); // ICW2: slave base 0xF8
        outb(0x21, 0x04); // ICW3: slave on IRQ2
        outb(0xA1, 0x02);
        outb(0x21, 0x01); // ICW4: 8086 mode
        outb(0xA1, 0x01);
        outb(0x21, 0xFF); // mask everything
        outb(0xA1, 0xFF);
    }
}
