// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Damaged and malicious files: each is refused or read, never a stop, never
//! much memory or time; and what was read is written so that it reads again.
//!
//! `TIMES=1000000 cargo test --release --test spoiled` goes further.

use sheet_core::dates::Tongue;
use sheet_core::refs::{Area, at};
use sheet_core::xlsx;
use sheet_core::zip::Pack;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::time::Instant;

mod known_file;

/// Counts what a thread has taken.
struct Count;
thread_local! {
    static NOW: Cell<isize> = const { Cell::new(0) };
    static MOST: Cell<isize> = const { Cell::new(0) };
}
fn count(n: isize) {
    let _ = NOW.try_with(|now| {
        now.set(now.get() + n);
        let _ = MOST.try_with(|m| m.set(m.get().max(now.get())));
    });
}
// SAFETY: the system's own, only counted.
unsafe impl GlobalAlloc for Count {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        count(l.size() as isize);
        // SAFETY: as asked.
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        count(-(l.size() as isize));
        // SAFETY: as asked.
        unsafe { System.dealloc(p, l) }
    }
}
#[global_allocator]
static ALL: Count = Count;

struct Dice(u64);
impl Dice {
    fn roll(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as usize % n.max(1)
    }
}

const WORDS: [&str; 44] = [
    "-1",
    "0",
    "1",
    "4294967295",
    "4294967296",
    "99999999999999999999",
    "1e999",
    "-1e308",
    "NaN",
    "1048576",
    "1048577",
    "16384",
    "16385",
    "65535",
    "65536",
    "A1",
    "XFD1048576",
    "A1:XFD1048576",
    "XFE1",
    "A0",
    "B2:A1",
    "$A:$C",
    "1:1048576",
    "#REF!",
    "\"",
    "<",
    ">",
    "/>",
    "</",
    "&lt;",
    "&#0;",
    "&#xD800;",
    "&",
    "<!--",
    "<![CDATA[",
    "=",
    "(",
    ")",
    "{",
    "Table1[",
    "[#This Row]",
    "'",
    "نص",
    "\u{0}",
];

/// One change of a kind files get by damage or on purpose.
fn spoil(s: &mut Vec<u8>, d: &mut Dice) {
    let i = d.roll(s.len() + 1);
    let n = 1 << d.roll(9);
    let to = (i + d.roll(n) + 1).min(s.len());
    match d.roll(8) {
        0 if i < s.len() => s[i] = d.roll(256) as u8,
        1 if i < to => drop(s.drain(i..to)),
        2 if i < to => {
            let part = s[i..to].to_vec();
            let at = d.roll(s.len());
            for _ in 0..=d.roll(3) {
                s.splice(at..at, part.iter().copied());
            }
        }
        3 | 4 => {
            // Another number in a number's place.
            let digit = |c: &u8| c.is_ascii_digit();
            if let Some(a) = s[i..].iter().position(digit).map(|a| a + i) {
                let b = s[a..]
                    .iter()
                    .position(|c| !digit(c))
                    .map_or(s.len(), |b| b + a);
                s.splice(a..b, WORDS[d.roll(16)].bytes());
            }
        }
        5 => {
            let w = WORDS[d.roll(WORDS.len())];
            s.splice(i..i, w.bytes());
        }
        6 => {
            // Another text between quotes.
            if let Some(a) = s[i..].iter().position(|c| *c == b'"').map(|a| a + i + 1) {
                let b = s[a..]
                    .iter()
                    .position(|c| *c == b'"')
                    .map_or(s.len(), |b| b + a);
                s.splice(a..b, WORDS[d.roll(WORDS.len())].bytes());
            }
        }
        _ => {
            // An element once more, or a part of it.
            if let Some(a) = s[i..].iter().position(|c| *c == b'<').map(|a| a + i)
                && let Some(b) = s[a + 1..]
                    .iter()
                    .position(|c| *c == b'<')
                    .map(|b| b + a + 1)
            {
                let part = s[a..b].to_vec();
                s.splice(a..a, part);
            }
        }
    }
}

