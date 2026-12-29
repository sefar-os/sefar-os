// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Orders of the seventh version (`sefar_3d::shared`): the pictures stay in
//! the program's memory, and an order only says where. Everything it names
//! was checked to lie there; what else the card could be led to is the
//! program's own memory or a blank page (`gen7_private.rs`), never
//! another's.
//!
//! What such an order draws on the way is not seen before its end, so the
//! draws that are done stay done: the answer says how many.
use super::super::three::{
    Vertices,
    rest::{
        self, Rest,
        four::{self, Told},
    },
};
use super::*;
use sefar_3d::{
    Factor, Offset, Topology,
    shared::{self, Canvas, Work},
};

/// A page's program may be slow without being endless. Below the time after
/// which the kernel gives the driver up, together with `TOGETHER_US`.
const PATIENCE_US: u64 = 200_000;
/// Programs kept for the next order.
const KEPT: usize = 64;

/// What of the start's pictures ([`rest`]) a draw needs right.
fn needs(w: &Work) -> [bool; rest::NAMES.len()] {
    let mut all = [false; rest::NAMES.len()];
    let mixes = w.state.blend.iter().any(|b| {
        let ((a, _, b), (c, _, d)) = (b.color, b.alpha);
        [a, b, c, d].into_iter().any(|f| {
            use Factor::*;
            matches!(f, Given | LessGiven | GivenAlpha | LessGivenAlpha | Room)
        })
    });
    let deep = w.state.depth.is_some();
    all[rest::DEPTHS_STAY] = deep;
    all[rest::STENCILS] = w.state.stencil.is_some();
    all[rest::RANGE] = deep && w.live.depths != [0.0, 1.0];
    all[rest::GIVEN_COLORS] = mixes;
    all[rest::MOVED] = deep && w.live.offset != Offset::default();
    all[rest::STRIPS] = matches!(w.topology, Topology::Strip | Topology::Fan);
    all[rest::LINES] = matches!(w.topology, Topology::Lines | Topology::LineStrip);
    all[rest::POINTS] = w.topology == Topology::Points;
    all[rest::LOOKS] = w.textures.iter().any(|t| t.0.look.depth);
    all
}

/// A draw that is looked through.
struct Ready<'a> {
    work: Work<'a>,
    made: usize,
    shaped: usize,
    elements: Vec<[u32; 2]>,
    textures: Vec<(u32, wire::Stored)>,
}

impl Engine {
    pub(super) fn draw_shared(
        &mut self,
        io: &mut impl Io,
        bank: usize,
        o: &mut Owner,
        words: &[u32],
    ) -> Result<(), No> {
        if !self.apps.shared {
            return Err(No::This("pictures that stay with their program"));
        }
        let (mut done, mut why) = (0, "");
        let mut ended = Ok(());
        match shared::read(words, o.room) {
            Ok(None) => (),
            Ok(Some((canvas, works))) => {
                (done, why, ended) = self.draw_works(io, o, canvas, works);
            }
            Err(what) => why = what,
        }
        let most = self.apps.most_pixels as u32;
        let four = self.rest.four.told();
        let answer = shared::reply(done, self.rest.tiles.turned, four, most, why);
        let line = Rect {
            x: 0,
            y: 0,
            w: shared::REPLY as u32,
            h: 1,
        };
        for (n, v) in answer.into_iter().enumerate() {
            io.poke(bank, n, v);
        }
        io.flush(bank, PAGE, line);
        ended
    }

