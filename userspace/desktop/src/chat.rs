// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The Assistant as a conversation: `/bin/ai -i` runs behind pipes, and its
//! output is turned into chat bubbles and plan cards (each step with its
//! state: waiting, asking you, done, refused, failed).

use crate::page::Page;
use crate::panes::{self, Kind};
use crate::theme::*;
use crate::wrap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use gui::{Canvas, Field, Rect, Style, label_width};
use libsefar as os;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum State {
    Waiting,
    Asking,
    Done,
    Refused,
    Failed,
}

pub struct StepCard {
    pub text: String,
    pub state: State,
    pub notes: Vec<String>,
}

pub enum Msg {
    User(String),
    Text(String),
    Plan(Vec<StepCard>),
}

pub struct Chat {
    pub stdin: u64,
    pub stdout: u64,
    pub pid: u64,
    pub alive: bool,
    pub msgs: Vec<Msg>,
    pub input: gui::Field,
    pub busy: bool,
    partial: String,
    /// A request to send once the assistant is ready.
    queued: Option<String>,
}

impl Chat {
    pub fn spawn() -> os::Result<Chat> {
        let t = crate::apps::Term::spawn(80, 4, "/bin/ai", &["ai", "-i"])?;
        // `Term` has no destructor: its pipes now belong to the chat.
        let c = Chat {
            stdin: t.stdin,
            stdout: t.stdout,
            pid: t.pid,
            alive: true,
            msgs: Vec::new(),
            input: gui::Field::default(),
            busy: true,
            partial: String::new(),
            queued: None,
        };
        Ok(c)
    }

    pub fn close(&mut self) -> Option<u64> {
        if self.stdin != u64::MAX {
            let _ = os::close(self.stdin);
            let _ = os::close(self.stdout);
            self.stdin = u64::MAX;
            return Some(self.pid);
        }
        None
    }

    /// Send a request typed by the person.
    pub fn send(&mut self, text: &str) {
        let text = text.trim();
        if text.is_empty() || !self.alive {
            return;
        }
        self.msgs.push(Msg::User(text.into()));
        let _ = os::write(self.stdin, format!("{}\n", text).as_bytes());
        self.busy = true;
    }

    /// Send `text` as soon as the assistant shows its prompt (so its
    /// greeting comes first).
    pub fn queue(&mut self, text: &str) {
        if self.busy {
            self.queued = Some(text.into());
        } else {
            self.send(text);
        }
    }

    /// Read what the assistant printed. Returns whether anything changed.
    pub fn pump(&mut self) -> bool {
        let mut changed = false;
        let mut buf = [0u8; 2048];
        while self.alive && os::fd_ready(self.stdout) {
            match os::read(self.stdout, &mut buf) {
                Ok(0) | Err(_) => {
                    self.alive = false;
                    self.busy = false;
                    self.msgs
                        .push(Msg::Text("The assistant has stopped.".into()));
                }
                Ok(n) => self.partial.push_str(&String::from_utf8_lossy(&buf[..n])),
            }
            changed = true;
        }
        while let Some(i) = self.partial.find('\n') {
            let line: String = self.partial[..i].into();
            self.partial.drain(..=i);
            self.line(line.trim_end_matches('\r'));
        }
        if self.partial == "ai> " && self.busy {
            self.busy = false;
            if let Some(q) = self.queued.take() {
                self.send(&q);
            }
            changed = true;
        }
        changed
    }

    fn step(&mut self, n: usize) -> Option<&mut StepCard> {
        self.msgs.iter_mut().rev().find_map(|m| match m {
            Msg::Plan(s) => s.get_mut(n.wrapping_sub(1)),
            _ => None,
        })
    }

    fn text(&mut self, s: &str) {
        if s.trim().is_empty() {
            return;
        }
        if let Some(Msg::Text(t)) = self.msgs.last_mut() {
            t.push(' ');
            t.push_str(s.trim());
        } else {
            self.msgs.push(Msg::Text(s.trim().into()));
        }
    }

