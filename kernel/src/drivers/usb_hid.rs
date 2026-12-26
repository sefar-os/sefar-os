// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Keyboards, mice and other pointers on USB, whichever controller they are
//! on: how they are asked to speak, and what their reports mean.
//!
//! Keyboards use the boot protocol. Other HID devices with a pointer are
//! read in report protocol, through their report descriptor (crates/hid):
//! mice with extra buttons, tablets and touchscreens (absolute positions,
//! turned into movements). Boot mice keep the boot protocol.

use crate::drivers::keyboard::{Key, deliver, held, more};
use crate::errno::KResult;
use crate::memory::PAGE_SIZE;
use crate::sync::SpinLock;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use usb_host::HidInterface;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Keyboard,
    /// A boot-protocol mouse.
    Mouse,
    /// A pointer read in report protocol (relative or absolute).
    Pointer,
}

/// A HID device read in report protocol.
struct ReportPointer {
    mouse: hid::Mouse,
    uses_ids: bool,
    /// Last absolute position on the screen.
    pos: Option<(i32, i32)>,
}

pub struct Hid {
    kind: Kind,
    last: [u8; 8],
    pointer: Option<ReportPointer>,
    reported: bool,
}

/// Set up interface `h` of a device already configured. `ask` does a control
/// transfer (setup, bytes to come back). None: nothing we read.
pub fn open(
    h: &HidInterface,
    ask: &mut dyn FnMut([u8; 8], u16) -> KResult<Vec<u8>>,
) -> KResult<Option<Hid>> {
    let boot = h.subclass == 1;
    let mut pointer = None;
    if h.protocol != 1 && h.report_len > 0 {
        let len = h.report_len.min(PAGE_SIZE as u16);
        let [l0, l1] = len.to_le_bytes();
        let rd = ask([0x81, 6, 0, 0x22, h.number, 0, l0, l1], len)?;
        if let Ok(d) = hid::parse(&rd)
            && let Some(m) = hid::Mouse::find(&d)
            && !(boot && h.protocol == 2 && !m.absolute)
        {
            pointer = Some(ReportPointer {
                mouse: m,
                uses_ids: d.uses_ids,
                pos: None,
            });
        }
    }
    let kind = match (&pointer, h.protocol) {
        (Some(_), _) => Kind::Pointer,
        (None, 1) if boot => Kind::Keyboard,
        (None, 2) if boot => Kind::Mouse,
        _ => return Ok(None),
    };
    if boot {
        let proto = (kind == Kind::Pointer) as u8; // 0 boot, 1 report
        ask([0x21, 0x0B, proto, 0, h.number, 0, 0, 0], 0)?; // SET_PROTOCOL
    }
    let _ = ask([0x21, 0x0A, 0, 0, h.number, 0, 0, 0], 0); // SET_IDLE
    Ok(Some(Hid {
        kind,
        last: [0; 8],
        pointer,
        reported: false,
    }))
}

