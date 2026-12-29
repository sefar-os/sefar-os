// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Draws with programs on the model. What a triangle, a texture or a
//! program's instruction does is the same on this card and on an HD
//! Graphics 4000, so the model of that one (`../gen7_tests.rs`) draws. What
//! differs is how it is said: every word is read here by the tables of the
//! Kaby Lake volumes, held to their rules, and told the other model in its
//! own words. Nothing in this file is taken from the driver's own files:
//! it is a second reading of the same volumes.
use super::{
    super::gen7::tests::{Outer, TABLES},
    drawing::bits,
    *,
};
use std::rc::Rc;

/// What the older card's own tables are put at, after this card's.
const HIDES: u32 = 0x80_0000;
const COLORS: u32 = 0x80_0040;

/// Is it one of a program at all, or do its reserved bits say no?
pub fn reads(w: [u32; 4]) -> Option<[u32; 4]> {
    std::panic::catch_unwind(|| older(w)).ok()
}

/// An instruction (volume 7, "EU Instruction Format", one or two sources,
/// sixteen bytes) in the older card's words.
pub fn older(w: [u32; 4]) -> [u32; 4] {
    let f = |high: u32, low: u32| bits(w[low as usize / 32], high % 32, low % 32);
    let code = f(6, 0);
    // Not a short one, each number on its own, no hazards left to the
    // program, the first quarter, the accumulator is not written, nothing
    // is cut to 0..1.
    assert_eq!((f(15, 7), f(31, 28)), (0, 0), "{code:#x}: controls");
    assert_eq!((f(47, 47), f(63, 63), f(95, 95)), (0, 0, 0), "{code:#x}");
    let (to, kind_to) = (f(36, 35), f(40, 37));
    let (a, kind_a) = (f(42, 41), f(46, 43));
    let (b, mut kind_b) = (f(90, 89), f(94, 91));
    assert!([kind_to, kind_a, kind_b].iter().all(|k| *k < 8), "kinds");
    let (mut from, mut last) = (w[2] & 0x1ff_ffff, w[3]);
    // Bit 15: an address from a register.
    assert_eq!(from >> 15 & 1, 0);
    const REGISTER: u32 = 1;
    const NUMBER: u32 = 3;
    let one = matches!(code, 0x01 | 0x04 | 0x45) || code == 0x38 && !matches!(f(27, 24), 9..=13);
    match code {
        // mov, not, rndd, math of one number: "Non-present Operands".
        _ if one => {
            assert_eq!((b, kind_b), (0, kind_a), "{code:#x}: who is not there");
            assert!(if a == NUMBER { from == 0 } else { last == 0 });
        }
        // jmpi: from the instruction after it on, in bytes.
        0x20 => {
            assert_eq!((b, kind_b), (NUMBER, 1));
            assert_eq!((f(23, 21), f(34, 34)), (0, 1), "one, whoever is lit");
            assert_eq!(last % 16, 0, "into the middle of an instruction");
            last = (last as i32 / 8) as u32;
        }
        // send: the parts of its second word (94:91, 88:85, 83:80, 67:64)
        // and what lies between them are 0, the register is whole.
        0x31 => {
            assert_eq!((a, b), (REGISTER, NUMBER));
            assert_eq!((kind_b, from & !(255 << 5)), (0, 0), "a longer message");
            assert_eq!(last >> 29 & 3, 0);
            from |= 0x8d << 16;
            kind_b = 1;
            // To the memory of vertices: which of both corners is meant.
            if f(27, 24) == 6 {
                assert_eq!(last & 0x7_ffff, 1 << 15, "two corners, from the start");
                let long = last >> 25 & 15;
                assert!((2..=9).contains(&long), "{long} registers");
                last ^= 1 << 15 | 1 << 14;
            }
        }
        // sel, and, or, xor, shr, shl, asr, cmp, add, mul, pln, math.
        0x02 | 0x05..=0x09 | 0x0c | 0x10 | 0x40 | 0x41 | 0x5a | 0x38 => {
            assert_ne!((a, b), (NUMBER, b), "only the last is a number");
            assert!(b == NUMBER || b == REGISTER && last >> 25 == 0 && last >> 15 & 1 == 0);
        }
        _ => panic!("instruction {code:#x}"),
    }
    // For these a sign is a different thing here ("Source Modifier").
    if (0x04..=0x07).contains(&code) {
        let sign = |v: u32| v >> 13 & 3;
        assert!(sign(from) == 0 && (b != REGISTER || sign(last) == 0));
    }
    [
        w[0] | f(34, 34) << 9,
        w[1] & 0xffff_0000 | kind_b << 12 | b << 10 | kind_a << 7 | a << 5 | kind_to << 2 | to,
        // Which flag.
        f(33, 32) << 25 | from,
        last,
    ]
}

