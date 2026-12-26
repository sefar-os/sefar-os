// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! The calculator: its state, what each key does, and its picture.
//! The arithmetic is in decimal.rs, the places in layout.rs.

use crate::decimal::{Dec, Error, MAX_DIGITS};
use crate::layout::{self, COLS, LEAST, ROWS, SIZE, grouped, layout};
use alloc::string::String;
use alloc::vec::Vec;
use sefar_sdk::gui::{digits_width, line_height};
use sefar_sdk::libsefar::println;
use sefar_sdk::{Align, App, Canvas, Key, Rect, Style, Theme, Ui, blend};

/// Places after the point that can be typed.
const MAX_PLACES: usize = 12;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Op {
    Add,
    Sub,
    Mul,
    Div,
}

impl Op {
    /// As shown and printed (a minus is printed as `-`).
    fn text(self) -> &'static str {
        match self {
            Op::Add => "+",
            Op::Sub => "-",
            Op::Mul => "×",
            Op::Div => "÷",
        }
    }

    fn shown(self) -> &'static str {
        match self {
            Op::Sub => "\u{2212}",
            op => op.text(),
        }
    }

    fn apply(self, a: Dec, b: Dec) -> Result<Dec, Error> {
        match self {
            Op::Add => a.add(b),
            Op::Sub => a.sub(b),
            Op::Mul => a.mul(b),
            Op::Div => a.div(b),
        }
    }
}

/// What a button (or key) does.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Press {
    Digit(u8),
    Point,
    Op(Op),
    Equals,
    Clear,
    Back,
    Negate,
    Percent,
}

/// The buttons, row by row, and what they show (nothing: the delete sign,
/// which is drawn).
const KEYS: [[(Press, &str); COLS]; ROWS] = [
    [
        (Press::Clear, "C"),
        (Press::Negate, "±"),
        (Press::Percent, "%"),
        (Press::Op(Op::Div), "÷"),
    ],
    [
        (Press::Digit(7), "7"),
        (Press::Digit(8), "8"),
        (Press::Digit(9), "9"),
        (Press::Op(Op::Mul), "×"),
    ],
    [
        (Press::Digit(4), "4"),
        (Press::Digit(5), "5"),
        (Press::Digit(6), "6"),
        (Press::Op(Op::Sub), "\u{2212}"),
    ],
    [
        (Press::Digit(1), "1"),
        (Press::Digit(2), "2"),
        (Press::Digit(3), "3"),
        (Press::Op(Op::Add), "+"),
    ],
    [
        (Press::Digit(0), "0"),
        (Press::Point, "."),
        (Press::Back, ""),
        (Press::Equals, "="),
    ],
];

/// The key typed for a button, if any.
fn typed(k: Key) -> Option<Press> {
    Some(match k {
        Key::Char(c) => match c {
            '0'..='9' => Press::Digit(c as u8 - b'0'),
            // Arabic-Indic digits.
            '\u{660}'..='\u{669}' => Press::Digit((c as u32 - 0x660) as u8),
            '.' | ',' | '\u{66b}' => Press::Point,
            '+' => Press::Op(Op::Add),
            '-' | '\u{2212}' => Press::Op(Op::Sub),
            '*' | 'x' | 'X' | '×' => Press::Op(Op::Mul),
            '/' | '÷' => Press::Op(Op::Div),
            '=' => Press::Equals,
            '%' => Press::Percent,
            'c' | 'C' => Press::Clear,
            _ => return None,
        },
        Key::Enter => Press::Equals,
        Key::Backspace => Press::Back,
        Key::Escape | Key::Delete => Press::Clear,
        _ => return None,
    })
}

/// A sum done, and its result.
#[derive(Clone, Copy)]
struct Done {
    a: Dec,
    op: Op,
    b: Dec,
    result: Dec,
}

/// Sums kept.
const KEPT: usize = 50;

#[derive(Default)]
pub struct Calc {
    /// The number being typed, or the last result, as shown.
    entry: String,
    /// The number before the operator, and the operator.
    pending: Option<(Dec, Op)>,
    /// `entry` is a result: a digit starts a new number.
    result: bool,
    /// `entry` is the result of the newest sum done, which is shown above it.
    last: bool,
    /// The sums done, the newest first.
    done: Vec<Done>,
    /// What went wrong, shown until the next key.
    error: Option<Error>,
}

