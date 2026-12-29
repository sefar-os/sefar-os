// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Drawing the inside of a window, and simple controls.
//!
//! Controls are "immediate": `draw` builds the whole picture each time,
//! and a call such as `ui.button(...)` both draws the button and says
//! whether it was clicked. There is no tree of widgets to keep in step
//! with the program's own state. When a click or a key changed something,
//! the picture is drawn a second time, so it shows the new state.

use crate::keys::Key;
use crate::theme::Theme;
use crate::window::{Ask, Button, Event, Held};
use alloc::string::String;
use alloc::vec::Vec;
use gui::{Canvas, Rect, Style, blend, fit, label_width, line_height};

/// Where text sits in its rectangle, across.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
    /// Right for Arabic text, left for other text.
    Start,
    /// Left for Arabic text, right for other text (numbers in an Arabic
    /// window stay where a reader of the language looks for them).
    End,
}

/// The mouse and keys since the last picture.
#[derive(Default)]
pub(crate) struct Input {
    pub mouse: Option<(i32, i32)>,
    /// Where the left button went down, while it is held.
    pub down: Option<(i32, i32)>,
    /// A finished left click: where it went down, where it came up.
    pub click: Option<((i32, i32), (i32, i32))>,
    /// It went down since it was last asked about.
    pub pressed: bool,
    /// Presses in a row at one place: 1, 2 or 3.
    pub times: u32,
    /// Where and when the last press was.
    last: (i32, i32, u64),
    /// Where the right button went down.
    pub right: Option<(i32, i32)>,
    pub keys: Vec<(Key, Held)>,
    pub held: Held,
    pub wheel: i32,
    /// For after the picture: text to copy, a paste, questions, the end.
    pub copy: Option<String>,
    pub notice: Option<String>,
    pub paste: bool,
    pub can_paste: bool,
    pub asks: Vec<Ask>,
    pub quit: bool,
    pub title: Option<String>,
    /// Another picture is wanted in this many milliseconds.
    pub wake: Option<u64>,
}

impl Input {
    pub fn note(&mut self, e: &Event) {
        match *e {
            Event::Motion { x, y } => self.mouse = Some((x, y)),
            // The release would come to whatever is under the mouse now.
            Event::Leave => {
                self.mouse = None;
                self.down = None;
            }
            Event::Press {
                x,
                y,
                button: Button::Left,
            } => {
                self.mouse = Some((x, y));
                self.down = Some((x, y));
                self.pressed = true;
                let now = libsefar::uptime_ms();
                let (lx, ly, at) = self.last;
                let again = now - at < 450 && (x - lx).abs() < 5 && (y - ly).abs() < 5;
                self.times = if again { self.times % 3 + 1 } else { 1 };
                self.last = (x, y, now);
            }
            Event::Release {
                x,
                y,
                button: Button::Left,
            } => {
                if let Some(d) = self.down.take() {
                    self.click = Some((d, (x, y)));
                }
            }
            Event::Press {
                x,
                y,
                button: Button::Right,
            } => {
                self.mouse = Some((x, y));
                self.right = Some((x, y));
            }
            Event::Key(k) => self.keys.push((k, self.held)),
            Event::Held(h) => self.held = h,
            Event::Wheel(n) => self.wheel += n,
            Event::Focus(false) => self.down = None,
            _ => {}
        }
    }

    /// Is there a click or a key for the program to see?
    pub fn pending(&self) -> bool {
        self.click.is_some() || self.right.is_some() || !self.keys.is_empty()
    }
}

/// What the mouse does with an area of the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Touch {
    /// Pressed and released on it.
    pub clicked: bool,
    /// Over it now.
    pub hover: bool,
    /// Pressed on it and still held there.
    pub held: bool,
}

/// The window's picture being drawn, with the input since the last one.
pub struct Ui<'a> {
    c: &'a mut Canvas,
    pub(crate) input: &'a mut Input,
    theme: &'a Theme,
    /// A click or keys were taken: draw again to show what they changed.
    pub(crate) used: bool,
    /// Something in front has the input (`hold`).
    pub(crate) held: bool,
}

impl<'a> Ui<'a> {
    pub(crate) fn new(c: &'a mut Canvas, input: &'a mut Input, theme: &'a Theme) -> Self {
        Ui {
            c,
            input,
            theme,
            used: false,
            held: false,
        }
    }

    /// The width of the inside of the window.
    pub fn width(&self) -> i32 {
        self.c.w
    }

    /// The height of the inside of the window.
    pub fn height(&self) -> i32 {
        self.c.h
    }

    /// The whole inside of the window.
    pub fn area(&self) -> Rect {
        Rect::new(0, 0, self.c.w, self.c.h)
    }

    /// The pixels, for drawing anything else (see the `gui` crate).
    pub fn canvas(&mut self) -> &mut Canvas {
        self.c
    }

    pub fn theme(&self) -> &Theme {
        self.theme
    }

    /// Did the person choose Arabic for the desktop?
    pub fn arabic(&self) -> bool {
        self.theme.arabic
    }

    /// Pick the text for the desktop's language.
    pub fn tr<'s>(&self, en: &'s str, ar: &'s str) -> &'s str {
        if self.theme.arabic { ar } else { en }
    }

    /// Where the mouse is, if it is over the window.
    pub fn mouse(&self) -> Option<(i32, i32)> {
        self.input.mouse
    }

