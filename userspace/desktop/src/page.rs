// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! What the desktop's own pages are made of: a layout that starts at the
//! right in Arabic, and the glass controls of docs/design/liquid-glass
//! (buttons, segments, switches, side rows, fields), plain as in glass-2.

use crate::panes::{self, Kind};
use crate::theme::*;
use gui::look::Shadow;
use gui::{Canvas, Field, Rect, Sign, Style, fit, label_width};

/// A page laid out from the start of the line: the right in Arabic.
#[derive(Clone, Copy)]
pub struct Page {
    pub c: Rect,
    pub rtl: bool,
    pub l: Lang,
}

/// The shadow of a small piece.
const UNDER: Shadow = Shadow {
    spread: 5,
    down: 1,
    alpha: 44,
};

impl Page {
    pub fn new(c: Rect, l: Lang) -> Page {
        Page {
            c,
            rtl: l == Lang::Ar,
            l,
        }
    }
    /// A rectangle `x` from the start of the line.
    pub fn at(&self, x: i32, y: i32, w: i32, h: i32) -> Rect {
        let x = if self.rtl { self.c.w - x - w } else { x };
        Rect::new(self.c.x + x, self.c.y + y, w, h)
    }
    /// The same inside another page.
    pub fn part(&self, r: Rect) -> Page {
        Page { c: r, ..*self }
    }
    pub fn tr(&self, en: &'static str, ar: &'static str) -> &'static str {
        tr(self.l, en, ar)
    }
    pub fn start(&self, s: &mut Canvas, st: Style, r: Rect, text: &str, c: u32) {
        self.put(s, st, r, text, c, self.rtl);
    }
    pub fn end(&self, s: &mut Canvas, st: Style, r: Rect, text: &str, c: u32) {
        self.put(s, st, r, text, c, !self.rtl);
    }
    fn put(&self, s: &mut Canvas, st: Style, r: Rect, text: &str, c: u32, right: bool) {
        let text = fit(st, text, r.w);
        // Where the drawing has it: in the middle of the letters.
        let low = i32::from(!matches!(st, Style::Strong));
        let y = r.y + (r.h - gui::line_height(st)) / 2 + low;
        if right {
            s.label_right(st, r.x + r.w, y, &text, c);
        } else {
            s.label(st, r.x, y, &text, c);
        }
    }
    /// Lines of text from the start of the line; how tall they are.
    pub fn lines(&self, s: &mut Canvas, st: Style, r: Rect, step: i32, text: &str, c: u32) -> i32 {
        let ends = gui::breaks(st, text, r.w);
        let (mut from, mut y) = (0, 0);
        for to in ends.into_iter().chain([text.len()]) {
            let line = Rect::new(r.x, r.y + y, r.w, step);
            self.start(s, st, line, text[from..to].trim(), c);
            from = to;
            y += step;
        }
        y
    }

    /// The signs that point: back is to the right in Arabic.
    pub fn back(&self) -> Sign {
        if self.rtl { Sign::Right } else { Sign::Left }
    }
    pub fn forward(&self) -> Sign {
        if self.rtl { Sign::Left } else { Sign::Right }
    }

    /// A pill of glass with a sign, a name or both in its middle.
    #[allow(clippy::too_many_arguments)]
    pub fn button(
        &self,
        s: &mut Canvas,
        r: Rect,
        kind: Kind,
        sign: Option<Sign>,
        text: &str,
        hover: bool,
        off: bool,
    ) {
        // A tool on the page is round and raised; what is in a card is not.
        let round = kind == Kind::Pill || r.h > 40 || text.is_empty();
        let rad = if round { r.h / 2 } else { 10 };
        if kind == Kind::Pill {
            panes::shadow(s, r, rad, UNDER);
        }
        panes::button(s, r, rad, kind, hover && !off);
        let ink = match kind {
            Kind::On | Kind::Go | Kind::Stop => WHITE,
            _ if off => palette().muted,
            _ => palette().text,
        };
        let big = r.h > 40;
        let side = match (sign, r.h) {
            (None, _) => 0,
            (_, ..=28) => 16,
            _ => 18,
        };
        let gap = if side > 0 && !text.is_empty() { 8 } else { 0 };
        let st = if big || matches!(kind, Kind::On | Kind::Go | Kind::Stop) {
            Style::Strong
        } else {
            Style::Body
        };
        let text = fit(st, text, r.w - side - gap - 16);
        let w = side
            + gap
            + if text.is_empty() {
                0
            } else {
                label_width(st, &text)
            };
        let q = self.part(r);
        let x = (r.w - w) / 2;
        if let Some(sign) = sign {
            s.sign(
                sign,
                q.at(x, (r.h - side) / 2, side, side),
                ink,
                if off { 120 } else { 255 },
            );
        }
        if !text.is_empty() {
            self.start(
                s,
                st,
                q.at(x + side + gap, 0, w - side - gap + 2, r.h),
                &text,
                ink,
            );
        }
    }

    /// How wide `button` is with this name.
    pub fn button_width(sign: bool, text: &str) -> i32 {
        label_width(Style::Body, text) + 30 + if sign { 26 } else { 0 }
    }

    /// One of a few choices: the chosen one is raised out of the others.
    /// Gives where each is.
    pub fn segments(
        &self,
        s: &mut Canvas,
        r: Rect,
        names: &[&str],
        signs: &[Sign],
        on: usize,
        hover: Option<usize>,
    ) -> alloc::vec::Vec<Rect> {
        panes::draw(s, r, 10, Kind::Ctl);
        let n = names.len().max(signs.len()).max(1) as i32;
        let q = self.part(r);
        // Shares of the width follow the names.
        let want: i32 = names.iter().map(|t| label_width(Style::Body, t)).sum();
        let spare = (r.w - 6 - 2 * (n - 1) - want) / n;
        let mut x = 3;
        let mut out = alloc::vec::Vec::new();
        for i in 0..n as usize {
            let w = names.get(i).map_or(0, |t| label_width(Style::Body, t)) + spare;
            let w = if i as i32 == n - 1 { r.w - 3 - x } else { w };
            let b = q.at(x, 3, w, r.h - 6);
            let lit = hover == Some(i);
            if i == on {
                panes::shadow(s, b, 8, UNDER);
                panes::draw(s, b, 8, Kind::Thumb);
            } else if lit {
                panes::glow(s, b, 8);
            }
            let ink = if i == on {
                palette().text
            } else {
                palette().soft
            };
            if let Some(sign) = signs.get(i) {
                s.sign(
                    *sign,
                    Rect::new(b.x + (b.w - 16) / 2, b.y + (b.h - 16) / 2, 16, 16),
                    ink,
                    255,
                );
            } else {
                let y = b.y + (b.h - gui::line_height(Style::Body)) / 2 + 1;
                s.label_center(Style::Body, b.x, b.w, y, names[i], ink);
            }
            out.push(b);
            x += w + 2;
        }
        out
    }

    /// How wide `segments` is with these names, `pad` at each side of each.
    pub fn segments_width(names: &[&str], pad: i32) -> i32 {
        let all: i32 = names
            .iter()
            .map(|t| label_width(Style::Body, t) + 2 * pad)
            .sum();
        all + 6 + 2 * (names.len() as i32 - 1)
    }

    /// A row of a side list; the chosen one is a piece of colour.
    pub fn side_row(&self, s: &mut Canvas, r: Rect, radius: i32, on: bool, hover: bool) -> u32 {
        if on && panes::behind() {
            panes::draw(s, r, radius, Kind::Press);
            return palette().text;
        }
        if on {
            panes::button(s, r, radius, Kind::On, hover);
            return WHITE;
        }
        if hover {
            panes::glow(s, r, radius);
        }
        palette().text
    }

    /// A round field with a sign at its start. Gives where its text is.
    pub fn field(
        &self,
        s: &mut Canvas,
        r: Rect,
        f: &Field,
        focused: bool,
        sign: Option<Sign>,
        hint: &str,
    ) -> Rect {
        let rad = r.h / 2;
        panes::shadow(s, r, rad, UNDER);
        panes::draw(s, r, rad, Kind::Pill);
        if focused {
            focus_ring(s, r, rad);
        }
        let pad = if r.h > 40 { 17 } else { 13 };
        let q = self.part(r);
        let mut x = pad;
        if let Some(sign) = sign {
            s.sign(sign, q.at(x, (r.h - 18) / 2, 18, 18), palette().soft, 255);
            x += 18 + 4;
        }
        let t = q.at(x, (r.h - 22) / 2, r.w - x - pad, 22);
        crate::edit::draw(s, t, f, focused, hint);
        t
    }

    /// A field whose text is a plain string (or dots), typed at its end.
    #[allow(clippy::too_many_arguments)]
    pub fn plain_field(
        &self,
        s: &mut Canvas,
        r: Rect,
        text: &str,
        focused: bool,
        wrong: bool,
        sign: Option<Sign>,
        hint: &str,
    ) {
        let rad = r.h / 2;
        panes::draw(s, r, rad, if wrong { Kind::Bad } else { Kind::Pass });
        if focused {
            focus_ring(s, r, rad);
        }
        let q = self.part(r);
        let mut x = 17;
        if let Some(sign) = sign {
            s.sign(sign, q.at(x, (r.h - 18) / 2, 18, 18), palette().soft, 255);
            x += 29;
        }
        let (t, ink) = if text.is_empty() {
            (hint, palette().soft)
        } else {
            (text, palette().text)
        };
        let gap = if text.is_empty() && focused { 5 } else { 0 };
        q.start(s, Style::Body, q.at(x + gap, 0, r.w - x - 14, r.h), t, ink);
        if focused {
            let w = label_width(Style::Body, text);
            // Latin letters grow to the right, on a line of Arabic too.
            let at = match (text.is_empty(), self.rtl && !gui::is_rtl(text)) {
                (true, _) => x,
                (_, true) => x - 4,
                _ => x + 2 + w,
            };
            s.fill(
                q.at(at.min(r.w - 12), (r.h - 19) / 2, 2, 19),
                chosen_accent(),
            );
        }
    }

    /// A switch, 52 by 26; the knob is towards the end when on.
    pub fn switch(&self, s: &mut Canvas, r: Rect, on: bool, hover: bool) {
        if on {
            panes::button(s, r, 13, Kind::On, hover);
        } else {
            let a = if is_light() { 44 } else { 58 };
            s.round_rect(r, 13, edge(), if hover { a + 16 } else { a });
            s.round_outline(r, 13, edge(), 26);
        }
        let k = self.part(r).at(if on { 24 } else { 3 }, 3, 25, 20);
        s.shadow(k, 10, 4, 1, 60);
        s.round_rect(k, 10, WHITE, 255);
    }
}

