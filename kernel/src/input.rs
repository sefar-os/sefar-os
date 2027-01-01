// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Input events for the graphical session.
//!
//! While a process holds the input grab (the desktop), keyboard and mouse
//! events go to this queue instead of the text console.

use crate::sync::SpinLock;
use alloc::collections::VecDeque;
use core::sync::atomic::{AtomicI32, AtomicU64, Ordering};

pub const KIND_KEY: u32 = 1;
pub const KIND_MOUSE: u32 = 2;
/// The power button was pressed (sent only by the kernel).
pub const KIND_POWER: u32 = 3;
/// The mouse wheel: c = notches, positive towards the user (scroll down).
pub const KIND_WHEEL: u32 = 4;
/// The picture on the screen changed size (a display driver set a mode):
/// a = generation. The owner calls `FB_ACQUIRE` again for the new one.
pub const KIND_DISPLAY: u32 = 5;
/// The lid was closed (a = 1) or opened (a = 0).
pub const KIND_LID: u32 = 6;

/// Bits of `Event::c` for key events.
pub const HELD_SHIFT: i32 = 2;
pub const HELD_CTRL: i32 = 4;
pub const HELD_ALT: i32 = 8;
/// The Alt at the right (`HELD_ALT` is set with it): AltGr on keyboards
/// that have three signs on a key.
pub const HELD_ALTGR: i32 = 16;
/// Caps Lock is on.
pub const HELD_CAPS: i32 = 32;
/// The key is held down and says so again.
pub const HELD_REPEAT: i32 = 64;

/// Special key codes (`Event::b` for key events).
pub mod keycode {
    pub const ENTER: i32 = 1;
    pub const BACKSPACE: i32 = 2;
    pub const TAB: i32 = 3;
    pub const ESCAPE: i32 = 4;
    pub const UP: i32 = 5;
    pub const DOWN: i32 = 6;
    pub const LEFT: i32 = 7;
    pub const RIGHT: i32 = 8;
    pub const ALT_TAB: i32 = 9;
    pub const SUPER: i32 = 10;
    pub const HOME: i32 = 11;
    pub const END: i32 = 12;
    pub const DELETE: i32 = 13;
    pub const PAGE_UP: i32 = 14;
    pub const PAGE_DOWN: i32 = 15;
    /// Alt+Shift: switch the keyboard layout.
    pub const LAYOUT: i32 = 16;
    /// Shift+Page Up / Shift+Page Down: scroll back in a terminal.
    pub const SHIFT_PAGE_UP: i32 = 17;
    pub const SHIFT_PAGE_DOWN: i32 = 18;
    pub const PRINT_SCREEN: i32 = 19;
    /// The key beside the left Shift on European keyboards (`a` = < or >).
    pub const EXTRA: i32 = 20;
    /// Ctrl+letter: code = 100 + letter index (a = 0).
    pub const CTRL_BASE: i32 = 100;
    pub const CTRL_TAB: i32 = 126;
    pub const CTRL_SHIFT_TAB: i32 = 127;
    /// Ctrl + 1 through Ctrl + 9, starting at 1.
    pub const CTRL_ONE: i32 = 128;
}

/// Key: a = char (0 if none), b = keycode, c = 1 and what was held with it
/// (`HELD_*`). A program that looks only at `a` and `b` sees Shift+Left as
/// Left.
/// Mouse: a = buttons (bit0 left, bit1 right, bit2 middle) and, from bit 8
/// (`MOUSE_HELD`), what was held on the keyboard (`HELD_*`); b = dx, c = dy
/// (screen orientation: positive dy moves down).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Event {
    pub kind: u32,
    pub a: u32,
    pub b: i32,
    pub c: i32,
}

/// Where `HELD_*` starts in `Event::a` of a mouse event.
pub const MOUSE_HELD: u32 = 8;
/// In `a` of a mouse event: the pointer went from one place on the screen to
/// another (a tablet), and `b`, `c` count pixels of the picture, not steps.
pub const MOUSE_OWN_PIXELS: u32 = 1 << 7;
/// Also there: it came from a touchpad.
pub const MOUSE_TOUCHPAD: u32 = 1 << 6;

/// What is held now on the PS/2 keyboard and on the USB one, for clicks.
static HELD: [AtomicI32; 2] = [const { AtomicI32::new(0) }; 2];