impl Hid {
    /// What it is, for the log.
    pub fn name(&self) -> &'static str {
        match (self.kind, &self.pointer) {
            (Kind::Keyboard, _) => "Keyboard (boot protocol)",
            (Kind::Mouse, _) => "Mouse (boot protocol)",
            (_, Some(p)) if p.mouse.absolute => "absolute pointer (report protocol)",
            _ => "Mouse (report protocol)",
        }
    }

    /// It was pulled out: nothing is held down on it any more.
    pub fn gone(&self) {
        if self.kind == Kind::Keyboard {
            crate::input::hold(crate::input::Keyboard::Usb, 0);
            hold_down(None);
        }
    }

    /// A report came from it, on `port`.
    pub fn report(&mut self, r: &[u8], port: &str) {
        let len = r.len();
        if !self.reported && self.kind != Kind::Keyboard {
            self.reported = true;
            crate::kprintln!("[usb] first report from port {}", port);
        }
        match self.kind {
            Kind::Keyboard => {
                static TYPED: AtomicBool = AtomicBool::new(false);
                let mut now = [0u8; 8];
                now[..len.min(8)].copy_from_slice(&r[..len.min(8)]);
                let m = now[0];
                let held = held(m & 0x22 != 0, m & 0x11 != 0, m & 0x44 != 0);
                crate::input::hold(crate::input::Keyboard::Usb, held);
                let is_new = |u: &u8| *u >= 4 && !self.last[2..8].contains(u);
                if now[2..8].iter().any(|u| *u == CAPS_LOCK && is_new(u)) {
                    CAPS.fetch_xor(true, Relaxed);
                }
                let caps = CAPS.load(Relaxed);
                let held = held | more(m & 0x40 != 0, caps, false);
                let keys = keyboard_report(&self.last, &now);
                // The one pressed last repeats until it is let go, or
                // something else is pressed or let go with it.
                let still = now[0] == self.last[0]
                    && self.last[2..8]
                        .iter()
                        .all(|u| *u < 4 || now[2..8].contains(u));
                if let Some(k) = keys.last() {
                    hold_down(repeats(*k).then_some((capital(*k, caps), held)));
                } else if !still {
                    hold_down(None);
                }
                for k in keys.into_iter().map(|k| capital(k, caps)) {
                    if !TYPED.swap(true, Relaxed) {
                        crate::kprintln!("[usb] first key from the USB keyboard");
                    }
                    deliver(k, held);
                }
                self.last = now;
            }
            Kind::Mouse if len >= 3 => {
                mouse(r[0] & 7, r[1] as i8 as i32, r[2] as i8 as i32);
                // Most boot-protocol mice add the wheel (positive: away
                // from the user) as a fourth byte.
                if len >= 4 {
                    crate::input::push_wheel(-(r[3] as i8 as i32));
                }
            }
            Kind::Pointer => {
                let Some(ptr) = self.pointer.as_mut() else {
                    return;
                };
                let data = if ptr.uses_ids {
                    match r.split_first() {
                        Some((&id, rest)) if id == ptr.mouse.report_id => rest,
                        _ => return,
                    }
                } else {
                    r
                };
                let Some(m) = ptr.mouse.read(data) else {
                    return;
                };
                if !ptr.mouse.absolute {
                    mouse(m.buttons, m.dx, m.dy);
                    return;
                }
                // The picture now: a mode change moves the screen's edges.
                let (w, h) = crate::gfx::picture()
                    .map_or((1024, 768), |f| (f.width as u32, f.height as u32));
                let (x, y) = ptr.mouse.scale(&m, w, h);
                // Movements from the last position (the first report
                // only sets it).
                let (dx, dy) = ptr.pos.map_or((0, 0), |(px, py)| (x - px, y - py));
                ptr.pos = Some((x, y));
                push(
                    (m.buttons & 7) as u32 | crate::input::MOUSE_OWN_PIXELS,
                    dx,
                    dy,
                );
            }
            _ => {}
        }
    }
}

const CAPS_LOCK: u8 = 0x39;
static CAPS: AtomicBool = AtomicBool::new(false);

/// A letter, with Caps Lock.
fn capital(k: Key, caps: bool) -> Key {
    match k {
        Key::Char(c) if caps && c.is_ascii_lowercase() => Key::Char(c.to_ascii_uppercase()),
        Key::Char(c) if caps => Key::Char(c.to_ascii_lowercase()),
        k => k,
    }
}

/// A USB keyboard says once that a key went down, and once that it is up:
/// what it does meanwhile is made here, at the rate a PS/2 one is set to
/// (`keyboard::init`). The key, what is held with it, and when it is next.
static DOWN: SpinLock<Option<(Key, i32, u64)>> = SpinLock::new(None);
static ANY_DOWN: AtomicBool = AtomicBool::new(false);
const FIRST_MS: u64 = 250;
const NEXT_MS: u64 = 33;

fn repeats(k: Key) -> bool {
    !matches!(
        k,
        Key::Escape | Key::Layout | Key::Super | Key::PrintScreen | Key::AltTab | Key::CtrlDigit(_)
    )
}

fn hold_down(k: Option<(Key, i32)>) {
    let at = crate::time::uptime_ms() + FIRST_MS;
    *DOWN.lock() = k.map(|(k, held)| (k, held, at));
    ANY_DOWN.store(k.is_some(), Relaxed);
}

