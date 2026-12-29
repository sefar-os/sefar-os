// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The render engine of the model: it decodes each command, structure and
//! instruction by the fields of the volumes and draws with what it found.
//! Without a context image nothing is known at the start of a job, so a
//! state that was not sent is a failure.
use super::*;

/// 3DSTATE commands (opcode 0 or 1, then the number), the words after the
/// first, all from the tables of volume 2a.
const STATES: [(u32, usize); 59] = [
    (0x04, 2),  // CLEAR_PARAMS
    (0x05, 7),  // DEPTH_BUFFER
    (0x06, 4),  // STENCIL_BUFFER
    (0x07, 4),  // HIER_DEPTH_BUFFER
    (0x08, 4),  // VERTEX_BUFFERS, one
    (0x09, 6),  // VERTEX_ELEMENTS, three
    (0x0a, 4),  // INDEX_BUFFER, for programs
    (0x0c, 1),  // VF
    (0x0d, 1),  // MULTISAMPLE
    (0x0e, 1),  // CC_STATE_POINTERS
    (0x0f, 1),  // SCISSOR_STATE_POINTERS
    (0x10, 8),  // VS
    (0x11, 9),  // GS
    (0x12, 3),  // CLIP
    (0x13, 3),  // SF
    (0x14, 1),  // WM
    (0x15, 10), // CONSTANT_VS
    (0x16, 10), // CONSTANT_GS
    (0x17, 10), // CONSTANT_PS
    (0x18, 1),  // SAMPLE_MASK
    (0x19, 10), // CONSTANT_HS
    (0x1a, 10), // CONSTANT_DS
    (0x1b, 8),  // HS
    (0x1c, 3),  // TE
    (0x1d, 10), // DS
    (0x1e, 4),  // STREAMOUT
    (0x1f, 5),  // SBE
    (0x20, 11), // PS
    (0x21, 1),  // VIEWPORT_STATE_POINTERS_SF_CLIP
    (0x23, 1),  // VIEWPORT_STATE_POINTERS_CC
    (0x24, 1),  // BLEND_STATE_POINTERS
    (0x26, 1),  // BINDING_TABLE_POINTERS_VS
    (0x27, 1),  // _HS
    (0x28, 1),  // _DS
    (0x29, 1),  // _GS
    (0x2a, 1),  // _PS
    (0x2b, 1),  // SAMPLER_STATE_POINTERS_VS
    (0x2c, 1),  // _HS
    (0x2d, 1),  // _DS
    (0x2e, 1),  // _GS
    (0x2f, 1),  // _PS
    (0x30, 1),  // URB_VS
    (0x31, 1),  // URB_HS
    (0x32, 1),  // URB_DS
    (0x33, 1),  // URB_GS
    (0x49, 2),  // VF_INSTANCING
    (0x4a, 1),  // VF_SGVS
    (0x4b, 1),  // VF_TOPOLOGY
    (0x4c, 1),  // WM_CHROMAKEY
    (0x4d, 1),  // PS_BLEND
    (0x4e, 3),  // WM_DEPTH_STENCIL
    (0x4f, 1),  // PS_EXTRA
    (0x50, 4),  // RASTER
    (0x51, 10), // SBE_SWIZ
    (0x52, 4),  // WM_HZ_OP
    (0x100, 3), // DRAWING_RECTANGLE
    (0x116, 1), // PUSH_CONSTANT_ALLOC_PS
    (0x119, 3), // BINDING_TABLE_POOL_ALLOC
    (0x11c, 8), // SAMPLE_PATTERN
];

pub(super) fn bits(v: u32, high: u32, low: u32) -> u32 {
    (v >> low) & (u32::MAX >> (31 - (high - low)))
}

