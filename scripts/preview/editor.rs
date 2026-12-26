// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

// The pictures of the text editor: every approved size, both themes, both
// languages. APP is replaced by the app's folder.
extern crate alloc;
#[path = "APP/src/doc.rs"]
mod doc;
#[path = "APP/src/editor.rs"]
mod editor;
#[path = "APP/src/page.rs"]
mod page;
use sefar_sdk::{App, Document, Given, Held, Key, preview::{Step, render}};

const EN: &str = "Tassili n'Ajjer trip\n\nWe land in Djanet on Thursday evening and sleep near the airport.\nIn the morning the guide takes us up to the Sefar plateau, a seven hour walk.\n\nWhat to bring:\n- water for two days\n- walking shoes and a hat\n- a spare camera battery\n";
const AR: &str = "رحلة تاسيلي ناجر\n\nنصل إلى جانت مساء الخميس، ونبيت قرب المطار.\nفي الصباح نصعد مع الدليل إلى هضبة سفار Sefar plateau، والمشي سبع ساعات.\n\nما نأخذه معنا:\n- ماء ليومين\n- حذاء مشي وقبعة\n- بطارية إضافية للكاميرا\n";

fn main() {
    let out = std::env::args().nth(1).unwrap();
    let sizes = [("small", editor::LEAST), ("normal", editor::OPENS), ("half", (626, 621)), ("full", (1280, 760)), ("hp", (1920, 1040))];
    let shift = Held { shift: true, ctrl: false };
    let none = Held::default();
    for (name, size) in sizes {
        for what in ["text", "find", "menu", "ask", "long"] {
            if what != "text" && !["small", "normal"].contains(&name) { continue; }
            for light in [false, true] {
                if what != "text" && light { continue; }
                for arabic in [false, true] {
                    let mut app = editor::Editor::default();
                    let text = if arabic { AR } else { EN };
                    let text = if what == "long" { text.repeat(8) } else { text.into() };
                    app.given(Given::Document(Document {
                        name: if arabic { "رحلة تاسيلي.txt" } else { "Tassili trip.txt" }.into(),
                        data: Some(text.into()), read_only: false, index: 0, count: 1,
                    }));
                    let mut steps = vec![Step::Held(Key::Down, none), Step::Held(Key::Down, none), Step::Held(Key::Down, none), Step::Draw];
                    for _ in 0..5 { steps.push(Step::Held(if arabic { Key::Left } else { Key::Right }, Held { ctrl: true, shift: false })); }
                    for _ in 0..2 { steps.push(Step::Held(if arabic { Key::Left } else { Key::Right }, Held { ctrl: true, ..shift })); }
                    match what {
                        "find" => {
                            steps.push(Step::Held(Key::Ctrl('f'), none));
                            steps.push(Step::Draw);
                            for c in if arabic { "ما" } else { "th" }.chars() { steps.push(Step::Key(Key::Char(c))); }
                        }
                        "menu" => steps.push(Step::Right(size.0 / 2, 160)),
                        "ask" => { steps.push(Step::Key(Key::Char('x'))); steps.push(Step::Key(Key::Ctrl('o'))); }
                        "long" => for _ in 0..3 { steps.push(Step::Key(Key::PageDown)); },
                        _ => {}
                    }
                    let px = render(&mut app, size, light, arabic, &steps);
                    let raw: Vec<u8> = px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
                    let f = format!("{out}/{name}-{what}-{}-{}.{}x{}.rgb", if light { "light" } else { "dark" }, if arabic { "ar" } else { "en" }, size.0, size.1);
                    std::fs::write(f, raw).unwrap();
                }
            }
        }
    }
}
