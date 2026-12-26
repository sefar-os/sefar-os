// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! What the driver is doing, written on the screen itself: for a computer
//! that stops altogether, where the last picture is all that is left. Only
//! in a build with SEFAR_GEN7_NOTES set (docs/gpu-3d-plan.md, "تجمّد").
//!
//! Two lines in the lower left corner. `T` seconds since the start, `J`
//! jobs, `P` how often the same register was read again (in 4096s). Then the
//! register about to be read (`R`) or written (`W`, and with what), `C` for
//! caches written back, or `0FF` when the driver waits for the kernel: the
//! note is there before the step is taken.
//!
//! That is slow: a line for each register is more than half of a short job.
//! With SEFAR_GEN7_NOTES=jobs registers are left out until a job has failed:
//! then `C` says that the computer stopped inside a job, `0FF` between two.
//!
//! Five lines above those, about jobs that failed. `F` how many, `J` which
//! was the last, `E` 1 the blitter or 2 the render engine, `B` why
//! (`REASONS`), `C` the step about to be taken (`gen7::Step`; 7: none, the
//! engine is left as it is). `A` where the engine stopped in its ring, `C`
//! the command it was at. `D` the render engine's first fault and `B` the
//! blitter's. `1` to `4`: which parts of it are done, in the order of
//! `gen7::Found`. They stay, and `T` and `J` go on with every order: for a
//! computer that lives on, with every move of the pointer.
use core::cell::Cell;

/// Three by five points each, a row in three bits, the top row first.
const GLYPHS: [(u8, u16); 24] = [
    (b'0', 0o75557),
    (b'1', 0o26227),
    (b'2', 0o71747),
    (b'3', 0o71717),
    (b'4', 0o55711),
    (b'5', 0o74717),
    (b'6', 0o74757),
    (b'7', 0o71122),
    (b'8', 0o75757),
    (b'9', 0o75717),
    (b'A', 0o25755),
    (b'B', 0o65656),
    (b'C', 0o74447),
    (b'D', 0o65556),
    (b'E', 0o74647),
    (b'F', 0o74644),
    (b'J', 0o11157),
    (b'P', 0o75744),
    (b'R', 0o75765),
    (b'T', 0o72222),
    (b'W', 0o55775),
    (b'=', 0o07070),
    (b'-', 0o00700),
    (b' ', 0),
];
/// Screen points for a point of a glyph, and a line's length and height.
const SCALE: usize = 3;
const CHARS: usize = 22;
const LINE: usize = 7 * SCALE;
const PAPER: u32 = 0;
const INK: u32 = 0xff_ffff;

/// The number of each on the screen, from 1; 0 is any other.
const REASONS: [&str; 14] = [
    "the engine did not finish in time",
    "the register queue stays full",
    "the engine does not stop",
    "the ring stays on",
    "the engine stays stopped",
    "a ring register did not take its value",
    "the engine keeps old addresses",
    "the ring does not start",
    "the engine does not start",
    "the render engine cannot be kept awake",
    "the engines do not go to sleep",
    "the engines do not wake up",
    "the engines' threads are not ready",
    "a setting of the render engine does not hold",
];
const LINES: usize = 7;

/// How many things `found` tells of.
pub const FOUND: usize = 8;

/// The last failure.
#[derive(Clone, Copy, Default)]
struct Failure {
    count: u32,
    job: u32,
    engine: u32,
    why: u32,
    step: u32,
    /// By `gen7::Found`; none as long as it was not looked at.
    found: [Option<u32>; FOUND],
}

pub struct Notes {
    /// Registers too, not only jobs.
    every: bool,
    failure: Cell<Failure>,
    /// The first point of the upper line, and the points from one row of the
    /// screen to the next. 0: nothing to write on.
    at: u64,
    pitch: usize,
    began: u64,
    jobs: Cell<u32>,
    last: Cell<(u8, u32)>,
    again: Cell<u32>,
}

fn hex(to: &mut [u8], mut v: u32) {
    for c in to.iter_mut().rev() {
        *c = b"0123456789ABCDEF"[v as usize & 15];
        v >>= 4;
    }
}
fn decimal(to: &mut [u8], mut v: u32) {
    for c in to.iter_mut().rev() {
        *c = b'0' + (v % 10) as u8;
        v /= 10;
    }
}

