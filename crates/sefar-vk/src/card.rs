// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Drawing with the graphics card (docs/webgl-card-plan.md, step D-4).
//!
//! The display driver and this program share one piece of memory
//! (`sefar_3d::shared`). Pictures live in it, so that the card and the
//! processor can draw on them in turns: whatever the card does not take is
//! drawn here, on the same pictures, and nobody sees a difference but in
//! time. Draws are gathered until somebody wants to see what came out.
//!
//! The card does not look into the processor's caches. What this program
//! wrote goes out of them before the card may want it, and what the card
//! wrote is forgotten before it is read here.
use crate::{
    meter::{self, Kind, Refused},
    object::Image,
    say_all,
};
use sefar_3d::{
    Attribute, Compare, Cover, Depth, Draw, Format, Live, Marks, State, Stencil, Topology,
    shared::{self, Canvas, Letter, StandIn, Work},
    wire,
};
use std::sync::{
    Mutex, MutexGuard, OnceLock,
    atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering},
};

/// Why an order was not carried out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum No {
    /// Not this one.
    #[cfg_attr(not(sefar_front), expect(unused))]
    This,
    /// Later perhaps.
    Busy,
    /// No more orders are taken.
    Never,
}
type Run = Box<dyn FnMut(&mut [u32], usize) -> Result<(), No> + Send>;

/// The shared memory: an order, vertices, then pictures.
#[derive(Clone, Copy)]
struct Area {
    at: usize,
    words: usize,
    turned: bool,
    /// The driver draws with four samples a pixel: how their depths lie.
    four: Option<u8>,
    most_pixels: u32,
}
const STAGE: usize = shared::MOST_LETTER;
const PICTURES: usize = STAGE + (8 << 20) / 4;
const PAGE: usize = 1024;
/// The most a draw may have of vertices and their numbers.
pub const MOST_WORDS: usize = PICTURES - STAGE - 64;
/// The most pictures get.
pub fn room() -> u64 {
    area().map_or(0, |a| (a.words - PICTURES) as u64 * 4)
}

struct Card {
    run: Run,
    /// Free pieces of the pictures' part: from, and how many pages.
    free: Vec<(usize, usize)>,
    /// The next word for vertices.
    next: usize,
    letter: Option<(Canvas, Letter)>,
    /// Whose each draw of the letter is, to remember that it was refused.
    whose: Vec<usize>,
    by: StandIn,
    off: bool,
    /// Where colours would go that nobody writes, and how many pages: a
    /// card always has a picture for them.
    hidden: Option<(usize, usize)>,
    drawn: [u64; 2],
    /// Orders, and at how many draws to say so next.
    orders: u64,
    say_at: u64,
}
/// Draws that never were in an order.
static OUTSIDE: AtomicU64 = AtomicU64::new(0);
pub fn drawn_here(why: &str) {
    if on() {
        OUTSIDE.fetch_add(1, Ordering::Relaxed);
        // Without a reason it was counted where it was refused.
        if !why.is_empty() {
            meter::count(Kind::Here, why);
            say_all(&format!("a draw that the card is not asked for: {why}"));
        }
    }
}

static AREA: OnceLock<Option<Area>> = OnceLock::new();
static CARD: Mutex<Option<Card>> = Mutex::new(None);

fn area() -> Option<Area> {
    *AREA.get_or_init(open)
}
/// Whether pictures are laid out for the card. The same from the first
/// question to the end.
pub fn on() -> bool {
    area().is_some()
}
fn card() -> MutexGuard<'static, Option<Card>> {
    CARD.lock().unwrap_or_else(|e| e.into_inner())
}

fn open() -> Option<Area> {
    let (memory, mut run) = given()?;
    // A driver that knows nothing of such orders refuses.
    let hello = shared::greeting();
    memory[..hello.len()].copy_from_slice(&hello);
    let said = run(memory, hello.len()).ok();
    let reply = said.and_then(|_| memory.first_chunk().and_then(shared::hear));
    let Some(reply) = reply else {
        say_all("WebGL stays with the processor: this display driver takes no such orders");
        return None;
    };
    if !reply.why.is_empty() || memory.len() < PICTURES + (4 << 20) / 4 {
        return None;
    }
    let area = Area {
        at: memory.as_mut_ptr() as usize,
        words: memory.len(),
        turned: reply.turned,
        four: reply.four,
        most_pixels: reply.most_pixels,
    };
    let mut by = StandIn::new(reply.turned);
    by.four = reply.four;
    *card() = Some(Card {
        run,
        free: vec![(PICTURES, (area.words - PICTURES) / PAGE)],
        next: STAGE,
        letter: None,
        whose: Vec::new(),
        by,
        off: false,
        hidden: None,
        drawn: [0; 2],
        orders: 0,
        say_at: 1,
    });
    say_all(&format!(
        "WebGL draws with the graphics card, {} MiB shared",
        area.words >> 18
    ));
    Some(area)
}

