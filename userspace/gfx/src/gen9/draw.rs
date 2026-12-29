// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Tints by the render engine: one rectangle of one colour, blended over a
//! part of the scene.
//!
//! The engine runs in its ring mode, like the blitter, and without a
//! context image (volume 6, "Ring Buffer Scheduling"). So nothing it was
//! told before counts: every job sets every state that a volume gives no
//! other way to switch off. If it does not draw so, it is started anew and
//! given a place for such an image, which is never read. Commands: volume
//! 2a. Structures: 2d. Pixel program: volume 7, "Instruction Formats" and
//! "Render Target Write".
use super::{
    super::{Done, Io, Rect, wait},
    CONTEXT, CONTEXT_PAGES, CTL, DOMAINS, DRAW, Engine, FENCE, GFX_MODE, GUARD, OTHER_MODES, Ring,
    STATE, Surface, TARGET, awake, corner, lap, off, own, run, set,
};

/// Ways of the engine's cache: bits 7:1 for vertices, 31:25 for the rest.
/// 48 and 48 are the values of volume 2c and of volume 7's first table.
const CACHE_WAYS: u32 = 0x7034;
const HALF_AND_HALF: u32 = 48 << 25 | 48 << 1;
/// Caching choice 0 of the engine, and the same for its own cache. As with
/// the blitter: memory, not a cache.
const MOCS: u32 = 0xc800;
const OWN_CACHE: u32 = 0xb020;

/// Resets of single engines (volume 2c, "GDRST"), and the question whether
/// the render engine is ready for its own ("RESET_CTRL").
const RESET: u32 = 0x941c;
const RESET_DRAWING: u32 = 1 << 1;
const ASK_RESET: u32 = 0xd0;
const RESET_US: u64 = 5000;

/// Words of the fence page: the job's number, and one nobody reads.
pub(super) const DONE: usize = DRAW.fence;
const NOBODY: usize = 40;

pub(super) const RED: u32 = 0xffff_0000;

/// Volume 16, 0838: these bits are the software's to set, or messages in
/// the card can hang. Bit 31 locks them.
const MESSAGES: u32 = 0xd00;
const MESSAGE_FIXES: u32 = 7 << 1;
/// Volume 16, 0556: with bit 6 clear a depth test can hang the engine
/// ("Cache Mode Register 1", whose upper half says which bits are meant).
const DEPTH_UNITS: u32 = 0x7004;
const IN_FOURS: u32 = 1 << 6;
/// Volume 16, 0550, for early steppings only: read, not changed.
const PIXEL_PATHS: u32 = 0x7300;
/// Where the engine keeps its state ("CCID", "CXT_SIZE").
pub(super) const CONTEXT_AT: u32 = 0x180;
const CONTEXT_SIZE: u32 = 0x1a8;

/// MI_SET_CONTEXT: keep the state here from now on and read nothing back.
/// No switch to another list around it, and one empty command after it.
const SET_CONTEXT: [u32; 6] = [
    0x0400_0000,
    0x0c00_0000,
    (super::OWN + CONTEXT as u32 * super::PAGE) | 1 << 8 | 1,
    0,
    0x0400_0001,
    0,
];

// PIPE_CONTROL: wait for what ran before; write one value to graphics
// space.
pub(super) const PIPE_CONTROL: u32 = 0x7a00_0004;
pub(super) const STALL: u32 = 1 << 20;
pub(super) const WRITE: u32 = 1 << 24 | 1 << 14;
/// Depth, data and picture caches go out to memory.
pub(super) const OUT: u32 = 1 << 12 | 1 << 5 | 1;
/// Addresses, program, textures, vertices, constants and state are read
/// anew.
const ANEW: u32 = 1 << 18 | 1 << 11 | 1 << 10 | 1 << 4 | 1 << 3 | 1 << 2;

