// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Drawing with programs on this card's model (`tests.rs`, and
//! `programs_model.rs` for how it reads what it is told). The tests both
//! cards must pass are `../gen7_program_tests.rs`; what only this one can
//! have wrong is here.
use super::{
    super::super::{
        gen7::tests::Fault,
        tests::{Card, DEPTHS_AT, Ill, OWNED, PICTURES, SPACES_AT, WORK_AT, start},
    },
    *,
};
use alloc::{string::*, vec, vec::Vec};

fn card() -> Card {
    Card::new(800, 600)
}
fn try_private(c: &mut Card, e: &mut Engine) -> (Done<bool>, Vec<String>) {
    let done = e.try_private(c).map(|inner| inner.is_ok());
    (done, Vec::new())
}
fn nothing_private(c: &Card) {
    assert_eq!(c.plain(0x229c) & 1 << 9, 0);
}
/// So many times 50 MHz, as they are asked for and as the card says them.
fn speed(n: u32) -> u32 {
    n * 3 << 23
}
fn runs(n: u32) -> u32 {
    n * 3 << 23
}
/// From 350 to 1100 MHz.
const LIMITS: u32 = (22 * 3) << 23 | (7 * 3) << 14;
/// For pixels, for corners, and the places for those.
fn threads_of(list: &[Vec<u32>]) -> [u32; 3] {
    let of = |op: u32, n: usize| list.iter().rfind(|w| w[0] >> 16 == op).unwrap()[n];
    let [pixels, corners] = [of(0x7820, 6) >> 23, of(0x7810, 7) >> 23];
    [pixels + 1, corners + 1, of(0x7830, 1) & 0xffff]
}
fn all(s: Surface) -> Rect {
    Rect {
        x: 0,
        y: 0,
        w: s.w,
        h: s.h,
    }
}
/// The same speeds as the other card's model.
fn at_lowest_speed(fault: Option<Fault>) -> Card {
    let mut c = card();
    c.regs.insert(0xa008, speed(7));
    c.regs.insert(0xa01c, runs(7));
    c.regs.insert(0x14_5998, 7 << 16 | 13 << 8 | 22);
    c.fault = fault;
    c
}

include!("../gen7_program_tests.rs");

/// All programs of the tests as the compiler makes them, by their names.
fn programs() -> Vec<(String, Vec<u32>)> {
    use sefar_3d::{Program, Stage};
    let mut out = Vec::new();
    let mut files: Vec<_> = std::fs::read_dir(env!("SHADERS"))
        .unwrap()
        .map(|f| f.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "spv"))
        .collect();
    files.sort();
    for f in files {
        let name = f.file_name().unwrap().to_str().unwrap().to_string();
        let code = sefar_3d::words(&std::fs::read(&f).unwrap());
        if name.contains(".frag") {
            let p = Program::new(&code, Stage::Fragment).unwrap();
            if let Ok(mut k) = eu::compile(&p) {
                out.push((name.clone(), k.words.clone()));
                k.leave_nothing_out();
                out.push((name + ", header", k.words));
            }
        } else {
            let p = Program::new(&code, Stage::Vertex).unwrap();
            let links: Vec<usize> = (0..p.outputs.len()).collect();
            if let Ok(c) = eu::vertex::compile(&p, &links) {
                out.push((name, c.kernel.words));
            }
        }
    }
    for groups in 0..=6 {
        let words = eu::vertex::hand_through(groups).kernel.words;
        out.push((format!("{groups} handed through"), words));
    }
    out
}