/// What the older card is told.
#[derive(Default)]
struct Older {
    set: super::super::gen7::tests::HashMap<u32, Vec<u32>>,
    /// Of tables and programs, by their distance from the first.
    words: Vec<(u32, u32)>,
}
impl Older {
    fn put(&mut self, at: u32, words: &[u32]) {
        let all = words.iter().enumerate();
        self.words.extend(all.map(|(n, v)| (at + n as u32 * 4, *v)));
    }
    /// A command without the older card's first word, which nobody reads.
    fn set(&mut self, op: u32, words: &[u32]) {
        let mut all = vec![op << 16];
        all.extend(words);
        self.set.insert(op, all);
    }
}

impl Card {
    /// Whether it ends.
    pub(super) fn programs(
        &mut self,
        state: &HashMap<u32, Vec<u32>>,
        base: &[u32],
        prim: &[u32],
    ) -> bool {
        let mut t = Older::default();
        let s = |id: u32| state[&id].as_slice();
        let zero = |id: u32| assert!(s(id).iter().all(|&v| v == 0), "{id:#x}: {:x?}", s(id));
        // One place for all tables and programs, and how much is there.
        let at = base[3] & !0xfff;
        assert_eq!([base[5] & !0xfff, base[9] & !0xfff], [at; 2]);
        let room = |v: u32| v >> 12 << 12;
        let (tables, code) = (room(base[12]), room(base[14]));

        // Volume 7, "URB Allocation": as for the desktop's tints.
        let (places, bytes) = self.places(state);
        for id in [0x0c, 0x4a, 0x4c, 0x52, 0x07, 0x04, 0x51, 0x119] {
            zero(id);
        }
        for id in [0x11, 0x1b, 0x1c, 0x1d, 0x1e, 0x15, 0x16, 0x17, 0x19, 0x1a] {
            zero(id);
        }
        // Samplers and surfaces of stages that are off.
        for id in [0x27, 0x28, 0x29, 0x2b, 0x2c, 0x2d, 0x2e] {
            zero(id);
        }
        // "3DSTATE_MULTISAMPLE", "_SAMPLE_MASK", "_SAMPLE_PATTERN": one in
        // the middle of the pixel, or four, whose places are the fourth
        // word from the end but one.
        let several = match s(0x0d) {
            [0] => false,
            [4] => true,
            other => panic!("samples {other:x?}"),
        };
        let (mask, spots) = (s(0x18)[0], s(0x11c));
        assert!(if several { mask < 16 } else { mask == 1 });
        assert_eq!(spots[7], 0x88_8888, "not the pixel's middle");
        let places_of = if several { spots[6] } else { 0 };
        t.set(0x790d, &[u32::from(several) << 2, places_of, 0]);
        t.set(0x7818, &[mask]);

        // What is drawn.
        let (indexed, form) = (prim[0] >> 8 & 1, prim[0] & 63);
        assert_eq!((prim[0] & !0x13f, s(0x4b)), (0, &[form][..]));
        assert_eq!(prim[2..], [0, 1, 0, 0]);
        let prim = [0x7b00_0005, indexed << 8 | form, prim[1], 0, 1, 0, 0];

        // Corners ("VERTEX_BUFFER_STATE", "VERTEX_ELEMENT_STATE").
        let vb = s(0x08);
        assert_eq!((vb[0] & !0xfff, vb[2]), (1 << 14, 0));
        assert!(vb[0] & 0xfff <= 2048 && vb[3] != 0);
        t.set(0x7808, &[vb[0], vb[1], vb[1] + (vb[3] - 1), 0]);
        let ve = s(0x09);
        assert!(ve.len() / 2 <= 34 && ve.len() * 8 <= bytes as usize);
        for e in ve.chunks(2) {
            assert_eq!((e[0] >> 25, e[0] >> 15 & 1, e[0] >> 12 & 7), (1, 0, 0));
            assert_eq!((e[1] >> 31, e[1] & 0x8888_ffff), (0, 0));
        }
        t.set(0x7809, ve);
        let i = s(0x0a);
        assert_eq!((i[0], i[2]), (2 << 8, 0), "whole numbers of 32 bits");
        if indexed != 0 {
            t.set(0x780a, &[i[1], i[1] + i[3] - 1]);
            t.set.get_mut(&0x780a).unwrap()[0] = 0x780a_0201;
        }
        t.set(0x7830, s(0x30));

        // Their program ("3DSTATE_VS").
        let vs = s(0x10);
        let own = vs[6] & 1 != 0;
        if own {
            assert_eq!([vs[1], vs[3], vs[4]], [0; 3]);
            assert_eq!(vs[2] & !(1 << 31 | 255 << 18), 0, "samplers, or others");
            assert_eq!((vs[5] >> 20, vs[5] & 0x7ff), (1, 0), "after r0");
            let threads = (vs[6] >> 23) + 1;
            assert_eq!(vs[6] & 0x7f_fffe, 0, "two corners, not eight");
            assert!(threads <= 336 && (threads <= 64 || places > 64));
            assert_eq!(vs[7] >> 21, 1, "after the header and the place");
            let surfaces = vs[2] >> 18 & 255;
            t.set(
                0x7810,
                &[vs[0], vs[2], 0, vs[5], 1 | (threads.min(128) - 1) << 25],
            );
            t.set(0x7826, s(0x26));
            self.code(&mut t, at, vs[0], code);
            // The first of its surfaces is none it asks for.
            for n in 1..surfaces {
                self.surface_of(&mut t, at, s(0x26)[0], n, tables);
            }
        } else {
            zero(0x10);
            zero(0x26);
            t.set(0x7810, &[0; 5]);
        }

        // Volume 2a, "3DSTATE_CLIP", "_SF", "_RASTER".
        let (clip, sf, raster) = (s(0x12), s(0x13), s(0x50));
        let cuts = clip[1] >> 31 != 0;
        let by_corner = sf[0] >> 11 & 1 != 0;
        assert_eq!(clip[0], 0);
        assert_eq!(sf[0] >> 1 & 1 != 0, cuts, "places in pixels are not cut");
        // Lines have a width with samples, in 1/128 from bit 12 on, and are
        // covered by them ("DX Multisample Rasterization Enable").
        let line = sf[0] >> 12 & 0x3_ffff;
        assert_eq!(line, u32::from(several) * 128);
        assert_eq!(raster[0] >> 12 & 1, u32::from(several));
        let known = 1 << 11 | 1 << 1 | 0x3_ffff << 12;
        assert_eq!((sf[0] & !known, sf[1], sf[2]), (0, 0, 0));
        let known = 1 << 26 | 1 << 21 | 3 << 16 | 1 << 12 | 1 << 9 | 1 << 1 | 1;
        assert_eq!((raster[3], raster[0] & !known), (0, 0), "{:#x}", raster[0]);
        // Near and far are cut, or neither.
        let deep = raster[0] >> 26 & 1;
        assert_eq!((deep, u32::from(cuts)), (raster[0] & 1, deep));
        if cuts {
            assert_eq!(clip[1] & 0x2fff_ffff, 0, "{:#x}", clip[1]);
        } else {
            assert_eq!((clip[1], clip[2]), (1 << 9 | 4 << 13, 0), "divided by w");
        }
        t.set(
            0x7812,
            &[
                1 << 16,
                clip[1] & 7 << 29 | clip[1] & 1 << 28 | deep << 27,
                clip[2],
            ],
        );
        t.set(
            0x7813,
            &[
                // The depths' format, which here goes without saying.
                1 << 12
                    | u32::from(by_corner) << 11
                    | (raster[0] >> 9 & 1) << 9
                    | u32::from(cuts) << 1
                    | raster[0] >> 21 & 1,
                (raster[0] >> 16 & 3) << 29
                    | line << 18
                    | (raster[0] >> 1 & 1) << 11
                    | u32::from(several) * 3 << 8,
                0,
                raster[1],
                raster[2],
            ],
        );
        let view = s(0x21)[0];
        assert!(view % 64 == 0 && view + 64 <= tables);
        let m: [u32; 16] = core::array::from_fn(|n| self.seen(at + view + n as u32 * 4));
        t.put(view, &m[..6]);
        t.set(0x7821, &[view]);
        assert_eq!(m[6..8], [0; 2]);
        let guard = [8, 9, 10, 11].map(|n| f32::from_bits(m[n]));
        assert!(guard[0] < guard[1] && guard[2] < guard[3]);
        let extent = [12, 13, 14, 15].map(|n| f32::from_bits(m[n]));
        let scissor = s(0x0f)[0];
        assert!(scissor % 32 == 0 && scissor + 8 <= tables);
        let cut = [0, 4].map(|n| self.seen(at + scissor + n));
        t.put(scissor, &cut);
        t.set(0x780f, &[scissor]);
        // What the scissors leave must be within what the view lets through
        // ("SF_CLIP_VIEWPORT", "X Max ViewPort").
        let [left, right, top, bottom] = extent;
        assert!(left <= (cut[0] & 0xffff) as f32 && right >= (cut[1] & 0xffff) as f32 + 1.0);
        assert!(top <= (cut[0] >> 16) as f32 && bottom >= (cut[1] >> 16) as f32 + 1.0);

        // "3DSTATE_SBE": how many numbers a pixel gets, all four of each.
        let sbe = s(0x1f);
        let (groups, length) = (sbe[0] >> 22 & 63, sbe[0] >> 11 & 31);
        assert_eq!(
            (sbe[0] >> 28, sbe[0] >> 16 & 63, sbe[0] >> 5 & 63),
            (3, 0, 1)
        );
        assert_eq!((sbe[0] & 31, sbe[2]), (0, 0), "flat ones");
        assert!(length >= 1 && (length + 1) * 32 <= bytes);
        assert!(!own || vs[7] == 1 << 21 | length << 16, "its own say");
        for n in 0..groups {
            assert_eq!(
                sbe[3 + n as usize / 16] >> (n % 16 * 2) & 3,
                3,
                "part of {n}"
            );
        }
        t.set(0x781f, &[groups << 22 | length << 11 | 1 << 4]);
        t.set.get_mut(&0x781f).unwrap().resize(11, 0);
        t.set.get_mut(&0x781f).unwrap()[10] = sbe[1];

        // "3DSTATE_WM", "_PS", "_PS_EXTRA".
        let (ps, extra) = (s(0x20), s(0x4f)[0]);
        assert_eq!(s(0x14), [1 << 11], "with perspective, in the middle");
        let (kills, far) = (extra >> 28 & 1, extra >> 24 & 1);
        assert_eq!(extra & !(1 << 28 | 1 << 24 | 1 << 8), 1 << 31);
        assert!(groups == 0 || extra >> 8 & 1 == 1, "its numbers are off");
        let by_samples = u32::from(several) * 3;
        t.set(
            0x7814,
            &[
                1 << 29 | 1 << 11 | far << 20 | kills << 25 | by_samples,
                // Once for each pixel ("Pixel Shader Is Per Sample" is off).
                u32::from(several) << 31,
            ],
        );
        assert_eq!([ps[1], ps[3], ps[4]], [0; 3]);
        assert_eq!((ps[2] & !(7 << 27 | 255 << 18), &ps[7..]), (0, &[0; 4][..]));
        assert_eq!(ps[5] & 0x7f_ffff, 1, "eight at once, and no more");
        assert_eq!(ps[6] & !(127 << 16), 0);
        let threads = (ps[5] >> 23) + 1;
        assert!((2..=64).contains(&threads), "{threads}");
        // Many are at work if many corners are.
        assert!(places <= 64 || self.was_told("next: threads, "));
        let threads = if places > 64 { 86 } else { 48 };
        t.set(
            0x7820,
            &[ps[0], ps[2], 0, (threads - 1) << 24 | 1 << 10 | 1, ps[6]],
        );
        self.code(&mut t, at, ps[0], code);

        // The picture, textures and buffers.
        let surfaces = ps[2] >> 18 & 255;
        t.set(0x782a, s(0x2a));
        t.set(0x782f, s(0x2f));
        self.art.sides.clear();
        for n in 0..surfaces {
            self.surface_of(&mut t, at, s(0x2a)[0], n, tables);
        }
        for n in 0..(ps[2] >> 27) * 4 {
            self.sampler_of(&mut t, at, s(0x2f)[0], n, tables);
        }
        let picture = self.seen(at + s(0x2a)[0]);
        let v: Vec<u32> = (0..16).map(|n| self.seen(at + picture + n * 4)).collect();
        // The picture may end before what the card is told of its memory.
        let (rect, line) = (s(0x100), (v[3] & 0x3_ffff) + 1);
        assert_eq!((rect[0], rect[2]), (0, 0));
        t.set(0x7900, rect);
        let size = match several {
            true => (((v[2] >> 16) + 1) * 4 - 1) << 16 | (line / 4 - 1),
            false => v[2],
        };
        assert!(several || rect[1] == v[2], "not all of the picture");
        self.read_ahead(v[8], size, line);

        // "3DSTATE_DEPTH_BUFFER", "_STENCIL_BUFFER", "_WM_DEPTH_STENCIL".
        let (depth, stencil, hides) = (s(0x05), s(0x06), s(0x4e));
        assert_eq!((depth[2], depth[4], depth[5]), (0, 0, 0));
        // Of depths there is one large picture for all samples.
        let lines = ((v[2] >> 16) + 1) << u32::from(several);
        if depth[0] >> 29 == 1 {
            let high = lines.next_multiple_of(32);
            assert!(depth[6] * 4 >= high && depth[6] < 1 << 15, "{}", depth[6]);
            assert_eq!((depth[0] & 0x07c0_0000, depth[0] >> 18 & 7), (0, 1));
        } else {
            assert_eq!((depth[0], &depth[1..]), (7 << 29 | 1 << 18, &[0; 6][..]));
        }
        t.set(0x7805, &[depth[0], depth[1], depth[3]]);
        let marks = hides[0] >> 3 & 1;
        assert_eq!(stencil[0] >> 31, marks);
        assert_eq!((stencil[0] >> 17 & 0x3fff, stencil[2]), (0, 0));
        assert!(marks == 0 || stencil[3] * 4 >= lines.next_multiple_of(64));
        t.set(0x7806, &[stencil[0] & 0x1_ffff, stencil[1]]);
        let how = |high: u32, low: u32| bits(hides[0], high, low);
        assert_eq!(how(4, 4), marks, "both faces");
        assert_eq!(how(2, 2), marks);
        assert_eq!(depth[0] >> 27 & 1, marks);
        t.put(
            HIDES,
            &[
                marks << 31
                    | how(10, 8) << 28
                    | how(31, 29) << 25
                    | how(28, 26) << 22
                    | how(25, 23) << 19
                    | how(2, 2) << 18
                    | how(4, 4) << 15
                    | how(22, 20) << 12
                    | how(19, 17) << 9
                    | how(16, 14) << 6
                    | how(13, 11) << 3,
                hides[1],
                how(1, 1) << 31 | how(7, 5) << 27 | how(0, 0) << 26,
            ],
        );
        assert_eq!(
            (hides[2] >> 16, how(1, 1) | marks),
            (0, u32::from(depth[0] >> 29 == 1))
        );
        t.set(0x7825, &[HIDES]);
        let range = s(0x23)[0];
        assert!(range % 32 == 0 && range + 8 <= tables);
        let range_is = [0, 4].map(|n| self.seen(at + range + n));
        assert!(f32::from_bits(range_is[0]) <= f32::from_bits(range_is[1]));
        t.put(range, &range_is);
        t.set(0x7823, &[range]);

        // "COLOR_CALC_STATE", "BLEND_STATE", "3DSTATE_PS_BLEND".
        let [color, blend] = [0x0e, 0x24].map(|id| s(id)[0]);
        assert_eq!((color & 63, blend & 63), (1, 1), "they count");
        let (color, blend) = (color & !63, blend & !63);
        assert!(color + 24 <= tables && blend + 12 <= tables);
        let c: Vec<u32> = (0..6).map(|n| self.seen(at + color + n * 4)).collect();
        assert_eq!(c[..2], [0; 2]);
        t.put(COLORS, &[(hides[2] >> 8) << 24 | (hides[2] & 255) << 16, 0]);
        t.put(COLORS + 8, &c[2..]);
        t.set(0x780e, &[COLORS]);
        let [all, low, high] = [0, 4, 8].map(|n| self.seen(at + blend + n));
        let mixes = low >> 31;
        assert_eq!((all, high), (mixes << 30, 3), "the opacity has its own");
        let how = |high: u32, l: u32| bits(low, high, l);
        assert_eq!(low >> 4 & 1, 0);
        t.put(
            blend,
            &[
                mixes * (1 << 31 | 1 << 30)
                    | how(7, 5) << 26
                    | how(17, 13) << 20
                    | how(12, 8) << 15
                    | how(20, 18) << 11
                    | how(30, 26) << 5
                    | how(25, 21),
                (low & 15) << 24 | 3,
            ],
        );
        t.set(0x7824, &[blend | 1]);
        // The same said twice.
        let twice = s(0x4d)[0];
        assert_eq!(twice >> 30, u32::from(low & 15 != 15), "nothing is written");
        assert_eq!(twice >> 29 & 1, mixes);
        let factors = [(28, 24), (23, 19), (18, 14), (13, 9)].map(|(a, b)| bits(twice, a, b));
        assert_eq!(factors, [how(17, 13), how(12, 8), how(30, 26), how(25, 21)]);
        assert_eq!((twice >> 7 & 1, twice & 0x17f), (mixes, 0));

        t.set(0x6101, &[0, TABLES | 1, TABLES | 1]);
        self.art.tables.clear();
        let words = t.words.iter().map(|(at, v)| (TABLES + at, *v));
        self.art.tables.extend(words);
        self.draw_as_the_older(&t, &prim)
    }

