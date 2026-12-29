// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The book as a person changes it: after every change the values are those
//! of a new book typed cell by cell, and every change can be taken back.

use sheet_core::book::{Book, Spot};
use sheet_core::dates::Tongue;
use sheet_core::edit::Refused;
use sheet_core::look::{Edge, Line, Side};
use sheet_core::refs::{self, Area, At, COLS, ROWS, at};
use sheet_core::sheet::{Error, Value};

fn new() -> Book {
    let mut b = Book::new("Sheet1", Tongue::English);
    (b.local.point, b.local.group) = ('.', ',');
    b
}

fn a(s: &str) -> At {
    refs::read(s).unwrap()
}

fn area(s: &str) -> Area {
    refs::read_area(s).unwrap()
}

fn put(b: &mut Book, place: &str, t: &str) {
    b.enter(0, a(place), t).unwrap();
}

fn show(b: &Book, s: usize, p: At) -> String {
    b.seen(s, p).map(|s| s.text).unwrap_or_default()
}

fn get(b: &Book, place: &str) -> String {
    show(b, 0, a(place))
}

struct Dice(u64);
impl Dice {
    fn roll(&mut self, n: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as u32 % n
    }
    fn cell(&mut self) -> At {
        at(self.roll(14), self.roll(9))
    }
}

type Picture = Vec<(String, Vec<(At, String, u16, String)>, Vec<Area>)>;

/// Everything a person can see of the book.
fn picture(b: &Book) -> Picture {
    b.sheets
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let mut v = Vec::new();
            s.each_by_row(Area::ALL, |p, c| {
                v.push((p, b.typed(i, p), c.look, format!("{:?}", text(b, c.value))));
            });
            (s.name.clone(), v, s.merges.clone())
        })
        .collect()
}

fn text(b: &Book, v: Value) -> String {
    match v {
        Value::Text(t) => format!("{:?}", b.texts.get(t)),
        v => format!("{v:?}"),
    }
}

/// Cells that are one hold nothing but in the first, and no other such cells.
fn check_merges(b: &Book, what: &str) {
    for s in &b.sheets {
        for (i, m) in s.merges.iter().enumerate() {
            assert!(!m.is_one() && m.r1 < ROWS && m.c1 < COLS, "{what}: {m:?}");
            assert!(
                s.merges[..i].iter().all(|n| n.meet(m).is_none()),
                "{what}: {m:?}"
            );
            s.each(*m, |p, c| {
                assert!(p == m.first() || c.value == Value::Empty, "{what}: {m:?}");
            });
        }
    }
}

/// The values of a new book in which the same is typed.
fn check(b: &Book, what: &str) {
    check_merges(b, what);
    let (mut n, mut late) = (new(), Vec::new());
    for (i, s) in b.sheets.iter().enumerate() {
        if i > 0 {
            n.add_sheet(i, &s.name).unwrap();
        } else {
            let mut about = n.about(0);
            about.name = s.name.clone();
            n.set_about(0, about).unwrap();
        }
    }
    for (i, s) in b.sheets.iter().enumerate() {
        s.each(Area::ALL, |p, _| {
            let t = b.typed(i, p);
            // Half typed, there may be a ring that is none in the end.
            if n.enter(i, p, &t).is_err() {
                late.push((i, p, t));
            }
        });
    }
    while !late.is_empty() {
        let was = late.len();
        late.retain(|(i, p, t)| n.enter(*i, *p, t).is_err());
        if late.len() == was {
            // A number typed since made a ring of it: there it is told of.
            let ring = |(i, p, _): &(usize, At, String)| {
                b.sheets[*i].value(*p) == Value::Error(Error::Circle)
            };
            assert!(late.iter().all(ring), "{what}: {late:?}");
            return;
        }
    }
    for (i, s) in b.sheets.iter().enumerate() {
        s.each(Area::ALL, |p, c| {
            let t = b.typed(i, p);
            let (x, y) = (text(b, c.value), text(&n, n.sheets[i].value(p)));
            assert!(x == y, "{what}: {} {t}: {x}, not {y}", refs::name(p));
        });
    }
}

