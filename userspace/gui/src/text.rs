// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Proportional, anti-aliased text with Arabic shaping and right-to-left
//! layout.
//!
//! The glyphs come from `fonts/ui.font`, made from Readex Pro (SIL Open
//! Font License) by `scripts/make-ui-font.py`. Arabic letters take their
//! initial, medial or final forms from their neighbours, lam + alef becomes
//! one ligature, and Arabic runs are drawn right to left. A line whose first
//! strong letter is Arabic is laid out right to left as a whole, with Latin
//! words and numbers inside it kept left to right.

use super::{Canvas, blend};
use alloc::vec::Vec;

static DATA: &[u8] = include_bytes!("../fonts/ui.font");

/// The four built-in text styles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// 15 px regular: body text.
    Body = 0,
    /// 15 px semibold: labels, buttons, window titles.
    Strong = 1,
    /// 24 px semibold: headings.
    Title = 2,
    /// 12 px: captions and status text.
    Small = 3,
    /// 96 px light: the lock-screen clock (digits and ':' only).
    Clock = 4,
    /// 19 px semibold: panel headings.
    Heading = 5,
}

// Only the desktop supplies the additional faces. Applications keep their
// original atlas. Measurements and drawing capture the same immutable data.
static READING: libsefar::thread::Mutex<Option<(&'static [u8], usize)>> =
    libsefar::thread::Mutex::new(None);

pub fn reading_font(atlas: &'static [u8], level: usize) {
    *READING.lock() = match level {
        1..=3 => Some((atlas, (level - 1) * 4)),
        _ => None,
    };
}

struct Face {
    data: &'static [u8],
    asc: i32,
    line: i32,
    table: usize,
    count: usize,
}

fn face(st: Style) -> Face {
    let mut p = 5;
    let mut slot = st as usize;
    let mut data = DATA;
    if matches!(st, Style::Body | Style::Strong | Style::Small)
        && let Some((atlas, offset)) = *READING.lock()
    {
        data = atlas;
        slot += offset;
    }
    for i in 0..data[4] as usize {
        let count = u32::from_le_bytes(data[p + 4..p + 8].try_into().unwrap()) as usize;
        if i == slot {
            return Face {
                data,
                asc: data[p + 1] as i32,
                line: data[p + 3] as i32,
                table: p + 8,
                count,
            };
        }
        p += 8 + 14 * count;
    }
    unreachable!("font has every style")
}

#[derive(Clone, Copy)]
struct Glyph {
    adv4: i32,
    left: i32,
    top: i32,
    w: i32,
    h: i32,
    off: usize,
}

fn find(f: &Face, key: u32) -> Option<Glyph> {
    let (mut lo, mut hi) = (0, f.count);
    while lo < hi {
        let mid = (lo + hi) / 2;
        let e = &f.data[f.table + mid * 14..][..14];
        let k = u32::from_le_bytes(e[0..4].try_into().unwrap());
        if k == key {
            return Some(Glyph {
                adv4: e[4] as i32,
                left: e[5] as i8 as i32,
                top: e[6] as i8 as i32,
                w: e[7] as i32,
                h: e[8] as i32,
                off: u32::from_le_bytes(e[10..14].try_into().unwrap()) as usize,
            });
        }
        if k < key {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    None
}

/// The box drawn for a letter the font has not.
const MISSING: u32 = 0xFFFD;

fn glyph(f: &Face, key: u32) -> Glyph {
    // A tab is as wide as four spaces; marks of direction and the like
    // take no room.
    if key == 9 || is_silent(key) {
        let space = find(f, 0x20).map_or(0, |g| g.adv4);
        return Glyph {
            adv4: if key == 9 { space * 4 } else { 0 },
            left: 0,
            top: 0,
            w: 0,
            h: 0,
            off: 0,
        };
    }
    // The narrow space of French numbers is as the other one here.
    let key = if key == 0x202F { 0xA0 } else { key };
    find(f, key)
        .or_else(|| find(f, key & 0x1F_FFFF))
        .or_else(|| find(f, MISSING))
        .or_else(|| find(f, '?' as u32))
        .expect("font has '?'")
}

/// Characters that only say how the text round them is laid out.
fn is_silent(c: u32) -> bool {
    matches!(c, 0x0D | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x2069 | 0xFEFF)
}

/// Line height of a style in pixels.
pub fn line_height(st: Style) -> i32 {
    face(st).line
}

fn is_arabic(c: char) -> bool {
    matches!(c as u32, 0x600..=0x6FF)
}

/// Letters that join only to the letter before them.
fn right_joining(c: u32) -> bool {
    matches!(
        c,
        0x622..=0x625 | 0x627 | 0x629 | 0x62F..=0x632 | 0x648 | 0x649 | 0x671
    )
}

fn joins(c: u32) -> bool {
    matches!(c, 0x622..=0x63A | 0x640..=0x64A | 0x671 | 0x6A4)
}

fn dual_joining(c: u32) -> bool {
    joins(c) && !right_joining(c)
}

fn is_alef(c: u32) -> bool {
    matches!(c, 0x622 | 0x623 | 0x625 | 0x627)
}

/// Shape one Arabic run (logical order) into glyph keys (logical order),
/// each with the character it starts at and how many it stands for.
fn shape(run: &[char], out: &mut Vec<(u32, usize, usize)>) {
    let cps: Vec<u32> = run.iter().map(|&c| c as u32).collect();
    let mut i = 0;
    while i < cps.len() {
        let c = cps[i];
        let prev_joins = i > 0 && dual_joining(cps[i - 1]);
        if c == 0x644 && i + 1 < cps.len() && is_alef(cps[i + 1]) {
            let form = if prev_joins { 3 } else { 0 };
            out.push(((0x1F_0000 + cps[i + 1]) | form << 21, i, 2));
            i += 2;
            continue;
        }
        if !joins(c) {
            out.push((c, i, 1));
            i += 1;
            continue;
        }
        let next_joins = dual_joining(c) && i + 1 < cps.len() && joins(cps[i + 1]);
        let form = match (prev_joins, next_joins) {
            (true, true) => 2,
            (true, false) => 3,
            (false, true) => 1,
            (false, false) => 0,
        };
        out.push((c | form << 21, i, 1));
        i += 1;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Dir {
    L,
    R,
    N,
}

fn dir_of(c: char) -> Dir {
    // The marks that say which way a line goes.
    match c {
        '\u{200F}' => return Dir::R,
        '\u{200E}' => return Dir::L,
        _ => {}
    }
    if is_arabic(c) && !matches!(c as u32, 0x660..=0x669) {
        Dir::R
    } else if c.is_alphanumeric() {
        Dir::L
    } else {
        Dir::N
    }
}

/// Is the line laid out right to left (first strong letter is Arabic)?
pub fn is_rtl(s: &str) -> bool {
    // A number at the start says nothing: "3 من 6" is Arabic.
    s.chars()
        .filter(|c| !c.is_numeric())
        .map(dir_of)
        .find(|d| *d != Dir::N)
        == Some(Dir::R)
}

/// A space, or one that does not break a line (in numbers).
fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\u{A0}' | '\u{202F}')
}

/// One glyph of a line: the bytes of the text it stands for, and whether it
/// is read right to left.
struct Placed {
    key: u32,
    from: usize,
    to: usize,
    /// Where the alef of a lam-alef starts; otherwise `to`.
    second: usize,
    rtl: bool,
}

/// Glyph keys of `s` in visual (left-to-right drawing) order.
fn visual(s: &str) -> Vec<u32> {
    placed(s).into_iter().map(|p| p.key).collect()
}

/// The glyphs of `s` in visual order, with where each comes from.
fn placed(s: &str) -> Vec<Placed> {
    // Arabic vowel marks are not drawn (the atlas has no mark positioning).
    let (chars, at): (Vec<char>, Vec<usize>) = s
        .char_indices()
        .filter(|(_, c)| !matches!(*c as u32, 0x64B..=0x65F | 0x670))
        .map(|(i, c)| (c, i))
        .unzip();
    // Where the character after `i` starts: a mark goes with its letter.
    let end = |i: usize| at.get(i).copied().unwrap_or(s.len());
    let base = if is_rtl(s) { Dir::R } else { Dir::L };
    // Resolve neutrals: same as both neighbours, else the line direction.
    let raw: Vec<Dir> = chars.iter().map(|&c| dir_of(c)).collect();
    let mut dirs = raw.clone();
    // Brackets still open: a closing one goes the way its pair went.
    let mut open: Vec<Dir> = Vec::new();
    for i in 0..dirs.len() {
        if raw[i] != Dir::N {
            continue;
        }
        let opens = matches!(chars[i], '(' | '[' | '«' | '“');
        if matches!(chars[i], ')' | ']' | '»' | '”')
            && let Some(d) = open.pop()
        {
            dirs[i] = d;
            continue;
        }
        // Punctuation touching a word (like "/etc" or "done:") goes with
        // that word when a space is on its other side.
        let space = |j: Option<usize>| j.is_none_or(|j| chars.get(j).is_none_or(|c| is_space(*c)));
        if !is_space(chars[i]) && !(opens && base == Dir::R) {
            let next = chars.get(i + 1).map(|_| raw[i + 1]);
            let prev = if i > 0 { Some(raw[i - 1]) } else { None };
            if let Some(d) = next.filter(|d| *d != Dir::N)
                && space(i.checked_sub(1))
            {
                dirs[i] = d;
                if opens {
                    open.push(d);
                }
                continue;
            }
            if let Some(d) = prev.filter(|d| *d != Dir::N)
                && space(Some(i + 1))
            {
                dirs[i] = d;
                continue;
            }
        }
        let before = raw[..i].iter().rev().find(|d| **d != Dir::N).copied();
        let after = raw[i + 1..].iter().find(|d| **d != Dir::N).copied();
        dirs[i] = match (before, after) {
            (Some(a), Some(b)) if a == b => a,
            _ => base,
        };
        if opens {
            open.push(dirs[i]);
        }
    }
    // Runs of one direction, each turned into glyph keys.
    let mut runs: Vec<Vec<Placed>> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let d = dirs[i];
        let mut j = i;
        while j < chars.len() && dirs[j] == d {
            j += 1;
        }
        let mut keys = Vec::new();
        if d == Dir::R {
            shape(&chars[i..j], &mut keys);
            keys.reverse();
        } else {
            keys.extend(
                chars[i..j]
                    .iter()
                    .enumerate()
                    .map(|(n, &c)| (c as u32, n, 1)),
            );
        }
        let rtl = d == Dir::R;
        runs.push(
            keys.into_iter()
                .map(|(key, n, count)| Placed {
                    key: if rtl { mirror(key) } else { key },
                    from: end(i + n),
                    to: end(i + n + count),
                    second: end(i + n + 1),
                    rtl,
                })
                .collect(),
        );
        i = j;
    }
    if base == Dir::R {
        runs.reverse();
    }
    runs.into_iter().flatten().collect()
}

/// The glyphs of a line with their left and right edges, in 1/4 pixel.
fn edges(st: Style, s: &str) -> Vec<(Placed, i32, i32)> {
    let f = face(st);
    let mut x = 0;
    placed(s)
        .into_iter()
        .map(|p| {
            let from = x;
            x += glyph(&f, p.key).adv4;
            (p, from, x)
        })
        .collect()
}

/// Where the caret stands before byte `at` of `s`, in pixels from the left
/// edge of the line. Inside a lam-alef it stands in the middle.
pub fn caret_x(st: Style, s: &str, at: usize) -> i32 {
    let line = edges(st, s);
    let within = |p: &Placed| p.from <= at && at < p.to;
    let x = if let Some((p, l, r)) = line.iter().find(|(p, ..)| within(p)) {
        // Before a vowel mark is after its letter.
        let part = match at {
            _ if at == p.from => 0,
            _ if p.second < p.to => (r - l) / 2,
            _ => r - l,
        };
        if p.rtl { r - part } else { l + part }
    } else {
        // After the last character.
        line.iter()
            .max_by_key(|(p, ..)| p.to)
            .map_or(0, |(p, l, r)| if p.rtl { *l } else { *r })
    };
    x / 4
}

/// The place in `s` (a byte between two characters) nearest to `x` pixels
/// from the line's left edge.
pub fn caret_at(st: Style, s: &str, x: i32) -> usize {
    let line = edges(st, s);
    let x = x.saturating_mul(4);
    let n = line.iter().position(|(_, _, r)| x < *r);
    let n = n.unwrap_or(line.len().saturating_sub(1));
    let Some((p, l, r)) = line.get(n) else {
        return 0;
    };
    if p.second < p.to && (x - (l + r) / 2).abs() < (r - l) / 4 {
        return p.second;
    }
    let left = x < (l + r) / 2;
    // Between two directions the place after the glyph on the left and the
    // one before this glyph are far apart in the text: the one whose caret
    // stands here.
    if left
        && let Some((q, ..)) = n.checked_sub(1).map(|i| &line[i])
        && q.rtl != p.rtl
    {
        let (a, b) = (
            if q.rtl { q.from } else { q.to },
            if p.rtl { p.to } else { p.from },
        );
        let far = |at: usize| (caret_x(st, s, at) * 4 - l).abs();
        return if far(a) < far(b) { a } else { b };
    }
    if left != p.rtl { p.from } else { p.to }
}

/// The parts of the line that show bytes `from..to` of `s`: (x, width) in
/// pixels, from left to right. Mixed Arabic and Latin text has several.
pub fn spans(st: Style, s: &str, from: usize, to: usize) -> Vec<(i32, i32)> {
    let mut out: Vec<(i32, i32)> = Vec::new();
    for (_, l, r) in edges(st, s)
        .into_iter()
        .filter(|(p, ..)| p.from < to && p.to > from)
    {
        match out.last_mut() {
            Some(last) if last.1 == l => last.1 = r,
            _ => out.push((l, r)),
        }
    }
    out.into_iter()
        .map(|(l, r)| (l / 4, (r + 3) / 4 - l / 4))
        .collect()
}

/// Brackets are mirrored inside right-to-left runs.
fn mirror(k: u32) -> u32 {
    match k {
        0x28 => 0x29,
        0x29 => 0x28,
        0x5B => 0x5D,
        0x5D => 0x5B,
        0x3C => 0x3E,
        0x3E => 0x3C,
        0xAB => 0xBB,
        0xBB => 0xAB,
        k => k,
    }
}

/// Width of `s` in pixels.
pub fn width(st: Style, s: &str) -> i32 {
    let _text = crate::timing::within(crate::timing::Part::Text);
    let f = face(st);
    let adv: i32 = visual(s).into_iter().map(|k| glyph(&f, k).adv4).sum();
    (adv + 3) / 4
}

/// Where to break `s` into lines no wider than `max` pixels: the first
/// byte of each line after the first. After a space if there is one, whose
/// width does not count; a word wider than a line is broken inside.
pub fn breaks(st: Style, s: &str, max: i32) -> Vec<usize> {
    let mut out = Vec::new();
    let f = face(st);
    // No text of this many letters can be too wide (the widest: an em).
    if s.len() as i64 * i64::from(f.line) <= i64::from(max) {
        return out;
    }
    let max = max.max(1);
    let (mut from, mut used) = (0, 0);
    while from < s.len() {
        let word = s[from..].find([' ', '\t']).unwrap_or(s.len() - from);
        let end = from + word;
        let after = s[end..].trim_start_matches([' ', '\t']);
        let next = s.len() - after.len();
        let w = width(st, &s[from..end]);
        if used + w > max && used > 0 {
            out.push(from);
            used = 0;
        }
        if w > max {
            // Letters measured alone: never narrower than they are drawn
            // joined, up to a pixel.
            for (i, c) in s[from..end].char_indices() {
                let mut b = [0; 4];
                let cw = width(st, c.encode_utf8(&mut b));
                if used + cw > max && used > 0 {
                    out.push(from + i);
                    used = 0;
                }
                used += cw;
            }
        } else {
            used += w;
        }
        used += width(st, &s[end..next]);
        from = next;
    }
    out
}

/// Cut `s` to fit `max` pixels, adding "…" when shortened.
pub fn fit(st: Style, s: &str, max: i32) -> alloc::string::String {
    if s.is_empty() || width(st, s) <= max {
        return s.into();
    }
    let mut out: alloc::string::String = s.into();
    while !out.is_empty() {
        out.pop();
        let t = alloc::format!("{}…", out.trim_end());
        if width(st, &t) <= max {
            return t;
        }
    }
    "…".into()
}

impl Canvas {
    /// Draw `s` with its top-left at (x, y). Returns the x after the text.
    pub fn label(&mut self, st: Style, x: i32, y: i32, s: &str, color: u32) -> i32 {
        let _text = crate::timing::within(crate::timing::Part::Text);
        let f = face(st);
        let base = y + f.asc;
        let mut pen4 = x * 4;
        for key in visual(s) {
            let g = glyph(&f, key);
            let gx = pen4 / 4 + g.left;
            let gy = base - g.top;
            for row in 0..g.h {
                let py = gy + row;
                if py < self.clip.y || py >= self.clip.y + self.clip.h {
                    continue;
                }
                for col in 0..g.w {
                    let px = gx + col;
                    let a = f.data[g.off + (row * g.w + col) as usize] as u32;
                    if a == 0 || !self.clip.contains(px, py) {
                        continue;
                    }
                    let i = (py * self.w + px) as usize;
                    self.px[i] = if a == 255 {
                        color
                    } else {
                        blend(self.px[i], color, a)
                    };
                }
            }
            pen4 += g.adv4;
        }
        (pen4 + 3) / 4
    }

    /// Draw `s` ending at `right` (for right-aligned and Arabic text).
    pub fn label_right(&mut self, st: Style, right: i32, y: i32, s: &str, color: u32) {
        let w = width(st, s);
        self.label(st, right - w, y, s, color);
    }

    /// Draw `s` centred in the span `x .. x + w`.
    pub fn label_center(&mut self, st: Style, x: i32, w: i32, y: i32, s: &str, color: u32) {
        let tw = width(st, s);
        self.label(st, x + (w - tw) / 2, y, s, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_break_where_they_fit() {
        for text in [
            "In the morning the guide takes us up to the Sefar plateau",
            "في الصباح نصعد مع الدليل إلى هضبة سفار، والمشي سبع ساعات",
            "averyveryverylongwordwithoutanyspaces andmore",
            "  two  spaces\tand a tab   ",
        ] {
            for max in [1, 40, 90, 200] {
                let mut ends = breaks(Style::Body, text, max);
                ends.push(text.len());
                let mut from = 0;
                for to in ends {
                    assert!(from < to && text.is_char_boundary(to));
                    let line = text[from..to].trim_end();
                    let one = line.chars().count() < 2;
                    assert!(one || width(Style::Body, line) <= max + 2, "{line} {max}");
                    from = to;
                }
                assert_eq!(from, text.len());
            }
        }
        assert!(breaks(Style::Body, "", 0).is_empty());
    }

    #[test]
    fn brackets_keep_to_what_they_hold() {
        let seen = |s: &str| -> alloc::string::String {
            let keys = visual(s).into_iter().map(|k| k & 0x1F_FFFF);
            keys.filter_map(char::from_u32)
                .map(|c| {
                    if is_arabic(c) || c as u32 > 0xFFFF {
                        '-'
                    } else {
                        c
                    }
                })
                .collect()
        };
        // Right to left: the text starts at the right, mirrored brackets too.
        assert_eq!(seen("تم «Calc»؟"), "؟«Calc» --".replace('؟', "-"));
        assert_eq!(seen("اسم (a-z, 0-9)"), "(a-z, 0-9) ---");
        assert_eq!(seen("root (مدير)"), "root (----)");
        assert_eq!(seen("تم (2)"), "(2) --");
        assert_eq!(seen("Install “Calc”?"), "Install “Calc”?");
        assert_eq!(seen("mimi (you)"), "mimi (you)");
    }

    #[test]
    fn a_mark_says_which_way_a_line_goes() {
        assert!(is_rtl("\u{200F}Sefar") && !is_rtl("\u{200E}سفار"));
        assert_eq!(
            width(Style::Body, "\u{200F}Sefar"),
            width(Style::Body, "Sefar")
        );
        assert_eq!(width(Style::Body, "\t"), width(Style::Body, "    "));
        assert!(is_rtl("3 من 6") && !is_rtl("3 of 6") && !is_rtl("42"));
        // English first in an Arabic line is on its right.
        let line = "\u{200F}Sefar OS نظام";
        assert!(caret_x(Style::Body, line, 3) > caret_x(Style::Body, line, line.len()));
    }

    const TEXTS: [&str; 7] = [
        "",
        "plain text",
        "سلام عليكم",
        "لا إله",
        "افتح Sefar OS الآن",
        "say مرحبا twice",
        "مُحَمَّد 12",
    ];

    /// A click where the caret stands finds the same place again, and the
    /// caret never leaves the line.
    #[test]
    fn the_caret_and_the_mouse_agree() {
        for s in TEXTS {
            let w = width(Style::Body, s);
            for (at, _) in s.char_indices().chain([(s.len(), ' ')]) {
                if s[at..].starts_with(|c| matches!(c as u32, 0x64B..=0x65F)) {
                    continue; // between a letter and its mark
                }
                let x = caret_x(Style::Body, s, at);
                assert!((0..=w).contains(&x), "{s} {at}: {x} of {w}");
                let back = caret_at(Style::Body, s, x);
                assert!(s.is_char_boundary(back));
                assert!(
                    (caret_x(Style::Body, s, back) - x).abs() <= 1,
                    "{s}: {at} -> {back}"
                );
            }
        }
    }

    #[test]
    fn arabic_starts_at_the_right() {
        let s = "سلام";
        let w = width(Style::Body, s);
        assert!(caret_x(Style::Body, s, 0) >= w - 1);
        assert_eq!(caret_x(Style::Body, s, s.len()), 0);
        assert_eq!(caret_at(Style::Body, s, w + 50), 0);
        assert_eq!(caret_at(Style::Body, s, -9), s.len());
    }

    #[test]
    fn a_selection_covers_its_characters() {
        for s in TEXTS {
            let all: i32 = spans(Style::Body, s, 0, s.len()).iter().map(|p| p.1).sum();
            assert!((all - width(Style::Body, s)).abs() <= 1, "{s}");
            assert!(spans(Style::Body, s, 0, 0).is_empty());
        }
        // One selection in the text, two places on the line.
        let s = "abc سلام xyz";
        let sal = s.find('س').unwrap();
        assert_eq!(spans(Style::Body, s, 1, sal + 4).len(), 2);
    }
}