    fn line(&mut self, l: &str) {
        if l.starts_with("ai> ") {
            return; // our own request, echoed back
        }
        if l == "Plan:" {
            self.msgs.push(Msg::Plan(Vec::new()));
            return;
        }
        // "  N. text": a step of the plan just announced.
        if let Some(Msg::Plan(steps)) = self.msgs.last_mut()
            && let Some((num, text)) = l.trim_start().split_once(". ")
            && l.starts_with("  ")
            && num.parse::<usize>() == Ok(steps.len() + 1)
        {
            steps.push(StepCard {
                text: text.into(),
                state: State::Waiting,
                notes: Vec::new(),
            });
            return;
        }
        // "[N] ...": news about step N.
        if let Some(rest) = l.strip_prefix('[')
            && let Some((num, msg)) = rest.split_once("] ")
            && let Ok(n) = num.parse::<usize>()
            && let Some(card) = self.step(n)
        {
            if let Some(why) = msg.strip_prefix("DENIED: ") {
                card.state = State::Refused;
                card.notes.push(format!("Blocked by the rules: {}", why));
            } else if msg.starts_with("not allowed by you") {
                card.state = State::Refused;
                if card.notes.is_empty() {
                    card.notes.push("You refused this step.".into());
                }
            } else if msg.ends_with(": done") {
                card.state = State::Done;
            } else if let Some((_, err)) = msg.split_once(" failed: ") {
                card.state = State::Failed;
                card.notes.push(err.into());
            } else if msg.starts_with("The assistant wants to") {
                card.state = State::Asking;
            }
            return;
        }
        if let Some(a) = l.trim_start().strip_prefix("asked in the system dialog: ") {
            if let Some(card) = self.msgs.iter_mut().rev().find_map(|m| match m {
                Msg::Plan(s) => s.iter_mut().rev().find(|c| c.state == State::Asking),
                _ => None,
            }) {
                card.notes.push(String::from(match a {
                    "allowed" => "You allowed it once.",
                    "refused" => "You refused it.",
                    _ => "Allowed by your 10-minute permission.",
                }));
            }
            return;
        }
        // Indented output of the last finished step.
        if l.starts_with("  ")
            && let Some(Msg::Plan(steps)) = self.msgs.last_mut()
            && let Some(card) = steps.iter_mut().rev().find(|c| c.state == State::Done)
        {
            if card.notes.len() < 6 {
                // Tool output is marked "  | " by the assistant.
                let t = l.trim_start();
                card.notes
                    .push(t.strip_prefix("| ").unwrap_or(t).trim().into());
            }
            return;
        }
        if l.starts_with("Stopping:") {
            return; // the refused step already says so
        }
        self.text(l.strip_prefix("ai: ").unwrap_or(l));
    }
}

const PAD: i32 = 16;
const LINE: i32 = 21;

fn bubble_lines(text: &str, max: i32) -> Vec<String> {
    let mut out = Vec::new();
    for para in text.split('\n') {
        out.extend(wrap(Style::Body, para, max));
    }
    out
}

/// Height of a message when drawn `w` pixels wide.
fn height(m: &Msg, w: i32) -> i32 {
    match m {
        Msg::User(t) | Msg::Text(t) => bubble_lines(t, w * 7 / 10 - 28).len() as i32 * LINE + 22,
        Msg::Plan(steps) => {
            let mut h = 44;
            for s in steps {
                h += 30 + s.notes.len() as i32 * 18;
            }
            h + 8
        }
    }
}

fn draw_msg(s: &mut Canvas, m: &Msg, x: i32, y: i32, w: i32, l: Lang) {
    let p = Page::new(Rect::new(x, y, w, height(m, w)), l);
    match m {
        Msg::User(t) | Msg::Text(t) => {
            let mine = matches!(m, Msg::User(_));
            let lines = bubble_lines(t, w * 7 / 10 - 28);
            let widths = lines.iter().map(|x| label_width(Style::Body, x));
            let bw = widths.max().unwrap_or(0) + 28;
            let h = lines.len() as i32 * LINE + 16;
            let r = p.at(if mine { w - bw } else { 34 }, 0, bw, h);
            if !mine {
                let at = p.at(0, 0, 26, 26);
                icon(s, Icon::Agent, at.x, at.y, 26, false);
            }
            let kind = if mine { Kind::On } else { Kind::Panel };
            panes::draw(s, r, 18, kind);
            let ink = if mine { WHITE } else { palette().text };
            for (i, line) in lines.iter().enumerate() {
                let y = r.y + 8 + i as i32 * LINE;
                if gui::is_rtl(line) {
                    s.label_right(Style::Body, r.x + bw - 14, y, line, ink);
                } else {
                    s.label(Style::Body, r.x + 14, y, line, ink);
                }
            }
        }
        Msg::Plan(steps) => {
            let r = p.at(0, 0, w * 85 / 100, p.c.h - 8);
            let p = p.part(r);
            panes::draw(s, r, 18, Kind::Panel);
            let at = p.at(14, 13, 16, 16);
            seal(s, at.x + 8, at.y + 8, 8, SAFFRON);
            let t = tr(l, "Plan", "الخطة");
            p.start(
                s,
                Style::Strong,
                p.at(38, 11, r.w - 60, 20),
                t,
                palette().text,
            );
            let mut y = 40;
            for (i, st) in steps.iter().enumerate() {
                let at = p.at(14, y + 2, 16, 16);
                let (cx, cy) = (at.x + 8, at.y + 8);
                match st.state {
                    State::Waiting => s.ring(cx, cy, 7, 2, palette().muted, 255, |_, _| false),
                    State::Asking => s.disc(cx, cy, 7, SAFFRON, 255),
                    State::Done => {
                        s.disc(cx, cy, 8, JADE, 255);
                        s.line(cx - 4, cy, cx - 1, cy + 3, 2, WHITE);
                        s.line(cx - 1, cy + 3, cx + 4, cy - 3, 2, WHITE);
                    }
                    State::Refused | State::Failed => {
                        s.disc(cx, cy, 8, CARMINE, 255);
                        s.line(cx - 3, cy - 3, cx + 3, cy + 3, 2, WHITE);
                        s.line(cx + 3, cy - 3, cx - 3, cy + 3, 2, WHITE);
                    }
                }
                let ink = if st.state == State::Waiting {
                    palette().muted
                } else {
                    palette().text
                };
                let t = format!("{}. {}", i + 1, st.text);
                p.start(s, Style::Body, p.at(40, y, r.w - 60, 20), &t, ink);
                y += 24;
                for n in &st.notes {
                    let ink = match st.state {
                        State::Refused | State::Failed => error_text(),
                        _ => palette().soft,
                    };
                    p.start(s, Style::Small, p.at(40, y, r.w - 60, 18), n, ink);
                    y += 18;
                }
                y += 6;
            }
        }
    }
}

