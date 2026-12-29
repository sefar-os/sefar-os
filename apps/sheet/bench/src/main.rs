// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! How long 100,000 filled cells take, with the memory allocator the app
//! really has (`libsefar`'s heap), on the developer's machine.

use sheet_core::book::Book;
use sheet_core::dates::Tongue;
use sheet_core::edit::lines;
use sheet_core::refs::{Area, at};
use std::time::Instant;

extern crate self as libsefar;

/// What `heap.rs` asks of the system.
#[allow(clippy::result_unit_err)]
pub fn mmap_anon(size: usize) -> Result<*mut u8, ()> {
    use std::alloc::{GlobalAlloc, Layout, System};
    let l = Layout::from_size_align(size, 4096).map_err(|_| ())?;
    // SAFETY: the size is not zero.
    let p = unsafe { System.alloc_zeroed(l) };
    if p.is_null() { Err(()) } else { Ok(p) }
}

#[path = "../../../../userspace/libsefar/src/heap.rs"]
mod heap;

fn time<T>(what: &str, most: f64, f: impl FnOnce() -> T) -> T {
    let t = Instant::now();
    let r = f();
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    let over = if ms > most { "  TOO LONG" } else { "" };
    println!("{ms:9.1} ms (at most {most:5})  {what}{over}");
    r
}

fn main() {
    let mut b = Book::new("Sheet1", Tongue::English);
    // 20,000 rows: a text, two numbers, two formulas.
    let mut text = String::new();
    for r in 1..=20_000 {
        text += &format!(
            "بند {}\t{}\t{}\t=B{r}*C{r}\t=D{r}+{}\n",
            r % 700,
            r % 97,
            r * 3,
            if r > 1 {
                format!("E{}", r - 1)
            } else {
                "0".into()
            }
        );
    }
    time(
        "paste 100,000 cells, 40,000 of them formulas",
        2000.0,
        || {
            b.paste(0, Area::one(at(0, 0)), &text, false).unwrap();
        },
    );
    assert_eq!(b.sheets[0].count(), 100_000);
    let last = b.seen(0, at(19_999, 4)).unwrap().text;
    time("work everything out again", 300.0, || b.work_all());
    assert_eq!(b.seen(0, at(19_999, 4)).unwrap().text, last);
    time("change the first cell of a chain of 20,000", 300.0, || {
        b.enter(0, at(0, 1), "5").unwrap()
    });
    time("change a cell nothing needs", 50.0, || {
        b.enter(0, at(0, 7), "5").unwrap()
    });
    time("a sum of a whole column", 50.0, || {
        b.enter(0, at(0, 8), "=SUM(E:E)").unwrap()
    });
    time("COUNTIF over a column of texts", 50.0, || {
        b.enter(0, at(0, 9), "=COUNTIF(A:A;\"بند 12\")").unwrap()
    });
    time("put a row in at the top", 1000.0, || {
        b.insert_lines(0, true, 0, 1).unwrap()
    });
    time("take it out", 1000.0, || b.delete_lines(0, true, 0, 1));
    time("clear half", 100.0, || {
        b.clear(0, Area::new(at(0, 0), at(9_999, 4)), false)
    });
    time("bring it back", 300.0, || b.undo().unwrap());
    time("bold for a whole column", 100.0, || {
        b.restyle(0, lines(false, 1, 1), |l| l.bold = true).unwrap()
    });
    let t = time("copy everything", 1000.0, || {
        b.copy(0, Area::new(at(0, 0), at(19_999, 4)), false)
            .unwrap()
    });
    time("put it beside", 1000.0, || {
        b.paste(0, Area::one(at(0, 20)), &t, false).unwrap()
    });
    time("draw 40 × 20 cells", 5.0, || {
        for p in Area::new(at(10_000, 0), at(10_039, 19)).cells() {
            std::hint::black_box((b.seen(0, p), b.look(0, p).bold));
        }
    });
}
