// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The Terminal: a program behind pipes, and a VT100-style screen for its
//! output. The same subset of ANSI as the kernel console (so full-screen
//! programs such as `edit` and BusyBox `vi` work in both): cursor movement
//! and position, erase in display and line, scroll regions, inserting and
//! deleting lines, bold, reverse and the 16 colours, hiding the cursor, and
//! the cursor position report (`ESC [ 6 n`), which programs use to learn
//! the window size.

use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use libsefar as os;

/// One character cell. Colours: 0 = default, 1..=16 = ANSI colour + 1.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub ch: char,
    pub fg: u8,
    pub bg: u8,
    pub bold: bool,
    pub reverse: bool,
}

impl Cell {
    pub const BLANK: Cell = Cell {
        ch: ' ',
        fg: 0,
        bg: 0,
        bold: false,
        reverse: false,
    };
}

enum State {
    Normal,
    Esc,
    Csi,
}

pub struct Term {
    pub cols: i32,
    pub rows: i32,
    pub cells: Vec<Cell>,
    pub cx: i32,
    pub cy: i32,
    pub stdin: u64,
    pub stdout: u64,
    /// On a pseudo-terminal (stdin and stdout are its master).
    pub tty: bool,
    pub pid: u64,
    pub alive: bool,
    pub cursor_on: bool,
    /// Attributes for new text.
    pen: Cell,
    state: State,
    params: Vec<u16>,
    private: bool,
    utf8: Vec<u8>,
    saved: (i32, i32),
    /// Scroll region, rows top..=bottom.
    top: i32,
    bottom: i32,
    /// Lines that scrolled off the top, oldest first (at most `HISTORY`).
    pub history: VecDeque<Vec<Cell>>,
    /// How many lines back the window shows (0: the live screen).
    pub view: i32,
    /// Lines forgotten from the front of `history`: a line's number is
    /// `gone` and its place from there, and stays while it is kept.
    gone: i64,
    /// The selection: where it was begun, and its other end.
    sel: Option<(Spot, Spot)>,
    /// The program asked for pasted text to be marked (`ESC [ ? 2004 h`).
    pub brackets: bool,
    /// Several lines to paste, waiting for the person's answer.
    pub ask: Option<String>,
}

/// A place between two characters: a line's number, and a column.
pub type Spot = (i64, i32);

/// The most a terminal takes at once: the kernel keeps 64 KiB of typing,
/// and drops the rest.
const MOST_PASTED: usize = 60_000;

/// Lines kept for scrolling back.
const HISTORY: usize = 3000;

impl Term {
    /// A program on a pseudo-terminal: it sees a real terminal (window
    /// size, line mode, Ctrl+C as a signal), as bash needs.
    pub fn spawn_tty(cols: i32, rows: i32, path: &str, argv: &[&str]) -> os::Result<Term> {
        let (master, slave) = os::pty_open(cols as u32, rows as u32)?;
        os::dup2(slave, 2)?;
        let r = os::spawn(path, argv, slave, slave);
        os::dup2(crate::SAVED_STDERR, 2)?;
        let _ = os::close(slave);
        let pid = match r {
            Ok(pid) => pid,
            Err(e) => {
                let _ = os::close(master);
                return Err(e);
            }
        };
        let _ = os::pty_leader(master, pid);
        let mut t = Term::new(cols, rows, master, master, pid);
        t.tty = true;
        Ok(t)
    }

    pub fn spawn(cols: i32, rows: i32, path: &str, argv: &[&str]) -> os::Result<Term> {
        let (in_r, in_w) = os::pipe()?;
        let (out_r, out_w) = os::pipe()?;
        // The child inherits fd 2: point it at the terminal for the spawn.
        os::dup2(out_w, 2)?;
        let r = os::spawn(path, argv, in_r, out_w);
        os::dup2(crate::SAVED_STDERR, 2)?;
        let _ = os::close(in_r);
        let _ = os::close(out_w);
        let pid = r?;
        Ok(Term::new(cols, rows, in_w, out_r, pid))
    }

