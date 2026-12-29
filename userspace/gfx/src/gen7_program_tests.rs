// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

// Drawing with programs, the start's own pictures and other programs'
// orders, on a model of a card: with everything right, and with one thing
// wrong after the other. Part of `gen7_tests.rs` and of
// `gen9/program_tests.rs`, whose model `card()` is.

fn try_3d(c: &mut Card, e: &mut Engine) -> (Done<bool>, Vec<String>) {
    c.given
        .push((PICTURES, PICTURES + three::PAGES as u64 * 4096));
    let mut said = Vec::new();
    let done = e.try_3d(c, PICTURES, &mut |line| said.push(line.to_string()));
    c.given.pop();
    println!("{}", said.join("\n"));
    (done, said)
}

#[test]
fn every_3d_picture_is_the_references() {
    let mut c = card();
    let mut e = start(&mut c);
    let (done, said) = try_3d(&mut c, &mut e);
    assert_eq!((done, said.len()), (Ok(true), 59));
    assert!(e.looks && e.uses.not() == eu::Uses::default());
    assert_eq!(e.more, ALL_MORE);
    assert_eq!((e.draws, c.stopped), (Ok(()), 0));
    // Its pages may go: nothing of ours leads there any more.
    let card = card();
    c.give(&mut e, 800, 600);
    let screen = Surface::new(0, 800, 600, 3200).unwrap();
    e.blend(&mut c, screen, all(screen), 0x8000_0000).unwrap();
    assert_eq!(c.stopped, card.stopped);
}

/// All a vertex program may use.
const CORNERS: eu::Uses = eu::Uses {
    ways: true,
    whole: true,
    functions: true,
    uniforms: true,
    kills: false,
    place: false,
    neighbours: false,
};
const ALL_MORE: three::More = three::More {
    mixes: true,
    parts: true,
    levels: true,
    cubes: true,
    cube_levels: true,
};

/// No picture may hang on the last bits of where a pixel is, nor on what
/// the manual lets the card's functions be off by (`rough` times).
fn a_little_vague(vague: f32, rough: f32) {
    let mut c = card();
    (c.vague, c.rough) = (vague, rough);
    let mut e = start_for_programs(&mut c);
    assert!(
        e.three && e.looks && e.uses.not() == eu::Uses::default(),
        "{vague}"
    );
    assert_eq!(e.more, ALL_MORE, "{vague}");
    assert_eq!(try_apps(&mut c, &mut e).0, Ok(true));
    assert!(e.takes_programs() && e.apps.uses == e.uses, "{vague}");
    assert_eq!(e.apps.more, ALL_MORE, "{vague}");
    assert!(
        e.vertices == Some(CORNERS) && e.apps.vertices == e.vertices,
        "{vague}"
    );
}
#[test]
fn a_card_that_is_a_little_vague_is_right() {
    a_little_vague(3e-7, 0.5);
}
#[test]
fn as_vague_as_the_manual_allows_is_right() {
    a_little_vague(1e-6, 1.0);
}
#[test]
fn twice_as_vague_is_right() {
    a_little_vague(4e-6, 2.0);
}

#[test]
fn the_card_says_where_the_near_side_is() {
    let mut c = card();
    c.near_way = 0;
    let mut e = start(&mut c);
    let (done, said) = try_3d(&mut c, &mut e);
    assert_eq!((done, said.len()), (Ok(true), 60));
}

/// All a real start does. The desktop has its banks.
fn start_for_programs(c: &mut Card) -> Engine {
    let mut e = start(c);
    assert_eq!(try_3d(c, &mut e).0, Ok(true));
    assert_eq!(try_private(c, &mut e).0, Ok(true));
    c.give(&mut e, 800, 600);
    give_for_programs(c);
    e
}
fn give_for_programs(c: &mut Card) {
    for (at, pages) in [
        (SPACES_AT, apps::SPACES_PAGES),
        (WORK_AT, apps::WORK_PAGES),
        (DEPTHS_AT, apps::MOST_DEPTHS),
    ] {
        c.given.push((at, at + pages as u64 * 4096));
    }
}
fn owned(which: usize) -> u64 {
    OWNED + which as u64 * 0x100_0000
}
fn try_apps(c: &mut Card, e: &mut Engine) -> (Done<bool>, Vec<String>) {
    let kept = c.given.len();
    let shared = [0, 1, 2].map(owned);
    c.given
        .extend([0, 1, 2].map(|n| (shared[n], shared[n] + apps::TEST_BYTES[n])));
    let mut said = Vec::new();
    let done = e.try_apps(
        c,
        [SPACES_AT, WORK_AT],
        shared,
        |c, bank, which| c.open(bank, owned(which)),
        &mut |line| said.push(line.to_string()),
    );
    println!("{}", said.join("\n"));
    c.given.truncate(kept);
    (done, said)
}
fn desktop_goes_on(c: &mut Card, e: &mut Engine) {
    let stopped = c.stopped;
    nothing_private(c);
    let screen = Surface::new(0, 800, 600, 3200).unwrap();
    *c.bank(0, 5) = 0x1234_5678;
    e.present(c, screen, all(screen)).unwrap();
    assert_eq!(c.screen(3200, 5, 0), 0x1234_5678);
    e.blend(c, screen, all(screen), 0x8000_0000).unwrap();
    assert_eq!(c.stopped, stopped);
}

#[test]
fn programs_draw_into_their_own_memory() {
    let mut c = card();
    let mut e = start_for_programs(&mut c);
    assert!(!e.takes_programs());
    let (done, said) = try_apps(&mut c, &mut e);
    // Seven pictures with four samples, and two lines about them.
    let lines = if BUILT.four { 40 + 9 } else { 40 };
    assert_eq!((done, said.len(), c.stopped), (Ok(true), lines, 0));
    // This one names no speeds: none is asked for.
    assert!(!c.regs.contains_key(&0xa008));
    assert!(e.takes_programs() && e.works());
    desktop_goes_on(&mut c, &mut e);

    // As many as there may be, and the desktop between their draws.
    let bytes = 1 << 20;
    for n in 0..apps::MOST {
        c.given.push((owned(n), owned(n) + bytes));
        let bank = e.admit(&mut c, 100 + n as u64, owned(n), bytes).unwrap();
        c.open(bank, owned(n));
    }
    assert!(e.admit(&mut c, 9, owned(5), bytes).is_err());
    for n in 0..apps::MOST {
        let who = 100 + n as u64;
        let bank = e.bank_of(who).unwrap();
        let (own, words) = order((120 + n as u32, 90));
        own.iter()
            .enumerate()
            .for_each(|(i, &v)| c.poke(bank, i, v));
        assert_eq!(e.draw_order(&mut c, who, &own[..words]), Ok(()));
        desktop_goes_on(&mut c, &mut e);
    }
    // One goes: its memory cannot be reached, its place is free.
    e.dismiss(&mut c, 101);
    c.given.retain(|g| g.0 != owned(1));
    let (_, words) = order((120, 90));
    assert!(e.draw_order(&mut c, 101, &vec![0; words]).is_err());
    c.given.push((owned(5), owned(5) + bytes));
    let bank = e.admit(&mut c, 9, owned(5), bytes).unwrap();
    c.open(bank, owned(5));
    let (own, words) = order((120, 90));
    own.iter()
        .enumerate()
        .for_each(|(i, &v)| c.poke(bank, i, v));
    assert_eq!(e.draw_order(&mut c, 9, &own[..words]), Ok(()));
    assert_eq!(c.stopped, 0);
}

/// The cube as an order: the program's memory, and how many words count.
fn order(size: (u32, u32)) -> (Vec<u32>, usize) {
    order_with(size, apps::Side::Plain)
}
fn order_with(size: (u32, u32), side: apps::Side) -> (Vec<u32>, usize) {
    any_order(size, side, false)
}
fn any_order(size: (u32, u32), side: apps::Side, raw: bool) -> (Vec<u32>, usize) {
    let (own, words) = orders(size, side, raw, false);
    (own, *words.last().unwrap())
}
/// The memory as the last order left it, and how many words each had.
fn orders(size: (u32, u32), side: apps::Side, raw: bool, together: bool) -> (Vec<u32>, Vec<usize>) {
    let mut own = vec![0; 1 << 18];
    let mut words = Vec::new();
    let mut far = sefar_3d::Far::new(&mut own, |_, n| {
        words.push(n);
        Ok(())
    })
    .forget_depths();
    if !raw {
        far = far.finished_corners();
    }
    if together {
        far = far.together();
    }
    apps::cube(&mut far, size, side).unwrap();
    drop(far);
    (own, words)
}

