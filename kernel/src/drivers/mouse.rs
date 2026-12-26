// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! PS/2 mouse on the i8042 auxiliary port: 3-byte standard packets, or
//! 4-byte IntelliMouse packets (with the wheel) when the mouse agrees to
//! the usual knock (sample rates 200, 100, 80, then its ID reads 3).

use crate::arch::port::{inb, outb};
use crate::input::{self, Event, KIND_MOUSE};
use crate::sync::SpinLock;

const DATA: u16 = 0x60;
const STATUS: u16 = 0x64;

struct Packet {
    bytes: [u8; 4],
    n: usize,
    /// 3, or 4 with a wheel.
    len: usize,
}

static PACKET: SpinLock<Packet> = SpinLock::new(Packet {
    bytes: [0; 4],
    n: 0,
    len: 3,
});

/// Whether the mouse sends wheel packets (4 bytes).
#[cfg_attr(not(feature = "ktest"), allow(dead_code))]
pub fn has_wheel() -> bool {
    PACKET.lock().len == 4
}

fn wait_write() {
    for _ in 0..100_000 {
        // SAFETY: reading the i8042 status port has no side effects.
        if unsafe { inb(STATUS) } & 2 == 0 {
            return;
        }
    }
}

fn wait_read() -> bool {
    // SAFETY: reading the i8042 status port has no side effects.
    (0..100_000).any(|_| unsafe { inb(STATUS) } & 1 != 0)
}

fn cmd(c: u8) {
    wait_write();
    // SAFETY: i8042 command port.
    unsafe { outb(STATUS, c) };
}

/// Send a byte to the mouse and consume its ACK.
fn mouse_write(b: u8) {
    cmd(0xD4);
    wait_write();
    // SAFETY: i8042 data port.
    unsafe { outb(DATA, b) };
    if wait_read() {
        // SAFETY: as above.
        unsafe { inb(DATA) };
    }
}

/// Enable the aux port and its interrupt, then turn on data reporting.
pub fn init() {
    cmd(0xA8); // enable aux device
    cmd(0x20); // read controller config
    let config = if wait_read() {
        // SAFETY: i8042 data port.
        unsafe { inb(DATA) }
    } else {
        0
    };
    cmd(0x60); // write controller config
    wait_write();
    // SAFETY: i8042 data port. Bit 1 = aux IRQ12, bit 5 cleared = aux clock on.
    unsafe { outb(DATA, (config | 0b10) & !0b10_0000) };
    mouse_write(0xF6); // defaults
    // IntelliMouse knock: then the ID says whether there is a wheel.
    for rate in [200, 100, 80] {
        mouse_write(0xF3);
        mouse_write(rate);
    }
    mouse_write(0xF2); // read ID (the ACK is consumed by mouse_write)
    let id = if wait_read() {
        // SAFETY: i8042 data port.
        unsafe { inb(DATA) }
    } else {
        0
    };
    mouse_write(0xF3);
    mouse_write(100); // back to the default rate
    if id == 3 {
        PACKET.lock().len = 4;
    }
    mouse_write(0xF4); // enable reporting
    crate::kprintln!(
        "[mouse] PS/2 mouse enabled{}",
        if id == 3 { " (with wheel)" } else { "" }
    );
}

/// Decode a full packet into (buttons, dx, dy-down). `None` if out of sync.
pub fn decode(p: [u8; 3]) -> Option<(u32, i32, i32)> {
    if p[0] & 0x08 == 0 || p[0] & 0xC0 != 0 {
        return None; // sync bit missing or overflow
    }
    let dx = p[1] as i32 - if p[0] & 0x10 != 0 { 256 } else { 0 };
    let dy = p[2] as i32 - if p[0] & 0x20 != 0 { 256 } else { 0 };
    Some(((p[0] & 0x07) as u32, dx, -dy))
}

/// The IntelliMouse fourth byte: a 4-bit signed count, positive towards
/// the user.
pub fn wheel(b: u8) -> i32 {
    ((b << 4) as i8 >> 4) as i32
}

/// IRQ12 handler body.
pub fn on_interrupt() {
    // SAFETY: reading the data port acknowledges the byte.
    let b = unsafe { inb(DATA) };
    let mut p = PACKET.lock();
    if p.n == 0 && b & 0x08 == 0 {
        return; // resynchronise on the first byte
    }
    let n = p.n;
    p.bytes[n] = b;
    p.n += 1;
    if p.n == p.len {
        p.n = 0;
        let [b0, b1, b2, b3] = p.bytes;
        if let Some((buttons, dx, dy)) = decode([b0, b1, b2])
            && input::grabbed()
        {
            input::push(Event {
                kind: KIND_MOUSE,
                a: buttons,
                b: dx,
                c: dy,
            });
            if p.len == 4 {
                input::push_wheel(wheel(b3));
            }
        }
    }
}

/// Inject a byte as if it came from the mouse (i8042 command 0xD3).
#[cfg_attr(not(feature = "ktest"), allow(dead_code))]
pub fn inject(b: u8) {
    cmd(0xD3);
    wait_write();
    // SAFETY: i8042 data port.
    unsafe { outb(DATA, b) };
}