fn formula(d: &mut Dice, sheets: &[String]) -> String {
    let r = |d: &mut Dice| {
        let p = d.cell();
        let mut s = refs::name(p);
        if d.roll(4) == 0 {
            s = format!("${}", s);
        }
        if d.roll(4) == 0 {
            s = format!("{}!{s}", sheets[d.roll(sheets.len() as u32) as usize]);
        }
        s
    };
    let area = |d: &mut Dice| {
        let (p, q) = (d.cell(), d.cell());
        refs::area_name(Area::new(p, at(p.row + q.row / 3, p.col + q.col / 3)))
    };
    match d.roll(8) {
        0 => format!("=SUM({})", area(d)),
        1 => format!("={}+{}", r(d), r(d)),
        2 => format!("=IF({}>5,{},{})", r(d), r(d), r(d)),
        3 => format!("=COUNTIF({},\">3\")*{}", area(d), r(d)),
        4 => format!("=IFERROR({}/{},{})", r(d), r(d), r(d)),
        5 => format!("=MAX({},{})&\"x\"", area(d), r(d)),
        6 => format!("=SUMPRODUCT(({}>2)*1)", area(d)),
        _ => format!("={}*2-1", r(d)),
    }
}

#[test]
fn many_changes_and_back() {
    // `FROM=100 SEEDS=200 cargo test --release many` goes further. 12 and
    // 193 read a branch of an IF before its condition is known.
    let seeds = std::env::var("SEEDS").map_or(12, |s| s.parse().unwrap());
    let from = std::env::var("FROM").map_or(1, |s| s.parse().unwrap());
    let circles: u32 = std::thread::scope(|s| {
        let all: Vec<_> = (0..4)
            .map(|t| {
                s.spawn(move || {
                    (from..from + seeds)
                        .chain([193])
                        .filter(|n| n % 4 == t)
                        .map(changes_and_back)
                        .sum::<u32>()
                })
            })
            .collect();
        all.into_iter().map(|t| t.join().unwrap()).sum()
    });
    assert!(circles > 10, "rings were tried too: {circles}");
}

fn changes_and_back(seed: u64) -> u32 {
    let mut d = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut b = new();
    b.add_sheet(1, "Other").unwrap();
    let mut history = vec![picture(&b)];
    let (mut now, mut circles) = (0, 0);
    for step in 0..400 {
        let names: Vec<String> = b.sheets.iter().map(|s| s.name.clone()).collect();
        let s = d.roll(b.sheets.len() as u32) as usize;
        let p = d.cell();
        let n = 1 + d.roll(3);
        let block = Area::new(p, at(p.row + d.roll(4), p.col + d.roll(3)));
        let was = picture(&b);
        let mut what = format!("seed {seed} step {step}");
        let r = match d.roll(27) {
            0..=9 => {
                let f = formula(&mut d, &names);
                what += &format!(" {} {f}", refs::name(p));
                b.enter(s, p, &f)
            }
            10..=13 => b.enter(s, p, &d.roll(12).to_string()),
            14 => b.enter(s, p, "نص 7"),
            15 => b.clear(s, block, d.roll(2) == 0),
            16 => b.insert_lines(s, d.roll(2) == 0, p.row % 9, n),
            17 => b.delete_lines(s, d.roll(2) == 0, p.row % 9, n),
            18 | 19 => {
                let cut = d.roll(2) == 0;
                let Ok(t) = b.copy(s, block, cut) else {
                    continue;
                };
                let s2 = d.roll(b.sheets.len() as u32) as usize;
                let to = d.cell();
                what += &format!(" cut {cut} {block:?} to {to:?} of {s2}");
                b.paste(s2, Area::one(to), &t, false).map(|_| ())
            }
            20 => b.fill(
                s,
                block,
                Area {
                    r1: block.r1 + 3,
                    ..block
                },
            ),
            21 => b.restyle(s, block, |l| l.bold ^= true),
            22 if b.sheets.len() < 4 => {
                let name = b.new_name("S");
                b.copy_sheet(s, &name)
            }
            22 => b.remove_sheet(s),
            23 | 24 => b.merge(s, block).map(|_| ()),
            25 => {
                b.unmerge(s, block);
                Ok(())
            }
            _ => {
                b.move_sheet(0, b.sheets.len() - 1);
                Ok(())
            }
        };
        if let Err(e) = r {
            assert!(
                matches!(e, Refused::Circle(_) | Refused::Merged),
                "{what}: {e:?}"
            );
            circles += u32::from(e != Refused::Merged);
            assert!(picture(&b) == was, "{what}: refused, yet changed");
            continue;
        }
        check(&b, &what);
        if picture(&b) != was {
            history.truncate(now + 1);
            history.push(picture(&b));
            now += 1;
        }
        // Now and then some steps back, and some of them again.
        if d.roll(12) == 0 {
            let back = d.roll(6);
            for _ in 0..back {
                if now > 0 && b.undo().is_some() {
                    // A step may have changed what does not show here.
                    while now > 0 && picture(&b) != history[now] {
                        now -= 1;
                    }
                    assert!(picture(&b) == history[now], "{what}: undo");
                }
            }
            for _ in 0..d.roll(back + 1) {
                if b.redo().is_some() {
                    while now + 1 < history.len() && picture(&b) != history[now] {
                        now += 1;
                    }
                    assert!(picture(&b) == history[now], "{what}: redo");
                }
            }
            check(&b, &what);
        }
    }
    while b.undo().is_some() {}
    circles
}