#[test]
fn a_card_that_draws_wrong_for_programs_is_found_out() {
    let wrong: [(&str, fn(&mut Card)); 5] = [
        ("the picture never leaves the CPU's caches", |c| {
            c.skips = Some((1, 3))
        }),
        ("the CPU sees the old picture", |c| c.skips = Some((2, 3))),
        ("old addresses stay in the card", |c| c.remembers = true),
        ("one pixel is wrong", |c| {
            c.wrong_inside = Some(apps_picture())
        }),
        ("no job of a program ends", |c| c.patience = Some(0)),
    ];
    for (what, make) in wrong {
        let mut c = card();
        let mut e = start_for_programs(&mut c);
        make(&mut c);
        let done = try_apps(&mut c, &mut e).0;
        assert_ne!(done, Ok(true), "{what}");
        assert!(!e.takes_programs(), "{what}");
        assert!(e.works(), "{what}");
        desktop_goes_on(&mut c, &mut e);
    }
}
/// What it does without textures it goes on doing.
#[test]
fn a_card_with_wrong_textures_draws_without_them() {
    let wrong: [(&str, bool, fn(&mut Card)); 4] = [
        ("old texels stay in the card", true, |c| {
            c.keeps_texels = true
        }),
        ("nothing is mixed", false, |c| c.blunt = true),
        ("the CPU's words never leave its caches", true, |c| {
            // After four cubes and the largest; then with each picture
            // the other program's memory, the picture, its texture and the
            // picture again.
            c.skips = Some((4 * 3 + 2 + 2, 4))
        }),
        ("places are only known to a quarter", false, |c| {
            c.fine = Some(4.0)
        }),
    ];
    for (what, later, make) in wrong {
        let mut c = card();
        let mut e = start(&mut c);
        if !later {
            make(&mut c);
        }
        assert_eq!(try_3d(&mut c, &mut e).0, Ok(true));
        // Seen by the first tests, or only between programs.
        assert_eq!(e.looks, later || c.keeps_texels, "{what}");
        assert_eq!(try_private(&mut c, &mut e).0, Ok(true));
        c.give(&mut e, 800, 600);
        give_for_programs(&mut c);
        if later {
            make(&mut c);
        }
        assert_eq!(try_apps(&mut c, &mut e).0, Ok(true), "{what}");
        c.skips = None;
        assert!(e.takes_programs(), "{what}");
        let bytes = 1 << 20;
        c.given.push((owned(0), owned(0) + bytes));
        let bank = e.admit(&mut c, 7, owned(0), bytes).unwrap();
        c.open(bank, owned(0));
        for (side, good) in [(apps::Side::Plain, true), (apps::Side::Picture, false)] {
            let (own, words) = order_with((120, 90), side);
            own.iter()
                .enumerate()
                .for_each(|(i, &v)| c.poke(bank, i, v));
            let done = e.draw_order(&mut c, 7, &own[..words]);
            let want = if good {
                Ok(())
            } else {
                Err(apps::No::This("textures"))
            };
            assert_eq!(done, want, "{what}");
        }
        desktop_goes_on(&mut c, &mut e);
    }
}

/// How finely a real card mixes is not in the manual: with 6 bits and with
/// 8 or more the tests must be right, and the log says which it was.
#[test]
fn the_log_tells_how_finely_a_card_mixes() {
    let mut said = Vec::new();
    for fine in [64.0, 256.0, 65536.0] {
        let mut c = card();
        c.fine = Some(fine);
        let mut e = start(&mut c);
        let (done, all) = try_3d(&mut c, &mut e);
        assert!(done == Ok(true) && e.looks, "{fine}");
        assert_eq!(e.more, ALL_MORE, "{fine}");
        said.extend(all.into_iter().filter(|l| l.contains("measured: mixing")));
    }
    said.dedup();
    assert_eq!(said.len(), 3);
}

/// A pixel in the middle of the first test picture, for the card.
fn apps_picture() -> u32 {
    let (own, _) = order((417, 311));
    OWN + 5 * (4 << 20) + own[11] * 4096 + (150 * 417 + 200) * 4
}

#[test]
fn a_program_that_hangs_loses_the_card_and_the_desktop_does_not() {
    let mut c = card();
    let mut e = start_for_programs(&mut c);
    assert_eq!(try_apps(&mut c, &mut e).0, Ok(true));
    c.given.push((owned(0), owned(0) + (1 << 20)));
    let (own, words) = order((120, 90));
    for n in 1..=3 {
        let bank = e.admit(&mut c, n, owned(0), 1 << 20).unwrap();
        c.open(bank, owned(0));
        assert!(e.takes_programs());
        c.patience = Some(0);
        c.dropped = 0;
        let done = e.draw_order(&mut c, n, &own[..words]);
        assert_eq!(c.dropped, 0);
        assert!(matches!(done, Err(apps::No::Never(_))), "{done:?}");
        let told = c.told.take();
        assert!(
            told.iter()
                .any(|t| t.line.contains("a program's: 120 x 90"))
        );
        c.patience = None;
        e.dismiss(&mut c, n);
        desktop_goes_on(&mut c, &mut e);
        assert!(e.works() && e.draws.is_ok());
    }
    assert!(!e.takes_programs());
}

/// The same with a program that loops for ever, as anybody may send it.
#[test]
fn a_loop_without_an_end_costs_its_own_program_the_card() {
    let mut c = card();
    let mut e = start_for_programs(&mut c);
    assert_eq!(try_apps(&mut c, &mut e).0, Ok(true));
    let bytes = 1 << 20;
    (0..2).for_each(|n| c.given.push((owned(n), owned(n) + bytes)));
    let (bad, bad_words) = apps::endless(false).unwrap();
    let (good, good_words) = order_with((120, 90), apps::Side::Dream(2.0));
    let bank = e.admit(&mut c, 50, owned(1), bytes).unwrap();
    c.open(bank, owned(1));
    good.iter()
        .enumerate()
        .for_each(|(i, &v)| c.poke(bank, i, v));
    // Far more often than draws may get stuck one after the other.
    for who in 0..8 {
        let mine = e.admit(&mut c, who, owned(0), bytes).unwrap();
        c.open(mine, owned(0));
        let done = e.draw_order(&mut c, who, &bad[..bad_words]);
        assert!(matches!(done, Err(apps::No::Never(_))), "{done:?}");
        e.dismiss(&mut c, who);
        desktop_goes_on(&mut c, &mut e);
        assert_eq!(e.draw_order(&mut c, 50, &good[..good_words]), Ok(()));
        assert!(e.takes_programs() && e.works());
    }
}

/// Whatever else is wrong, what came out right goes on, and no program
/// that needs the rest reaches the card.
fn one_thing_wrong(fault: Fault, take: impl Fn(&mut eu::Uses)) {
    let mut right = eu::Uses::default().not();
    take(&mut right);
    let mut c = card();
    c.fault = Some(fault);
    let mut e = start(&mut c);
    assert_eq!(try_3d(&mut c, &mut e).0, Ok(true), "{fault:?}");
    assert!(e.three && e.looks && e.works() && e.draws.is_ok());
    assert_eq!(e.uses, right, "{fault:?}");
    assert_eq!(e.restarts, 0);
    assert_eq!(try_private(&mut c, &mut e).0, Ok(true));
    c.give(&mut e, 800, 600);
    give_for_programs(&mut c);
    assert_eq!(try_apps(&mut c, &mut e).0, Ok(true), "{fault:?}");
    assert!(e.takes_programs() && e.apps.uses.beyond(e.uses).is_none());
    let bytes = 1 << 20;
    c.given.push((owned(0), owned(0) + bytes));
    let bank = e.admit(&mut c, 7, owned(0), bytes).unwrap();
    c.open(bank, owned(0));
    for (side, good) in [
        (apps::Side::Plain, true),
        (apps::Side::Picture, true),
        (
            apps::Side::Dream(1.0),
            matches!(
                fault,
                Fault::Deep | Fault::Side | Fault::Outside | Fault::Alone
            ),
        ),
    ] {
        let (own, words) = order_with((120, 90), side);
        own.iter()
            .enumerate()
            .for_each(|(i, &v)| c.poke(bank, i, v));
        let done = e.draw_order(&mut c, 7, &own[..words]);
        assert_eq!(done.is_ok(), good, "{fault:?} {side:?} {done:?}");
        assert!(good || matches!(done, Err(apps::No::This(_))));
    }
    desktop_goes_on(&mut c, &mut e);
}
#[test]
fn whole_numbers_that_are_wrong_are_not_used() {
    one_thing_wrong(Fault::Whole, |u| u.whole = false);
}
#[test]
fn functions_that_are_wrong_are_not_used() {
    one_thing_wrong(Fault::Functions, |u| u.functions = false);
}
#[test]
fn pixels_that_stay_are_not_left_out() {
    one_thing_wrong(Fault::Stays, |u| u.kills = false);
}
/// What comes after the one that stops the engine is tried all the same.
#[test]
fn a_header_that_stops_the_engine_costs_only_the_holes() {
    one_thing_wrong(Fault::Header, |u| u.kills = false);
    let mut c = card();
    c.fault = Some(Fault::Header);
    let mut e = start(&mut c);
    let said = try_3d(&mut c, &mut e).1;
    let about = |s: &str| said.iter().filter(|l| l.contains(s)).count();
    assert_eq!(about("a message with a header: FAILED"), 1);
    assert_eq!(about("not tried, it has pixels that are left out"), 4);
    assert_eq!(about("where a pixel is: right"), 1);
    assert_eq!(c.restarts.len(), 1);
}
#[test]
fn a_wrong_depth_is_not_told() {
    one_thing_wrong(Fault::Deep, |u| u.place = false);
}
#[test]
fn a_wrong_side_is_not_told() {
    one_thing_wrong(Fault::Side, |u| u.place = false);
}
#[test]
fn uniform_numbers_past_the_end_must_be_zero() {
    one_thing_wrong(Fault::PastTheEnd, |u| u.uniforms = false);
}
#[test]
fn loops_that_do_not_end_are_not_run() {
    one_thing_wrong(Fault::Loops, |u| {
        // These three do without.
        *u = eu::Uses {
            whole: true,
            place: true,
            neighbours: true,
            ..eu::Uses::default()
        }
    });
}

#[test]
fn pixels_outside_that_know_nothing_are_not_asked() {
    one_thing_wrong(Fault::Outside, |u| u.neighbours = false);
    one_thing_wrong(Fault::Alone, |u| u.neighbours = false);
}