impl Card {
    pub(super) fn render(&mut self, mut w: &[u32]) {
        let mut state: HashMap<u32, Vec<u32>> = HashMap::default();
        let mut base: Option<Vec<u32>> = None;
        let (mut anew, mut pipeline, mut drawn, mut empty) = (false, false, false, false);
        let (mut fenced, mut switching) = (false, true);
        // All commands, and the elements that were said to be one a corner.
        let (mut list, mut each): (Vec<Vec<u32>>, Vec<u32>) = Default::default();
        while let Some(&op) = w.first() {
            if op == 0 {
                w = &w[1..];
                continue;
            }
            // Commands of the engine itself (volume 2a, "MI_...").
            if op >> 29 == 0 {
                let long = match op {
                    0x0400_0000 | 0x0400_0001 => {
                        switching = op & 1 == 1;
                        1
                    }
                    // MI_SET_CONTEXT, then an empty one.
                    0x0c00_0000 => {
                        assert!(!switching && w[2] == 0);
                        assert_eq!(w[1] & 0xfff, 1 << 8 | 1, "something is read back");
                        assert_eq!(self.plain(0x229c) >> 15 & 1, 0);
                        for page in 0..19 {
                            let at = (w[1] & !0xfff) + page * PAGE;
                            assert_eq!(self.read(at), 0, "somebody's page");
                        }
                        self.regs.insert(0x2180, w[1] & !0xfff | 1);
                        3
                    }
                    // MI_LOAD_REGISTER_IMM
                    0x1100_0001 => {
                        assert!(anew || self.halves != 0, "work before it goes on");
                        assert!((0x2270..0x2290).contains(&w[1]) && w[1] % 4 == 0);
                        self.directory(w[1], w[2], true);
                        anew = false;
                        3
                    }
                    _ => panic!("unknown command {op:#x}"),
                };
                if self.hang_now {
                    return;
                }
                list.push(w[..long].to_vec());
                w = &w[long..];
                continue;
            }
            assert_eq!(op >> 29, 3, "{op:#x}");
            let kind = (bits(op, 28, 27), bits(op, 26, 24), bits(op, 23, 16));
            let long = if kind == (1, 1, 4) {
                1
            } else {
                bits(op, 7, 0) as usize + 2
            };
            let d = &w[1..long];
            match kind {
                (3, 2, 0) => {
                    assert_eq!(long, 6, "PIPE_CONTROL");
                    let f = d[0];
                    let (stall, post) = (f >> 20 & 1, bits(f, 15, 14));
                    if f >> 18 & 1 == 1 {
                        assert!(stall == 1 && post != 0, "addresses stay");
                        self.remembered.clear();
                        if self.ill != Ill::Remembers && !self.remembers {
                            self.private_remembered.clear();
                        }
                    }
                    // "Texture Cache Invalidation Enable".
                    if f >> 10 & 1 == 1 && !self.keeps_texels {
                        self.texels.clear();
                    }
                    if f >> 4 & 1 == 1 {
                        assert!(empty && post == 1, "vertices are not forgotten");
                    }
                    let all = 1 << 18 | 1 << 11 | 1 << 10 | 1 << 4 | 1 << 3 | 1 << 2;
                    anew |= f & all == all;
                    if post == 1 {
                        assert_eq!(f >> 24 & 1, 1, "not in graphics space");
                        assert!(d[1] % 8 == 0 && d[2] == 0);
                        if drawn {
                            assert!(stall == 1 && f >> 12 & 1 == 1, "pixels may be missing");
                        }
                        fenced = true;
                        let elsewhere = self.ill == Ill::PrivateFence;
                        for (n, v) in [d[3], d[4]].into_iter().enumerate() {
                            let at = d[1] + n as u32 * 4;
                            if elsewhere {
                                self.paint(at, v);
                            } else {
                                self.put(at, v);
                            }
                        }
                    }
                    empty = f == 0;
                }
                (1, 1, 4) => {
                    assert_eq!(bits(op, 9, 8), 3, "without its mask");
                    assert_eq!(bits(op, 1, 0), 0, "not 3D");
                    pipeline = true;
                }
                (0, 1, 1) => {
                    assert_eq!(long, 19, "STATE_BASE_ADDRESS");
                    for i in [0, 3, 5, 7, 9, 15] {
                        assert_eq!((d[i] & 0xfff, d[i + 1]), (1, 0), "base {i}");
                    }
                    assert!(d[11..15].iter().all(|v| v & 0xfff == 1 && v >> 12 >= 1));
                    base = Some(d.to_vec());
                }
                (3, 0 | 1, number) => {
                    let id = kind.1 << 8 | number;
                    if (0x112..0x116).contains(&id) {
                        assert_eq!(d, [0]);
                    } else {
                        let known = STATES.iter().find(|s| s.0 == id);
                        let (_, len) = known.unwrap_or_else(|| panic!("state {id:#x}"));
                        // Two words for each element there is.
                        let elements = id == 0x09 && d.len() % 2 == 0;
                        assert!(d.len() == *len || elements, "length of {id:#x}");
                    }
                    if id == 0x49 {
                        assert_eq!((d[0] >> 8, d[1]), (0, 0));
                        each.push(d[0]);
                    }
                    state.insert(id, d.to_vec());
                }
                (3, 3, 0) => {
                    assert!(anew && pipeline, "old state may be used");
                    // Eight pixels at once: programs of others.
                    let programs = state.get(&0x20).is_some_and(|ps| ps[5] & 1 != 0);
                    for (id, _) in STATES {
                        let unused = id == 0x0a && !programs;
                        let sent = unused || state.contains_key(&id);
                        assert!(sent, "state {id:#x} was not sent");
                    }
                    assert_eq!(long, 7);
                    let elements = state[&0x09].len() as u32 / 2;
                    assert!((0..elements).eq(each.iter().copied()), "{each:?}");
                    // Volume 16, 0556: or a depth test may never end.
                    assert_eq!(self.plain(0x7004) >> 6 & 1, 1);
                    if self.needs_context && self.plain(0x2180) & 1 == 0 {
                        self.hang_now = true;
                        return;
                    }
                    let base = base.as_ref().expect("no bases");
                    if !programs {
                        assert_eq!(d, [state[&0x4b][0], 3, 0, 1, 0, 0]);
                    }
                    if self.stuck_inside() || programs && !self.programs(&state, base, d) {
                        self.hang_now = true;
                        return;
                    }
                    if !programs {
                        self.primitive(&state, base);
                    }
                    drawn = true;
                }
                _ => panic!("unknown command {op:#x}"),
            }
            list.push(w[..long].to_vec());
            w = &w[long..];
        }
        assert!(fenced && switching);
        if drawn {
            self.time.set(self.time.get() + self.pace);
            if let Some(all) = &mut self.lists {
                all.push(list);
            }
        }
    }

