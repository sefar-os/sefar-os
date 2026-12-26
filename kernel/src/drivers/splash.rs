// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Boot splash: the Sefar icon, still (the user asked on 2026-12-14 that it
//! does not move), and a progress bar that moves only when booting really
//! gets further. The icon is drawn once; afterwards only the bar is drawn,
//! at each stage. The animation of `docs/design/sefar/sefar-icon-loading.svg`
//! is kept below (`still` starts false only if `ANIMATE` is set) but off. The icon is drawn by
//! `crates/sefar-icon` (integers only), which the desktop uses for the still
//! icon too.
//!
//! The kernel log is still written to the serial port and `/proc/kmsg`; it
//! is only kept off the screen while the splash is up. Esc, a panic, init
//! falling back to the text shell, or `verbose` on the kernel command line
//! show the text log instead. The desktop taking the screen ends the splash.
//!
//! Most of a boot's splash time is before the scheduler runs (interrupts are
//! off, nothing else runs), most of it unpacking the initrd: that work calls
//! `tick`, which draws the next frame when it is due, and each stage draws
//! the bar. Afterwards a thread draws the frames. The animation's clock
//! moves with the wall clock, but by at most 100 ms from one frame to the
//! next: work that draws nothing for a while pauses the animation instead
//! of skipping it, so the build-up is always seen from its beginning.
//!
//! Redrawing the old logo all the time once starved a slow laptop (the
//! screen is written with the output lock held, and interrupts are off
//! under it) and its desktop never came up, so:
//! - the tile is drawn once; a frame draws only the rings and the figure on
//!   it, and only the pixels that changed are copied to the screen; the
//!   thread draws a frame in memory with no lock held;
//! - at most 15 frames a second while the icon is built (2.4 s) and 10
//!   after it, none while the pose does not change;
//! - copying one frame for over 15 ms, or drawing one for over 20 ms, stops
//!   the motion and leaves the still icon;
//! - it ends when the desktop takes the screen.
//!
//! The log says when the icon is complete and how the animation went
//! ("[splash] loading icon: ...").

use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::SeqCst};
use sefar_icon::{INTRO_MS, Painted, Pose, Surface};

/// Stages of a boot, the last being the desktop taking the screen.
pub const STAGES: u32 = 10;

static ACTIVE: AtomicBool = AtomicBool::new(false);
static WANT_LOG: AtomicBool = AtomicBool::new(false);
static STAGE: AtomicU32 = AtomicU32::new(0);
static START_US: AtomicU64 = AtomicU64::new(0);

/// Copying a frame to the screen for longer than this (the output lock
/// held), or drawing it for longer than `SLOW_DRAW_US`, stops the motion.
const SLOW_COPY_US: u64 = 15_000;
const SLOW_DRAW_US: u64 = 20_000;
/// The loading animation: off, the icon is drawn still (2026-12-14).
const ANIMATE: bool = false;

const TRACK: (u8, u8, u8) = (0x2A, 0x31, 0x3D);
/// The bar fills in the icon's copper.
const FILL: (u8, u8, u8) = (0xD9, 0x82, 0x4F);

/// Where the splash is on the screen.
#[derive(Clone, Copy)]
struct Place {
    /// The icon's square.
    x: i32,
    y: i32,
    size: i32,
    /// What a frame covers: the square, with room around it for the tile
    /// growing to 108% as it pops in (x, y, width, height).
    area: (i32, i32, i32, i32),
    /// The progress bar.
    bar_x: i32,
    bar_y: i32,
    bar_w: i32,
}

static PLACE: crate::sync::SpinLock<Option<Place>> = crate::sync::SpinLock::new(None);

/// The animation: a frame is drawn into `frame`, and only what differs from
/// `shown` (what the screen shows) is copied to the screen.
struct Art {
    place: Place,
    bg: u32,
    frame: Vec<u32>,
    shown: Vec<u32>,
    /// The tile alone, drawn once it has its full size; `frame` is this but
    /// in `painted` (when `on_base`).
    base: Vec<u32>,
    on_base: bool,
    painted: Painted,
    /// Where `frame` may differ from `shown`.
    dirty: Painted,
    /// The pose on the screen.
    last: Option<Pose>,
    /// The animation's clock (us), and the wall clock when it last moved.
    anim_us: u64,
    at_us: u64,
    /// The motion has stopped (a slow frame): the still icon.
    still: bool,
    /// The icon has been whole on the screen.
    complete: bool,
    frames: u32,
    draw_max: u64,
    copy_max: u64,
    why: &'static str,
}

/// Before the splash's thread runs; it takes the animation from here.
static ART: crate::sync::SpinLock<Option<Art>> = crate::sync::SpinLock::new(None);

