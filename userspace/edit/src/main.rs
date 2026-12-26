// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! `edit FILE`: a small full-screen text editor for the console and the
//! desktop's Terminal.
//!
//! Keys: arrows, Home/End, Page Up/Down, Backspace/Delete, Enter, Tab;
//! Ctrl+S saves, Ctrl+Q quits (twice when there are unsaved changes),
//! Ctrl+L redraws. UTF-8 text, tabs kept as they are; files up to 1 MiB.
//! The screen size comes from the terminal (cursor position report), or is
//! 80 x 24 when the terminal does not answer.
#![no_std]
#![no_main]
extern crate alloc;
use alloc::string::String;
use alloc::vec::Vec;
use libsefar::line::{Key, Keys};
use libsefar::{self as os, entry, eprintln, o, print};

entry!(main);

const MAX_FILE: usize = 1 << 20;
const TAB: usize = 8;

struct Ed {
    path: String,
    lines: Vec<Vec<char>>,
    /// Cursor: line and character index.
    y: usize,
    x: usize,
    /// First line and display column shown.
    top: usize,
    left: usize,
    cols: usize,
    rows: usize,
    modified: bool,
    /// The file ended with a newline (kept when saving).
    final_newline: bool,
    message: String,
    quit_armed: bool,
    keys: Keys,
}

fn read_file(path: &str) -> Result<Option<Vec<u8>>, os::Errno> {
    let fd = match os::open(path, o::READ) {
        Ok(fd) => fd,
        Err(e) if e.0 == 2 => return Ok(None), // new file
        Err(e) => return Err(e),
    };
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        match os::read(fd, &mut buf) {
            Ok(0) => break,
            Ok(n) => {
                out.extend_from_slice(&buf[..n]);
                if out.len() > MAX_FILE {
                    let _ = os::close(fd);
                    return Err(os::Errno(27)); // too large
                }
            }
            Err(e) => {
                let _ = os::close(fd);
                return Err(e);
            }
        }
    }
    let _ = os::close(fd);
    Ok(Some(out))
}

/// Display width of `line[..upto]` (tabs to the next multiple of TAB).
fn width(line: &[char], upto: usize) -> usize {
    let mut w = 0;
    for &c in &line[..upto.min(line.len())] {
        w = if c == '\t' {
            (w / TAB + 1) * TAB
        } else {
            w + 1
        };
    }
    w
}

impl Ed {
    fn text(&self) -> String {
        let mut s = String::new();
        for (i, l) in self.lines.iter().enumerate() {
            s.extend(l.iter());
            if i + 1 < self.lines.len() || self.final_newline {
                s.push('\n');
            }
        }
        s
    }

    fn save(&mut self) {
        let text = self.text();
        let r = os::open(&self.path, o::WRITE | o::CREATE | o::TRUNCATE).and_then(|fd| {
            let mut done = 0;
            let b = text.as_bytes();
            let r = loop {
                if done == b.len() {
                    break Ok(());
                }
                match os::write(fd, &b[done..]) {
                    Ok(0) => break Err(os::Errno(28)),
                    Ok(n) => done += n,
                    Err(e) => break Err(e),
                }
            };
            let _ = os::close(fd);
            r
        });
        match r {
            Ok(()) => {
                self.modified = false;
                self.message = alloc::format!("Saved {} ({} bytes).", self.path, text.len());
            }
            Err(e) => {
                self.message = alloc::format!(
                    "Cannot save {}: {}. Nothing was lost; save elsewhere is not possible yet.",
                    self.path,
                    e
                );
            }
        }
    }

    fn clamp_x(&mut self) {
        self.x = self.x.min(self.lines[self.y].len());
    }

    /// Keep the cursor on screen.
    fn scroll(&mut self) {
        let text_rows = self.rows - 1;
        if self.y < self.top {
            self.top = self.y;
        }
        if self.y >= self.top + text_rows {
            self.top = self.y + 1 - text_rows;
        }
        let cx = width(&self.lines[self.y], self.x);
        if cx < self.left {
            self.left = cx;
        }
        if cx >= self.left + self.cols {
            self.left = cx + 1 - self.cols;
        }
    }