    /// How many are done, why the next one is not, and whether the card
    /// goes on.
    fn draw_works(
        &mut self,
        io: &mut impl Io,
        o: &mut Owner,
        c: Canvas,
        works: Vec<Work>,
    ) -> (usize, &'static str, Result<(), No>) {
        let began = io.now();
        if c.turned != self.rest.tiles.turned {
            return (0, "depths that lie another way", Ok(()));
        }
        if c.four.is_some() && c.four != self.rest.four.told() {
            return (0, four::NAMES[four::EDGES], Ok(()));
        }
        if c.width as usize * c.height as usize > self.apps.most_pixels {
            return (0, "a picture this large", Ok(()));
        }
        let Some((_, work)) = self.apps.memory else {
            return (0, "", Err(No::Never("no memory for programs")));
        };
        o.made.drain(..o.made.len().saturating_sub(KEPT));
        o.shaped.drain(..o.shaped.len().saturating_sub(KEPT));
        let late = |io: &mut _| Io::now(io).wrapping_sub(began) >= TOGETHER_US;
        let (count, mut why) = (works.len(), "");
        let mut ready = Vec::with_capacity(count);
        for w in works {
            // One is always tried, or a program that takes long to
            // translate would never be drawn.
            if !ready.is_empty() && late(io) {
                break;
            }
            match self.look_at(o, w, c.four.is_some()) {
                Ok(r) => ready.push(r),
                Err(what) => {
                    why = what;
                    break;
                }
            }
        }
        if ready.is_empty() {
            return (0, why, Ok(()));
        }
        // Numbers of vertices are not looked at, and one times the bytes of
        // a vertex may come out as any address. So nothing of another
        // program may have one: no corners, no depths, and the rest of the
        // work pages is wiped when they were another's.
        let own = three::CORNERS_FROM as u32;
        o.space.map(io, WORK_AT, work, own);
        o.space
            .blank(io, WORK_AT + own * PAGE, WORK_PAGES as u32 - own);
        if o.depths.1 != 0 {
            o.space.blank(io, DEPTHS_AT, o.depths.1 as u32);
            o.depths = (0, 0);
        }
        if self.apps.last != Some(o.who) {
            three::fill(io, WORK, core::iter::repeat_n(0, own as usize * 1024));
            self.apps.last = Some(o.who);
        }
        let here = |at: usize| SHARED_AT + at as u32 * 4;
        // Told twice as long as they are, unless this card is another.
        let line = c.stencils().0;
        let line = if self.rest.tiles.half { line } else { line * 2 };
        let place = Place {
            work: WORK,
            work_at: WORK_AT,
            corner_pages: 0,
            depths: DEPTHS,
            depths_at: c.depth.map_or(0, here),
            stencils: c.stencil.map(|at| (here(at), line)),
            colors_at: here(c.color),
            pitch: c.pitch,
            rgba: c.rgba,
            w: c.width,
            h: c.height,
            four: None,
        };
        let ring = Ring {
            limit_us: PATIENCE_US,
            ..DRAW
        };
        let (before, near, crew) = (self.restarts, self.near, self.apps.crew);
        let (made, shaped) = (&o.made, &o.shaped);
        let mut done = 0;
        let ended = self.inside(io, ring, o.space, |e, io, ring| {
            let ahead = e.ahead.take();
            for r in &ready {
                if done != 0 && io.now().wrapping_sub(began) >= TOGETHER_US {
                    break;
                }
                let (w, given) = (&r.work, &r.work.uniforms);
                let picture = Picture {
                    place: Place {
                        four: c.four.map(|_| w.cover.mask),
                        ..place
                    },
                    state: &w.state,
                    live: w.live,
                    topology: w.topology,
                    depth: w.state.depth.map(|d| (d, None)),
                    kernel: made[r.made].kernel.as_ref().map_err(|why| *why)?,
                    each: 4,
                    corners: &[],
                    vertices: Some(Vertices {
                        program: shaped[r.shaped].program.as_ref().map_err(|why| *why)?,
                        elements: &r.elements,
                        stride: w.stride,
                        order: None,
                        uniforms: &given[1],
                        there: Some(three::There {
                            vertices: here(w.vertices.0),
                            bytes: w.vertices.1 as u32 * 4,
                            order: w.order.map(here),
                            count: w.count,
                        }),
                    }),
                    textures: &r.textures,
                    uniforms: &given[0],
                    turned: false,
                    flat: false,
                    near,
                    crew,
                    part: Some(w.part),
                };
                if let Err(what) = picture.prepare(io) {
                    why = what;
                    break;
                }
                may_draw(io)?;
                let serial = e.next()?;
                let words = picture.put(io, ahead, serial);
                let ran = ring.run(io, words, serial, &mut e.now);
                if ran.is_err() {
                    io.tell(
                        Step::Restart,
                        format_args!(
                            "it was a page's: {} x {}, {} corners, {} textures, {words} words, draw {} of {count}; threads: {crew}",
                            c.width,
                            c.height,
                            w.count,
                            r.textures.len(),
                            done + 1
                        ),
                    );
                }
                ran?;
                done += 1;
            }
            Ok(())
        });
        self.count(3);
        let ended = match ended {
            Ok(()) => {
                self.apps.stuck_shared = 0;
                Ok(())
            }
            Err(what) => {
                // Only orders like this one end after a few of those, not
                // the other programs' drawing.
                self.apps.stuck_shared += 1;
                self.apps.crew = Crew::FEW;
                self.not_so_fast(io);
                if self.apps.stuck_shared >= MOST_STUCK {
                    self.apps.shared = false;
                }
                if self.works() {
                    self.restarts = before;
                }
                Err(No::Never(what))
            }
        };
        (done, why, ended)
    }