pub(super) fn fence(word: usize) -> u32 {
    own(FENCE) + word as u32 * 4
}
/// Everything before it is done, and nothing is remembered. An empty one
/// must come before vertices are forgotten (volume 16, 0689).
pub(super) fn all_anew() -> [u32; 18] {
    let mut words = [0; 18];
    words[..2].copy_from_slice(&[PIPE_CONTROL, STALL | OUT]);
    words[6] = PIPE_CONTROL;
    words[12..15].copy_from_slice(&[PIPE_CONTROL, STALL | WRITE | ANEW, fence(NOBODY)]);
    words
}

// Offsets in the state page. The first 64 bytes stay zero (no blend
// constant, no alpha test).
const COLOURS: usize = 0;
const BLENDING: usize = 0x40;
const DEPTH_RANGE: usize = 0x80;
const PROGRAM: usize = 0x100;
const CORNERS: usize = 0x200;
const BINDING: usize = 0x240;
const SURFACE: usize = 0x280;
const VIEWPORT: usize = 0x300;
const SCISSOR: usize = 0x340;

// 3D_Prim_Topo_Type
const TRIANGLES: u32 = 4;
const RECTANGLES: u32 = 15;

/// What is drawn: a blended rectangle, or the plain test triangle.
#[derive(Clone, Copy)]
pub(super) enum Shape {
    Tint(Surface, Rect),
    Triangle(Surface),
}

impl Engine {
    /// `color` over a part of the scene (its top byte is the opacity).
    pub fn blend(&mut self, io: &mut impl Io, screen: Surface, r: Rect, color: u32) -> Done {
        self.draws?;
        let scene = self.surface(0, screen)?;
        if !scene.holds(r) {
            return Err("a tint outside the picture");
        }
        let done = self.job(io, |e, io| {
            io.flush(0, scene.pitch, r);
            // A failure of this engine is not one of the blitter.
            e.draws = e.draw(io, DRAW, &[], Shape::Tint(scene, r), color);
            io.flush(0, scene.pitch, r);
            e.copies_go_on(io)
        });
        done.and(self.draws)
    }

    /// Switch the engine on for the first time and look at its pixels.
    /// What comes out is kept in `draws`; the copies do not depend on it.
    /// An error means that the copies suffered from it.
    pub(super) fn try_drawing(&mut self, io: &mut impl Io) -> Done {
        let mut asked = self.domains;
        let done = awake(io, &mut asked, |io| {
            self.draws = self.prepare(io).and_then(|()| self.first_drawings(io));
            self.copies_go_on(io)
        });
        self.domains = asked;
        if let Err(why) = done {
            io.mark(format_args!("copies do NOT go on after drawing: {why}"));
        }
        done
    }

    /// As the volumes describe it, then with a place for its state.
    fn first_drawings(&mut self, io: &mut impl Io) -> Done {
        let mut done = Ok(());
        for (context, how) in [(false, "alone"), (true, "with a place for its state")] {
            if context {
                self.place_for_state(io)?;
            }
            io.mark(format_args!("the render engine {how}: it starts now"));
            done = self.list(io, DRAW, &[]).and_then(|()| {
                io.mark(format_args!("it runs commands; now it draws"));
                self.test_draw(io)
            });
            io.mark(format_args!(
                "the render engine {how}: {}",
                done.err().unwrap_or("draws right")
            ));
            if done.is_ok() {
                break;
            }
        }
        done
    }

    /// Started anew, and from now on with a place for its state.
    pub(super) fn place_for_state(&mut self, io: &mut impl Io) -> Done {
        reset(io);
        off(io, DRAW)?;
        for page in CONTEXT..CONTEXT + CONTEXT_PAGES {
            (0..1024).for_each(|w| io.store(page, w, 0));
            io.publish(page, 1024);
        }
        self.context = true;
        self.ahead = self.resting();
        Ok(())
    }

    /// After a failure of the render engine: does the blitter still copy?
    fn copies_go_on(&mut self, io: &mut impl Io) -> Done {
        match self.draws {
            Ok(()) => Ok(()),
            Err(_) => self.test(io),
        }
    }