/// The memory the kernel gives, and the way to the driver.
#[cfg(sefar_front)]
fn given() -> Option<(&'static mut [u32], Run)> {
    use sefar_gpu_numbers::*;
    unsafe extern "C" {
        fn getenv(name: *const core::ffi::c_char) -> *const core::ffi::c_char;
        fn syscall(number: i64, ...) -> i64;
    }
    // Set by the browser in the process that is to draw (sefar_browser.cc).
    // Chromium's Rust library knows no environment on this system.
    if unsafe { getenv(c"SEFAR_WEBGL_CARD".as_ptr()) }.is_null() {
        return None;
    }
    let mut at = 0u64;
    let bytes = [128u64, 64, 32, 16]
        .map(|m| m << 20)
        .into_iter()
        .find(|b| {
            let to = &raw mut at as u64;
            unsafe { syscall(GPU, VERSION, OPEN, 0u64, *b, to, 0u64) == 0 }
        })?;
    // Pages of our own from the kernel, never unmapped.
    let memory = unsafe { core::slice::from_raw_parts_mut(at as *mut u32, bytes as usize / 4) };
    let run = |_: &mut [u32], words: usize| unsafe {
        // Here the C library gives the kernel's number back as it is.
        match syscall(GPU, VERSION, RUN, 0u64, words as u64, 0u64, 0u64) {
            0 => Ok(()),
            -22 => Err(No::This),
            -16 => Err(No::Busy),
            _ => Err(No::Never),
        }
    };
    Some((memory, Box::new(run)))
}
/// As in crates/sefar-gpu.
#[cfg(sefar_front)]
mod sefar_gpu_numbers {
    pub const GPU: i64 = 86;
    pub const VERSION: u64 = 2;
    pub const OPEN: u64 = 16;
    pub const RUN: u64 = 17;
}
/// For the tests: `SEFAR_VK_CARD` is what kind of driver there is.
#[cfg(not(sefar_front))]
fn given() -> Option<(&'static mut [u32], Run)> {
    let kind = std::env::var("SEFAR_VK_CARD").ok()?;
    let turned = kind.contains("turned");
    let memory = Box::leak(vec![0; (64 << 20) / 4].into_boxed_slice());
    let mut by = StandIn::new(turned);
    // As drivers before there were samples, or in another order.
    by.four = match kind.split_once("four") {
        _ if kind.contains("old") => None,
        Some((_, n)) => n.get(..1).and_then(|n| n.parse().ok()),
        None => Some(0),
    };
    let mut orders = 0u32;
    let run = move |memory: &mut [u32], words: usize| {
        orders += 1;
        if orders == 1 {
            by.run(memory, words);
            return Ok(());
        }
        if kind.contains("gone") && orders > 3 {
            return Err(No::Never);
        }
        if kind.contains("busy") && orders.is_multiple_of(3) {
            return Err(No::Busy);
        }
        // Only some of the draws, with a reason or without one.
        by.most = match orders % 4 {
            1 if kind.contains("slow") => 1,
            3 if kind.contains("picky") => 0,
            _ => usize::MAX,
        };
        by.run(memory, words);
        if kind.contains("picky") && orders % 4 == 3 {
            let r = memory
                .first_chunk()
                .and_then(shared::hear)
                .unwrap_or_default();
            let r = shared::reply(r.done, r.turned, r.four, r.most_pixels, "not this one");
            memory[..shared::REPLY].copy_from_slice(&r);
        }
        Ok(())
    };
    Some((memory, Box::new(run)))
}

fn whole(a: &Area) -> &'static mut [u32] {
    // SAFETY: never unmapped. Whoever calls this has the lock, and slices
    // of pictures are only made after `settle`.
    unsafe { core::slice::from_raw_parts_mut(a.at as *mut u32, a.words) }
}

