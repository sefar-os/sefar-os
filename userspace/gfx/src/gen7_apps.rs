// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Draws for programs. What a program wants comes as words (`sefar_3d::wire`)
//! that this driver copied and checks; the picture lies in the memory it
//! shares with the driver. Each program has an address table of its own
//! (`gen7_private.rs`), and only the driver writes command lists.
//!
//! A program whose draw does not end loses the card, not the desktop; after
//! a few of those nobody but the desktop has it.
use super::{
    private::{EACH_TABLE, Space},
    three::{self, Match, More, Picture, Place, room, vertex},
    *,
};
#[path = "gen7_shared.rs"]
mod shared;

use alloc::{boxed::Box, vec, vec::Vec};
use core::fmt::Arguments;
use sefar_3d::{
    Drawn, Far, Program, Reference, Renderer, Stage, Target, cube_programs, draw_crossing,
    draw_endless, draw_endless_corners, dream_programs, picture_programs, room_programs, wire,
};

/// So many programs at once.
pub const MOST: usize = 4;
/// Their picture's memory, for `Io`: banks from this one on.
pub const FIRST_BANK: usize = 3;
/// Draws that got stuck one after the other, of all programs, until none is
/// taken any more. One that ends starts the count anew: a single program
/// that loops for ever must not take the card from all others.
const MOST_STUCK: u32 = 3;
/// Well below the time after which the kernel gives up a driver that keeps
/// the desktop waiting (500 ms).
const LIMIT_US: u64 = 50_000;

/// Several draws in one order (docs/gpu-3d-plan.md), only in a build that
/// asks for it.
const TOGETHER: bool = BUILT.together;
/// After this none of several draws is begun any more: the program sends
/// them one by one, and others get their turn between them.
const TOGETHER_US: u64 = 40_000;
/// So many of a program's programs are kept for its next order.
const KEPT: usize = 8;

/// Where a program's things are in its own table, from `OWN` on.
const TABLES: usize = 5 + (SHARED_PAGES * PAGE / EACH_TABLE) as usize;
pub(super) const WORK_AT: u32 = OWN + EACH_TABLE;
pub(super) const DEPTHS_AT: u32 = OWN + 2 * EACH_TABLE;
pub(super) const SHARED_AT: u32 = OWN + 5 * EACH_TABLE;
/// More than the kernel gives a program today: what a page needs is its
/// business (`sefar_gpu::apps`), and this driver need not change for it.
const SHARED_PAGES: u32 = (128 << 20) / PAGE;

/// Pages for `Io`: the address tables of all, the work, the depths.
pub const SPACES: usize = 1 << 20;
pub const WORK: usize = 2 << 20;
pub const DEPTHS: usize = 3 << 20;
const SPACE_PAGES: usize = private::fixed_pages(TABLES);
pub const SPACES_PAGES: usize = MOST * SPACE_PAGES;
/// Each corner may grow to twice its words when it is filled up.
const CORNER_PAGES: usize = 2 * wire::MOST_CORNERS / 1024;
pub const WORK_PAGES: usize = three::CORNERS_FROM + CORNER_PAGES;
pub const MOST_DEPTHS: usize = (3 * EACH_TABLE / PAGE) as usize;

/// Not this draw, or no draw of this program any more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum No {
    This(&'static str),
    Never(&'static str),
}

/// A pixel program and what became of it, for the next draw with it.
struct Made {
    from: Vec<u32>,
    each: usize,
    /// Which of its textures it looks up by their levels.
    small: u32,
    kernel: Done<eu::Kernel>,
    /// Where the colors of its textures come from; empty: from where they
    /// are.
    orders: Vec<[u8; 4]>,
}

/// The same for a vertex program.
struct Shaped {
    from: Vec<u32>,
    links: Vec<usize>,
    /// For points, and with so many groups of numbers at least.
    how: (bool, u32),
    program: Done<eu::vertex::Corners>,
}

struct Owner {
    who: u64,
    space: Space,
    /// Words of the shared memory.
    room: usize,
    /// The oldest first.
    made: Vec<Made>,
    shaped: Vec<Shaped>,
    /// The depths its table leads to: card address, pages.
    depths: (u32, usize),
}

#[derive(Default)]
pub struct Apps {
    /// Card addresses of `SPACES` and `WORK`.
    memory: Option<(u32, u32)>,
    owners: [Option<Owner>; MOST],
    pub(super) stuck: u32,
    /// Pixels of the largest picture that keeps nobody waiting.
    most_pixels: usize,
    /// The cube came out right this way.
    pub(super) right: bool,
    /// So did the one with pictures.
    pub(super) looks: bool,
    /// And what else a pixel program may use.
    pub(super) uses: eu::Uses,
    /// And a draw.
    pub(super) more: More,
    /// And a vertex program; none: orders with one are not taken.
    pub(super) vertices: Option<eu::Uses>,
    /// Several draws in one order came out right.
    pub(super) together: bool,
    /// So did pictures that stay in a program's memory; and how many
    /// orders for such got stuck one after the other.
    pub(super) shared: bool,
    pub(super) stuck_shared: u32,
    /// Threads for a program's draws; few again after one that did not end.
    pub(super) crew: Crew,
    /// Whose words are in the work pages.
    pub(super) last: Option<u64>,
}

/// One draw of an order, looked through: nothing about it is refused later
/// but for the room its corners take.
struct Ready<'a> {
    order: wire::Order<'a>,
    /// The depths are those the draws before left.
    keep: bool,
    /// Which of the kept programs are its own.
    made: usize,
    shaped: Option<usize>,
    elements: Vec<[u32; 2]>,
    textures: Vec<(u32, wire::Stored)>,
}