#[test]
fn only_what_changed_is_worked_out() {
    let mut b = new();
    put(&mut b, "A1", "2");
    put(&mut b, "B1", "=A1*2");
    put(&mut b, "C1", "=B1+D1");
    put(&mut b, "D1", "=RAND()");
    let r = get(&b, "D1");
    put(&mut b, "A1", "5");
    assert_eq!(get(&b, "B1"), "10");
    assert_ne!(get(&b, "D1"), r, "a number by chance is new each time");
    // A formula typed later than the one that needs it.
    put(&mut b, "F1", "=G1+1");
    put(&mut b, "G1", "=H1+1");
    put(&mut b, "H1", "=I1+1");
    put(&mut b, "I1", "10");
    assert_eq!(get(&b, "F1"), "13");
    // Which cell it needs changes with another's value.
    put(&mut b, "A5", "=IF(B5=1,C5,D5)");
    put(&mut b, "C5", "=E5*10");
    put(&mut b, "D5", "=E5*100");
    put(&mut b, "E5", "1");
    assert_eq!(get(&b, "A5"), "100");
    put(&mut b, "B5", "1");
    assert_eq!(get(&b, "A5"), "10");
    put(&mut b, "E5", "3");
    assert_eq!(get(&b, "A5"), "30");
}

#[test]
fn a_ring_is_refused_and_told() {
    let mut b = new();
    put(&mut b, "A1", "=B1+1");
    put(&mut b, "B1", "=C1+1");
    let id = b.sheets[0].id;
    let ring = |v: &[&str]| v.iter().map(|p| Spot::new(id, a(p))).collect::<Vec<_>>();
    match b.enter(0, a("C1"), "=A1") {
        Err(Refused::Circle(mut r)) => {
            r.sort_by_key(|p| p.at.col);
            assert_eq!(r, ring(&["A1", "B1", "C1"]));
        }
        r => panic!("{r:?}"),
    }
    assert_eq!(b.typed(0, a("C1")), "");
    assert_eq!(get(&b, "A1"), "2");
    assert!(matches!(
        b.enter(0, a("D1"), "=D1"),
        Err(Refused::Circle(_))
    ));
    assert!(matches!(
        b.enter(0, a("D1"), "=SUM(D:D)"),
        Err(Refused::Circle(_))
    ));
    // One way out of it is not a ring.
    put(&mut b, "E1", "=IF(F1=0,1,G1)");
    put(&mut b, "G1", "=E1+1");
    assert_eq!(get(&b, "G1"), "2");
    // Made a ring by a number, it says so; and is well again after.
    put(&mut b, "F1", "1");
    assert_eq!(b.sheets[0].value(a("E1")), Value::Error(Error::Circle));
    assert_eq!(b.sheets[0].value(a("G1")), Value::Error(Error::Circle));
    put(&mut b, "F1", "0");
    assert_eq!((get(&b, "E1"), get(&b, "G1")), ("1".into(), "2".into()));
}

