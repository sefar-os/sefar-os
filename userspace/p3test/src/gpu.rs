// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Programs that draw with the card, against the kernel and a test driver
//! that draws on the CPU (`bochsdrv.rs`): what is refused, whose memory
//! counts, and what happens when a program or the driver ends in the middle.
use alloc::{boxed::Box, format, vec, vec::Vec};
use libsefar::{self as os, Errno, gpu::app, nr, println};
use sefar_3d::{
    Far, Reference, Renderer, Target, cube_programs, draw_crossing, dream_programs,
    picture_programs, room_programs, wire,
};

#[allow(dead_code)]
#[path = "../../../examples/cube/src/room.rs"]
mod room;
#[allow(dead_code)]
#[path = "../../../examples/cube/src/scene.rs"]
mod scene;

type Done = Result<(), &'static str>;
const PERM: i64 = 1;
const NO_MEMORY: i64 = 12;
const BUSY: i64 = 16;
const INVALID: i64 = 22;
const MIB: u64 = 1 << 20;

/// A command of drawing programs or of their driver, as it is.
fn raw(cmd: u64, a: u64, b: u64) -> i64 {
    -super::raw(nr::GPU, [2, cmd, 0, a, b, 0])
}
const RUN: u64 = 17;
const CLOSE: u64 = 18;

fn far<'a>(memory: &'a mut [u32], run: app::Run) -> Far<'a> {
    Far::new(memory, move |_, words| {
        run(words).map_err(|e| {
            if app::refused(e) {
                wire::Fail::Refused
            } else {
                wire::Fail::Gone
            }
        })
    })
    .forget_depths()
}

type Programs = [Vec<u32>; 2];
fn cube(by: &mut dyn Renderer, w: u32, h: u32) -> Result<Vec<u32>, &'static str> {
    any_cube(cube_programs(), by, w, h)
}
fn any_cube(
    [vertex, pixel]: Programs,
    by: &mut dyn Renderer,
    w: u32,
    h: u32,
) -> Result<Vec<u32>, &'static str> {
    let mut scene = scene::Scene::new(&vertex, &pixel)?;
    // Few steps: how the card rounds must not grow into another picture.
    (scene.dream, scene.steps) = (1.1, 6);
    let n = (w * h) as usize;
    let (mut color, mut depth) = (vec![0; n], vec![1.0; n]);
    let mut to = Target {
        width: w,
        height: h,
        pitch: w,
        color: &mut color,
        depth: Some(&mut depth),
        stencil: None,
    };
    scene.draw(by, &mut to, (0.6, 0.45), 0xff10_1820)?;
    Ok(color)
}

/// Drawn by the driver, and the picture is the reference's: the cube plain,
/// with pictures on its sides, and with sides that are worked out.
fn right(memory: &mut [u32], run: app::Run, w: u32, h: u32) -> Done {
    for programs in [cube_programs(), picture_programs(), dream_programs()] {
        let mut by = far(memory, run);
        let got = any_cube(programs.clone(), &mut by, w, h)?;
        if !by.by_card() {
            return Err("the driver did not draw");
        }
        if got != any_cube(programs, &mut Reference, w, h)? {
            return Err("another picture than the reference's");
        }
    }
    Ok(())
}

