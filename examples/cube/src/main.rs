// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! A cube that turns: the first program on sefar-3d. The graphics card
//! draws it where its driver does that for programs, and the processor
//! everywhere else (docs/gpu-3d-plan.md). Its sides show a picture; a click
//! puts it as a mirror among panes of glass, the next one gives it sides
//! that are worked out anew for every pixel, and then plain colors.
//! Dragging turns it by hand. At the start it prints a number for one fixed
//! picture, and then how long pictures take, for scripts/test-cube.py.
#![no_std]
#![no_main]

extern crate alloc;

mod room;
mod scene;

use alloc::{format, vec::Vec};
use core::f32::consts::TAU;
use sefar_3d::{
    Far, Reference, Target, cube_programs, dream_programs, picture_programs, room_programs, wire,
};
use sefar_sdk::libsefar::{self as os, gpu::app, println};
use sefar_sdk::{Button, Event, Rect, Style, Theme, Window, manifest, rgb};

const SIZE: (i32, i32) = (420, 440);
/// Under the picture, for one line of text.
const LINE: i32 = 32;
/// Which of the four is the room: after the first click.
const ROOM: usize = 1;
/// After so long the room is again as it was.
const AGAIN: f32 = TAU * 20.0;

os::entry!(main);
fn main(args: &[&str]) -> i32 {
    match run(args.get(1) == Some(&"check")) {
        Ok(()) => 0,
        Err(e) => {
            println!("cube: {}", e);
            1
        }
    }
}

/// Microseconds. The clock may be set while this runs: differences are
/// taken with `wrapping_sub` and limited.
fn now() -> u64 {
    let (seconds, micros, _) = os::clock();
    (seconds as u64)
        .wrapping_mul(1_000_000)
        .wrapping_add(micros.into())
}