impl Calc {
    fn press(&mut self, p: Press) {
        if self.error.is_some() {
            // After an error, a new number starts, or nothing.
            self.reset(None);
            if !matches!(p, Press::Digit(_) | Press::Point) {
                return;
            }
        }
        match p {
            Press::Digit(d) => {
                self.start_number();
                let (whole, places) = match self.entry.split_once('.') {
                    Some((w, f)) => (w, Some(f.len())),
                    None => (self.entry.as_str(), None),
                };
                let full = match places {
                    Some(n) => n >= MAX_PLACES,
                    None => whole.trim_start_matches('-').len() >= MAX_DIGITS,
                };
                if full {
                    return;
                }
                if self.entry == "0" || self.entry == "-0" {
                    self.entry.pop();
                }
                self.entry.push((b'0' + d) as char);
            }
            Press::Point => {
                self.start_number();
                if self.entry.is_empty() || self.entry == "-" {
                    self.entry.push('0');
                }
                if !self.entry.contains('.') {
                    self.entry.push('.');
                }
            }
            Press::Op(op) => {
                self.last = false;
                if self.entry.is_empty() {
                    // A second operator in a row replaces the first.
                    match &mut self.pending {
                        Some((_, o)) => *o = op,
                        None => self.pending = Some((Dec::ZERO, op)),
                    }
                    return;
                }
                let b = self.number();
                let a = match self.pending {
                    Some((a, o)) => match o.apply(a, b) {
                        Ok(v) => v,
                        Err(e) => return self.fail(e),
                    },
                    None => b,
                };
                self.pending = Some((a, op));
                self.entry.clear();
                self.result = false;
            }
            Press::Equals => {
                let Some((a, op)) = self.pending else { return };
                if self.entry.is_empty() {
                    return;
                }
                let b = self.number();
                let (a_t, b_t) = (a.text(), b.text());
                match op.apply(a, b) {
                    Ok(r) => {
                        let r_t = r.text();
                        println!(
                            "calculator: {} {} {} = {}",
                            a_t.as_str(),
                            op.text(),
                            b_t.as_str(),
                            r_t.as_str()
                        );
                        self.entry = String::from(r_t.as_str());
                        self.pending = None;
                        self.result = true;
                        self.last = true;
                        self.done.truncate(KEPT - 1);
                        self.done.insert(
                            0,
                            Done {
                                a,
                                op,
                                b,
                                result: r,
                            },
                        );
                    }
                    Err(e) => {
                        let why = match e {
                            Error::DivideByZero => "division by zero",
                            Error::TooLarge => "too large",
                        };
                        println!(
                            "calculator: {} {} {} = error: {}",
                            a_t.as_str(),
                            op.text(),
                            b_t.as_str(),
                            why
                        );
                        self.fail(e);
                    }
                }
            }
            Press::Clear => self.reset(None),
            Press::Back => {
                // A result is replaced, not edited.
                if !self.result {
                    self.entry.pop();
                    if self.entry == "-" {
                        self.entry.clear();
                    }
                }
            }
            Press::Negate => {
                self.last = false;
                if let Some(rest) = self.entry.strip_prefix('-') {
                    self.entry = String::from(rest);
                } else if !self.entry.is_empty() && !self.number().is_zero() {
                    self.entry.insert(0, '-');
                }
            }
            Press::Percent => {
                if !self.entry.is_empty() {
                    self.entry = String::from(self.number().percent().text().as_str());
                    self.result = true;
                    self.last = false;
                }
            }
        }
    }

    /// A digit after a result starts a new number.
    fn start_number(&mut self) {
        if self.result {
            self.entry.clear();
            self.result = false;
            self.last = false;
        }
    }

    /// Start again; the sums done stay.
    fn reset(&mut self, error: Option<Error>) {
        *self = Calc {
            error,
            done: core::mem::take(&mut self.done),
            ..Calc::default()
        };
    }

    fn number(&self) -> Dec {
        Dec::parse(&self.entry).unwrap_or(Dec::ZERO)
    }

    fn fail(&mut self, e: Error) {
        self.reset(Some(e));
    }

    /// The sum so far, above the number.
    fn sum(&self) -> String {
        match (self.done.first(), self.pending) {
            (Some(d), _) if self.last => d.text(),
            (_, Some((a, op))) => shown(a.text().as_str()) + " " + op.shown(),
            _ => String::new(),
        }
    }