    /// The keys typed since the last picture (each is given once).
    pub fn keys(&mut self) -> Vec<Key> {
        self.keys_held().into_iter().map(|k| k.0).collect()
    }

    /// The same, each with what was held with it.
    pub fn keys_held(&mut self) -> Vec<(Key, Held)> {
        if self.held {
            return Vec::new();
        }
        let k = core::mem::take(&mut self.input.keys);
        if !k.is_empty() {
            self.used = true;
        }
        k
    }

    /// How far the wheel turned since the last picture (notches, positive
    /// downwards), if the mouse is over `r`.
    pub fn wheel(&mut self, r: Rect) -> i32 {
        if self.held || !self.input.mouse.is_some_and(|(x, y)| r.contains(x, y)) {
            return 0;
        }
        let n = core::mem::take(&mut self.input.wheel);
        self.used |= n != 0;
        n
    }

    /// Put text on the clipboard.
    pub fn copy(&mut self, text: String) {
        self.input.copy = Some(text);
    }

    /// Tell the person something, at the corner of the screen: one line. The
    /// desktop adds which app it is from. Not more than one in two seconds.
    pub fn notify(&mut self, text: &str) {
        self.input.notice = Some(text.into());
    }

    /// Ask for the clipboard's text: it comes to `App::pasted`.
    pub fn paste(&mut self) {
        self.input.paste = true;
    }

    /// Is there text on the clipboard?
    pub fn can_paste(&self) -> bool {
        self.input.can_paste
    }

    /// Ask the desktop about the person's files (isolated programs): the
    /// answer comes to `App::given`.
    pub fn ask(&mut self, a: Ask) {
        self.input.asks.push(a);
    }

    /// Change the title in the window's frame.
    pub fn title(&mut self, t: &str) {
        self.input.title = Some(t.into());
    }

    /// Draw another picture in `ms` milliseconds, whether or not something
    /// happens before (the earliest asked for counts): for what goes on by
    /// itself, such as scrolling while the mouse is held at the edge.
    pub fn wake(&mut self, ms: u64) {
        let ms = self.input.wake.map_or(ms, |w| w.min(ms));
        self.input.wake = Some(ms);
    }

    /// Close the window, once this picture is done.
    pub fn quit(&mut self) {
        self.input.quit = true;
    }

    /// Fill the window with the background colour.
    pub fn clear(&mut self) {
        let bg = self.theme.bg;
        self.c.reset_clip();
        self.c.fill(self.area(), bg);
    }

    /// Text in the theme's colour, cut with "…" if it does not fit.
    pub fn text(&mut self, r: Rect, s: &str, style: Style, align: Align) {
        let color = self.theme.text;
        self.text_color(r, s, style, align, color);
    }

    /// Text in `color`, centred down `r`.
    pub fn text_color(&mut self, r: Rect, s: &str, style: Style, align: Align, color: u32) {
        let s = fit(style, s, r.w);
        let y = r.y + (r.h - line_height(style)) / 2;
        let rtl = gui::is_rtl(&s);
        let left = match align {
            Align::Left => true,
            Align::Right => false,
            Align::Start => !rtl,
            Align::End => rtl,
            Align::Center => {
                self.c.label_center(style, r.x, r.w, y, &s, color);
                return;
            }
        };
        if left {
            self.c.label(style, r.x, y, &s, color);
        } else {
            self.c.label_right(style, r.x + r.w, y, &s, color);
        }
    }

    /// The width of `s` drawn in `style`.
    pub fn text_width(&self, s: &str, style: Style) -> i32 {
        label_width(style, s)
    }

    /// What the mouse does on `r`, for a control the program draws itself.
    pub fn touch(&mut self, r: Rect) -> Touch {
        if self.held {
            return Touch::default();
        }
        let clicked = self
            .input
            .click
            .is_some_and(|(d, u)| r.contains(d.0, d.1) && r.contains(u.0, u.1));
        if clicked {
            self.input.click = None;
            self.used = true;
        }
        let over = |p: Option<(i32, i32)>| p.is_some_and(|(x, y)| r.contains(x, y));
        let hover = over(self.input.mouse);
        Touch {
            clicked,
            hover,
            held: hover && over(self.input.down),
        }
    }

    /// A button; true when it was clicked (pressed and released on it).
    pub fn button(&mut self, r: Rect, label: &str) -> bool {
        self.button_with(r, label, Style::Strong, false)
    }

    /// A button in the accent colour, for the main action.
    pub fn accent_button(&mut self, r: Rect, label: &str) -> bool {
        self.button_with(r, label, Style::Strong, true)
    }

    /// A button with the label in `style`, in the accent colour or not.
    pub fn button_with(&mut self, r: Rect, label: &str, style: Style, accent: bool) -> bool {
        let Touch {
            clicked,
            hover,
            held,
        } = self.touch(r);
        let t = *self.theme;
        let base = if accent { t.accent } else { t.raised };
        let fill = if held {
            blend(base, t.bg, 110)
        } else if hover {
            blend(base, 0xff_ffff, 28)
        } else {
            base
        };
        self.c.round_rect(r, t.radius, fill, 255);
        let color = if accent { t.on_accent } else { t.text };
        self.text_color(r, label, style, Align::Center, color);
        clicked
    }
}
