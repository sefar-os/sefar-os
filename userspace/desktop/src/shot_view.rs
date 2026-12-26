// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! What the screenshot tool shows over the screen: the part to take, its
//! handles and size, and the buttons (docs/design/basic-apps/pictures/
//! shot.png). Geometry and drawing only, so that it is tested, and drawn,
//! on the computer that builds the system (scripts/preview-app.py shot).

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use gui::look::Palette;
use gui::{Canvas, Rect, Sign, Style, label_width, line_height};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Screen,
    Window,
    Area,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Mode(Mode),
    Delay,
    Pointer,
    Take,
    Close,
    /// Between the buttons.
    Bar,
    /// Anywhere else.
    Screen,
}

pub const PARTS: [Part; 9] = [
    Part::Mode(Mode::Screen),
    Part::Mode(Mode::Window),
    Part::Mode(Mode::Area),
    Part::Delay,
    Part::Pointer,
    Part::Take,
    Part::Close,
    Part::Bar,
    Part::Screen,
];

/// The waits offered, in seconds.
pub const DELAYS: [u8; 3] = [0, 3, 10];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct View {
    pub mode: Mode,
    /// What was chosen in `Mode::Area`.
    pub area: Rect,
    /// The window chosen in `Mode::Window`.
    pub window: Option<Rect>,
    /// Which of `DELAYS`.
    pub delay: usize,
    pub pointer: bool,
}

/// What a press on the screen takes hold of.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Grab {
    /// These sides: left, top, right, bottom.
    Sides([bool; 4]),
    Whole,
    /// A new area begins here.
    New,
}

const HANDLE: i32 = 12;
/// The least side of an area.
pub const LEAST: i32 = 8;
const SHADE: (u32, u32) = (0x060a10, 148);

impl View {
    /// The area as it is offered at first.
    pub fn new(w: i32, h: i32) -> View {
        let (aw, ah) = (w * 55 / 100, h * 55 / 100);
        View {
            mode: Mode::Area,
            area: Rect::new((w - aw) / 2, h * 15 / 100, aw, ah),
            window: None,
            delay: 0,
            pointer: false,
        }
    }

    /// What will be taken from a screen of this size.
    pub fn taken(&self, w: i32, h: i32) -> Option<Rect> {
        let full = Rect::new(0, 0, w, h);
        let r = match self.mode {
            Mode::Screen => full,
            Mode::Area => self.area.intersect(&full),
            Mode::Window => self.window?.intersect(&full),
        };
        (!r.is_empty()).then_some(r)
    }

    pub fn grab_at(&self, x: i32, y: i32) -> Grab {
        let a = self.area;
        let near = |v: i32, edge: i32| (v - edge).abs() <= HANDLE;
        let across = (a.x - HANDLE..=a.x + a.w + HANDLE).contains(&x);
        let along = (a.y - HANDLE..=a.y + a.h + HANDLE).contains(&y);
        let mut sides = [
            along && near(x, a.x),
            across && near(y, a.y),
            along && near(x, a.x + a.w),
            across && near(y, a.y + a.h),
        ];
        // On a small area both sides are near: the closer one.
        for (one, other, v, start, len) in [(0, 2, x, a.x, a.w), (1, 3, y, a.y, a.h)] {
            if sides[one] && sides[other] {
                let first = v - start < len / 2;
                sides[one] = first;
                sides[other] = !first;
            }
        }
        if sides.contains(&true) {
            Grab::Sides(sides)
        } else if a.contains(x, y) {
            Grab::Whole
        } else {
            Grab::New
        }
    }
}

/// `start` after `g` was taken at `from` and moved to `to`, inside a screen
/// `w` by `h`.
pub fn dragged(start: Rect, g: Grab, from: (i32, i32), to: (i32, i32), w: i32, h: i32) -> Rect {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    // Two ends, in either order, kept in the screen and apart.
    let between = |a: i32, b: i32, most: i32| {
        let (a, b) = (a.min(b).clamp(0, most), a.max(b).clamp(0, most));
        let b = b.max(a + LEAST).min(most);
        (a.min(b - LEAST), b)
    };
    let (x, y) = match g {
        Grab::Whole => {
            let x = (start.x + dx).clamp(0, (w - start.w).max(0));
            let y = (start.y + dy).clamp(0, (h - start.h).max(0));
            return Rect::new(x, y, start.w, start.h);
        }
        Grab::New if dx.abs() < LEAST && dy.abs() < LEAST => return start,
        Grab::New => (between(from.0, to.0, w), between(from.1, to.1, h)),
        Grab::Sides(s) => {
            let end = |at: i32, moved: bool, d: i32| if moved { at + d } else { at };
            (
                between(end(start.x, s[0], dx), end(start.x + start.w, s[2], dx), w),
                between(end(start.y, s[1], dy), end(start.y + start.h, s[3], dy), h),
            )
        }
    };
    Rect::new(x.0, y.0, x.1 - x.0, y.1 - y.0)
}

