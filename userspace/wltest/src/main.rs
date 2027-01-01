// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Wayland self-test (run by the kernel tests): the desktop's Wayland
//! server, here on its own, with Debian's programs as clients, unchanged
//! (libwayland-client 1.21). Prints "wltest: all ok", or the failed check.
//!
//! 1. `wayland-info` lists the server's globals.
//! 2. `wev` opens a window and draws it in shared memory (`/dev/shm`);
//!    closing the window ends it.
#![no_std]
#![no_main]

extern crate alloc;

// The compositor gives its window memory back through this module.
#[allow(dead_code)]
#[path = "../../desktop/src/blt.rs"]
mod blt;
#[allow(dead_code)] // the desktop uses all of it
#[path = "../../desktop/src/wayland.rs"]
mod wayland;
// The desktop's settings file (light or dark, accent), as SDK programs see it.
#[allow(dead_code)]
#[path = "../../gui/src/look.rs"]
mod look;

use alloc::string::String;
use alloc::vec::Vec;
use libsefar::{self as os, entry};
use wayland::{Change, Server};

entry!(main);

/// Run the server until `pid` exits or `ms` pass; `stop` is told about
/// every change and may close the window. Returns (exit code, output).
fn serve(
    srv: &mut Server,
    path: &str,
    args: &[&str],
    ms: u64,
    stop: &mut dyn FnMut(&mut Server, &Change),
) -> (Option<i64>, String) {
    let (r, w) = os::pipe().unwrap();
    let pid = match os::spawn(path, args, os::INHERIT, w) {
        Ok(p) => p,
        Err(e) => {
            os::println!("wltest: cannot start {}: {}", path, e);
            return (None, String::new());
        }
    };
    let _ = os::close(w);
    let mut out = Vec::new();
    let start = os::sysinfo().uptime_ms;
    let mut buf = [0u8; 4096];
    let code = loop {
        for ch in srv.poll() {
            stop(srv, &ch);
        }
        while os::fd_ready(r) {
            match os::read(r, &mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => out.extend_from_slice(&buf[..n]),
            }
        }
        if let Ok(Some(c)) = os::try_wait(pid) {
            // The client can exit between poll() and wait. Process the
            // final protocol messages and EOF before checking Change::Gone.
            for ch in srv.poll() {
                stop(srv, &ch);
            }
            break Some(c);
        }
        if os::sysinfo().uptime_ms > start + ms {
            let _ = os::kill(pid);
            let _ = os::try_wait(pid);
            break None;
        }
        os::sleep_ms(5);
    };
    while let Ok(n) = os::read(r, &mut buf) {
        if n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n]);
    }
    let _ = os::close(r);
    (code, String::from_utf8_lossy(&out).into_owned())
}

fn colours(px: &[u32]) -> usize {
    let mut v: Vec<u32> = px.iter().step_by(97).copied().collect();
    v.sort_unstable();
    v.dedup();
    v.len()
}