/// The same for what else a draw may have: what is wrong is never asked of
/// the card, and all the rest still is.
fn one_more_wrong(fault: Fault, want: three::More) {
    let mut c = card();
    c.fault = Some(fault);
    let mut e = start(&mut c);
    let (done, said) = try_3d(&mut c, &mut e);
    assert_eq!((done, e.restarts), (Ok(true), 0), "{fault:?}");
    assert!(e.looks && e.uses.not() == eu::Uses::default(), "{fault:?}");
    assert_eq!(e.more, want, "{fault:?}");
    let closer = said.iter().any(|l| l.contains("four lines closer"));
    assert_eq!(closer, fault == Fault::Closer);
    assert_eq!(try_private(&mut c, &mut e).0, Ok(true));
    c.give(&mut e, 800, 600);
    give_for_programs(&mut c);
    assert_eq!(try_apps(&mut c, &mut e).0, Ok(true), "{fault:?}");
    assert_eq!(e.apps.more, want, "{fault:?}");
    let bytes = 1 << 20;
    c.given.push((owned(0), owned(0) + bytes));
    let bank = e.admit(&mut c, 7, owned(0), bytes).unwrap();
    c.open(bank, owned(0));
    // The last draw of a room with one thing in it.
    let bare = three::room::Parts {
        floor: false,
        sky: false,
        levels: false,
        glass: false,
        corner: false,
    };
    use three::room::Parts;
    for (parts, good) in [
        (
            Parts {
                glass: true,
                ..bare
            },
            want.mixes,
        ),
        (
            Parts {
                floor: true,
                ..bare
            },
            want.levels,
        ),
        (Parts { sky: true, ..bare }, want.cubes),
        (
            Parts {
                sky: true,
                levels: true,
                ..bare
            },
            want.cube_levels,
        ),
        (
            Parts {
                sky: true,
                corner: true,
                ..bare
            },
            want.cubes && want.parts,
        ),
    ] {
        let (own, words) = order_with((132, 126), apps::Side::Room(parts, 1.0));
        own.iter()
            .enumerate()
            .for_each(|(i, &v)| c.poke(bank, i, v));
        let done = e.draw_order(&mut c, 7, &own[..words]);
        assert_eq!(done.is_ok(), good, "{fault:?} {parts:?} {done:?}");
        assert!(good || matches!(done, Err(apps::No::This(_))));
    }
    desktop_goes_on(&mut c, &mut e);
}
#[test]
fn colors_that_do_not_mix_are_left_to_the_cpu() {
    one_more_wrong(
        Fault::Over,
        three::More {
            mixes: false,
            ..ALL_MORE
        },
    );
}
#[test]
fn a_part_that_is_not_kept_to_is_left_to_the_cpu() {
    one_more_wrong(
        Fault::Uncut,
        three::More {
            parts: false,
            ..ALL_MORE
        },
    );
}
#[test]
fn wrong_levels_are_left_to_the_cpu() {
    let want = three::More {
        levels: false,
        cube_levels: false,
        ..ALL_MORE
    };
    one_more_wrong(Fault::Level, want);
}
#[test]
fn sides_that_are_others_are_left_to_the_cpu() {
    let want = three::More {
        cubes: false,
        cube_levels: false,
        ..ALL_MORE
    };
    one_more_wrong(Fault::Swapped, want);
}

#[test]
fn broken_orders_reach_nothing_of_anybody_else() {
    broken_orders(apps::Side::Plain, 12);
}
#[test]
fn broken_orders_with_textures_neither() {
    broken_orders(apps::Side::Picture, 16);
}
#[test]
fn broken_orders_with_loops_neither() {
    broken_orders(apps::Side::Dream(1.0), 15);
}
/// Twelve words, the part, then the texture and the uniform numbers.
#[test]
fn broken_orders_with_cubes_neither() {
    let parts = three::room::Parts {
        floor: false,
        glass: false,
        ..three::room::ALL
    };
    broken_orders(apps::Side::Room(parts, 1.0), 26);
}
#[test]
fn broken_orders_with_levels_neither() {
    let parts = three::room::Parts {
        sky: false,
        glass: false,
        ..three::room::ALL
    };
    broken_orders(apps::Side::Room(parts, 1.0), 26);
}
#[test]
fn broken_orders_with_corners_to_work_out_neither() {
    broken_orders_of(apps::Side::Plain, 60, true);
}
#[test]
fn broken_orders_with_more_of_those_neither() {
    let parts = three::room::Parts {
        glass: false,
        sky: false,
        ..three::room::ALL
    };
    broken_orders_of(apps::Side::Room(parts, 1.0), 72, true);
}
fn broken_orders(side: apps::Side, head: usize) {
    broken_orders_of(side, head, false);
}
fn broken_orders_of(side: apps::Side, head: usize, raw: bool) {
    let mut c = card();
    let mut e = start_for_programs(&mut c);
    assert_eq!(try_apps(&mut c, &mut e).0, Ok(true));
    let bytes = 1 << 20;
    c.given.push((owned(0), owned(0) + bytes));
    let bank = e.admit(&mut c, 7, owned(0), bytes).unwrap();
    c.open(bank, owned(0));
    let size = match side {
        // Smaller ones have no corner with a view of its own.
        apps::Side::Room(..) => (130, 122),
        _ => (64, 48),
    };
    let (own, words) = any_order(size, side, raw);
    assert_eq!(own[0] == 0x5333_4405, raw);
    own.iter()
        .enumerate()
        .for_each(|(i, &v)| c.poke(bank, i, v));
    // Where the other program is, from the end: before the order and the
    // numbers.
    let second = sefar_3d::wire::read(&own[..words], bytes as usize / 4).unwrap();
    let second = second.vertices.map(|v| {
        let after: usize = v.order.len() + v.uniforms.iter().map(|u| u.len()).sum::<usize>();
        (words - after - v.program.len(), v.program.len())
    });
    let mut seed = 3u32;
    let mut next = |n: usize| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as usize % n
    };
    let (mut refused, mut drawn) = (0, 0);
    for round in 0..3000 {
        let mut o = own[..words].to_vec();
        for _ in 0..1 + next(2) {
            // The head, the program, any word.
            let mut at = [next(head), head + next(own[3] as usize), next(words)][round % 3];
            if let Some((from, long)) = second
                && round % 6 == 1
            {
                at = from + next(long);
            }
            o[at] = match next(5) {
                0 => next(1 << 24) as u32,
                1 => o[at] ^ 1 << next(32),
                2 => u32::MAX,
                3 => o[next(words)],
                _ => next(60) as u32,
            };
        }
        match e.draw_order(&mut c, 7, &o) {
            Ok(()) => drawn += 1,
            Err(apps::No::This(_)) => refused += 1,
            // Some change makes a loop endless. It is a new program then.
            Err(apps::No::Never(_)) if raw || matches!(side, apps::Side::Dream(_)) => {
                refused += 1;
                e.dismiss(&mut c, 7);
                assert_eq!(e.admit(&mut c, 7, owned(0), bytes), Ok(bank));
                e.apps.stuck = 0;
            }
            Err(no) => panic!("{no:?}"),
        }
        assert_eq!(c.stopped, 0, "outside what the kernel gave");
    }
    assert!(
        refused > 500 && drawn > 200,
        "{refused} refused, {drawn} drawn"
    );
    desktop_goes_on(&mut c, &mut e);
}

// ---- Corners the card works out (step C4) ----

/// Something wrong with vertex programs costs those and nothing else.
fn corners_wrong(fault: Fault, want: Option<eu::Uses>) {
    let mut c = card();
    c.fault = Some(fault);
    let mut e = start(&mut c);
    let (done, said) = try_3d(&mut c, &mut e);
    assert_eq!(done, Ok(true), "{fault:?}");
    assert!(e.three && e.looks && e.works() && e.draws.is_ok());
    assert_eq!(e.restarts, 0);
    assert_eq!((e.vertices, e.more), (want, ALL_MORE), "{fault:?}");
    let named = said.iter().filter(|l| l.starts_with("corners"));
    assert!(
        named
            .clone()
            .any(|l| l.contains("WRONG") || l.contains("FAILED"))
    );
    assert_eq!(try_private(&mut c, &mut e).0, Ok(true));
    c.give(&mut e, 800, 600);
    give_for_programs(&mut c);
    assert_eq!(try_apps(&mut c, &mut e).0, Ok(true), "{fault:?}");
    let bytes = 1 << 20;
    c.given.push((owned(0), owned(0) + bytes));
    let bank = e.admit(&mut c, 7, owned(0), bytes).unwrap();
    c.open(bank, owned(0));
    for raw in [true, false] {
        let (own, words) = any_order((120, 90), apps::Side::Plain, raw);
        let own = own.iter().enumerate();
        own.for_each(|(i, &v)| c.poke(bank, i, v));
        let copy: Vec<u32> = (0..words).map(|i| c.peek(bank, i)).collect();
        let done = e.draw_order(&mut c, 7, &copy);
        let good = !raw || want.is_some_and(|w| w.uniforms && w.functions);
        assert_eq!(done.is_ok(), good, "{fault:?} {raw} {done:?}");
        assert!(good || matches!(done, Err(apps::No::This(_))));
    }
    desktop_goes_on(&mut c, &mut e);
}
#[test]
fn a_second_corner_that_is_the_first_is_found_out() {
    corners_wrong(Fault::Twice, None);
}
#[test]
fn corners_whose_numbers_nobody_reads_are_found_out() {
    corners_wrong(Fault::InOrder, None);
}
#[test]
fn bytes_of_corners_in_another_order_are_found_out() {
    corners_wrong(Fault::Bytes, None);
}
#[test]
fn corners_that_are_no_numbers_must_draw_nothing() {
    corners_wrong(Fault::NoNumber, None);
}
#[test]
fn a_stage_for_corners_that_never_ends_is_not_used() {
    corners_wrong(Fault::Corners, None);
}
#[test]
fn corners_with_the_pixels_numbers_are_found_out() {
    let uniforms = false;
    corners_wrong(
        Fault::Theirs,
        Some(eu::Uses {
            uniforms,
            ..CORNERS
        }),
    );
}