fn run(only_check: bool) -> Result<(), alloc::string::String> {
    if only_check {
        // For scripts/test-cube.py: every part of the reference.
        for (name, sum) in sefar_3d::check()? {
            println!("cube: part {} {:08x}", name, sum);
        }
        println!("cube: parts done");
        return Ok(());
    }
    let [vertex, pixel] = cube_programs();
    let scene = scene::Scene::new(&vertex, &pixel)?;
    println!("cube: check {:08x}", scene.check(&mut Reference)?);
    let mut scenes = Vec::new();
    for [vertex, pixel] in [picture_programs(), dream_programs(), cube_programs()] {
        scenes.push(scene::Scene::new(&vertex, &pixel)?);
    }
    let room = room::Room::new(&room_programs(), room::ALL)?;
    let kinds = scenes.len() + 1;
    let (mut shown, mut time) = (0, 0.0f32);
    // Without a driver for it every picture is the processor's.
    let picture = wire::texture_room(scene::PICTURE, scene::PICTURE).max(room::room());
    let mut card = app::open(wire::room(1920, 1080) + picture);
    let mut nothing = [];
    let mut by = match &mut card {
        Ok((memory, run)) => Far::new(memory, |_, words| {
            run(words).map_err(|e| {
                if app::refused(e) {
                    wire::Fail::Refused
                } else {
                    wire::Fail::Gone
                }
            })
        }),
        Err(e) => {
            println!("cube: no card: {}", e);
            Far::new(&mut nothing, |_, _| Err(wire::Fail::Gone))
        }
    }
    .forget_depths()
    .together();

    let m = manifest::parse(include_str!("../sefar.toml")).map_err(|e| format!("{}", e))?;
    let theme = Theme::desktop();
    let title = if theme.arabic { m.name_ar } else { m.name };
    let mut win = Window::open(title, m.id, SIZE.0, SIZE.1).map_err(|e| format!("{}", e))?;
    let (mut across, mut down) = (0.6f32, 0.45f32);
    // Where the button went down, and where the mouse was last.
    let mut held: Option<[(i32, i32); 2]> = None;
    let hint = if theme.arabic {
        "انقر للمشهد التالي"
    } else {
        "Click for the next one"
    };
    let mut depth: Vec<f32> = Vec::new();
    let (mut pictures, mut spent, mut each) = (0u64, 0u64, 0u64);
    // How long the last picture took. The first ones are to be quick.
    let mut took = 25_000;
    let mut size = 0;
    let mut last = now();
    loop {
        while let Some(e) = win.next_event() {
            match e {
                Event::Close => return Ok(()),
                Event::Press {
                    x,
                    y,
                    button: Button::Left,
                } => held = Some([(x, y); 2]),
                Event::Release { x, y, .. } => {
                    let still = |from: (i32, i32)| (x - from.0).abs().max((y - from.1).abs()) < 4;
                    if held.take().is_some_and(|h| still(h[0])) {
                        shown = (shown + 1) % kinds;
                        (pictures, spent, each, took) = (0, 0, 0, 25_000);
                        scenes.iter_mut().for_each(|s| s.steps = 8);
                        println!("cube: sides {} of {}", shown + 1, kinds);
                    }
                }
                Event::Leave => held = None,
                Event::Motion { x, y } => {
                    if let Some([first, (from_x, from_y)]) = held {
                        across += (x - from_x) as f32 * 0.01;
                        down = (down + (y - from_y) as f32 * 0.01).clamp(-1.5, 1.5);
                        held = Some([first, (x, y)]);
                    }
                }
                _ => {}
            }
        }
        if let Some(e) = win.failed() {
            return Err(format!("{}", e));
        }
        let start = now();
        // Half a radian a second, however fast pictures come.
        let turn = start.wrapping_sub(last).min(200_000) as f32 * 5e-7;
        let around = |v: f32| if v > TAU { v - TAU } else { v };
        if held.is_none() {
            across = around(across + turn);
        }
        time += turn * 2.0;
        if time > AGAIN {
            time -= AGAIN;
        }
        let scene = &mut scenes[shown - usize::from(shown > ROOM)];
        scene.dream = around(scene.dream + turn * 0.4);
        // As exact as there is time for: a slow computer, or a large window,
        // gets fewer steps. The card is everybody's: a third of a picture's
        // time, not all of it.
        scene.steps = match took {
            0..5_000 => (scene.steps + 8).min(96),
            5_000..9_000 => scene.steps,
            _ => (scene.steps - 8).max(8),
        };
        last = start;
        let mut result = Ok(());
        let before = by.drew;
        let (corners, at_once) = (by.whole, by.at_once);
        // Not all that a scene has need be what the card's driver knows.
        let whose = |drew: [u64; 2], [card, processor, both]: [&'static str; 3]| match [0, 1]
            .map(|n| drew[n] > before[n])
        {
            [true, false] => card,
            [true, true] => both,
            _ => processor,
        };
        win.draw(|c| {
            let (w, h) = (c.w, (c.h - LINE).max(1));
            if w * h > size {
                scene.steps = 8;
            }
            size = w * h;
            depth.resize((w * h) as usize, 1.0);
            let mut to = Target {
                width: w as u32,
                height: h as u32,
                pitch: w as u32,
                color: &mut c.px[..(w * h) as usize],
                depth: Some(&mut depth[..(w * h) as usize]),
                stencil: None,
            };
            let ground = rgb(16, 24, 32) | 0xff00_0000;
            result = match shown {
                ROOM => room.draw(&mut by, &mut to, (across, down), time),
                _ => (scene.draw(&mut by, &mut to, (across, down), ground)).map(|_| ()),
            };
            c.fill(Rect::new(0, h, w, LINE), rgb(10, 15, 21));
            let who = whose(by.drew, ["GPU", "CPU", "GPU + CPU"]);
            // The card worked out where the corners are, too, of every draw.
            let all = by.whole - corners == by.drew[0] - before[0];
            let who = match (all && who == "GPU", by.at_once > at_once) {
                (true, true) => "GPU, in one go",
                (true, false) => "GPU + corners",
                _ => who,
            };
            let text = if each == 0 {
                who.into()
            } else {
                format!("{} · {}.{} ms", who, each / 1000, each / 100 % 10)
            };
            c.label(Style::Body, 12, h + 6, &text, rgb(200, 210, 220));
            c.label_right(Style::Body, w - 32, h + 6, hint, rgb(140, 152, 166));
        })
        .map_err(|e| format!("{}", e))?;
        result?;
        took = now().wrapping_sub(start).min(1_000_000);
        spent += took;
        pictures += 1;
        if pictures == 5 || pictures == 50 {
            each = spent / pictures;
        }
        if pictures == 50 {
            let who = whose(by.drew, ["card", "processor", "card and the processor"]);
            println!(
                "cube: {} pictures, {} us each, by the {}; corners of {} draws by the card, {} pictures of several in one order",
                pictures, each, who, by.whole, by.at_once
            );
            (pictures, spent) = (0, 0);
        }
        // The next once the desktop has taken this one, at most 60 a second.
        win.wait_ready(1000);
        let used = now().wrapping_sub(start) / 1000;
        win.wait(16u64.saturating_sub(used).max(1));
    }
}
