// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Where everything in the calculator's window goes, from the size of the
//! window alone (docs/design/basic-apps: the approved picture, and its
//! README for the rules).
//!
//! Only `core` is used, so the tests run on the developer's computer:
//! `rustc --edition 2024 --test src/layout.rs -o target/layout-test && target/layout-test`

/// A rectangle: x, y, width, height.
pub type Area = (i32, i32, i32, i32);

/// The inside of the window as it opens, and the least it works at.
pub const SIZE: (i32, i32) = (352, 463);
pub const LEAST: (i32, i32) = (298, 353);
/// The frame's title bar and edges, which the drawn sizes include.
const FRAME: i32 = 47;
/// From this width the history has a side of its own.
const WIDE: i32 = 598;
/// Up to this height (with the frame) the sum before has no line.
const LOW: i32 = 440;

pub const ROWS: usize = 5;
pub const COLS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The history, when there is room for it.
    pub side: Option<Area>,
    /// The number with the lines above it: text ends at its right edge and
    /// stands on its lower edge.
    pub show: Area,
    /// Is there a line for the sum before?
    pub before: bool,
    /// Font sizes: the number, and the sum above it.
    pub number: i32,
    pub sum: i32,
    /// The buttons' area, the space between them and their corners.
    keys: Area,
    gap: i32,
    pub corner: i32,
    /// Font sizes on the buttons: digits, C ± %, operators, =; and the
    /// delete sign's side.
    pub digit: i32,
    pub tool: i32,
    pub operator: i32,
    pub equals: i32,
    pub delete: i32,
}

/// `n` thousandths of `of`, between `least` and `most`.
fn part(of: i32, n: i32, least: i32, most: i32) -> i32 {
    ((of * n + 500) / 1000).clamp(least, most)
}

/// The layout of a `w` x `h` inside; `rtl`: the history is on the right.
pub fn layout(w: i32, h: i32, rtl: bool) -> Layout {
    let (w, h) = (w.max(1), h.max(1));
    let tall = h + FRAME;
    let side_w = if w >= WIDE { part(w, 270, 200, 320) } else { 0 };
    let room = w - side_w;
    let pad_w = room.min(780.max(tall * 92 / 100));
    let pad_x = if rtl { 0 } else { side_w } + (room - pad_w) / 2;

    let side_pad = part(w, 40, 12, 32);
    let top = part(tall, 30, 8, 30);
    let inner_h = (h - top - part(tall, 36, 12, 32)).max(0);
    let inner = (
        pad_x + side_pad,
        top,
        (pad_w - 2 * side_pad).max(0),
        inner_h,
    );
    let share = if tall <= LOW { 240 } else { 270 };
    let show_h = part(inner_h, share, 58, 10_000).min(inner_h);
    Layout {
        side: (side_w > 0).then_some((if rtl { room } else { 0 }, 0, side_w, h)),
        show: (inner.0, top, inner.2, show_h - part(tall, 20, 6, 18)),
        before: side_w == 0 && tall > LOW,
        number: part(tall, 92, 0, 104).min(w * 15 / 100).max(30),
        sum: part(tall, 33, 15, 34),
        keys: (inner.0, top + show_h, inner.2, inner_h - show_h),
        gap: part(tall, 16, 5, 12),
        corner: part(tall, 28, 9, 20),
        digit: part(tall, 42, 17, 44),
        tool: part(tall, 36, 15, 38),
        operator: part(tall, 47, 19, 50),
        equals: part(tall, 50, 20, 52),
        delete: part(tall, 46, 18, 46),
    }
}

impl Layout {
    /// The button in `row`, `col`. What does not divide evenly is spread, so
    /// the last button always ends at the edge.
    pub fn key(&self, row: usize, col: usize) -> Area {
        let (x, y, w, h) = self.keys;
        let cut = |all: i32, n: usize, i: usize| {
            let at = |i: usize| (all + self.gap) * i as i32 / n as i32;
            (at(i), (at(i + 1) - at(i) - self.gap).max(0))
        };
        let (kx, kw) = cut(w, COLS, col);
        let (ky, kh) = cut(h, ROWS, row);
        (x + kx, y + ky, kw, kh)
    }
}