    fn draw(&mut self) {
        self.scroll();
        let mut out = String::from("\x1b[?25l\x1b[H");
        for r in 0..self.rows - 1 {
            let i = self.top + r;
            if let Some(line) = self.lines.get(i) {
                // Expand tabs, then show columns left..left+cols.
                let mut shown = String::new();
                let mut col = 0;
                for &c in line {
                    let cells = if c == '\t' {
                        (col / TAB + 1) * TAB - col
                    } else {
                        1
                    };
                    for k in 0..cells {
                        if col >= self.left && col < self.left + self.cols {
                            shown.push(if c == '\t' || k > 0 { ' ' } else { c });
                        }
                        col += 1;
                    }
                }
                out.push_str(&shown);
            } else {
                out.push_str("\x1b[2m~\x1b[22m");
            }
            out.push_str("\x1b[K\r\n");
        }
        // Status line.
        let name = if self.modified {
            alloc::format!("{} *", self.path)
        } else {
            self.path.clone()
        };
        let help = if self.message.is_empty() {
            "Ctrl+S save  Ctrl+Q quit  (Ctrl+C stops edit without saving)".into()
        } else {
            core::mem::take(&mut self.message)
        };
        let pos = alloc::format!("{}/{}", self.y + 1, self.lines.len());
        let mut status = alloc::format!(" {}  {}", name, help);
        let room = self.cols.saturating_sub(pos.len() + 1);
        let len = status.chars().count();
        if len > room {
            status = status.chars().take(room).collect();
        } else {
            status.extend(core::iter::repeat_n(' ', room - len));
        }
        out.push_str("\x1b[7m");
        out.push_str(&status);
        out.push_str(&pos);
        out.push_str(" \x1b[0m");
        let cy = self.y - self.top + 1;
        let cx = width(&self.lines[self.y], self.x) - self.left + 1;
        out.push_str(&alloc::format!("\x1b[{};{}H\x1b[?25h", cy, cx));
        let _ = os::write(1, out.as_bytes());
    }

    fn insert(&mut self, c: char) {
        self.lines[self.y].insert(self.x, c);
        self.x += 1;
        self.modified = true;
    }

    fn handle(&mut self, k: Key) -> bool {
        if k != Key::Ctrl('q') {
            self.quit_armed = false;
        }
        let page = self.rows.saturating_sub(2).max(1);
        match k {
            Key::Eof => return false,
            Key::Ctrl('q') => {
                if !self.modified || self.quit_armed {
                    return false;
                }
                self.quit_armed = true;
                self.message =
                    "Unsaved changes: Ctrl+Q again to quit without saving, Ctrl+S to save.".into();
            }
            Key::Ctrl('s') => self.save(),
            Key::Ctrl('l') => {
                (self.cols, self.rows) = query_size(&mut self.keys);
                let _ = os::write(1, b"\x1b[2J");
            }
            Key::Char(c) => self.insert(c),
            Key::Tab => self.insert('\t'),
            Key::Enter => {
                let rest = self.lines[self.y].split_off(self.x);
                self.lines.insert(self.y + 1, rest);
                self.y += 1;
                self.x = 0;
                self.modified = true;
            }
            Key::Backspace => {
                if self.x > 0 {
                    self.x -= 1;
                    self.lines[self.y].remove(self.x);
                    self.modified = true;
                } else if self.y > 0 {
                    let line = self.lines.remove(self.y);
                    self.y -= 1;
                    self.x = self.lines[self.y].len();
                    self.lines[self.y].extend(line);
                    self.modified = true;
                }
            }
            Key::Delete | Key::Ctrl('d') => {
                if self.x < self.lines[self.y].len() {
                    self.lines[self.y].remove(self.x);
                    self.modified = true;
                } else if self.y + 1 < self.lines.len() {
                    let next = self.lines.remove(self.y + 1);
                    self.lines[self.y].extend(next);
                    self.modified = true;
                }
            }
            Key::Left => {
                if self.x > 0 {
                    self.x -= 1;
                } else if self.y > 0 {
                    self.y -= 1;
                    self.x = self.lines[self.y].len();
                }
            }
            Key::Right => {
                if self.x < self.lines[self.y].len() {
                    self.x += 1;
                } else if self.y + 1 < self.lines.len() {
                    self.y += 1;
                    self.x = 0;
                }
            }
            Key::Up if self.y > 0 => {
                self.y -= 1;
                self.clamp_x();
            }
            Key::Down if self.y + 1 < self.lines.len() => {
                self.y += 1;
                self.clamp_x();
            }
            Key::Home | Key::Ctrl('a') => self.x = 0,
            Key::End | Key::Ctrl('e') => self.x = self.lines[self.y].len(),
            Key::PageUp => {
                self.y = self.y.saturating_sub(page);
                self.clamp_x();
            }
            Key::PageDown => {
                self.y = (self.y + page).min(self.lines.len() - 1);
                self.clamp_x();
            }
            _ => {}
        }
        true
    }
}