/// Bytes out of the processor's caches, written back where they changed.
fn flush(from: usize, bytes: usize) {
    #[cfg(target_arch = "x86_64")]
    unsafe {
        use core::arch::x86_64::{_mm_clflush, _mm_mfence};
        _mm_mfence();
        for line in (from & !63..from + bytes).step_by(64) {
            _mm_clflush(line as *const u8);
        }
        _mm_mfence();
    }
    #[cfg(not(target_arch = "x86_64"))]
    let _ = (from, bytes);
}

/// Draws by the card, and those of its orders that were drawn here.
#[cfg(test)]
pub fn drawn() -> [u64; 2] {
    card().as_ref().map_or([0; 2], |c| c.drawn)
}
/// The driver takes no more orders.
pub fn gone() -> bool {
    on() && card().as_ref().is_none_or(|c| c.off)
}

// ---- Memory for pictures ----

/// Pages for pictures, or none left.
pub fn take(bytes: usize) -> Option<*mut u8> {
    let area = area()?;
    let mut card = card();
    let card = card.as_mut()?;
    let pages = bytes.div_ceil(PAGE * 4);
    let Some(at) = card.find(pages) else {
        let free = &card.free;
        // The processor draws on it, and that is slow: worth a line.
        meter::count(Kind::Note, "no room for a picture in the shared memory");
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Ordering::Relaxed) {
            let left: usize = free.iter().map(|f| f.1).sum();
            say_all(&format!(
                "no room for {} KiB more with the card: {} KiB left in {} pieces",
                pages * 4,
                left * 4,
                free.len()
            ));
        }
        return None;
    };
    let at = (area.at + at * 4) as *mut u8;
    // Nothing of another page is ever in it.
    unsafe { at.write_bytes(0, pages * PAGE * 4) };
    Some(at)
}
pub fn give_back(at: *mut u8, bytes: usize) {
    let Some(from) = place(at) else { return };
    settle();
    if let Some(card) = card().as_mut() {
        card.give(from, bytes.div_ceil(PAGE * 4));
    }
}
/// The word of the shared memory at which this is.
pub fn place(at: *const u8) -> Option<usize> {
    let a = AREA.get().copied().flatten()?;
    let from = (at as usize).checked_sub(a.at)?;
    (from < a.words * 4).then_some(from / 4)
}
/// Whether pictures may have four samples a pixel. As [`on`], always the same.
pub fn four() -> Option<u8> {
    area()?.four
}
pub fn turned() -> bool {
    area().is_some_and(|a| a.turned)
}

// ---- What it costs to look at what the card drew ----

/// How often, how many texels, how long.
struct Cost([AtomicU64; 3]);
static FRESH: Cost = Cost([const { AtomicU64::new(0) }; 3]);
static COPIED: Cost = Cost([const { AtomicU64::new(0) }; 3]);
/// So many texels and more are a picture; fewer, a page that asks for a dot.
pub const LARGE: usize = 1 << 16;
impl Cost {
    fn add(&self, times: u64, texels: usize, took: u64) {
        for (sum, v) in self.0.iter().zip([times, texels as u64, took]) {
            sum.fetch_add(v, Ordering::Relaxed);
        }
    }
}
impl core::fmt::Display for Cost {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        let [times, texels, took] = self.0.each_ref().map(|v| v.load(Ordering::Relaxed));
        let each = times.max(1);
        write!(
            f,
            "{times} times {} us for {} thousand dots",
            took / each / 1000,
            texels / each / 1000
        )
    }
}
pub fn copied(texels: usize, began: u64) {
    COPIED.add(1, texels, nanoseconds().wrapping_sub(began));
}

/// Since some moment. Chromium's Rust library has no clock on this system:
/// `Instant::now` ends the process there.
#[cfg(sefar_front)]
pub fn nanoseconds() -> u64 {
    unsafe extern "C" {
        fn clock_gettime(clock: i32, to: *mut [i64; 2]) -> i32;
    }
    let mut t = [0; 2];
    // CLOCK_MONOTONIC of the system's own time.h.
    match unsafe { clock_gettime(1, &mut t) } {
        0 => t[0] as u64 * 1_000_000_000 + t[1] as u64,
        _ => 0,
    }
}
#[cfg(not(sefar_front))]
pub fn nanoseconds() -> u64 {
    static SINCE: OnceLock<std::time::Instant> = OnceLock::new();
    let since = SINCE.get_or_init(std::time::Instant::now);
    since.elapsed().as_nanos() as u64
}