/// From the timer's interrupt.
pub fn tick() {
    if !ANY_DOWN.load(Relaxed) {
        return;
    }
    let now = crate::time::uptime_ms();
    let due = {
        let mut down = DOWN.lock();
        match down.as_mut() {
            Some(d) if now >= d.2 => {
                d.2 = now + NEXT_MS;
                Some((d.0, d.1))
            }
            _ => None,
        }
    };
    if let Some((k, held)) = due {
        deliver(k, held | crate::input::HELD_REPEAT);
    }
}

/// A mouse event for the graphical session (if one holds the input).
fn mouse(buttons: u8, dx: i32, dy: i32) {
    push((buttons & 7) as u32, dx, dy);
}

fn push(a: u32, dx: i32, dy: i32) {
    if crate::input::grabbed() {
        crate::input::push(crate::input::Event {
            kind: crate::input::KIND_MOUSE,
            a,
            b: dx,
            c: dy,
        });
    }
}

/// HID usage (keyboard page) to a key, given shift.
fn usage_key(u: u8, shift: bool) -> Option<Key> {
    const LOWER: &[u8; 0x39] =
        b"\0\0\0\0abcdefghijklmnopqrstuvwxyz1234567890\n\x1b\x08\t -=[]\\\0;'`,./";
    const UPPER: &[u8; 0x39] =
        b"\0\0\0\0ABCDEFGHIJKLMNOPQRSTUVWXYZ!@#$%^&*()\n\x1b\x08\t _+{}|\0:\"~<>?";
    match u {
        0x46 => Some(Key::PrintScreen),
        // Where a US keyboard has \, others send 0x32 for the same key.
        0x32 => Some(Key::Char(if shift { '|' } else { '\\' })),
        0x64 => Some(Key::Extra(shift)),
        0x4F => Some(Key::Right),
        0x50 => Some(Key::Left),
        0x51 => Some(Key::Down),
        0x52 => Some(Key::Up),
        0x4A => Some(Key::Home),
        0x4D => Some(Key::End),
        0x4C => Some(Key::Delete),
        0x4B => Some(Key::PageUp),
        0x4E => Some(Key::PageDown),
        _ if (u as usize) < LOWER.len() => match if shift {
            UPPER[u as usize]
        } else {
            LOWER[u as usize]
        } {
            0 => None,
            b'\n' => Some(Key::Enter),
            0x1b => Some(Key::Escape),
            0x08 => Some(Key::Backspace),
            b'\t' => Some(Key::Tab),
            c => Some(Key::Char(c as char)),
        },
        _ => None,
    }
}

/// Keys newly pressed between two boot-protocol keyboard reports.
pub fn keyboard_report(prev: &[u8; 8], now: &[u8; 8]) -> Vec<Key> {
    let (ctrl, shift) = (now[0] & 0x11 != 0, now[0] & 0x22 != 0);
    let alt = now[0] & 0x44 != 0;
    let mut out = Vec::new();
    let both = |m: u8| m & 0x44 != 0 && m & 0x22 != 0;
    if both(now[0]) && !both(prev[0]) {
        out.push(Key::Layout);
    }
    if now[0] & 0x88 != 0 && prev[0] & 0x88 == 0 {
        out.push(Key::Super);
    }
    for &u in &now[2..8] {
        if u < 4 || prev[2..8].contains(&u) {
            continue; // empty slot, error roll-over, or still held
        }
        match usage_key(u, shift) {
            Some(Key::Char(c)) if ctrl && c.is_ascii_alphabetic() => {
                out.push(Key::Ctrl(c.to_ascii_lowercase()))
            }
            Some(Key::Tab) if alt => out.push(Key::AltTab),
            Some(Key::Tab) if ctrl => out.push(Key::CtrlTab(shift)),
            Some(Key::Char(c)) if ctrl && !alt && !shift && ('1'..='9').contains(&c) => {
                out.push(Key::CtrlDigit(c as u8 - b'0'));
            }
            Some(Key::PageUp) if shift => out.push(Key::ShiftPageUp),
            Some(Key::PageDown) if shift => out.push(Key::ShiftPageDown),
            Some(k) => out.push(k),
            None => {}
        }
    }
    out
}