    /// As the engine's drawing reads and writes: by the private tables, if
    /// they count.
    pub(super) fn seen(&mut self, at: u32) -> u32 {
        let Some((p, i)) = self.drawn(at) else {
            return 0;
        };
        self.memory.get(&p).map_or(0, |m| m[i])
    }
    pub(super) fn paint(&mut self, at: u32, v: u32) {
        if let Some((p, i)) = self.drawn(at) {
            self.memory.entry(p).or_insert([0; 1024])[i] = v;
        }
    }

    fn primitive(&mut self, state: &HashMap<u32, Vec<u32>>, base: &[u32]) {
        let s = |id: u32| state[&id].as_slice();
        let rows = self.places(state).1 / 64;
        // Everything between corners and pixels is off.
        for id in [
            0x10, 0x11, 0x1b, 0x1c, 0x1d, 0x1e, 0x15, 0x16, 0x17, 0x19, 0x1a,
        ] {
            assert!(s(id).iter().all(|&v| v == 0), "stage {id:#x} is on");
        }
        for id in [0x4a, 0x0c, 0x4c, 0x4e, 0x52, 0x06, 0x07, 0x0d, 0x119] {
            assert!(s(id).iter().all(|&v| v == 0), "{id:#x}");
        }
        // Neither cut nor divided by w: "3DSTATE_CLIP" then wants all let
        // through.
        assert_eq!(s(0x12)[1], 1 << 9 | 4 << 13, "clipping");
        assert_eq!(s(0x13)[0] >> 1 & 1, 0, "coordinates are changed");
        assert!((1..2048).contains(&(s(0x13)[2] & 0x7ff)), "point width");
        assert_eq!(bits(s(0x05)[0], 31, 29), 7, "a depth buffer");
        assert_eq!(s(0x18)[0], 1, "one sample");
        assert_eq!(bits(s(0x11c)[7], 23, 16), 0x88, "not the pixel's middle");
        assert_eq!(s(0x11c)[7] >> 24, 0);
        let raster = s(0x50)[0];
        assert_eq!((bits(raster, 17, 16), bits(raster, 6, 3)), (1, 0));
        // Corners.
        let (vb, ve) = (s(0x08), s(0x09));
        assert_eq!((vb[0] >> 26, vb[0] >> 14 & 1, vb[0] >> 13 & 1), (0, 1, 0));
        let pitch = vb[0] & 0xfff;
        assert_eq!(vb[2], 0);
        let mut corners = Vec::new();
        for i in 0..3 {
            let mut entry = Vec::new();
            for e in ve.chunks(2) {
                assert_eq!((e[0] >> 26, e[0] >> 25 & 1, e[0] >> 15 & 1), (0, 1, 0));
                let source = i * pitch + (e[0] & 0xfff);
                let control = [30, 26, 22, 18].map(|h| bits(e[1], h, h - 2));
                let mut word = 0;
                if control.contains(&1) {
                    assert_eq!(bits(e[0], 24, 16), 0xf6, "not two 16-bit numbers");
                    assert!(source + 4 <= vb[3], "past the buffer");
                    word = self.seen(vb[1] + source);
                }
                for (n, c) in control.into_iter().enumerate() {
                    entry.push(match c {
                        1 if n < 2 => (word >> (n * 16)) as i16 as f32,
                        2 => 0.0,
                        3 => 1.0,
                        _ => panic!("component {c}"),
                    });
                }
            }
            assert!(entry.len() * 4 <= rows as usize * 64);
            assert_eq!(entry[..4], [0.0; 4], "the header");
            assert_eq!(entry[7], 1.0, "w");
            // The attributes that are read exist.
            let sbe = s(0x1f)[0];
            let (at, n) = (bits(sbe, 10, 5), bits(sbe, 15, 11));
            assert!(bits(sbe, 29, 28) == 3 && n >= 1);
            assert!((at + n) * 32 <= rows * 64);
            corners.push((entry[4], entry[5]));
        }
        // The picture.
        let (binding, ps) = (s(0x2a)[0], s(0x20));
        assert_eq!(binding & !0xffe0, 0);
        let surface = self.seen((base[3] & !0xfff) + binding);
        assert_eq!(surface % 64, 0);
        let v: Vec<u32> = (0..16)
            .map(|i| self.seen((base[3] & !0xfff) + surface + i * 4))
            .collect();
        assert_eq!((bits(v[0], 31, 29), bits(v[0], 26, 18)), (1, 0xc0));
        assert_eq!(bits(v[0], 13, 12), 0, "tiled");
        assert!(bits(v[0], 17, 16) != 0 && bits(v[0], 15, 14) != 0);
        assert_eq!(v[1], 0, "another caching choice");
        let (w, h) = (bits(v[2], 13, 0) + 1, bits(v[2], 29, 16) + 1);
        let line = bits(v[3], 17, 0) + 1;
        assert!(line >= w * 4 && line % 4 == 0 && v[8] % 4 == 0);
        assert_eq!((bits(v[7], 27, 16), v[9]), (0o4567, 0));
        assert!([4, 5, 6, 10, 11, 12, 13, 14, 15].iter().all(|&i| v[i] == 0));
        assert_eq!(s(0x100), [0, (h - 1) << 16 | (w - 1), 0]);
        // The pixel program.
        assert_eq!((ps[0] % 64, ps[1]), (0, 0));
        assert_eq!(bits(ps[5], 2, 0), 2, "not 16 at once");
        assert!((1..64).contains(&bits(ps[5], 31, 23)));
        assert_eq!(bits(ps[2], 25, 18), 1);
        assert_eq!(s(0x4f)[0], 1 << 31);
        // r0, r1, then two pairs for the one kind of coordinate asked for.
        assert_eq!((bits(s(0x14)[0], 16, 11), bits(ps[6], 22, 16)), (1, 6));
        let colour = self.program((base[9] & !0xfff) + ps[0]);
        // Blending: the same said twice.
        let at = (base[5] & !0xfff) + (s(0x24)[0] & !63);
        assert_eq!((s(0x24)[0] & 1, s(0x0e)[0] & 1), (1, 1));
        let (common, low, high) = (self.seen(at), self.seen(at + 4), self.seen(at + 8));
        assert_eq!((common, high), (0, 3));
        let ps_blend = s(0x4d)[0];
        assert_eq!(ps_blend >> 30, 1, "no picture is written");
        assert_eq!(ps_blend >> 29 & 1, low >> 31);
        let blend = low >> 31 == 1;
        if blend {
            let factors = [bits(low, 30, 26), bits(low, 25, 21), bits(low, 17, 13)];
            assert_eq!((factors, bits(low, 12, 8)), ([3, 0x13, 3], 0x13));
            // The top byte stays as it is.
            assert_eq!((bits(low, 20, 18), bits(low, 7, 0)), (0, 1 << 3));
            let same = [(18, 14), (13, 9), (28, 24), (23, 19)].map(|(a, b)| bits(ps_blend, a, b));
            assert_eq!(same, [3, 0x13, 3, 0x13]);
        }
        let depths = (base[5] & !0xfff) + s(0x23)[0];
        let range = [self.seen(depths), self.seen(depths + 4)].map(f32::from_bits);
        assert!(range[0] < 0.0 && range[1] > 1.0);
        let dynamic = base[5] & !0xfff;
        let (extent, cut) = (dynamic + s(0x21)[0], dynamic + s(0x0f)[0]);
        assert_eq!((s(0x21)[0] % 64, s(0x0f)[0] % 32), (0, 0));
        let extent = [48, 52, 56, 60].map(|n| f32::from_bits(self.seen(extent + n)));
        assert_eq!(extent, [0.0, w as f32, 0.0, h as f32]);
        let cut = [self.seen(cut), self.seen(cut + 4)];
        assert_eq!(cut, [0, (h - 1) << 16 | (w - 1)]);
        // Pixels whose middle is inside.
        let [a, b, c] = corners[..] else { panic!() };
        for y in 0..h {
            for x in 0..w {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let inside = match s(0x4b)[0] {
                    15 => {
                        // Bottom right, bottom left, top left.
                        assert!(a.1 == b.1 && b.0 == c.0 && a.0 > b.0 && b.1 > c.1);
                        px > b.0 && px < a.0 && py > c.1 && py < a.1
                    }
                    4 => {
                        let side = |p: (f32, f32), q: (f32, f32)| {
                            (q.0 - p.0) * (py - p.1) - (q.1 - p.1) * (px - p.0)
                        };
                        side(a, b) > 0.0 && side(b, c) > 0.0 && side(c, a) > 0.0
                    }
                    t => panic!("topology {t}"),
                };
                if !inside {
                    continue;
                }
                let at = v[8] + y * line + x * 4;
                let old = if blend { self.seen(at) } else { 0 };
                let mut new = 0;
                for (n, shift) in [16, 8, 0, 24].into_iter().enumerate() {
                    let there = (old >> shift & 255) as f32 / 255.0;
                    let sum = if blend {
                        colour[n] * colour[3] + there * (1.0 - colour[3])
                    } else {
                        colour[n]
                    };
                    new |= ((sum * 255.0).round() as u32) << shift;
                }
                if blend {
                    new = new & 0xff_ffff | old & 0xff00_0000;
                }
                self.paint(at, new);
            }
        }
        if let Some(at) = self.wrong_tint {
            self.put(at, 0);
        }
    }

