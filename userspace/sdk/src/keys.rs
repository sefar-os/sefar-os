// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Keys from the desktop.
//!
//! The desktop's Wayland server sends each character typed as the Linux
//! key that types it on a US keyboard, with Shift or Ctrl held around it
//! (see `wayland.rs` in the desktop). This reads them back with the same
//! table, so no keymap compiler is needed. Characters a US keyboard
//! cannot type (Arabic letters) arrive as text (`sefar_text_v1`).

/// A key typed in the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// A character; a line break is Alt and Enter.
    Char(char),
    /// Ctrl and a letter, in lower case: Ctrl+C is `Ctrl('c')`.
    Ctrl(char),
    Enter,
    Backspace,
    Tab,
    Escape,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    Delete,
    PageUp,
    PageDown,
}

// Modifier masks of the server's keymap.
pub(crate) const SHIFT: u32 = 1;
pub(crate) const CTRL: u32 = 4;
pub(crate) const ALT: u32 = 8;

/// The key a Linux key code `code` is, with modifiers `mods` held.
pub(crate) fn from_linux(code: u32, mods: u32) -> Option<Key> {
    let special = match code {
        1 => Key::Escape,
        14 => Key::Backspace,
        15 => Key::Tab,
        28 if mods & ALT != 0 => Key::Char('\n'),
        28 => Key::Enter,
        102 => Key::Home,
        103 => Key::Up,
        104 => Key::PageUp,
        105 => Key::Left,
        106 => Key::Right,
        107 => Key::End,
        108 => Key::Down,
        109 => Key::PageDown,
        111 => Key::Delete,
        _ => return printable(code, mods),
    };
    Some(special)
}

fn printable(code: u32, mods: u32) -> Option<Key> {
    let shift = mods & SHIFT != 0;
    if let Some(c) = letter(code) {
        if mods & CTRL != 0 {
            return Some(Key::Ctrl(c));
        }
        return Some(Key::Char(if shift { c.to_ascii_uppercase() } else { c }));
    }
    // (key, plain, with Shift)
    const OTHERS: [(u32, char, char); 22] = [
        (2, '1', '!'),
        (3, '2', '@'),
        (4, '3', '#'),
        (5, '4', '$'),
        (6, '5', '%'),
        (7, '6', '^'),
        (8, '7', '&'),
        (9, '8', '*'),
        (10, '9', '('),
        (11, '0', ')'),
        (12, '-', '_'),
        (13, '=', '+'),
        (26, '[', '{'),
        (27, ']', '}'),
        (39, ';', ':'),
        (40, '\'', '"'),
        (41, '`', '~'),
        (43, '\\', '|'),
        (51, ',', '<'),
        (52, '.', '>'),
        (53, '/', '?'),
        (57, ' ', ' '),
    ];
    let &(_, plain, shifted) = OTHERS.iter().find(|k| k.0 == code)?;
    Some(Key::Char(if shift { shifted } else { plain }))
}

/// The lower-case letter of a key.
fn letter(code: u32) -> Option<char> {
    const ROWS: [(&str, u32); 3] = [("qwertyuiop", 16), ("asdfghjkl", 30), ("zxcvbnm", 44)];
    ROWS.iter().find_map(|&(row, first)| {
        let i = code.checked_sub(first)? as usize;
        row.as_bytes().get(i).map(|&b| b as char)
    })
}
