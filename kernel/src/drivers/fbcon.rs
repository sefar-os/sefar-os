// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Text console on the Limine framebuffer (8x16 Spleen font, BSD-2-Clause).
//!
//! Software rendering only. Called with the serial lock held, so it needs
//! no lock of its own.
//!
//! Understands the ANSI escape codes full-screen programs (BusyBox `vi`)
//! use: cursor position (`ESC[r;cH`), cursor moves, clear screen and line
//! (`J`, `K`), reverse video (`7m`, `m`), save and restore the cursor. The
//! cursor is shown as an underline.

use core::cell::UnsafeCell;

static FONT: &[u8; 256 * 16] = include_bytes!("font8x16.bin");
pub const CW: usize = 8;
pub const CH: usize = 16;

pub const FG: (u8, u8, u8) = (0xD0, 0xD0, 0xD0);
pub const BG: (u8, u8, u8) = (0x10, 0x14, 0x1C);

/// The rows of a letter, the left point in the top bit.
pub fn letter(ch: u8) -> &'static [u8] {
    &FONT[ch as usize * CH..][..CH]
}

struct Console {
    fb: *mut u8,
    width: usize,
    height: usize,
    pitch: usize,
    cols: usize,
    rows: usize,
    col: usize,
    row: usize,
    fg: u32,
    bg: u32,
    /// Normal colours (`fg`/`bg` swap for reverse video).
    normal: (u32, u32),
    esc: Esc,
    saved: (usize, usize),
    /// Where the underline cursor is drawn.
    cursor_at: Option<(usize, usize)>,
}

/// Escape-sequence parser state.
#[derive(Clone, Copy)]
#[allow(clippy::enum_variant_names)] // `Esc::Esc`: just after the ESC byte
enum Esc {
    None,
    Esc,
    Csi {
        p: [u16; 4],
        n: usize,
        private: bool,
    },
}

struct Cell(UnsafeCell<Option<Console>>);
// SAFETY: only accessed while holding the serial output lock.
unsafe impl Sync for Cell {}
static CONSOLE: Cell = Cell(UnsafeCell::new(None));

pub(crate) fn pack(fb: &crate::boot::Framebuffer, (r, g, b): (u8, u8, u8)) -> u32 {
    let c = |v: u8, size: u8, shift: u8| ((v as u32) >> (8 - size.min(8))) << shift;
    c(r, fb.red_mask_size, fb.red_mask_shift)
        | c(g, fb.green_mask_size, fb.green_mask_shift)
        | c(b, fb.blue_mask_size, fb.blue_mask_shift)
}

/// Set up the console. Must be called with the output lock held.
///
/// # Safety
/// Caller holds the serial output lock.
pub unsafe fn init() -> Option<(usize, usize)> {
    let fb = crate::boot::framebuffer()?;
    if fb.bpp != 32 || fb.memory_model != 1 {
        return None; // only 32-bit RGB for now
    }
    let con = Console {
        fb: fb.address,
        width: fb.width as usize,
        height: fb.height as usize,
        pitch: fb.pitch as usize,
        cols: fb.width as usize / CW,
        rows: fb.height as usize / CH,
        col: 0,
        row: 0,
        fg: pack(fb, FG),
        bg: pack(fb, BG),
        normal: (pack(fb, FG), pack(fb, BG)),
        esc: Esc::None,
        saved: (0, 0),
        cursor_at: None,
    };
    let size = (con.cols, con.rows);
    // SAFETY: caller holds the lock.
    let slot = unsafe { &mut *CONSOLE.0.get() };
    *slot = Some(con);
    slot.as_mut().unwrap().clear();
    Some(size)
}

impl Console {
    fn pixel(&mut self, x: usize, y: usize, c: u32) {
        // SAFETY: x < width and y < height, so the offset is inside the
        // framebuffer, which Limine mapped (and our HHDM keeps mapped).
        unsafe { (self.fb.add(y * self.pitch + x * 4) as *mut u32).write_volatile(c) };
    }

    fn clear(&mut self) {
        for y in 0..self.height {
            for x in 0..self.width {
                self.pixel(x, y, self.bg);
            }
        }
        self.col = 0;
        self.row = 0;
        self.cursor_at = None;
    }

    fn glyph(&mut self, ch: u8, col: usize, row: usize) {
        let g = &FONT[ch as usize * CH..][..CH];
        for (dy, bits) in g.iter().enumerate() {
            for dx in 0..CW {
                let c = if bits & (0x80 >> dx) != 0 {
                    self.fg
                } else {
                    self.bg
                };
                self.pixel(col * CW + dx, row * CH + dy, c);
            }
        }
    }