// ---- Whose turn it is with a picture ----

/// Who wrote last, and whether the other may look.
#[derive(Default)]
pub struct Turn(AtomicU8);
/// The caches may have what memory does not.
const HERE: u8 = 0;
const BOTH: u8 = 1;
/// The caches may have what was there before.
const CARD_WROTE: u8 = 2;

/// The processor wants to see a picture, or to change it as well.
pub fn for_processor(i: &Image, change: bool) {
    let (at, bytes) = i.span();
    if place(at).is_none() {
        return;
    }
    settle();
    let before = i.turn.0.load(Ordering::Acquire);
    if before == CARD_WROTE {
        let began = nanoseconds();
        flush(at as usize, bytes);
        FRESH.add(1, bytes / 4, nanoseconds().wrapping_sub(began));
    }
    let after = match (change, before) {
        (true, _) | (_, HERE) => HERE,
        _ => BOTH,
    };
    i.turn.0.store(after, Ordering::Release);
}
fn for_card(i: &Image, change: bool) {
    let (at, bytes) = i.span();
    if i.turn.0.load(Ordering::Acquire) == HERE {
        flush(at as usize, bytes);
        i.turn.0.store(BOTH, Ordering::Release);
    }
    if change {
        i.turn.0.store(CARD_WROTE, Ordering::Release);
    }
}

// ---- Drawing ----

/// All that is drawn into, laid out for the card.
#[derive(Clone, Copy)]
pub struct Goal<'a> {
    /// A side and a level of it. None: only depths and stencils change.
    pub color: Option<(&'a Image, u32, u32)>,
    pub depth: Option<&'a Image>,
}
impl Goal<'_> {
    fn size(&self) -> (u32, u32) {
        let own = self.color.map(|(i, _, level)| i.layout.size(level));
        let deep = || self.depth.map_or((0, 0), |d| d.layout.size(0));
        own.unwrap_or_else(deep)
    }
    /// Where a picture without colours has its own is for [`Card::add`].
    fn canvas(&self, a: &Area) -> Result<Canvas, &'static str> {
        const OUTSIDE: &str = "a picture outside the shared memory";
        let (width, height) = self.size();
        let page = |at: usize| at.is_multiple_of(PAGE).then_some(at);
        let (mut depth, mut stencil) = (None, None);
        let samples = |i: &Image| i.four;
        let four = (self.color.map(|c| samples(c.0))).or(self.depth.map(samples));
        let four = four.unwrap_or(false);
        if let Some(d) = self.depth {
            let (w, h) = d.layout.size(0);
            // Their tiles follow from the width.
            if !d.tiled() || w != width || h < height || d.four != four {
                return Err("depths of another width");
            }
            let from = place(d.span().0).ok_or(OUTSIDE)?;
            let [own, marks] = d.places();
            depth = match own {
                Some(n) => Some(page(from + n / 4).ok_or("depths in the middle of a page")?),
                None => None,
            };
            stencil = match marks {
                Some(n) => Some(page(from + n / 4).ok_or("stencils in the middle of a page")?),
                None => None,
            };
        }
        if width * height > a.most_pixels {
            return Err("a picture this large");
        }
        let (mut color, mut pitch, mut rgba) = (0, width.next_multiple_of(16), true);
        if four {
            pitch = sefar_3d::tiles::depths(width, height).0 / 4;
        }
        if let Some((i, side, level)) = self.color {
            color = place(i.span().0).ok_or(OUTSIDE)?;
            if four && (!i.tiled() || page(color).is_none()) {
                return Err("samples that lie another way");
            }
            if !four {
                color += i.first(side, level);
                pitch = i.pitch() as u32;
            }
            rgba = !i.color().ok_or("no colours")?.blue_first;
        }
        Ok(Canvas {
            width,
            height,
            color,
            pitch,
            rgba,
            depth,
            stencil,
            turned: a.turned,
            four: a.four.filter(|_| four),
        })
    }
}

/// A draw as `Run::draw` has it, its vertices in one shape.
pub struct Job<'a> {
    pub into: Goal<'a>,
    /// The two programs as they came, and what feeds the second.
    pub programs: [&'a [u32]; 2],
    pub links: &'a [usize],
    pub stride: u32,
    pub attributes: &'a [Attribute],
    pub state: State,
    /// Which samples, where there are several.
    pub cover: Cover,
    /// Vertices, uniforms and textures are not looked at.
    pub draw: &'a Draw<'a>,
    pub vertices: &'a [u8],
    pub order: Option<&'a [u32]>,
    pub textures: &'a [(&'a Image, wire::Stored, [u8; 4])],
    pub uniforms: [Vec<Vec<u32>>; 2],
    /// Set once the driver refuses one like this.
    pub refused: &'a Refused,
}