    fn new(cols: i32, rows: i32, in_w: u64, out_r: u64, pid: u64) -> Term {
        Term {
            tty: false,
            cols,
            rows,
            cells: vec![Cell::BLANK; (cols * rows) as usize],
            cx: 0,
            cy: 0,
            stdin: in_w,
            stdout: out_r,
            pid,
            alive: true,
            cursor_on: true,
            pen: Cell::BLANK,
            state: State::Normal,
            params: Vec::new(),
            private: false,
            utf8: Vec::new(),
            saved: (0, 0),
            top: 0,
            bottom: rows - 1,
            history: VecDeque::new(),
            view: 0,
            gone: 0,
            sel: None,
            brackets: false,
            ask: None,
        }
    }

    pub fn cell(&self, col: i32, row: i32) -> Cell {
        self.cells[(row * self.cols + col) as usize]
    }

    /// The cell shown at (col, row): from the history when scrolled back.
    pub fn shown(&self, col: i32, row: i32) -> Cell {
        let back = self.view.clamp(0, self.history.len() as i32);
        let line = self.history.len() as i32 - back + row;
        if line < self.history.len() as i32 {
            self.history[line as usize]
                .get(col as usize)
                .copied()
                .unwrap_or(Cell::BLANK)
        } else {
            self.cell(col, line - self.history.len() as i32)
        }
    }

    /// The text of the shown row `row`.
    pub fn shown_text(&self, row: i32) -> String {
        (0..self.cols).map(|c| self.shown(c, row).ch).collect()
    }

    /// The number of the line in the shown row `row`.
    pub fn line_no(&self, row: i32) -> i64 {
        let len = self.history.len() as i64;
        self.gone + len - (self.view as i64).clamp(0, len) + row as i64
    }

    fn line(&self, n: i64) -> &[Cell] {
        let at = (n - self.gone).max(0) as usize;
        match at.checked_sub(self.history.len()) {
            None => &self.history[at],
            Some(row) => {
                let c = self.cols as usize;
                self.cells.get(row * c..(row + 1) * c).unwrap_or(&[])
            }
        }
    }

    /// The first and the last line there is.
    fn lines(&self) -> (i64, i64) {
        let end = self.gone + self.history.len() as i64 + self.rows as i64;
        (self.gone, end - 1)
    }

    pub fn sel_start(&mut self, at: Spot) {
        self.sel = Some((at, at));
    }

    pub fn sel_to(&mut self, at: Spot) {
        if let Some(s) = &mut self.sel {
            s.1 = at;
        }
    }

    pub fn sel_clear(&mut self) {
        self.sel = None;
    }

    /// Select what is between the spaces round `at` (a word, a path).
    pub fn sel_word(&mut self, at: Spot) {
        let line = self.line(at.0);
        let ink = |c: &Cell| c.ch != ' ';
        let mid = (at.1.max(0) as usize).min(line.len());
        let a = mid - line[..mid].iter().rev().take_while(|c| ink(c)).count();
        let b = mid + line[mid..].iter().take_while(|c| ink(c)).count();
        self.sel = Some(((at.0, a as i32), (at.0, b as i32)));
    }

    pub fn sel_line(&mut self, n: i64) {
        self.sel = Some(((n, 0), (n, self.cols)));
    }

    pub fn sel_all(&mut self) {
        let (a, b) = self.lines();
        self.sel = Some(((a, 0), (b, self.cols)));
    }

    /// The selection, its start before its end; None: nothing is selected.
    pub fn selection(&self) -> Option<(Spot, Spot)> {
        let (a, b) = self.sel?;
        let (first, _) = self.lines();
        let (a, b) = (a.min(b).max((first, 0)), a.max(b));
        (a < b).then_some((a, b))
    }

    /// The columns selected in line `n`, if any.
    pub fn selected_cols(&self, n: i64) -> Option<(i32, i32)> {
        let (a, b) = self.selection()?;
        if !(a.0..=b.0).contains(&n) {
            return None;
        }
        let from = if n == a.0 { a.1 } else { 0 };
        let to = if n == b.0 { b.1 } else { self.cols };
        (from < to).then_some((from, to))
    }

