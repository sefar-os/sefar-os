// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Added to the SDK's copy by scripts/preview-app.py: draw an app into
//! memory, as `run` would after these clicks and keys.
use crate::{App, Canvas, Event, Held, Key, Theme, Ui, ui::Input, window::Button};

pub enum Step {
    Click(i32, i32),
    Hover(i32, i32),
    Key(Key),
    /// A key with others held.
    Held(Key, Held),
    Right(i32, i32),
    /// The wheel, at a place.
    Wheel(i32, i32, i32),
    /// A picture between two keys.
    Draw,
}

pub fn render(app: &mut dyn App, (w, h): (i32, i32), light: bool, arabic: bool, steps: &[Step]) -> alloc::vec::Vec<u32> {
    let mut theme = Theme::desktop();
    let accent = theme.accent;
    theme.set_appearance(light, accent);
    theme.arabic = arabic;
    let mut input = Input::default();
    let mut c = Canvas::new(w, h).expect("no memory");
    let mut picture = |input: &mut Input, app: &mut dyn App| {
        let mut ui = Ui::new(&mut c, input, &theme);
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
    };
    if steps.is_empty() {
        picture(&mut input, app);
    }
    for s in steps {
        match *s {
            Step::Click(x, y) => {
                input.note(&Event::Press { x, y, button: Button::Left });
                input.note(&Event::Release { x, y, button: Button::Left });
                input.mouse = None;
            }
            Step::Held(k, held) => {
                input.note(&Event::Held(held));
                input.note(&Event::Key(k));
                input.note(&Event::Held(Held::default()));
                continue;
            }
            Step::Right(x, y) => input.note(&Event::Press { x, y, button: Button::Right }),
            Step::Draw => {}
            Step::Wheel(x, y, n) => {
                input.note(&Event::Motion { x, y });
                input.note(&Event::Wheel(n));
            }
            Step::Hover(x, y) => input.note(&Event::Motion { x, y }),
            // Keys in a row are taken together, by the next picture.
            Step::Key(k) => {
                input.note(&Event::Key(k));
                continue;
            }
        }
        picture(&mut input, app);
    }
    if input.pending() {
        picture(&mut input, app);
    }
    c.px.to_vec()
}