/// How it looks: the desktop's own colours.
/// The pieces of glass of the tool. The desktop draws them (panes.rs): this
/// file is also built alone, for its tests.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Piece {
    Bar,
    Button,
    /// The one to press.
    Take,
    /// A choice that is on.
    On,
}

pub struct Look<'a> {
    /// Draw a piece, `radius` round; lit under the pointer.
    pub piece: fn(&mut Canvas, Rect, i32, Piece, bool),
    pub palette: &'a Palette,
    pub accent: u32,
    pub edge: u32,
    pub arabic: bool,
}

const GAP: i32 = 4;
const PAD: i32 = 7;
const SEP: i32 = 13;
pub const BAR: i32 = 52;

struct Button {
    part: Part,
    r: Rect,
    sign: Option<Sign>,
    word: Option<&'static str>,
}

/// The bar of buttons: itself, its buttons, and its separators.
fn bar(v: &View, arabic: bool, w: i32, h: i32) -> (Rect, Vec<Button>, Vec<i32>) {
    let t = |en, ar| if arabic { ar } else { en };
    let wait = match DELAYS[v.delay % DELAYS.len()] {
        0 => t("No delay", "بلا انتظار"),
        3 => t("3 seconds", "3 ثوان"),
        _ => t("10 seconds", "10 ثوان"),
    };
    let pointer = if v.pointer {
        t("Pointer", "مع المؤشر")
    } else {
        t("No pointer", "بلا مؤشر")
    };
    let all = [
        (
            Part::Mode(Mode::Screen),
            Some(Sign::Screen),
            t("Whole screen", "الشاشة كلها"),
        ),
        (
            Part::Mode(Mode::Window),
            Some(Sign::Window),
            t("Window", "نافذة"),
        ),
        (Part::Mode(Mode::Area), Some(Sign::Area), t("Area", "منطقة")),
        (Part::Delay, Some(Sign::Clock), wait),
        (Part::Pointer, Some(Sign::Pointer), pointer),
        (Part::Take, None, t("Capture", "التقط")),
        (Part::Close, Some(Sign::X), ""),
    ];
    // On a narrow screen only what is chosen keeps its word; on a very
    // narrow one, only the wait (its colour does not say how long).
    let lay = |words: u32| {
        let mut x = PAD;
        let mut out = Vec::new();
        let mut seps = Vec::new();
        for (i, &(part, sign, word)) in all.iter().enumerate() {
            if i == 3 || i == 5 {
                seps.push(x);
                x += SEP + GAP;
            }
            let chosen = match part {
                Part::Mode(m) => m == v.mode,
                Part::Delay => v.delay > 0,
                Part::Pointer => v.pointer,
                _ => true,
            };
            let kept = match words {
                0 => matches!(part, Part::Take | Part::Delay) && chosen,
                1 => chosen,
                _ => true,
            };
            let word = (!word.is_empty() && kept).then_some(word);
            let mark = if sign.is_some() { 18 } else { 0 };
            let len = match word {
                Some(s) => {
                    let gap = if mark > 0 { 9 } else { 0 };
                    let side = if part == Part::Take { 18 } else { 14 };
                    label_width(Style::Body, s) + mark + gap + 2 * side
                }
                None => 38,
            };
            let r = Rect::new(x, 8, len, 36);
            out.push(Button {
                part,
                r,
                sign,
                word,
            });
            x += len + GAP;
        }
        (x - GAP + PAD, out, seps)
    };
    let (mut wide, mut buttons, mut seps) = lay(2);
    for words in [1, 0] {
        if wide > w - 16 {
            (wide, buttons, seps) = lay(words);
        }
    }
    let r = Rect::new((w - wide) / 2, bar_y(v, w, h), wide, BAR);
    for b in &mut buttons {
        if arabic {
            b.r.x = wide - b.r.x - b.r.w;
        }
        b.r.x += r.x;
        b.r.y += r.y;
    }
    for s in &mut seps {
        if arabic {
            *s = wide - *s - SEP;
        }
        *s += r.x;
    }
    (r, buttons, seps)
}