#[test]
fn a_loop_for_corners_without_an_end_costs_its_own_program_the_card() {
    let mut c = card();
    let mut e = start_for_programs(&mut c);
    let (done, said) = try_apps(&mut c, &mut e);
    assert_eq!(done, Ok(true));
    let about = "a loop without an end for corners: stopped";
    assert!(said.iter().any(|l| l.contains(about)));
    let bytes = 1 << 20;
    (0..2).for_each(|n| c.given.push((owned(n), owned(n) + bytes)));
    let (bad, bad_words) = apps::endless(true).unwrap();
    let (good, good_words) = any_order((120, 90), apps::Side::Plain, true);
    let bank = e.admit(&mut c, 50, owned(1), bytes).unwrap();
    c.open(bank, owned(1));
    good.iter()
        .enumerate()
        .for_each(|(i, &v)| c.poke(bank, i, v));
    for who in 0..8 {
        let mine = e.admit(&mut c, who, owned(0), bytes).unwrap();
        c.open(mine, owned(0));
        let done = e.draw_order(&mut c, who, &bad[..bad_words]);
        assert!(matches!(done, Err(apps::No::Never(_))), "{done:?}");
        e.dismiss(&mut c, who);
        desktop_goes_on(&mut c, &mut e);
        assert_eq!(e.draw_order(&mut c, 50, &good[..good_words]), Ok(()));
        assert!(e.takes_programs() && e.works());
    }
}

/// The endless one ends with another number: it is the loop that is stopped
/// and nothing else about that order.
#[test]
fn the_loop_for_corners_ends_when_it_may() {
    let mut c = card();
    let mut e = start_for_programs(&mut c);
    assert_eq!(try_apps(&mut c, &mut e).0, Ok(true));
    let bytes = 1 << 20;
    c.given.push((owned(0), owned(0) + bytes));
    let bank = e.admit(&mut c, 3, owned(0), bytes).unwrap();
    c.open(bank, owned(0));
    let (mut own, words) = apps::endless(true).unwrap();
    own[words - 1] = 40;
    assert_eq!(e.draw_order(&mut c, 3, &own[..words]), Ok(()));
}

// ---- Several draws in one order ----

/// A card and a program with a megabyte, whose memory is `own`.
fn with_a_program(own: &[u32]) -> (Card, Engine) {
    let mut c = card();
    let mut e = start_for_programs(&mut c);
    assert_eq!(try_apps(&mut c, &mut e).0, Ok(true));
    let bytes = 1 << 20;
    c.given.push((owned(0), owned(0) + bytes));
    let bank = e.admit(&mut c, 7, owned(0), bytes).unwrap();
    c.open(bank, owned(0));
    own.iter()
        .enumerate()
        .for_each(|(i, &v)| c.poke(bank, i, v));
    (c, e)
}

/// The card gets the very lists that single orders make, one after the
/// other; only the numbers they end with are others. The picture leaves the
/// caches once before all of them, and once after.
#[test]
fn several_draws_are_the_lists_of_single_ones() {
    let (size, side) = ((150, 130), apps::Side::Room(three::room::ALL, 1.0));
    for raw in [false, true] {
        let mut lists = Vec::new();
        for together in [false, true] {
            // Single orders one by one, each as it was sent.
            let mut all = Vec::new();
            let mut memory = vec![0; 1 << 18];
            let mut far = sefar_3d::Far::new(&mut memory, |m, n| {
                all.push((m.to_vec(), n));
                Ok(())
            })
            .forget_depths();
            if !raw {
                far = far.finished_corners();
            }
            if together {
                far = far.together();
            }
            apps::cube(&mut far, size, side).unwrap();
            drop(far);
            let (mut c, mut e) = with_a_program(&all[0].0);
            let bank = e.bank_of(7).unwrap();
            c.lists = Some(Vec::new());
            for (own, words) in &all {
                own.iter()
                    .enumerate()
                    .for_each(|(i, &v)| c.poke(bank, i, v));
                c.flushed.clear();
                assert_eq!(e.draw_order(&mut c, 7, &own[..*words]), Ok(()));
                let pages = (size.0 * size.1 * 4).div_ceil(4096);
                let of_all = c.flushed.iter().filter(|f| f.1.h == pages);
                assert_eq!(of_all.count(), 2);
                if together {
                    // And the sky and the floor.
                    assert_eq!(c.flushed.len(), 4);
                }
            }
            assert_eq!(all.len() == 1, together);
            lists.push(c.lists.take().unwrap());
            desktop_goes_on(&mut c, &mut e);
        }
        assert!(lists[0].len() >= 6 && lists[0].len() == lists[1].len());
        for (one, other) in lists[0].iter().zip(&lists[1]) {
            let (one, other) = (one.concat(), other.concat());
            assert_eq!(one.len(), other.len());
            let others = one.iter().zip(&other).filter(|(a, b)| a != b).count();
            assert!(others <= 1, "{others} other words");
        }
    }
}

/// Who loses the depths between two lists is not asked for several draws,
/// and for everything else as before.
#[test]
fn a_card_that_forgets_depths_gets_draws_one_by_one() {
    let mut c = card();
    c.fault = Some(Fault::Forgets);
    let mut e = start_for_programs(&mut c);
    let (done, said) = try_apps(&mut c, &mut e);
    assert_eq!(done, Ok(true));
    let wrong = "Crossing with its own corners in one order of program 0: WRONG";
    assert!(said.iter().any(|l| l.contains(wrong)));
    assert!(!e.apps.together && e.apps.vertices.is_some() && e.apps.more == ALL_MORE);
    let bytes = 1 << 20;
    c.given.push((owned(0), owned(0) + bytes));
    let bank = e.admit(&mut c, 7, owned(0), bytes).unwrap();
    c.open(bank, owned(0));
    for together in [true, false] {
        let side = match together {
            true => apps::Side::Crossing,
            false => apps::Side::Plain,
        };
        let (own, words) = orders((120, 90), side, true, together);
        own.iter()
            .enumerate()
            .for_each(|(i, &v)| c.poke(bank, i, v));
        let done = e.draw_order(&mut c, 7, &own[..words[0]]);
        let want = match together {
            true => Err(apps::No::This("several draws at once")),
            false => Ok(()),
        };
        assert_eq!(done, want);
    }
    desktop_goes_on(&mut c, &mut e);
}

/// So long that others would wait: not all of it is drawn, the program is
/// told, and loses nothing.
#[test]
fn several_draws_do_not_keep_the_card_for_long() {
    let side = apps::Side::Room(three::room::ALL, 1.0);
    let (own, words) = orders((150, 130), side, true, true);
    let (mut c, mut e) = with_a_program(&own);
    assert_eq!(e.draw_order(&mut c, 7, &own[..words[0]]), Ok(()));
    c.pace = 15_000;
    for _ in 0..5 {
        let before = c.time.get();
        c.lists = Some(Vec::new());
        let done = e.draw_order(&mut c, 7, &own[..words[0]]);
        assert_eq!(done, Err(apps::No::This("too much for one order")));
        assert!(c.time.get() - before < 60_000);
        assert_eq!(c.lists.take().unwrap().len(), 3);
        assert!(e.takes_programs() && e.apps.stuck == 0);
        desktop_goes_on(&mut c, &mut e);
    }
    c.pace = 0;
    assert_eq!(e.draw_order(&mut c, 7, &own[..words[0]]), Ok(()));
}

/// The second of two draws never ends.
#[test]
fn a_loop_without_an_end_among_several_costs_its_own_program_the_card() {
    let (bad, bad_words) = apps::endless(false).unwrap();
    let (good, good_words) = order((64, 48));
    let mut both = vec![0x5333_4406, 2, good_words as u32, bad_words as u32];
    both.extend(&good[..good_words]);
    both.extend(&bad[..bad_words]);
    let picture = both.len().div_ceil(1024) as u32;
    (both[4 + 11], both[4 + good_words + 11]) = (picture, picture);
    let (mut c, mut e) = with_a_program(&both);
    let bytes = 1 << 20;
    c.given.push((owned(1), owned(1) + bytes));
    let bank = e.admit(&mut c, 50, owned(1), bytes).unwrap();
    c.open(bank, owned(1));
    good.iter()
        .enumerate()
        .for_each(|(i, &v)| c.poke(bank, i, v));
    for _ in 0..8 {
        c.told.take();
        // The pointer does not wait for the end of all of them.
        c.moves = (0..8).map(|n| (40 + n, 50)).collect();
        let done = e.draw_order(&mut c, 7, &both);
        assert!(c.moves.is_empty());
        assert!(matches!(done, Err(apps::No::Never(_))), "{done:?}");
        let told = c.told.take();
        assert!(told.iter().any(|t| t.line.contains("draw 2 of 2; ")));
        e.dismiss(&mut c, 7);
        desktop_goes_on(&mut c, &mut e);
        assert_eq!(e.draw_order(&mut c, 50, &good[..good_words]), Ok(()));
        assert!(e.takes_programs() && e.works());
        let mine = e.admit(&mut c, 7, owned(0), bytes).unwrap();
        c.open(mine, owned(0));
    }
}

#[test]
fn broken_orders_of_several_draws_reach_nothing_of_anybody_else() {
    for side in [
        apps::Side::Crossing,
        apps::Side::Room(three::room::ALL, 1.0),
    ] {
        let (own, words) = orders((64, 48), side, true, true);
        let words = words[0];
        let (mut c, mut e) = with_a_program(&own);
        let bank = e.bank_of(7).unwrap();
        let count = own[1] as usize;
        let mut heads = vec![2 + count];
        for n in 0..count - 1 {
            heads.push(heads[n] + (own[2 + n] & 0xffff) as usize);
        }
        let mut seed = 3u32;
        let mut next = |n: usize| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as usize % n
        };
        let (mut refused, mut drawn) = (0, 0);
        for round in 0..1200 {
            let mut o = own[..words].to_vec();
            let at = match round % 4 {
                0 => next(2 + count),
                1 => heads[next(count)] + next(60),
                _ => next(words),
            };
            o[at] = match next(6) {
                0 => next(1 << 24) as u32,
                1 => o[at] ^ 1 << next(32),
                2 => u32::MAX,
                3 => o[next(words)],
                4 => o[at] ^ 1 << 31,
                _ => next(60) as u32,
            };
            match e.draw_order(&mut c, 7, &o) {
                Ok(()) => drawn += 1,
                Err(apps::No::This(_)) => refused += 1,
                Err(apps::No::Never(_)) => {
                    refused += 1;
                    e.dismiss(&mut c, 7);
                    assert_eq!(e.admit(&mut c, 7, owned(0), 1 << 20), Ok(bank));
                    e.apps.stuck = 0;
                }
            }
            assert_eq!(c.stopped, 0, "outside what the kernel gave");
        }
        assert!(
            refused > 200 && drawn > 100,
            "{refused} refused, {drawn} drawn"
        );
        desktop_goes_on(&mut c, &mut e);
    }
}