/// The text's area in the input field.
pub fn typing_area(input: Rect, l: Lang) -> Rect {
    Page::new(input, l).at(16, 11, input.w - 64, 22)
}

/// Draw the conversation and the input field into `c`, scrolled `back`
/// pixels up from the newest message. Returns the input field's rectangle
/// and the scroll bar.
pub fn draw(
    s: &mut Canvas,
    chat: &Chat,
    c: Rect,
    focused: bool,
    l: Lang,
    back: i32,
) -> (Rect, crate::Bar) {
    let input = Rect::new(c.x + PAD, c.y + c.h - 58, c.w - 2 * PAD, 44);
    let w = c.w - 2 * PAD - 8;
    let visible = input.y - 6 - c.y;
    let total: i32 = chat.msgs.iter().map(|m| height(m, w) + 6).sum::<i32>()
        + if chat.busy && chat.alive { 28 } else { 0 }
        + 14;
    let max = (total - visible).max(0);
    let back = back.clamp(0, max);
    let bar = crate::Bar {
        track: Rect::new(c.x + c.w - 16, c.y + 8, 12, visible - 12),
        total,
        visible,
        pos: max - back,
        step: 48,
    };
    // Messages, newest at the bottom.
    let mut y = input.y - 14 + back;
    let saved = s.clip;
    s.clip = Rect::new(c.x, c.y, c.w, input.y - 6 - c.y).intersect(&saved);
    if chat.busy && chat.alive {
        y -= 20;
        let t = tr(l, "Working…", "يعمل…");
        let at = Page::new(c, l).at(PAD + 4, y - c.y, c.w - 2 * PAD, 18);
        Page::new(c, l).start(s, Style::Small, at, t, palette().soft);
        y -= 8;
    }
    for m in chat.msgs.iter().rev() {
        let h = height(m, w);
        y -= h;
        if y + h < c.y {
            break;
        }
        draw_msg(s, m, c.x + PAD, y, w, l);
        y -= 6;
    }
    if chat.msgs.is_empty() {
        let hint = tr(
            l,
            "Ask in plain words, e.g. \"list files in /disk then memory\".",
            "اكتب طلبك بالإنجليزية، مثل \"list files in /disk then memory\".",
        );
        let cy = c.y + (input.y - c.y) / 2;
        icon(s, Icon::Agent, c.x + c.w / 2 - 32, cy - 90, 64, false);
        s.label_center(
            Style::Heading,
            c.x,
            c.w,
            cy - 12,
            tr(l, "How can I help?", "كيف أستطيع مساعدتك؟"),
            palette().text,
        );
        s.label_center(Style::Body, c.x, c.w, cy + 20, hint, palette().muted);
    }
    s.clip = saved;
    // Input field.
    let p = Page::new(input, l);
    let hint = tr(l, "Ask the assistant…", "اطلب من المساعد…");
    // A caret whenever the window has the keyboard, even before typing.
    p.field(s, input, &Field::default(), false, None, "");
    if focused {
        crate::page::focus_ring(s, input, input.h / 2);
    }
    crate::edit::draw(s, typing_area(input, l), &chat.input, focused, hint);
    // A send button (Enter sends too).
    let ready = !chat.input.is_empty();
    let b = p.at(input.w - 40, 6, 32, 32);
    let kind = if ready { Kind::On } else { Kind::Press };
    panes::draw(s, b, 16, kind);
    let (bx, by) = (b.x + 16, b.y + 16);
    let ink = if ready { WHITE } else { palette().muted };
    s.line(bx, by + 6, bx, by - 6, 2, ink);
    s.line(bx - 5, by - 1, bx, by - 6, 2, ink);
    s.line(bx + 5, by - 1, bx, by - 6, 2, ink);
    (input, bar)
}