fn within(card: u64, pages: usize) -> Done<u32> {
    let end = card.checked_add(pages as u64 * 4096);
    let fits = card.is_multiple_of(4096) && card != 0 && end.is_some_and(|e| e <= 1 << 32);
    fits.then_some(card as u32).ok_or("bad memory for programs")
}

impl Engine {
    /// Whether programs may draw: all tests were right, and they still are.
    pub fn takes_programs(&self) -> bool {
        self.apps.right && self.apps.stuck < MOST_STUCK && self.works() && self.draws.is_ok()
    }

    /// Whether everything `try_apps` builds on was right.
    pub fn may_try_apps(&self) -> bool {
        self.route.is_some() && self.three && self.works() && self.draws.is_ok()
    }

    /// The bank (`Io`) of program `who`'s memory.
    pub fn bank_of(&self, who: u64) -> Option<usize> {
        let mut all = self.apps.owners.iter();
        let slot = all.position(|o| o.as_ref().is_some_and(|o| o.who == who))?;
        Some(FIRST_BANK + slot)
    }

    /// A new program with `bytes` of memory the card finds at `card`.
    /// Returns its bank.
    pub fn admit(&mut self, io: &mut impl Io, who: u64, card: u64, bytes: u64) -> Done<usize> {
        let (spaces, _) = self.apps.memory.ok_or("no memory for programs")?;
        let route = self.route.ok_or("programs cannot be kept apart")?;
        let pages = u32::try_from(bytes / 4096).unwrap_or(u32::MAX);
        if pages == 0 || pages > SHARED_PAGES || self.bank_of(who).is_some() {
            return Err("bad memory of a program");
        }
        let card = within(card, pages as usize)?;
        let mut all = self.apps.owners.iter();
        let slot = all.position(Option::is_none).ok_or("too many programs")?;
        let (first, at) = (
            slot * SPACE_PAGES,
            spaces + (slot * SPACE_PAGES) as u32 * PAGE,
        );
        let space = Space::new(io, slot as u32, SPACES + first, at, TABLES)?.with(route);
        space.map(io, SHARED_AT, card, pages);
        self.apps.owners[slot] = Some(Owner {
            who,
            space,
            room: pages as usize * 1024,
            made: Vec::new(),
            shaped: Vec::new(),
            depths: (0, 0),
        });
        Ok(FIRST_BANK + slot)
    }

    /// Its memory may go: nothing of the card's leads there any more.
    pub fn dismiss(&mut self, io: &mut impl Io, who: u64) {
        if !self.left_alone(io)
            && let Some(bank) = self.bank_of(who)
            && let Some(o) = self.apps.owners[bank - FIRST_BANK].take()
        {
            self.apps.last = None;
            o.space.close(io, self.nowhere());
            if self.apps.owners.iter().all(Option::is_none) {
                self.slow_down(io);
            }
        }
    }

    /// Carry out an order of `who`: `words` are the driver's own copy.
    pub fn draw_order(&mut self, io: &mut impl Io, who: u64, words: &[u32]) -> Result<(), No> {
        let bank = self.bank_of(who).ok_or(No::Never("an unknown program"))?;
        let slot = bank - FIRST_BANK;
        // Out of the list during the draw, which needs all of the engine.
        let mut o = self.apps.owners[slot].take().ok_or(No::Never("no table"))?;
        self.hurry(io);
        let done = self.draw_for(io, bank, &mut o, words);
        self.apps.owners[slot] = Some(o);
        done
    }

