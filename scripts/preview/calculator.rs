// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

// The pictures of the calculator: every approved size, both themes, both
// languages. APP is replaced by the app's folder.
extern crate alloc;
#[path = "APP/src/calc.rs"]
mod calc;
#[path = "APP/src/decimal.rs"]
mod decimal;
#[path = "APP/src/layout.rs"]
mod layout;
use sefar_sdk::{Key, preview::{Step, render}};

fn main() {
    let out = std::env::args().nth(1).unwrap();
    // The insides of the frames in docs/design/basic-apps/index.html.
    let sizes = [("small", (298, 353)), ("normal", calc::OPENS), ("half", (626, 621)), ("full", (1280, 760)), ("hp", (1920, 1040))];
    let keys = |s: &str| s.chars().map(|c| Step::Key(if c == '=' { Key::Enter } else { Key::Char(c) })).collect::<Vec<_>>();
    let texts = [("sum", "4500-725=0.1+0.2=86.4/3=1250*12=/8="), ("long", "-9999999999999999*0.123456789012="), ("error", "5/0="), ("empty", "")];
    for (name, size) in sizes {
        for (text, typed) in texts {
            if text != "sum" && !["small", "full"].contains(&name) { continue; }
            for light in [false, true] {
                if text != "sum" && light { continue; }
                for arabic in [false, true] {
                    let mut steps = keys(typed);
                    if text == "sum" { steps.push(Step::Hover(size.0 - 60, 90)); }
                    let px = render(&mut calc::Calc::default(), size, light, arabic, &steps);
                    let raw: Vec<u8> = px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
                    let f = format!("{out}/{name}-{text}-{}-{}.{}x{}.rgb", if light { "light" } else { "dark" }, if arabic { "ar" } else { "en" }, size.0, size.1);
                    std::fs::write(f, raw).unwrap();
                }
            }
        }
    }
}
