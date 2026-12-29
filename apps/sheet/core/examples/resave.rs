// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Read a file and write it again, as it is or with rows put in and taken
//! out: `resave IN OUT [change…]`, a change being `+rows:3:2` (two rows at
//! the third), `-cols:1:1`… of the first sheet. For `scripts/sheet-foreign.py`.

use sheet_core::dates::Tongue;
use sheet_core::xlsx;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let d = std::fs::read(&args[0]).unwrap();
    let mut b = match xlsx::read(&d, Tongue::English, 46_383.0) {
        Ok(b) => b,
        Err(e) => {
            println!("{e:?}");
            std::process::exit(1);
        }
    };
    for f in b.not_shown() {
        println!("sheet {:?}: {} {:?}", b.place(f.sheet), f.count, f.what);
    }
    for c in &args[2..] {
        let mut w = c[1..].split(':');
        let down = w.next() == Some("rows");
        let mut n = || w.next().unwrap().parse::<u32>().unwrap();
        let (i, n) = (n() - 1, n());
        if c.starts_with('+') {
            b.insert_lines(0, down, i, n).unwrap();
        } else {
            b.delete_lines(0, down, i, n).unwrap();
        }
    }
    std::fs::write(&args[1], xlsx::write(&b)).unwrap();
}