fn status() -> alloc::string::String {
    os::users::read_file("/proc/sefar-gpu").unwrap_or_default()
}
fn wait_for(text: &str) -> bool {
    (0..60).any(|_| {
        status().contains(text) || {
            os::sleep_ms(50);
            false
        }
    })
}
fn start(what: &str) -> Result<u64, &'static str> {
    let args = ["p3test", "gpu-child", what];
    os::spawn("/bin/p3test", &args, os::INHERIT, os::INHERIT).map_err(|_| "spawn")
}
fn end(pid: u64) {
    let _ = os::kill(pid);
    let _ = os::wait(pid);
}
/// `open`, once the driver is there.
fn open(bytes: u64) -> Result<(&'static mut [u32], app::Run), &'static str> {
    for _ in 0..100 {
        match app::open(bytes) {
            Ok(got) => return Ok(got),
            Err(Errno(19)) => os::sleep_ms(50),
            Err(_) => return Err("opening was refused"),
        }
    }
    Err("no driver draws for programs")
}

/// `intel-gen7` on a pretended card: no picture is the reference's to the
/// last bit, as on the real one.
pub fn card() -> Done {
    let drv = os::driver_start("/lib/drivers/bochs.sr", "").map_err(|_| "start the driver")?;
    let ready = (0..3000).any(|_| {
        os::sleep_ms(100);
        status().starts_with("engines worked")
    });
    let done = if ready {
        cards()
    } else {
        Err("the driver is not ready")
    };
    println!("gpu-card: {}", status().replace('\n', "; "));
    end(drv);
    done
}
/// Starts `beside` and leaves it to itself.
pub fn behind() -> Done {
    start("beside").map(|_| ())
}
/// Draws for a minute and a half beside the desktop, whose picture may begin
/// anew meanwhile.
fn beside() -> Done {
    let (memory, run) = open(MIB)?;
    let from = os::uptime_ms();
    for n in 1.. {
        near(memory, run, 64, 48)?;
        println!("gpu-beside: {} right", n);
        if os::uptime_ms() - from > 90_000 {
            break;
        }
        os::sleep_ms(1000);
    }
    println!("ok gpu-beside");
    Ok(())
}
/// Drawn by the card, and nearly the reference's picture.
fn near(memory: &mut [u32], run: app::Run, w: u32, h: u32) -> Done {
    for programs in [cube_programs(), picture_programs(), dream_programs()] {
        nearly(programs, memory, run, w, h)?;
    }
    Ok(())
}
fn nearly(programs: Programs, memory: &mut [u32], run: app::Run, w: u32, h: u32) -> Done {
    let mut by = far(memory, run);
    let got = any_cube(programs.clone(), &mut by, w, h)?;
    if !by.by_card() {
        return Err("the card did not draw");
    }
    let want = any_cube(programs, &mut Reference, w, h)?;
    let far =
        |a: u32, b: u32| (0..4).any(|n| (a >> (n * 8) & 255).abs_diff(b >> (n * 8) & 255) > 2);
    let wrong = got.iter().zip(&want).filter(|(a, b)| far(**a, **b)).count();
    let drawn = want.iter().filter(|&&v| v != 0xff10_1820).count();
    if wrong * 50 > drawn {
        return Err("another picture");
    }
    Ok(())
}
fn cards() -> Done {
    for round in 0..3 {
        // The third time in another program's place.
        let held = if round == 2 {
            Some(start("slow")?)
        } else {
            None
        };
        os::sleep_ms(300);
        let (memory, run) = open((1 + round) * MIB)?;
        for (w, h) in [(64, 48), (120, 90), (101, 77), (33, 130)] {
            near(memory, run, w, h)?;
            println!("gpu-card: {w}x{h}: right");
        }
        if raw(CLOSE, 0, 0) != 0 {
            return Err("close");
        }
        held.into_iter().for_each(end);
    }
    bad_beside_good()?;
    println!("ok gpu-card");
    Ok(())
}

/// The same for many draws in one picture: levels, cube textures, colors
/// that mix, and a view of its own in a corner.
fn room_right(memory: &mut [u32], run: app::Run) -> Done {
    let (size, small) = ((300, 180), (100, 60));
    let room = room::Room::new(&room_programs(), room::ALL)?;
    let draw = |by: &mut dyn Renderer, (w, h): (u32, u32)| -> Result<Vec<u32>, &'static str> {
        let n = (w * h) as usize;
        let (mut color, mut depth) = (vec![0xff10_1820; n], vec![1.0; n]);
        let mut to = Target {
            width: w,
            height: h,
            pitch: w,
            color: &mut color,
            depth: Some(&mut depth),
            stencil: None,
        };
        room.draw(by, &mut to, (0.6, 0.45), 1.1)?;
        Ok(color)
    };
    let want = draw(&mut Reference, size)?;
    let mut by = far(memory, run);
    let got = draw(&mut by, size)?;
    if by.drew[1] != 0 || by.drew[0] < 10 || by.at_once != 0 {
        return Err("the driver did not draw all of the room");
    }
    if got != want {
        return Err("another room than the reference's");
    }
    let draws = by.drew[0];
    drop(by);
    // As one order, or one by one if that takes this driver too long.
    for size in [size, small] {
        let mut by = far(memory, run).together();
        if draw(&mut by, size)? != draw(&mut Reference, size)? || by.drew[1] != 0 {
            return Err("another room if one order is asked for");
        }
        println!(
            "gpu: the room of {}x{}: {} orders of several draws, {} draws",
            size.0, size.1, by.at_once, by.drew[0]
        );
    }
    // This takes no driver long; and its depths have to stay.
    let mut by = far(memory, run).together();
    if draw_crossing(&mut by, small)? != draw_crossing(&mut Reference, small)? {
        return Err("other depths than the reference's");
    }
    if (by.at_once, by.drew) != (1, [5, 0]) {
        return Err("the driver did not take several draws in one order");
    }
    println!("ok gpu: several draws in one order");
    println!(
        "ok gpu: levels, cube textures, mixing and parts of a picture ({} draws)",
        draws
    );
    Ok(())
}