const GONE: &str = "the card takes no more orders";
/// Leave a draw to the card. An error: it has to be drawn here, and why
/// (nothing where that was counted already).
pub fn draw(job: &Job) -> Result<(), &'static str> {
    let area = area().ok_or(GONE)?;
    if job.refused.again() {
        return Err("");
    }
    let mut card = card();
    let card = card.as_mut().filter(|c| !c.off).ok_or(GONE)?;
    card.add(&area, job)
}
/// Everything that was left to the card is done after this.
pub fn settle() {
    if let Some(area) = AREA.get().copied().flatten()
        && let Some(card) = card().as_mut()
    {
        card.settle(&area);
    }
}

impl Card {
    fn hidden(&mut self, area: &Area, words: usize) -> Result<usize, &'static str> {
        let pages = words.div_ceil(PAGE);
        if let Some((at, _)) = self.hidden.filter(|h| h.1 >= pages) {
            return Ok(at);
        }
        self.settle(area);
        if let Some((at, pages)) = self.hidden.take() {
            self.give(at, pages);
        }
        let at = self.find(pages).ok_or("no room for a picture")?;
        self.hidden = Some((at, pages));
        Ok(at)
    }
    /// Free pages one after the other.
    fn find(&mut self, pages: usize) -> Option<usize> {
        let free = &mut self.free;
        let n = free.iter().position(|f| f.1 >= pages)?;
        let at = free[n].0;
        match free[n].1 == pages {
            true => drop(free.remove(n)),
            false => free[n] = (at + pages * PAGE, free[n].1 - pages),
        }
        Some(at)
    }
    fn give(&mut self, from: usize, pages: usize) {
        let free = &mut self.free;
        let n = free.partition_point(|f| f.0 < from);
        free.insert(n, (from, pages));
        // Neighbours become one.
        let mut all: Vec<(usize, usize)> = Vec::with_capacity(free.len());
        for f in free.drain(..) {
            match all.last_mut() {
                Some(l) if l.0 + l.1 * PAGE == f.0 => l.1 += f.1,
                _ => all.push(f),
            }
        }
        *free = all;
    }

    fn add(&mut self, area: &Area, j: &Job) -> Result<(), &'static str> {
        let mut canvas = j.into.canvas(area)?;
        if j.into.color.is_none() {
            canvas.color = self.hidden(area, canvas.color_words())?;
        }
        let (state, d) = (&j.state, j.draw);
        if state.depth.is_some() && canvas.depth.is_none()
            || state.stencil.is_some() && canvas.stencil.is_none()
        {
            return Err("depths or stencils that are not there");
        }
        let count = d.topology.whole(d.count);
        let Some(part) = wire::reach(d, canvas.width, canvas.height).filter(|_| count != 0) else {
            // Nothing there may change.
            return Ok(());
        };
        let words = j.vertices.len() / 4;
        let lines = |n: usize| n.next_multiple_of(16);
        let all = lines(words) + lines(j.order.map_or(0, <[u32]>::len));
        if words == 0 || all > PICTURES - STAGE {
            return Err("no corners, or too many of them");
        }
        let new = |c: &Option<(Canvas, Letter)>| c.as_ref().is_none_or(|l| l.0 != canvas);
        if self.next + all > PICTURES || new(&self.letter) {
            self.settle(area);
        }
        if self.off {
            return Err(GONE);
        }
        let memory = whole(area);
        let from = self.next;
        for (to, v) in memory[from..].iter_mut().zip(j.vertices.as_chunks::<4>().0) {
            *to = u32::from_le_bytes(*v);
        }
        let list = j.order.map(|list| {
            let at = from + lines(words);
            memory[at..at + list.len()].copy_from_slice(list);
            at
        });
        flush(area.at + from * 4, all * 4);
        self.next += all;
        let work = Work {
            state: *state,
            live: d.live,
            topology: d.topology,
            cover: match canvas.four {
                Some(_) => j.cover,
                None => Cover::default(),
            },
            part,
            programs: j.programs,
            links: j.links.to_vec(),
            stride: j.stride,
            attributes: j.attributes.to_vec(),
            vertices: (from, words),
            order: list,
            count,
            textures: j.textures.iter().map(|t| (t.1, t.2)).collect(),
            uniforms: j
                .uniforms
                .each_ref()
                .map(|all| all.iter().map(|u| &u[..]).collect()),
        };
        let (_, letter) = self
            .letter
            .get_or_insert_with(|| (canvas, Letter::new(canvas)));
        match letter.add(&work) {
            Err(why) if why == shared::FULL && letter.count() != 0 => {
                // The vertices stay where they are until the next order is
                // done, so this one gets them again.
                self.settle(area);
                return self.add(area, j);
            }
            Err(why) => return Err(why),
            Ok(()) => self.whose.push(&raw const *j.refused as usize),
        }
        for t in j.textures {
            for_card(t.0, false);
        }
        if let Some(c) = j.into.color {
            for_card(c.0, true);
        }
        if let Some(d) = j.into.depth {
            for_card(d, true);
        }
        Ok(())
    }

    fn settle(&mut self, area: &Area) {
        self.next = STAGE;
        let Some((canvas, letter)) = self.letter.take() else {
            return;
        };
        let whose = core::mem::take(&mut self.whose);
        if letter.count() == 0 {
            return;
        }
        let memory = whole(area);
        let mut n = 0;
        for (to, v) in memory.iter_mut().zip(letter.words()) {
            (*to, n) = (v, n + 1);
        }
        // Mostly this is all.
        let mut done = 0;
        let mut why = self.order(memory, n, whose.len(), &mut done);
        if done < whose.len() {
            let words: Vec<u32> = letter.words().collect();
            let Ok(Some((_, works))) = shared::read(&words, memory.len()) else {
                debug_assert!(false, "an order that this side cannot read");
                return say_all("an order that this side cannot read");
            };
            let mut busy = 0;
            while let Some(w) = works.get(done) {
                let before = done;
                match why {
                    Ok(None) => {
                        // The rest once more, as far as it goes in one.
                        let mut some = Letter::new(canvas);
                        let _ = works[done..].iter().try_for_each(|w| some.add(w));
                        let mut n = 0;
                        for (to, v) in memory.iter_mut().zip(some.words()) {
                            (*to, n) = (v, n + 1);
                        }
                        why = self.order(memory, n, some.count(), &mut done);
                        // Neither done nor refused: only so often.
                        busy = if done == before { busy + 1 } else { 0 };
                        if busy == 4 {
                            why = Ok(Some("nobody takes it".into()));
                        }
                        continue;
                    }
                    Ok(Some(what)) => {
                        say_all(&format!("the card leaves a draw to the processor: {what}"));
                        // SAFETY: a pipeline lives until the program lets go
                        // of it, not before all it asked for is done.
                        let refused = unsafe { &*(whose[done] as *const Refused) };
                        refused.set(meter::count(Kind::Here, &what));
                        why = Ok(None);
                    }
                    Err(()) => drop(meter::count(Kind::Here, GONE)),
                }
                self.here(area, canvas, w);
                self.drawn[1] += 1;
                done += 1;
            }
        }
        let all: u64 = self.drawn.iter().sum();
        if all >= self.say_at {
            self.say_at = all * 2;
            say_all(&format!(
                "{} draws by the card in {} orders, {} of them here, {} never asked; \
                 pictures: {FRESH} to see what it drew, {COPIED} to copy it out",
                self.drawn[0],
                self.orders,
                self.drawn[1],
                OUTSIDE.load(Ordering::Relaxed)
            ));
        }
    }

    /// The order in the first `n` words, of `draws` draws. Counts what was
    /// done; then why the next was not, if there is a reason. An error:
    /// never again.
    fn order(
        &mut self,
        memory: &mut [u32],
        n: usize,
        draws: usize,
        done: &mut usize,
    ) -> Result<Option<String>, ()> {
        if self.off {
            return Err(());
        }
        self.orders += 1;
        let ran = (self.run)(memory, n);
        let reply = memory.first_chunk().and_then(shared::hear);
        if let Some(r) = &reply {
            *done += r.done;
            self.drawn[0] += r.done as u64;
            meter::order(r.done);
            if r.done < draws && r.why.is_empty() {
                meter::count(
                    Kind::Note,
                    "an order cut short for time, the rest asked again",
                );
            }
        }
        match (ran, reply) {
            (Err(No::Busy), None) => {
                meter::count(Kind::Note, "the card was busy, asked again");
                Ok(None)
            }
            // It took such orders at the start, and does no more.
            (Err(_), _) => {
                self.gone();
                Err(())
            }
            (Ok(()), Some(r)) => Ok((!r.why.is_empty()).then_some(r.why)),
            (Ok(()), None) => Ok(Some("no answer".into())),
        }
    }
    fn gone(&mut self) {
        if !self.off {
            say_all("the graphics card draws no more, the processor goes on");
        }
        self.off = true;
        OFF.store(true, Ordering::Relaxed);
    }

    /// One draw by the processor on pictures the card had.
    fn here(&mut self, area: &Area, c: Canvas, w: &Work) {
        let mut one = Letter::new(c);
        let _ = one.add(w);
        let (deep, marks) = (c.depths(), c.stencils());
        let mut all = vec![(c.color, c.color_words())];
        all.extend(c.depth.map(|at| (at, (deep.0 * deep.1 / 4) as usize)));
        all.extend(c.stencil.map(|at| (at, (marks.0 * marks.1 / 4) as usize)));
        let looked = w.textures.iter().map(|(t, _)| {
            let deep = sefar_3d::tiles::depths(t.width, t.height);
            let words = match t.look.depth || t.tiled {
                true => (deep.0 * deep.1 / 4) as usize,
                false => t.words(),
            };
            (t.at, words)
        });
        for (at, words) in all.iter().copied().chain(looked) {
            flush(area.at + at * 4, words * 4);
        }
        let memory = whole(area);
        let mut n = 0;
        for (to, v) in memory.iter_mut().zip(one.words()) {
            (*to, n) = (v, n + 1);
        }
        let r = self.by.run(memory, n);
        if !r.why.is_empty() {
            meter::count(Kind::Never, &r.why);
            say_all(&format!("nor does the processor: {}", r.why));
        }
        for (at, words) in all {
            flush(area.at + at * 4, words * 4);
        }
    }
}

