// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! PS/2 keyboard (scancode set 1, as translated by the i8042 controller).

use crate::arch::port::{inb, outb};
use crate::sync::SpinLock;

const DATA: u16 = 0x60;
const STATUS: u16 = 0x64;
const BUFFER: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Enter,
    Backspace,
    Tab,
    Escape,
    /// Ctrl + letter (lower case), e.g. `Ctrl('d')`.
    Ctrl(char),
    CtrlTab(bool),
    CtrlDigit(u8),
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    Delete,
    PageUp,
    PageDown,
    /// With Shift held.
    ShiftPageUp,
    ShiftPageDown,
    /// Alt+Tab: switch windows (desktop only).
    AltTab,
    /// Alt+Shift: switch the keyboard layout (the desktop does it).
    Layout,
    /// The Super ("Windows") key on its own: open Start (desktop only).
    Super,
    /// Print Screen: a picture of the screen (the desktop asks the person).
    PrintScreen,
    /// The key beside the left Shift that European keyboards have and a US
    /// one has not, with Shift or without: < and >.
    Extra(bool),
}

struct State {
    shift: bool,
    ctrl: bool,
    alt: bool,
    /// The Alt at the right.
    altgr: bool,
    caps: bool,
    /// The key pressed last and not let go: its code, 0x80 after an E0.
    down: u8,
    extended: bool,
    buf: [Option<Key>; BUFFER],
    head: usize,
    tail: usize,
}

static STATE: SpinLock<State> = SpinLock::new(State {
    shift: false,
    ctrl: false,
    alt: false,
    altgr: false,
    caps: false,
    down: 0,
    extended: false,
    buf: [None; BUFFER],
    head: 0,
    tail: 0,
});

const LOWER: &[u8; 58] =
    b"\0\x1b1234567890-=\x08\tqwertyuiop[]\n\0asdfghjkl;'`\0\\zxcvbnm,./\0*\0 ";
const UPPER: &[u8; 58] =
    b"\0\x1b!@#$%^&*()_+\x08\tQWERTYUIOP{}\n\0ASDFGHJKL:\"~\0|ZXCVBNM<>?\0*\0 ";

/// Drain stale bytes from the controller's output buffer. False if the
/// computer has no PS/2 controller (some have only USB, Apple's among them):
/// nothing answers there, and every read is 0xFF, a buffer that never empties.
pub fn init() -> bool {
    // SAFETY: the i8042 ports are owned by this driver.
    unsafe {
        if inb(STATUS) == 0xFF {
            return false;
        }
        // It holds a few bytes at most: one that goes on is not waited for.
        for _ in 0..1000 {
            if inb(STATUS) & 1 == 0 {
                break;
            }
            inb(DATA);
        }
    }
    // A held key says so again after 250 ms, 30 times a second: the most it
    // can. The desktop lets through as many as the person chose. A keyboard
    // that does not answer keeps its own rate.
    if tell(0xF3) {
        tell(0x00);
    }
    true
}

/// Send a byte to the keyboard; whether it was acknowledged. Before its
/// interrupt is on.
fn tell(b: u8) -> bool {
    // SAFETY: the i8042 ports are owned by this driver.
    unsafe {
        if !(0..100_000).any(|_| inb(STATUS) & 2 == 0) {
            return false;
        }
        outb(DATA, b);
        (0..100_000).any(|_| inb(STATUS) & 1 != 0) && inb(DATA) == 0xFA
    }
}

/// Is this code a key held down saying so again? Called before `decode`.
fn again(s: &mut State, code: u8) -> bool {
    if code == 0xE0 {
        return false;
    }
    let id = code & 0x7F | (s.extended as u8) << 7;
    if code & 0x80 == 0 {
        return core::mem::replace(&mut s.down, id) == id;
    }
    if s.down == id {
        s.down = 0;
    }
    false
}