    fn draw_as_the_older(&mut self, t: &Older, prim: &[u32]) -> bool {
        // Its speed in its own steps.
        let steps = self.plain(0xa01c) >> 23 & 511;
        let mut art = std::mem::take(&mut self.art);
        art.regs.insert(0xa01c, steps / 3 << 8);
        art.time.set(self.time.get());
        let me = Rc::new(RefCell::new(std::mem::take(self)));
        let (one, two) = (me.clone(), me.clone());
        art.outer = Some(Outer {
            read: Box::new(move |at| one.borrow_mut().seen(at)),
            put: Box::new(move |at, v| two.borrow_mut().paint(at, v)),
        });
        let ends = art.triangles(&t.set, prim);
        art.outer = None;
        *self = Rc::into_inner(me).unwrap().into_inner();
        self.time.set(art.time.get());
        self.art = art;
        if let (Some(at), true) = (self.wrong_inside, self.private.is_some()) {
            self.paint(at, 0);
        }
        ends
    }

    /// How many corners are on their way at once and the bytes of each,
    /// which lie after the constants and before all other stages'.
    pub(super) fn places(&mut self, state: &HashMap<u32, Vec<u32>>) -> (u32, u32) {
        let s = |id: u32| state[&id].as_slice();
        // Vertex memory: constants first (2 KiB units), then corners (8
        // KiB units, 64-byte rows), in half of 768 KiB.
        let ways = self.plain(0x7034);
        assert_eq!((bits(ways, 7, 1), bits(ways, 31, 25)), (48, 48), "ways");
        let constants = bits(s(0x116)[0], 20, 16) * 2 + bits(s(0x116)[0], 5, 0) * 2;
        let vs = s(0x30)[0];
        let (from, rows, count) = (bits(vs, 31, 25) * 8, bits(vs, 24, 16) + 1, vs & 0xffff);
        assert!(constants <= 32 && from >= constants);
        assert!((64..=1856).contains(&count) && count % 8 == 0);
        let to = from * 1024 + count * rows * 64;
        assert!(to <= 384 << 10);
        for id in 0x31..0x34 {
            assert!(bits(s(id)[0], 31, 25) * 8192 >= to && s(id)[0] & 0xffff == 0);
        }
        (count, rows * 64)
    }