    /// Run a pixel program of constants: volume 7, "Execution Unit
    /// Instruction Format". Returns red, green, blue, opacity.
    fn program(&mut self, mut at: u32) -> [f32; 4] {
        let mut registers: HashMap<u32, f32> = HashMap::default();
        for _ in 0..16 {
            let i: Vec<u32> = (0..4).map(|n| self.seen(at + n * 4)).collect();
            at += 16;
            // Fields by their place in the 128 bits.
            let f = |high: u32, low: u32| bits(i[low as usize / 32], high % 32, low % 32);
            assert_eq!(f(23, 21), 4, "16 channels");
            assert_eq!((f(8, 8), f(20, 16), f(31, 28), f(15, 9)), (0, 0, 0, 0));
            match f(6, 0) {
                // mov
                0x01 => {
                    assert_eq!((f(36, 35), f(40, 37), f(62, 61)), (1, 7, 1));
                    assert_eq!((f(42, 41), f(46, 43)), (3, 7), "not a float number");
                    assert_eq!((f(52, 48), f(63, 63), f(27, 24)), (0, 0, 0));
                    // "Non-present Operands": the null register, and of the
                    // kind of the first.
                    assert_eq!((f(90, 89), f(94, 91)), (0, 7), "the other source");
                    for n in 0..2 {
                        registers.insert(f(60, 53) + n, f32::from_bits(i[3]));
                    }
                }
                // sendc
                0x32 => {
                    assert_eq!(f(27, 24), 5, "not the render cache");
                    assert_eq!((f(36, 35), f(60, 53)), (0, 0), "an answer");
                    assert_eq!((f(42, 41), f(90, 89)), (1, 3));
                    assert_eq!((f(79, 77), f(94, 91), f(88, 80), f(68, 64)), (0, 0, 0, 0));
                    let m = i[3];
                    assert_eq!(m >> 31, 1, "the program never ends");
                    assert_eq!((bits(m, 28, 25), bits(m, 24, 20)), (8, 0), "lengths");
                    assert_eq!((m >> 19 & 1, bits(m, 17, 14)), (0, 12));
                    assert_eq!((m >> 12 & 1, bits(m, 11, 8), m & 255), (1, 0, 0));
                    let from = f(76, 69);
                    assert!(from >= 112 && from + 8 <= 128, "the last message");
                    return [0, 2, 4, 6].map(|n| {
                        let pair = [registers[&(from + n)], registers[&(from + n + 1)]];
                        assert_eq!(pair[0], pair[1]);
                        pair[0]
                    });
                }
                o => panic!("instruction {o:#x}"),
            }
        }
        panic!("the program does not end");
    }
}