/// Whether this boot shows the splash: desktop mode (the default), no
/// `verbose` on the kernel command line, and not a kernel test build.
pub fn wanted() -> bool {
    if cfg!(feature = "ktest") {
        return false;
    }
    let cmd = crate::boot::cmdline();
    let mode = crate::boot::cmdline_value(cmd, "mode").unwrap_or("desktop");
    mode == "desktop" && !cmd.split_whitespace().any(|w| w == "verbose")
}

pub fn active() -> bool {
    ACTIVE.load(SeqCst)
}

/// Start the splash. Called with the output lock held, once the text
/// console exists (its screen is cleared to the background colour).
pub fn start_locked() {
    let Some(fb) = crate::boot::framebuffer() else {
        return;
    };
    if fb.bpp != 32 || fb.memory_model != 1 {
        return;
    }
    let (sw, sh) = (fb.width as i32, fb.height as i32);
    let (x, y, size, bar_y) = sefar_icon::boot_place(sw, sh);
    let m = size / 20 + 2;
    let place = Place {
        x,
        y,
        size,
        area: (x - m, y - m, size + 2 * m, size + 2 * m),
        bar_x: x,
        bar_y,
        bar_w: size,
    };
    let bg = rgb(crate::drivers::fbcon::BG);
    let n = (place.area.2 * place.area.3) as usize;
    *PLACE.lock() = Some(place);
    *ART.lock() = Some(Art {
        place,
        bg,
        frame: alloc::vec![bg; n],
        shown: alloc::vec![bg; n],
        base: Vec::new(),
        on_base: false,
        painted: (0, 0, 0, 0),
        dirty: (0, 0, 0, 0),
        last: None,
        anim_us: 0,
        at_us: 0,
        still: !ANIMATE,
        complete: false,
        frames: 0,
        draw_max: 0,
        copy_max: 0,
        why: "",
    });
    START_US.store(crate::time::now_us(), SeqCst);
    ACTIVE.store(true, SeqCst);
    draw_name_locked(place);
    draw_bar_locked();
}

/// Booting got to `stage` (of `STAGES`): the bar shows it at once, and
/// never moves back.
pub fn stage(n: u32) {
    let n = n.min(STAGES);
    if STAGE.fetch_max(n, SeqCst) >= n {
        return;
    }
    crate::kprintln!("[splash] stage {}/{}", n, STAGES);
    if !active() {
        return;
    }
    if WANT_LOG.load(SeqCst) {
        show_log();
        return;
    }
    {
        let _g = crate::serial::lock();
        draw_bar_locked();
    }
    tick();
}

/// Milliseconds since the splash started.
fn age_ms(now: u64) -> u64 {
    now.saturating_sub(START_US.load(SeqCst)) / 1000
}

/// Before the scheduler runs, long work (unpacking the initrd) calls this
/// now and then: it draws the next frame when it is due. Nothing else runs
/// then, and interrupts are off anyway. Once the splash's thread has taken
/// the animation, this does nothing.
pub fn tick() {
    if !active() {
        return;
    }
    let now = crate::time::now_us();
    let mut complete = None;
    {
        let _g = crate::serial::lock();
        let mut guard = ART.lock();
        let Some(art) = guard.as_mut() else {
            return;
        };
        let due = if art.still || art.anim_us / 1000 >= INTRO_MS {
            100_000
        } else {
            66_000
        };
        if art.last.is_some() && now.saturating_sub(art.at_us) < due {
            return;
        }
        advance(art, now);
        let age = art.anim_us / 1000;
        while let Some(drew) = render(art, age) {
            let t = crate::time::now_us();
            copy_locked(art);
            let copied = crate::time::now_us().saturating_sub(t);
            let (again, whole) = account(art, drew, copied, age);
            if whole {
                complete = Some(age);
            }
            if !again {
                break;
            }
        }
    }
    if let Some(age) = complete {
        crate::kprintln!("[splash] the icon is complete ({} ms)", age);
    }
}

/// Move the animation's clock to the wall clock `now`, by at most 100 ms.
fn advance(art: &mut Art, now: u64) {
    if art.at_us != 0 {
        art.anim_us += now.saturating_sub(art.at_us).min(100_000);
    }
    art.at_us = now;
}

/// Start the thread that draws the frames from now on (needs the
/// scheduler).
pub fn start_thread() {
    if !active() {
        *ART.lock() = None;
        return;
    }
    crate::sched::spawn("splash", animate);
}

