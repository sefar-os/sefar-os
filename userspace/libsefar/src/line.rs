// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Line input for native programs.
//!
//! The console and the desktop's Terminal send raw key bytes: printable
//! UTF-8, Enter as `\n`, Backspace as 0x7f or 0x08, Ctrl+letter as 1-26,
//! and the other keys as escape sequences (`ESC [ A` to `ESC [ D` for the
//! arrows, `ESC [ H`/`F` for Home/End, `ESC [ 3 ~` for Delete). Every
//! program that reads lines goes through here, so an arrow key never ends
//! up as `[A` in a line (or a password).
//!
//! Three ways to show what is typed:
//! - [`Echo::Full`]: a line editor (cursor keys, Home/End, Delete, history
//!   with Up/Down, Tab completion, Ctrl+A/E/U/K/L), redrawn with ANSI codes.
//!   For the shell on a terminal.
//! - [`Echo::Plain`]: characters echoed as typed, Backspace only, escape
//!   sequences ignored, no control codes in the output. For prompts read by
//!   programs too (the desktop's Assistant reads `ai -i` this way).
//! - [`Echo::Hidden`]: nothing shown but the newline after Enter
//!   (passwords); cursor keys ignored.
//! - [`Echo::Silent`]: no output at all (a shell reading a script).

use crate::sys::{read, write};
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Echo {
    Full,
    Plain,
    Hidden,
    /// Nothing at all, not even the newline after Enter (scripts).
    Silent,
}

/// Longest line accepted (characters).
const MAX: usize = 4096;

/// A key decoded from the input bytes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Char(char),
    Enter,
    Backspace,
    Delete,
    Tab,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    /// Ctrl + letter, lower case (Ctrl+D is `Ctrl('d')`).
    Ctrl(char),
    /// Escape on its own.
    Escape,
    /// End of input.
    Eof,
}

/// Raw mode on standard input while it lives, when that is a
/// pseudo-terminal (the desktop's Terminal): the kernel then neither
/// echoes nor keeps the line, so this module's own editing is the only one.
/// Dropping it puts the terminal back as it was, so the programs a shell
/// starts get line mode.
pub struct Raw(bool);

impl Raw {
    pub fn on() -> Raw {
        Raw(matches!(crate::sys::pty_raw(0, true), Ok(false)))
    }
}

impl Drop for Raw {
    fn drop(&mut self) {
        if self.0 {
            let _ = crate::sys::pty_raw(0, false);
        }
    }
}

/// Reads keys from file descriptor 0, a byte at a time (so that nothing
/// after the line is consumed).
pub struct Keys {
    /// Bytes put back, read before stdin (oldest first).
    back: Vec<u8>,
}

impl Default for Keys {
    fn default() -> Self {
        Self::new()
    }
}

impl Keys {
    pub const fn new() -> Keys {
        Keys { back: Vec::new() }
    }

    /// Put `bytes` back, to be read before anything else.
    pub fn unread(&mut self, bytes: &[u8]) {
        self.back.splice(0..0, bytes.iter().copied());
    }

    /// The next byte of input, or `None` at its end.
    pub fn byte(&mut self) -> Option<u8> {
        if !self.back.is_empty() {
            return Some(self.back.remove(0));
        }
        let mut b = [0u8; 1];
        match read(0, &mut b) {
            Ok(1) => Some(b[0]),
            _ => None,
        }
    }

    /// The next key, or `Eof`.
    pub fn key(&mut self) -> Key {
        let Some(b) = self.byte() else {
            return Key::Eof;
        };
        match b {
            b'\n' | b'\r' => Key::Enter,
            0x7f | 0x08 => Key::Backspace,
            b'\t' => Key::Tab,
            0x1b => self.escape(),
            1..=26 => Key::Ctrl((b'a' + b - 1) as char),
            0x20..=0x7e => Key::Char(b as char),
            0x80.. => self.utf8(b),
            _ => self.key(),
        }
    }