    fn prepare(&mut self, io: &mut impl Io) -> Done {
        if io.reg(DOMAINS[1].1) & 1 == 0 {
            return Err("the render engine does not wake up");
        }
        // Bit 0: the place counts.
        if io.reg(DRAW.at(CONTEXT_AT)) & 1 != 0 || io.reg(DRAW.at(GFX_MODE)) & 1 << 9 != 0 {
            // Left by a driver that died in the middle of a job.
            io.say(format_args!(
                "render engine: state kept at {:#x}, mode {:#x}: started anew",
                io.reg(DRAW.at(CONTEXT_AT)),
                io.reg(DRAW.at(GFX_MODE))
            ));
            reset(io);
        }
        let mode = io.reg(DRAW.at(GFX_MODE));
        io.say(format_args!(
            "render engine: mode {:#x}, ring {:#x}, cache ways {:#x}, caching {:#x} {:#x}",
            mode,
            io.reg(DRAW.at(CTL)),
            io.reg(CACHE_WAYS),
            io.reg(MOCS),
            io.reg(OWN_CACHE)
        ));
        if mode & OTHER_MODES != 0 {
            return Err("the firmware left the render engine in another mode");
        }
        off(io, DRAW)?;
        let v = io.reg(MESSAGES);
        io.say(format_args!(
            "known faults: {:#x} is {:#x}, {:#x} is {:#x}, {:#x} is {:#x}; size of a state {:#x}",
            MESSAGES,
            v,
            PIXEL_PATHS,
            io.reg(PIXEL_PATHS),
            DEPTH_UNITS,
            io.reg(DEPTH_UNITS),
            io.reg(DRAW.at(CONTEXT_SIZE))
        ));
        if v & (1 << 31 | MESSAGE_FIXES) == 0 {
            io.mark(format_args!("{MESSAGES:#x} gets its bits 1 to 3 now"));
            io.write(MESSAGES, v | MESSAGE_FIXES);
            io.mark(format_args!(
                "{:#x} is {:#x} now",
                MESSAGES,
                io.reg(MESSAGES)
            ));
        }
        Ok(())
    }

    /// Commands and nothing drawn: `words`, then the fence.
    pub(super) fn list(&mut self, io: &mut impl Io, ring: Ring, words: &[u32]) -> Done {
        self.serial(io)?;
        let end = [
            PIPE_CONTROL,
            STALL | WRITE | OUT & !1,
            fence(DONE),
            0,
            self.serial,
            0,
        ];
        let mut n = 0;
        for &w in self.before().iter().chain(words).chain(&end) {
            io.store(ring.page, n, w);
            n += 1;
        }
        if n % 2 != 0 {
            io.store(ring.page, n, 0);
            n += 1;
        }
        self.run_drawing(io, ring, n)
    }