#[derive(Clone, Copy)]
pub enum Keyboard {
    Ps2,
    Usb,
}

/// A keyboard says what is held on it (`HELD_*`).
pub fn hold(k: Keyboard, held: i32) {
    HELD[k as usize].store(held, Ordering::Relaxed);
}

const CAPACITY: usize = 512;
/// Events with when each arrived (µs since boot), for /proc/sefar-locks.
static QUEUE: SpinLock<VecDeque<(Event, u64)>> = SpinLock::new(VecDeque::new());
/// Pid holding the grab, 0 = none.
static GRAB: AtomicU64 = AtomicU64::new(0);

pub fn grabbed() -> bool {
    GRAB.load(Ordering::SeqCst) != 0
}

pub fn grab(pid: u64) -> bool {
    let ok = GRAB
        .compare_exchange(0, pid, Ordering::SeqCst, Ordering::SeqCst)
        .is_ok();
    if ok {
        crate::memory::usage::sample(7);
        crate::lockup::polled();
        QUEUE.lock().clear();
    }
    ok
}

pub fn release(pid: u64) {
    if GRAB
        .compare_exchange(pid, 0, Ordering::SeqCst, Ordering::SeqCst)
        .is_ok()
    {
        crate::gfx::release_cursor(pid);
    }
}

pub fn owner() -> u64 {
    GRAB.load(Ordering::SeqCst)
}

/// The power button, for the display owner.
pub fn push_power() {
    push(Event {
        kind: KIND_POWER,
        a: 0,
        b: 0,
        c: 0,
    });
}

/// The lid was closed or opened, for the display owner.
pub fn push_lid(closed: bool) {
    if grabbed() {
        push(Event {
            kind: KIND_LID,
            a: closed as u32,
            b: 0,
            c: 0,
        });
    }
}

/// A wheel movement (notches, positive = towards the user).
pub fn push_wheel(steps: i32) {
    if steps != 0 && grabbed() {
        push(Event {
            kind: KIND_WHEEL,
            a: 0,
            b: 0,
            c: steps,
        });
    }
}

/// The screen's picture changed (generation `g`), for the display owner.
pub fn push_display(g: u64) {
    if grabbed() {
        push(Event {
            kind: KIND_DISPLAY,
            a: g as u32,
            b: 0,
            c: 0,
        });
    }
}

/// Wait for input without polling the queue on every tick.
static READY: crate::sched::WaitQueue = crate::sched::WaitQueue::new();

pub fn wait(ms: u64) {
    let end = crate::time::uptime_us().saturating_add(ms.min(250) * 1000);
    READY.wait_until(end, || !QUEUE.lock().is_empty());
}

/// Called from interrupt handlers.
pub fn push(mut e: Event) {
    if e.kind == KIND_MOUSE {
        let held = HELD.iter().fold(0, |h, k| h | k.load(Ordering::Relaxed));
        e.a |= (held as u32) << MOUSE_HELD;
    }
    let mut q = QUEUE.lock();
    if q.len() == CAPACITY {
        q.pop_front();
    }
    // Merge consecutive mouse moves with equal buttons (keeps the queue
    // short), but only while neither axis turns back. The desktop stops
    // the pointer at the screen's edge after each event, so a move into an
    // edge and the move back out must stay two events: their sum would be
    // stopped at the edge as a whole and lose the way back. The merged
    // event keeps the older arrival time.
    if e.kind == KIND_MOUSE
        && let Some((last, _)) = q.back_mut()
        && last.kind == KIND_MOUSE
        && last.a == e.a
        && last.b.signum() * e.b.signum() >= 0
        && last.c.signum() * e.c.signum() >= 0
    {
        last.b = last.b.saturating_add(e.b);
        last.c = last.c.saturating_add(e.c);
        return;
    }
    if e.kind == KIND_WHEEL
        && let Some((last, _)) = q.back_mut()
        && last.kind == KIND_WHEEL
    {
        last.c = last.c.saturating_add(e.c);
        return;
    }
    let empty = q.is_empty();
    q.push_back((e, crate::time::now_us()));
    drop(q);
    if empty {
        READY.wake_all();
    }
}

pub fn pop() -> Option<Event> {
    let (e, at) = QUEUE.lock().pop_front()?;
    crate::stalls::input_taken(crate::time::now_us().saturating_sub(at));
    Some(e)
}
