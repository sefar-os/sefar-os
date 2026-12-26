// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

// The pictures of the viewer: every approved size, both themes, both
// languages. APP and ROOT are replaced by the folders.
extern crate alloc;
#[path = "APP/src/viewer.rs"]
mod viewer;
use sefar_sdk::{App, Document, Given, Key, preview::{Step, render}};

const PHOTO: &[u8] = include_bytes!("ROOT/docs/design/basic-apps/photo.jpg");
const DARK: &[u8] = include_bytes!("ROOT/docs/design/basic-apps/wall-dark.jpg");
const LIGHT: &[u8] = include_bytes!("ROOT/docs/design/basic-apps/wall-light.jpg");

fn main() {
    let out = std::env::args().nth(1).unwrap();
    let sizes = [("small", viewer::LEAST), ("normal", viewer::OPENS), ("half", (626, 621)), ("full", (1280, 760)), ("hp", (1920, 1040))];
    let all = [LIGHT, DARK, PHOTO, PHOTO, DARK, LIGHT];
    for (name, size) in sizes {
        for what in ["photo", "zoomed", "menu", "info", "broken", "empty"] {
            if what != "photo" && !["small", "normal"].contains(&name) { continue; }
            for light in [false, true] {
                if what != "photo" && light { continue; }
                for arabic in [false, true] {
                    let mut app = viewer::Viewer::default();
                    if what != "empty" {
                        let data = if what == "broken" { b"not a picture".to_vec() } else { PHOTO.to_vec() };
                        app.given(Given::Document(Document { name: "tassili.jpg".into(), data: Some(data), read_only: true, index: 2, count: 6 }));
                    }
                    // As `run` does: draw, then work, until there is no more.
                    loop {
                        render(&mut app, size, light, arabic, &[]);
                        for (i, d) in all.iter().enumerate() { app.given(Given::Peek(i as u32, Some(d.to_vec()))); }
                        if !app.work() { break; }
                    }
                    let steps: Vec<Step> = match what {
                        "zoomed" => vec![Step::Wheel(size.0 / 3, 100, -9), Step::Hover(size.0 / 3, 120)],
                        "menu" => vec![Step::Right(size.0 / 2, 100), Step::Hover(size.0 / 2 + 40, 170)],
                        "info" => vec![Step::Key(Key::Char('i'))],
                        _ => vec![],
                    };
                    let px = render(&mut app, size, light, arabic, &steps);
                    let raw: Vec<u8> = px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
                    let f = format!("{out}/{name}-{what}-{}-{}.{}x{}.rgb", if light { "light" } else { "dark" }, if arabic { "ar" } else { "en" }, size.0, size.1);
                    std::fs::write(f, raw).unwrap();
                }
            }
        }
    }
}