/// The splash's thread: the animation until the desktop takes the screen or
/// the log is asked for, then a line in the log on how it went.
fn animate() {
    let since = age_ms(crate::time::now_us());
    // From now on only this thread draws the frames.
    let taken = ART.lock().take();
    let Some(mut art) = taken else {
        return;
    };
    while active() {
        if WANT_LOG.load(SeqCst) {
            show_log();
            break;
        }
        advance(&mut art, crate::time::now_us());
        let age = art.anim_us / 1000;
        if let Some(drew) = render(&mut art, age) {
            let copied = {
                let _g = crate::serial::lock();
                if !active() {
                    break;
                }
                let t = crate::time::now_us();
                copy_locked(&mut art);
                crate::time::now_us().saturating_sub(t)
            };
            let (again, whole) = account(&mut art, drew, copied, age);
            if whole {
                crate::kprintln!("[splash] the icon is complete ({} ms)", age);
            }
            if again {
                continue;
            }
        }
        crate::time::sleep_ms(if !art.still && age < INTRO_MS {
            66
        } else {
            100
        });
    }
    crate::kprintln!(
        "[splash] loading icon: {} frames (the thread from {} ms); drawing took up to {} us, copying up to {} us{}",
        art.frames,
        since,
        art.draw_max,
        art.copy_max,
        art.why
    );
}

/// Draw the pose for `age` ms into `art.frame`, unless the screen shows it
/// already: how long it took.
fn render(art: &mut Art, age: u64) -> Option<u64> {
    let pose = if art.still {
        Pose::STILL
    } else {
        sefar_icon::loading(age)
    };
    if art.last == Some(pose) {
        return None;
    }
    let t = crate::time::now_us();
    let p = art.place;
    let (ax, ay, aw, ah) = p.area;
    let (ix, iy) = (p.x - ax, p.y - ay);
    let whole = (0, 0, aw, ah);
    if pose.scale == 1000 {
        if art.base.is_empty() {
            // The tile alone, once: from now on frames are drawn on it.
            art.base = alloc::vec![art.bg; art.frame.len()];
            sefar_icon::draw(
                &mut surface(&mut art.base, aw, ah),
                ix,
                iy,
                p.size,
                &Pose::TILE,
                true,
            );
        }
        // Back to the tile where the last frame drew, then this pose.
        let undo = if art.on_base { art.painted } else { whole };
        restore(&mut art.frame, &art.base, aw, undo);
        art.painted =
            sefar_icon::draw_on_tile(&mut surface(&mut art.frame, aw, ah), ix, iy, p.size, &pose);
        art.dirty = union(undo, art.painted);
        art.on_base = true;
    } else {
        art.frame.fill(art.bg);
        sefar_icon::draw(
            &mut surface(&mut art.frame, aw, ah),
            ix,
            iy,
            p.size,
            &pose,
            true,
        );
        (art.painted, art.dirty, art.on_base) = (whole, whole, false);
    }
    art.last = Some(pose);
    Some(crate::time::now_us().saturating_sub(t))
}

/// A frame's pixels, `w` by `h`, to draw on.
fn surface(px: &mut [u32], w: i32, h: i32) -> Surface<'_> {
    Surface {
        px,
        stride: w as usize,
        clip: (0, 0, w, h),
    }
}

/// Copy `from` into `to` inside `r` (rows `stride` long).
fn restore(to: &mut [u32], from: &[u32], stride: i32, r: Painted) {
    for y in r.1..r.3 {
        let at = (y * stride) as usize;
        to[at + r.0 as usize..at + r.2 as usize]
            .copy_from_slice(&from[at + r.0 as usize..at + r.2 as usize]);
    }
}

/// The smallest rectangle around both (an empty one adds nothing).
fn union(a: Painted, b: Painted) -> Painted {
    if a.0 >= a.2 || a.1 >= a.3 {
        return b;
    }
    if b.0 >= b.2 || b.1 >= b.3 {
        return a;
    }
    (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))
}

/// Count a frame: whether to draw again at once (a slow frame stopped the
/// motion: the still icon now), and whether the icon has just become whole
/// on the screen.
fn account(art: &mut Art, drew: u64, copied: u64, age: u64) -> (bool, bool) {
    art.frames += 1;
    art.draw_max = art.draw_max.max(drew);
    art.copy_max = art.copy_max.max(copied);
    if !art.still && (copied > SLOW_COPY_US || drew > SLOW_DRAW_US) {
        art.still = true;
        art.why = if copied > SLOW_COPY_US {
            "; stopped: copying a frame took over 15 ms"
        } else {
            "; stopped: drawing a frame took over 20 ms"
        };
        return (true, false);
    }
    let whole = !art.complete && (art.still || age >= INTRO_MS);
    art.complete |= whole;
    (false, whole)
}

/// Esc was pressed (from an interrupt handler: only sets a flag).
pub fn esc() {
    if active() {
        WANT_LOG.store(true, SeqCst);
    }
}

fn rgb((r, g, b): (u8, u8, u8)) -> u32 {
    u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)
}