/// Decode one scancode, updating modifier state. Pure apart from `s`.
fn decode(s: &mut State, code: u8) -> Option<Key> {
    if code == 0xE0 {
        s.extended = true;
        return None;
    }
    let extended = core::mem::take(&mut s.extended);
    let released = code & 0x80 != 0;
    let make = code & 0x7F;
    let alt = s.alt || s.altgr;
    match make {
        // Print Screen and the arrow block wrap themselves in E0 2A / E0 AA,
        // which are not the Shift key.
        0x2A | 0x36 if extended => {}
        0x2A | 0x36 => {
            let pressed = !released && !s.shift;
            s.shift = !released;
            if pressed && alt {
                return Some(Key::Layout);
            }
        }
        0x1D => s.ctrl = !released,
        0x38 => {
            let pressed = !released && !alt;
            if extended {
                s.altgr = !released;
            } else {
                s.alt = !released;
            }
            if pressed && s.shift {
                return Some(Key::Layout);
            }
        }
        // With Alt held the key sends 54 alone.
        0x37 if extended && !released => return Some(Key::PrintScreen),
        0x54 if !extended && !released => return Some(Key::PrintScreen),
        0x5B | 0x5C if extended && !released => return Some(Key::Super),
        0x56 if !extended && !released => return Some(Key::Extra(s.shift)),
        0x0F if alt && !released => return Some(Key::AltTab),
        0x0F if s.ctrl && !released => return Some(Key::CtrlTab(s.shift)),
        0x02..=0x0a if !extended && !released && s.ctrl && !s.shift && !alt => {
            return Some(Key::CtrlDigit(make - 1));
        }
        0x3A if !released => s.caps = !s.caps,
        0x48 if extended && !released => return Some(Key::Up),
        0x50 if extended && !released => return Some(Key::Down),
        0x4B if extended && !released => return Some(Key::Left),
        0x4D if extended && !released => return Some(Key::Right),
        0x47 if extended && !released => return Some(Key::Home),
        0x4F if extended && !released => return Some(Key::End),
        0x53 if extended && !released => return Some(Key::Delete),
        0x49 if extended && !released && s.shift => return Some(Key::ShiftPageUp),
        0x51 if extended && !released && s.shift => return Some(Key::ShiftPageDown),
        0x49 if extended && !released => return Some(Key::PageUp),
        0x51 if extended && !released => return Some(Key::PageDown),
        _ if released || extended => {}
        _ if (make as usize) < LOWER.len() => {
            let lower = LOWER[make as usize];
            let upper = UPPER[make as usize];
            let shifted = s.shift ^ (s.caps && lower.is_ascii_lowercase());
            if s.ctrl && lower.is_ascii_lowercase() {
                return Some(Key::Ctrl(lower as char));
            }
            return match if shifted { upper } else { lower } {
                0 => None,
                b'\n' => Some(Key::Enter),
                0x08 => Some(Key::Backspace),
                b'\t' => Some(Key::Tab),
                0x1b => Some(Key::Escape),
                c => Some(Key::Char(c as char)),
            };
        }
        _ => {}
    }
    None
}

/// IRQ1 handler body: read the scancode and queue the key.
pub fn on_interrupt() {
    // SAFETY: reading the data port acknowledges the byte to the i8042.
    let code = unsafe { inb(DATA) };
    let mut s = STATE.lock();
    let again = again(&mut s, code);
    let key = decode(&mut s, code);
    let held = held(s.shift, s.ctrl, s.alt || s.altgr);
    crate::input::hold(crate::input::Keyboard::Ps2, held);
    let held = held | more(s.altgr, s.caps, again);
    if key == Some(Key::Escape) {
        crate::drivers::splash::esc(); // Esc during boot shows the log
    }
    if let Some(k) = key
        && crate::input::grabbed()
    {
        drop(s);
        crate::input::push(key_event(k, held));
        return;
    }
    let key = key.map(console_key);
    if key == Some(Key::Ctrl('c')) {
        drop(s);
        crate::process::console_interrupt();
        return;
    }
    if let Some(k) = key {
        let next = (s.head + 1) % BUFFER;
        if next != s.tail {
            let h = s.head;
            s.buf[h] = Some(k);
            s.head = next;
        }
    }
}

/// Deliver a key from any keyboard (PS/2, USB): to the desktop when it holds
/// the input grab, Ctrl+C to the console's foreground programs, otherwise
/// into the console buffer. `held`: see [`held`].
pub fn deliver(k: Key, held: i32) {
    if k == Key::Escape {
        crate::drivers::splash::esc(); // Esc during boot shows the log
    }
    if crate::input::grabbed() {
        crate::input::push(key_event(k, held));
    } else if k == Key::Ctrl('c') {
        crate::process::console_interrupt();
    } else {
        push_key(console_key(k));
    }
}

