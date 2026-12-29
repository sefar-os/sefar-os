// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Private address tables and the engine's first start on the model, with
//! all that can be wrong about them. Whatever it is, the desktop's copies go
//! on, and drawing only if it is right.
use super::*;

const SMALL: Rect = Rect {
    x: 3,
    y: 5,
    w: 40,
    h: 30,
};

/// The copies are right, and tints exactly if the engine says so.
fn the_desktop_goes_on(c: &mut Card, e: &mut Engine) {
    c.give(e, 800, 600);
    *c.bank(0, 5 * 800 + 3) = 0xff40_4040;
    e.present(c, surface(800, 600), SMALL).unwrap();
    assert_eq!(c.screen(3200, 3, 5), 0xff40_4040);
    let jobs = c.jobs;
    let done = e.blend(c, surface(800, 600), SMALL, 0xff10_2030);
    assert_eq!(done, e.draws);
    if done.is_ok() {
        assert_eq!(*c.bank(0, 5 * 800 + 3) & 0xff_ffff, 0x10_2030);
    } else {
        assert_eq!(c.jobs, jobs, "nothing is drawn any more");
    }
    assert_eq!(c.stopped, 0, "the card stayed within its memory");
    assert_eq!(c.plain(0x203c) & 1, 0, "off between jobs");
    assert_eq!(c.plain(WAKE[1].1), ASLEEP);
    assert_eq!(c.plain(0x2180), 0, "no state is kept between jobs");
}

#[test]
fn private_tables_keep_programs_apart() {
    let mut c = Card::new(800, 600);
    let mut e = start(&mut c);
    assert_eq!((e.try_private(&mut c), e.draws), (Ok(Ok(())), Ok(())));
    assert_eq!((c.restarts.len(), c.private), (0, None));
    assert_eq!(c.plain(0x229c), 0);
    the_desktop_goes_on(&mut c, &mut e);
}

#[test]
fn what_is_wrong_with_private_tables_is_found() {
    const NOT_THERE: &str = "the private tables do not count: the shared page was drawn on";
    const MIXED: &str = "a program's drawing is not in its own memory";
    let stuck = "the engine did not finish in time";
    for (ill, found, draws) in [
        (
            Ill::NoBit,
            Err("the card does not take private tables"),
            true,
        ),
        (Ill::DeafCommands, Ok(()), true),
        (Ill::Deaf, Err(NOT_THERE), true),
        (Ill::HangsByCommands, Ok(()), true),
        (Ill::Hangs, Err(stuck), true),
        (Ill::KeepsFirst, Err(MIXED), true),
        (Ill::Remembers, Err(MIXED), true),
        (Ill::Stays, Err("the shared table does not come back"), true),
        (
            Ill::StaysForGood,
            Err("the triangle test has wrong pixels"),
            false,
        ),
        (Ill::PrivateFence, Ok(()), true),
        (Ill::NeedsContext, Ok(()), true),
    ] {
        let mut c = Card::new(800, 600);
        c.ill = ill;
        let mut e = start(&mut c);
        assert_eq!(e.draws, Ok(()));
        c.marks.borrow_mut().clear();
        assert_eq!(e.try_private(&mut c), Ok(found), "{ill:?}");
        assert!(!e.context, "{ill:?}: the desktop's work as before");
        assert_eq!(e.draws.is_ok(), draws, "{ill:?}");
        // What a stop at any step would leave on the disk.
        let marks = c.marks.borrow().clone();
        assert!((4..=40).contains(&marks.len()), "{ill:?}: {marks:#?}");
        assert!(marks[0].ends_with("they start now"));
        assert_eq!(
            marks.last().unwrap().contains("every program stays"),
            found.is_ok(),
            "{ill:?}"
        );
        the_desktop_goes_on(&mut c, &mut e);
    }
}