    fn draw_for(
        &mut self,
        io: &mut impl Io,
        bank: usize,
        o: &mut Owner,
        words: &[u32],
    ) -> Result<(), No> {
        if words.first() == Some(&sefar_3d::shared::SHARED) {
            return self.draw_shared(io, bank, o, words);
        }
        let all = wire::read_all(words, o.room).map_err(No::This)?;
        if words.first() == Some(&wire::TOGETHER) && !(TOGETHER && self.apps.together) {
            return Err(No::This("several draws at once"));
        }
        let began = io.now();
        o.made.drain(..o.made.len().saturating_sub(KEPT));
        o.shaped.drain(..o.shaped.len().saturating_sub(KEPT));
        let mut ready: Vec<Ready> = Vec::with_capacity(all.len());
        for (order, keep) in all {
            if !ready.is_empty() && io.now().wrapping_sub(began) >= TOGETHER_US {
                return Err(No::This("too much for one order"));
            }
            ready.push(self.look_through(o, order, keep)?);
        }
        let first = &ready[0].order;
        let (w, h, at) = (first.width, first.height, first.picture as u32);
        if ready.iter().any(|r| r.order.state.depth.is_some()) {
            let pages = three::depth_pages(w, h);
            let card = io.depths(pages).ok_or(No::This("no memory for depths"))?;
            if o.depths != (card, pages) {
                let card = within(card.into(), pages).map_err(No::This)?;
                o.space.map(io, DEPTHS_AT, card, pages as u32);
                o.depths = (card, pages);
            }
        }
        let (_, work) = self
            .apps
            .memory
            .ok_or(No::Never("no memory for programs"))?;
        self.apps.last = Some(o.who);
        o.space.map(io, WORK_AT, work, WORK_PAGES as u32);
        let place = Place {
            work: WORK,
            work_at: WORK_AT,
            corner_pages: CORNER_PAGES,
            depths: DEPTHS,
            depths_at: DEPTHS_AT,
            stencils: None,
            colors_at: SHARED_AT + at * 4,
            pitch: w,
            rgba: false,
            w,
            h,
            four: None,
        };
        let pictures = ready.iter().map(|r| {
            let order = &r.order;
            let vertices = match (&order.vertices, r.shaped) {
                (Some(v), Some(n)) => Some(three::Vertices {
                    program: o.shaped[n].program.as_ref().map_err(|why| *why)?,
                    elements: &r.elements,
                    stride: v.stride,
                    order: Some(v.order),
                    there: None,
                    uniforms: &v.uniforms,
                }),
                _ => None,
            };
            let cleared = (!r.keep).then_some(order.cleared);
            Ok(Picture {
                place,
                state: &order.state,
                live: sefar_3d::Live::default(),
                topology: sefar_3d::Topology::Triangles,
                depth: order.state.depth.map(|d| (d, cleared)),
                kernel: o.made[r.made].kernel.as_ref().map_err(|why| *why)?,
                each: order.each,
                corners: order.corners,
                vertices,
                textures: &r.textures,
                uniforms: &order.uniforms,
                turned: false,
                flat: false,
                near: self.near,
                crew: self.apps.crew,
                part: order.part,
            })
        });
        let pictures = pictures.collect::<Done<Vec<_>>>().map_err(No::This)?;
        let mut triangles = pictures[0].prepare(io).map_err(No::This)?;

        // The picture's pages, whole: lines of 4096 bytes.
        let bytes = w * h * 4;
        let r = Rect {
            x: 0,
            y: at / 1024,
            w: 1024,
            h: bytes.div_ceil(PAGE),
        };
        // Each texture once, whoever has it.
        let mut texels: Vec<(usize, usize)> = Vec::new();
        for t in ready.iter().flat_map(|r| &r.order.textures) {
            if !texels.contains(&(t.at, t.words())) {
                texels.push((t.at, t.words()));
            }
        }
        let ring = Ring {
            limit_us: LIMIT_US,
            ..DRAW
        };
        let (before, crew) = (self.restarts, self.apps.crew);
        let mut refused = None;
        let done = self.inside(io, ring, o.space, |e, io, ring| {
            // Out of the CPU's caches before, and forgotten after.
            e.flush(io, bank, PAGE, r);
            for &(at, words) in &texels {
                let r = Rect {
                    x: 0,
                    y: at as u32 / 1024,
                    w: 1024,
                    h: words.div_ceil(1024) as u32,
                };
                e.flush(io, bank, PAGE, r);
            }
            // One list for each draw, each as if it were the only one: the
            // card sees nothing it does not know from single orders.
            let ahead = e.ahead.take();
            for (n, picture) in pictures.iter().enumerate() {
                if n != 0 {
                    if io.now().wrapping_sub(began) >= TOGETHER_US {
                        refused = Some("too much for one order");
                        break;
                    }
                    match picture.prepare(io) {
                        Ok(count) => triangles = count,
                        Err(why) => {
                            refused = Some(why);
                            break;
                        }
                    }
                }
                may_draw(io)?;
                let serial = e.next()?;
                let words = picture.put(io, ahead, serial);
                let done = ring.run(io, words, serial, &mut e.now);
                if done.is_err() {
                    io.tell(
                        Step::Restart,
                        format_args!(
                            "it was a program's: {w} x {h}, {} corners, {} textures, {words} words, draw {} of {}; threads: {crew}",
                            triangles * 3,
                            picture.textures.len(),
                            n + 1,
                            pictures.len()
                        ),
                    );
                }
                done?;
            }
            e.flush(io, bank, PAGE, r);
            Ok(())
        });
        self.count(3);
        if done.is_ok() {
            self.apps.stuck = 0;
        }
        done.map_err(|why| {
            self.apps.stuck += 1;
            // Whatever it was, fewer threads are the safer ones.
            self.apps.crew = Crew::FEW;
            self.not_so_fast(io);
            // Not the desktop's fault, so not from what it has left.
            if self.works() {
                self.restarts = before;
            }
            No::Never(why)
        })?;
        refused.map_or(Ok(()), |why| Err(No::This(why)))
    }

