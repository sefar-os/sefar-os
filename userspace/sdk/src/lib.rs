// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! sefar-sdk: native programs with a window on the Sefar OS desktop.
//!
//! A program is a `no_std` Rust binary on `libsefar` (the system calls)
//! and `gui` (drawing, with Arabic and Latin text). Its window is opened
//! on the desktop's Wayland server, as Linux programs' windows are: the
//! desktop draws the frame and the trust colour, moves and resizes the
//! window, and gives the program the mouse and the keys while the window
//! has them. The program draws the inside.
//!
//! ```ignore
//! #![no_std]
//! #![no_main]
//! extern crate alloc;
//! use sefar_sdk::{Align, App, Rect, Style, Ui};
//!
//! struct Hello {
//!     clicks: u32,
//! }
//!
//! impl App for Hello {
//!     fn draw(&mut self, ui: &mut Ui) {
//!         ui.clear();
//!         let text = alloc::format!("{} clicks", self.clicks);
//!         ui.text(Rect::new(20, 16, 300, 32), &text, Style::Title, Align::Start);
//!         if ui.button(Rect::new(20, 64, 140, 40), "Click me") {
//!             self.clicks += 1;
//!         }
//!     }
//! }
//!
//! // The id and the title come from the app's `sefar.toml`.
//! sefar_sdk::main!((340, 130), Hello { clicks: 0 });
//! ```
//!
//! `ssdk new NAME` writes such a program, with its `sefar.toml`; `ssdk
//! build` builds it (see docs/sdk-plan.md).
#![no_std]

extern crate alloc;

mod controls;
mod keys;
mod popover;
mod theme;
mod ui;
mod window;
mod wire;

pub use controls::{Drag, Item, Look, Menu, Question, ScrollBar, Typed};
pub use gui::{self, Canvas, Field, Rect, Sign, Style, blend, rgb};
pub use keys::Key;
pub use libsefar;
/// Sound: open a [`audio::Stream`] and write PCM to it; the sound service
/// mixes it with other programs' sound (each has its own volume in the
/// desktop's sound panel).
///
/// ```ignore
/// let s = sefar_sdk::audio::Stream::open("My app", 48_000, 2, 16)?;
/// s.write(&pcm_bytes)?; // little-endian, interleaved; waits when ahead
/// ```
pub use libsefar::audio;
pub use popover::Popover;
pub use sefar_manifest as manifest;
pub use theme::Theme;
pub use ui::{Align, Touch, Ui};
pub use window::{
    Ask, Button, Document, Error, Event, Given, Held, MOST_SAVED, SOCKET, Saved, Window,
};

/// This SDK's version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// A program with a window.
pub trait App {
    /// Draw the whole inside of the window. Clicks and keys are taken
    /// here, through `ui` (`ui.button`, `ui.keys`).
    fn draw(&mut self, ui: &mut Ui);

    /// Every event, as it comes, before the next picture is drawn. Most
    /// programs need nothing here.
    fn event(&mut self, _e: &Event) {}

    /// The smallest inside of the window that `draw` can lay out.
    fn min_size(&self) -> Option<(i32, i32)> {
        None
    }

    /// The clipboard's text, after `Ui::paste`.
    fn pasted(&mut self, _text: &str) {}

    /// The person's file, or what became of saving it (isolated programs).
    fn given(&mut self, _g: Given) {}

    /// A piece of long work, done while nothing else is waiting (reading a
    /// picture, say). True: there is something new to draw.
    fn work(&mut self) -> bool {
        false
    }

    /// Work on the file just given that was not saved when the program last
    /// ended (it or the computer stopped): when it was kept
    /// ("2026-12-27 14:32"), and
    /// what `Ask::Draft` kept.
    fn draft(&mut self, time: alloc::string::String, data: alloc::vec::Vec<u8>) {
        let _ = (time, data);
    }

    /// The person asked to close the window: true closes it (and ends
    /// `run`), false keeps it open.
    fn close(&mut self) -> bool {
        true
    }
}

/// Open the window and run `app` until it is closed. Returns the exit
/// code: 0 when the person closed the window, 1 if it could not open or
/// the desktop went away.
pub fn run(title: &str, app_id: &str, size: (i32, i32), app: &mut dyn App) -> i32 {
    match Window::open(title, app_id, size.0, size.1) {
        Ok(w) => serve(w, title, Theme::desktop(), app),
        Err(e) => {
            libsefar::println!("{}: {}", title, e);
            1
        }
    }
}

/// The desktop's connection in a program it started isolated.
pub const GIVEN: u64 = 3;

/// Run `app` in a program the desktop started isolated: it can open no
/// file, no network and no other program, and works on what the desktop
/// gives it (`App::given`). `args`: the program's, `--ar` for Arabic.
pub fn run_isolated(
    title: (&str, &str),
    app_id: &str,
    size: (i32, i32),
    args: &[&str],
    app: &mut dyn App,
) -> i32 {
    let mut theme = Theme::desktop();
    theme.arabic = args.contains(&"--ar");
    let title = if theme.arabic { title.1 } else { title.0 };
    match Window::open_given(GIVEN, title, app_id, size.0, size.1) {
        Ok(w) => serve(w, title, theme, app),
        Err(_) => 1,
    }
}

