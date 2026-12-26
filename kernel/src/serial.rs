// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! 16550 UART driver on COM1 — the primary diagnostic channel.

use crate::arch::port::{inb, outb};
use core::fmt;

const COM1: u16 = 0x3F8;

pub struct Serial;

/// Serialises whole lines so output from interrupt handlers does not interleave.
static LOCK: crate::sync::SpinLock<()> = crate::sync::SpinLock::new(());

impl Serial {
    /// Initialise COM1 at 38400 baud, 8N1, FIFO enabled.
    pub fn init() {
        // SAFETY: COM1 is a standard PC device owned exclusively by the kernel.
        unsafe {
            outb(COM1 + 1, 0x00); // disable interrupts
            outb(COM1 + 3, 0x80); // DLAB on
            outb(COM1, 0x03); // divisor low  (38400 baud)
            outb(COM1 + 1, 0x00); // divisor high
            outb(COM1 + 3, 0x03); // 8 bits, no parity, 1 stop
            outb(COM1 + 2, 0xC7); // enable + clear FIFO
            outb(COM1 + 4, 0x0B); // DTR + RTS + OUT2 (routes the IRQ)
        }
    }

    fn write_byte(b: u8) {
        // SAFETY: see `init`; reading LSR has no side effects.
        unsafe {
            while inb(COM1 + 5) & 0x20 == 0 {}
            outb(COM1, b);
        }
    }
}

/// One byte with no lock, for `lockup` only.
pub fn raw(b: u8) {
    Serial::write_byte(b);
}

impl fmt::Write for Serial {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for b in s.bytes() {
            if b == b'\n' {
                Self::write_byte(b'\r');
            }
            Self::write_byte(b);
        }
        Ok(())
    }
}

/// Output before the framebuffer console exists, replayed onto it later.
struct Early {
    buf: [u8; 8192],
    len: usize,
    screen: bool,
}
static EARLY: crate::sync::SpinLock<Early> = crate::sync::SpinLock::new(Early {
    buf: [0; 8192],
    len: 0,
    screen: false,
});

/// The last 256 KiB of kernel output, for `/proc/kmsg` (what `report`
/// saves from a computer under test). Nothing secret is ever printed.
const LOG_SIZE: usize = 256 * 1024;
struct Log {
    buf: [u8; LOG_SIZE],
    /// Bytes ever written; the newest are at `total % LOG_SIZE`.
    total: usize,
}
static LOG: crate::sync::SpinLock<Log> = crate::sync::SpinLock::new(Log {
    buf: [0; LOG_SIZE],
    total: 0,
});

fn log_append(s: &[u8]) {
    let mut l = LOG.lock();
    for &b in s {
        let at = l.total % LOG_SIZE;
        l.buf[at] = b;
        l.total += 1;
    }
}

/// The kept kernel output, oldest first, from a line start.
pub fn log_text() -> alloc::vec::Vec<u8> {
    let l = LOG.lock();
    let mut out = alloc::vec::Vec::with_capacity(l.total.min(LOG_SIZE));
    if l.total <= LOG_SIZE {
        out.extend_from_slice(&l.buf[..l.total]);
    } else {
        let at = l.total % LOG_SIZE;
        out.extend_from_slice(&l.buf[at..]);
        out.extend_from_slice(&l.buf[..at]);
        // The first line is cut; drop it.
        let nl = out.iter().position(|&b| b == b'\n').map_or(0, |i| i + 1);
        out.drain(..nl);
    }
    out
}

/// Put the last screenful of the kept output on the screen (when the boot
/// splash ends with the log shown). No allocation: also used on a panic.
/// The caller holds LOCK.
pub fn replay_tail_locked() {
    let rows = crate::drivers::fbcon::size().map_or(25, |(_, r)| r.saturating_sub(1));
    let l = LOG.lock();
    let kept = l.total.min(LOG_SIZE);
    let byte = |i: usize| l.buf[(l.total - kept + i) % LOG_SIZE];
    // Back from the end, `rows` line starts.
    let mut start = kept;
    let mut lines = 0;
    while start > 0 {
        if byte(start - 1) == b'\n' && start != kept {
            lines += 1;
            if lines == rows {
                break;
            }
        }
        start -= 1;
    }
    let mut buf = [0u8; 256];
    let mut n = 0;
    for i in start..kept {
        buf[n] = byte(i);
        n += 1;
        if n == buf.len() || i + 1 == kept {
            let ok = match core::str::from_utf8(&buf[..n]) {
                Ok(s) => s.len(),
                Err(e) => e.valid_up_to(),
            };
            // SAFETY: the caller holds LOCK; `..ok` is valid UTF-8.
            unsafe { crate::drivers::fbcon::write(core::str::from_utf8_unchecked(&buf[..ok])) };
            // Keep a cut character for the next piece.
            buf.copy_within(ok..n, 0);
            n -= ok;
        }
    }
}