#[test]
fn a_title_over_its_columns_is_in_their_middle() {
    let mut b = new();
    put(&mut b, "A1", "Budget");
    b.merge(0, area("A1:D1")).unwrap();
    let side = |b: &Book, p: &str| b.looks.get(b.sheets[0].look(a(p))).side;
    assert_eq!(side(&b, "A1"), Side::Middle);
    // One that has a side of its own keeps it, and so do rows made one.
    b.restyle(0, area("B3"), |l| l.side = Side::Right).unwrap();
    b.merge(0, area("B3:C3")).unwrap();
    b.merge(0, area("A5:A7")).unwrap();
    assert_eq!((side(&b, "B3"), side(&b, "A5")), (Side::Right, Side::Usual));
}

#[test]
fn a_choice_waits_for_what_it_goes_by() {
    // While B1 is not worked out, nothing says that the cell itself is needed.
    let mut b = new();
    put(&mut b, "C1", "3");
    put(&mut b, "B1", "=C1*2");
    put(&mut b, "A1", "=IF(B1>0,1,A1+1)");
    for n in ["4", "5"] {
        put(&mut b, "C1", n);
        assert_eq!(get(&b, "A1"), "1");
        b.work_all();
        assert_eq!(get(&b, "A1"), "1");
    }
    // As a file brings them: all at once, the choice first.
    let mut b = new();
    let all = [
        ("A1", "=IFS(B1>0,1,TRUE,A1)"),
        ("A2", "=IF(B1>0,2,A2)"),
        ("B1", "=C1*2"),
        ("C1", "3"),
    ];
    b.enter_all(0, &all.map(|(p, t)| (a(p), t.to_string())))
        .unwrap();
    assert_eq!((get(&b, "A1"), get(&b, "A2")), ("1".into(), "2".into()));
}

#[test]
fn a_long_chain_needs_no_deep_calls() {
    let mut b = new();
    // Each needs the next, which is typed after it.
    let all: String = (2..=20_001).map(|i| format!("=A{i}+1\n")).collect();
    b.paste(0, area("A1"), &all, false).unwrap();
    b.enter(0, at(20_000, 0), "1").unwrap();
    assert_eq!(get(&b, "A1"), "20001");
    b.work_all();
    assert_eq!(get(&b, "A1"), "20001");
}

#[test]
fn formulas_follow_their_cells() {
    let mut b = new();
    put(&mut b, "A1", "1");
    put(&mut b, "A5", "5");
    put(&mut b, "C1", "=SUM(A1:A5)+$A$5");
    put(&mut b, "C2", "=SUM(A:A)");
    b.insert_lines(0, true, 2, 2).unwrap();
    assert_eq!(b.typed(0, a("C1")), "=SUM(A1:A7)+$A$7");
    assert_eq!(b.typed(0, a("C2")), "=SUM(A:A)");
    b.delete_lines(0, true, 6, 1).unwrap();
    assert_eq!(b.typed(0, a("C1")), "=SUM(A1:A6)+#REF!");
    b.undo();
    assert_eq!(b.typed(0, a("C1")), "=SUM(A1:A7)+$A$7");
    assert_eq!(get(&b, "C1"), "11");
    b.insert_lines(0, false, 0, 1).unwrap();
    assert_eq!(b.typed(0, a("D1")), "=SUM(B1:B7)+$B$7");
    // What was cut takes its formulas' aim with it, to another sheet too.
    b.add_sheet(1, "بيانات 2026").unwrap();
    let t = b.copy(0, area("B1:B7"), true).unwrap();
    b.paste(1, area("C3"), &t, false).unwrap();
    assert_eq!(
        b.typed(0, a("D1")),
        "=SUM('بيانات 2026'!C3:C9)+'بيانات 2026'!$C$9"
    );
    assert_eq!(get(&b, "D1"), "11");
    // The end of the sheet stops what is full.
    b.enter(0, at(ROWS - 1, 0), "x").unwrap();
    assert_eq!(b.insert_lines(0, true, 0, 1), Err(Refused::Edge));
    assert_eq!(b.insert_lines(0, false, COLS - 1, 1), Ok(()));
    // A removed sheet leaves an error, and comes back.
    b.remove_sheet(1).unwrap();
    assert_eq!(get(&b, "D1"), "#REF!");
    b.undo();
    assert_eq!(get(&b, "D1"), "11");
    assert_eq!(b.remove_sheet(1), Ok(()));
    assert_eq!(b.remove_sheet(0), Err(Refused::LastSheet));
}