    /// What every job of this engine begins with.
    pub(super) fn before(&self) -> &'static [u32] {
        if self.context { &SET_CONTEXT } else { &[] }
    }

    fn run_drawing(&mut self, io: &mut impl Io, ring: Ring, words: usize) -> Done {
        let mut at = io.now();
        let done = run(io, ring, words, self.serial);
        lap(io, &mut at, &mut self.worked);
        if done.is_err() {
            reset(io);
        }
        if self.context {
            forget_place(io);
        }
        done
    }

    /// `tables`: commands that go in front.
    pub(super) fn draw(
        &mut self,
        io: &mut impl Io,
        ring: Ring,
        tables: &[u32],
        shape: Shape,
        color: u32,
    ) -> Done {
        self.serial(io)?;
        put_state(io, shape, color);
        io.publish(STATE, 1024);
        let words = put_commands(io, [self.before(), tables], shape, self.serial);
        self.run_drawing(io, ring, words)
    }

    /// The number of the next job, which may begin.
    fn serial(&mut self, io: &mut impl Io) -> Done {
        ready(io)?;
        self.next().map(drop)
    }

    pub(super) fn test_draw(&mut self, io: &mut impl Io) -> Done {
        let page = TEST_PAGE;
        clean(io, TARGET);
        self.draw(io, DRAW, &[], Shape::Triangle(page), RED)?;
        self.judge(io, TARGET, "triangle", |x, y, v| triangle(x, y, v, RED))?;
        clean(io, TARGET);
        let r = Rect {
            x: 4,
            y: 4,
            w: 24,
            h: 24,
        };
        self.draw(io, DRAW, &[], Shape::Tint(page, r), 0x8000_00ff)?;
        self.judge(io, TARGET, "blending", |x, y, v| {
            let near = |shift: u32| {
                let blue = if shift == 0 { 255 * 128 } else { 0 };
                let want = (((GUARD >> shift) & 255) * 127 + blue) / 255;
                ((v >> shift) & 255).abs_diff(want) <= 1
            };
            if (4..28).contains(&x) && (4..28).contains(&y) {
                near(0) && near(8) && near(16) && v >> 24 == GUARD >> 24
            } else {
                v == GUARD
            }
        })
    }

    /// Compare the test page with what it should be. A failure is written
    /// down so that nothing drawn, a wrong colour, a wrong place and wrong
    /// line lengths can be told apart from a photo of the log.
    pub(super) fn judge(
        &self,
        io: &impl Io,
        page: usize,
        name: &str,
        good: impl Fn(usize, usize, u32) -> bool,
    ) -> Done {
        let at = |x: usize, y: usize| io.load(page, y * 32 + x);
        let all = || (0..1024).map(|i| (i % 32, i / 32));
        let wrong = all().filter(|&(x, y)| !good(x, y, at(x, y))).count();
        if wrong == 0 {
            return Ok(());
        }
        let drawn = || all().filter(|&(x, y)| at(x, y) != GUARD);
        let ends =
            |v: &mut dyn Iterator<Item = usize>| v.fold((32, 0), |(a, b), n| (n.min(a), n.max(b)));
        let (x, y) = (
            ends(&mut drawn().map(|p| p.0)),
            ends(&mut drawn().map(|p| p.1)),
        );
        io.say(format_args!(
            "{} test: {} of 1024 pixels wrong, {} drawn, x {}-{}, y {}-{}",
            name,
            wrong,
            drawn().count(),
            x.0,
            x.1,
            y.0,
            y.1
        ));
        for y in [3, 4, 14, 27] {
            io.say(format_args!(
                "{} test: line {}: {:08x} {:08x} {:08x} {:08x} {:08x}",
                name,
                y,
                at(0, y),
                at(4, y),
                at(5, y),
                at(16, y),
                at(27, y)
            ));
        }
        Err(match name {
            "triangle" => "the triangle test has wrong pixels",
            "blending" => "the blending test has wrong pixels",
            _ => "a program's drawing is not in its own memory",
        })
    }
}

/// What must be right before any job of this engine. It is awake.
pub(super) fn ready(io: &mut impl Io) -> Done {
    if !wait(io, DOMAINS[1].1, 1, 1, 0) {
        return Err("the render engine does not wake up");
    }
    // They may be lost when the engine sleeps or was started anew. It is
    // idle and its cache was written back at the end of the job before.
    if io.reg(CACHE_WAYS) & 0xfe == 0 {
        set(io, CACHE_WAYS, HALF_AND_HALF)?;
    }
    let v = io.reg(MOCS);
    set(io, MOCS, v & !3 | 1)?;
    let v = io.reg(OWN_CACHE);
    set(io, OWN_CACHE, v & !0x3f | 1 << 4)?;
    if io.reg(DEPTH_UNITS) & IN_FOURS == 0 {
        io.write(DEPTH_UNITS, IN_FOURS << 16 | IN_FOURS);
        if io.reg(DEPTH_UNITS) & IN_FOURS == 0 {
            return Err("the depth test's fix does not hold");
        }
    }
    Ok(())
}

/// Nothing of the engine's state is kept once a job is over: the pages end
/// with this driver. The engine is idle, as writing this asks for.
pub(super) fn forget_place(io: &mut impl Io) {
    io.write(DRAW.at(CONTEXT_AT), 0);
}