/// Under what is taken, or over it, or in it near the foot of the screen.
fn bar_y(v: &View, w: i32, h: i32) -> i32 {
    let low = h - 208;
    let y = match (v.mode, v.taken(w, h)) {
        (Mode::Screen, _) | (_, None) => low,
        (_, Some(r)) => {
            let (under, over) = (r.y + r.h + 34, r.y - 48 - BAR);
            if under + BAR + 24 <= h {
                under
            } else if over >= 48 {
                over
            } else {
                h - 24 - BAR
            }
        }
    };
    y.clamp(0, (h - BAR).max(0))
}

/// Everything the tool draws lies in here, to redraw only that.
pub fn bounds(v: &View, arabic: bool, w: i32, h: i32) -> Rect {
    let full = Rect::new(0, 0, w, h);
    let b = bar(v, arabic, w, h).0.grow(32);
    match (v.mode, v.taken(w, h)) {
        (Mode::Area, Some(r)) => b.union(&r.grow(44)).intersect(&full),
        _ => full,
    }
}

/// Draw it, and say where its parts are (the last one lies on top).
pub fn draw(c: &mut Canvas, v: &View, look: &Look, hover: Option<Part>) -> Vec<(Rect, Part)> {
    let (w, h) = (c.w, c.h);
    let p = look.palette;
    let mut hits = alloc::vec![(Rect::new(0, 0, w, h), Part::Screen)];
    let taken = v.taken(w, h);
    if v.mode != Mode::Screen {
        let r = taken.unwrap_or(Rect::new(0, 0, w, 0));
        for part in [
            Rect::new(0, 0, w, r.y),
            Rect::new(0, r.y + r.h, w, h - r.y - r.h),
            Rect::new(0, r.y, r.x, r.h),
            Rect::new(r.x + r.w, r.y, w - r.x - r.w, r.h),
        ] {
            c.shade(part, SHADE.0, SHADE.1);
        }
    }
    if let Some(r) = taken {
        let line = match v.mode {
            Mode::Screen => r.grow(-3),
            _ => r.grow(2),
        };
        for part in [
            Rect::new(line.x, line.y, line.w, 2),
            Rect::new(line.x, line.y + line.h - 2, line.w, 2),
            Rect::new(line.x, line.y, 2, line.h),
            Rect::new(line.x + line.w - 2, line.y, 2, line.h),
        ] {
            c.fill(part, 0xffffff);
        }
        if v.mode == Mode::Area {
            for (i, x) in [r.x, r.x + r.w / 2, r.x + r.w].into_iter().enumerate() {
                for (j, y) in [r.y, r.y + r.h / 2, r.y + r.h].into_iter().enumerate() {
                    // The middle ones only where there is room for them.
                    let room = (i != 1 || r.w >= 48) && (j != 1 || r.h >= 48);
                    if (i, j) != (1, 1) && room {
                        c.disc(x, y, 6, look.accent, 255);
                        c.disc(x, y, 3, 0xffffff, 255);
                    }
                }
            }
        }
        let text = format!("{} × {}", r.w, r.h);
        let tw = label_width(Style::Small, &text) + 24;
        let (x, y) = match v.mode {
            Mode::Screen => (14, 52),
            _ if r.y >= 40 => (r.x, r.y - 36),
            _ => (r.x + 10, r.y + 10),
        };
        let at = Rect::new(x.clamp(0, (w - tw).max(0)), y, tw, 26);
        (look.piece)(c, at, 13, Piece::Bar, false);
        let ty = at.y + (at.h - line_height(Style::Small)) / 2;
        c.label(Style::Small, at.x + 12, ty, &text, p.text);
    }
    let (r, buttons, seps) = bar(v, look.arabic, w, h);
    c.shadow(r, r.h / 2, 16, 6, 70);
    (look.piece)(c, r, r.h / 2, Piece::Bar, false);
    hits.push((r, Part::Bar));
    for x in seps {
        c.shade(Rect::new(x + SEP / 2, r.y + 15, 1, 22), look.edge, 40);
    }
    for b in buttons {
        let on = match b.part {
            Part::Mode(m) => m == v.mode,
            Part::Delay => v.delay > 0,
            Part::Pointer => v.pointer,
            _ => false,
        };
        let hot = hover == Some(b.part);
        let ink = if b.part == Part::Take {
            // Nothing to take: no window is open.
            let ready = taken.is_some();
            let piece = if ready { Piece::Take } else { Piece::Button };
            (look.piece)(c, b.r, b.r.h / 2, piece, hot && ready);
            if ready { 0xffffff } else { p.muted }
        } else {
            if on || hot {
                let piece = if on { Piece::On } else { Piece::Button };
                (look.piece)(c, b.r, b.r.h / 2, piece, hot);
            }
            if on { 0xffffff } else { p.text }
        };
        let word = b.word.unwrap_or("");
        let len = label_width(Style::Body, word);
        let mark = if b.sign.is_some() { 18 } else { 0 };
        let gap = if mark > 0 && len > 0 { 9 } else { 0 };
        let x = b.r.x + (b.r.w - len - mark - gap) / 2;
        let y = b.r.y + (b.r.h - line_height(Style::Body)) / 2;
        let (mx, tx) = if look.arabic {
            (x + len + gap, x)
        } else {
            (x, x + mark + gap)
        };
        if let Some(s) = b.sign {
            c.sign(s, Rect::new(mx, b.r.y + 9, 18, 18), ink, 255);
        }
        c.label(Style::Body, tx, y, word, ink);
        hits.push((b.r, b.part));
    }
    hits
}