/// What a clear changes.
#[derive(Clone, Copy, Default)]
pub struct Clear {
    pub color: Option<[f32; 4]>,
    pub depth: Option<f32>,
    pub stencil: Option<u8>,
}
/// Clear a part of what is drawn into, as a draw over all of it.
pub fn clear(into: Goal, area: sefar_3d::Area, c: &Clear) -> bool {
    static REFUSED: [Refused; 4] = [const { Refused::new() }; 4];
    static PROGRAMS: OnceLock<[Vec<u32>; 3]> = OnceLock::new();
    if !on() {
        return false;
    }
    if c.color.is_none() && c.depth.is_none() && c.stencil.is_none() {
        return true;
    }
    let all = |test| Stencil {
        test,
        fail: sefar_3d::Change::Replace,
        behind: sefar_3d::Change::Replace,
        pass: sefar_3d::Change::Replace,
    };
    let state = State {
        write: [c.color.is_some(); 4],
        depth: c.depth.map(|_| Depth {
            test: Compare::Always,
            write: true,
        }),
        stencil: c.stencil.map(|_| [all(Compare::Always); 2]),
        cull: sefar_3d::Cull::None,
        ..State::default()
    };
    let value = c.stencil.unwrap_or(0);
    let marks = Marks {
        read: 255,
        write: 255,
        value,
    };
    // Every depth between the two ends is this one, however it comes out.
    let depth = c.depth.unwrap_or(0.0).clamp(0.0, 1.0);
    let color = c.color.unwrap_or([0.0; 4]);
    let corners = [(-1.0, -1.0), (3.0, -1.0), (-1.0, 3.0f32)];
    let vertices: Vec<u8> = corners
        .iter()
        .flat_map(|(x, y)| [*x, *y, 0.5, 1.0].into_iter().chain(color))
        .flat_map(|v| v.to_le_bytes())
        .collect();
    let (w, h) = into.size();
    let one = Draw {
        topology: Topology::Triangles,
        vertices: &[],
        indices: sefar_3d::Indices::None { first: 0 },
        count: 3,
        uniforms: &[],
        textures: &[],
        viewport: (0, 0, w, h),
        scissor: Some(area),
        live: Live {
            depths: [depth; 2],
            marks: [marks; 2],
            ..Live::default()
        },
    };
    let [vertex, pixel, _] = PROGRAMS.get_or_init(sefar_3d::plain_programs);
    let kind = usize::from(c.depth.is_some()) | usize::from(c.stencil.is_some()) << 1;
    let attributes = [0, 1].map(|n| Attribute {
        location: n,
        offset: n * 16,
        format: Format::Float(4),
    });
    let left = draw(&Job {
        into,
        programs: [vertex, pixel],
        links: &[0, 1, 2, 3],
        stride: 32,
        attributes: &attributes,
        state,
        cover: Cover::default(),
        draw: &one,
        vertices: &vertices,
        order: None,
        textures: &[],
        uniforms: [Vec::new(), Vec::new()],
        refused: &REFUSED[kind],
    });
    if let Err(why) = left {
        drawn_here(why);
    }
    left.is_ok()
}