#[test]
fn lines_put_in_and_taken_out() {
    // A whole column stays whole, whatever is put in at its start.
    let mut b = new();
    put(&mut b, "C5", "=SUM(A:A)");
    put(&mut b, "D5", "=SUM(2:2)");
    b.insert_lines(0, true, 0, 1).unwrap();
    assert_eq!(b.typed(0, a("C6")), "=SUM(A:A)");
    assert_eq!(b.typed(0, a("D6")), "=SUM(3:3)");
    b.insert_lines(0, false, 0, 1).unwrap();
    assert_eq!(b.typed(0, a("D6")), "=SUM(B:B)");
    assert_eq!(b.typed(0, a("E6")), "=SUM(3:3)");
    // Sizes go with their lines, and come back with them.
    let mut b = new();
    b.set_lines(0, true, 3, 4, |r| (r.size, r.chosen) = (60, true));
    let size = |b: &Book, i| b.sheets[0].rows.get(i).size;
    b.delete_lines(0, true, 2, 2).unwrap();
    assert_eq!([1, 2, 3].map(|i| size(&b, i)), [0, 60, 0]);
    b.undo().unwrap();
    assert_eq!([2, 3, 4, 5].map(|i| size(&b, i)), [0, 60, 60, 0]);
    b.redo().unwrap();
    assert_eq!([1, 2, 3].map(|i| size(&b, i)), [0, 60, 0]);
}

#[test]
fn filling_goes_on_with_a_list() {
    let mut b = new();
    for (i, t) in ["1", "=A1*2", "جانفي", "بند 1", "31/1/2026", "10", "lundi"]
        .iter()
        .enumerate()
    {
        b.enter(0, at(0, i as u32), t).unwrap();
    }
    put(&mut b, "A2", "3");
    put(&mut b, "F2", "20.5");
    put(&mut b, "E2", "28/2/2026");
    b.fill(0, area("A1:A2"), area("A1:A5")).unwrap();
    b.fill(0, area("B1:G1"), area("B1:G3")).unwrap();
    let row = |b: &Book, r: u32| (0..7).map(|c| show(b, 0, at(r, c))).collect::<Vec<_>>();
    assert_eq!(
        row(&b, 2),
        ["5", "10", "مارس", "بند 3", "02/02/2026", "10", "mercredi"]
    );
    assert_eq!(get(&b, "A5"), "9");
    b.undo();
    b.fill(0, area("F1:F2"), area("F1:F4")).unwrap();
    assert_eq!(get(&b, "F4"), "41.5");
    // Upward, and by months.
    put(&mut b, "H8", "15/3/2026");
    put(&mut b, "H9", "15/4/2026");
    b.fill(0, area("H8:H9"), area("H6:H9")).unwrap();
    assert_eq!(
        (get(&b, "H7"), get(&b, "H6")),
        ("15/02/2026".into(), "15/01/2026".into())
    );
    b.fill(0, area("H8:H9"), area("H8:H11")).unwrap();
    assert_eq!(get(&b, "H11"), "15/06/2026");
}

