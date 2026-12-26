// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Vertex programs, carried out from their bits, beside the processor's.
use super::{super::vertex, *};
use sefar_3d::shader::Port;
use vertex::{MOST_FETCHED, hand_through};

/// What the thread writes for each of its vertices, as the manual puts it
/// into their places: a number counts if the header and the thread's mask
/// both say so. Nothing if the thread does not end. `handles`: where the two
/// go; one vertex alone has the same twice (volume 2 part 1, 3.4).
pub fn places(
    code: &[u32],
    r: &mut Registers,
    given: usize,
    started: u8,
    (rough, whole): (f32, bool),
    sampler: &mut Sampler,
) -> Option<Vec<(u32, usize, u32)>> {
    let own = r[0];
    let Sent::Corners(all, mask) = run_any(code, r, given, started, rough, whole, sampler)? else {
        panic!("colors from a vertex program");
    };
    let (header, data) = all.split_first().unwrap();
    assert_eq!(header[..2], own[..2], "other handles");
    let mask = header[5] >> 8 & u32::from(mask);
    let mut written = Vec::new();
    for (n, line) in data.iter().enumerate() {
        for (k, &v) in line.iter().enumerate() {
            if mask >> k & 1 != 0 {
                written.push((header[k / 4] & 0xffff, n * 4 + k % 4, v));
            }
        }
    }
    let mut seen: Vec<_> = written.iter().map(|w| (w.0, w.1)).collect();
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen.len(), written.len(), "two corners in one place");
    Some(written)
}

/// The thread's own register; bits that promise nothing are set.
pub fn own(handles: [u32; 2]) -> [u32; 8] {
    let [a, b] = handles;
    [
        0xabcd << 16 | a,
        0x1234 << 16 | b,
        0,
        0,
        0,
        0xffff_fe05,
        77,
        0,
    ]
}

type Given = Vec<[u32; 8]>;

/// Both corners from the card, each four numbers in front, the place, then
/// the groups; and the same from the processor.
fn both(
    p: &Program,
    links: &[usize],
    given: &Given,
    uniforms: &[(u32, &[u8])],
    single: bool,
) -> [Vec<u32>; 2] {
    let c = vertex::compile(p, links).unwrap();
    let k = &c.kernel;
    let mut r = [[0x7fc0_dead; 8]; 128];
    let one = single || c.alone;
    r[0] = own(if one { [64, 64] } else { [64, 96] });
    // The same numbers for both programs: those of the first two lanes.
    for (n, location) in c.fetched.iter().enumerate() {
        for part in 0..4 {
            let same = |i: &Port| (i.location, i.component) == (*location, part);
            if let Some(i) = p.inputs.iter().position(same) {
                r[1 + n][part as usize] = given[i][0];
                r[1 + n][part as usize + 4] = if one { 0x7fc0_dead } else { given[i][1] };
            }
        }
    }
    let words = |b: u32| {
        let bytes = uniforms.iter().find(|u| u.0 == b).map_or(&[][..], |u| u.1);
        let all = bytes.as_chunks::<4>().0.iter();
        all.map(|b| u32::from_le_bytes(*b)).collect::<Vec<u32>>()
    };
    let lists: Vec<Vec<u32>> = p.buffers.iter().map(|b| words(*b)).collect();
    let mut ask = |a: Ask| match a {
        Ask::Entry(surface, n) => {
            let v = k.views[surface as usize - 1];
            let l = &lists[v.buffer as usize];
            let at = |n: u64| l.get(n as usize).copied().unwrap_or(0);
            match v.four {
                true => core::array::from_fn(|i| at(u64::from(n) * 4 + i as u64)),
                false => [at(n.into()), 0, 0, 1],
            }
        }
        Ask::Look(..) => panic!("no textures here"),
    };
    let registers = 1 + c.fetched.len().next_multiple_of(2).max(2);
    let started = if one { 0x0f } else { 0xff };
    let good = (0.0, true);
    let written = places(&k.words, &mut r, registers, started, good, &mut ask).unwrap();
    let size = (2 + k.groups as usize).next_multiple_of(2) * 4;
    let vertices = if one { 1 } else { 2 };
    let mut card = vec![None; size * vertices];
    for (handle, at, v) in written {
        let slot = &mut card[(handle as usize - 64) / 32 * size + at];
        assert!(slot.replace(v).is_none());
    }
    let card: Option<Vec<u32>> = card.into_iter().collect();

    let mut m = sefar_3d::Machine::new(p, uniforms, &[]);
    for (i, v) in p.inputs.iter().zip(given) {
        m.regs[i.reg as usize][..8].copy_from_slice(v);
    }
    assert_eq!(m.run(0xff).unwrap(), 0xff);
    let place = p.special_out.iter().find(|s| s.0 == Special::Position);
    let place = place.unwrap().1;
    let mut cpu = Vec::new();
    for lane in 0..vertices {
        let mut one = vec![0; size];
        for n in 0..4 {
            one[4 + n] = m.regs[place as usize + n][lane];
        }
        for (n, link) in links.iter().enumerate() {
            one[8 + n] = m.regs[p.outputs[*link].reg as usize][lane];
        }
        cpu.extend(one);
    }
    [card.expect("not all written"), cpu]
}