/// `wltest run PATH ARGV0 ARGS...`: serve one program for up to two
/// minutes. Once its window shows a drawn picture, right-click at points
/// across it until a menu (popup) opens, check the menu, close it with a
/// click outside, then close the window. Prints what it saw.
fn run(srv: &mut Server, args: &[&str]) -> i32 {
    let (r, w) = os::pipe().unwrap();
    let pid = match os::spawn(args[0], &args[1..], os::INHERIT, w) {
        Ok(p) => p,
        Err(e) => {
            os::println!("wltest: cannot start {}: {}", args[0], e);
            return 1;
        }
    };
    let _ = os::close(w);
    let now = || os::sysinfo().uptime_ms;
    let start = now();
    let mut win: Option<wayland::Key> = None;
    let mut drawn_at = 0u64;
    let mut seen = 0usize;
    let mut tries = 0usize;
    let mut next = 0u64;
    let mut menu: Option<(i32, i32, i32, i32, usize)> = None;
    let mut menu_closed = false;
    let mut closing = false;
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    let mut t = 10u32;
    let code = loop {
        for ch in srv.poll() {
            if let Change::New(k) | Change::Update(k) | Change::Pixels(k, ..) = ch
                && let Some(v) = srv.window(k)
            {
                let c = colours(v.px);
                if c != seen {
                    // Who draws the frame: what the program asked through
                    // a decoration protocol, and what it did. A program
                    // drawing its own frame leaves room for its shadow: its
                    // visible part is smaller than its picture.
                    let asked = match v.deco_asked {
                        0 => "nothing",
                        1 => "program",
                        _ => "desktop",
                    };
                    let drew = if (v.geo.2, v.geo.3) == (v.w, v.h) {
                        "desktop"
                    } else {
                        "program"
                    };
                    os::println!(
                        "wltest: window {}x{} \"{}\", {} colour(s), visible {}x{}, frame asked: {}, drawn by: {}",
                        v.w,
                        v.h,
                        v.title,
                        c,
                        v.geo.2,
                        v.geo.3,
                        asked,
                        drew
                    );
                    seen = c;
                }
                if c >= 4 && win.is_none() {
                    win = Some(k);
                    drawn_at = now();
                }
            }
        }
        let tm = now();
        t += 1;
        if let Some(k) = win
            && !closing
            && tm >= next
            && tm > drawn_at + 2000
        {
            next = tm + 2500;
            let pops = srv.popups(k);
            if let Some((x, y, v)) = pops.first() {
                if menu.is_none() {
                    menu = Some((*x, *y, v.geo.2, v.geo.3, colours(v.px)));
                    os::println!(
                        "wltest: menu at {},{} size {}x{}, {} colour(s), after {} right-click(s)",
                        x,
                        y,
                        v.geo.2,
                        v.geo.3,
                        colours(v.px),
                        tries
                    );
                    // The mouse goes over the menu, then a click far
                    // outside it closes the menu.
                    let (mx, my) = (*x + 10, *y + 10);
                    srv.pointer_motion(Some((k, mx, my)), t);
                } else {
                    srv.pointer_motion(Some((k, 2, 2)), t);
                    srv.pointer_button(0x110, true, t);
                    srv.pointer_button(0x110, false, t + 1);
                }
            } else if menu.is_some() {
                menu_closed = true;
                closing = true;
                srv.close(k);
            } else if tries < 30 {
                let (gw, gh) = srv
                    .window(k)
                    .map(|v| (v.geo.2, v.geo.3))
                    .unwrap_or((400, 300));
                // A grid over the window, header bar left out.
                let (cx, cy) = (tries % 8, tries / 8);
                let x = gw * (2 * cx as i32 + 1) / 16;
                let y = 60 + (gh - 60) * (2 * cy as i32 + 1) / 10;
                srv.pointer_motion(Some((k, x, y)), t);
                srv.pointer_button(0x111, true, t);
                srv.pointer_button(0x111, false, t + 1);
                tries += 1;
            } else {
                closing = true;
                srv.close(k);
            }
        }
        while os::fd_ready(r) {
            match os::read(r, &mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => out.extend_from_slice(&buf[..n]),
            }
        }
        if let Ok(Some(c)) = os::try_wait(pid) {
            break Some(c);
        }
        if tm > start + 240_000 {
            let _ = os::kill(pid);
            let _ = os::try_wait(pid);
            break None;
        }
        os::sleep_ms(5);
    };
    let _ = os::close(r);
    os::print!("{}", String::from_utf8_lossy(&out));
    let ok = win.is_some() && menu.is_some_and(|m| m.2 > 20 && m.3 > 20 && m.4 >= 3) && menu_closed;
    os::println!(
        "wltest: exit {:?}, drawn {}, menu {}, menu closed {}",
        code,
        win.is_some(),
        menu.is_some(),
        menu_closed
    );
    if ok { 0 } else { 9 }
}

/// `wltest show RRGGBB SECONDS PATH ARGV0 ARGS...`: serve one program
/// until its window shows a pixel of colour RRGGBB (a page drawn), then
/// close it. Prints the window's sizes and the program's output.
fn show(srv: &mut Server, args: &[&str]) -> i32 {
    let want = u32::from_str_radix(args[0], 16).unwrap_or(0);
    let secs: u64 = args[1].parse().unwrap_or(300);
    let mut found = false;
    let mut seen = 0usize;
    let (code, out) = serve(srv, args[2], &args[3..], secs * 1000, &mut |s, ch| {
        let k = match ch {
            Change::New(k) | Change::Update(k) | Change::Pixels(k, ..) => *k,
            _ => return,
        };
        if let Some(v) = s.window(k) {
            let c = colours(v.px);
            if c != seen {
                os::println!(
                    "wltest: window {}x{} \"{}\", {} colour(s)",
                    v.w,
                    v.h,
                    v.title,
                    c
                );
                seen = c;
            }
            if !found && v.px.iter().filter(|&&p| p & 0xFF_FFFF == want).count() > 1000 {
                found = true;
                os::println!("wltest: colour {:06x} drawn in \"{}\"", want, v.title);
                s.close(k);
            }
        }
    });
    os::print!("{}", out);
    os::println!("wltest: exit {:?}, found {}", code, found);
    if found { 0 } else { 9 }
}