/// A change after which it is still XML, so that it is read further.
fn twist(s: &mut Vec<u8>, d: &mut Dice) {
    let i = d.roll(s.len() + 1);
    let find =
        |s: &[u8], from: usize, c: u8| s[from..].iter().position(|x| *x == c).map(|a| a + from);
    let word = |d: &mut Dice| {
        let mut w = String::new();
        sheet_core::xml::put(&mut w, WORDS[d.roll(WORDS.len())]);
        w
    };
    match d.roll(6) {
        0 | 1 => {
            // A value of an element, or a number in one.
            let Some(a) = find(s, i, b'=').filter(|a| s.get(a + 1) == Some(&b'"')) else {
                return;
            };
            let Some(b) = find(s, a + 2, b'"') else {
                return;
            };
            s.splice(a + 2..b, word(d).bytes());
        }
        2 => {
            // The text of an element.
            let Some(a) = find(s, i, b'>') else { return };
            let Some(b) = find(s, a, b'<') else { return };
            if b > a + 1 {
                s.splice(a + 1..b, word(d).bytes());
            }
        }
        3 | 4 => {
            // An element with nothing in it: gone, again, or elsewhere.
            let Some(a) = find(s, i, b'<') else { return };
            let Some(b) = find(s, a, b'>').filter(|b| s[b - 1] == b'/') else {
                return;
            };
            let part = s[a..=b].to_vec();
            if d.roll(3) > 0 {
                s.drain(a..=b);
            }
            let to = d.roll(s.len());
            if d.roll(3) > 0
                && let Some(to) = find(s, to, b'<')
                && to > 60
            {
                for _ in 0..=d.roll(3) {
                    s.splice(to..to, part.iter().copied());
                }
            }
        }
        _ => {
            // Two neighbours of one name change places, or one goes.
            let Some(a) = find(s, i, b'<').filter(|a| *a > 60) else {
                return;
            };
            let name = s[a + 1..]
                .iter()
                .take_while(|c| c.is_ascii_alphabetic())
                .count();
            let end = [b"</".as_slice(), &s[a + 1..a + 1 + name], b">"].concat();
            if name > 0
                && let Some(b) = s[a..].windows(end.len()).position(|w| w == end)
            {
                let part: Vec<u8> = s.drain(a..a + b + end.len()).collect();
                if d.roll(2) == 0
                    && let Some(b) = s[a..].windows(end.len()).position(|w| w == end)
                {
                    let at = a + b + end.len();
                    s.splice(at..at, part);
                }
            }
        }
    }
}