/// The picture just taken, small, at the corner of the screen.
pub const CARD: (i32, i32) = (276, 242);
pub const SMALL: (i32, i32) = (256, 150);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CardPart {
    Copy,
    Open,
    Delete,
    Card,
}

pub fn card_rect(w: i32, h: i32) -> Rect {
    let x = (w - CARD.0 - 20).max(0);
    Rect::new(x, (h - 92 - CARD.1).max(0), CARD.0, CARD.1)
}

/// `small`: `SMALL` pixels.
pub fn draw_card(
    c: &mut Canvas,
    small: &[u32],
    word: &str,
    look: &Look,
    hover: Option<CardPart>,
) -> Vec<(Rect, CardPart)> {
    let p = look.palette;
    let r = card_rect(c.w, c.h);
    c.shadow(r, 24, 18, 8, 80);
    (look.piece)(c, r, 24, Piece::Bar, false);
    let mut hits = alloc::vec![(r, CardPart::Card)];
    let pic = Rect::new(r.x + 10, r.y + 10, SMALL.0, SMALL.1);
    let seen = pic.intersect(&c.clip);
    for y in seen.y..seen.y + seen.h {
        for x in seen.x..seen.x + seen.w {
            let i = ((y - pic.y) * pic.w + x - pic.x) as usize;
            if let Some(&q) = small.get(i) {
                c.pixel(x, y, q);
            }
        }
    }
    c.round_outline(pic, 0, look.edge, 40);
    let ty = pic.y + pic.h + 9;
    if look.arabic {
        c.label_right(Style::Small, r.x + r.w - 14, ty, word, p.soft);
    } else {
        c.label(Style::Small, r.x + 14, ty, word, p.soft);
    }
    let words: [(CardPart, &str); 3] = if look.arabic {
        [
            (CardPart::Delete, "حذف"),
            (CardPart::Open, "فتح"),
            (CardPart::Copy, "نسخ"),
        ]
    } else {
        [
            (CardPart::Copy, "Copy"),
            (CardPart::Open, "Open"),
            (CardPart::Delete, "Delete"),
        ]
    };
    let one = (r.w - 32) / 3;
    for (i, (part, word)) in words.into_iter().enumerate() {
        let b = Rect::new(r.x + 10 + i as i32 * (one + 6), r.y + r.h - 44, one, 34);
        (look.piece)(c, b, 17, Piece::Button, hover == Some(part));
        let y = b.y + (b.h - line_height(Style::Body)) / 2;
        c.label_center(Style::Body, b.x, b.w, y, word, p.text);
        hits.push((b, part));
    }
    hits
}