    fn escape(&mut self) -> Key {
        let Some(b) = self.byte() else {
            return Key::Escape;
        };
        if b != b'[' && b != b'O' {
            // Escape on its own, then another key: keep that key.
            self.back.insert(0, b);
            return Key::Escape;
        }
        // CSI: parameters (digits and ';') then a final byte.
        let mut param = 0u32;
        loop {
            let Some(c) = self.byte() else {
                return Key::Eof;
            };
            match c {
                b'0'..=b'9' => param = param.saturating_mul(10).saturating_add((c - b'0') as u32),
                b';' => param = 0,
                b'A' => return Key::Up,
                b'B' => return Key::Down,
                b'C' => return Key::Right,
                b'D' => return Key::Left,
                b'H' => return Key::Home,
                b'F' => return Key::End,
                b'~' => {
                    return match param {
                        1 | 7 => Key::Home,
                        4 | 8 => Key::End,
                        3 => Key::Delete,
                        5 => Key::PageUp,
                        6 => Key::PageDown,
                        _ => self.key(),
                    };
                }
                0x40..=0x7e => return self.key(), // a sequence we do not use
                _ => {}
            }
        }
    }

    fn utf8(&mut self, first: u8) -> Key {
        let len = match first {
            0xc0..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf7 => 4,
            _ => return self.key(),
        };
        let mut v = alloc::vec![first];
        for _ in 1..len {
            match self.byte() {
                Some(c) if c & 0xc0 == 0x80 => v.push(c),
                Some(c) => {
                    self.back.insert(0, c);
                    break;
                }
                None => break,
            }
        }
        match core::str::from_utf8(&v).ok().and_then(|s| s.chars().next()) {
            Some(c) => Key::Char(c),
            None => self.key(),
        }
    }
}

/// Tab completion: the word before the cursor to the words it could become.
pub type Complete<'a> = &'a dyn Fn(&str) -> Vec<String>;

/// A line editor with history.
pub struct Editor {
    keys: Keys,
    history: Vec<String>,
}

impl Default for Editor {
    fn default() -> Self {
        Self::new()
    }
}

/// Longest common prefix of `words`.
fn common_prefix(words: &[String]) -> String {
    let Some(first) = words.first() else {
        return String::new();
    };
    let mut n = first.chars().count();
    for w in &words[1..] {
        n = n.min(
            first
                .chars()
                .zip(w.chars())
                .take_while(|(a, b)| a == b)
                .count(),
        );
    }
    first.chars().take(n).collect()
}

impl Editor {
    pub const fn new() -> Editor {
        Editor {
            keys: Keys::new(),
            history: Vec::new(),
        }
    }

