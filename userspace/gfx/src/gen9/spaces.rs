// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The addresses one program sees while its job runs: only its own pages.
//! Every other one leads to a blank page of its own, so none can fault and
//! none reaches another's. How such tables are built and chosen, and the
//! test at every start that says whether they count, is `private.rs`.
use super::{
    super::{Done, Io},
    OWN, PAGE, tables,
};

/// How the test at the start found that tables count.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Route {
    pub how: tables::Route,
    /// Only with a place for the engine's state.
    pub context: bool,
}

// The pages of a space.
const DIRECTORY: usize = 0;
/// All of their entries lead to the blank page.
const NO_DIRECTORY: usize = 1;
const NO_TABLE: usize = 2;
const BLANK: usize = 3;
/// In place of the shared fence, should the card write it here after all.
const FENCES: usize = 4;
/// The tables of the addresses from `OWN` on, 2 MiB each.
const TABLE: usize = 5;
const ENTRIES: usize = 512;
/// A program's things begin at such steps, which take two tables.
pub const EACH_TABLE: u32 = 2 * ENTRIES as u32 * PAGE;

/// Pages of a space for so many steps.
pub const fn fixed_pages(steps: usize) -> usize {
    TABLE + 2 * steps
}

#[derive(Clone, Copy)]
pub struct Space {
    pub(super) route: Route,
    /// Its pages: the CPU's number of the first, and its card address.
    first: usize,
    card: u32,
    tables: usize,
}

impl Space {
    /// `card`: address of its `fixed_pages`. Nothing is reached yet.
    pub fn new(io: &mut impl Io, _: u32, first: usize, card: u32, steps: usize) -> Done<Self> {
        let s = Self {
            route: Route {
                how: tables::Route::Ring,
                context: false,
            },
            first,
            card,
            tables: 2 * steps,
        };
        const SLOT: usize = (OWN / EACH_TABLE) as usize * 2 % ENTRIES;
        assert!(OWN.is_multiple_of(EACH_TABLE) && SLOT + s.tables <= ENTRIES);
        let own = |n: usize| (SLOT..SLOT + s.tables).contains(&n);
        for n in 0..ENTRIES {
            let table = if own(n) { TABLE + n - SLOT } else { NO_TABLE };
            s.put(io, DIRECTORY, n, s.page(table));
            s.put(io, NO_DIRECTORY, n, s.page(NO_TABLE));
            s.put(io, NO_TABLE, n, s.page(BLANK));
            for t in 0..s.tables {
                s.put(io, TABLE + t, n, s.page(BLANK));
            }
        }
        for w in 0..1024 {
            io.store(first + BLANK, w, 0);
            io.store(first + FENCES, w, 0);
        }
        s.put(io, TABLE, super::FENCE, s.page(FENCES));
        for p in 0..TABLE + s.tables {
            io.publish(first + p, 1024);
        }
        let there = |page: usize, n: usize| io.load(first + page, n * 2);
        let entry = |to: usize| s.page(to) | tables::PRESENT as u32;
        if there(TABLE, super::FENCE) != entry(FENCES)
            || there(DIRECTORY, SLOT) != entry(TABLE)
            || there(TABLE + s.tables - 1, ENTRIES - 1) != entry(BLANK)
        {
            return Err("a program's tables cannot be written");
        }
        Ok(s)
    }

    fn page(&self, p: usize) -> u32 {
        self.card + p as u32 * PAGE
    }

    /// Entry `n` of one of its pages. All memory is below 4 GiB.
    fn put(&self, io: &mut impl Io, page: usize, n: usize, to: u32) {
        io.store(self.first + page, n * 2, to | tables::PRESENT as u32);
        io.store(self.first + page, n * 2 + 1, 0);
    }

    /// Let `at` and the pages after it lead to as many from `card` on. Only
    /// for addresses the space has tables for, between jobs.
    pub fn map(&self, io: &mut impl Io, at: u32, card: u32, pages: u32) {
        self.lead(io, at, pages, |n| card + n * PAGE);
    }
    /// Let `at` and the pages after it lead to nothing again.
    pub fn blank(&self, io: &mut impl Io, at: u32, pages: u32) {
        self.lead(io, at, pages, |_| self.page(BLANK));
    }
    fn lead(&self, io: &mut impl Io, at: u32, pages: u32, to: impl Fn(u32) -> u32) {
        let from = ((at - OWN) / PAGE) as usize;
        // The first page of all is the fence's.
        assert!(from > super::FENCE && from + pages as usize <= self.tables * ENTRIES);
        for n in 0..pages as usize {
            let (table, i) = ((from + n) / ENTRIES, (from + n) % ENTRIES);
            self.put(io, TABLE + table, i, to(n as u32));
            if i + 1 == ENTRIES || n + 1 == pages as usize {
                io.publish(self.first + TABLE + table, 1024);
            }
        }
    }

    pub fn with(self, route: Route) -> Self {
        Self { route, ..self }
    }

    /// The end: its directory leads to blank pages only.
    pub fn close(&self, io: &mut impl Io, _: u32) {
        (0..ENTRIES).for_each(|n| self.put(io, DIRECTORY, n, self.page(NO_TABLE)));
        io.publish(self.first + DIRECTORY, 1024);
    }

    pub(super) fn directories(&self) -> [u64; 4] {
        [DIRECTORY, NO_DIRECTORY, NO_DIRECTORY, NO_DIRECTORY].map(|p| self.page(p).into())
    }
    /// The page where the fence comes out if not in the shared one.
    pub(super) fn fences(&self) -> usize {
        self.first + FENCES
    }
}