/// The name of a picture taken at this time, before ".png".
pub fn file_name(t: (i64, u32, u32, u32, u32, u32)) -> String {
    format!(
        "Screenshot {:04}-{:02}-{:02} {:02}-{:02}-{:02}",
        t.0, t.1, t.2, t.3, t.4, t.5
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREENS: [(i32, i32); 5] = [
        (640, 480),
        (1024, 768),
        (1280, 800),
        (1366, 768),
        (1920, 1080),
    ];

    fn inside(r: Rect, w: i32, h: i32) -> bool {
        r.x >= 0 && r.y >= 0 && r.x + r.w <= w && r.y + r.h <= h
    }

    #[test]
    fn a_dragged_area_stays_in_the_screen() {
        for (w, h) in SCREENS {
            let v = View::new(w, h);
            let a = v.area;
            assert!(inside(a, w, h));
            let places = [-500, 0, 7, a.x, a.y, a.x + a.w, a.y + a.h, w - 1, w + 500];
            for x in places {
                for y in places {
                    let g = v.grab_at(x, y);
                    for tx in places {
                        for ty in places {
                            let r = dragged(a, g, (x, y), (tx, ty), w, h);
                            assert!(inside(r, w, h), "{g:?} {r:?}");
                            assert!(r.w >= LEAST && r.h >= LEAST, "{g:?} {r:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_handles_take_their_sides() {
        let v = View::new(1000, 1000);
        let a = v.area;
        let sides = |x, y| match v.grab_at(x, y) {
            Grab::Sides(s) => s,
            g => panic!("{g:?}"),
        };
        assert_eq!(sides(a.x, a.y), [true, true, false, false]);
        assert_eq!(sides(a.x + a.w, a.y + a.h), [false, false, true, true]);
        assert_eq!(sides(a.x + a.w / 2, a.y), [false, true, false, false]);
        assert_eq!(v.grab_at(a.x + 60, a.y + 60), Grab::Whole);
        assert_eq!(v.grab_at(1, 1), Grab::New);
        // Past the other side it turns over.
        let r = dragged(
            a,
            v.grab_at(a.x, a.y + 90),
            (a.x, 0),
            (a.x + a.w + 50, 0),
            1000,
            1000,
        );
        assert_eq!((r.x, r.w), (a.x + a.w, 50));
        // A click by itself changes nothing.
        assert_eq!(dragged(a, Grab::New, (1, 1), (2, 2), 1000, 1000), a);
    }

    #[test]
    fn a_tiny_area_can_be_taken_by_both_ends() {
        let mut v = View::new(1000, 1000);
        v.area = Rect::new(500, 500, LEAST, LEAST);
        assert_eq!(v.grab_at(499, 499), Grab::Sides([true, true, false, false]));
        assert_eq!(v.grab_at(508, 508), Grab::Sides([false, false, true, true]));
    }

    #[test]
    fn the_buttons_are_whole_and_apart() {
        for (w, h) in SCREENS {
            for arabic in [false, true] {
                for mode in [Mode::Screen, Mode::Window, Mode::Area] {
                    for y in [0, 60, h / 2, h - 60] {
                        for delay in 0..3 {
                            let mut v = View::new(w, h);
                            v.mode = mode;
                            v.delay = delay;
                            v.pointer = delay == 1;
                            v.area = Rect::new(20, y, 100, h - y);
                            v.window = (y > 0).then_some(v.area);
                            let (r, b, _) = bar(&v, arabic, w, h);
                            assert!(inside(r, w, h), "{w}x{h} {r:?}");
                            assert_eq!(b.len(), 7);
                            for (i, one) in b.iter().enumerate() {
                                assert_eq!(one.r.intersect(&r), one.r);
                                for other in &b[i + 1..] {
                                    assert!(one.r.intersect(&other.r).is_empty());
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn nothing_is_drawn_outside_its_bounds() {
        let (w, h) = (900, 600);
        let look = Look {
            piece: |c, r, radius, _, _| c.round_rect(r, radius, 0x202020, 255),
            palette: &gui::look::DARK,
            accent: 0x3b82f6,
            edge: 0xffffff,
            arabic: false,
        };
        let mut v = View::new(w, h);
        v.area = Rect::new(300, 200, 120, 90);
        let mut one = Canvas::new(w, h).unwrap();
        draw(&mut one, &v, &look, None);
        let mut v2 = v;
        v2.area = Rect::new(310, 190, 140, 80);
        let mut two = Canvas::new(w, h).unwrap();
        draw(&mut two, &v2, &look, None);
        // Moved: only what the two bounds hold may differ.
        let b = bounds(&v, false, w, h).union(&bounds(&v2, false, w, h));
        for y in 0..h {
            for x in 0..w {
                if !b.contains(x, y) {
                    let i = (y * w + x) as usize;
                    assert_eq!(one.px[i], two.px[i], "{x} {y}");
                }
            }
        }
    }

    #[test]
    fn names_sort_by_time() {
        assert_eq!(
            file_name((2026, 12, 2, 9, 5, 7)),
            "Screenshot 2026-12-02 09-05-07"
        );
    }
}
