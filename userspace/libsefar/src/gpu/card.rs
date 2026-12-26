// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! What every display driver shares: the request loop, publishing the
//! picture, offering drawing services and carrying them out on the CPU.
//! A driver supplies a [`Card`]: its registers, modes and engine, nothing
//! else. No sizes and no vendor names here.
use super::driver::{
    Banks, Linear, Memory, program_memory,
    provider::{self, Job},
    register_provider, report_worked, serve_programs,
};
use crate::sys::{gfx_next, gfx_set_scanout, sleep_ms};
use sefar_gpu::apps;

/// The picture on the screen: 32-bit XRGB, `pitch` bytes a line, at
/// `offset` in BAR `bar`, which this driver sees at address `at`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picture {
    pub bar: u8,
    pub offset: u64,
    pub at: u64,
    /// Bytes of the mapping from `at` on.
    pub room: u64,
    pub width: u32,
    pub height: u32,
    pub pitch: u64,
}

/// Memory of one published picture: what is on the screen, and the banks
/// the desktop shares with this driver.
pub struct Frame<'a> {
    pub generation: u64,
    pub picture: Picture,
    pub banks: &'a Banks,
}

pub type Done = Result<(), &'static str>;

/// Why a program's order was not carried out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// This one not: the program draws it on the CPU.
    This(&'static str),
    /// Nothing more from this program.
    Never(&'static str),
}

pub trait Card {
    /// The driver's name in messages.
    const NAME: &'static str;

    /// Set `w` x `h` and return the new picture. A card that keeps the
    /// firmware's mode returns it for that size and refuses others.
    fn set_mode(&mut self, w: u64, h: u64) -> Result<Picture, &'static str>;

    fn set_brightness(&mut self, _percent: u64) -> Done {
        Err("no backlight")
    }

    /// Put the card's own pointer at `x`, `y` (offered with `CURSOR`). An
    /// error withdraws it, so it must be off the screen by then. `detach`
    /// takes it off too.
    fn pointer(&mut self, _x: u32, _y: u32) -> Done {
        Err("no pointer")
    }

    /// Services to offer for a new picture and the part the card's own
    /// engine does (`sefar_gpu::v2` bits). (0, 0): display only, and the
    /// desktop draws by itself, which is quicker than asking a driver
    /// that would only use the CPU too.
    fn services(&mut self, _picture: &Picture) -> (u64, u64) {
        (0, 0)
    }

    /// The banks are ready: map them for the engine. An error withdraws
    /// the offer (the picture stays).
    fn attach(&mut self, _frame: &Frame) -> Done {
        Ok(())
    }

    /// The banks are about to go: the engine must no longer reach them.
    fn detach(&mut self) {}

    /// Does the card draw for programs? Asked at the start and after each
    /// order that was not done; once it says no, nobody asks again.
    fn takes_programs(&self) -> bool {
        false
    }

    /// Carry out what program `who` wrote in the first `words` of its
    /// memory, and return when the card is done with it. Everything there
    /// may be false, and may change while you read it. `memory` stays the
    /// same until `program_gone`.
    fn program(&mut self, _who: u64, _memory: Memory, _words: usize) -> Result<(), Refusal> {
        Err(Refusal::Never("no programs"))
    }

    /// Program `who` ended: the card must no longer reach its memory.
    fn program_gone(&mut self, _who: u64) {}

    /// Microseconds the card's engines have worked so far, if measured.
    fn worked_us(&self) -> Option<u64> {
        None
    }

    /// Do one checked job and return only when it is finished. The
    /// default uses the CPU.
    fn run(&mut self, job: &Job, frame: &Frame) -> Done {
        // SAFETY: the job was decoded for this picture's size.
        unsafe { on_cpu(job, frame) };
        Ok(())
    }
}

/// # Safety
/// `job` was decoded with the frame's width and height, and nobody else
/// writes the banks until this returns.
pub unsafe fn on_cpu(job: &Job, f: &Frame) {
    let line = u64::from(f.picture.width) * 4;
    let at = |base: u64, x: u32, y: u32, pitch: u64| {
        (base + u64::from(y) * pitch + u64::from(x) * 4) as *mut u32
    };
    // SAFETY: every rectangle lies inside its bank and the picture (the
    // caller's promise); the banks do not overlap.
    unsafe {
        match *job {
            Job::Present { x, y, w, h } => {
                for row in y..y + h {
                    core::ptr::copy_nonoverlapping(
                        at(f.banks.scene(), x, row, line),
                        at(f.picture.at, x, row, f.picture.pitch),
                        w as usize,
                    );
                }
                core::arch::x86_64::_mm_sfence();
            }
            Job::Compose(r) => {
                for row in 0..u32::from(r.height) {
                    let (sx, sy) = (u32::from(r.src.0), u32::from(r.src.1) + row);
                    let (dx, dy) = (u32::from(r.dst.0), u32::from(r.dst.1) + row);
                    core::ptr::copy_nonoverlapping(
                        at(f.banks.layer(), sx, sy, line),
                        at(f.banks.scene(), dx, dy, line),
                        usize::from(r.width),
                    );
                }
            }
            Job::Blend {
                rect: [x, y, w, h],
                color,
            } => {
                for row in y..y + h {
                    for col in x..x + w {
                        let p = at(f.banks.scene(), col, row, line);
                        p.write(provider::blend(p.read(), color));
                    }
                }
            }
            Job::Fill { w, h, color } => {
                for row in 0..h {
                    for col in 0..w {
                        at(f.banks.tile(), col, row, provider::TILE_PITCH).write(color);
                    }
                }
            }
        }
    }
}

struct Published {
    generation: u64,
    picture: Picture,
    linear: Linear,
    banks: Option<Banks>,
    /// The card's own engine does (some of) the jobs.
    hardware: bool,
}

/// How long the card takes for the desktop's real jobs, and how long the
/// CPU takes for the same ones. A copy done twice leaves the same pixels,
/// so now and then both do it, in turns first. Whichever is quicker does the
/// copies in between. The result goes to the log (`display accel`).
#[derive(Default)]
struct Meter {
    /// Jobs to the screen, from windows, and tints with fills: how many.
    jobs: [u64; 3],
    /// Those the card did, and its time-stamp ticks.
    all: [(u64, u64); 3],
    /// Copies both did: how many, pixels, ticks of the card and the CPU.
    both: [(u64, u64, u64, u64); 2],
    /// Wall clock and ticks at the first job.
    since: Option<(i64, u64)>,
}

fn ticks() -> u64 {
    // SAFETY: reads the time-stamp counter.
    unsafe { core::arch::x86_64::_rdtsc() }
}
fn wall_us() -> i64 {
    let (s, us, _) = crate::sys::clock();
    s * 1_000_000 + i64::from(us)
}

/// Copies done both ways before one way is chosen.
const FIRST: u64 = 8;

impl Meter {
    /// Is the CPU the quicker one for copies of this kind?
    fn cpu_is_quicker(&self, kind: usize) -> bool {
        self.both
            .get(kind)
            .is_some_and(|&(n, _, card, cpu)| n >= FIRST && cpu < card)
    }

    fn run<C: Card>(&mut self, card: &mut C, job: &Job, f: &Frame) -> Done {
        self.since.get_or_insert_with(|| (wall_us(), ticks()));
        let (kind, pixels) = match *job {
            Job::Present { w, h, .. } => (0, u64::from(w) * u64::from(h)),
            Job::Compose(r) => (1, u64::from(r.width) * u64::from(r.height)),
            _ => (2, 0),
        };
        let n = self.jobs[kind];
        let both = kind < 2 && (n < FIRST || n.is_multiple_of(64));
        let on_cpu = || {
            let start = ticks();
            // SAFETY: the job was decoded for this picture's size, and
            // repeating a copy changes nothing.
            unsafe { on_cpu(job, f) };
            ticks().wrapping_sub(start)
        };
        // Whoever is second may find the pixels in a cache.
        let cpu_first = n.is_multiple_of(128) || (n < FIRST && n.is_multiple_of(2));
        if !both && self.cpu_is_quicker(kind) {
            on_cpu();
        } else {
            let mut cpu = if both && cpu_first { on_cpu() } else { 0 };
            let start = ticks();
            card.run(job, f)?;
            let took = ticks().wrapping_sub(start);
            if both && !cpu_first {
                cpu = on_cpu();
            }
            self.all[kind].0 += 1;
            self.all[kind].1 += took;
            if both {
                let b = &mut self.both[kind];
                *b = (b.0 + 1, b.1 + pixels, b.2 + took, b.3 + cpu);
            }
        }
        self.jobs[kind] += 1;
        let total: u64 = self.jobs.iter().sum();
        if total >= 64 && total.is_power_of_two() {
            self.report(C::NAME, total);
        }
        Ok(())
    }

    fn report(&self, name: &str, total: u64) {
        let Some((wall, tick)) = self.since else {
            return;
        };
        // The wall clock may have been set meanwhile: then this is skipped.
        let us = u64::try_from(wall_us() - wall).unwrap_or(0);
        let rate = ticks().wrapping_sub(tick).checked_div(us).unwrap_or(0);
        if !(100..=10_000).contains(&rate) {
            return;
        }
        let each = |(n, t): (u64, u64)| (t / rate).checked_div(n).unwrap_or(0);
        crate::eprintln!(
            "{}: speed after {} jobs in {} s, done by the card: to the screen {} ({} us each), \
             from windows {} ({} us), tints {} ({} us)",
            name,
            total,
            us / 1_000_000,
            self.all[0].0,
            each(self.all[0]),
            self.all[1].0,
            each(self.all[1]),
            self.all[2].0,
            each(self.all[2])
        );
        let kinds = ["to the screen", "from windows"];
        for (kind, (what, (n, pixels, card, cpu))) in kinds.iter().zip(self.both).enumerate() {
            if n != 0 {
                crate::eprintln!(
                    "{}: speed {}: {} jobs done both ways, {} thousand pixels: card {} us, CPU {} us; the {} does the rest",
                    name,
                    what,
                    n,
                    pixels / 1000,
                    card / rate,
                    cpu / rate,
                    if self.cpu_is_quicker(kind) {
                        "CPU"
                    } else {
                        "card"
                    }
                );
            }
        }
    }
}

/// Tell the kernel where the picture is and offer the card's services for
/// it. The old banks must be gone already: they count against the limit.
fn publish<C: Card>(card: &mut C, p: Picture) -> crate::Result<Published> {
    let generation = gfx_set_scanout(p.bar, p.offset, p.width, p.height, p.pitch)?;
    // SAFETY: the driver's own mapping of the picture, `room` bytes long.
    let mut linear = unsafe { Linear::new(p.at, p.room) };
    linear.register(generation, u64::from(p.width), u64::from(p.height), p.pitch);
    let mut out = Published {
        generation,
        picture: p,
        linear,
        banks: None,
        hardware: false,
    };
    let (offer, hardware) = card.services(&p);
    out.hardware = hardware != 0;
    if offer == 0 {
        return Ok(out);
    }
    // Banks of a desktop that is just ending count until its memory is
    // free, so "no memory" is worth a second look.
    let mut tries = 0;
    let banks = loop {
        match register_provider(generation, offer, hardware) {
            Ok(b) => break b,
            Err(e) if e.0 == 12 && tries < 10 => {
                tries += 1;
                sleep_ms(100);
            }
            // This start has no compositor service (a plain desktop, the
            // console): the picture still works.
            Err(e) => {
                crate::eprintln!("{}: display only ({})", C::NAME, e);
                return Ok(out);
            }
        }
    };
    let frame = Frame {
        generation,
        picture: p,
        banks: &banks,
    };
    match card.attach(&frame) {
        Ok(()) => out.banks = Some(banks),
        // Dropping the banks here leaves the offer in the kernel; the
        // first job is then refused and the desktop goes on by itself.
        Err(why) => crate::eprintln!("{}: engine not used: {}", C::NAME, why),
    }
    Ok(out)
}

/// Publish `first` and answer the kernel's requests until it ends the
/// claim. Returns the exit code of the driver.
pub fn serve<C: Card>(card: &mut C, first: Picture) -> i32 {
    let mut now = match publish(card, first) {
        Ok(p) => p,
        Err(e) => {
            crate::eprintln!("{}: the kernel refused the picture: {}", C::NAME, e);
            return 1;
        }
    };
    let (mut prev, mut reply) = (0, 0);
    let mut meter = Meter::default();
    let mut programs = Programs::default();
    if card.takes_programs() {
        match serve_programs(true) {
            Ok(()) => crate::eprintln!("{}: programs may draw with the card", C::NAME),
            Err(e) => crate::eprintln!("{}: this kernel has no programs for it: {}", C::NAME, e),
        }
    }
    let mut worked = None;
    loop {
        let now_worked = card.worked_us();
        if worked != now_worked
            && let Some(us) = now_worked
        {
            // An older kernel has no meter.
            let _ = report_worked(us);
            worked = now_worked;
        }
        let Ok([id, op, a, b]) = gfx_next(prev, reply) else {
            return 1;
        };
        prev = id;
        if matches!(op, apps::JOB | apps::GONE) {
            reply = programs.order(card, op, a, b);
            continue;
        }
        let done: Done = match op {
            provider::SET_MODE => card.set_mode(a, b).and_then(|p| {
                replace(card, &mut now, p)?;
                crate::eprintln!("{}: mode {}x{}", C::NAME, p.width, p.height);
                Ok(())
            }),
            // The desktop that held the banks is gone: the same picture
            // again, with clean banks for the next one.
            provider::RENEW => {
                let same = now.picture;
                replace(card, &mut now, same)
            }
            provider::SET_BRIGHTNESS => card.set_brightness(a),
            provider::MOVE_POINTER => card.pointer(a as u32, b as u32),
            super::DRIVER_COPY => match now.linear.copy(a, b) {
                0 => Ok(()),
                _ => Err("bad copy"),
            },
            _ => match (
                Job::decode(
                    op,
                    a,
                    b,
                    u64::from(now.picture.width),
                    u64::from(now.picture.height),
                ),
                &now.banks,
            ) {
                (Some(job), Some(banks)) => {
                    let frame = Frame {
                        generation: now.generation,
                        picture: now.picture,
                        banks,
                    };
                    if now.hardware {
                        meter.run(card, &job, &frame)
                    } else {
                        card.run(&job, &frame)
                    }
                }
                _ => Err("unknown request"),
            },
        };
        reply = 0;
        if let Err(why) = done {
            crate::eprintln!("{}: request {:#x} refused: {}", C::NAME, op, why);
            reply = 1;
        }
    }
}

/// The programs that draw with the card, and their memory.
#[derive(Default)]
struct Programs {
    known: alloc::vec::Vec<(u64, Memory)>,
    said: u32,
}

impl Programs {
    fn order<C: Card>(&mut self, card: &mut C, op: u64, who: u64, words: u64) -> u64 {
        let known = self.known.iter().position(|k| k.0 == who);
        if op == apps::GONE {
            card.program_gone(who);
            if let Some(n) = known {
                self.known.swap_remove(n).1.unmap();
            }
            return apps::DONE;
        }
        let memory = match known {
            Some(n) => self.known[n].1,
            None => match program_memory(who) {
                Ok(m) => {
                    self.known.push((who, m));
                    m
                }
                Err(_) => return apps::STOPPED,
            },
        };
        let done = if words > memory.bytes / 4 {
            Err(Refusal::This("more words than memory"))
        } else {
            card.program(who, memory, words as usize)
        };
        let (reply, why) = match done {
            Ok(()) => return apps::DONE,
            Err(Refusal::This(why)) => (apps::REFUSED, why),
            Err(Refusal::Never(why)) => (apps::STOPPED, why),
        };
        // A program can have one refused sixty times a second.
        self.said += 1;
        if self.said <= 20 {
            crate::eprintln!("{}: program {}: {}", C::NAME, who, why);
        }
        if !card.takes_programs() {
            crate::eprintln!("{}: no more programs until the next start", C::NAME);
            let _ = serve_programs(false);
        }
        reply
    }
}

fn replace<C: Card>(card: &mut C, now: &mut Published, p: Picture) -> Done {
    card.detach();
    now.banks = None;
    *now = publish(card, p).map_err(|_| "the kernel refused the picture")?;
    Ok(())
}