impl Notes {
    /// # Safety
    /// `at` is a mapped picture of `height` rows of `pitch` bytes, 32 bits a
    /// point, for as long as this lives.
    pub unsafe fn new(
        at: u64,
        (width, height): (u32, u32),
        pitch: u64,
        now_us: u64,
        every: bool,
    ) -> Self {
        let room = width as usize >= CHARS * 4 * SCALE && height as usize >= LINES * LINE;
        let up = (u64::from(height).saturating_sub((LINES * LINE) as u64)) * pitch;
        Self {
            every,
            failure: Cell::default(),
            at: if room { at + up } else { 0 },
            pitch: pitch as usize / 4,
            began: now_us,
            jobs: Cell::new(0),
            last: Cell::new((0, 0)),
            again: Cell::new(0),
        }
    }

    fn line(&self, n: usize, text: &[u8; CHARS]) {
        if self.at == 0 {
            return;
        }
        for row in 0..LINE {
            let to = self.at as *mut u32;
            for (c, letter) in text.iter().enumerate() {
                let bits = GLYPHS.iter().find(|g| g.0 == *letter).map_or(0, |g| g.1);
                // A row of three bits, and one of paper beside it.
                let row_bits = match row / SCALE {
                    y @ 1..=5 => (bits >> (3 * (5 - y)) & 7) << 1,
                    _ => 0,
                };
                for x in 0..4 * SCALE {
                    let ink = row_bits >> (3 - x / SCALE) & 1 != 0;
                    let point = (n * LINE + row) * self.pitch + c * 4 * SCALE + x;
                    // SAFETY: `new` checked that two lines fit the picture.
                    unsafe { to.add(point).write_volatile(if ink { INK } else { PAPER }) };
                }
            }
        }
        // SAFETY: the picture is write-combining: out with it now.
        #[cfg(target_arch = "x86_64")]
        unsafe {
            core::arch::x86_64::_mm_sfence()
        };
    }

    fn head(&self, now_us: u64) {
        let mut t = *b"T      J        P     ";
        let seconds = now_us.wrapping_sub(self.began) / 1_000_000;
        decimal(&mut t[1..6], seconds as u32);
        decimal(&mut t[8..15], self.jobs.get());
        hex(&mut t[17..22], self.again.get() >> 12);
        self.line(LINES - 2, &t);
    }

    fn failures(&self) {
        let f = self.failure.get();
        let mut t = *b"F000                  ";
        decimal(&mut t[1..4], f.count);
        let mut found = [[b' '; CHARS]; 4];
        if f.count != 0 {
            t[5..].copy_from_slice(b"J        E  B  C ");
            decimal(&mut t[6..13], f.job);
            for (at, v) in [(15, f.engine), (18, f.why), (21, f.step)] {
                hex(&mut t[at..at + 1], v);
            }
            for (line, at, name, which) in [
                (0, 0, b'A', 0),
                (0, 11, b'C', 3),
                (1, 0, b'D', 1),
                (1, 11, b'B', 2),
                (2, 0, b'1', 4),
                (2, 11, b'2', 5),
                (3, 0, b'3', 6),
                (3, 11, b'4', 7),
            ] {
                found[line][at] = name;
                // A number stands apart from what it numbers.
                let at = at + usize::from(name.is_ascii_digit());
                if name.is_ascii_digit() {
                    found[line][at] = b'=';
                }
                match f.found[which] {
                    Some(v) => hex(&mut found[line][at + 1..at + 9], v),
                    None => found[line][at + 1] = b'-',
                }
            }
        }
        self.line(0, &t);
        if f.count != 0 {
            for (n, text) in found.iter().enumerate() {
                self.line(1 + n, text);
            }
        }
    }

    /// The job at hand failed; the first reason counts.
    pub fn failed(&self, engine: &str, why: &str) {
        let f = self.failure.get();
        if f.count != 0 && f.job == self.jobs.get() {
            return;
        }
        self.failure.set(Failure {
            count: f.count + 1,
            job: self.jobs.get(),
            engine: if engine == "copy" { 1 } else { 2 },
            why: (REASONS.iter().position(|r| *r == why)).map_or(0, |n| n as u32 + 1),
            ..Failure::default()
        });
        self.failures();
    }
    pub fn about_to(&self, step: u32) {
        self.failure.update(|f| Failure { step, ..f });
        self.failures();
    }
    pub fn found(&self, which: usize, v: u32) {
        self.failure.update(|mut f| {
            f.found[which] = Some(v);
            f
        });
        self.failures();
    }