/// Ask the terminal for its size: move to the far bottom-right corner and
/// ask where the cursor is. 80 x 24 if no answer comes within half a
/// second (a pipe, a terminal without the query). Input that is not the
/// answer (keys typed ahead) is put back.
fn query_size(keys: &mut Keys) -> (usize, usize) {
    let _ = os::write(1, b"\x1b7\x1b[999;999H\x1b[6n\x1b8");
    let mut reply = Vec::new();
    for _ in 0..50 {
        if os::fd_ready(0) {
            let mut b = [0u8; 1];
            while reply.len() < 16 && os::fd_ready(0) && os::read(0, &mut b) == Ok(1) {
                reply.push(b[0]);
                if b[0] == b'R' || !b"\x1b[0123456789;".contains(&b[0]) {
                    break;
                }
            }
            break;
        }
        os::sleep_ms(10);
    }
    // ESC [ rows ; cols R
    let parsed = core::str::from_utf8(&reply)
        .ok()
        .and_then(|s| s.strip_prefix("\x1b["))
        .and_then(|s| s.strip_suffix('R'))
        .and_then(|s| s.split_once(';'))
        .and_then(|(r, c)| Some((c.parse::<usize>().ok()?, r.parse::<usize>().ok()?)));
    match parsed {
        Some((c, r)) if c >= 20 && r >= 4 => (c, r),
        _ => {
            keys.unread(&reply);
            (80, 24)
        }
    }
}

fn main(args: &[&str]) -> i32 {
    let Some(&path) = args.get(1) else {
        eprintln!("usage: edit FILE");
        return 2;
    };
    let data = match read_file(path) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("edit: {}: {}", path, e);
            return 1;
        }
    };
    let text = data
        .as_deref()
        .map(|d| String::from_utf8_lossy(d).into_owned())
        .unwrap_or_default();
    let final_newline = data.is_none() || text.ends_with('\n');
    let body = text.strip_suffix('\n').unwrap_or(&text);
    let mut lines: Vec<Vec<char>> = body.split('\n').map(|l| l.chars().collect()).collect();
    if lines.is_empty() {
        lines.push(Vec::new());
    }
    let _raw = libsefar::line::Raw::on();
    let mut keys = Keys::new();
    let (cols, rows) = query_size(&mut keys);
    let mut ed = Ed {
        path: path.into(),
        lines,
        y: 0,
        x: 0,
        top: 0,
        left: 0,
        cols,
        rows,
        modified: false,
        final_newline,
        message: if data.is_none() {
            alloc::format!("New file {}", path)
        } else {
            String::new()
        },
        quit_armed: false,
        keys,
    };
    let _ = os::write(1, b"\x1b[2J");
    loop {
        ed.draw();
        let k = ed.keys.key();
        if !ed.handle(k) {
            break;
        }
    }
    print!("\x1b[2J\x1b[H");
    0
}