/// The line round a field that has the keyboard.
pub fn focus_ring(s: &mut Canvas, r: Rect, rad: i32) {
    s.round_outline(r.grow(1), rad + 1, accent(), 150);
    s.round_outline(r, rad, accent(), 255);
}

/// A panel: where a page's content is.
pub fn card(s: &mut Canvas, r: Rect) {
    panes::draw(s, r, gui::look::CARD_RADIUS, Kind::Panel);
}

/// A meter that fills from the start of the line.
pub fn meter(s: &mut Canvas, p: &Page, r: Rect, permille: u32, color: u32) {
    let rad = r.h / 2;
    s.round_rect(r, rad, palette().text, 56);
    let w = (r.w * permille.min(1000) as i32 / 1000).max(if permille > 0 { r.h } else { 0 });
    if w > 0 {
        s.round_rect(p.part(r).at(0, 0, w, r.h), rad, color, 255);
    }
}

/// Dims a window's content `c` for a question; the title stays as it is.
pub fn veil(s: &mut Canvas, c: Rect) {
    let saved = s.clip;
    s.clip = c.intersect(&saved);
    let r = Rect::new(c.x, c.y - 40, c.w, c.h + 40);
    s.round_rect(r, crate::RADIUS - 1, 0x05162B, 90);
    s.clip = saved;
}

