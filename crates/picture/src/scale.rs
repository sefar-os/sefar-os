// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Drawing a picture larger or smaller, over one colour.

use alloc::vec::Vec;

/// A picture's pixels, 0xAARRGGBB.
#[derive(Default)]
pub struct Pixels {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

/// A part of the picture as it is shown: the whole at `zoom` (thousandths),
/// of which the rectangle at (`x`, `y`), `w` by `h`, is wanted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    pub zoom: i32,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

pub const FULL: i32 = 1000;

/// The size of `n` pixels at `zoom`.
pub fn sized(n: i32, zoom: i32) -> i32 {
    ((i64::from(n) * i64::from(zoom) + 500) / 1000).max(1) as i32
}

/// The largest zoom at which `w` by `h` fits, never over its real size.
pub fn fitting(w: i32, h: i32, room_w: i32, room_h: i32) -> i32 {
    let z = |n: i32, room: i32| (i64::from(room.max(1)) * 1000 / i64::from(n.max(1))) as i32;
    z(w, room_w).min(z(h, room_h)).clamp(1, FULL)
}

/// Turn it a quarter, clockwise.
pub fn turned(p: &Pixels) -> Pixels {
    let mut px = Vec::with_capacity(p.px.len());
    for x in 0..p.w {
        for y in (0..p.h).rev() {
            px.push(p.px[(y * p.w + x) as usize]);
        }
    }
    Pixels { w: p.h, h: p.w, px }
}

/// Colours added up, each as much as its pixel is seen.
#[derive(Clone, Copy, Default)]
struct Sum {
    c: [u64; 3],
    alpha: u64,
    n: u64,
}

impl Sum {
    fn add(&mut self, p: u32, times: u64) {
        let a = u64::from(p >> 24);
        for (s, shift) in self.c.iter_mut().zip([16, 8, 0]) {
            *s += u64::from(p >> shift & 255) * a * times;
        }
        self.alpha += a * times;
        self.n += times;
    }