    /// Whether the card can do this draw, and its programs, made now unless
    /// `o` has them from before.
    fn look_through<'a>(
        &self,
        o: &mut Owner,
        order: wire::Order<'a>,
        keep: bool,
    ) -> Result<Ready<'a>, No> {
        let more = More::asked(&order.state, order.part.is_some(), &order.textures);
        if let Some(what) = more.beyond(self.apps.more) {
            return Err(No::This(what));
        }
        if !order.textures.is_empty() && !self.apps.looks {
            return Err(No::This("textures"));
        }
        let (mut shaped, mut elements) = (None, Vec::new());
        if let Some(v) = &order.vertices {
            let right = self.apps.vertices.filter(|_| vertex::VERTICES);
            let right = right.ok_or(No::This("a vertex program"))?;
            let same =
                |s: &Shaped| s.how == (false, 0) && s.links == v.links && s.from == v.program;
            let n = o.shaped.iter().position(same).unwrap_or_else(|| {
                o.shaped.push(Shaped {
                    from: v.program.to_vec(),
                    links: v.links.clone(),
                    how: (false, 0),
                    program: compile_vertex(v.program, &v.links, (false, 0)),
                });
                o.shaped.len() - 1
            });
            let program = o.shaped[n].program.as_ref();
            let program = program.map_err(|why| No::This(why))?;
            if program.kernel.buffers as usize != v.uniforms.len() {
                return Err(No::This("other uniform numbers than the program takes"));
            }
            if let Some(what) = program.kernel.uses.beyond(right) {
                return Err(No::This(what));
            }
            (shaped, elements) = (Some(n), vertex::elements(program, &v.attributes));
        }
        if order.width as usize * order.height as usize > self.apps.most_pixels {
            return Err(No::This("a picture this large"));
        }
        let looks = order.textures.iter().zip(0..);
        let small = looks.fold(0, |all, (t, n)| {
            all | u32::from(t.look.small.is_some()) << n
        });
        let same = |m: &Made| {
            (m.each, m.small) == (order.each, small)
                && m.orders.is_empty()
                && m.from == order.program
        };
        let made = o.made.iter().position(same).unwrap_or_else(|| {
            o.made.push(Made {
                from: order.program.to_vec(),
                each: order.each,
                small,
                kernel: compile(order.program, Some(order.each), small, &[]),
                orders: Vec::new(),
            });
            o.made.len() - 1
        });
        let kernel = o.made[made].kernel.as_ref();
        let kernel = kernel.map_err(|why| No::This(why))?;
        if kernel.textures as usize != order.textures.len() {
            return Err(No::This("other textures than the program takes"));
        }
        let cubes = order.textures.iter().zip(0..);
        if kernel.cubes != cubes.fold(0, |all, (t, n)| all | u32::from(t.cube) << n) {
            return Err(No::This("another kind of texture than the program takes"));
        }
        if kernel.buffers as usize != order.uniforms.len() {
            return Err(No::This("other uniform numbers than the program takes"));
        }
        if let Some(what) = kernel.uses.beyond(self.apps.uses) {
            return Err(No::This(what));
        }
        let textures = (order.textures.iter())
            .map(|t| (SHARED_AT + t.at as u32 * 4, *t))
            .collect();
        Ok(Ready {
            order,
            keep,
            made,
            shaped,
            elements,
            textures,
        })
    }

    /// Two programs draw the cube, in sizes no other test has, each into its
    /// own memory, and one the largest there may be. `memory`: card addresses
    /// of `SPACES_PAGES` and `WORK_PAGES` pages; `shared`: of pieces of
    /// `TEST_BYTES`, which are at `open(bank, which)` for the CPU. Says
    /// whether programs may draw.
    pub fn try_apps<D: Io>(
        &mut self,
        io: &mut D,
        memory: [u64; 2],
        shared: [u64; 3],
        open: impl Fn(&mut D, usize, usize),
        say: &mut dyn FnMut(Arguments),
    ) -> Done<bool> {
        if !self.may_try_apps() {
            return Err("not all it needs was right");
        }
        let spaces = within(memory[0], SPACES_PAGES)?;
        self.apps.memory = Some((spaces, within(memory[1], WORK_PAGES)?));
        self.apps.most_pixels = wire::MOST_PIXELS;
        // The CPU works the corners out until the card has shown it can.
        self.apps.vertices = None;
        self.apps.together = false;
        self.apps.shared = false;
        self.apps.crew = Crew::FEW;
        let mut right = self.cubes(io, shared, &open, say);
        if right == Ok(true) {
            right = self.largest(io, shared[2], &open, say);
        }
        // Without this, or if it fails, only what has textures is refused.
        if right == Ok(true) && self.looks {
            begins(io, format_args!("two programs, with textures"));
            self.apps.looks = true;
            let sides = [
                (0, Side::Picture),
                (1, Side::Negative),
                (0, Side::Negative),
                (1, Side::Picture),
            ];
            self.apps.looks = self.several(io, shared, &open, say, &sides, ONE) == Ok(true);
        }
        // The same for all else; and a loop without an end must cost its
        // own program the card and nobody else anything.
        if right == Ok(true) && self.uses != eu::Uses::default() {
            begins(io, format_args!("two programs, with more in them"));
            self.apps.uses = self.uses;
            let sides = [
                (0, Side::Dream(1.1)),
                (1, Side::Dream(4.0)),
                (0, Side::Dream(2.6)),
                (1, Side::Dream(1.1)),
            ];
            let whole = Program::new(&dream_programs()[1], Stage::Fragment);
            let whole = whole.and_then(|p| eu::compile(&p))?.uses;
            if whole.beyond(self.uses).is_some() {
                // It takes this picture to see that no program gets the
                // numbers of another.
                self.apps.uses.uniforms = false;
            } else if self.several(io, shared, &open, say, &sides, ONE) != Ok(true) {
                self.apps.uses = eu::Uses::default();
            }
            if self.apps.uses.ways && self.for_ever(io, shared, &open, say, false) != Ok(true) {
                self.apps.uses.ways = false;
            }
        }
        // And for what else a draw may have: a room with all that is right.
        if right == Ok(true) && self.apps.looks && self.more != More::default() {
            begins(io, format_args!("two programs, a whole room"));
            self.apps.more = self.more;
            let parts = parts_with(self.apps.uses, self.more)?;
            let bare = room::Parts {
                corner: false,
                ..parts
            };
            let sides = [
                (0, Side::Room(parts, 1.1)),
                (1, Side::Room(parts, 4.0)),
                (0, Side::Room(bare, 2.6)),
                (1, Side::Room(parts, 1.1)),
            ];
            let some = parts.floor || parts.sky || parts.glass;
            if !some || self.several(io, shared, &open, say, &sides, ONE) != Ok(true) {
                self.apps.more = More::default();
            }
        }
        // And with corners the card works out.
        if right == Ok(true) && vertex::VERTICES && self.vertices.is_some() {
            begins(io, format_args!("two programs, corners by the card"));
            self.apps.vertices = self.vertices;
            let parts = parts_with(self.apps.uses, self.apps.more)?;
            let some = self.apps.looks && (parts.floor || parts.sky || parts.glass);
            let room = |time| match some {
                true => Side::Room(parts, time),
                false => Side::Plain,
            };
            let sides = [
                (0, Side::Plain),
                (1, room(1.1)),
                (0, room(4.0)),
                (1, Side::Plain),
            ];
            if self.several(io, shared, &open, say, &sides, RAW) != Ok(true) {
                self.apps.vertices = None;
            }
            if let Some(uses) = &mut self.apps.vertices
                && uses.ways
            {
                uses.ways = false;
                if self.for_ever(io, shared, &open, say, true) == Ok(true) {
                    self.apps.vertices = self.vertices;
                }
            }
        }
        // And several draws in one order, with the depths the ones before
        // left: that is all that is new about it.
        if right == Ok(true) && TOGETHER {
            begins(io, format_args!("several draws in one order"));
            self.apps.together = true;
            let parts = parts_with(self.apps.uses, self.apps.more)?;
            let room = |time| match self.apps.looks && (parts.floor || parts.sky) {
                true => Side::Room(parts, time),
                false => Side::Crossing,
            };
            let sides = [
                (0, Side::Crossing),
                (1, room(1.1)),
                (0, room(4.0)),
                (1, Side::Crossing),
            ];
            let how = Asked {
                raw: self.apps.vertices.is_some_and(|v| v.uniforms),
                together: true,
            };
            self.apps.together = self.several(io, shared, &open, say, &sides, how) == Ok(true);
        }
        // And with pictures that stay in the program's memory.
        if right == Ok(true) && TOGETHER && self.apps.vertices.is_some() && self.rest.any() {
            begins(io, format_args!("pictures in shared memory"));
            (0..3).for_each(|who| self.dismiss(io, who));
            if let Ok(bank) = self.admit(io, 1, shared[1], TEST_BYTES[1]) {
                open(io, bank, 1);
                (self.apps.shared, self.apps.stuck_shared) = (true, 0);
                self.apps.shared = self.try_shared(io, bank, say) == Ok(true);
            }
        }
        // And all of it with more threads, for pages above all.
        if right == Ok(true)
            && threads::MORE
            && self.apps.shared
            && self.try_crew(io, shared, &open, say).is_err()
        {
            right = Ok(false);
        }
        if right == Ok(true)
            && clock::ASK
            && self.apps.shared
            && self.try_pace(io, shared, &open, say).is_err()
        {
            right = Ok(false);
        }
        // And pages with smooth edges. Nothing else is lost by it.
        if right == Ok(true) && BUILT.four && self.apps.shared {
            begins(io, format_args!("four samples a pixel"));
            (0..3).for_each(|who| self.dismiss(io, who));
            if let Ok(bank) = self.admit(io, 1, shared[1], TEST_BYTES[1]) {
                open(io, bank, 1);
                self.try_four(io, bank, say);
            }
        }
        (0..3).for_each(|who| self.dismiss(io, who));
        // The desktop's own drawing after all that.
        if self.works() {
            self.draws = awake(io, |io| self.test_draw(io)).or_else(|_| self.recover(io, DRAW));
        }
        if !self.works() || self.draws.is_err() {
            return Err("an engine got stuck");
        }
        self.apps.stuck = 0;
        self.apps.right = right?;
        Ok(self.apps.right)
    }

    pub(super) fn cubes<D: Io>(
        &mut self,
        io: &mut D,
        shared: [u64; 3],
        open: &impl Fn(&mut D, usize, usize),
        say: &mut dyn FnMut(Arguments),
    ) -> Done<bool> {
        let mut banks = [0; 2];
        for (n, (w, h)) in TEST_SIZES.into_iter().enumerate() {
            // Then others in their places, with the memory the other way
            // round: no address of the first two may be left in the card.
            if n % 2 == 0 {
                for (who, bank) in banks.iter_mut().enumerate() {
                    self.dismiss(io, who as u64);
                    let which = (who + n / 2) % 2;
                    *bank = self.admit(io, who as u64, shared[which], TEST_BYTES[which])?;
                    open(io, *bank, which);
                }
            }
            let (mine, other) = (banks[n % 2], Some(banks[1 - n % 2]));
            let result = self.cube_for(io, n as u64 % 2, mine, other, (w, h), Side::Plain, ONE);
            match result {
                Ok((m, us)) if m.good() => say(format_args!(
                    "programs: a cube of {w}x{h}: right (worst {}, moved {}), {us} us with everything",
                    m.worst, m.moved
                )),
                Ok((m, _)) => say(format_args!(
                    "programs: a cube of {w}x{h}: WRONG, {} pixels, first {:x?}",
                    m.wrong, m.first
                )),
                Err(why) => say(format_args!("programs: a cube of {w}x{h}: FAILED, {why}")),
            }
            if !matches!(result, Ok((m, _)) if m.good()) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Two programs with a texture or uniform numbers each at one address of
    /// their own, which then are others: the card may keep neither the other
    /// program's nor those from before.
    pub(super) fn several<D: Io>(
        &mut self,
        io: &mut D,
        shared: [u64; 3],
        open: &impl Fn(&mut D, usize, usize),
        say: &mut dyn FnMut(Arguments),
        sides: &[(usize, Side)],
        how: Asked,
    ) -> Done<bool> {
        (0..3).for_each(|who| self.dismiss(io, who));
        let mut banks = [0; 2];
        for (who, bank) in banks.iter_mut().enumerate() {
            *bank = self.admit(io, who as u64, shared[who], TEST_BYTES[who])?;
            open(io, *bank, who);
        }
        for &(who, side) in sides {
            let other = Some(banks[1 - who]);
            let size = match side {
                // Many draws, one after the other.
                Side::Room(..) => (180, 132),
                _ => (300, 200),
            };
            let result = self.cube_for(io, who as u64, banks[who], other, size, side, how);
            match result {
                Ok((m, us)) => say(format_args!(
                    "programs: {side:?}{} of program {who}: {} (worst {}, moved {}, wrong {}), {us} us with everything",
                    how.name(),
                    if m.good() { "right" } else { "WRONG" },
                    m.worst,
                    m.moved,
                    m.wrong
                )),
                Err(why) => say(format_args!("programs: {side:?}: FAILED, {why}")),
            }
            if !result?.0.good() {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// One program loops for ever. It loses the card; the other one, whose
    /// memory lies beside, draws on.
    pub(super) fn for_ever<D: Io>(
        &mut self,
        io: &mut D,
        shared: [u64; 3],
        open: &impl Fn(&mut D, usize, usize),
        say: &mut dyn FnMut(Arguments),
        raw: bool,
    ) -> Done<bool> {
        (0..3).for_each(|who| self.dismiss(io, who));
        let mut banks = [0; 2];
        for (who, bank) in banks.iter_mut().enumerate() {
            *bank = self.admit(io, who as u64, shared[who], TEST_BYTES[who])?;
            open(io, *bank, who);
        }
        let (order, words) = endless(raw)?;
        let start = io.now();
        for (i, v) in order.iter().enumerate() {
            io.poke(banks[0], i, *v);
        }
        // Whatever numbers the card finds for it, it goes on.
        let known = (self.apps.uses, self.apps.vertices);
        self.apps.uses = eu::Uses::default().not();
        self.apps.vertices = raw.then_some(self.apps.uses);
        let ended = matches!(self.draw_order(io, 0, &order[..words]), Err(No::Never(_)));
        let us = io.now().wrapping_sub(start);
        (self.apps.uses, self.apps.vertices) = known;
        self.dismiss(io, 0);
        let after = match self.works() {
            true => self.cube_for(
                io,
                1,
                banks[1],
                Some(banks[0]),
                (300, 200),
                Side::Plain,
                ONE,
            ),
            false => Err("the engine did not come back"),
        };
        let good = ended && matches!(after, Ok((m, _)) if m.good());
        say(format_args!(
            "programs: a loop without an end{}: {} after {us} us, {}",
            if raw { " for corners" } else { "" },
            if ended { "stopped" } else { "NOT stopped" },
            match after {
                Ok((m, _)) if m.good() => "the next one is right",
                Ok(_) => "the next one is WRONG",
                Err(why) => why,
            }
        ));
        Ok(good)
    }

    /// The largest picture: right, and how long it keeps all others waiting.
    fn largest<D: Io>(
        &mut self,
        io: &mut D,
        shared: u64,
        open: &impl Fn(&mut D, usize, usize),
        say: &mut dyn FnMut(Arguments),
    ) -> Done<bool> {
        self.dismiss(io, 0);
        let bank = self.admit(io, 2, shared, TEST_BYTES[2])?;
        open(io, bank, 2);
        let (w, h) = LARGE;
        let (m, us) = match self.cube_for(io, 2, bank, None, LARGE, Side::Plain, ONE) {
            Ok(done) => done,
            Err(why) => {
                say(format_args!("programs: a cube of {w}x{h}: FAILED, {why}"));
                return Ok(false);
            }
        };
        let pixels = (w * h) as usize;
        if us > WAIT_US {
            self.apps.most_pixels = (pixels as u64 * WAIT_US / us) as usize;
        }
        say(format_args!(
            "programs: a cube of {w}x{h}: {} (worst {}, moved {}, wrong {}), {us} us with \
             everything; pictures up to {} pixels",
            if m.good() { "right" } else { "WRONG" },
            m.worst,
            m.moved,
            m.wrong,
            self.apps.most_pixels
        ));
        Ok(m.good())
    }

    /// A program's side and this one's, in one place. Returns the picture
    /// beside the reference's, and how long the driver took.
    #[allow(clippy::too_many_arguments)]
    fn cube_for<D: Io>(
        &mut self,
        io: &mut D,
        who: u64,
        mine: usize,
        other: Option<usize>,
        size: (u32, u32),
        side: Side,
        how: Asked,
    ) -> Done<(Match, u64)> {
        let words = TEST_BYTES[usize::from(other.is_none()) * 2] as usize / 4;
        // Out to memory, or the CPU would only see its own copy later.
        if let Some(other) = other {
            (0..words).for_each(|i| io.poke(other, i, GUARD));
        }
        let whole = Rect {
            x: 0,
            y: 0,
            w: 1024,
            h: words as u32 / 1024,
        };
        if let Some(other) = other {
            io.flush(other, PAGE, whole);
        }
        let want = cube(&mut Reference, size, side)?;
        let (got, us) = self.by_the_card(io, who, mine, words, size, side, how)?;
        if other.is_some_and(|o| (0..words).any(|i| io.peek(o, i) != GUARD)) {
            return Err("a program CHANGED another's memory");
        }
        Ok((Match::new(&got, &want, size.0 as usize), us))
    }

    /// The card's picture alone. `words`: of the program's memory.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn by_the_card<D: Io>(
        &mut self,
        io: &mut D,
        who: u64,
        mine: usize,
        words: usize,
        size: (u32, u32),
        side: Side,
        how: Asked,
    ) -> Done<(Vec<u32>, u64)> {
        let mut own = vec![0u32; words];
        let (mut why, mut us) = (Err("it was not asked"), 0);
        let mut far = Far::new(&mut own, |own, n| {
            own.iter()
                .enumerate()
                .for_each(|(i, &v)| io.poke(mine, i, v));
            let start = io.now();
            let done = self.draw_order(io, who, &own[..n]);
            us += io.now().wrapping_sub(start);
            own.iter_mut()
                .enumerate()
                .for_each(|(i, v)| *v = io.peek(mine, i));
            why = done.map_err(|e| match e {
                No::This(why) | No::Never(why) => why,
            });
            done.map_err(|_| wire::Fail::Gone)
        })
        .forget_depths();
        if !how.raw {
            far = far.finished_corners();
        }
        if how.together {
            far = far.together();
        }
        let got = cube(&mut far, size, side)?;
        let (drew, whole, at_once) = (far.drew, far.whole, far.at_once);
        drop(far);
        why?;
        if drew[1] != 0
            || whole != if how.raw { drew[0] } else { 0 }
            || at_once != u64::from(how.together)
        {
            return Err("not the card's own work");
        }
        Ok((got, us))
    }
}

/// Not square, and lines that end inside a tile of depths.
const TEST_SIZES: [(u32, u32); 4] = [(417, 311), (240, 240), (130, 397), (300, 77)];
/// As many pixels as an order may have; the tests on other computers have
/// no time for that.
const LARGE: (u32, u32) = if cfg!(test) { (640, 480) } else { (2048, 1024) };
pub const TEST_BYTES: [u64; 3] = [
    1 << 20,
    1 << 20,
    (LARGE.0 as u64 * LARGE.1 as u64 * 4) + (64 << 10),
];
/// An order may take this long, everything together. The kernel stops a
/// driver that keeps the desktop waiting for 500 ms.
const WAIT_US: u64 = 100_000;

/// How a test asks for its picture.
#[derive(Clone, Copy)]
pub(super) struct Asked {
    /// The card has to work the corners out.
    pub raw: bool,
    /// All draws are one order.
    pub together: bool,
}
pub(super) const ONE: Asked = Asked {
    raw: false,
    together: false,
};
pub(super) const RAW: Asked = Asked { raw: true, ..ONE };
impl Asked {
    fn name(self) -> &'static str {
        match (self.raw, self.together) {
            (false, false) => "",
            (true, false) => " with its own corners",
            (false, true) => " in one order",
            (true, true) => " with its own corners in one order",
        }
    }
}

/// What is on the sides of a test cube.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Side {
    Plain,
    Picture,
    Negative,
    /// Worked out for each pixel: which picture.
    Dream(f32),
    /// Not a cube alone: what of it, and when.
    Room(room::Parts, f32),
    /// No cube: sheets that go through each other.
    Crossing,
}

/// What of the room a card can draw that has this right.
pub(super) fn parts_with(uses: eu::Uses, more: More) -> Done<room::Parts> {
    let programs = room_programs();
    // The programs for the sky and what mirrors it; the floor; glass.
    let mut can = [true; 5];
    for n in 1..5 {
        let p = Program::new(&programs[n], Stage::Fragment)?;
        let small = u32::from(n != 4 && (n == 2 || more.cube_levels));
        can[n] = (eu::compile_for(&p, small)?.uses).beyond(uses).is_none();
    }
    Ok(room::Parts {
        floor: more.levels && can[2],
        sky: more.cubes && can[1] && can[3],
        levels: more.cube_levels,
        glass: more.mixes && can[4],
        corner: more.parts,
    })
}

pub(super) fn cube(by: &mut dyn Renderer, (w, h): (u32, u32), side: Side) -> Done<Vec<u32>> {
    let pixels = (w * h) as usize;
    let (mut color, mut depth) = (vec![0xff10_1820; pixels], vec![1.0; pixels]);
    let mut to = Target {
        width: w,
        height: h,
        pitch: w,
        color: &mut color,
        depth: Some(&mut depth),
        stencil: None,
    };
    if side == Side::Crossing {
        return draw_crossing(by, (w, h));
    }
    if let Side::Room(parts, time) = side {
        let room = room::Room::new(&room_programs(), parts)?;
        room.draw(by, &mut to, (0.6, 0.45), time)?;
        return Ok(color);
    }
    let [vertex, pixel] = match side {
        Side::Plain => cube_programs(),
        Side::Dream(_) => dream_programs(),
        _ => picture_programs(),
    };
    let mut scene = three::scene::Scene::new(&vertex, &pixel)?;
    if side == Side::Negative {
        scene.picture.iter_mut().for_each(|t| *t ^= 0xff_ffff);
    }
    if let Side::Dream(which) = side {
        (scene.dream, scene.steps) = (which, three::FEW);
    }
    let _: Drawn = scene.draw(by, &mut to, (0.6, 0.45), 0xff10_1820)?;
    Ok(color)
}

/// An order that never ends, as a program would send it: the memory and
/// how many words count.
pub(super) fn endless(corners: bool) -> Done<(Vec<u32>, usize)> {
    let mut own = vec![0; wire::room(64, 48) as usize / 4];
    let mut words = 0;
    let mut far = Far::new(&mut own, |_, n| {
        words = n;
        Ok(())
    });
    if corners {
        draw_endless_corners(&mut far)?;
    } else {
        far = far.finished_corners();
        draw_endless(&mut far)?;
    }
    drop(far);
    if corners {
        // Only the corners' may go on: with this number the pixels' ends at
        // once. It is the last before the other program, the three corners'
        // numbers and the one number for that.
        let order = wire::read(&own[..words], own.len())?;
        let program = order.vertices.ok_or("no vertices")?.program.len();
        own[words - program - 5] = 1;
    }
    Ok((own, words))
}

/// A program's pixel program, which may be anything at all.
fn compile(words: &[u32], each: Option<usize>, small: u32, orders: &[[u8; 4]]) -> Done<eu::Kernel> {
    let p = Program::new(words, Stage::Fragment)?;
    if each.is_some_and(|each| p.inputs.len() + 4 != each) {
        return Err("other numbers than the program takes");
    }
    let steps: usize = p.blocks.iter().map(|b| b.ops.len()).sum();
    if steps > MOST_STEPS {
        return Err("a program this long");
    }
    let kernel = eu::compile_for(&p.swizzled(orders), small)?;
    if kernel.words.len() > three::MOST_CODE {
        return Err("a program this long");
    }
    Ok(kernel)
}
fn compile_vertex(
    words: &[u32],
    links: &[usize],
    (points, groups): (bool, u32),
) -> Done<eu::vertex::Corners> {
    let p = Program::new(words, Stage::Vertex)?;
    let steps: usize = p.blocks.iter().map(|b| b.ops.len()).sum();
    if steps > MOST_STEPS {
        return Err("a program this long");
    }
    eu::vertex::compile_for(&p, links, points, groups)
}
/// More never fit: each is at least one instruction of four words, but for
/// copies of constants.
const MOST_STEPS: usize = 2048;
const _: () = assert!(MOST_DEPTHS * 1024 >= wire::MOST_PIXELS + 31 * 2 * wire::MOST_SIDE as usize);