#[test]
fn tints_are_exact_and_stay_inside() {
    for (w, h) in [(800, 600), (1920, 1080)] {
        let mut c = Card::new(1920, 1080);
        let mut e = start(&mut c);
        assert_eq!(e.draws, Ok(()));
        c.give(&mut e, w, h);
        for i in 0..w * h {
            *c.bank(0, i) = dot(0, i % w, i / w);
        }
        let screen = Surface::new(0, w, h, 7680).unwrap();
        let some = Rect {
            x: w - 101,
            y: 7,
            w: 101,
            h: h - 7,
        };
        let one = Rect {
            x: 0,
            y: 0,
            w: 1,
            h: 1,
        };
        for (r, color) in [(some, 0x6010_80f0), (one, 0xff12_3456)] {
            c.flushed.clear();
            e.blend(&mut c, screen, r, color).unwrap();
            assert_eq!(c.flushed, [(0, r), (0, r)]);
        }
        for i in 0..w * h {
            let (x, y) = (i % w, i / w);
            let old = dot(0, x, y);
            let got = *c.bank(0, i);
            // The CPU leaves the same: the picture is opaque.
            assert_eq!(got >> 24, old >> 24, "{x},{y}");
            if (x, y) == (0, 0) {
                assert_eq!(got & 0xff_ffff, 0x12_3456);
            } else if x >= w - 101 && y >= 7 {
                for shift in [0, 8, 16] {
                    let (o, n) = (old >> shift & 255, 0x10_80f0 >> shift & 255);
                    let want = (n * 0x60 + o * (255 - 0x60)) as f32 / 255.0;
                    assert!(((got >> shift & 255) as f32 - want).abs() <= 1.0);
                }
            } else {
                assert_eq!(got, old, "{x},{y}");
            }
        }
        assert_eq!(c.stopped, 0, "the card stayed within its memory");
        assert_eq!(c.plain(0x203c), 0, "off between jobs");
        assert_eq!(c.plain(WAKE[1].1), ASLEEP);
    }
}