    /// The selected text: lines without the blanks at their ends, and a line
    /// that only went on because the window ended in one piece.
    pub fn selected_text(&self) -> String {
        let Some((a, b)) = self.selection() else {
            return String::new();
        };
        let mut out = String::new();
        for n in a.0..=b.0.min(self.lines().1) {
            let line = self.line(n);
            let (from, to) = self.selected_cols(n).unwrap_or((0, 0));
            let to = (to.max(0) as usize).min(line.len());
            let from = (from.max(0) as usize).min(to);
            let text: String = line[from..to].iter().map(|c| c.ch).collect();
            let goes_on = to == self.cols as usize && line.last().is_some_and(|c| c.ch != ' ');
            if goes_on {
                out.push_str(&text);
            } else {
                out.push_str(text.trim_end());
                if n < b.0 {
                    out.push('\n');
                }
            }
        }
        String::from(out.trim_end_matches('\n'))
    }

    /// Give the program pasted text, marked as such if it asked for that.
    /// Err: more than a terminal takes.
    pub fn paste(&mut self, text: String) -> Result<(), ()> {
        if text.len() > MOST_PASTED {
            return Err(());
        }
        let text = if self.brackets {
            alloc::format!("\x1b[200~{}\x1b[201~", text)
        } else {
            text
        };
        let mut rest = text.as_bytes();
        while let Ok(n @ 1..) = os::write(self.stdin, rest) {
            rest = &rest[n..];
            if rest.is_empty() {
                break;
            }
        }
        Ok(())
    }

    /// Scroll back (positive) or forward by `n` lines.
    pub fn scroll_back(&mut self, n: i32) {
        self.view = (self.view + n).clamp(0, self.history.len() as i32);
    }

    /// Keep a line that leaves the screen.
    fn remember(&mut self, row: i32) {
        let c = self.cols as usize;
        let start = row as usize * c;
        let mut line: Vec<Cell> = self.cells[start..start + c].to_vec();
        while line.last() == Some(&Cell::BLANK) {
            line.pop();
        }
        if self.history.len() == HISTORY {
            self.history.pop_front();
            self.gone += 1;
        } else if self.view > 0 {
            // Keep what the person is reading in place.
            self.view += 1;
        }
        self.history.push_back(line);
    }

    /// Change the grid size, keeping the newest lines.
    pub fn resize(&mut self, cols: i32, rows: i32) {
        let (cols, rows) = (cols.max(20), rows.max(4));
        self.sel = None;
        let mut cells = vec![Cell::BLANK; (cols * rows) as usize];
        let skip = (self.cy + 1 - rows).max(0);
        for r in 0..skip.min(self.rows) {
            self.remember(r);
        }
        for r in 0..rows.min(self.rows - skip) {
            for c in 0..cols.min(self.cols) {
                cells[(r * cols + c) as usize] = self.cell(c, r + skip);
            }
        }
        self.cy = (self.cy - skip).clamp(0, rows - 1);
        self.cx = self.cx.min(cols - 1);
        self.cols = cols;
        self.rows = rows;
        self.cells = cells;
        self.top = 0;
        self.bottom = rows - 1;
        if self.tty && self.stdin != u64::MAX {
            let _ = os::pty_resize(self.stdin, cols as u32, rows as u32);
        }
    }

    fn blank(&self) -> Cell {
        Cell {
            ch: ' ',
            ..Cell::BLANK
        }
    }

    /// Scroll rows top..=bottom up by `n` (new blank rows at the bottom).
    fn scroll_up(&mut self, top: i32, bottom: i32, n: i32) {
        let c = self.cols as usize;
        for _ in 0..n {
            // Only lines leaving the whole screen go to the history (not
            // those of a full-screen program's scroll region).
            if top == 0 && bottom == self.rows - 1 {
                self.remember(0);
            }
            let (a, b) = (top as usize * c, (bottom as usize + 1) * c);
            self.cells.copy_within(a + c..b, a);
            let blank = self.blank();
            self.cells[b - c..b].fill(blank);
        }
    }

    /// Scroll rows top..=bottom down by `n` (new blank rows at the top).
    fn scroll_down(&mut self, top: i32, bottom: i32, n: i32) {
        let c = self.cols as usize;
        for _ in 0..n {
            let (a, b) = (top as usize * c, (bottom as usize + 1) * c);
            self.cells.copy_within(a..b - c, a + c);
            let blank = self.blank();
            self.cells[a..a + c].fill(blank);
        }
    }