    fn scroll(&mut self) {
        let line = self.pitch * CH;
        let used = self.pitch * CH * self.rows;
        // SAFETY: both ranges are inside the framebuffer; `copy` allows overlap.
        unsafe { core::ptr::copy(self.fb.add(line), self.fb, used - line) };
        for y in (self.rows - 1) * CH..self.rows * CH {
            for x in 0..self.width {
                self.pixel(x, y, self.bg);
            }
        }
        self.row = self.rows - 1;
    }

    fn newline(&mut self) {
        self.col = 0;
        self.row += 1;
        if self.row == self.rows {
            self.scroll();
        }
    }

    /// Fill cells [c0, c1) of `row` with the background.
    fn clear_cells(&mut self, row: usize, c0: usize, c1: usize) {
        for y in row * CH..(row + 1) * CH {
            for x in c0 * CW..c1.min(self.cols) * CW {
                self.pixel(x, y, self.bg);
            }
        }
    }

    /// Show or hide the underline cursor (drawing it twice removes it).
    fn toggle_cursor(&mut self, col: usize, row: usize) {
        if col >= self.cols || row >= self.rows {
            return;
        }
        let (fg, bg) = self.normal;
        for y in row * CH + CH - 2..row * CH + CH {
            for x in col * CW..(col + 1) * CW {
                // SAFETY: inside the framebuffer (col < cols, row < rows).
                let p =
                    unsafe { (self.fb.add(y * self.pitch + x * 4) as *const u32).read_volatile() };
                self.pixel(x, y, if p == fg { bg } else { fg });
            }
        }
    }

    /// Finish a CSI sequence with its final byte.
    fn csi(&mut self, fin: u8, p: [u16; 4], n: usize, private: bool) {
        let arg = |i: usize, d: usize| if i < n && p[i] != 0 { p[i] as usize } else { d };
        if private {
            return; // ?25h, ?1049h, ...: nothing to do
        }
        match fin {
            b'H' | b'f' => {
                self.row = (arg(0, 1) - 1).min(self.rows - 1);
                self.col = (arg(1, 1) - 1).min(self.cols - 1);
            }
            b'A' => self.row = self.row.saturating_sub(arg(0, 1)),
            b'B' => self.row = (self.row + arg(0, 1)).min(self.rows - 1),
            b'C' => self.col = (self.col + arg(0, 1)).min(self.cols - 1),
            b'D' => self.col = self.col.saturating_sub(arg(0, 1)),
            b'G' => self.col = (arg(0, 1) - 1).min(self.cols - 1),
            b'd' => self.row = (arg(0, 1) - 1).min(self.rows - 1),
            b'J' => {
                let (c, r) = (self.col, self.row);
                match arg(0, 0) {
                    0 => {
                        self.clear_cells(r, c, self.cols);
                        for row in r + 1..self.rows {
                            self.clear_cells(row, 0, self.cols);
                        }
                    }
                    1 => {
                        for row in 0..r {
                            self.clear_cells(row, 0, self.cols);
                        }
                        self.clear_cells(r, 0, c + 1);
                    }
                    _ => {
                        for row in 0..self.rows {
                            self.clear_cells(row, 0, self.cols);
                        }
                    }
                }
            }
            b'K' => {
                let (c, r) = (self.col, self.row);
                match arg(0, 0) {
                    0 => self.clear_cells(r, c, self.cols),
                    1 => self.clear_cells(r, 0, c + 1),
                    _ => self.clear_cells(r, 0, self.cols),
                }
            }
            b'm' => {
                // `ESC[m` alone means `ESC[0m`.
                let codes: &[u16] = if n == 0 { &[0] } else { &p[..n] };
                for &code in codes {
                    match code {
                        0 | 27 => (self.fg, self.bg) = self.normal,
                        7 => (self.fg, self.bg) = (self.normal.1, self.normal.0),
                        _ => {} // colours and bold: kept plain
                    }
                }
            }
            b'n' if arg(0, 0) == 6 => {
                // Cursor position report (programs learn the screen size
                // by asking after moving to the bottom-right corner).
                let reply =
                    alloc::format!("\x1b[{};{}R", self.row + 1, self.col.min(self.cols - 1) + 1);
                crate::fs::file::push_input(reply.as_bytes());
            }
            b's' => self.saved = (self.col, self.row),
            b'u' => (self.col, self.row) = self.saved,
            _ => {}
        }
    }