/// The page of the tests, seen as a picture.
pub(super) const TEST_PAGE: Surface = Surface {
    at: super::OWN + TARGET as u32 * super::PAGE,
    w: 32,
    h: 32,
    pitch: 128,
};
pub(super) fn clean(io: &mut impl Io, page: usize) {
    (0..1024).for_each(|i| io.store(page, i, GUARD));
    io.publish(page, 1024);
}
/// The test triangle in `color`. Samples exactly on the diagonal may belong
/// to either side.
pub(super) fn triangle(x: usize, y: usize, v: u32, color: u32) -> bool {
    if x < 4 || y < 4 || x + y > 31 {
        v == GUARD
    } else {
        v == color || (x + y == 31 && v == GUARD)
    }
}

/// The render engine did not come to its end, or not to the right one:
/// start it anew, so that it holds nothing the blitter or the display waits
/// for. It must pass its tests again before it is used.
pub(super) fn reset(io: &mut impl Io) {
    io.write(DRAW.at(ASK_RESET), 1 << 16 | 1);
    if !wait(io, DRAW.at(ASK_RESET), 2, 2, RESET_US) {
        io.write(DRAW.at(ASK_RESET), 1 << 16);
        io.say(format_args!("the render engine is not ready for a reset"));
        return;
    }
    io.write(RESET, RESET_DRAWING);
    let done = wait(io, RESET, RESET_DRAWING, 0, RESET_US);
    io.say(format_args!(
        "the render engine was reset: {}",
        if done { "done" } else { "no answer" }
    ));
}

/// `mov(16) rN:f value:f` for a direct, aligned register and an immediate.
pub(super) fn mov(to: u32, value: f32) -> [u32; 4] {
    const EXEC_16: u32 = 4 << 21;
    // Destination: general register, float, stride 1. Source: immediate
    // (3), float (7).
    const KINDS: u32 = 1 << 29 | 7 << 11 | 3 << 9 | 7 << 5 | 1 << 3;
    // The second source is not there, and must be of the first one's kind
    // all the same (volume 7, "Non-present Operands").
    const NO_OTHER: u32 = 7 << 27;
    [EXEC_16 | 0x01, KINDS | to << 21, NO_OTHER, value.to_bits()]
}

/// `sendc(16) null rN`: the 16 pixels in eight registers from `from` to
/// picture 0 of the binding table, and the program ends.
fn write_pixels(from: u32) -> [u32; 4] {
    const EXEC_16: u32 = 4 << 21;
    const RENDER_CACHE: u32 = 5 << 24;
    let end = 1 << 31;
    let registers = 8 << 25;
    let target_write = 12 << 14;
    let last_picture = 1 << 12;
    [
        EXEC_16 | RENDER_CACHE | 0x32,
        // Null, float, stride 1; the source is a general register, float.
        1 << 29 | 7 << 11 | 1 << 9 | 7 << 5,
        // The message is an immediate (3).
        3 << 25 | from << 5,
        end | registers | target_write | last_picture,
    ]
}