/// An address without a page would be seen by the model at once.
#[test]
fn every_private_address_leads_somewhere() {
    let mut c = Card::new(800, 600);
    let mut e = start(&mut c);
    e.try_private(&mut c).unwrap().unwrap();
    c.private = c.first;
    c.private_remembered.clear();
    let blank = c.walk(0).unwrap().0;
    let mut others = 0;
    for page in (0..1 << 20).step_by(7).chain(OWN / PAGE..OWN / PAGE + 512) {
        let to = c.walk(page * PAGE).unwrap().0;
        others += usize::from(to != blank);
    }
    // The state and the fence.
    assert_eq!(others, 2);
    c.private = None;
}

#[test]
fn an_engine_that_needs_a_place_for_its_state() {
    let mut c = Card::new(800, 600);
    c.needs_context = true;
    let mut e = start(&mut c);
    assert_eq!(e.draws, Ok(()));
    let first = c.marks.borrow().join("\n");
    assert!(first.contains("alone: the engine did not finish in time"));
    assert!(first.contains("with a place for its state: draws right"));
    assert_eq!((e.try_private(&mut c), e.draws), (Ok(Ok(())), Ok(())));
    the_desktop_goes_on(&mut c, &mut e);
}

#[test]
fn the_next_driver_starts_a_left_engine_anew() {
    // Died while a program drew.
    let mut c = Card::new(800, 600);
    let mut e = start(&mut c);
    e.try_private(&mut c).unwrap().unwrap();
    c.regs.extend([(0x229c, 1 << 9), (0x2180, OWN | 1)]);
    c.private = c.first;
    let mut e = start(&mut c);
    assert_eq!((e.draws, c.restarts.len(), c.private), (Ok(()), 1, None));
    the_desktop_goes_on(&mut c, &mut e);
}

/// Volume 16, 0838.
#[test]
fn a_known_fault_is_mended_unless_it_is_locked() {
    for (was, is) in [
        (0, 0xe),
        (0x100, 0x10e),
        (0xe, 0xe),
        (2, 2),
        (1 << 31, 1 << 31),
    ] {
        let mut c = Card::new(800, 600);
        c.regs.insert(0xd00, was);
        assert_eq!(start(&mut c).draws, Ok(()));
        assert_eq!(c.plain(0xd00), is, "{was:#x}");
    }
}

/// The disk is written for each: a slow one must not hold up the start.
#[test]
fn few_lines_even_if_all_fails() {
    let mut c = Card::new(800, 600);
    c.hang_drawing = true;
    let mut e = start(&mut c);
    assert!(e.draws.is_err() && e.try_private(&mut c).unwrap().is_err());
    assert!(c.marks.borrow().len() <= 8, "{:#?}", c.marks.borrow());
    let mut c = Card::new(800, 600);
    c.ill = Ill::Remembers;
    let mut e = start(&mut c);
    assert!(e.try_private(&mut c).unwrap().is_err());
    assert!(c.marks.borrow().len() <= 40, "{:#?}", c.marks.borrow());
    let mut c = Card::new(800, 600);
    c.ill = Ill::Hangs;
    let mut e = start(&mut c);
    assert!(e.try_private(&mut c).unwrap().is_err());
    let t = c.time.get();
    assert!(t < 2_000_000, "{t} us");
}

/// Then the CPU draws: the bin takes an outer error as a failed start.
#[test]
fn a_hang_that_takes_the_copies_along_ends_all() {
    for reset_works in [true, false] {
        let mut c = Card::new(800, 600);
        (c.ill, c.hang_spreads) = (Ill::Hangs, true);
        let mut e = start(&mut c);
        if !reset_works {
            c.stuck.push(0x941c);
        }
        let done = e.try_private(&mut c);
        assert_eq!(done.is_ok(), reset_works, "{done:?}");
        if reset_works {
            the_desktop_goes_on(&mut c, &mut e);
            continue;
        }
        let jobs = c.jobs;
        c.give(&mut e, 800, 600);
        assert!(e.present(&mut c, surface(800, 600), SMALL).is_err());
        assert_eq!(c.jobs, jobs, "nothing more is sent");
        assert_eq!((c.plain(0x203c) & 1, c.plain(RING + 0x3c) & 1), (0, 0));
    }
}