    fn newline(&mut self) {
        if self.cy == self.bottom {
            self.scroll_up(self.top, self.bottom, 1);
        } else if self.cy < self.rows - 1 {
            self.cy += 1;
        }
    }

    fn put(&mut self, ch: char) {
        if self.cx >= self.cols {
            self.cx = 0;
            self.newline();
        }
        let i = (self.cy * self.cols + self.cx) as usize;
        self.cells[i] = Cell { ch, ..self.pen };
        self.cx += 1;
    }

    fn clear(&mut self, from: usize, to: usize) {
        let blank = self.blank();
        let to = to.min(self.cells.len());
        if from < to {
            self.cells[from..to].fill(blank);
        }
    }

    pub fn feed(&mut self, data: &[u8]) {
        for &b in data {
            match self.state {
                State::Normal => self.normal(b),
                State::Esc => self.escape(b),
                State::Csi => self.csi_byte(b),
            }
        }
    }

    fn normal(&mut self, b: u8) {
        if !self.utf8.is_empty() || b >= 0x80 {
            self.utf8.push(b);
            match core::str::from_utf8(&self.utf8) {
                Ok(s) => {
                    let ch = s.chars().next().unwrap_or(' ');
                    self.utf8.clear();
                    self.put(ch);
                }
                Err(e) if e.error_len().is_some() || self.utf8.len() >= 4 => {
                    self.utf8.clear();
                    self.put('\u{fffd}');
                }
                Err(_) => {} // wait for the rest of the character
            }
            return;
        }
        match b {
            // As a terminal with ONLCR (the usual setting): a line feed
            // also returns to the first column.
            b'\n' => {
                self.cx = 0;
                self.newline();
            }
            b'\r' => self.cx = 0,
            0x08 => self.cx = (self.cx - 1).max(0),
            0x0c => {
                self.clear(0, self.cells.len());
                self.cx = 0;
                self.cy = 0;
            }
            b'\t' => {
                let next = ((self.cx / 8) + 1) * 8;
                while self.cx < next.min(self.cols) {
                    self.put(' ');
                }
            }
            0x1b => self.state = State::Esc,
            0x20..=0x7e => self.put(b as char),
            _ => {}
        }
    }

    fn escape(&mut self, b: u8) {
        self.state = State::Normal;
        match b {
            b'[' => {
                self.params.clear();
                self.params.push(0);
                self.private = false;
                self.state = State::Csi;
            }
            b'7' => self.saved = (self.cx, self.cy),
            b'8' => (self.cx, self.cy) = self.saved,
            b'M' => {
                // Reverse index: up, scrolling down at the region top.
                if self.cy == self.top {
                    self.scroll_down(self.top, self.bottom, 1);
                } else {
                    self.cy = (self.cy - 1).max(0);
                }
            }
            b'c' => {
                self.clear(0, self.cells.len());
                (self.cx, self.cy) = (0, 0);
                self.pen = Cell::BLANK;
            }
            _ => {}
        }
    }

    fn csi_byte(&mut self, b: u8) {
        match b {
            b'0'..=b'9' => {
                let p = self.params.last_mut().unwrap();
                *p = p.saturating_mul(10).saturating_add((b - b'0') as u16);
            }
            b';' if self.params.len() < 16 => self.params.push(0),
            b'?' | b'>' | b'=' => self.private = true,
            0x40..=0x7e => {
                self.state = State::Normal;
                self.csi(b);
            }
            _ => {}
        }
    }

    fn arg(&self, i: usize, default: i32) -> i32 {
        match self.params.get(i) {
            Some(&v) if v != 0 => v as i32,
            _ => default,
        }
    }

