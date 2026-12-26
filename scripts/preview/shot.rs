// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

// The screenshot tool over a picture of a screen. ROOT is replaced.
extern crate alloc;
#[path = "ROOT/userspace/desktop/src/shot_view.rs"]
#[allow(dead_code)]
mod shot_view;
use gui::{Canvas, Rect, look};
use shot_view::*;

fn main() {
    let out = std::env::args().nth(1).unwrap();
    for (name, w, h) in [("small", 640, 480), ("normal", 1280, 800), ("hp", 1920, 1080)] {
        for light in [false, true] {
            let pic: &[u8] = if light { include_bytes!("ROOT/docs/design/basic-apps/wall-light.jpg") } else { include_bytes!("ROOT/docs/design/basic-apps/wall-dark.jpg") };
            let p = sefar_picture::decode(pic, 1 << 26).unwrap();
            let p = sefar_picture::scale::Pixels { w: p.w as i32, h: p.h as i32, px: p.px };
            for arabic in [false, true] {
                for what in ["area", "screen", "window", "none", "card"] {
                    let mut c = Canvas::new(w, h).unwrap();
                    c.px.copy_from_slice(&sefar_picture::scale::cover(&p, w, h, 0));
                    let look = Look { piece: |c, r, radius, piece, _| c.round_rect(r, radius, if matches!(piece, Piece::Take | Piece::On) { 0x3b82f6 } else { 0x808890 }, 255), palette: if light { &look::LIGHT } else { &look::DARK }, accent: 0x3b82f6, edge: if light { 0x0f172a } else { 0xffffff }, arabic };
                    let mut v = View::new(w, h);
                    v.mode = match what { "screen" => Mode::Screen, "window" | "none" => Mode::Window, _ => Mode::Area };
                    if what == "window" { v.window = Some(Rect::new(w / 5, 60, w / 2, h / 2)); v.delay = 1; v.pointer = true; }
                    if what == "card" {
                        let small = sefar_picture::scale::cover(&p, SMALL.0, SMALL.1, 0);
                        draw_card(&mut c, &small, if arabic { "حُفظت في الصور" } else { "Saved in Pictures" }, &look, Some(CardPart::Open));
                    } else {
                        draw(&mut c, &v, &look, Some(Part::Close));
                    }
                    let raw: Vec<u8> = c.px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
                    std::fs::write(format!("{out}/{name}-{what}-{}-{}.{w}x{h}.rgb", if light { "light" } else { "dark" }, if arabic { "ar" } else { "en" }), raw).unwrap();
                }
            }
        }
    }
}