/// A picture put over a part of another, as a draw, its samples together.
/// `moved`: how far on in `from` a pixel is. `order`: what of a texel is
/// red, green, blue and opacity.
pub fn over(
    into: (&Image, u32, u32),
    area: sefar_3d::Area,
    from: &Image,
    moved: (i32, i32),
    order: [u8; 4],
) -> bool {
    static REFUSED: [Refused; 2] = [const { Refused::new() }; 2];
    static PROGRAMS: OnceLock<[Vec<u32>; 3]> = OnceLock::new();
    let (Some(at), Some(color)) = (place(from.span().0), from.color()) else {
        return false;
    };
    if from.four && !from.tiled() || core::ptr::eq(from, into.0) || gone() {
        return false;
    }
    let (w, h) = (from.layout.width, from.layout.height);
    let (pitch, lines) = sefar_3d::tiles::depths(w, h);
    let one = |sample: u32| wire::Stored {
        width: w,
        height: h,
        look: sefar_3d::Look {
            rgba: !color.blue_first,
            ..sefar_3d::Look::default()
        },
        at: at + (pitch * lines / 4 * sample) as usize,
        levels: 1,
        cube: false,
        tiled: from.four,
    };
    let textures: Vec<_> = (0..from.samples()).map(|n| (from, one(n), order)).collect();
    let (wide, high) = into.0.layout.size(into.2);
    let across = |at: u32| (at as f32 + moved.0 as f32) / w as f32;
    let down = |at: u32| (at as f32 + moved.1 as f32) / h as f32;
    let corners = [(-1.0, -1.0, 0, 0), (3.0, -1.0, 2, 0), (-1.0, 3.0f32, 0, 2)];
    let vertices: Vec<u8> = corners
        .iter()
        .flat_map(|(x, y, a, b)| [*x, *y, 0.5, 1.0, across(a * wide), down(b * high), 0.0, 1.0])
        .flat_map(|v| v.to_le_bytes())
        .collect();
    let draw_ = Draw {
        topology: Topology::Triangles,
        vertices: &[],
        indices: sefar_3d::Indices::None { first: 0 },
        count: 3,
        uniforms: &[],
        textures: &[],
        viewport: (0, 0, wide, high),
        scissor: Some(area),
        live: Live::default(),
    };
    let [vertex, one, four] = PROGRAMS.get_or_init(|| {
        let [vertex, ..] = sefar_3d::plain_programs();
        [vertex, sefar_3d::together(1), sefar_3d::together(4)]
    });
    let attributes = [0, 1].map(|n| Attribute {
        location: n,
        offset: n * 16,
        format: Format::Float(4),
    });
    let left = draw(&Job {
        into: Goal {
            color: Some(into),
            depth: None,
        },
        programs: [vertex, if from.four { four } else { one }],
        links: &[0, 1, 2, 3],
        stride: 32,
        attributes: &attributes,
        state: State::default(),
        cover: Cover::default(),
        draw: &draw_,
        vertices: &vertices,
        order: None,
        textures: &textures,
        uniforms: [Vec::new(), Vec::new()],
        refused: &REFUSED[usize::from(from.four)],
    });
    left.is_ok()
}

/// The processor's own work on pictures the card may have drawn.
pub fn copies(what: &str) {
    if on() {
        meter::count(Kind::Copy, what);
    }
}

static OFF: AtomicBool = AtomicBool::new(false);
/// How the card does, in a word, without asking for it or waiting for it.
#[cfg(any(sefar_front, test))]
pub fn state() -> &'static str {
    match AREA.get() {
        None => "unused",
        Some(None) => "none",
        Some(Some(_)) if OFF.load(Ordering::Relaxed) => "gone",
        Some(Some(_)) => "on",
    }
}