    /// The sums before the one on show.
    fn before(&self) -> &[Done] {
        &self.done[usize::from(self.last && !self.done.is_empty())..]
    }

    /// The history: its title, the bin that empties it, and the sums that
    /// fit. A click takes a result as the number.
    fn history(&mut self, ui: &mut Ui, side: Rect, t: &Theme) {
        let rtl = ui.arabic();
        ui.canvas().fill(side, t.side);
        let edge = if rtl { side.x } else { side.x + side.w - 1 };
        ui.canvas()
            .shade(Rect::new(edge, side.y, 1, side.h), t.edge, t.edge_alpha);
        let inner = Rect::new(side.x + 12, side.y + 16, side.w - 24, side.h - 28);
        let title = Rect::new(inner.x + 10, inner.y, inner.w - 20, 24);
        let (bin_x, name_x) = if rtl {
            (title.x, title.x + 32)
        } else {
            (title.x + title.w - 24, title.x)
        };
        let name = ui.tr("History", "العمليات السابقة");
        let align = if rtl { Align::Right } else { Align::Left };
        ui.text(
            Rect::new(name_x, title.y, title.w - 32, title.h),
            name,
            Style::Strong,
            align,
        );
        if self.done.is_empty() {
            return;
        }
        let bin = Rect::new(bin_x, title.y, 24, 24);
        let on_bin = ui.touch(bin.grow(4));
        draw_bin(
            ui.canvas(),
            bin,
            if on_bin.hover { t.text } else { t.muted },
        );
        if on_bin.clicked {
            self.done.clear();
            self.last = false;
            return;
        }
        let mut take = None;
        for (i, d) in self.before().iter().enumerate() {
            let row = Rect::new(inner.x, inner.y + 34 + 62 * i as i32, inner.w, 60);
            if row.y + row.h > inner.y + inner.h {
                break;
            }
            let touch = ui.touch(row);
            if touch.hover {
                ui.canvas().round_rect(row, 10, t.selected, 255);
            }
            if touch.clicked {
                take = Some(d.result);
            }
            let line = Rect::new(row.x + 10, row.y, row.w - 20, row.h);
            number(ui.canvas(), line, row.y + 22, 14, &d.text(), t.muted);
            let result = shown(d.result.text().as_str());
            number(ui.canvas(), line, row.y + 48, 19, &result, t.text);
        }
        if let Some(n) = take {
            if self.error.is_some() {
                self.reset(None);
            }
            self.entry = String::from(n.text().as_str());
            self.result = true;
            self.last = false;
        }
    }

    /// The number, with the lines above it.
    fn display(&self, ui: &mut Ui, l: &layout::Layout, t: &Theme) {
        let show = rect(l.show);
        let mut base = show.y + show.h - l.number / 6;
        if let Some(e) = self.error {
            let why = match e {
                Error::DivideByZero => ui.tr("Cannot divide by zero", "لا يمكن القسمة على صفر"),
                Error::TooLarge => ui.tr("Too large", "العدد كبير جدًا"),
            };
            // As large as fits.
            let style = [Style::Title, Style::Heading, Style::Body]
                .into_iter()
                .find(|&s| ui.text_width(why, s) <= show.w)
                .unwrap_or(Style::Small);
            let h = line_height(style);
            let r = Rect::new(show.x, show.y + show.h - h, show.w, h);
            ui.text_color(r, why, style, Align::Right, t.danger);
            return;
        }
        let text = if !self.entry.is_empty() {
            shown(&self.entry)
        } else if let Some((a, _)) = self.pending {
            shown(a.text().as_str())
        } else {
            String::from("0")
        };
        number(ui.canvas(), show, base, l.number, &text, t.text);
        base -= l.number * 94 / 100 + l.sum * 35 / 100;
        number(ui.canvas(), show, base, l.sum, &self.sum(), t.soft);
        if l.before
            && let Some(d) = self.before().first()
        {
            base -= l.sum * 80 / 100 + 10;
            let text = d.text() + " = " + &shown(d.result.text().as_str());
            number(ui.canvas(), show, base, 14, &text, t.muted);
        }
    }
}

impl Done {
    /// The sum without its result.
    fn text(&self) -> String {
        let mut s = shown(self.a.text().as_str());
        s.push(' ');
        s.push_str(self.op.shown());
        s.push(' ');
        s + &shown(self.b.text().as_str())
    }
}