/// A slider in `r` (26 high): a thin track, filled from the start of the
/// line, and a round knob at `permille`.
pub fn slider(s: &mut Canvas, p: &Page, r: Rect, permille: u32, enabled: bool) {
    let track = Rect::new(r.x, r.y + r.h / 2 - 3, r.w, 6);
    let a = if enabled { 255 } else { 110 };
    s.round_rect(track, 3, palette().text, a * 40 / 255);
    let at = r.w * permille.min(1000) as i32 / 1000;
    if at > 0 {
        let full = p.part(track).at(0, 0, at.max(6), 6);
        let ink = if is_light() {
            accent()
        } else {
            chosen_accent()
        };
        s.round_rect(full, 3, ink, a);
    }
    let k = p
        .part(r)
        .at((at - 13).clamp(0, r.w - 26), (r.h - 20) / 2, 26, 20);
    if enabled {
        panes::shadow(
            s,
            k,
            10,
            Shadow {
                spread: 6,
                down: 1,
                alpha: 120,
            },
        );
    }
    s.round_rect(k, 10, if enabled { WHITE } else { palette().muted }, 255);
    s.round_outline(k, 10, INK, 24);
}

/// A small rounded word in its colour, ending `end` from the start of `p`.
pub fn chip(s: &mut Canvas, p: &Page, end: i32, text: &str, ink: u32) -> i32 {
    let w = label_width(Style::Small, text) + 24;
    let r = p.at(end - w, (p.c.h - 24) / 2, w, 24);
    s.round_rect(r, 12, ink, 36);
    let y = r.y + (24 - gui::line_height(Style::Small)) / 2;
    s.label_center(Style::Small, r.x, w, y, text, ink);
    w
}