    /// A program: as far as there are instructions, and the zeros after it.
    fn code(&mut self, t: &mut Older, at: u32, from: u32, room: u32) {
        assert_eq!(from % 64, 0);
        let mut n = 0;
        let mut zeros = 0;
        while n < 2048 && zeros < 8 {
            assert!(from + n * 16 + 16 <= room, "programs end before");
            let w = core::array::from_fn(|i| self.seen(at + from + n * 16 + i as u32 * 4));
            zeros = if w == [0; 4] { zeros + 1 } else { 0 };
            let w = if w == [0; 4] { w } else { older(w) };
            t.put(from + n * 16, &w);
            n += 1;
        }
    }

    /// Entry `n` of a table of surfaces ("RENDER_SURFACE_STATE").
    fn surface_of(&mut self, t: &mut Older, at: u32, table: u32, n: u32, room: u32) {
        assert_eq!(table & !0xffe0, 0);
        let entry = self.seen(at + table + n * 4);
        t.put(table + n * 4, &[entry]);
        assert!(entry % 64 == 0 && entry + 64 <= room);
        let v: Vec<u32> = (0..16).map(|i| self.seen(at + entry + i * 4)).collect();
        let (kind, format, tiles) = (v[0] >> 29, bits(v[0], 26, 18), bits(v[0], 13, 12));
        assert_eq!(v[1] >> 15, 0, "another caching choice");
        // The picture that is drawn may have four samples.
        let several = n == 0 && t.set[&0x790d][1] != 0;
        assert_eq!([v[4], v[6], v[9]], [u32::from(several) * 2 << 3, 0, 0]);
        assert!(v[10..].iter().all(|v| *v == 0), "{v:x?}");
        assert_eq!(v[7], 0o4567 << 16, "channels in another order");
        let levels = v[5] + 1;
        assert!(levels <= 15);
        let mut first = kind << 29 | format << 18;
        if kind == 4 {
            assert_eq!((v[0], v[1]), (first, 0));
        } else {
            assert_eq!(bits(v[0], 17, 14), 0b0101, "both alignments");
            assert_eq!(v[0] & !(0xffff_c000 | 3 << 12 | 63), 0);
            assert_eq!(bits(v[0], 28, 27), 0, "a list of pictures");
            let faces = v[0] & 63;
            assert_eq!(faces, if kind == 3 { 63 } else { 0 });
            assert_eq!(v[3] >> 18, 0, "deep");
            first |= 1 << 16 | faces;
            if n == 0 {
                assert_eq!((tiles, levels), (u32::from(several) * 3, 1));
                first &= !(1 << 16);
            }
            // Y tiles.
            assert!(tiles == 0 || tiles == 3);
            first |= tiles << 13;
            if several {
                // From one sample to the next: as the older card has it if
                // it is told so (ARYSPC_LOD0), and lines by fours.
                assert_eq!(v[1] * 4, (v[2] >> 16) + 1);
                first |= 1 << 16 | 1 << 10;
            }
            // From one side to the next: all levels have room.
            let (w, h) = ((v[2] & 0x3fff) + 1, (v[2] >> 16) + 1);
            let high = |l: u32| (h >> l).max(1).next_multiple_of(4);
            let right = (2..levels).map(high).sum::<u32>();
            let below = if levels > 1 { high(1) } else { 0 };
            assert!(
                v[1] * 4 >= high(0) + below.max(right),
                "{w} x {h}: {}",
                v[1]
            );
            if kind == 3 {
                let closer = self.fault == Some(gen7::tests::Fault::Closer);
                let side = v[1] * 4 - if closer { 4 } else { 0 };
                self.art.sides.insert(n - 1, side);
            }
        }
        t.put(entry, &[first, v[8], v[2], v[3], v[4], v[5], 0, 0]);
    }