/// A number as the window shows it: "1 250", with a real minus sign.
fn shown(n: &str) -> String {
    let mut s = String::new();
    grouped(n, |p| s.push_str(p));
    s
}

fn rect((x, y, w, h): layout::Area) -> Rect {
    Rect::new(x, y, w, h)
}

/// Numbers ending at the right edge of `r`, on `base`: at `size`, or
/// smaller when they do not fit.
fn number(c: &mut Canvas, r: Rect, base: i32, size: i32, s: &str, color: u32) {
    let w = digits_width(size, s);
    let size = if w <= r.w {
        size
    } else {
        (size * r.w / w).max(8)
    };
    c.digits(size, r.x + r.w - digits_width(size, s), base, s, color);
}

impl App for Calc {
    fn min_size(&self) -> Option<(i32, i32)> {
        Some(LEAST)
    }

    fn draw(&mut self, ui: &mut Ui) {
        for k in ui.keys() {
            if let Some(p) = typed(k) {
                self.press(p);
            }
        }
        ui.clear();
        let t = *ui.theme();
        let l = layout(ui.width(), ui.height(), ui.arabic());
        if let Some(side) = l.side {
            self.history(ui, rect(side), &t);
        }
        // The keys first: what they change is in the number drawn after.
        for (row, keys) in KEYS.iter().enumerate() {
            for (col, &(press, face)) in keys.iter().enumerate() {
                let r = rect(l.key(row, col));
                let touch = ui.touch(r);
                if touch.clicked {
                    self.press(press);
                }
                let (fill, color, size) = match press {
                    Press::Equals => (t.accent, t.on_accent, l.equals),
                    Press::Op(_) => (blend(t.bg, t.accent, 51), t.text, l.operator),
                    Press::Digit(_) | Press::Point => (t.card, t.text, l.digit),
                    _ => (t.raised, t.soft, l.tool),
                };
                let fill = if touch.held {
                    blend(fill, t.bg, 110)
                } else if touch.hover {
                    blend(fill, t.edge, 22)
                } else {
                    fill
                };
                let c = ui.canvas();
                c.round_rect(r, l.corner, fill, 255);
                if press != Press::Equals {
                    c.round_outline(r, l.corner, t.edge, t.edge_alpha);
                }
                if press == Press::Back {
                    draw_delete(c, r, l.delete, color);
                } else {
                    c.digits_center(size, r, face, color);
                }
            }
        }
        self.display(ui, &l, &t);
    }
}

/// Lines between points given in a 24 x 24 picture, `side` pixels large, in
/// the middle of `r`.
fn picture(c: &mut Canvas, r: Rect, side: i32, w: i32, color: u32, lines: &[&[(i32, i32)]]) {
    let (x, y) = (r.x + (r.w - side) / 2, r.y + (r.h - side) / 2);
    // The points are in tenths.
    let at = |(px, py): (i32, i32)| (x + (px * side + 120) / 240, y + (py * side + 120) / 240);
    for line in lines {
        for p in line.windows(2) {
            let (a, b) = (at(p[0]), at(p[1]));
            c.line(a.0, a.1, b.0, b.1, w, color);
        }
    }
}

/// A key pointing left, with a cross in it.
fn draw_delete(c: &mut Canvas, r: Rect, side: i32, color: u32) {
    let w = (side * 17 / 240).max(2);
    let key: &[(i32, i32)] = &[
        (30, 120),
        (90, 50),
        (195, 50),
        (210, 65),
        (210, 175),
        (195, 190),
        (90, 190),
        (30, 120),
    ];
    let cross: [&[(i32, i32)]; 2] = [&[(115, 95), (165, 145)], &[(165, 95), (115, 145)]];
    picture(c, r, side, w, color, &[key, cross[0], cross[1]]);
}

fn draw_bin(c: &mut Canvas, r: Rect, color: u32) {
    let lines: [&[(i32, i32)]; 3] = [
        &[(45, 70), (195, 70)],
        &[(90, 70), (90, 45), (150, 45), (150, 70)],
        &[(65, 70), (75, 195), (165, 195), (175, 70)],
    ];
    picture(c, r, 20, 2, color, &lines);
}

/// The window's size as it opens.
pub const OPENS: (i32, i32) = SIZE;