    /// Read a line after showing `prompt`. `complete` gets the word before
    /// the cursor and returns the words it could become (for Tab). `None`
    /// at end of input (Ctrl+D on an empty line).
    pub fn read(&mut self, prompt: &str, echo: Echo, complete: Option<Complete>) -> Option<String> {
        let _raw = Raw::on();
        crate::print!("{}", prompt);
        if echo != Echo::Full {
            return self.read_simple(echo);
        }
        let mut line: Vec<char> = Vec::new();
        let mut cur = 0usize;
        // Position in the history while browsing it (history.len() = the
        // line being typed), and that line, kept while browsing.
        let mut at = self.history.len();
        let mut typed: Vec<char> = Vec::new();
        loop {
            let key = self.keys.key();
            match key {
                Key::Eof => {
                    if line.is_empty() {
                        crate::print!("\n");
                        return None;
                    }
                    break;
                }
                Key::Ctrl('d') if line.is_empty() => {
                    crate::print!("\n");
                    return None;
                }
                Key::Enter => break,
                Key::Char(c) if line.len() < MAX => {
                    line.insert(cur, c);
                    cur += 1;
                }
                Key::Backspace if cur > 0 => {
                    cur -= 1;
                    line.remove(cur);
                }
                Key::Delete | Key::Ctrl('d') if cur < line.len() => {
                    line.remove(cur);
                }
                Key::Left | Key::Ctrl('b') if cur > 0 => cur -= 1,
                Key::Right | Key::Ctrl('f') if cur < line.len() => cur += 1,
                Key::Home | Key::Ctrl('a') => cur = 0,
                Key::End | Key::Ctrl('e') => cur = line.len(),
                Key::Ctrl('u') => {
                    line.drain(..cur);
                    cur = 0;
                }
                Key::Ctrl('k') => line.truncate(cur),
                Key::Ctrl('c') => {
                    crate::print!("^C\n");
                    return Some(String::new());
                }
                Key::Ctrl('l') => crate::print!("\x1b[2J\x1b[H"),
                Key::Up if at > 0 => {
                    if at == self.history.len() {
                        typed = line.clone();
                    }
                    at -= 1;
                    line = self.history[at].chars().collect();
                    cur = line.len();
                }
                Key::Down if at < self.history.len() => {
                    at += 1;
                    line = if at == self.history.len() {
                        typed.clone()
                    } else {
                        self.history[at].chars().collect()
                    };
                    cur = line.len();
                }
                Key::Tab => {
                    if let Some(f) = complete {
                        let start = line[..cur]
                            .iter()
                            .rposition(|c| *c == ' ')
                            .map_or(0, |i| i + 1);
                        let word: String = line[start..cur].iter().collect();
                        let options = f(&word);
                        let insert = match options.len() {
                            0 => None,
                            1 => Some(options[0].clone()),
                            _ => {
                                let p = common_prefix(&options);
                                if p.chars().count() > word.chars().count() {
                                    Some(p)
                                } else {
                                    // Nothing more to add: show the choices.
                                    crate::print!("\n");
                                    for o in options.iter().take(64) {
                                        crate::print!("{}  ", o);
                                    }
                                    crate::print!("\n{}", prompt);
                                    None
                                }
                            }
                        };
                        if let Some(w) = insert {
                            let new: Vec<char> = w.chars().collect();
                            line.splice(start..cur, new.iter().copied());
                            cur = start + new.len();
                            // A single complete word gets a space after it.
                            if options.len() == 1 && !w.ends_with('/') {
                                line.insert(cur, ' ');
                                cur += 1;
                            }
                        }
                    }
                }
                _ => continue,
            }
            // Redraw: back to the line start, the line, clear the rest,
            // then the cursor back where it belongs.
            let text: String = line.iter().collect();
            crate::print!("\r{}{}\x1b[K", prompt, text);
            let back = line.len() - cur;
            if back > 0 {
                crate::print!("\x1b[{}D", back);
            }
        }
        crate::print!("\n");
        let text: String = line.iter().collect();
        if !text.trim().is_empty() && self.history.last() != Some(&text) {
            self.history.push(text.clone());
            if self.history.len() > 500 {
                self.history.remove(0);
            }
        }
        Some(text)
    }

    fn read_simple(&mut self, echo: Echo) -> Option<String> {
        let mut line = String::new();
        loop {
            match self.keys.key() {
                Key::Eof => {
                    return if line.is_empty() {
                        None
                    } else {
                        if echo != Echo::Silent {
                            crate::print!("\n");
                        }
                        Some(line)
                    };
                }
                Key::Ctrl('d') if line.is_empty() => return None,
                Key::Enter => {
                    if echo != Echo::Silent {
                        crate::print!("\n");
                    }
                    return Some(line);
                }
                Key::Backspace => {
                    if line.pop().is_some() && echo == Echo::Plain {
                        let _ = write(1, b"\x08 \x08");
                    }
                }
                Key::Char(c) if line.chars().count() < MAX => {
                    line.push(c);
                    if echo == Echo::Plain {
                        crate::print!("{}", c);
                    }
                }
                _ => {}
            }
        }
    }
}

/// Read one line with [`Echo::Plain`] (or [`Echo::Hidden`] when `echo` is
/// false), no prompt, no history.
pub fn read_line(echo: bool) -> Option<String> {
    Editor::new().read("", if echo { Echo::Plain } else { Echo::Hidden }, None)
}