/// Programs that loop for ever, one after the other, beside one that draws.
fn bad_beside_good() -> Done {
    let (memory, run) = open(MIB)?;
    for n in 0..4 {
        near(memory, run, 64, 48)?;
        if os::wait(start("endless")?) != Ok(0) {
            return Err("a loop without an end");
        }
        near(memory, run, 101, 77)?;
        println!("gpu-card: endless program {n} stopped, the other draws on");
    }
    Ok(())
}
/// It is stopped, loses the card, and does not get it back.
fn endless() -> Done {
    let (memory, run) = open(MIB)?;
    let mut by = far(memory, run);
    cube(&mut by, 64, 48)?;
    if !by.by_card() {
        return Err("the card did not draw");
    }
    if sefar_3d::draw_endless(&mut by).is_ok() || by.by_card() {
        return Err("it ended");
    }
    drop(by);
    let mut by = far(memory, run);
    cube(&mut by, 64, 48)?;
    match by.by_card() {
        true => Err("it draws again"),
        false => Ok(()),
    }
}

/// Three programs send small orders as fast as they can for `seconds`,
/// while whoever else uses the driver goes on: nothing may get stuck, and
/// memory must not grow. The numbers are for the person who runs this.
pub fn long(seconds: u64) -> Done {
    let (_, _) = open(4096)?; // a driver is there
    raw(CLOSE, 0, 0);
    let others = [start("busy")?, start("busy")?];
    let (memory, run) = open(MIB)?;
    let (end_at, mut n) = (os::clock().0 + seconds as i64, 0u64);
    let mut said = 0;
    let mut done = Ok(());
    while os::clock().0 < end_at && done.is_ok() {
        let mut by = far(memory, run);
        done = cube(&mut by, 16, 12).map(|_| ());
        if !by.by_card() {
            done = Err("the driver did not draw");
        }
        n += 1;
        let left = (end_at - os::clock().0) / 15;
        if left != said {
            said = left;
            let used = os::users::read_file("/proc/sefar-mem").unwrap_or_default();
            let used = used.lines().next().unwrap_or_default();
            println!(
                "gpu-long: {} orders of mine; {}; {}",
                n,
                status().replace('\n', "; "),
                used
            );
        }
    }
    others.into_iter().for_each(end);
    done?;
    println!("ok gpu-long: {} orders", n);
    Ok(())
}

pub fn all() -> Done {
    if app::open(MIB).is_ok() {
        return Err("opened without a driver");
    }
    let drv = os::driver_start("/lib/drivers/bochs.sr", "").map_err(|_| "start the driver")?;
    let done = with(drv);
    end(drv);
    done?;
    // The next driver serves the same program, once it opens again.
    let drv = os::driver_start("/lib/drivers/bochs.sr", "").map_err(|_| "start it again")?;
    let done = open(MIB).and_then(|(memory, run)| right(memory, run, 200, 100));
    end(drv);
    done?;
    println!("ok gpu: a new driver draws for the same program");
    Ok(())
}