    fn put(&mut self, b: u8) {
        match self.esc {
            Esc::Esc => {
                self.esc = match b {
                    b'[' => Esc::Csi {
                        p: [0; 4],
                        n: 0,
                        private: false,
                    },
                    b'7' => {
                        self.saved = (self.col, self.row);
                        Esc::None
                    }
                    b'8' => {
                        (self.col, self.row) = self.saved;
                        Esc::None
                    }
                    _ => Esc::None,
                };
                return;
            }
            Esc::Csi {
                mut p,
                mut n,
                mut private,
            } => {
                match b {
                    b'0'..=b'9' => {
                        let i = n.max(1) - 1;
                        if n == 0 {
                            n = 1;
                        }
                        if i < 4 {
                            p[i] = p[i].saturating_mul(10).saturating_add((b - b'0') as u16);
                        }
                    }
                    b';' => n = (n.max(1) + 1).min(5),
                    b'?' | b'>' | b'=' => private = true,
                    0x40..=0x7e => {
                        self.esc = Esc::None;
                        self.csi(b, p, n.min(4), private);
                        return;
                    }
                    _ => {}
                }
                self.esc = Esc::Csi { p, n, private };
                return;
            }
            Esc::None => {}
        }
        match b {
            0x1b => self.esc = Esc::Esc,
            0x07 => {} // bell
            b'\n' => self.newline(),
            b'\r' => self.col = 0,
            0x0c => self.clear(), // form feed: clear screen
            0x08 => {
                if self.col > 0 {
                    self.col -= 1;
                }
            }
            b'\t' => {
                for _ in 0..(4 - self.col % 4) {
                    self.put(b' ');
                }
            }
            _ => {
                if self.col == self.cols {
                    self.newline();
                }
                let ch = if (0x20..0x7F).contains(&b) { b } else { b'?' };
                self.glyph(ch, self.col, self.row);
                self.col += 1;
            }
        }
    }
}

static ENABLED: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(true);

/// Stop (false) or resume (true) drawing; the desktop owns the screen while
/// disabled. Resuming clears the screen.
pub fn set_enabled(on: bool) {
    let _g = crate::serial::lock();
    // The desktop takes the screen, or the text console comes back: either
    // way the boot splash is over.
    crate::drivers::splash::stop_locked();
    ENABLED.store(on, core::sync::atomic::Ordering::SeqCst);
    if on {
        // SAFETY: we hold the output lock.
        if let Some(c) = unsafe { (*CONSOLE.0.get()).as_mut() } {
            c.clear();
        }
    }
}

/// Clear the screen and put the cursor home.
///
/// # Safety
/// The caller holds the output lock.
pub unsafe fn clear_locked() {
    // SAFETY: the caller holds the output lock.
    if let Some(c) = unsafe { (*CONSOLE.0.get()).as_mut() } {
        c.clear();
    }
}

pub fn enabled() -> bool {
    ENABLED.load(core::sync::atomic::Ordering::SeqCst)
}

/// Write text to the screen if the console is up.
///
/// # Safety
/// Caller holds the serial output lock.
pub unsafe fn write(s: &str) {
    if !enabled() {
        return;
    }
    // SAFETY: caller holds the lock.
    if let Some(c) = unsafe { (*CONSOLE.0.get()).as_mut() } {
        if let Some((col, row)) = c.cursor_at.take() {
            c.toggle_cursor(col, row);
        }
        for b in s.bytes() {
            c.put(b);
        }
        let (col, row) = (c.col.min(c.cols - 1), c.row);
        c.toggle_cursor(col, row);
        c.cursor_at = Some((col, row));
    }
}

/// Text size of the screen console (columns, rows), if it is up.
pub fn size() -> Option<(usize, usize)> {
    let _g = crate::serial::lock();
    // SAFETY: we hold the lock.
    unsafe { (*CONSOLE.0.get()).as_ref().map(|c| (c.cols, c.rows)) }
}

/// Number of foreground pixels in the cell at (col, row), for tests.
#[cfg(feature = "ktest")]
pub fn lit_pixels(col: usize, row: usize) -> Option<usize> {
    let _g = crate::serial::lock();
    // SAFETY: we hold the lock.
    let c = unsafe { (*CONSOLE.0.get()).as_ref()? };
    let mut n = 0;
    // The underline cursor is not text: leave its two rows out.
    let rows = if c.cursor_at == Some((col, row)) {
        CH - 2
    } else {
        CH
    };
    for y in row * CH..row * CH + rows {
        for x in col * CW..(col + 1) * CW {
            // SAFETY: inside the framebuffer.
            let p = unsafe { (c.fb.add(y * c.pitch + x * 4) as *const u32).read_volatile() };
            n += (p == c.fg) as usize;
        }
    }
    Some(n)
}

/// Current cursor position (col, row), for tests.
#[cfg(feature = "ktest")]
pub fn cursor() -> Option<(usize, usize)> {
    let _g = crate::serial::lock();
    // SAFETY: we hold the lock.
    unsafe { (*CONSOLE.0.get()).as_ref().map(|c| (c.col, c.row)) }
}