/// `wltest sdk PATH`: a program built with the SDK (sdkdemo). Its window
/// shows with its own picture; a click on its button and the keys "hI!",
/// Enter reach it; closing the window ends it, with exit code 0.
fn sdk(srv: &mut Server, path: &str) -> i32 {
    let mut shown: Option<(i32, i32, String, usize)> = None;
    let mut gone = false;
    let (code, out) = serve(srv, path, &[path], 30_000, &mut |s, ch| match ch {
        Change::New(k) => {
            if let Some(v) = s.window(*k) {
                shown = Some((v.w, v.h, String::from(v.title), colours(v.px)));
            }
            // The middle of its button (sdkdemo's BUTTON: 20, 120, 140 x 44).
            s.pointer_motion(Some((*k, 90, 142)), 1);
            s.pointer_button(0x110, true, 2);
            s.pointer_button(0x110, false, 3);
            s.keyboard_focus(Some(*k));
            for (ch, code) in [
                ('h' as u32, 0),
                ('I' as u32, 0),
                ('!' as u32, 0),
                (0, os::key::ENTER),
            ] {
                s.key(ch, code, 1, 4);
            }
            s.close(*k);
        }
        Change::Gone(_) => gone = true,
        _ => {}
    });
    os::print!("{}", out);
    let Some((w, h, title, colours)) = shown else {
        os::println!(
            "wltest: FAIL the SDK program showed no window (exit {:?})",
            code
        );
        return 2;
    };
    os::println!(
        "wltest: sdk window {}x{} \"{}\", {} colour(s), exit {:?}, gone {}",
        w,
        h,
        title,
        colours,
        code,
        gone
    );
    if (w, h) != (360, 184) || title != "SDK demo" || colours < 3 {
        os::println!("wltest: FAIL the SDK window's size, title or picture");
        return 3;
    }
    for want in [
        "sdkdemo: clicks 1",
        "sdkdemo: typed hI!",
        "sdkdemo: closed after 1 click(s), typed \"hI!\"",
    ] {
        if !out.contains(want) {
            os::println!("wltest: FAIL no \"{}\"", want);
            return 4;
        }
    }
    if code != Some(0) || !gone {
        os::println!("wltest: FAIL the SDK program did not end when closed");
        return 5;
    }
    os::println!("wltest: sdk ok");
    0
}

/// A step of `wltest app`.
enum Step<'a> {
    /// Click at a point inside the window.
    Click(i32, i32),
    /// Type the characters (US keys).
    Type(&'a str),
    Enter,
    /// Print the colour at a point of the window's first picture (drawn
    /// before any step, so nothing is under the pointer yet).
    Pixel(i32, i32),
}

fn step(s: &str) -> Option<Step<'_>> {
    if s == "enter" {
        return Some(Step::Enter);
    }
    if let Some(t) = s.strip_prefix("type:") {
        return Some(Step::Type(t));
    }
    if let Some((x, y)) = s.strip_prefix("pixel:").and_then(|p| p.split_once(',')) {
        return Some(Step::Pixel(x.parse().ok()?, y.parse().ok()?));
    }
    let (x, y) = s.strip_prefix("click:")?.split_once(',')?;
    Some(Step::Click(x.parse().ok()?, y.parse().ok()?))
}