/// A number as shown: its digits before the point in threes, and a real
/// minus sign. `put` gets the pieces in order.
pub fn grouped(n: &str, mut put: impl FnMut(&str)) {
    let n = match n.strip_prefix('-') {
        Some(rest) => {
            put("\u{2212}");
            rest
        }
        None => n,
    };
    let whole = n.find('.').unwrap_or(n.len());
    let mut from = 0;
    while from < whole {
        let to = whole - (whole - from - 1) / 3 * 3;
        if from > 0 {
            put(" ");
        }
        put(&n[from..to]);
        from = to;
    }
    put(&n[whole..]);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inside(a: Area, w: i32, h: i32) -> bool {
        a.0 >= 0 && a.1 >= 0 && a.2 > 0 && a.3 > 0 && a.0 + a.2 <= w && a.1 + a.3 <= h
    }

    fn apart(a: Area, b: Area) -> bool {
        a.0 + a.2 <= b.0 || b.0 + b.2 <= a.0 || a.1 + a.3 <= b.1 || b.1 + b.3 <= a.1
    }

    #[test]
    fn everything_fits_at_every_size() {
        for w in (LEAST.0..2600).step_by(37) {
            for h in (LEAST.1..1500).step_by(29) {
                for rtl in [false, true] {
                    let l = layout(w, h, rtl);
                    let mut all = vec![l.show];
                    all.extend(l.side);
                    for r in 0..ROWS {
                        for c in 0..COLS {
                            all.push(l.key(r, c));
                            let k = l.key(r, c);
                            assert!(k.2 >= 44 && k.3 >= 36, "{w}x{h}: small key {k:?}");
                        }
                    }
                    for (i, &a) in all.iter().enumerate() {
                        assert!(inside(a, w, h), "{w}x{h}: {a:?} is outside");
                        for &b in &all[..i] {
                            assert!(apart(a, b), "{w}x{h}: {a:?} over {b:?}");
                        }
                    }
                    // The lines above the buttons fit in their area.
                    let before = if l.before { 20 } else { 0 };
                    let lines = before + l.sum * 3 / 2 + l.number * 112 / 100;
                    assert!(
                        lines <= l.show.1 + l.show.3,
                        "{w}x{h}: {lines} in {:?}",
                        l.show
                    );
                }
            }
        }
    }

    #[test]
    fn a_window_smaller_than_the_least_does_not_panic() {
        for w in -1..LEAST.0 {
            for h in [-5, 0, 1, 60, 200] {
                layout(w, h, true).key(4, 3);
            }
        }
    }

    /// The approved sizes: small, normal, half and full of 1280 x 800.
    #[test]
    fn the_approved_sizes() {
        let small = layout(298, 353, false);
        assert!(small.side.is_none() && !small.before);
        let normal = layout(SIZE.0, SIZE.1, false);
        assert!(normal.side.is_none() && normal.before);
        let half = layout(626, 621, false);
        assert_eq!(half.side, Some((0, 0, 200, 621)));
        let full = layout(1278, 713, true);
        assert_eq!(full.side, Some((958, 0, 320, 713)));
        assert!(full.show.2 <= 780);
    }

    /// scripts/test-sdk.py clicks here: change both together.
    #[test]
    fn the_buttons_the_tests_click() {
        let l = layout(SIZE.0, SIZE.1, false);
        let mid = |r, c| {
            let (x, y, w, h) = l.key(r, c);
            (x + w / 2, y + h / 2)
        };
        assert_eq!(mid(1, 0), (51, 223));
        assert_eq!(mid(4, 3), (300, 416));
    }

    #[test]
    fn numbers_in_threes() {
        let show = |n: &str| {
            let mut s = String::new();
            grouped(n, |p| s.push_str(p));
            s
        };
        for (n, want) in [
            ("0", "0"),
            ("", ""),
            ("999", "999"),
            ("1000", "1 000"),
            ("-1234567.1234", "\u{2212}1 234 567.1234"),
            ("12.", "12."),
            ("9999999999999999", "9 999 999 999 999 999"),
        ] {
            assert_eq!(show(n), want);
        }
    }
}