#[test]
fn a_room_as_large_as_a_window_is_one_order() {
    let side = apps::Side::Room(three::room::ALL, 1.0);
    let (own, words) = orders((300, 300), side, true, true);
    let (mut c, mut e) = with_a_program(&own);
    // Within half of what an order may have, and of the memory asked for.
    println!("SIZE {} words of {}", words[0], sefar_3d::wire::MOST_WORDS);
    assert!(words.len() == 1 && words[0] * 2 < sefar_3d::wire::MOST_WORDS);
    c.lists = Some(Vec::new());
    assert_eq!(e.draw_order(&mut c, 7, &own[..words[0]]), Ok(()));
    assert_eq!(c.lists.take().unwrap().len(), 12);
}

/// A card that is wrong, stuck or slower with many threads keeps to few, and
/// draws for programs all the same.
fn too_many_threads(fault: Fault, about: &str) {
    let mut c = card();
    c.fault = Some(fault);
    let mut e = start_for_programs(&mut c);
    let (done, said) = try_apps(&mut c, &mut e);
    assert_eq!((done, e.apps.crew), (Ok(true), Crew::FEW));
    assert!(e.apps.shared && e.apps.together && e.apps.vertices.is_some());
    assert!(said.iter().any(|l| l.contains(about)), "{about}");
    let stays = format!(
        "threads: {} for pixels, {} for corners from here on",
        Crew::FEW.pixels,
        Crew::FEW.corners
    );
    assert!(said.contains(&stays));
    let bytes = 1 << 20;
    c.given.push((owned(0), owned(0) + bytes));
    let bank = e.admit(&mut c, 7, owned(0), bytes).unwrap();
    c.open(bank, owned(0));
    let (own, words) = order((120, 90));
    let all = own.iter().enumerate();
    all.for_each(|(i, &v)| c.poke(bank, i, v));
    let restarts = c.restarts.len();
    assert_eq!(e.draw_order(&mut c, 7, &own[..words]), Ok(()));
    assert_eq!(c.restarts.len(), restarts);
    desktop_goes_on(&mut c, &mut e);
}
#[test]
fn many_threads_that_draw_wrong_are_not_used() {
    too_many_threads(Fault::Crowd, "WRONG");
}
#[test]
fn many_threads_that_never_end_are_not_used() {
    too_many_threads(Fault::Crowded, "threads: FAILED");
}
#[test]
fn many_threads_that_take_longer_are_not_used() {
    let many = format!(
        "with {} for pixels, {} for corners: right",
        Crew::MANY.pixels,
        Crew::MANY.corners
    );
    too_many_threads(Fault::Slower, &many);
}

/// With many, a job that never ends leaves few for all.
#[test]
fn many_threads_are_few_after_a_job_that_did_not_end() {
    let mut c = at_lowest_speed(None);
    c.regs.remove(&0xa008);
    c.regs.insert(0x14_5998, 7 << 16 | 13 << 8 | 23);
    let mut e = start_for_programs(&mut c);
    let (done, said) = try_apps(&mut c, &mut e);
    assert_eq!((done, e.apps.crew), (Ok(true), Crew::MANY));
    let clock = "clock: 350 MHz, 0 asked for; from 350 to 1150 (steady 650)";
    assert!(said.iter().any(|l| l.starts_with(clock)));
    let bytes = 1 << 20;
    c.given.push((owned(0), owned(0) + bytes));
    let bank = e.admit(&mut c, 7, owned(0), bytes).unwrap();
    c.open(bank, owned(0));
    let all = |crew: Crew| [crew.pixels, crew.corners, crew.places];
    let threads = |c: &mut Card| {
        let lists = c.lists.replace(Vec::new()).unwrap();
        threads_of(lists.last().unwrap())
    };
    c.lists = Some(Vec::new());
    let (own, words) = any_order((120, 90), apps::Side::Plain, true);
    let put = |c: &mut Card, bank: usize, own: &[u32]| {
        let own = own.iter().enumerate();
        own.for_each(|(i, &v)| c.poke(bank, i, v))
    };
    put(&mut c, bank, &own);
    assert_eq!(e.draw_order(&mut c, 7, &own[..words]), Ok(()));
    assert_eq!(threads(&mut c), all(Crew::MANY));
    // The desktop's own draws never have more than before.
    desktop_goes_on(&mut c, &mut e);
    assert_eq!(threads(&mut c)[0], Crew::FEW.pixels);
    let (bad, bad_words) = apps::endless(false).unwrap();
    put(&mut c, bank, &bad);
    let done = e.draw_order(&mut c, 7, &bad[..bad_words]);
    assert!(matches!(done, Err(apps::No::Never(_))));
    assert_eq!(e.apps.crew, Crew::FEW);
    e.dismiss(&mut c, 7);
    let bank = e.admit(&mut c, 8, owned(0), bytes).unwrap();
    c.open(bank, owned(0));
    put(&mut c, bank, &own);
    assert_eq!(e.draw_order(&mut c, 8, &own[..words]), Ok(()));
    assert_eq!(threads(&mut c), all(Crew::FEW));
}
/// Program 7, and the words of its order.
fn program_seven(c: &mut Card, e: &mut Engine) -> (Vec<u32>, usize) {
    let bytes = 1 << 20;
    c.given.push((owned(0), owned(0) + bytes));
    let bank = e.admit(c, 7, owned(0), bytes).unwrap();
    c.open(bank, owned(0));
    let (own, words) = any_order((120, 90), apps::Side::Plain, true);
    let all = own.iter().enumerate();
    all.for_each(|(i, &v)| c.poke(bank, i, v));
    (own, words)
}

#[test]
fn the_card_is_quicker_while_programs_draw() {
    let mut c = at_lowest_speed(None);
    let mut e = start_for_programs(&mut c);
    let (done, said) = try_apps(&mut c, &mut e);
    assert_eq!((done, e.pace.steady), (Ok(true), 13 * STEPS.each));
    assert!(said.contains(&"clock: 650 MHz while programs draw, else 350".into()));
    // Slow for the desktop, until a program draws.
    let asked = |c: &Card| c.regs[&0xa008] / speed(1);
    assert_eq!((asked(&c), c.regs.contains_key(&0xa024)), (7, false));
    desktop_goes_on(&mut c, &mut e);
    let (own, words) = program_seven(&mut c, &mut e);
    assert_eq!(asked(&c), 7);
    assert_eq!(e.draw_order(&mut c, 7, &own[..words]), Ok(()));
    assert_eq!((asked(&c), c.speeds.last()), (13, Some(&13)));
    // The desktop draws in between; a second after the last one it is slow.
    desktop_goes_on(&mut c, &mut e);
    assert_eq!(asked(&c), 13);
    c.time.set(c.time.get() + 1_000_000);
    desktop_goes_on(&mut c, &mut e);
    assert_eq!(asked(&c), 7);
    // A restart may forget it: it is asked for again.
    assert_eq!(e.draw_order(&mut c, 7, &own[..words]), Ok(()));
    c.regs.insert(0xa008, speed(7));
    c.regs.insert(0xa01c, runs(7));
    assert_eq!(e.draw_order(&mut c, 7, &own[..words]), Ok(()));
    assert_eq!(c.speeds.last(), Some(&13));
    // The last program is gone.
    e.dismiss(&mut c, 7);
    assert_eq!(asked(&c), 7);
    // A draw that does not end: never again.
    let (own, words) = program_seven(&mut c, &mut e);
    let (bad, bad_words) = apps::endless(false).unwrap();
    let done = e.draw_order(&mut c, 7, &bad[..bad_words]);
    assert!(matches!(done, Err(apps::No::Never(_))));
    assert_eq!((asked(&c), e.pace.steady), (7, 0));
    assert_eq!(e.draw_order(&mut c, 7, &own[..words]), Ok(()));
    assert_eq!((asked(&c), c.speeds.last()), (7, Some(&7)));
    desktop_goes_on(&mut c, &mut e);
}

fn too_fast(fault: Fault, about: &str) {
    let mut c = at_lowest_speed(Some(fault));
    // How requests are taken stays as the firmware left it.
    let how = [(0xa014, 5), (0xa024, 0x12), (0xa068, 7), (0xa168, 9)];
    c.regs.extend(how);
    let mut e = start_for_programs(&mut c);
    let (done, said) = try_apps(&mut c, &mut e);
    assert_eq!((done, e.pace.steady), (Ok(true), 0));
    how.iter()
        .for_each(|(r, v)| assert_eq!(c.regs[r], *v, "{r:x}"));
    assert_eq!((e.apps.crew, c.stopped), (Crew::MANY, 0));
    assert!(said.iter().any(|l| l.contains(about)), "{about}");
    assert!(said.contains(&"clock: 350 MHz from here on".into()));
    let (own, words) = program_seven(&mut c, &mut e);
    let restarts = c.restarts.len();
    assert_eq!(e.draw_order(&mut c, 7, &own[..words]), Ok(()));
    assert_eq!(c.restarts.len(), restarts);
    assert_eq!((c.regs[&0xa008], c.speeds.last()), (speed(7), Some(&7)));
    desktop_goes_on(&mut c, &mut e);
}
#[test]
fn a_speed_that_draws_wrong_is_not_used() {
    too_fast(Fault::Haste, "with 650: WRONG");
}
#[test]
fn a_speed_at_which_nothing_ends_is_not_used() {
    too_fast(Fault::Hasted, "clock: FAILED");
}
#[test]
fn a_speed_that_is_no_quicker_is_not_used() {
    too_fast(Fault::Heavy, "with 650: right");
}
#[test]
fn a_card_that_does_not_follow_keeps_its_speed() {
    too_fast(Fault::Lazy, "requests are as they were again");
}