/// `wltest app PATH STEP...`: any program with a window, such as an app
/// built with the SDK outside these sources (scripts/test-sdk.py). Once its
/// window shows, the steps are done in order (`click:X,Y` inside the
/// window, `type:TEXT`, `enter`; `pixel:X,Y` prints the colour there in
/// the first picture), then the window is closed. Prints the
/// window's size, title and colours, the program's output, and whether it
/// ended when closed; the caller checks what the program printed.
fn app(srv: &mut Server, path: &str, steps: &[&str]) -> i32 {
    if let Some(bad) = steps.iter().find(|s| step(s).is_none()) {
        os::println!(
            "wltest: FAIL unknown step \"{}\" (click:X,Y, type:TEXT, enter, pixel:X,Y)",
            bad
        );
        return 2;
    }
    let mut shown: Option<(i32, i32, String, usize)> = None;
    let mut gone = false;
    let (code, out) = serve(srv, path, &[path], 30_000, &mut |s, ch| match ch {
        Change::New(k) => {
            if let Some(v) = s.window(*k) {
                shown = Some((v.w, v.h, String::from(v.title), colours(v.px)));
                for st in steps.iter().filter_map(|s| step(s)) {
                    if let Step::Pixel(x, y) = st {
                        let at = (0..v.w).contains(&x) && (0..v.h).contains(&y);
                        match v.px.get((y * v.w + x) as usize).filter(|_| at) {
                            Some(p) => {
                                os::println!("wltest: pixel {},{} = {:06X}", x, y, p & 0xFF_FFFF)
                            }
                            None => os::println!("wltest: pixel {},{} = outside", x, y),
                        }
                    }
                }
            }
            s.keyboard_focus(Some(*k));
            let mut t = 1;
            for st in steps.iter().filter_map(|s| step(s)) {
                match st {
                    Step::Click(x, y) => {
                        s.pointer_motion(Some((*k, x, y)), t);
                        s.pointer_button(0x110, true, t + 1);
                        s.pointer_button(0x110, false, t + 2);
                        t += 3;
                    }
                    Step::Type(text) => {
                        for c in text.chars() {
                            s.key(c as u32, 0, 1, t);
                            t += 1;
                        }
                    }
                    Step::Enter => {
                        s.key(0, os::key::ENTER, 1, t);
                        t += 1;
                    }
                    Step::Pixel(..) => {}
                }
            }
            s.close(*k);
        }
        Change::Gone(_) => gone = true,
        _ => {}
    });
    os::print!("{}", out);
    let Some((w, h, title, colours)) = shown else {
        os::println!(
            "wltest: FAIL the program showed no window (exit {:?})",
            code
        );
        return 3;
    };
    os::println!(
        "wltest: app window {}x{} \"{}\", {} colour(s), exit {:?}, gone {}",
        w,
        h,
        title,
        colours,
        code,
        gone
    );
    if code != Some(0) || !gone {
        os::println!("wltest: FAIL the program did not end when its window was closed");
        return 4;
    }
    0
}