    pub fn job(&self, now_us: u64) {
        self.jobs.set(self.jobs.get().wrapping_add(1));
        self.head(now_us);
        // The desktop's pictures go over them.
        self.failures();
    }

    /// About to do `what` with register `r`.
    pub fn step(&self, what: u8, r: u32, v: Option<u32>, now_us: impl Fn() -> u64) {
        let register = matches!(what, b'R' | b'W');
        if register && !self.every && self.failure.get().count == 0 {
            return;
        }
        if self.last.get() == (what, r) && v.is_none() {
            let n = self.again.get().wrapping_add(1);
            self.again.set(n);
            if n % 4096 == 0 {
                self.head(now_us());
            }
            return;
        }
        self.last.set((what, r));
        self.again.set(0);
        let mut t = [b' '; CHARS];
        t[0] = what;
        if what == b'0' {
            t[..3].copy_from_slice(b"0FF");
        } else if what != b'C' {
            hex(&mut t[2..8], r);
        }
        if let Some(v) = v {
            t[9] = b'=';
            hex(&mut t[11..19], v);
        }
        self.line(LINES - 1, &t);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_photo_would_show() {
        let (w, h) = (300usize, 160usize);
        let mut px = std::vec![0x112233u32; w * h];
        // SAFETY: `px` outlives `n`.
        let n = unsafe { Notes::new(px.as_mut_ptr() as u64, (300, 160), w as u64 * 4, 0, true) };
        n.jobs.set(8420);
        n.job(173_000_000);
        n.failed("render", "the engine did not finish in time");
        n.about_to(2);
        n.found(0, 0x240);
        n.found(5, 0xffff_fffe);
        n.failed("render", "the engine does not stop");
        let f = n.failure.get();
        assert_eq!(
            (f.count, f.job, f.engine, f.why, f.step),
            (1, 8421, 2, 1, 2)
        );
        n.step(b'W', 0x2050, Some(0x1_0001), || 0);
        for _ in 0..8193 {
            n.step(b'R', 0x2034, None, || 174_000_000);
        }
        n.step(b'W', 0x2050, Some(0x1_0001), || 0);
        // Nothing above the lines or beside them.
        let (top, wide) = (h - LINES * LINE, CHARS * 4 * SCALE);
        for y in 0..h {
            for x in 0..w {
                let outside = y < top || x >= wide;
                assert_eq!(px[y * w + x] == 0x112233, outside, "{x},{y}");
            }
        }
        for y in (top + 1..h).step_by(SCALE) {
            let row = |x| if px[y * w + x] == INK { '#' } else { '.' };
            std::println!(
                "{}",
                (1..wide)
                    .step_by(SCALE)
                    .map(row)
                    .collect::<std::string::String>()
            );
        }
    }

    #[test]
    fn registers_are_left_out_until_a_job_fails() {
        let (w, h) = (300usize, 160usize);
        let mut px = std::vec![7u32; w * h];
        let at = px.as_mut_ptr();
        // SAFETY: `px` outlives `n`, and is looked at only through `at`.
        let n = unsafe { Notes::new(at as u64, (300, 160), w as u64 * 4, 0, false) };
        let look = || {
            (0..w * h).fold(0u64, |all, i| {
                // SAFETY: inside `px`.
                all.wrapping_mul(31)
                    .wrapping_add(u64::from(unsafe { at.add(i).read_volatile() }))
            })
        };
        let registers = || {
            n.step(b'R', 0x2034, None, || 0);
            n.step(b'W', 0x2050, Some(1), || 0);
        };
        n.job(0);
        n.step(b'C', 0, None, || 0);
        let inside = look();
        registers();
        assert_eq!(look(), inside);
        n.step(b'0', 0, None, || 0);
        let between = look();
        assert_ne!(between, inside);
        // The next job looks as the first, but for its number.
        n.step(b'C', 0, None, || 0);
        assert_eq!(look(), inside);
        n.failed("render", "the engine does not stop");
        let failed = look();
        registers();
        assert_ne!(look(), failed);
    }

    #[test]
    fn a_picture_too_small_is_left_alone() {
        let mut px = [7u32; 100];
        // SAFETY: as above; nothing is written.
        let n = unsafe { Notes::new(px.as_mut_ptr() as u64, (10, 10), 40, 0, true) };
        n.job(0);
        n.step(b'C', 0, None, || 0);
        assert!(px.iter().all(|&p| p == 7));
    }
}