/// A question in the middle of the window `c`, over all of it: a title, a
/// line or two, then its answers. Clicks elsewhere wait for the answer.
#[allow(clippy::too_many_arguments)]
pub fn ask(
    s: &mut Canvas,
    hits: &mut alloc::vec::Vec<(Rect, crate::Hit)>,
    c: Rect,
    l: Lang,
    title: &str,
    body: &str,
    answers: &[(crate::Hit, Kind, &str)],
    hover: crate::Hit,
) {
    veil(s, c);
    let w = (c.w - 40).min(440);
    let lines = gui::breaks(Style::Body, body, w - 52).len() as i32 + 1;
    let h = 60 + lines * 22 + 22 + 44 + 24;
    let r = Rect::new(c.x + (c.w - w) / 2, c.y + (c.h - h) / 2, w, h);
    panes::shadow(s, r, 28, gui::look::SHADOW_PANEL);
    panes::draw(s, r, 28, Kind::Menu);
    let p = Page::new(r, l);
    p.start(
        s,
        Style::Heading,
        p.at(26, 20, w - 52, 28),
        title,
        palette().text,
    );
    p.lines(
        s,
        Style::Body,
        p.at(26, 56, w - 52, 0),
        22,
        body,
        palette().soft,
    );
    let n = answers.len().max(1) as i32;
    let bw = (w - 52 - 10 * (n - 1)) / n;
    for (i, (hit, kind, t)) in answers.iter().enumerate() {
        let b = p.at(26 + i as i32 * (bw + 10), h - 24 - 44, bw, 44);
        p.button(s, b, *kind, None, t, hover == *hit, false);
        hits.push((b, *hit));
    }
}