#[test]
fn requests_are_made_to_count_if_they_do_not() {
    let mut c = at_lowest_speed(Some(Fault::Closed));
    let mut e = start_for_programs(&mut c);
    let (done, said) = try_apps(&mut c, &mut e);
    assert_eq!((done, e.pace.steady), (Ok(true), 13 * STEPS.each));
    assert!(said.iter().any(|l| l.contains("it did not follow")));
    assert_eq!((c.regs[&0xa024], c.regs[&0xa014]), (0xd92, LIMITS));
    // But not where that could interrupt.
    let mut c = at_lowest_speed(Some(Fault::Closed));
    c.regs.insert(0x4_402c, 1);
    let mut e = start_for_programs(&mut c);
    assert_eq!(try_apps(&mut c, &mut e).0, Ok(true));
    assert_eq!((e.pace.steady, c.regs.get(&0xa024)), (0, None));
}

/// Nothing is asked of a card whose firmware chose a higher speed, or that
/// names none.
#[test]
fn a_card_with_a_speed_of_its_own_keeps_it() {
    for (asked, can) in [(speed(20), 7 << 16 | 13 << 8 | 22), (speed(7), 0)] {
        let mut c = at_lowest_speed(None);
        c.regs.insert(0xa008, asked);
        c.regs.insert(0x14_5998, can);
        let mut e = start_for_programs(&mut c);
        let (done, said) = try_apps(&mut c, &mut e);
        assert_eq!((done, e.pace.steady), (Ok(true), 0));
        assert!(said.contains(&"clock: stays as the firmware has it".into()));
        let (own, words) = program_seven(&mut c, &mut e);
        assert_eq!(e.draw_order(&mut c, 7, &own[..words]), Ok(()));
        assert_eq!((c.regs[&0xa008], c.speeds.last()), (asked, Some(&7)));
    }
}

/// What the start says of all that pages have beside, on a card of either
/// kind in what the manual leaves open.
#[test]
fn stencils_lines_and_points_are_the_references() {
    for (turned, half) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut c = card();
        (c.turned, c.half) = (turned, half);
        let mut e = start(&mut c);
        assert_eq!(try_3d(&mut c, &mut e).0, Ok(true));
        let tiles = three::rest::Tiles { turned, half };
        assert_eq!((e.rest.tiles, e.rest.right), (tiles, [true; 9]));
        assert_eq!(e.restarts, 0);
    }
}

/// One of them wrong: that one is not used, and all others are.
#[test]
fn one_of_the_rest_that_is_wrong_is_not_used() {
    use three::rest::*;
    for (fault, wrong) in [
        (Fault::Marks, STENCILS),
        (Fault::Range, RANGE),
        (Fault::Given, GIVEN_COLORS),
        (Fault::Unmoved, MOVED),
        (Fault::Strips, STRIPS),
        (Fault::Lines, LINES),
        (Fault::Small, POINTS),
        (Fault::Flat, LOOKS),
    ] {
        let mut c = card();
        c.fault = Some(fault);
        let mut e = start(&mut c);
        assert_eq!(try_3d(&mut c, &mut e).0, Ok(true));
        let mut want = [true; 9];
        want[wrong] = false;
        assert_eq!((e.rest.right, e.restarts), (want, 0), "{fault:?}");
        assert_eq!(
            e.more,
            three::More::default().with(three::More::default(), |_, _| true)
        );
    }
}

use three::rest::four::{self as samples, Four};

/// The start with a card of several speeds, as the real ones are.
fn start_with_four(c: &mut Card) -> Engine {
    c.regs.insert(0x14_5998, 7 << 16 | 13 << 8 | 23);
    let mut e = start_for_programs(c);
    assert_eq!(try_apps(c, &mut e).0, Ok(true));
    e
}
/// Only its last part once more, for a card that has changed: all before it
/// is about other things.
fn four_again(c: &mut Card, e: &mut Engine) -> Four {
    let kept = c.given.len();
    c.given.push((owned(1), owned(1) + apps::TEST_BYTES[1]));
    let bank = e.admit(c, 1, owned(1), apps::TEST_BYTES[1]).unwrap();
    c.open(bank, owned(1));
    e.try_four(c, bank, &mut |line| println!("{line}"));
    e.dismiss(c, 1);
    c.given.truncate(kept);
    e.rest.four
}
fn four_but(order: u8, wrong: Option<usize>) -> Four {
    let mut right = [true; samples::ROWS];
    wrong.into_iter().for_each(|n| right[n] = false);
    Four { order, right }
}

/// Four samples a pixel, on a card of any kind in what the manual leaves
/// open: the driver finds out in which order their depths lie.
fn four_samples(turned: bool, half: bool) {
    let mut c = card();
    (c.turned, c.half) = (turned, half);
    let mut e = start_with_four(&mut c);
    assert_eq!((e.rest.four, e.restarts), (four_but(0, None), 0));
    for order in [3, 1, 2] {
        c.order = order;
        let four = four_again(&mut c, &mut e);
        assert_eq!((four, e.restarts), (four_but(order, None), 0));
        assert_eq!(four.told(), Some(order));
    }
    desktop_goes_on(&mut c, &mut e);
}
#[test]
fn four_samples_are_the_references() {
    four_samples(false, true);
}
#[test]
fn four_samples_are_the_references_on_another_card() {
    four_samples(true, false);
}

/// Something of them wrong: that is not used, or none of it.
#[test]
fn four_samples_that_are_wrong_are_not_used() {
    let mut c = card();
    let mut e = start_with_four(&mut c);
    for (fault, four) in [
        (Fault::FourColors, Four::default()),
        (Fault::FourDepths, Four::default()),
        (Fault::FourStay, four_but(0, Some(samples::HOLES))),
        (Fault::FourMarks, four_but(0, Some(samples::STENCILS))),
        (Fault::FourThin, four_but(0, Some(samples::LINES))),
        (Fault::FourSmall, four_but(0, Some(samples::POINTS))),
        (Fault::FourUnmoved, four_but(0, Some(samples::MOVED))),
        // Textures in tiles, too.
        (Fault::Flat, four_but(0, Some(samples::TOGETHER))),
    ] {
        c.fault = Some(fault);
        assert_eq!(four_again(&mut c, &mut e), four, "{fault:?}");
        let told = !matches!(fault, Fault::FourColors | Fault::FourDepths | Fault::Flat);
        assert_eq!(four.told().is_some(), told, "{fault:?}");
    }
    // All of them in the middle: not one edge is smooth.
    c.fault = Some(Fault::FourMiddle);
    let four = four_again(&mut c, &mut e);
    assert!(!four.right[samples::EDGES] && four.told().is_none());
    c.fault = None;
    assert_eq!(four_again(&mut c, &mut e), four_but(0, None));
    assert_eq!(e.restarts, 0);
    desktop_goes_on(&mut c, &mut e);
}

/// They stop the engine: all else is as it would be without them.
#[test]
fn four_samples_that_never_end_cost_nothing_else() {
    let mut c = card();
    let e = start_with_four(&mut c);
    let mut worse = card();
    worse.fault = Some(Fault::FourStuck);
    let mut o = start_with_four(&mut worse);
    assert_eq!(o.rest.four, Four::default());
    assert_eq!(worse.restarts.len(), c.restarts.len() + 1);
    assert_eq!((o.rest.right, o.more), (e.rest.right, e.more));
    assert_eq!((o.apps.crew, o.restarts), (e.apps.crew, e.restarts));
    assert!(e.pace.steady > 0);
    assert_eq!(o.pace.steady, e.pace.steady);
    assert_eq!(o.apps.vertices, e.apps.vertices);
    assert!(o.apps.shared && o.apps.together && o.apps.stuck_shared == 0);
    desktop_goes_on(&mut worse, &mut o);
}

/// A real Samsung NP350V5C called its points wrong: `(worst 2, moved 0, wrong
/// 5 Some((3e, 21, ff291cb2, ff2b1fb3)))`. This is a card that drops what is
/// less than an eighth of a pixel of a width: as many pixels are wrong, and
/// the first is the same but for 1 of 255 in blue. With widths of whole
/// eighths it is right.
#[test]
fn points_as_wide_as_a_card_can_say() {
    use sefar_3d::{Draw, Drawn, Pipeline, Reference, Renderer, Target, Topology};
    struct Eighths;
    impl Renderer for Eighths {
        fn name(&self) -> &str {
            "eighths"
        }
        fn draw(&mut self, p: &Pipeline, d: &Draw, to: &mut Target) -> Result<Drawn, &'static str> {
            assert_eq!((d.topology, p.stride), (Topology::Points, 32));
            let wide = |s: &(sefar_3d::shader::Special, _)| {
                s.0 == sefar_3d::shader::Special::PointSize
            };
            if !p.vertex.special_out.iter().any(wide) {
                return Reference.draw(p, d, to);
            }
            let mut vertices = d.vertices.to_vec();
            for size in vertices.as_chunks_mut::<4>().0.iter_mut().skip(7).step_by(8) {
                let whole = (f32::from_le_bytes(*size) * 8.0) as u32;
                *size = (whole as f32 / 8.0).to_le_bytes();
            }
            let d = Draw {
                vertices: &vertices,
                ..*d
            };
            Reference.draw(p, &d, to)
        }
    }
    let before = [
        (-0.7113, -0.6917, 1.0),
        (-0.4717, -0.7123, 2.7),
        (-0.1171, -0.6733, 7.31),
        (0.4313, -0.5179, 64.23),
        (-0.4719, 0.3917, 120.9),
        (1.0713, 0.7171, 77.7),
        (0.3719, 0.6113, 0.2),
        (0.5171, 0.6119, 12.6),
    ];
    let mut row = Vec::from(three::rest::rows().unwrap()).swap_remove(three::rest::POINTS);
    for old in [true, false] {
        if old {
            row.draws = three::rest::points(before).unwrap();
        } else {
            row = Vec::from(three::rest::rows().unwrap()).swap_remove(three::rest::POINTS);
        }
        let want = row.draw(&mut Reference).unwrap();
        let got = row.draw(&mut Eighths).unwrap();
        let m = three::Match::new(&got.0, &want.0, three::SIDE as usize);
        if old {
            assert_eq!((m.worst, m.moved, m.wrong), (2, 0, 5));
            assert_eq!(m.first, Some((0x3e, 0x21, 0xff29_1cb3, 0xff2b_1fb3)));
            assert!(!m.good());
        } else {
            assert!(got == want);
        }
    }
}

