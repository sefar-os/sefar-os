// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Every function against answers from elsewhere: `known.txt` has what
//! LibreOffice made of `cases.txt` (`scripts/sheet-known.py`), and
//! `other.txt` the answers that are meant to differ, each with its reason.

use sheet_core::book::Book;
use sheet_core::dates::{self, Tongue};
use sheet_core::funcs;
use sheet_core::refs::{self, at};
use sheet_core::sheet::Value;
use std::collections::HashMap;

/// Type into a cell as files have it.
fn put(b: &mut Book, place: refs::At, typed: &str) {
    match typed.strip_prefix('=') {
        Some(_) => {
            b.enter(0, place, typed).unwrap();
            // Typed again as it is shown, it is the same.
            let (was, shown) = (b.sheets[0].get(place).formula, b.typed(0, place));
            b.enter(0, place, &shown).unwrap();
            assert_eq!(b.sheets[0].get(place).formula, was, "{typed} {shown}");
        }
        None => b.enter(0, place, typed).unwrap(),
    }
}

fn answer(b: &Book, a: refs::At) -> String {
    match b.sheets[0].value(a) {
        Value::Empty => "empty".into(),
        Value::Num(n) => format!("n {n:?}"),
        Value::Bool(v) => format!("b {}", u8::from(v)),
        Value::Text(t) => format!("t {}", b.texts.get(t)),
        Value::Error(e) => format!("e {}", e.text()),
    }
}

fn same(got: &str, want: &str) -> bool {
    // "A value is not one the function takes" has no kind of its own there.
    if got == want || want == "e Err:502" && got.starts_with("e ") {
        return true;
    }
    let number = |s: &str| -> Option<f64> {
        let (kind, v) = s.split_once(' ')?;
        match kind {
            "n" => v.parse().ok(),
            "d" => {
                let mut p = v
                    .split('T')
                    .next()?
                    .split('-')
                    .map(|p| p.parse::<i64>().unwrap());
                let (y, m, d) = (p.next()?, p.next()?, p.next()?);
                Some(dates::number(y, m as u32, d as u32) as f64)
            }
            "h" => {
                let p: Vec<f64> = v[2..v.len() - 1]
                    .split(['H', 'M'])
                    .map(|p| p.parse().unwrap())
                    .collect();
                Some((p[0] * 3600.0 + p[1] * 60.0 + p[2]) / 86_400.0)
            }
            _ => None,
        }
    };
    match (number(got), number(want)) {
        // What LibreOffice writes has 15 digits.
        (Some(a), Some(b)) => a == b || (a - b).abs() <= 1e-14 * a.abs().max(b.abs()),
        _ => false,
    }
}

#[test]
fn every_function_has_known_answers() {
    let mut b = Book::new("Data", Tongue::English);
    (b.local.point, b.local.group) = ('.', ',');
    let file = |n: &str| std::fs::read_to_string(format!("tests/{n}")).unwrap();
    for l in file("cases.txt").lines() {
        if let Some((place, typed)) = l.split_once('\t') {
            put(&mut b, refs::read(place).unwrap(), typed);
        }
    }
    let other: HashMap<String, String> = file("other.txt")
        .lines()
        .filter(|l| l.contains('\t'))
        .map(|l| {
            let mut p = l.split('\t');
            (p.next().unwrap().into(), p.next().unwrap().into())
        })
        .collect();
    let known = file("known.txt");
    let (mut wrong, mut used, mut seen) = (Vec::new(), 0, String::new());
    for (i, l) in known.lines().enumerate() {
        let (case, want) = l.split_once('\t').unwrap();
        let place = at(i as u32, 10);
        put(&mut b, place, case);
        let got = answer(&b, place);
        let want = other
            .get(case)
            .inspect(|_| used += 1)
            .map_or(want, |w| w.as_str());
        if !same(&got, want) {
            wrong.push(format!("{case}: {got}, not {want}"));
        }
        seen.push_str(case);
    }
    assert!(
        wrong.is_empty(),
        "{} wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    assert_eq!(used, other.len(), "every line of other.txt is of a case");
    // No function is left out, but those that go by chance or by the clock.
    for f in funcs::ALL {
        let free = matches!(f.en, "RAND" | "RANDBETWEEN" | "TODAY" | "NOW");
        assert!(free || seen.contains(&format!("{}(", f.en)), "{}", f.en);
    }
}