#[test]
fn tints_outside_the_picture_are_refused() {
    let mut c = Card::new(800, 600);
    let mut e = start(&mut c);
    c.give(&mut e, 800, 600);
    let jobs = c.jobs;
    for (x, y, w, h) in [(800, 0, 1, 1), (0, 600, 1, 1), (0, 0, 0, 5), (1, 0, 800, 1)] {
        let r = Rect { x, y, w, h };
        assert!(e.blend(&mut c, surface(800, 600), r, 0x8000_0000).is_err());
    }
    assert_eq!(c.jobs, jobs);
    assert_eq!(e.draws, Ok(()), "a refusal is no failure");
}

/// Whatever the render engine does, the copies go on.
#[test]
fn copies_do_not_depend_on_drawing() {
    let r = Rect {
        x: 0,
        y: 0,
        w: 8,
        h: 8,
    };
    let target = OWN + 4 * PAGE;
    type Harm = fn(&mut Card);
    let harms: [(Harm, &str); 6] = [
        (|c| c.deaf[1] = 99, "the render engine does not wake up"),
        (
            |c| c.stuck.push(0x7034),
            "a register of the engine did not take its value",
        ),
        (
            |c| c.stuck.push(0xb020),
            "a register of the engine did not take its value",
        ),
        (
            |c| c.hang_drawing = true,
            "the engine did not finish in time",
        ),
        (
            |c| c.stuck.push(0x2038),
            "a register of the engine did not take its value",
        ),
        (
            |c| {
                c.regs.insert(0x229c, 1 << 15);
            },
            "the firmware left the render engine in another mode",
        ),
    ];
    let mut cards: Vec<(Card, &str)> = Vec::new();
    for (harm, why) in harms {
        let mut c = Card::new(800, 600);
        harm(&mut c);
        cards.push((c, why));
    }
    let mut c = Card::new(800, 600);
    c.wrong_tint = Some(target);
    cards.push((c, "the triangle test has wrong pixels"));
    for (mut c, why) in cards {
        let mut e = Engine::start(&mut c, OURS).unwrap();
        assert_eq!(e.draws, Err(why));
        c.give(&mut e, 800, 600);
        let jobs = c.jobs;
        assert!(e.blend(&mut c, surface(800, 600), r, 0x8000_0000).is_err());
        assert_eq!(c.jobs, jobs, "nothing is drawn any more");
        e.present(&mut c, surface(800, 600), r).unwrap();
        assert_eq!(c.plain(0x203c) & 1, 0, "the drawing ring is off");
    }
    // A hang that stops the blitter as well: over with the reset, or no
    // copies are offered.
    let mut c = Card::new(800, 600);
    c.hang_drawing = true;
    c.hang_spreads = true;
    let mut e = Engine::start(&mut c, OURS).unwrap();
    assert!(e.draws.is_err() && !c.restarts.is_empty() && !c.hang);
    c.give(&mut e, 800, 600);
    e.present(&mut c, surface(800, 600), r).unwrap();
    let mut c = Card::new(800, 600);
    c.hang_drawing = true;
    c.hang_spreads = true;
    c.stuck.push(0x941c);
    assert!(Engine::start(&mut c, OURS).is_err());
    assert_eq!(c.plain(0x203c) & 1, 0);
    // Later on, too.
    let mut c = Card::new(800, 600);
    let mut e = start(&mut c);
    c.give(&mut e, 800, 600);
    c.hang_drawing = true;
    assert!(e.blend(&mut c, surface(800, 600), r, 0x8000_0000).is_err());
    c.hang_drawing = false;
    assert!(e.blend(&mut c, surface(800, 600), r, 0x8000_0000).is_err());
    e.present(&mut c, surface(800, 600), r).unwrap();
}