/// How far it got: 0 refused, 1 read, 2 read and changed.
fn one(parts: &[(&'static str, String)], seed: u64) -> u32 {
    let mut d = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut all: Vec<(&str, Vec<u8>)> = parts
        .iter()
        .map(|(n, s)| (*n, s.as_bytes().to_vec()))
        .collect();
    // Of eight files one is damaged as a whole, two in their parts, and five
    // say what no program says.
    let how = d.roll(8);
    let in_whole = how == 0;
    if !in_whole {
        for _ in 0..=d.roll(4) {
            // Oftener in what is read most.
            let n = all.len();
            let i = match d.roll(3) {
                0 => d.roll(n),
                1 => all
                    .iter()
                    .position(|p| p.0.ends_with("sheet1.xml"))
                    .unwrap(),
                _ => {
                    let few = [
                        "xl/workbook.xml",
                        "xl/styles.xml",
                        "xl/tables/table1.xml",
                        "xl/sharedStrings.xml",
                    ];
                    let k = few[d.roll(4)];
                    all.iter().position(|p| p.0 == k).unwrap()
                }
            };
            if how < 3 {
                spoil(&mut all[i].1, &mut d);
            } else {
                twist(&mut all[i].1, &mut d);
            }
        }
    }
    let mut p = Pack::default();
    for (n, s) in &all {
        p.add(n, s);
    }
    let mut file = p.finish();
    if in_whole {
        spoil(&mut file, &mut d);
    }
    let Ok(mut b) = xlsx::read(&file, Tongue::Arabic, 46_000.0) else {
        return 0;
    };
    let was = b.sheets.len();
    let again = |b: &sheet_core::book::Book| {
        let d = xlsx::write(b);
        match xlsx::read(&d, Tongue::Arabic, 46_000.0) {
            Ok(b) => b,
            Err(e) => {
                let to = std::env::temp_dir().join(format!("spoiled-{seed}.xlsx"));
                std::fs::write(&to, &d).unwrap();
                panic!("written, it reads no more: {e:?}, {}", to.display());
            }
        }
    };
    let c = again(&b);
    if c.sheets.len() != was {
        let to = std::env::temp_dir().join(format!("spoiled-{seed}.xlsx"));
        std::fs::write(&to, xlsx::write(&b)).unwrap();
        panic!("{was} sheets are {}: {}", c.sheets.len(), to.display());
    }
    // Things a person does next.
    let mut done = 1;
    for _ in 0..3 {
        let s = d.roll(b.sheets.len());
        let p = at(d.roll(10) as u32, d.roll(10) as u32);
        let a = Area::new(p, at(p.row + d.roll(4) as u32, p.col + d.roll(3) as u32));
        let down = d.roll(2) == 0;
        let r = match d.roll(9) {
            0 | 1 => b.insert_lines(s, down, p.row, 1 + d.roll(3) as u32),
            2 | 3 => b.delete_lines(s, down, p.row, 1 + d.roll(3) as u32),
            4 => b.merge(s, a).map(|_| ()),
            5 => b.enter(s, p, "=A1+1"),
            6 => {
                let name = b.new_name("S");
                b.copy_sheet(s, &name)
            }
            7 => b.remove_sheet(s),
            _ => b.clear(s, a, true),
        };
        done |= if r.is_ok() { 2 } else { 0 };
    }
    let was = b.sheets.len();
    assert_eq!(again(&b).sheets.len(), was);
    while b.undo().is_some() {}
    again(&b);
    done
}

#[test]
fn a_spoiled_file_stops_nothing() {
    let number = |n: &str, or: u64| std::env::var(n).map_or(or, |s| s.parse().unwrap());
    let (from, times) = (number("FROM", 1), number("TIMES", 12_000));
    let parts = known_file::parts();
    let all: Vec<_> = std::thread::scope(|s| {
        let all: Vec<_> = (0..4)
            .map(|t| {
                let parts = &parts;
                s.spawn(move || {
                    let (mut got, mut most, mut long) = ([0u32; 4], (0, 0), (0, 0));
                    for seed in (from..from + times).filter(|n| n % 4 == t) {
                        let was = NOW.get();
                        MOST.set(was);
                        let start = Instant::now();
                        let r = std::panic::catch_unwind(|| one(parts, seed));
                        let Ok(r) = r else {
                            panic!("seed {seed}");
                        };
                        got[r as usize] += 1;
                        most = most.max((MOST.get() - was, seed));
                        long = long.max((start.elapsed().as_millis() as isize, seed));
                    }
                    (got, most, long)
                })
            })
            .collect();
        all.into_iter().map(|t| t.join().unwrap()).collect()
    });
    let sum = |i: usize| all.iter().map(|a| a.0[i]).sum::<u32>();
    let most = all.iter().map(|a| a.1).max().unwrap();
    let long = all.iter().map(|a| a.2).max().unwrap();
    println!(
        "refused {}, read {}, changed {}; the most memory {} KiB (seed {}), the longest {} ms (seed {})",
        sum(0),
        sum(1),
        sum(3),
        most.0 >> 10,
        most.1,
        long.0,
        long.1
    );
    assert!(sum(3) > times as u32 / 4, "most are still read");
    assert!(most.0 < 64 << 20, "too much memory");
}