/// A pixel program as one for vertices, whose place are the colors.
pub fn as_vertices(p: &Program) -> Program {
    let (mut p, place) = (p.clone(), p.registers);
    p.registers += 4;
    for b in p.blocks.iter_mut().filter(|b| b.end == End::Done) {
        let copy = |(n, o): (u32, &Port)| Op::One(One::Copy, place + n, o.reg);
        b.ops.extend((0..).zip(&p.outputs).map(copy));
    }
    p.stage = Stage::Vertex;
    p.special_out = vec![(Special::Position, place)];
    p
}

fn load(name: &str, stage: Stage) -> Program {
    let file = format!("{}/{name}.spv", env!("SHADERS"));
    Program::new(&sefar_3d::words(&std::fs::read(file).unwrap()), stage).unwrap()
}

#[test]
fn vertex_programs_are_the_references() {
    let mut all = Vec::new();
    for how in ["O", "O0"] {
        for name in ["cube", "picture", "room", "flat"] {
            let name = format!("{name}.vert.{how}");
            all.push((name.clone(), load(&name, Stage::Vertex)));
        }
        for name in ["ways", "sums", "whole", "given"] {
            let name = format!("{name}.frag.{how}");
            all.push((name.clone(), as_vertices(&load(&name, Stage::Fragment))));
        }
    }
    let mut seed = 9u32;
    let mut next = move || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        ((seed ^ seed >> 15) % 100_000) as f32 / 100_000.0
    };
    let numbers = sefar_3d::test_numbers();
    let mut uniforms: Vec<(u32, Vec<u8>)> = numbers.to_vec();
    let mut block = |many: usize| (0..many).flat_map(|_| next().to_le_bytes()).collect();
    if !uniforms.iter().any(|u| u.0 == 0) {
        uniforms.push((0, block(64)));
    }
    if !uniforms.iter().any(|u| u.0 == 2) {
        let c = [0.3f32.to_bits(), 0.5f32.to_bits(), 96];
        uniforms.push((2, c.iter().flat_map(|v| v.to_le_bytes()).collect()));
    }
    let uniforms: Vec<(u32, &[u8])> = uniforms.iter().map(|(b, all)| (*b, &all[..])).collect();
    let mut seed = 77u32;
    let mut next = move || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (((seed ^ seed >> 15) % 100_000) as f32 / 100_000.0).to_bits()
    };
    for (name, p) in &all {
        let links: Vec<usize> = (0..p.outputs.len()).rev().collect();
        let c = match vertex::compile(p, &links) {
            Ok(c) => c,
            Err(why) => panic!("{name}: {why}"),
        };
        println!(
            "{name}: {} steps, {:?}, alone {}",
            c.kernel.words.len() / 4,
            c.fetched,
            c.alone
        );
        let mut far = 0;
        for round in 0..400 {
            let each = (0..p.inputs.len()).map(|_| core::array::from_fn(|_| next()));
            let [card, cpu] = both(p, &links, &each.collect(), &uniforms, round % 3 == 0);
            assert_eq!(card.len(), cpu.len());
            for (a, b) in card.iter().zip(&cpu) {
                let (x, y) = (f32::from_bits(*a), f32::from_bits(*b));
                far += usize::from(a != b && !((x - y).abs() <= 1e-3 * y.abs().max(1.0)));
            }
        }
        // As with pixels: where a number lies right at a step.
        assert!(far <= 8, "{name}: {far} apart");
    }
}

#[test]
fn what_no_vertex_program_may_do_is_refused() {
    let why = |p: &Program, links: &[usize]| vertex::compile(p, links).err();
    let room = load("room.vert.O", Stage::Vertex);
    assert_eq!(why(&room, &[99]), Some("an output that is not there"));
    let calc = load("calc.vert.O", Stage::Vertex);
    assert_eq!(why(&calc, &[]), Some("the number of a vertex"));
    let look = as_vertices(&load("lookup.frag.O", Stage::Fragment));
    assert_eq!(why(&look, &[]), Some("a texture for corners"));
    let holes = as_vertices(&load("holes.frag.O", Stage::Fragment));
    assert_eq!(why(&holes, &[]), Some("something only pixels have"));
    let mut none = room.clone();
    none.special_out.clear();
    assert_eq!(why(&none, &[]), Some("a vertex program without a position"));
    let mut wide = room.clone();
    let first = wide.inputs[0];
    wide.inputs = (0..=MOST_FETCHED as u32)
        .map(|n| Port {
            location: n,
            ..first
        })
        .collect();
    assert_eq!(why(&wide, &[]), Some("too many things of a vertex"));
}

#[test]
fn finished_corners_are_handed_through() {
    for groups in 1..=6u32 {
        let c = hand_through(groups);
        let mut r = [[0x7fc0_dead; 8]; 128];
        r[0] = own([32, 64]);
        for n in 0..c.fetched.len() {
            r[1 + n] = core::array::from_fn(|k| (n * 8 + k + 1) as u32);
        }
        let want = r;
        let registers = 1 + c.fetched.len().next_multiple_of(2);
        let mut none = |_: Ask| panic!("nothing to look up");
        let code = &c.kernel.words;
        let all = places(code, &mut r, registers, 0xff, (0.0, true), &mut none).unwrap();
        assert_eq!(all.len() % 16, 0);
        for (handle, at, v) in all {
            let second = (handle as usize / 32 - 1) * 4;
            let should = match (at / 4).checked_sub(1).filter(|n| *n < c.fetched.len()) {
                Some(n) => want[1 + n][second + at % 4],
                None => 0,
            };
            assert_eq!(v, should);
        }
    }
}