#[test]
fn looks_and_formats_follow_what_is_typed() {
    let mut b = new();
    put(&mut b, "A1", "1500 DA");
    put(&mut b, "A2", "27/12/2026");
    put(&mut b, "A3", "12.5%");
    put(&mut b, "B1", "=A1*2");
    put(&mut b, "B2", "=A2+30");
    put(&mut b, "B3", "=A2-A2");
    put(&mut b, "B4", "=A1*A3");
    let all: Vec<String> = ["A1", "A2", "A3", "B1", "B2", "B3", "B4"]
        .iter()
        .map(|p| get(&b, p))
        .collect();
    assert_eq!(
        all,
        [
            "1,500 DA",
            "27/12/2026",
            "12.5%",
            "3,000 DA",
            "26/01/2027",
            "0",
            "188 DA"
        ]
    );
    assert_eq!(b.typed(0, a("A3")), "12.5%");
    assert_eq!(b.typed(0, a("A2")), "27/12/2026");
    // A whole column takes a look, and its new cells have it.
    b.restyle(0, area("D:D"), |l| l.bold = true).unwrap();
    assert!(b.look(0, a("D500")).bold && !b.look(0, a("E500")).bold);
    put(&mut b, "D7", "x");
    assert!(b.look(0, a("D7")).bold);
    assert_eq!(b.sheets[0].count(), 8, "no cell was made for it");
    let id = b.looks.add_format("@");
    b.restyle(0, area("E1"), |l| l.format = id).unwrap();
    put(&mut b, "E1", "007");
    assert_eq!(get(&b, "E1"), "007");
    // A border around, taken away from the outside too.
    let e = Edge {
        line: Line::Thin,
        color: None,
    };
    b.borders(0, area("B2:C3"), false, Some(e)).unwrap();
    assert_eq!(b.look(0, a("B2")).edges[2], e);
    assert_eq!(b.look(0, a("C3")).edges[0], Edge::default());
    b.borders(0, area("D2:D3"), false, None).unwrap();
    assert_eq!(b.look(0, a("C3")).edges[1], Edge::default());
    // Copied over many cells, the pattern repeats.
    let t = b.copy(0, area("A1:A2"), false).unwrap();
    assert_eq!(t, "1,500 DA\n27/12/2026\n");
    b.paste(0, area("G1:H6"), &t, false).unwrap();
    assert_eq!(
        (get(&b, "H5"), get(&b, "G6")),
        ("1,500 DA".into(), "27/12/2026".into())
    );
    b.paste(0, area("K1"), "a\t2\n\"b\"\"c\"\t=1+1\n", false)
        .unwrap();
    assert_eq!((get(&b, "K2"), get(&b, "L2")), ("b\"c".into(), "2".into()));
}

#[test]
fn what_nothing_uses_is_forgotten() {
    let mut b = new();
    for i in 0..60_000u32 {
        b.enter(0, at(i % 50, 0), &format!("a text of its own, number {i}"))
            .unwrap();
        b.enter(0, at(i % 50, 1), &format!("=A1&{i}&\"{i}\""))
            .unwrap();
    }
    assert!(b.texts.count() < 40_000, "{}", b.texts.count());
    assert!(b.formulas.count() < 40_000, "{}", b.formulas.count());
    assert_eq!(get(&b, "B50"), "a text of its own, number 599505999959999");
    b.undo();
    assert_eq!(get(&b, "B50"), "a text of its own, number 599505994959949");
}

#[test]
fn one_change_is_taken_back_as_one() {
    let mut b = new();
    put(&mut b, "A1", "1");
    b.enter_all(0, &[(a("A2"), "2".into()), (a("B2"), "=A1+A2".into())])
        .unwrap();
    b.widen(0, &[(1, 150)]);
    assert_eq!(
        (get(&b, "B2"), b.sheets[0].cols.size(1, 96)),
        ("3".into(), 150)
    );
    assert!(!b.sheets[0].cols.get(1).chosen, "nobody chose it");
    // The cells are shown, not the column.
    assert_eq!(b.undo(), Some((b.sheets[0].id, area("A2:B2"))));
    assert_eq!(
        (get(&b, "B2"), b.sheets[0].cols.size(1, 96)),
        ("".into(), 96)
    );
    assert_eq!(get(&b, "A1"), "1");
    assert_eq!(b.redo(), Some((b.sheets[0].id, area("A2:B2"))));
    assert_eq!(
        (get(&b, "B2"), b.sheets[0].cols.size(1, 96)),
        ("3".into(), 150)
    );
    // If one of several cannot be, none is.
    assert!(
        b.enter_all(0, &[(a("C1"), "5".into()), (a("C2"), "=(".into())])
            .is_err()
    );
    assert_eq!(get(&b, "C1"), "");
    // A text of two lines gets the room for them.
    put(&mut b, "D1", "one\ntwo");
    assert!(b.look(0, a("D1")).wrap && !b.look(0, a("A1")).wrap);
}