/// Every instruction, in this card's bits and read by the manual again, is
/// the one the compiler made; and so is any that differs in one bit, or it
/// is refused.
#[test]
fn programs_mean_the_same_in_other_words() {
    use crate::tests::programs::reads;
    std::panic::set_hook(std::boxed::Box::new(|_| ()));
    let all = programs();
    assert!(all.len() > 60, "{}", all.len());
    let mut seen = std::collections::BTreeSet::new();
    let (mut other, mut refused) = (0, 0);
    let mut wrong = Vec::new();
    for (name, words) in all {
        let mut new = words.clone();
        put::native(&mut new).unwrap();
        for (old, new) in words.as_chunks::<4>().0.iter().zip(new.as_chunks::<4>().0) {
            if *old == [0; 4] {
                assert_eq!(*new, [0; 4]);
                continue;
            }
            if reads(*new) != Some(*old) {
                wrong.push(format!("{name}: {old:08x?} {new:08x?}"));
            }
            // One of each kind is enough for its neighbours.
            if !seen.insert([old[0], old[1], old[2] & !0x1fff, old[3] >> 13]) {
                continue;
            }
            for bit in 0..128 {
                let mut near = *old;
                near[bit / 32] ^= 1 << (bit % 32);
                let mut new = near;
                match put::native(&mut new) {
                    Err(_) => refused += 1,
                    Ok(()) if reads(new) == Some(near) => other += 1,
                    Ok(()) => wrong.push(format!("{name}, bit {bit}: {near:08x?} {new:08x?}")),
                }
            }
        }
    }
    drop(std::panic::take_hook());
    println!("{} kinds, {other} others, {refused} refused", seen.len());
    wrong.truncate(20);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The first draw's program is written by hand. Its constants are what the
/// ones of programs become, but for 16 pixels at once.
#[test]
fn constants_by_hand_are_those_of_programs() {
    for (to, value) in [(112, 0.0f32), (113, 1.0), (118, 0.25)] {
        let mut by_hand = super::super::draw::mov(to, value);
        assert_eq!(by_hand[0] >> 21, 4);
        by_hand[0] ^= 7 << 21; // 3: eight
        let mut new = crate::tests::programs::reads(by_hand).unwrap();
        put::native(&mut new).unwrap();
        assert_eq!(new, by_hand);
    }
}

/// The log on a disk that is as slow as they get has each larger step before
/// it begins (that it does begin after it is the model's business), and the
/// lines of a start that goes well are few enough.
#[test]
fn the_log_has_room_for_a_whole_start() {
    struct Disk(std::cell::RefCell<Vec<String>>);
    impl crate::journal::Paper for Disk {
        fn show(&self, _: &str) {}
        fn put(&self, line: &str) -> u64 {
            self.0.borrow_mut().push(line.into());
            60_000
        }
    }
    let mut c = at_lowest_speed(None);
    let mut e = start(&mut c);
    assert_eq!(e.try_private(&mut c), Ok(Ok(())));
    let pictures = try_3d(&mut c, &mut e);
    give_for_programs(&mut c);
    let programs = try_apps(&mut c, &mut e);
    assert_eq!((pictures.0, programs.0), (Ok(true), Ok(true)));
    let marks = c.marks.borrow().clone();
    let next = marks.iter().filter(|m| m.starts_with("next: ")).count();
    let all = marks.len() + pictures.1.len() + programs.1.len();
    println!(
        "{all} lines, {} larger ones, {next} of them of drawing",
        marks.len()
    );
    assert!(next >= 13 && all < 230, "{all}, {next}: {marks:#?}");
    let j = crate::journal::Journal::new(Disk(Default::default()));
    for m in &marks {
        j.mark(format_args!("{m}"));
        (0..all / marks.len()).for_each(|n| j.step(format_args!("picture {n}")));
    }
    assert!(j.waited.get() < 9_000_000, "{} us", j.waited.get());
}

/// Private tables may count in one of several ways, which the start finds
/// out: programs then draw in that one, each time.
fn programs_draw_if(ill: Ill, engine_needs_a_place: bool) {
    let mut c = card();
    (c.ill, c.needs_context) = (ill, engine_needs_a_place);
    let mut e = start_for_programs(&mut c);
    assert_eq!(try_apps(&mut c, &mut e).0, Ok(true));
    let before = c.restarts.len();
    let (own, words) = program_seven(&mut c, &mut e);
    for _ in 0..3 {
        assert_eq!(e.draw_order(&mut c, 7, &own[..words]), Ok(()));
        desktop_goes_on(&mut c, &mut e);
    }
    assert_eq!(c.restarts.len(), before);
}
#[test]
fn programs_draw_if_tables_are_not_loaded_by_commands() {
    programs_draw_if(Ill::DeafCommands, false);
}
#[test]
fn programs_draw_if_commands_for_tables_hang() {
    programs_draw_if(Ill::HangsByCommands, false);
}
#[test]
fn programs_draw_if_tables_need_a_place_for_the_state() {
    programs_draw_if(Ill::NeedsContext, false);
}
#[test]
fn programs_draw_if_the_engine_needs_a_place_for_the_state() {
    programs_draw_if(Ill::No, true);
}
#[test]
fn programs_draw_if_the_end_is_said_in_their_memory() {
    programs_draw_if(Ill::PrivateFence, false);
}

/// Nothing is left in the tables of a program that is gone.
#[test]
fn a_program_that_is_gone_reaches_nothing() {
    let mut c = card();
    let mut e = start_for_programs(&mut c);
    assert_eq!(try_apps(&mut c, &mut e).0, Ok(true));
    let (own, words) = program_seven(&mut c, &mut e);
    assert_eq!(e.draw_order(&mut c, 7, &own[..words]), Ok(()));
    let all = [apps::SHARED_AT, apps::WORK_AT, apps::DEPTHS_AT];
    assert!(all.iter().all(|&at| !c.leads_nowhere(at)));
    e.dismiss(&mut c, 7);
    assert!(all.iter().all(|&at| c.leads_nowhere(at)));
}

/// The steady speed is the lowest: programs get one halfway to the most.
#[test]
fn a_card_whose_steady_speed_is_its_lowest_goes_halfway() {
    let mut c = at_lowest_speed(None);
    c.regs.insert(0x14_5998, 7 << 16 | 7 << 8 | 22);
    let mut e = start_for_programs(&mut c);
    let (done, said) = try_apps(&mut c, &mut e);
    assert_eq!((done, e.pace.steady), (Ok(true), 14 * 3));
    assert!(said.contains(&"clock: 700 MHz while programs draw, else 350".into()));
    let (own, words) = program_seven(&mut c, &mut e);
    assert_eq!(c.plain(0xa008), speed(7));
    assert_eq!(e.draw_order(&mut c, 7, &own[..words]), Ok(()));
    assert_eq!((c.plain(0xa008), c.speeds.last()), (speed(14), Some(&14)));
    c.time.set(c.time.get() + 1_000_000);
    desktop_goes_on(&mut c, &mut e);
    assert_eq!(c.plain(0xa008), speed(7));
    // One that has a single speed keeps it.
    for (can, busy) in [
        ([22, 13, 7], 13),
        ([22, 7, 7], 14),
        ([8, 7, 7], 7),
        ([7, 7, 7], 7),
        ([0, 0, 0], 0),
        ([5, 7, 7], 7),
    ] {
        assert_eq!(STEPS.busy(can.map(|n| n * 3)), busy * 3);
    }
}