fn main(args: &[&str]) -> i32 {
    let mut srv = match Server::start((1280, 800)) {
        Ok(s) => s,
        Err(e) => {
            os::println!("wltest: cannot listen on {}: {}", wayland::SOCKET, e);
            return 1;
        }
    };
    // What the desktop tells its windows at start (desktop/src/main.rs):
    // the accent from /disk/desktop.cfg, so `app` sees the person's colours.
    let cfg = look::Settings::parse(&os::users::read_file(look::FILE).unwrap_or_default());
    srv.set_appearance(cfg.look.light, cfg.look.accent.color());
    if args.get(1) == Some(&"sefar-display") {
        let mut frames = 0;
        let (code, out) = serve(
            &mut srv,
            "/bin/sefar-display-test",
            &["sefar-display-test"],
            25000,
            &mut |s, ch| {
                let (Change::New(k) | Change::Update(k) | Change::Pixels(k, ..)) = ch else {
                    return;
                };
                let Some(v) = s.window(*k) else { return };
                if v.title != "Sefar Browser" || v.h != 100 {
                    return;
                }
                let (width, rgb) = if frames == 0 {
                    (200, 0x0c213d)
                } else {
                    (240, 0xea7825)
                };
                if v.w != width
                    || v.px.len() != (width * 100) as usize
                    || !v.px.iter().all(|pixel| pixel & 0xffffff == rgb)
                {
                    return;
                }
                if frames == 0 {
                    s.pointer_motion(Some((*k, 12, 16)), 1);
                    s.pointer_button(0x110, true, 2);
                    s.pointer_button(0x110, false, 3);
                    s.keyboard_focus(Some(*k));
                    s.key('a' as u32, 0, 1, 4);
                    frames = 1;
                } else if frames == 1 {
                    s.close(*k);
                    frames = 2;
                }
            },
        );
        os::print!("{}", out);
        if code == Some(0) && frames == 2 {
            os::println!("[Sefar] display frames, resize, input and close passed");
            return 0;
        }
        os::println!("[Sefar] display failed frames={} code={:?}", frames, code);
        return 1;
    }
    if args.get(1) == Some(&"sdk") && args.len() > 2 {
        return sdk(&mut srv, args[2]);
    }
    if args.get(1) == Some(&"app") && args.len() > 2 {
        return app(&mut srv, args[2], &args[3..]);
    }
    if args.get(1) == Some(&"show") && args.len() > 5 {
        return show(&mut srv, &args[2..]);
    }
    if args.get(1) == Some(&"run") && args.len() > 2 {
        return run(&mut srv, &args[2..]);
    }

    // 1. wayland-info: every global, the shm formats, the output's mode.
    let (code, out) = serve(
        &mut srv,
        "/usr/bin/wayland-info",
        &["wayland-info"],
        20_000,
        &mut |_, _| {},
    );
    os::print!("{}", out);
    let want = [
        "wl_compositor",
        "wl_shm",
        "xdg_wm_base",
        "wl_output",
        "org_kde_kwin_server_decoration_manager",
        "zxdg_decoration_manager_v1",
        "formats",
        "1280",
    ];
    if code != Some(0) || want.iter().any(|w| !out.contains(w)) {
        os::println!("wltest: FAIL wayland-info (exit {:?})", code);
        return 2;
    }

    // 2. wev: a window with a picture; closing it ends the program.
    let mut shown: Option<(i32, i32, String, usize)> = None;
    let mut gone = false;
    let (code, out) = serve(
        &mut srv,
        "/usr/bin/wev",
        &["wev"],
        20_000,
        &mut |s, ch| match ch {
            Change::New(k) => {
                if let Some(wayland::View {
                    px, w, h, title, ..
                }) = s.window(*k)
                {
                    let colours = {
                        let mut v: Vec<u32> = px.iter().step_by(97).copied().collect();
                        v.sort_unstable();
                        v.dedup();
                        v.len()
                    };
                    shown = Some((w, h, String::from(title), colours));
                    // The mouse enters, moves, clicks; then the window closes.
                    s.pointer_motion(Some((*k, 10, 10)), 1);
                    s.pointer_motion(Some((*k, 20, 15)), 2);
                    s.pointer_button(0x110, true, 3);
                    s.pointer_button(0x110, false, 4);
                    // Then the keyboard: "hI!" and Ctrl+C.
                    s.keyboard_focus(Some(*k));
                    for (ch, code) in [('h' as u32, 0), ('I' as u32, 0), ('!' as u32, 0), (0, 102)]
                    {
                        s.key(ch, code, 1, 5);
                    }
                    // The person makes the window 400x300: wev is told.
                    s.sync_size(*k, 640, 480, false, false, true); // the size it chose
                    s.sync_size(*k, 400, 300, false, false, true);
                    s.close(*k);
                }
            }
            Change::Gone(_) => gone = true,
            _ => {}
        },
    );
    os::print!("{}", out);
    let Some((w, h, title, colours)) = shown else {
        os::println!("wltest: FAIL wev showed no window (exit {:?})", code);
        return 3;
    };
    os::println!(
        "wltest: wev window {}x{} \"{}\", {} colour(s)",
        w,
        h,
        title,
        colours
    );
    if w < 50 || h < 50 {
        os::println!("wltest: FAIL window size");
        return 4;
    }
    if !out.contains("wl_pointer") || !out.contains("button") {
        os::println!("wltest: FAIL wev saw no mouse events");
        return 6;
    }
    for want in [
        "width: 400; height: 300",
        "xkb v1",
        "utf8: 'h'",
        "utf8: 'I'",
        "utf8: '!'",
        "sym: c",
    ] {
        if !out.contains(want) {
            os::println!("wltest: FAIL wev's keyboard: no \"{}\"", want);
            return 7;
        }
    }
    if code.is_none() || !gone {
        os::println!(
            "wltest: FAIL wev did not close (exit {:?}, gone {})",
            code,
            gone
        );
        return 5;
    }
    os::println!("wltest: all ok");
    0
}
