// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Added to the SDK's copy by scripts/preview-app.py: draw an app into
//! memory, as `run` would after these clicks and keys.
use crate::{App, Ask, Canvas, Event, Held, Key, Theme, Ui, ui::Input, window::Button};
use alloc::{string::String, vec::Vec};

pub enum Step {
    Click(i32, i32),
    Hover(i32, i32),
    Key(Key),
    /// A key with others held.
    Held(Key, Held),
    Right(i32, i32),
    /// The button held from one place to another; and still held there.
    Drag((i32, i32), (i32, i32)),
    Holding((i32, i32), (i32, i32)),
    /// The same between two pictures: down, moved and up at once.
    Flick((i32, i32), (i32, i32)),
    /// A click with keys held.
    ClickWith(i32, i32, Held),
    /// Text from the clipboard.
    Paste(&'static str),
    /// The wheel, at a place.
    Wheel(i32, i32, i32),
    /// A picture between two keys.
    Draw,
}

/// A window without a desktop, that stays between steps.
pub struct Screen {
    input: Input,
    canvas: Canvas,
    theme: Theme,
    /// What the app asked of the desktop, until it is taken.
    pub asks: Vec<Ask>,
    pub copied: Option<String>,
    pub quit: bool,
}

impl Screen {
    pub fn new((w, h): (i32, i32), light: bool, arabic: bool) -> Screen {
        let mut theme = Theme::desktop();
        let accent = theme.accent;
        theme.set_appearance(light, accent);
        theme.arabic = arabic;
        Screen {
            input: Input::default(),
            canvas: Canvas::new(w, h).expect("no memory"),
            theme,
            asks: Vec::new(),
            copied: None,
            quit: false,
        }
    }

    pub fn resize(&mut self, (w, h): (i32, i32)) {
        self.canvas = Canvas::new(w, h).expect("no memory");
    }

    pub fn pixels(&self) -> Vec<u32> {
        self.canvas.px.to_vec()
    }

    /// Something of the app's own, with a `Ui`; what it asks is lost.
    pub fn with(&mut self, f: impl FnOnce(&mut Ui)) {
        f(&mut Ui::new(&mut self.canvas, &mut self.input, &self.theme));
    }

    fn picture(&mut self, app: &mut dyn App) {
        let input = &mut self.input;
        let mut ui = Ui::new(&mut self.canvas, input, &self.theme);
        app.draw(&mut ui);
        if ui.used {
            ui.used = false;
            app.draw(&mut ui);
        }
        input.click = None;
        input.right = None;
        input.pressed = false;
        input.wheel = 0;
        input.keys.clear();
        self.asks.append(&mut input.asks);
        if let Some(t) = input.copy.take() {
            self.copied = Some(t);
        }
        if core::mem::take(&mut input.paste)
            && let Some(t) = &self.copied
        {
            app.pasted(t);
        }
        input.can_paste = self.copied.is_some();
        self.quit |= input.quit;
    }

    pub fn steps(&mut self, app: &mut dyn App, steps: &[Step]) {
        let left = Button::Left;
        for s in steps {
            match *s {
                Step::Click(x, y) | Step::ClickWith(x, y, _) => {
                    if let Step::ClickWith(_, _, held) = *s {
                        self.input.note(&Event::Held(held));
                    }
                    self.input.note(&Event::Press { x, y, button: left });
                    self.input.note(&Event::Release { x, y, button: left });
                    self.picture(app);
                    self.input.note(&Event::Held(Held::default()));
                    self.input.mouse = None;
                }
                Step::Flick((x, y), to) => {
                    self.input.note(&Event::Press { x, y, button: left });
                    self.input.note(&Event::Motion { x: to.0, y: to.1 });
                    self.input.note(&Event::Release {
                        x: to.0,
                        y: to.1,
                        button: left,
                    });
                    self.picture(app);
                    self.input.mouse = None;
                }
                Step::Drag((x, y), to) | Step::Holding((x, y), to) => {
                    self.input.note(&Event::Press { x, y, button: left });
                    self.picture(app);
                    self.input.note(&Event::Motion { x: to.0, y: to.1 });
                    self.picture(app);
                    if let Step::Drag(..) = s {
                        self.input.note(&Event::Release {
                            x: to.0,
                            y: to.1,
                            button: left,
                        });
                        self.picture(app);
                        self.input.mouse = None;
                    }
                }
                Step::Paste(t) => {
                    app.pasted(t);
                    self.picture(app);
                }
                Step::Held(k, held) => {
                    self.input.note(&Event::Held(held));
                    self.input.note(&Event::Key(k));
                    self.input.note(&Event::Held(Held::default()));
                }
                Step::Right(x, y) => {
                    self.input.note(&Event::Press {
                        x,
                        y,
                        button: Button::Right,
                    });
                    self.picture(app);
                }
                Step::Draw => self.picture(app),
                Step::Wheel(x, y, n) => {
                    self.input.note(&Event::Motion { x, y });
                    self.input.note(&Event::Wheel(n));
                    self.picture(app);
                }
                Step::Hover(x, y) => {
                    self.input.note(&Event::Motion { x, y });
                    self.picture(app);
                }
                // Keys in a row are taken together, by the next picture.
                Step::Key(k) => self.input.note(&Event::Key(k)),
            }
        }
        if self.input.pending() || steps.is_empty() {
            self.picture(app);
        }
    }
}

pub fn render(
    app: &mut dyn App,
    size: (i32, i32),
    light: bool,
    arabic: bool,
    steps: &[Step],
) -> Vec<u32> {
    let mut s = Screen::new(size, light, arabic);
    s.steps(app, steps);
    s.pixels()
}
