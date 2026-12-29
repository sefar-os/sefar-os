// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! What the graphics card drew, what it did not, and why: the page
//! `sefar://gpu` shows it. Counted from the start of the process that draws.
use std::sync::{
    Mutex, MutexGuard,
    atomic::{AtomicU32, AtomicU64, Ordering},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Drawn by the processor in the card's place.
    Here,
    /// Not done by anybody: something is missing on the screen.
    Never,
    /// Work of the processor on pictures the card draws or looks at.
    Copy,
    /// Nothing was left out, but it cost time.
    Note,
}

/// So many reasons are kept apart; all others are one for each kind.
const MOST: usize = 48;
const LONGEST: usize = 120;
const OTHERS: &str = "other reasons";

struct Reason {
    kind: Kind,
    why: String,
    times: u64,
}
struct Reasons(Vec<Reason>);
impl Reasons {
    /// Which reason it is, from 1 on.
    fn count(&mut self, kind: Kind, why: &str) -> u32 {
        // One line each, whatever a driver says.
        let clean = |c: char| if c.is_control() { ' ' } else { c };
        let why: String = why.chars().take(LONGEST).map(clean).collect();
        let find = |why: &str| self.0.iter().position(|r| r.kind == kind && r.why == why);
        let known = find(&why).or_else(|| find(OTHERS));
        let at = known.unwrap_or_else(|| {
            let full = self.0.len() >= MOST;
            self.0.push(Reason {
                kind,
                why: if full { OTHERS.into() } else { why },
                times: 0,
            });
            self.0.len() - 1
        });
        self.0[at].times += 1;
        at as u32 + 1
    }

    /// A line for each: what, how often, why.
    #[cfg(any(sefar_front, test))]
    fn lines(&self) -> String {
        let line = |r: &Reason| {
            let kind = match r.kind {
                Kind::Here => "here",
                Kind::Never => "never",
                Kind::Copy => "copy",
                Kind::Note => "note",
            };
            format!("{kind} {} {}\n", r.times, r.why)
        };
        self.0.iter().map(line).collect()
    }
}

static ALL: Mutex<Reasons> = Mutex::new(Reasons(Vec::new()));
static DRAWN: AtomicU64 = AtomicU64::new(0);
static ORDERS: AtomicU64 = AtomicU64::new(0);

fn all() -> MutexGuard<'static, Reasons> {
    ALL.lock().unwrap_or_else(|e| e.into_inner())
}
pub fn count(kind: Kind, why: &str) -> u32 {
    all().count(kind, why)
}
/// The card finished an order, and in it so many draws.
pub fn order(draws: usize) {
    ORDERS.fetch_add(1, Ordering::Relaxed);
    DRAWN.fetch_add(draws as u64, Ordering::Relaxed);
}

/// Whether the card refused something, and for which reason: it is not asked
/// for the same again.
#[derive(Default)]
pub struct Refused(AtomicU32);
impl Refused {
    pub const fn new() -> Self {
        Self(AtomicU32::new(0))
    }
    pub fn set(&self, reason: u32) {
        self.0.store(reason, Ordering::Release);
    }
    /// Counts once more if it is.
    pub fn again(&self) -> bool {
        let Some(at) = self.0.load(Ordering::Acquire).checked_sub(1) else {
            return false;
        };
        if let Some(r) = all().0.get_mut(at as usize) {
            r.times += 1;
        }
        true
    }
}

/// All of it as text. `card` is how the card does.
#[cfg(any(sefar_front, test))]
pub fn report(card: &str) -> String {
    let [drawn, orders] = [&DRAWN, &ORDERS].map(|n| n.load(Ordering::Relaxed));
    let lines = all().lines();
    format!("card {card}\ndrawn {drawn}\norders {orders}\n{lines}")
}

#[test]
fn reasons_are_kept_apart_and_never_too_many() {
    let mut all = Reasons(Vec::new());
    let first = all.count(Kind::Note, "one\nline");
    assert_eq!(all.count(Kind::Note, "one\nline"), first);
    assert_ne!(all.count(Kind::Copy, "one\nline"), first);
    assert_eq!(all.lines(), "note 2 one line\ncopy 1 one line\n");
    for n in 0..200 {
        all.count(Kind::Here, &n.to_string());
        all.count(Kind::Never, &n.to_string());
    }
    // One more for each kind that did not find room.
    assert_eq!(all.0.len(), MOST + 2);
    // Those from before are still known, and nothing is lost.
    assert_eq!(all.count(Kind::Note, "one\nline"), first);
    assert_eq!(all.0.iter().map(|r| r.times).sum::<u64>(), 404);
    assert!(!Refused::new().again());
}