/// Writes to serial and, once available, the screen. Used under LOCK.
struct Tee;

impl fmt::Write for Tee {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        Serial.write_str(s)?;
        log_append(s.as_bytes());
        let mut e = EARLY.lock();
        if e.screen && !crate::drivers::splash::active() {
            drop(e);
            // SAFETY: `_print` holds LOCK for the whole call.
            unsafe { crate::drivers::fbcon::write(s) };
        } else {
            let n = s.len().min(e.buf.len() - e.len);
            let at = e.len;
            e.buf[at..at + n].copy_from_slice(&s.as_bytes()[..n]);
            e.len += n;
        }
        Ok(())
    }
}

#[doc(hidden)]
pub fn _print(args: fmt::Arguments) {
    use fmt::Write;
    let _guard = LOCK.lock();
    let _ = Tee.write_fmt(args);
}

#[cfg_attr(not(feature = "ktest"), allow(dead_code))]
pub fn lock() -> crate::sync::SpinLockGuard<'static, ()> {
    LOCK.lock()
}

/// Bring up the framebuffer console and replay earlier output onto it.
pub fn enable_screen() -> Option<(usize, usize)> {
    let _guard = LOCK.lock();
    // SAFETY: we hold LOCK.
    let size = unsafe { crate::drivers::fbcon::init()? };
    if crate::drivers::splash::wanted() {
        EARLY.lock().screen = true;
        crate::drivers::splash::start_locked();
        if crate::drivers::splash::active() {
            return Some(size);
        }
    }
    let mut e = EARLY.lock();
    let len = e.len;
    // SAFETY: we hold LOCK; the bytes came from `&str`s, so they are valid
    // UTF-8 (truncation only happens at the 8 KiB limit, and we cut there).
    unsafe { crate::drivers::fbcon::write(core::str::from_utf8(&e.buf[..len]).unwrap_or("")) };
    e.screen = true;
    Some(size)
}

#[macro_export]
macro_rules! kprint {
    ($($arg:tt)*) => ($crate::serial::_print(format_args!($($arg)*)));
}

#[macro_export]
macro_rules! kprintln {
    () => ($crate::kprint!("\n"));
    ($($arg:tt)*) => ($crate::kprint!("{}\n", format_args!($($arg)*)));
}

/// Turn on the receive interrupt (after the IOAPIC routes IRQ4).
pub fn enable_rx_interrupt() {
    // SAFETY: COM1 interrupt-enable register; bit 0 = data available.
    unsafe { outb(COM1 + 1, 0x01) };
}

/// Escape-sequence state for input from a terminal (arrow keys etc.).
static ESC: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);

/// IRQ4: move received bytes into the console input.
pub fn on_interrupt() {
    loop {
        // SAFETY: reading LSR of COM1, owned by this module.
        let state = unsafe { inb(COM1 + 5) };
        // 0xFF: there is no serial port, and never a last byte.
        if state & 1 == 0 || state == 0xFF {
            break;
        }
        // SAFETY: LSR says a byte is waiting; reading RBR takes it.
        let b = unsafe { inb(COM1) };
        on_byte(b);
    }
}

/// Decode one byte typed in a terminal into console input.
pub fn on_byte(b: u8) {
    use crate::drivers::keyboard::{Key, push_key};
    use core::sync::atomic::Ordering;
    match ESC.load(Ordering::Relaxed) {
        1 => {
            ESC.store(
                if b == b'[' || b == b'O' { 2 } else { 0 },
                Ordering::Relaxed,
            );
            return;
        }
        2 => {
            // CSI parameters until a final letter; arrows map to keys.
            if b.is_ascii_alphabetic() || b == b'~' {
                ESC.store(0, Ordering::Relaxed);
                match b {
                    b'A' => push_key(Key::Up),
                    b'B' => push_key(Key::Down),
                    b'C' => push_key(Key::Right),
                    b'D' => push_key(Key::Left),
                    _ => {}
                }
            }
            return;
        }
        _ => {}
    }
    match b {
        0x03 => crate::process::console_interrupt(), // Ctrl+C
        0x04 => push_key(Key::Ctrl('d')),
        0x1b => ESC.store(1, Ordering::Relaxed),
        b'\r' | b'\n' => push_key(Key::Enter),
        0x08 | 0x7f => push_key(Key::Backspace),
        b'\t' => push_key(Key::Tab),
        0x20..=0x7e => push_key(Key::Char(b as char)),
        _ => {}
    }
}

/// Write to the serial log only (not the screen): diagnostics that would
/// otherwise clutter the console, such as audit records.
pub fn log(args: fmt::Arguments) {
    use fmt::Write;
    let _guard = LOCK.lock();
    let _ = Serial.write_fmt(args);
}