fn with(drv: u64) -> Done {
    for _ in 0..100 {
        match raw(RUN, 1, 0) {
            // Until it is there nothing is known; then it is not open.
            19 if status().starts_with("engines worked") => break,
            19 => os::sleep_ms(50),
            _ => return Err("an order without memory"),
        }
    }
    let odd = [0, 4095, 6000, 128 * MIB + 4096, u64::MAX - 4095];
    if odd.iter().any(|&b| app::open(b) != Err(Errno(INVALID))) {
        return Err("memory of a bad size");
    }
    let (memory, run) = open(3 * MIB)?;
    if !matches!(app::open(MIB), Err(Errno(BUSY))) {
        return Err("opened twice");
    }
    if [(19, 1), (19, 0), (20, 1), (21, 5), (22, 0)]
        .iter()
        .any(|&(c, a)| raw(c, a, 0) != PERM)
    {
        return Err("a program did what only the driver may");
    }
    for words in [0, 1, 11, 5000, 3 * MIB, u64::MAX / 4, u64::MAX] {
        if raw(RUN, words, 0) != INVALID {
            return Err("an order of nonsense");
        }
    }
    println!("ok gpu: refused what does not add up");

    for (w, h) in [(240, 240), (417, 311), (1, 1), (64, 200)] {
        right(memory, run, w, h)?;
    }
    room_right(memory, run)?;
    // On pictures that stay in the program's memory.
    let mut near = sefar_3d::shared::Near {
        memory: &mut *memory,
        run: Box::new(|_, words| run(words).map_err(|_| "an order for shared pictures")),
        rgba: true,
        turned: false,
        tiled: false,
        why: Default::default(),
    };
    let same = cube(&mut near, 200, 100)? == cube(&mut Reference, 200, 100)?;
    drop(near);
    if !same {
        return Err("another shared picture than the reference's");
    }
    // A picture that would end outside, and one inside the words: in an
    // order of the first version, whose places are known here.
    cube(&mut far(memory, run).finished_corners(), 200, 100)?;
    let words = 12 + memory[3] as usize + memory[5] as usize;
    let good = memory[11];
    for page in [0, 3 * 256, 3 * 256 - 1, u32::MAX, 1 << 22] {
        memory[11] = page;
        if run(words) != Err(Errno(INVALID)) {
            return Err("a picture outside its place");
        }
    }
    memory[11] = good;
    run(words).map_err(|_| "the good order")?;
    // A texture outside its place, or in the picture.
    let mut first = far(memory, run).finished_corners();
    any_cube(picture_programs(), &mut first, 200, 100)?;
    drop(first);
    let words = 16 + memory[3] as usize + memory[5] as usize;
    let good = memory[13];
    for page in [0, memory[11], 3 * 256 - 1, u32::MAX, 1 << 22] {
        memory[13] = page;
        if run(words) != Err(Errno(INVALID)) {
            return Err("a texture outside its place");
        }
    }
    memory[13] = good;
    run(words).map_err(|_| "the good order with a texture")?;
    println!("ok gpu: the driver draws what the reference draws");

    if os::wait(start("sandboxed")?) != Ok(0) {
        return Err("an isolated program reached the card");
    }
    if os::wait(start("drawer")?) != Ok(0) {
        return Err("an isolated program started for the card");
    }
    // Memory and places are counted, and come back.
    let big = start("hold 128")?;
    let counted = wait_for("open 2 ") && os::wait(start("hold 128")?) == Ok(NO_MEMORY);
    end(big);
    if !counted || !wait_for("open 1 ") {
        return Err("more memory than all may have");
    }
    let mut held = Vec::new();
    for n in 2..=4 {
        held.push(start("hold 1")?);
        if !wait_for(&format!("open {n} ")) {
            return Err("four programs do not fit");
        }
    }
    let fifth = os::wait(start("hold 1")?);
    held.into_iter().for_each(end);
    if fifth != Ok(BUSY) || !wait_for("open 1 ") {
        return Err("a fifth program");
    }
    println!("ok gpu: memory and places are limited, and come back");

    // A program ends while the driver has its order, and after one.
    for round in 0..3 {
        let slow = start("slow")?;
        if !wait_for("open 2 ") {
            return Err("the slow program did not open");
        }
        os::sleep_ms(150 + round * 100);
        end(slow);
        right(memory, run, 100, 100)?;
        if !wait_for("open 1 ") {
            return Err("a killed program's memory stays");
        }
    }
    let after = start("hold 128")?;
    let back = wait_for("open 2 ");
    end(after);
    if !back {
        return Err("its memory still counts");
    }
    println!("ok gpu: a program killed in the middle leaves nothing");

    // The driver never answers: it is stopped, the program goes on.
    let mut by = far(memory, run);
    let from = os::uptime_ms();
    let got = cube(&mut by, 13, 13)?;
    let ms = os::uptime_ms() - from;
    if by.by_card() || got != cube(&mut Reference, 13, 13)? || !(900..4000).contains(&ms) {
        return Err("a silent driver");
    }
    drop(by);
    let _ = os::wait(drv);
    if status().starts_with("engines") || raw(RUN, 1, 0) != 19 || raw(CLOSE, 0, 0) != 0 {
        return Err("after the driver's end");
    }
    println!(
        "ok gpu: a driver silent for {} ms was stopped, the CPU drew",
        ms
    );
    Ok(())
}