// ---- Pictures that stay in a program's memory (step D-3) ----

/// Every order a row of the start's pictures makes: the memory before it,
/// and how many words it has.
fn letters(row: usize) -> Vec<(Vec<u32>, usize)> {
    use sefar_3d::shared::{Near, StandIn};
    let mut all = Vec::new();
    let mut memory = vec![0; 1 << 18];
    let mut by = StandIn::default();
    let mut near = Near {
        memory: &mut memory,
        run: Box::new(|own, words| {
            all.push((own.to_vec(), words));
            by.run(own, words);
            Ok(())
        }),
        rgba: row % 2 == 1,
        turned: false,
        tiled: false,
        why: Default::default(),
    };
    three::rest::rows().unwrap()[row].draw(&mut near).unwrap();
    drop(near);
    all
}
fn ask(
    c: &mut Card,
    e: &mut Engine,
    bank: usize,
    own: &[u32],
    words: usize,
) -> Result<(), apps::No> {
    own.iter()
        .enumerate()
        .for_each(|(i, &v)| c.poke(bank, i, v));
    let room = Rect {
        x: 0,
        y: 0,
        w: 1024,
        h: own.len() as u32 / 1024,
    };
    c.flush(bank, PAGE, room);
    let done = e.draw_order(c, 7, &own[..words]);
    c.flush(bank, PAGE, room);
    done
}
fn answer(c: &Card, bank: usize) -> sefar_3d::shared::Reply {
    let words = core::array::from_fn(|n| c.peek(bank, n));
    sefar_3d::shared::hear(&words).unwrap()
}
fn in_its_memory(c: &mut Card) -> (Engine, usize) {
    let mut e = start_for_programs(c);
    assert_eq!(try_apps(c, &mut e).0, Ok(true));
    let bytes = 1 << 20;
    c.given.push((owned(0), owned(0) + bytes));
    let bank = e.admit(c, 7, owned(0), bytes).unwrap();
    c.open(bank, owned(0));
    (e, bank)
}

#[test]
fn pictures_that_stay_wrong_cost_only_themselves() {
    for fault in [Fault::BlueFirst, Fault::InOrder] {
        let mut c = card();
        let mut e = start_for_programs(&mut c);
        c.fault = Some(fault);
        let (done, said) = try_apps(&mut c, &mut e);
        if fault == Fault::BlueFirst {
            assert_eq!(done, Ok(true));
            assert!(said.iter().any(|l| l.contains("red first: WRONG")));
            assert!(e.apps.vertices.is_some() && e.takes_programs());
        }
        assert!(!e.apps.shared, "{fault:?}");
        desktop_goes_on(&mut c, &mut e);
    }
}

/// The answer says how many are done; the rest is left as it was.
#[test]
fn draws_before_a_refused_one_are_done() {
    use sefar_3d::shared::{Letter, read};
    let mut c = card();
    let (mut e, bank) = in_its_memory(&mut c);
    let (own, words) = letters(three::rest::DEPTHS_STAY).remove(0);
    let (canvas, works) = read(&own[..words], own.len()).unwrap().unwrap();
    let good = works[0].clone();
    for lacks in [false, true] {
        e.rest.right[three::rest::STRIPS] = !lacks;
        let mut all = Letter::new(canvas);
        all.add(&good).unwrap();
        all.add(&good).unwrap();
        let mut strip = good.clone();
        strip.topology = sefar_3d::Topology::Strip;
        all.add(&strip).unwrap();
        all.add(&good).unwrap();
        let order: Vec<u32> = all.words().collect();
        let mut memory = own.clone();
        memory[..order.len()].copy_from_slice(&order);
        assert_eq!(ask(&mut c, &mut e, bank, &memory, order.len()), Ok(()));
        let a = answer(&c, bank);
        let want = if lacks {
            (2, "strips and fans")
        } else {
            (4, "")
        };
        assert_eq!((a.done, &a.why[..]), want);
        assert_eq!(a.most_pixels, sefar_3d::wire::MOST_PIXELS as u32);
    }
    // Only the question.
    let hello = sefar_3d::shared::greeting();
    assert_eq!(ask(&mut c, &mut e, bank, &hello, hello.len()), Ok(()));
    assert_eq!((answer(&c, bank).done, &answer(&c, bank).why[..]), (0, ""));
    desktop_goes_on(&mut c, &mut e);
}

/// What gets stuck costs its program the card; three times in a row, and
/// nobody draws like this any more, but all else goes on.
#[test]
fn pages_that_never_end_cost_only_this_way_of_drawing() {
    let mut c = card();
    let (mut e, _) = in_its_memory(&mut c);
    e.dismiss(&mut c, 7);
    let (own, words) = letters(three::rest::DEPTHS_STAY).remove(0);
    let (plain, plain_words) = order((120, 90));
    for n in 0..3 {
        assert!(e.apps.shared);
        let bank = e.admit(&mut c, 7, owned(0), 1 << 20).unwrap();
        c.open(bank, owned(0));
        c.patience = Some(0);
        let done = ask(&mut c, &mut e, bank, &own, words);
        assert!(matches!(done, Err(apps::No::Never(_))), "{done:?}");
        assert_eq!(answer(&c, bank).done, 0);
        c.patience = None;
        e.dismiss(&mut c, 7);
        desktop_goes_on(&mut c, &mut e);
        assert_eq!(e.apps.shared, n < 2);
    }
    let bank = e.admit(&mut c, 7, owned(0), 1 << 20).unwrap();
    c.open(bank, owned(0));
    assert!(e.takes_programs() && e.works());
    assert_eq!(ask(&mut c, &mut e, bank, &plain, plain_words), Ok(()));
    let done = ask(&mut c, &mut e, bank, &own, words);
    assert!(matches!(done, Err(apps::No::This(_))), "{done:?}");
}

#[test]
fn broken_orders_on_pictures_that_stay_neither() {
    use three::rest::*;
    broken_letters([DEPTHS_STAY, LOOKS]);
}
#[test]
fn broken_orders_with_stencils_and_points_neither() {
    use three::rest::*;
    broken_letters([STENCILS, POINTS]);
}
fn broken_letters(rows: [usize; 2]) {
    let mut c = card();
    let (mut e, bank) = in_its_memory(&mut c);
    let mut seed = 9u32;
    let mut next = |n: usize| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as usize % n
    };
    let (mut refused, mut drawn) = (0, 0);
    for (own, words) in rows.map(|row| letters(row).pop().unwrap()) {
        own.iter()
            .enumerate()
            .for_each(|(i, &v)| c.poke(bank, i, v));
        for round in 0..400 {
            let mut o = own[..words].to_vec();
            for _ in 0..1 + next(2) {
                // The head, the draw after the programs, any word.
                let programs = 12 + o[12] as usize % words + 1;
                let draws = (programs + 1 + own[programs] as usize) % words;
                let at = match round % 4 {
                    0 => next(12),
                    1 | 2 => draws + next(words - draws),
                    _ => next(words),
                };
                o[at] = match next(5) {
                    0 => next(1 << 24) as u32,
                    1 => o[at] ^ 1 << next(32),
                    2 => u32::MAX,
                    3 => o[next(words)],
                    _ => next(60) as u32,
                };
            }
            // Millions of corners take the model too long.
            if let Ok(Some((_, all))) = sefar_3d::shared::read(&o, own.len())
                && all.iter().any(|w| w.count > 3000)
            {
                continue;
            }
            match e.draw_order(&mut c, 7, &o) {
                Ok(()) if answer(&c, bank).done == 1 => drawn += 1,
                Ok(()) | Err(apps::No::This(_)) => refused += 1,
                Err(no) => panic!("{no:?}"),
            }
            assert_eq!(c.stopped, 0, "outside what the kernel gave");
        }
    }
    assert!(
        refused > 100 && drawn > 100,
        "{refused} refused, {drawn} drawn"
    );
    desktop_goes_on(&mut c, &mut e);
}