fn console_key(key: Key) -> Key {
    match key {
        Key::CtrlTab(_) => Key::Tab,
        Key::CtrlDigit(n) => Key::Char(char::from(b'0' + n)),
        Key::Extra(shift) => Key::Char(if shift { '>' } else { '<' }),
        other => other,
    }
}

/// Shift, Ctrl and Alt as the bits of a key event.
pub fn held(shift: bool, ctrl: bool, alt: bool) -> i32 {
    use crate::input::{HELD_ALT, HELD_CTRL, HELD_SHIFT};
    let bit = |on, b| if on { b } else { 0 };
    bit(shift, HELD_SHIFT) | bit(ctrl, HELD_CTRL) | bit(alt, HELD_ALT)
}

/// The rest of what goes with a key, as bits of its event.
pub fn more(altgr: bool, caps: bool, again: bool) -> i32 {
    use crate::input::{HELD_ALTGR, HELD_CAPS, HELD_REPEAT};
    let bit = |on, b| if on { b } else { 0 };
    bit(altgr, HELD_ALTGR) | bit(caps, HELD_CAPS) | bit(again, HELD_REPEAT)
}

fn key_event(k: Key, held: i32) -> crate::input::Event {
    use crate::input::keycode::*;
    let (ch, code) = match k {
        Key::Char(c) => (c as u32, 0),
        Key::Enter => ('\n' as u32, ENTER),
        Key::Backspace => (8, BACKSPACE),
        Key::Tab => ('\t' as u32, TAB),
        Key::Escape => (27, ESCAPE),
        Key::Up => (0, UP),
        Key::Down => (0, DOWN),
        Key::Left => (0, LEFT),
        Key::Right => (0, RIGHT),
        Key::Home => (0, HOME),
        Key::End => (0, END),
        Key::Delete => (0, DELETE),
        Key::PageUp => (0, PAGE_UP),
        Key::PageDown => (0, PAGE_DOWN),
        Key::ShiftPageUp => (0, SHIFT_PAGE_UP),
        Key::ShiftPageDown => (0, SHIFT_PAGE_DOWN),
        Key::Ctrl(c) => (0, CTRL_BASE + (c as i32 - 'a' as i32)),
        Key::CtrlTab(false) => (0, CTRL_TAB),
        Key::CtrlTab(true) => (0, CTRL_SHIFT_TAB),
        Key::CtrlDigit(n) => (0, CTRL_ONE + i32::from(n) - 1),
        Key::AltTab => (0, ALT_TAB),
        Key::Layout => (0, LAYOUT),
        Key::Super => (0, SUPER),
        Key::PrintScreen => (0, PRINT_SCREEN),
        Key::Extra(shift) => (if shift { '>' } else { '<' } as u32, EXTRA),
    };
    crate::input::Event {
        kind: crate::input::KIND_KEY,
        a: ch,
        b: code,
        c: 1 | held,
    }
}

pub fn has_key() -> bool {
    let s = STATE.lock();
    s.head != s.tail
}

/// Queue a key from another input source (the serial console).
pub fn push_key(k: Key) {
    let mut s = STATE.lock();
    let next = (s.head + 1) % BUFFER;
    if next != s.tail {
        let h = s.head;
        s.buf[h] = Some(k);
        s.head = next;
    }
}

/// Pop the next key, if any.
pub fn read_key() -> Option<Key> {
    let mut s = STATE.lock();
    if s.head == s.tail {
        return None;
    }
    let t = s.tail;
    s.tail = (t + 1) % BUFFER;
    s.buf[t].take()
}

/// Inject a scancode as if typed, via the i8042 "write keyboard output
/// buffer" command. Raises IRQ1 exactly like a real key press.
#[cfg_attr(not(feature = "ktest"), allow(dead_code))]
pub fn inject_scancode(code: u8) {
    // SAFETY: standard i8042 command 0xD2; wait until the input buffer is empty.
    unsafe {
        while inb(STATUS) & 2 != 0 {}
        outb(STATUS, 0xD2);
        while inb(STATUS) & 2 != 0 {}
        outb(DATA, code);
    }
}