    /// Over `back`.
    fn over(&self, back: u32) -> u32 {
        let all = self.n.max(1) * 255;
        let ch = |i: usize, shift: u32| {
            let b = u64::from(back >> shift & 255) * (all - self.alpha);
            (((self.c[i] + b) / all) as u32) << shift
        };
        ch(0, 16) | ch(1, 8) | ch(2, 0)
    }
}

/// The pixels of `s`, over `back`. Outside the picture there is only
/// `back`.
pub fn draw(p: &Pixels, s: Shown, back: u32) -> Vec<u32> {
    let mut out = alloc::vec![back; (s.w.max(0) * s.h.max(0)) as usize];
    let (tw, th) = (sized(p.w, s.zoom), sized(p.h, s.zoom));
    // The source pixels of one place, first and end, in 1/256 for the
    // smooth enlargements.
    let span = |at: i32, n: i32, size: i32| {
        let a = (i64::from(at) * i64::from(n) / i64::from(size)) as i32;
        let b = (i64::from(at + 1) * i64::from(n) / i64::from(size)) as i32;
        (a, b.max(a + 1).min(n))
    };
    let smooth = s.zoom > FULL && s.zoom < 4 * FULL;
    let fine = |at: i32, n: i32, size: i32| {
        let c = (i64::from(at) * 2 + 1) * i64::from(n) * 128 / i64::from(size) - 128;
        let c = c.clamp(0, i64::from(n - 1) * 256) as i32;
        (c >> 8, ((c >> 8) + 1).min(n - 1), (c & 255) as u64)
    };
    let inside = |from: i32, len: i32, size: i32| 0.max(-from)..len.min(size - from).max(0);
    let columns: Vec<(i32, i32)> = inside(s.x, s.w, tw)
        .map(|x| span(x + s.x, p.w, tw))
        .collect();
    let first = (-s.x).clamp(0, s.w.max(0));
    for y in inside(s.y, s.h, th) {
        let row = &mut out[(y * s.w) as usize..][..s.w as usize];
        if smooth {
            let (y0, y1, fy) = fine(y + s.y, p.h, th);
            for x in inside(s.x, s.w, tw) {
                let (x0, x1, fx) = fine(x + s.x, p.w, tw);
                let mut sum = Sum::default();
                let at = |x: i32, y: i32| p.px[(y * p.w + x) as usize];
                sum.add(at(x0, y0), (256 - fx) * (256 - fy));
                sum.add(at(x1, y0), fx * (256 - fy));
                sum.add(at(x0, y1), (256 - fx) * fy);
                sum.add(at(x1, y1), fx * fy);
                row[x as usize] = sum.over(back);
            }
            continue;
        }
        let (y0, y1) = span(y + s.y, p.h, th);
        for (d, &(x0, x1)) in row[first as usize..].iter_mut().zip(&columns) {
            if (x1 - x0, y1 - y0) == (1, 1) {
                let one = p.px[(y0 * p.w + x0) as usize];
                if one >> 24 == 255 {
                    *d = one & 0xff_ffff;
                    continue;
                }
            }
            let mut sum = Sum::default();
            for sy in y0..y1 {
                let from = (sy * p.w) as usize;
                for &q in &p.px[from + x0 as usize..from + x1 as usize] {
                    sum.add(q, 1);
                }
            }
            *d = sum.over(back);
        }
    }
    out
}

/// `p` cut to fill `w` by `h`, from its middle.
pub fn cover(p: &Pixels, w: i32, h: i32, back: u32) -> Vec<u32> {
    let z = |n: i32, room: i32| (i64::from(room) * 1000 / i64::from(n.max(1)) + 1) as i32;
    let zoom = z(p.w, w).max(z(p.h, h)).max(1);
    let s = Shown {
        zoom,
        x: (sized(p.w, zoom) - w) / 2,
        y: (sized(p.h, zoom) - h) / 2,
        w,
        h,
    };
    draw(p, s, back)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(w: i32, h: i32) -> Pixels {
        let px = (0..w * h)
            .map(|i| 0xff00_0000 | ((i as u32 * 7919) & 0xff_ffff))
            .collect();
        Pixels { w, h, px }
    }

    #[test]
    fn at_its_size_it_is_itself() {
        let p = picture(7, 5);
        let s = Shown {
            zoom: FULL,
            x: 0,
            y: 0,
            w: 7,
            h: 5,
        };
        let want: Vec<u32> = p.px.iter().map(|q| q & 0xff_ffff).collect();
        assert_eq!(draw(&p, s, 0), want);
        // Around it, only the background.
        let out = draw(&p, Shown { x: -2, w: 11, ..s }, 9);
        assert_eq!(&out[..2], [9, 9]);
        assert_eq!(out[2..9], want[..7]);
        assert_eq!(&out[9..11], [9, 9]);
    }

    #[test]
    fn four_turns_bring_it_back() {
        let p = picture(3, 4);
        let one = turned(&p);
        assert_eq!((one.w, one.h), (4, 3));
        // What was at the bottom left is now at the top left.
        assert_eq!(one.px[0], p.px[9]);
        let back = turned(&turned(&turned(&one)));
        assert_eq!(back.px, p.px);
    }

    #[test]
    fn a_smaller_one_is_the_average() {
        let p = Pixels {
            w: 2,
            h: 1,
            px: alloc::vec![0xffff_0000, 0xff00_00ff],
        };
        let s = Shown {
            zoom: 500,
            x: 0,
            y: 0,
            w: 1,
            h: 1,
        };
        assert_eq!(draw(&p, s, 0), [0x7f_007f]);
        // What is not there does not colour the rest.
        let clear = Pixels {
            px: alloc::vec![0x00ff_ffff, 0xff00_0000],
            ..p
        };
        assert_eq!(draw(&clear, s, 0), [0]);
    }

    #[test]
    fn any_size_place_and_zoom_is_drawn() {
        for (w, h) in [(1, 1), (1, 40), (40, 1), (33, 17)] {
            let p = picture(w, h);
            for zoom in [1, 50, 333, 999, 1000, 1001, 2500, 4000, 8000] {
                for (x, y) in [(0, 0), (-50, -3), (5, 9), (1000, 1000)] {
                    let s = Shown {
                        zoom,
                        x,
                        y,
                        w: 31,
                        h: 13,
                    };
                    assert_eq!(draw(&p, s, 1).len(), 31 * 13);
                }
                assert!(
                    draw(
                        &p,
                        Shown {
                            zoom,
                            ..Shown::default()
                        },
                        1
                    )
                    .is_empty()
                );
            }
            for (cw, ch) in [(98, 66), (52, 38), (1, 1)] {
                let c = cover(&p, cw, ch, 0x0100_0000);
                assert!(c.iter().all(|&q| q < 0x0100_0000), "{w} {h} {cw} {ch}");
            }
        }
    }

    #[test]
    fn it_fits_and_never_grows() {
        assert_eq!(fitting(100, 50, 400, 400), FULL);
        let z = fitting(1710, 919, 948, 418);
        assert!(sized(1710, z) <= 948 && sized(919, z) <= 418);
        assert_eq!(fitting(0, 0, 0, 0), 1000);
    }
}