/// A vertex's number times its bytes may come out as any address. What the
/// program before left in the driver's pages must not be there.
#[test]
fn no_number_of_a_vertex_leads_to_another_program() {
    use sefar_3d::shared::{Letter, read};
    let mut c = card();
    let (mut e, bank) = in_its_memory(&mut c);
    let bytes = 1 << 20;
    c.given.push((owned(1), owned(1) + bytes));
    let other = e.admit(&mut c, 8, owned(1), bytes).unwrap();
    c.open(other, owned(1));
    let parts = apps::parts_with(e.apps.uses, e.apps.more).unwrap();
    let sides = [
        (any_order((120, 90), apps::Side::Plain, true), true),
        (
            any_order((130, 122), apps::Side::Room(parts, 1.1), true),
            true,
        ),
        // Also what the program itself drew in the old way.
        (any_order((120, 90), apps::Side::Plain, true), false),
    ];
    let (mut own, words) = letters(three::rest::DEPTHS_STAY).remove(0);
    let first = own.clone();
    let (canvas, works) = read(&first[..words], own.len()).unwrap().unwrap();
    for ((theirs, their_words), another) in sides {
        let (who, at) = if another { (8, other) } else { (7, bank) };
        theirs
            .iter()
            .enumerate()
            .for_each(|(i, &v)| c.poke(at, i, v));
        assert_eq!(e.draw_order(&mut c, who, &theirs[..their_words]), Ok(()));
        // Four numbers a vertex: every word of those pages can be hit.
        let mut w = works[0].clone();
        w.topology = sefar_3d::Topology::Points;
        w.stride = 16;
        w.attributes.iter_mut().for_each(|a| a.offset = 0);
        let vertices = apps::SHARED_AT + w.vertices.0 as u32 * 4;
        assert_eq!(vertices % 16, 0);
        let mut seen = 0;
        for (from, pages) in [
            (apps::WORK_AT, apps::WORK_PAGES as u32),
            (apps::DEPTHS_AT, 16),
        ] {
            // Every one in the first pages, then every 61st.
            let all: Vec<u32> = (0..pages * 256)
                .filter(|n| *n < three::CORNERS_FROM as u32 * 256 || n % 61 == 0)
                .map(|n| (from + n * 16).wrapping_sub(vertices) / 16)
                .collect();
            for some in all.chunks(6000) {
                let at = 1024 * 200;
                own[at..at + some.len()].copy_from_slice(some);
                (w.order, w.count) = (Some(at), some.len() as u32);
                let mut letter = Letter::new(canvas);
                letter.add(&w).unwrap();
                let order: Vec<u32> = letter.words().collect();
                own[..order.len()].copy_from_slice(&order);
                c.fetched = Some(Vec::new());
                assert_eq!(ask(&mut c, &mut e, bank, &own, order.len()), Ok(()));
                assert_eq!(answer(&c, bank).done, 1, "{}", answer(&c, bank).why);
                for (at, v) in c.fetched.take().unwrap() {
                    // Its own tables and programs, and nothing besides.
                    let mine = apps::WORK_AT + three::CORNERS_FROM as u32 * PAGE;
                    assert!(v == 0 || at < mine, "{v:#x} at {at:#x}");
                    seen += usize::from(v != 0);
                }
                // Nor is anything left between those.
                let own_pages = |c: &Card| -> Vec<[u32; 1024]> {
                    let all = 0..three::CORNERS_FROM as u64;
                    let page = |n| c.memory.get(&(WORK_AT + n * 4096));
                    all.map(|n| page(n).copied().unwrap_or([0; 1024])).collect()
                };
                let after = own_pages(&c);
                // As it is on pages that were never used.
                for n in 0..three::CORNERS_FROM as u64 {
                    c.memory.remove(&(WORK_AT + n * 4096));
                }
                assert_eq!(ask(&mut c, &mut e, bank, &own, order.len()), Ok(()));
                assert!(!another || own_pages(&c) == after);
            }
        }
        println!("{seen} words of its own");
    }
}

/// Orders as the browser wrote them for real pages, on the model card and
/// by the reference. `SEFAR_ORDERS` is a log of `bochsdrv` built with
/// `SEFAR_TEST_TOLD=1`. What the pictures held is not in it: noise here.
#[test]
#[ignore = "needs a log of the browser's orders"]
fn orders_of_pages() {
    use sefar_3d::{
        shared::{Letter, StandIn, read},
        tiles,
    };
    const ROOM: usize = (8 << 20) / 4;
    let log = std::fs::read_to_string(std::env::var("SEFAR_ORDERS").unwrap()).unwrap();
    // What it is, where, and the words.
    let mut told: Vec<(char, usize, usize, Vec<u32>)> = Vec::new();
    for line in log.lines().filter_map(|l| l.strip_prefix('@')) {
        let mut all = line.split_whitespace();
        if line.starts_with(['m', 'o']) {
            let what = all.next().unwrap().chars().next().unwrap();
            let mut n = || all.next().unwrap().parse::<usize>().unwrap();
            told.push((what, n(), n(), Vec::new()));
        } else if let Some(last) = told.last_mut() {
            last.3
                .extend(all.map(|v| u32::from_str_radix(v, 16).unwrap()));
        }
    }
    for (what, _, count, words) in &mut told {
        // Of a long list the log has the beginning.
        assert!(words.len() == *count || *what == 'm' && words.len() >= 768);
        *words = words.iter().copied().cycle().take(*count).collect();
    }
    let mut c = card();
    let mut e = start_for_programs(&mut c);
    assert_eq!(try_apps(&mut c, &mut e).0, Ok(true));
    c.given.push((owned(0), owned(0) + (ROOM as u64) * 4));
    let bank = e.admit(&mut c, 7, owned(0), ROOM as u64 * 4).unwrap();
    c.open(bank, owned(0));
    let mut by = StandIn::new(e.rest.tiles.turned);
    let mut next = 1u32;
    let mut noise = || {
        next = next.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        next >> 8 ^ next << 13
    };
    let (mut pieces, mut draws, mut seen) = (Vec::new(), 0, 0);
    let (mut depths, mut stencils) = (0, 0);
    let mut wrong = std::collections::BTreeMap::<String, usize>::new();
    for (what, at, _, words) in told {
        if what == 'm' {
            pieces.push((at, words));
            continue;
        }
        let pieces = core::mem::take(&mut pieces);
        let (canvas, works) = read(&words, 1 << 30).unwrap().unwrap();
        for work in &works {
            // Each alone, and all it names close together.
            let mut own = vec![0u32; ROOM];
            let mut end = 64 * 1024;
            let mut room = |words: usize| {
                let at = end;
                end = (at + words).next_multiple_of(1024);
                assert!(end <= ROOM, "this test's memory is too small");
                at
            };
            let mut w = work.clone();
            let mut c7 = canvas;
            let size = (c7.pitch * c7.height) as usize;
            c7.color = room(size + 1024) + canvas.color % 1024;
            own[c7.color..c7.color + size].fill_with(&mut noise);
            let bytes = |(pitch, lines): (u32, u32)| (pitch * lines) as usize / 4;
            let deep = bytes(tiles::depths(c7.width, c7.height));
            let marks = bytes(tiles::stencils(c7.width, c7.height));
            c7.depth = canvas.depth.map(|_| room(deep));
            c7.stencil = canvas.stencil.map(|_| room(marks));
            c7.turned = e.rest.tiles.turned;
            if let Some(at) = c7.depth {
                own[at..at + deep].fill_with(|| ((noise() % 4096) as f32 / 4095.0).to_bits());
            }
            if let Some(at) = c7.stencil {
                own[at..at + marks].fill_with(|| noise() & 0x0303_0303);
            }
            for (t, _) in &mut w.textures {
                let words = match t.look.depth {
                    true => bytes(tiles::depths(t.width, t.height)),
                    false => t.words(),
                };
                t.at = room(words);
                match t.look.depth {
                    true => own[t.at..t.at + words]
                        .fill_with(|| ((noise() % 4096) as f32 / 4095.0).to_bits()),
                    false => own[t.at..t.at + words].fill_with(&mut noise),
                }
            }
            let mut put = |at: usize, n: usize, to: usize| {
                let (_, all) = pieces.iter().find(|p| p.0 == at && p.1.len() == n).unwrap();
                own[to..to + n].copy_from_slice(all);
            };
            let to = room(w.vertices.1);
            put(w.vertices.0, w.vertices.1, to);
            w.vertices.0 = to;
            if let Some(at) = w.order {
                let to = room(w.count as usize);
                put(at, w.count as usize, to);
                w.order = Some(to);
            }
            let mut letter = Letter::new(c7);
            letter.add(&w).unwrap();
            let mut n = 0;
            for v in letter.words() {
                (own[n], n) = (v, n + 1);
            }
            let mut want = own.clone();
            assert_eq!(by.run(&mut want, n).why, "");
            assert_eq!(ask(&mut c, &mut e, bank, &own, n), Ok(()));
            let said = answer(&c, bank);
            draws += 1;
            let result = if said.done != 1 {
                format!("refused: {}", said.why)
            } else {
                let picture = |m: &dyn Fn(usize) -> u32| -> Vec<u32> {
                    let all = (0..c7.height).flat_map(|y| (0..c7.width).map(move |x| (x, y)));
                    all.map(|(x, y)| m(c7.color + (y * c7.pitch + x) as usize))
                        .collect()
                };
                let got = picture(&|n| c.peek(bank, n));
                let want_all = &want;
                let want = picture(&|n| want_all[n]);
                seen += usize::from(want != picture(&|n| own[n]));
                let near = |a: u32, b: u32| {
                    let far = |s: u32| (a >> s & 255).abs_diff(b >> s & 255) > 2;
                    ![0, 8, 16, 24].into_iter().any(far)
                };
                let odd = got.iter().zip(&want).filter(|(a, b)| !near(**a, **b));
                // The processor goes on where the card stopped, on the same
                // depths and marks: these count as much as the colours.
                let far = c7.depth.map_or(0, |at| {
                    let apart = |n| f32::from_bits(c.peek(bank, n)) - f32::from_bits(want_all[n]);
                    let all = (at..at + deep).filter(|&n| want_all[n] != own[n]);
                    depths += usize::from(all.clone().next().is_some());
                    (at..at + deep)
                        .filter(|&n| apart(n).abs() > 1e-4 || apart(n).is_nan())
                        .count()
                });
                let other = c7.stencil.map_or(0, |at| {
                    stencils += usize::from(want_all[at..at + marks] != own[at..at + marks]);
                    let bytes = |v: u32| v.to_le_bytes();
                    (at..at + marks)
                        .flat_map(|n| bytes(c.peek(bank, n) ^ want_all[n]))
                        .filter(|&b| b != 0)
                        .count()
                });
                match (odd.count(), far, other) {
                    (n, f, o) if n.max(f).max(o) * 50 <= got.len() => "good".into(),
                    all => format!(
                        "{all:?} of {} colours, depths, marks wrong, {:?}",
                        got.len(),
                        w.topology
                    ),
                }
            };
            *wrong.entry(result).or_default() += 1;
        }
    }
    println!(
        "{draws} draws of pages, {seen} of them seen, {depths} changed depths, \
         {stencils} marks: {wrong:#?}"
    );
    assert!(seen * 2 > draws);
    assert!(wrong.keys().all(|k| k == "good"));
}