fn put_state(io: &mut impl Io, shape: Shape, color: u32) {
    for i in 0..1024 {
        io.store(STATE, i, 0);
    }
    let mut put = |offset: usize, data: &[u32]| {
        for (i, &v) in data.iter().enumerate() {
            io.store(STATE, offset / 4 + i, v);
        }
    };
    // For all pictures nothing; then picture 0: the factors, clamped to
    // 0..1 before and after. A tint leaves the picture's own top byte.
    let factors = match shape {
        Shape::Tint(..) => 1 << 31 | ALPHA << 26 | REST << 21 | ALPHA << 13 | REST << 8 | KEEP_TOP,
        Shape::Triangle(_) => 0,
    };
    put(BLENDING, &[0, factors, 3]);
    put(DEPTH_RANGE, &[(-1e35f32).to_bits(), 1e35f32.to_bits()]);
    // A constant per channel into two registers (16 pixels at once), then
    // the message. A message that ends a program comes from r112 on.
    for (channel, shift) in [16, 8, 0, 24].into_iter().enumerate() {
        let value = ((color >> shift) & 255) as f32 / 255.0;
        put(
            PROGRAM + channel * 16,
            &mov(112 + channel as u32 * 2, value),
        );
    }
    put(PROGRAM + 64, &write_pixels(112));
    let (s, corners) = match shape {
        // Bottom right, bottom left, top left.
        Shape::Tint(s, r) => {
            let (x, y) = (r.x + r.w, r.y + r.h);
            (s, [corner(x, y), corner(r.x, y), corner(r.x, r.y)])
        }
        Shape::Triangle(s) => (s, [corner(4, 4), corner(28, 4), corner(4, 28)]),
    };
    put(CORNERS, &[corners[0], 0, corners[1], 0, corners[2], 0]);
    put(BINDING, &[SURFACE as u32]);
    // Coordinates are not changed and nothing is cut by these two, but
    // their places must not be unknown: all of the picture.
    let (one, w, h) = (1f32.to_bits(), s.w as f32, s.h as f32);
    let minus = (-1f32).to_bits();
    put(VIEWPORT, &[one, one, one, 0, 0, 0, 0, 0]);
    put(VIEWPORT + 32, &[minus, one, minus, one]);
    put(VIEWPORT + 48, &[0, w.to_bits(), 0, h.to_bits()]);
    put(SCISSOR, &[0, corner(s.w - 1, s.h - 1)]);
    // 2D, B8G8R8A8, both alignments 4 (required, without effect here),
    // linear, channels in their own order.
    put(
        SURFACE,
        &[
            1 << 29 | 0xc0 << 18 | 1 << 16 | 1 << 14,
            0,
            (s.h - 1) << 16 | (s.w - 1),
            s.pitch - 1,
            0,
            0,
            0,
            4 << 25 | 5 << 22 | 6 << 19 | 7 << 16,
            s.at,
        ],
    );
}

// 3D_Color_Buffer_Blend_Factor: the colour's opacity, and 1 less that.
const ALPHA: u32 = 0x03;
const REST: u32 = 0x13;
/// Write Disable Alpha.
const KEEP_TOP: u32 = 1 << 3;