fn serve(mut win: Window, title: &str, mut theme: Theme, app: &mut dyn App) -> i32 {
    if let Some((w, h)) = app.min_size() {
        win.set_min_size(w, h);
    }
    let mut input = ui::Input::default();
    let mut dirty = true;
    // When the program wants its next picture, if nothing happens before.
    let mut wake: Option<u64> = None;
    loop {
        while let Some(e) = win.next_event() {
            if e == Event::Close {
                // What came before the close counts.
                if input.pending() {
                    picture(&mut win, &mut input, &theme, app);
                }
                if app.close() {
                    return 0;
                }
                dirty = true;
                continue;
            }
            if let Event::Appearance { light, accent } = e {
                theme.set_appearance(light, accent);
            }
            input.note(&e);
            app.event(&e);
            dirty = true;
            if input.click.is_some() {
                // One click per picture: `button` sees each one.
                break;
            }
        }
        while let Some(g) = win.given() {
            app.given(g);
            dirty = true;
        }
        if let Some((time, data)) = win.draft() {
            app.draft(time, data);
            dirty = true;
        }
        if let Some(e) = win.failed() {
            libsefar::println!("{}: {}", title, e);
            return 1;
        }
        let now = libsefar::uptime_ms();
        if dirty || wake.is_some_and(|at| at <= now) {
            picture(&mut win, &mut input, &theme, app);
            dirty = false;
            wake = input.wake.take().map(|ms| now.saturating_add(ms));
            if input.quit {
                return 0;
            }
            if core::mem::take(&mut input.paste)
                && let Some(t) = win.paste()
            {
                app.pasted(&t);
                dirty = true;
                continue;
            }
        }
        if app.work() {
            dirty = true;
            win.wait(0);
        } else {
            win.wait(wake.map_or(u64::MAX, |at| at.saturating_sub(libsefar::uptime_ms())));
        }
    }
}

/// Run `app` as its `sefar.toml` (the file's text, `manifest`) describes
/// it: the window is opened for its id, titled with its name, in Arabic
/// when the desktop is. Returns as `run` does; 1 if the file is refused.
pub fn run_app(manifest: &str, size: (i32, i32), app: &mut dyn App) -> i32 {
    run_app_with(manifest, size, &[], app)
}

/// The same, with the program's own `args`. An app that says which files it
/// opens (`opens` in its `sefar.toml`) was started isolated: its window's
/// connection is there already, and `--ar` or `--en` says the language.
/// Started from the Terminal it opens its window as any program does, and
/// has no files.
pub fn run_app_with(manifest: &str, size: (i32, i32), args: &[&str], app: &mut dyn App) -> i32 {
    match manifest::parse(manifest) {
        Ok(m) if !m.opens().is_empty() && args.iter().any(|a| ["--ar", "--en"].contains(a)) => {
            run_isolated((m.name, m.name_ar), m.id, size, args, app)
        }
        Ok(m) => {
            let title = if Theme::desktop().arabic {
                m.name_ar
            } else {
                m.name
            };
            run(title, m.id, size, app)
        }
        Err(e) => {
            libsefar::println!("sefar.toml: {}", e);
            1
        }
    }
}

/// Draw and show one picture, waiting (briefly) for a free buffer. A
/// click or keys taken while drawing are shown by a second pass.
fn picture(win: &mut Window, input: &mut ui::Input, theme: &Theme, app: &mut dyn App) {
    win.wait_ready(2000);
    input.can_paste = win.can_paste();
    let _ = win.draw(|c| {
        let mut ui = Ui::new(c, input, theme);
        app.draw(&mut ui);
        if ui.used {
            ui.used = false;
            app.draw(&mut ui);
        }
    });
    // Whatever no control took is dropped.
    input.click = None;
    input.right = None;
    input.pressed = false;
    input.keys.clear();
    input.wheel = 0;
    // What it asked for.
    if let Some(t) = input.title.take() {
        win.set_title(&t);
    }
    if let Some(t) = input.copy.take() {
        win.copy(t);
    }
    if let Some(t) = input.notice.take() {
        win.notify(&t);
    }
    for a in input.asks.drain(..) {
        win.ask(a);
    }
}

/// The program's entry. `main!((width, height), app)` opens a window of
/// that size inside the frame, for the app the crate's `sefar.toml`
/// describes (read when the program is built), and runs `app`.
/// `main!(title, id, (width, height), app)` gives the title and the id
/// instead, for a program without a `sefar.toml`.
#[macro_export]
macro_rules! main {
    ($size:expr, $app:expr) => {
        $crate::libsefar::entry!(__sefar_sdk_main);
        fn __sefar_sdk_main(args: &[&str]) -> i32 {
            let mut app = $app;
            $crate::run_app_with(
                include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/sefar.toml")),
                $size,
                args,
                &mut app,
            )
        }
    };
    ($title:expr, $id:expr, $size:expr, $app:expr) => {
        $crate::libsefar::entry!(__sefar_sdk_main);
        fn __sefar_sdk_main(_args: &[&str]) -> i32 {
            let mut app = $app;
            $crate::run($title, $id, $size, &mut app)
        }
    };
}