/// Copy to the screen the pixels of the frame it does not show yet. Called
/// with the output lock held.
fn copy_locked(art: &mut Art) {
    let Some(fb) = crate::boot::framebuffer() else {
        return;
    };
    let (ax, ay, aw, _) = art.place.area;
    let (c0, r0, c1, r1) = art.dirty;
    let pitch = fb.pitch as usize;
    for row in r0..r1 {
        let sy = ay + row;
        if sy < 0 || sy >= fb.height as i32 {
            continue;
        }
        for col in c0..c1 {
            let sx = ax + col;
            if sx < 0 || sx >= fb.width as i32 {
                continue;
            }
            let at = (row * aw + col) as usize;
            let c = art.frame[at];
            if c == art.shown[at] {
                continue;
            }
            art.shown[at] = c;
            let px = crate::drivers::fbcon::pack(fb, ((c >> 16) as u8, (c >> 8) as u8, c as u8));
            // SAFETY: (sx, sy) is inside the framebuffer Limine gave us.
            unsafe {
                (fb.address.add(sy as usize * pitch + sx as usize * 4) as *mut u32)
                    .write_volatile(px)
            };
        }
    }
}

/// Draw once in the gap below the tile, outside its animated area.
fn draw_name_locked(p: Place) {
    let Some(fb) = crate::boot::framebuffer() else {
        return;
    };
    let mask = include_bytes!(concat!(env!("OUT_DIR"), "/wordmark.bin"));
    let (w, h) = (mask[0] as i32, mask[1] as i32);
    let x0 = p.x + (p.size - w) / 2;
    let y0 = (p.y + p.size + p.bar_y - h) / 2;
    let (r, g, b) = crate::drivers::fbcon::BG;
    for y in 0..h {
        for x in 0..w {
            let (sx, sy) = (x0 + x, y0 + y);
            if sx < 0 || sy < 0 || sx >= fb.width as i32 || sy >= fb.height as i32 {
                continue;
            }
            let a = mask[2 + (y * w + x) as usize] as u32;
            if a == 0 {
                continue;
            }
            let channel = |v: u8| ((v as u32 * (255 - a) + 245 * a) / 255) as u8;
            let pixel = crate::drivers::fbcon::pack(fb, (channel(r), channel(g), channel(b)));
            // SAFETY: start_locked checked the framebuffer format. Both
            // coordinates are in bounds and the console lock is held.
            unsafe {
                (fb.address
                    .add(sy as usize * fb.pitch as usize + sx as usize * 4)
                    as *mut u32)
                    .write_volatile(pixel);
            }
        }
    }
}

/// Draw the bar: 4 px high, filled up to the stage reached. Called with the
/// output lock held.
fn draw_bar_locked() {
    if !active() {
        return;
    }
    let Some(fb) = crate::boot::framebuffer() else {
        return;
    };
    let place = *PLACE.lock();
    let Some(p) = place else {
        return;
    };
    let filled = p.bar_w * STAGE.load(SeqCst) as i32 / STAGES as i32;
    let bg = crate::drivers::fbcon::pack(fb, crate::drivers::fbcon::BG);
    let track = crate::drivers::fbcon::pack(fb, TRACK);
    let fill = crate::drivers::fbcon::pack(fb, FILL);
    let pitch = fb.pitch as usize;
    for row in 0..4 {
        let sy = p.bar_y + row;
        if sy < 0 || sy >= fb.height as i32 {
            continue;
        }
        for col in 0..p.bar_w {
            let sx = p.bar_x + col;
            if sx < 0 || sx >= fb.width as i32 {
                continue;
            }
            // Rounded ends: leave the corner pixels to the background.
            let corner = (row == 0 || row == 3) && (col == 0 || col == p.bar_w - 1);
            let px = if corner {
                bg
            } else if col < filled {
                fill
            } else {
                track
            };
            // SAFETY: (sx, sy) is inside the framebuffer Limine gave us.
            unsafe {
                (fb.address.add(sy as usize * pitch + sx as usize * 4) as *mut u32)
                    .write_volatile(px)
            };
        }
    }
}

/// End the splash without touching the screen (the desktop takes it).
/// Called with the output lock held.
pub fn stop_locked() {
    ACTIVE.store(false, SeqCst);
}

/// End the splash and put the text log back on the screen: its last
/// screenful. Safe on the panic path: no allocation.
pub fn show_log() {
    if !ACTIVE.swap(false, SeqCst) {
        return;
    }
    {
        let _g = crate::serial::lock();
        // SAFETY: we hold the output lock.
        unsafe { crate::drivers::fbcon::clear_locked() };
        crate::serial::replay_tail_locked();
    }
    crate::kprintln!("[splash] ended: the boot log is on the screen");
}