    /// "SAMPLER_STATE". Those past the last count for nothing.
    fn sampler_of(&mut self, t: &mut Older, at: u32, table: u32, n: u32, room: u32) {
        assert!(table % 32 == 0 && table + n * 16 + 16 <= room);
        let v: [u32; 4] = core::array::from_fn(|i| self.seen(at + table + n * 16 + i as u32 * 4));
        // Which level counts: as the older card has it, or as OpenGL.
        let levels = v[0] >> 27 & 3;
        assert!(v[0] >> 29 == 0 && (levels == 0 || levels == 2));
        assert_eq!(v[0] >> 22 & 31, 0, "another first level");
        assert_eq!(v[0] & 0x3fff, 0, "a bias, or other rules");
        assert!(v[1] & 255 == 0 && v[2] & !0xff_ffc0 == 0);
        assert_eq!(v[3] & !(63 << 13 | 0x1ff), 0);
        // A whole texel past every edge ("SAMPLER_INDIRECT_STATE").
        for i in 0..16 {
            assert_eq!(self.seen(at + v[2] + i * 4), 0);
        }
        t.put(v[2], &[0; 4]);
        t.put(table + n * 16, &v);
    }

    /// The CPU may read any line of a program's picture at any time.
    fn read_ahead(&mut self, at: u32, size: u32, line: u32) {
        if self.private.is_none() {
            return;
        }
        let (w, h) = ((size & 0x3fff) + 1, (size >> 16) + 1);
        for y in 0..h {
            // As far as one page goes.
            let mut x = 0;
            while x < w {
                let from = at + y * line + x * 4;
                let many = ((PAGE - from % PAGE) / 4).min(w - x);
                x += many;
                let Some((p, i)) = self.drawn(from) else {
                    continue;
                };
                let mine = |&o: &u64| o != 0 && p >= o && p < o + (16 << 20);
                let Some(n) = self.owned.iter().position(mine) else {
                    continue;
                };
                let there = self.memory.get(&p);
                let first = (p - self.owned[n]) as usize / 4;
                let lines = self.lines.get_mut();
                let lines = lines.page(copy::card::apps::FIRST_BANK + n, first);
                for i in i..i + many as usize {
                    lines[i].get_or_insert((there.map_or(0, |m| m[i]), false));
                }
            }
        }
    }
}