pub fn child(what: &str) -> i32 {
    let done = match what.split_once(' ') {
        Some(("hold", mib)) => app::open(mib.parse().unwrap_or(1) * MIB).map(|_| ()),
        _ if what == "sandboxed" => {
            let to = [(1, 1), (2, 2)];
            let args = ["p3test", "gpu-child", "isolated"];
            let pid = os::isolated::spawn_isolated("/bin/p3test", &args, &to);
            return pid.and_then(os::wait).unwrap_or(99) as i32;
        }
        // One started for the card has the card, and nothing else.
        _ if what == "drawer" => {
            let to = [(1, 1), (2, 2)];
            let args = ["p3test", "gpu-child", "drawing"];
            let both = os::isolated::spawn_for_card("/bin/p3test", &args, &[(1, 1 << 31)]);
            let pid = os::isolated::spawn_for_card("/bin/p3test", &args, &to);
            let done = pid.and_then(os::wait).unwrap_or(99) as i32;
            return done + i32::from(both.is_ok());
        }
        _ if what == "drawing" => {
            let drawn = open(MIB).map_err(|_| Errno(1)).and_then(|(memory, run)| {
                let mut by = far(memory, run);
                let got = cube(&mut by, 15, 15).map_err(|_| Errno(2))?;
                let want = cube(&mut Reference, 15, 15).map_err(|_| Errno(3))?;
                Ok(by.by_card() && got == want)
            });
            let reads = ["/etc/hosts", "/disk/system.cfg"]
                .iter()
                .any(|f| os::open(f, 0).is_ok());
            let starts = os::isolated::spawn_isolated("/bin/p3test", &["p3test"], &[]).is_ok();
            return i32::from(drawn != Ok(true)) + 2 * i32::from(reads) + 4 * i32::from(starts);
        }
        _ if what == "isolated" => {
            let refused = matches!(app::open(MIB), Err(Errno(PERM)));
            return i32::from(!refused);
        }
        _ if what == "endless" => {
            let done = endless();
            if let Err(why) = done {
                println!("gpu-endless: {}", why);
            }
            return i32::from(done.is_err());
        }
        _ if what == "beside" => beside().map_err(|why| {
            println!("gpu-beside: {}", why);
            Errno(1)
        }),
        _ if what == "busy" => open(MIB).map_err(|_| Errno(1)).map(|(memory, run)| {
            loop {
                let _ = cube(&mut far(memory, run), 12, 16);
            }
        }),
        // Large: two left behind would leave no room for `hold 16`.
        _ => app::open(14 * MIB).map(|(memory, run)| {
            loop {
                let _ = cube(&mut far(memory, run), 14, 14);
            }
        }),
    };
    match done {
        Ok(()) => loop {
            os::sleep_ms(1000);
        },
        Err(e) => e.0 as i32,
    }
}