    /// Whether the card can do this draw, and its programs, made now unless
    /// `o` has them from before. `samples`: there are four of a pixel.
    fn look_at<'a>(
        &self,
        o: &mut Owner,
        w: Work<'a>,
        samples: bool,
    ) -> Result<Ready<'a>, &'static str> {
        let all = needs(&w).into_iter().zip(self.rest.right).zip(rest::NAMES);
        if let Some((_, name)) = { all }.find(|((needs, right), _)| *needs && !right) {
            return Err(name);
        }
        let right = self.rest.four.right;
        if samples {
            let all = four::needs(&w).into_iter().zip(right).zip(four::NAMES);
            if let Some((_, name)) = { all }.find(|((needs, right), _)| *needs && !right) {
                return Err(name);
            }
            if w.cover.by_opacity || w.cover.opaque {
                return Err("samples covered by opacity");
            }
        }
        let textures: Vec<wire::Stored> = w.textures.iter().map(|t| t.0).collect();
        if textures.iter().any(|t| t.tiled) && !right[four::TOGETHER] {
            return Err(four::NAMES[four::TOGETHER]);
        }
        if let Some(what) = More::asked(&w.state, true, &textures).beyond(self.apps.more) {
            return Err(what);
        }
        if !textures.is_empty() && !self.apps.looks {
            return Err("textures");
        }
        let small = textures.iter().zip(0..);
        let small = small.fold(0, |all, (t, n)| {
            all | u32::from(t.look.small.is_some()) << n
        });
        let orders: Vec<[u8; 4]> = w.textures.iter().map(|t| t.1).collect();
        let same = |m: &Made| m.small == small && m.orders == orders && m.from == w.programs[1];
        let made = o.made.iter().position(same).unwrap_or_else(|| {
            o.made.push(Made {
                from: w.programs[1].to_vec(),
                each: 0,
                small,
                kernel: compile(w.programs[1], None, small, &orders),
                orders,
            });
            o.made.len() - 1
        });
        let kernel = o.made[made].kernel.as_ref().map_err(|why| *why)?;
        let cubes = textures.iter().zip(0..);
        let cubes = cubes.fold(0, |all, (t, n)| all | u32::from(t.cube) << n);
        if kernel.textures as usize != textures.len() || kernel.cubes != cubes {
            return Err("other textures than the program takes");
        }
        if let Some(what) = kernel.uses.beyond(self.apps.uses) {
            return Err(what);
        }
        if samples && kernel.kills && !right[four::HOLES] {
            return Err(four::NAMES[four::HOLES]);
        }
        let points = w.topology == Topology::Points;
        let how = (points, kernel.groups);
        let same = |s: &Shaped| s.how == how && s.links == w.links && s.from == w.programs[0];
        let shaped = o.shaped.iter().position(same).unwrap_or_else(|| {
            o.shaped.push(Shaped {
                from: w.programs[0].to_vec(),
                links: w.links.clone(),
                how,
                program: compile_vertex(w.programs[0], &w.links, how),
            });
            o.shaped.len() - 1
        });
        let program = o.shaped[shaped].program.as_ref().map_err(|why| *why)?;
        let right = self.apps.vertices.filter(|_| vertex::VERTICES);
        if let Some(what) = program.kernel.uses.beyond(right.ok_or("a vertex program")?) {
            return Err(what);
        }
        if program.kernel.groups != kernel.groups
            || kernel.buffers as usize != w.uniforms[0].len()
            || program.kernel.buffers as usize != w.uniforms[1].len()
        {
            return Err("other numbers than the programs take");
        }
        let textures = textures.into_iter();
        Ok(Ready {
            elements: vertex::elements(program, &w.attributes),
            made,
            shaped,
            textures: textures.map(|t| (SHARED_AT + t.at as u32 * 4, t)).collect(),
            work: w,
        })
    }

    /// The start's pictures once more, the way a program asks for them, in
    /// its memory; blue first and red first. Numbers of vertices that are
    /// not there must not stop the card.
    pub(in super::super) fn try_shared<D: Io>(
        &mut self,
        io: &mut D,
        bank: usize,
        say: &mut dyn FnMut(Arguments),
    ) -> Done<bool> {
        let Rest { right, tiles, .. } = self.rest;
        let mut memory = vec![0; TEST_BYTES[1] as usize / 4];
        let start = io.now();
        let mut good = 0;
        let rows = rest::rows()?;
        for (n, row) in rows.iter().enumerate().filter(|(n, _)| right[*n]) {
            let (want, _) = row.draw(&mut Reference)?;
            for rgba in [false, true] {
                let mut near = shared::Near {
                    memory: &mut memory,
                    run: Box::new(|own, words| self.order_from(io, bank, own, words)),
                    rgba,
                    turned: tiles.turned,
                    tiled: false,
                    why: Default::default(),
                };
                let got = row.draw(&mut near);
                let refused = core::mem::take(&mut near.why);
                drop(near);
                let name = rest::NAMES[n];
                let m = match got {
                    Ok((got, _)) => Match::new(&got, &want, three::SIDE as usize),
                    Err(what) => {
                        say(format_args!("shared: {name}: FAILED, {what}: {refused}"));
                        return Ok(false);
                    }
                };
                if !m.good() {
                    say(format_args!(
                        "shared: {name}{}: WRONG (moved {}, wrong {} {:x?})",
                        if rgba { ", red first" } else { "" },
                        m.moved,
                        m.wrong,
                        m.first
                    ));
                    return Ok(false);
                }
                good += 1;
            }
        }
        // What comes out does not matter, only that it ends.
        let odd = rest::far_numbers();
        let mut near = shared::Near {
            memory: &mut memory,
            run: Box::new(|own, words| self.order_from(io, bank, own, words)),
            rgba: false,
            turned: tiles.turned,
            tiled: false,
            why: Default::default(),
        };
        let mut color = vec![0; three::PIXELS];
        let mut to = Target {
            width: three::SIDE,
            height: three::SIDE,
            pitch: three::SIDE,
            color: &mut color,
            depth: None,
            stencil: None,
        };
        let ended = odd.draw_on(&mut near, &mut to);
        drop(near);
        let us = io.now().wrapping_sub(start);
        say(format_args!(
            "shared: {good} pictures right; numbers of vertices that are not there: {}; {us} us with everything",
            match &ended {
                Ok(_) => "it goes on",
                Err(why) => why,
            }
        ));
        Ok(ended.is_ok())
    }

    /// Four samples a pixel ([`four`]), last of all: whatever comes out, all
    /// else is as it was before.
    pub(in super::super) fn try_four<D: Io>(
        &mut self,
        io: &mut D,
        bank: usize,
        say: &mut dyn FnMut(Arguments),
    ) {
        let was = (self.apps.crew, self.pace.steady, self.restarts);
        let stuck = core::mem::take(&mut self.apps.stuck_shared);
        let mut memory = vec![0; TEST_BYTES[1] as usize / 4];
        let start = io.now();
        let told = Told::default();
        let mut near = shared::Near {
            memory: &mut memory,
            rgba: false,
            turned: self.rest.tiles.turned,
            tiled: false,
            why: Default::default(),
            run: Box::new(|own, words| {
                self.rest.four = told.takes.get();
                let done = self.order_from(io, bank, own, words);
                let stuck = self.apps.stuck_shared != 0 || !self.works();
                told.stuck.set(told.stuck.get() || stuck);
                done
            }),
        };
        let found = four::try_all(&mut near, &told, say);
        drop(near);
        self.rest.four = found.unwrap_or_default();
        self.apps.stuck_shared = stuck;
        if self.works() {
            (self.apps.crew, self.pace.steady, self.restarts) = was;
        }
        say(format_args!(
            "four samples: {}, {} us with everything",
            match (found, self.rest.four.told()) {
                (Err(why), _) => why,
                (_, None) => "not used",
                _ => "used",
            },
            io.now().wrapping_sub(start)
        ));
    }

    fn order_from<D: Io>(
        &mut self,
        io: &mut D,
        bank: usize,
        own: &mut [u32],
        words: usize,
    ) -> Done {
        let all = Rect {
            x: 0,
            y: 0,
            w: 1024,
            h: own.len() as u32 / 1024,
        };
        for (i, &v) in own.iter().enumerate() {
            io.poke(bank, i, v);
        }
        io.flush(bank, PAGE, all);
        let done = self.draw_order(io, 1, &own[..words]);
        io.flush(bank, PAGE, all);
        for (i, v) in own.iter_mut().enumerate() {
            *v = io.peek(bank, i);
        }
        done.map_err(|no| match no {
            No::This(why) | No::Never(why) => why,
        })
    }
}