fn put_commands(io: &mut impl Io, before: [&[u32]; 2], shape: Shape, serial: u32) -> usize {
    let mut n = 0;
    let mut emit = |data: &[u32]| {
        for &v in data {
            io.store(DRAW.page, n, v);
            n += 1;
        }
        n
    };
    let state = own(STATE);
    for words in before {
        emit(words);
    }
    emit(&all_anew());
    emit(&[0x6904_0300]); // the 3D pipeline
    // One page for everything, at the same place, and no other bases.
    let (at, page) = (state | 1, 1 << 12 | 1);
    emit(&[
        0x6101_0011,
        at,
        0,
        0,
        at,
        0,
        at,
        0,
        at,
        0,
        at,
        0,
        page,
        page,
        page,
        page,
        at,
        0,
        0,
    ]);

    let mut set = |op: u32, data: &[u32]| {
        emit(&[0x7800_0000 | op << 16 | (data.len() as u32 - 1)]);
        emit(data);
    };
    let topology = match shape {
        Shape::Tint(..) => RECTANGLES,
        Shape::Triangle(_) => TRIANGLES,
    };
    // Vertex memory: 32 KiB for constants (none are sent), then 64 corners
    // of 64 bytes, then nothing for the stages that are off. Units: 2 KiB
    // and 8 KiB.
    for op in 0x112..0x116 {
        set(op, &[0]);
    }
    set(0x116, &[32 / 2]);
    set(0x30, &[4 << 25 | 64]);
    for op in 0x31..0x34 {
        set(op, &[5 << 25]);
    }
    for op in [0x15, 0x19, 0x1a, 0x16, 0x17] {
        set(op, &[0; 10]); // no constants
    }
    // Corners are screen coordinates already: no vertex, hull, domain or
    // geometry programs, no tessellation, no stream output, no clipping.
    for (op, len) in [
        (0x10, 8),
        (0x1b, 8),
        (0x1c, 3),
        (0x1d, 10),
        (0x11, 9),
        (0x1e, 4),
    ] {
        set(op, &[0; 10][..len]);
    }
    // Nor division by w; then all has to be let through ("3DSTATE_CLIP").
    set(0x12, &[0, 1 << 9 | 4 << 13, 0]);
    // Corners: a header of zeros, the position, and the position again as
    // the one attribute that must be read.
    let corners = state + CORNERS as u32;
    set(0x08, &[1 << 14 | 8, corners, 0, 24]);
    const SCREEN: u32 = 1 << 25 | 0xf6 << 16; // R16G16_SSCALED
    set(
        0x09,
        &[
            1 << 25,
            0x2222_0000,
            SCREEN,
            0x1123_0000,
            SCREEN | 4,
            0x1123_0000,
        ],
    );
    for element in 0..3 {
        set(0x49, &[element, 0]); // not per instance
    }
    set(0x4a, &[0]); // no numbers added
    set(0x0c, &[0]);
    set(0x4b, &[topology]);
    // One sample a pixel, in its middle.
    set(0x0d, &[0]);
    set(0x18, &[1]);
    let middle = 0x8888_8888;
    set(
        0x11c,
        &[
            middle,
            middle,
            middle,
            middle,
            middle,
            middle,
            middle,
            0x0088_8888,
        ],
    );
    set(0x13, &[0, 0, 8]); // points 1 wide
    set(0x50, &[1 << 16, 0, 0, 0]); // both sides, filled
    set(0x1f, &[1 << 29 | 1 << 28 | 1 << 11 | 1 << 5, 0, 0, 0, 0]);
    set(0x51, &[0; 10]);
    // No depth, no stencil.
    set(0x05, &[7 << 29 | 1 << 18, 0, 0, 0, 0, 0, 0]);
    set(0x07, &[0; 4]);
    set(0x06, &[0; 4]);
    set(0x04, &[0; 2]);
    set(0x4e, &[0; 3]);
    set(0x52, &[0; 4]);
    set(0x4c, &[0]);
    // Pixels: 16 at once, one picture, blended or not. Where they lie comes
    // along: with its header alone a program may hang (volume 16, 0877).
    set(0x14, &[1 << 11]);
    set(
        0x20,
        &[
            PROGRAM as u32,
            0,
            1 << 18,
            0,
            0,
            63 << 23 | 1 << 1,
            6 << 16,
            0,
            0,
            0,
            0,
        ],
    );
    set(0x4f, &[1 << 31]);
    let blend = match shape {
        Shape::Tint(..) => 1 << 29 | ALPHA << 24 | REST << 19 | ALPHA << 14 | REST << 9,
        Shape::Triangle(_) => 0,
    };
    set(0x4d, &[1 << 30 | blend]);
    set(0x24, &[BLENDING as u32 | 1]);
    set(0x0e, &[COLOURS as u32 | 1]);
    set(0x23, &[DEPTH_RANGE as u32]);
    set(0x21, &[VIEWPORT as u32]);
    set(0x0f, &[SCISSOR as u32]);
    set(0x119, &[0; 3]);
    // No pictures but one, and no samplers.
    for op in (0x26..0x2a).chain(0x2b..0x30) {
        set(op, &[0]);
    }
    set(0x2a, &[BINDING as u32]);
    let (Shape::Tint(s, _) | Shape::Triangle(s)) = shape;
    set(0x100, &[0, corner(s.w - 1, s.h - 1), 0]);
    // 3DPRIMITIVE: three corners, once.
    emit(&[0x7b00_0005, topology, 3, 0, 1, 0, 0]);
    // Written once every pixel is in memory.
    let n = emit(&[
        PIPE_CONTROL,
        STALL | WRITE | OUT & !1,
        fence(DONE),
        0,
        serial,
        0,
    ]);
    if n % 2 != 0 { emit(&[0]) } else { n }
}