/// Decoder checks that need no hardware.
#[cfg(feature = "ktest")]
pub fn self_test() {
    let mut s = State {
        shift: false,
        ctrl: false,
        alt: false,
        altgr: false,
        caps: false,
        down: 0,
        extended: false,
        buf: [None; BUFFER],
        head: 0,
        tail: 0,
    };
    assert_eq!(decode(&mut s, 0x1E), Some(Key::Char('a')));
    assert_eq!(decode(&mut s, 0x9E), None); // release
    decode(&mut s, 0x1D);
    assert_eq!(decode(&mut s, 0x02), Some(Key::CtrlDigit(1)));
    assert_eq!(decode(&mut s, 0x82), None);
    assert_eq!(decode(&mut s, 0x0F), Some(Key::CtrlTab(false)));
    decode(&mut s, 0x2A);
    assert_eq!(decode(&mut s, 0x0F), Some(Key::CtrlTab(true)));
    decode(&mut s, 0x9D);
    decode(&mut s, 0xAA);
    decode(&mut s, 0x2A); // shift down
    assert_eq!(decode(&mut s, 0x02), Some(Key::Char('!')));
    decode(&mut s, 0xAA); // shift up
    decode(&mut s, 0x3A); // caps lock on
    assert_eq!(decode(&mut s, 0x1E), Some(Key::Char('A')));
    assert_eq!(
        decode(&mut s, 0x02),
        Some(Key::Char('1')),
        "caps lock leaves digits"
    );
    decode(&mut s, 0x3A);
    assert_eq!(decode(&mut s, 0xE0), None); // extended prefix
    assert_eq!(decode(&mut s, 0x48), Some(Key::Up));
    assert_eq!(decode(&mut s, 0xE0), None);
    assert_eq!(decode(&mut s, 0xC8), None, "arrow release ignored");
    assert_eq!(decode(&mut s, 0x0E), Some(Key::Backspace));
    // Print Screen: E0 2A E0 37, then E0 B7 E0 AA. Shift stays as it was.
    let press = [0xE0, 0x2A, 0xE0, 0x37].map(|c| decode(&mut s, c));
    assert_eq!(press, [None, None, None, Some(Key::PrintScreen)]);
    assert!(!s.shift);
    let release = [0xE0, 0xB7, 0xE0, 0xAA].map(|c| decode(&mut s, c));
    assert_eq!(release, [None; 4]);
    assert_eq!(decode(&mut s, 0x54), Some(Key::PrintScreen), "with Alt");
    // The right Alt is told from the left one, and is an Alt too.
    decode(&mut s, 0xE0);
    decode(&mut s, 0x38);
    assert!(s.altgr && !s.alt);
    assert_eq!(decode(&mut s, 0x0F), Some(Key::AltTab));
    decode(&mut s, 0xE0);
    decode(&mut s, 0xB8);
    assert!(!s.altgr);
    assert_eq!(decode(&mut s, 0x56), Some(Key::Extra(false)));
    assert_eq!(decode(&mut s, 0xD6), None);
    // A key held says so again; let go and pressed, it is pressed anew.
    s.down = 0;
    let codes = [0x1E, 0x1E, 0x9E, 0x1E, 0x30, 0x1E, 0x9E, 0xB0];
    let told = codes.map(|c| again(&mut s, c));
    assert_eq!(
        told,
        [false, true, false, false, false, false, false, false]
    );
    // What is held goes with the key: Ctrl and =, Shift+Ctrl and Left.
    decode(&mut s, 0x1D);
    let zoom = decode(&mut s, 0x0D).map(|k| key_event(k, held(s.shift, s.ctrl, s.alt)));
    assert_eq!(
        zoom.map(|e| (e.a, e.b, e.c)),
        Some(('=' as u32, 0, 1 | crate::input::HELD_CTRL))
    );
    decode(&mut s, 0x2A);
    decode(&mut s, 0xE0);
    let word = decode(&mut s, 0x4B).map(|k| key_event(k, held(s.shift, s.ctrl, s.alt)));
    assert_eq!(
        word.map(|e| (e.a, e.b, e.c)),
        Some((
            0,
            crate::input::keycode::LEFT,
            1 | crate::input::HELD_CTRL | crate::input::HELD_SHIFT
        ))
    );
}