    fn csi(&mut self, fin: u8) {
        if self.private {
            for p in &self.params {
                match p {
                    25 => self.cursor_on = fin == b'h',
                    2004 => self.brackets = fin == b'h',
                    _ => {}
                }
            }
            return;
        }
        let (cols, rows) = (self.cols, self.rows);
        match fin {
            b'H' | b'f' => {
                self.cy = (self.arg(0, 1) - 1).clamp(0, rows - 1);
                self.cx = (self.arg(1, 1) - 1).clamp(0, cols - 1);
            }
            b'A' => self.cy = (self.cy - self.arg(0, 1)).max(0),
            b'B' => self.cy = (self.cy + self.arg(0, 1)).min(rows - 1),
            b'C' => self.cx = (self.cx + self.arg(0, 1)).min(cols - 1),
            b'D' => self.cx = (self.cx.min(cols - 1) - self.arg(0, 1)).max(0),
            b'G' => self.cx = (self.arg(0, 1) - 1).clamp(0, cols - 1),
            b'd' => self.cy = (self.arg(0, 1) - 1).clamp(0, rows - 1),
            b'J' => {
                let here = (self.cy * cols + self.cx.min(cols - 1)) as usize;
                match self.arg(0, 0) {
                    0 => self.clear(here, self.cells.len()),
                    1 => self.clear(0, here + 1),
                    _ => self.clear(0, self.cells.len()),
                }
            }
            b'K' => {
                let start = (self.cy * cols) as usize;
                let here = start + self.cx.min(cols - 1) as usize;
                let end = start + cols as usize;
                match self.arg(0, 0) {
                    0 => self.clear(here, end),
                    1 => self.clear(start, here + 1),
                    _ => self.clear(start, end),
                }
            }
            b'L' => {
                if (self.top..=self.bottom).contains(&self.cy) {
                    self.scroll_down(self.cy, self.bottom, self.arg(0, 1));
                }
            }
            b'M' => {
                if (self.top..=self.bottom).contains(&self.cy) {
                    self.scroll_up(self.cy, self.bottom, self.arg(0, 1));
                }
            }
            b'P' => {
                // Delete characters, shifting the rest of the line left.
                let n = self.arg(0, 1).min(cols - self.cx);
                let row = (self.cy * cols) as usize;
                let (x, end) = (row + self.cx as usize, row + cols as usize);
                self.cells.copy_within(x + n as usize..end, x);
                self.clear(end - n as usize, end);
            }
            b'@' => {
                let n = self.arg(0, 1).min(cols - self.cx);
                let row = (self.cy * cols) as usize;
                let (x, end) = (row + self.cx as usize, row + cols as usize);
                self.cells.copy_within(x..end - n as usize, x + n as usize);
                self.clear(x, x + n as usize);
            }
            b'X' => {
                let x = (self.cy * cols + self.cx) as usize;
                self.clear(x, x + self.arg(0, 1) as usize);
            }
            b'r' => {
                let top = (self.arg(0, 1) - 1).clamp(0, rows - 1);
                let bottom = (self.arg(1, rows) - 1).clamp(0, rows - 1);
                if top < bottom {
                    (self.top, self.bottom) = (top, bottom);
                }
                (self.cx, self.cy) = (0, 0);
            }
            b'm' => self.sgr(),
            b's' => self.saved = (self.cx, self.cy),
            b'u' => (self.cx, self.cy) = self.saved,
            b'n' if self.arg(0, 0) == 6 => {
                // Cursor position report: how programs learn the size.
                let reply = alloc::format!("\x1b[{};{}R", self.cy + 1, self.cx.min(cols - 1) + 1);
                let _ = os::write(self.stdin, reply.as_bytes());
            }
            _ => {}
        }
    }

    fn sgr(&mut self) {
        let params = self.params.clone();
        for p in params {
            match p {
                0 => self.pen = Cell::BLANK,
                1 => self.pen.bold = true,
                7 => self.pen.reverse = true,
                22 => self.pen.bold = false,
                27 => self.pen.reverse = false,
                30..=37 => self.pen.fg = (p - 30) as u8 + 1,
                39 => self.pen.fg = 0,
                40..=47 => self.pen.bg = (p - 40) as u8 + 1,
                49 => self.pen.bg = 0,
                90..=97 => self.pen.fg = (p - 90) as u8 + 9,
                100..=107 => self.pen.bg = (p - 100) as u8 + 9,
                _ => {}
            }
        }
    }

    pub fn close(&mut self) -> Option<u64> {
        if self.stdin != u64::MAX {
            let _ = os::close(self.stdin);
            if self.stdout != self.stdin {
                let _ = os::close(self.stdout);
            }
            self.stdin = u64::MAX;
            return Some(self.pid);
        }
        None
    }
}
