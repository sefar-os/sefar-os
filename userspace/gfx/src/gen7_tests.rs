// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! A model of the card, for tests on any computer: it carries out the
//! commands it is sent, through the address table, on memory the "CPU"
//! sees only after a flush. It checks what the driver does, not whether
//! the real card agrees with the model.
use super::*;
use std::{
    cell::Cell,
    hash::{BuildHasherDefault, Hasher},
};

/// The numbers here are addresses and nobody chooses them to do harm: a
/// quick way to find their place is most of what these tests need.
#[derive(Default)]
pub struct Quick(u64);
impl Hasher for Quick {
    fn write(&mut self, bytes: &[u8]) {
        bytes.iter().for_each(|b| self.write_u64((*b).into()));
    }
    fn write_u32(&mut self, v: u32) {
        self.write_u64(v.into());
    }
    fn write_usize(&mut self, v: usize) {
        self.write_u64(v as u64);
    }
    fn write_u64(&mut self, v: u64) {
        let mixed = (self.0.rotate_left(5) ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        self.0 = mixed ^ mixed >> 32;
    }
    fn finish(&self) -> u64 {
        self.0
    }
}
pub type HashMap<K, V> = std::collections::HashMap<K, V, BuildHasherDefault<Quick>>;

/// Words in the CPU's caches: by bank and page, whether they were written.
#[derive(Default)]
pub struct Lines(HashMap<(usize, usize), Box<Page>>);
pub type Page = [Option<(u32, bool)>; 1024];
impl Lines {
    pub fn page(&mut self, bank: usize, word: usize) -> &mut Page {
        let page = self.0.entry((bank, word / 1024));
        page.or_insert_with(|| Box::new([None; 1024]))
    }
    fn get(&self, (bank, word): (usize, usize)) -> Option<(u32, bool)> {
        self.0.get(&(bank, word / 1024))?[word % 1024]
    }
    pub fn insert(&mut self, (bank, word): (usize, usize), v: (u32, bool)) {
        self.page(bank, word)[word % 1024] = Some(v);
    }
    /// What is there already stays.
    pub fn or_insert(&mut self, (bank, word): (usize, usize), v: (u32, bool)) {
        self.page(bank, word)[word % 1024].get_or_insert(v);
    }
    /// Some words after another leave the caches: those that were written.
    pub fn remove(&mut self, bank: usize, words: core::ops::Range<usize>) -> Vec<(usize, u32)> {
        let mut out = Vec::new();
        let mut at = words.start;
        while at < words.end {
            let end = ((at / 1024 + 1) * 1024).min(words.end);
            if let Some(page) = self.0.get_mut(&(bank, at / 1024)) {
                for word in at..end {
                    if let Some((v, true)) = page[word % 1024].take() {
                        out.push((word, v));
                    }
                }
            }
            at = end;
        }
        out
    }
}

const KEPT: (u64, u64) = (0xdb80_0000, 0xdfa0_0000);
const OURS: u64 = 0x10_0000;
/// Pages of the 3D tests.
const PICTURES: u64 = 0x30_0000;
/// For programs that draw: tables, work, depths, and the memory of each.
const SPACES_AT: u64 = 0x2000_0000;
const WORK_AT: u64 = 0x2100_0000;
const DEPTHS_AT: u64 = 0x2200_0000;
const OWNED: u64 = 0x3000_0000;
const BANKS: [u64; 3] = [0x100_0000, 0x500_0000, 0x900_0000];

#[derive(Default)]
pub struct Card {
    pub regs: HashMap<u32, u32>,
    /// How fast the card was at each draw with triangles, in 50 MHz.
    pub speeds: Vec<u32>,
    /// Memory as the card sees it and as the CPU left it in its caches.
    memory: HashMap<u64, [u32; 1024]>,
    cached: HashMap<(usize, usize), u32>,
    pub time: Cell<u64>,
    /// Card address ranges the kernel gave.
    given: Vec<(u64, u64)>,
    stopped: usize,
    jobs: usize,
    flushed: Vec<(usize, Rect)>,
    hang: Option<u32>,
    /// An engine busy with something endless: it stops for nothing but a
    /// restart.
    busy: Option<u32>,
    /// Where the pointer goes during the next jobs.
    moves: Vec<(u32, u32)>,
    restarts: Vec<u32>,
    /// Only a restart of all engines helps.
    stubborn: bool,
    /// The build that leaves an engine that hangs alone, and how often the
    /// driver wrote to the card's registers.
    hands_off: bool,
    writes: usize,
    /// Words of the banks in the CPU's caches, and whether they were
    /// written there. Only what goes through `poke` and `peek`.
    lines: std::cell::RefCell<Lines>,
    /// The last answer of `lies_in`: for which memory, among how many
    /// pieces, and its end.
    end_of: Cell<(u64, usize, u64)>,
    /// The shared cache is one: the card sees the CPU's words through it.
    shares: bool,
    pub wrong_pixel: Option<u32>,
    /// The same, for draws with a private table.
    wrong_inside: Option<u32>,
    stuck: Vec<u32>,
    /// What earlier draws set and none has set since.
    left: HashMap<u32, Vec<u32>>,
    /// The directory each engine has loaded, and the one it works with now
    /// (none: the shared table).
    loaded: HashMap<u32, u32>,
    view: Option<u32>,
    /// The card takes the directory from a list, from the CPU.
    takes: [bool; 2],
    /// What was loaded is lost when the ring starts.
    forgets: bool,
    /// After so many private jobs, those only hang.
    patience: Option<u32>,
    /// The private tables do nothing: everything stays shared.
    ignores: bool,
    faults: usize,
    /// Where the memory of programs is, for the banks after the desktop's.
    owned: [u64; apps::MOST],
    /// Private addresses the engines looked up since they last forgot them;
    /// a card that never forgets.
    looked_up: std::cell::RefCell<HashMap<(u32, u32), u32>>,
    remembers: bool,
    /// Of the flushes of programs' banks this one is left out, and from
    /// there on every so many.
    skips: Option<(usize, usize)>,
    skipped: usize,
    /// Which of the two ways puts the near side at depth 0.
    pub near_way: u32,
    /// Texels the sampler has kept, by card address, until it is told to
    /// forget them; a card that does not.
    pub texels: HashMap<u32, u32>,
    pub keeps_texels: bool,
    /// A sampler that mixes nothing.
    pub blunt: bool,
    /// Something else it does wrong.
    pub fault: Option<Fault>,
    /// What the manual leaves open: bit 6 of what lies in tiles is changed
    /// by bit 9, and lines of stencils are told as they are, not twice.
    pub turned: bool,
    pub half: bool,
    /// And in which order the depths of four samples lie.
    pub order: u8,
    /// What it says of where a pixel is, is off by up to this.
    pub vague: f32,
    /// How far off its functions are, in what the manual allows.
    pub rough: f32,
    /// Turned round places, in 1/256 of a texel.
    pub fine: Option<f64>,
    /// The render engine was woken since it may not sleep; one that never
    /// says it is awake.
    woken: bool,
    dozes: bool,
    /// How often the card's power control could have waited for ever: an
    /// engine told to forget its addresses that may fall asleep, or one
    /// that is off with something left to do (IVB volume 1 part 3, INSTPM;
    /// RING_BUFFER_CTL). The blitter has no way to stay awake: there it
    /// counts what else is done meanwhile.
    sleeps: std::cell::Cell<usize>,
    half_set: bool,
    /// What it was told of failures.
    told: std::cell::RefCell<Vec<Told>>,
    failures: std::cell::RefCell<Vec<(&'static str, &'static str)>>,
    found: std::cell::RefCell<Vec<(Found, u32)>>,
    /// Settings written.
    set: usize,
    /// The engines were allowed to sleep while one was busy.
    dropped: usize,
    /// Registers read since the last failure and before the restart.
    looked: std::cell::RefCell<Option<Vec<u32>>>,
    /// Every list with triangles, while somebody wants them.
    lists: Option<Vec<Vec<Vec<u32>>>>,
    /// Words fetched for vertices and where, if somebody wants to know.
    pub fetched: Option<Vec<(u32, u32)>>,
    /// So much longer each of those takes.
    pace: u64,
    /// Everything the driver told the card, in order, as one number.
    sent: Cell<u64>,
    /// Another model's tables, told as this card's, from `TABLES` on, and
    /// its memory: then only what is drawn is this one's (gen9/program_tests.rs).
    pub tables: HashMap<u32, u32>,
    pub outer: Option<Outer>,
    /// How far apart it tells the sides of its cubes.
    pub sides: HashMap<u32, u32>,
}

pub const TABLES: u32 = 0x7000_0000;
pub struct Outer {
    pub read: Box<dyn FnMut(u32) -> u32>,
    pub put: Box<dyn FnMut(u32, u32)>,
}

#[derive(Debug)]
struct Told {
    step: Step,
    line: String,
    /// Restarts until then.
    restarts: usize,
}

/// What Intel's manual asks of a list with triangles (volume 2 part 1; the
/// numbers are its sections).
fn follows_the_rules(list: &[Vec<u32>]) {
    const STALL: u32 = 1 << 20;
    const DEPTH: u32 = 1 << 13;
    let op = |c: &[u32]| c[0] >> 16;
    let pipe = |c: &[u32]| op(c) == 0x7a00;
    let vertex = |c: &[u32]| [0x7810, 0x7815, 0x7826, 0x782b, 0x7830].contains(&op(c));
    let pixel = |c: &[u32]| {
        let these = [
            0x7820, 0x7823, 0x7817, 0x782a, 0x782f, 0x780e, 0x7824, 0x7825,
        ];
        these.contains(&op(c))
    };
    let not_pipelined = |c: &[u32]| matches!(op(c) >> 8, 0x61 | 0x79);
    let triangles = list.iter().position(|c| op(c) == 0x7b00).unwrap();
    assert!(list[triangles + 1..].iter().all(|c| op(c) != 0x7b00));
    let (before, alloc) = (
        &list[..triangles],
        list.iter().position(|c| op(c) == 0x7916).unwrap(),
    );
    // 11.2.4: a stall after room was made for constants, and the constants
    // once more, once (11.2.3).
    assert!(pipe(&list[alloc + 1]) && list[alloc + 1][1] & STALL != 0);
    let constants: Vec<_> = (0..triangles).filter(|&n| op(&list[n]) == 0x7817).collect();
    assert!(constants.len() == 1 && constants[0] > alloc);
    // 3.2.1: a write and a stall of the depth test right before all that
    // the vertex stage is told, with nothing of another kind in between.
    let first = before.iter().position(|c| vertex(c)).unwrap();
    let c = &before[first - 1];
    assert!(pipe(c) && c[1] & DEPTH != 0 && c[1] >> 14 & 3 == 1);
    let end = before.iter().rposition(|c| vertex(c)).unwrap();
    let between = |c: &Vec<u32>| vertex(c) || (0x7831..=0x7833).contains(&op(c));
    assert!(before[first..=end].iter().all(between));
    // Its program is on: its constants were taken away, after the room for
    // them, and never more threads than this card has.
    let on = before.iter().find(|c| op(c) == 0x7810).unwrap();
    if on[5] & 1 != 0 {
        let at = |o: u32| before.iter().position(|c| op(c) == o).unwrap();
        assert!(at(0x7912) < alloc && at(0x7815) > alloc);
        assert!(on[5] >> 25 < 128 && on[5] & !(127 << 25) == 1);
        assert!(before.iter().any(|c| op(c) == 0x7826 && c[1] % 32 == 0));
    }
    // 1.7: so many places for corners, of a multiple of eight, all of them
    // after the constants, and no other stage's among them.
    let rooms: Vec<u32> = (0x7830..=0x7833)
        .map(|o| before.iter().find(|c| op(c) == o).unwrap()[1])
        .collect();
    let places = rooms[0] & 0xffff;
    assert!((32..=704).contains(&places) && places % 8 == 0);
    let bytes = places * ((rooms[0] >> 16 & 0x1ff) + 1) * 64;
    let end = (rooms[0] >> 25) * 8192 + bytes;
    assert!(rooms[0] >> 25 != 0 && end <= 128 << 10);
    let free = |r: &u32| r & 0xffff == 0 || (r >> 25) * 8192 >= end;
    assert!(rooms[1..].iter().all(free));
    // 11.2: another after all of the pixel stage.
    let last = before.iter().rposition(|c| pixel(c)).unwrap();
    assert!(before[last..].iter().any(|c| pipe(c) && c[1] & DEPTH != 0));
    // 1.10.4.1 and 1.10.4.2.
    let mut changed = false;
    // 11.4.2: another number of samples only after a stall that wrote the
    // depths out; and a list ends as it began, with one.
    let samples = |c: &Vec<u32>| (op(c) == 0x790d).then(|| c[1]);
    let mut now = 0;
    for two in list.windows(2) {
        if let Some(next) = samples(&two[1]) {
            let out = pipe(&two[0]) && two[0][1] & STALL != 0 && two[0][1] & 1 != 0;
            assert!(next == now || out, "the number of samples");
            now = next;
        }
    }
    let mask = list.iter().rfind(|c| op(c) == 0x7818).unwrap();
    assert_eq!((now, mask[1]), (0, 1), "samples are left on");
    for c in list {
        changed = (changed || not_pipelined(c)) && op(c) != 0x7b00;
        if pipe(c) {
            assert!(!changed || c[1] & STALL != 0, "a pipelined one here");
            assert!(c[1] & DEPTH == 0 || c[1] & (1 << 12 | 1) == 0);
            let with = 1 << 12 | 1 | 1 << 1 | DEPTH | 3 << 14 | 1 << 8;
            assert!(c[1] & STALL == 0 || c[1] & with != 0);
        }
        // 11.2.2: 4 to 86 threads while the pixels are dealt out in squares
        // (GT_MODE, which no driver of ours changes), an even number.
        if op(c) == 0x7820 {
            let most = c[4] >> 24;
            assert!((3..=85).contains(&most) && most % 2 == 1, "{most}");
        }
    }
}

/// No test may leave a card that could have waited for ever. With a file's
/// name in `SEFAR_SENT` what each card was sent goes there: a change that is
/// not meant for this card must leave all these numbers as they were
/// (scripts/gen7-sent.sh).
impl Drop for Card {
    fn drop(&mut self) {
        if let (Ok(file), 1..) = (std::env::var("SEFAR_SENT"), self.sent.get()) {
            use std::io::Write;
            thread_local!(static CARDS: Cell<u32> = const { Cell::new(0) });
            let n = CARDS.get();
            CARDS.set(n + 1);
            let line = format!(
                "{} {n} {:016x}\n",
                std::thread::current().name().unwrap_or("?"),
                self.sent.get()
            );
            let all = std::fs::File::options()
                .create(true)
                .append(true)
                .open(file);
            all.unwrap().write_all(line.as_bytes()).unwrap();
        }
        if !std::thread::panicking() {
            assert_eq!(self.sleeps.get(), 0, "the card may hang");
        }
    }
}

/// What a card may have wrong of the newer things.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fault {
    /// Pixels that are left out come all the same.
    Stays,
    /// The sine of everything is 0.
    Functions,
    /// Whole numbers divided are 1 too many.
    Whole,
    /// No loop ends.
    Loops,
    /// Messages with a header stop the engine (a real card, driver 0.10.0).
    Header,
    Deep,
    Side,
    /// Uniform numbers past the end of a buffer are not zero.
    PastTheEnd,
    /// Pixels of a square that lie outside know nothing of where they are.
    Outside,
    /// Those pixels are not worked out at all.
    Alone,
    /// What is there is written over.
    Over,
    /// All of the picture may change.
    Uncut,
    /// Everything comes from the first level.
    Level,
    /// The sides of a cube with levels are closer to each other.
    Closer,
    /// Two sides of a cube change places.
    Swapped,
    /// The second of two corners gets what the first has.
    Twice,
    /// The numbers of corners are not looked at.
    InOrder,
    /// Bytes of a corner come in another order.
    Bytes,
    /// Corners that are no numbers are drawn somewhere.
    NoNumber,
    /// The stage for corners never ends.
    Corners,
    /// Uniform numbers for corners are those of the pixels.
    Theirs,
    /// Depths are gone after every list.
    Forgets,
    /// With more than 48 threads some pixels are wrong, or none ends, or all
    /// take twice as long.
    Crowd,
    Crowded,
    Slower,
    /// With more than the lowest speed: every eighth column is wrong, no
    /// program ends, every draw takes longer.
    Haste,
    Hasted,
    Heavy,
    /// It keeps the speed it has, whatever is asked for; or until requests
    /// count.
    Lazy,
    Closed,
    /// Stencils stay as they are.
    Marks,
    /// Depths go from 0 to 1 whatever is asked for.
    Range,
    /// The color that is given is black.
    Given,
    /// No depth is moved.
    Unmoved,
    /// Every second triangle of a strip is turned round.
    Strips,
    /// Lines begin one corner later.
    Lines,
    /// All points are one pixel.
    Small,
    /// Depths in tiles are looked up line by line.
    Flat,
    /// Red and blue lie as always in a picture that says red first.
    BlueFirst,
    /// With four samples a pixel: nothing ends; all of them are in the
    /// middle; the colors of two are changed round; depths lie in no order
    /// anybody knows; pixels that are left out come all the same; stencils
    /// stay; lines are thin; points are one pixel; no depth is moved.
    FourStuck,
    FourMiddle,
    FourColors,
    FourDepths,
    FourStay,
    FourMarks,
    FourThin,
    FourSmall,
    FourUnmoved,
}

/// A texture as its sampler and its surface say.
struct Sampled {
    at: u32,
    size: [u32; 2],
    pitch: u32,
    format: u32,
    /// Where the picture is large, and where it is small.
    linear: [bool; 2],
    round: [bool; 2],
    wrap: [u32; 2],
    levels: u32,
    /// Depths, in tiles.
    tiles: Option<bool>,
    /// Which of them count: 0 the first only, 1 the nearest, 3 a mixture.
    mip: u32,
    /// Lines from one side of a cube to the next.
    cube: Option<u32>,
}

/// The same for uniform numbers.
struct List {
    at: u32,
    each: u32,
    count: u32,
}

impl Card {
    /// The firmware's picture is on and the kernel gave our pages.
    fn new(w: u32, h: u32, pitch: u32) -> Self {
        let mut c = Self::default();
        c.regs.extend([
            (FIFO, 64),
            (WAKE_MODE, 32),
            (0x7_0180, 1 << 31),
            // Left from the firmware: rings never used, stale entries.
            (GTT + OWN / PAGE * 4 + 40, 0x1234_5001),
        ]);
        for p in 0..(pitch * h).div_ceil(PAGE) + 128 {
            c.regs.insert(GTT + p * 4, (KEPT.0 as u32 + p * PAGE) | 1);
        }
        c.given.push((OURS, OURS + PAGES as u64 * 4096));
        c.near_way = 1;
        c.shares = true;
        c.takes = [true; 2];
        assert!(w * 4 <= pitch);
        c
    }
    fn give(&mut self, e: &mut Engine, w: u32, h: u32) {
        let size = u64::from(w * h * 4).next_multiple_of(4096);
        for (n, bytes) in [size, size, 1024 * 256].into_iter().enumerate() {
            self.given.push((BANKS[n], BANKS[n] + bytes));
            e.attach(self, n, BANKS[n], bytes).unwrap();
        }
    }

    // ---- What the card does ----

    /// The page an address leads to in a program's own table.
    fn own_page(&self, directory: u32, at: u32) -> u32 {
        assert!(at < 1 << 31);
        // In the shared table, in units of 64 bytes.
        let pde = self.reg(GTT + (directory >> 16) * 64 + (at >> 22) * 4);
        assert_eq!(pde & 15, 1, "a directory entry: {pde:#x}");
        let table = u64::from(pde & !4095);
        assert!(self.given.iter().any(|&(a, b)| table >= a && table < b));
        let pte = self.memory[&table][(at >> 12 & 1023) as usize];
        let pte = *self
            .looked_up
            .borrow_mut()
            .entry((directory, at >> 12))
            .or_insert(pte);
        assert_eq!(pte & 15, 3, "a table entry: {pte:#x}");
        pte
    }
    /// With the shared table, whatever the engine works with.
    fn shared<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let view = self.view.take();
        let done = f(self);
        self.view = view;
        done
    }
    /// A register written by a command.
    fn load_register(&mut self, base: u32, w: &[u32]) {
        assert_eq!(w[0], 0x1100_0001);
        match w[1] - base {
            0x220 => assert_eq!(w[2], u32::MAX),
            0x228 if self.takes[0] => {
                self.loaded.insert(base, w[2]);
                self.view = self.view.map(|_| w[2]);
            }
            0x228 => {}
            other => panic!("register {other:#x} from a list"),
        }
    }

    fn translate(&mut self, at: u32) -> Option<(u64, usize)> {
        let entry = match self.view {
            Some(directory) => self.own_page(directory, at),
            None => self.reg(GTT + at / PAGE * 4),
        };
        assert_eq!(entry & 1, 1, "an address without a page: {at:#x}");
        let page = u64::from(entry & !4095);
        let ok = self
            .given
            .iter()
            .chain([&KEPT])
            .any(|&(a, b)| page >= a && page + 4096 <= b);
        if !ok {
            self.stopped += 1; // VT-d
            return None;
        }
        assert!(
            page != OURS + SCRATCH as u64 * 4096 || self.ignores,
            "the scratch page is used"
        );
        Some((page, (at % PAGE / 4) as usize))
    }
    /// The word of a bank that the CPU may have, if the entry shares it.
    fn line(&self, at: u32, p: u64, i: usize) -> Option<(usize, usize)> {
        let entry = self.reg(GTT + at / PAGE * 4);
        let shared = self.view.is_none() && entry & SHARED != 0 && self.shares;
        let n = BANKS.iter().rposition(|&b| p >= b)?;
        shared.then_some((n, (p - BANKS[n]) as usize / 4 + i))
    }
    fn read(&mut self, at: u32) -> u32 {
        if let Some(o) = &mut self.outer {
            return match at {
                TABLES.. => {
                    *(self.tables.get(&at)).unwrap_or_else(|| panic!("{at:#x} was not told"))
                }
                _ => (o.read)(at),
            };
        }
        let Some((p, i)) = self.translate(at) else {
            return 0;
        };
        if let Some(l) = self.line(at, p, i)
            && let Some((v, _)) = self.lines.borrow().get(l)
        {
            return v;
        }
        self.memory.get(&p).map_or(0, |m| m[i])
    }
    fn put(&mut self, at: u32, v: u32) {
        if let Some(o) = &mut self.outer {
            return (o.put)(at, v);
        }
        if let Some((p, i)) = self.translate(at) {
            if let Some(l) = self.line(at, p, i) {
                self.lines.borrow_mut().remove(l.0, l.1..l.1 + 1);
            }
            self.memory.entry(p).or_insert([0; 1024])[i] = v;
        }
    }

    fn ring(&mut self, base: u32, status: u32, tail: u32) {
        assert_eq!(self.reg(base + CTL), 1);
        assert_eq!(self.reg(base + MODE) & STOP, 0);
        assert_eq!(self.reg(AWAKE), 1, "asleep");
        assert!(tail % 8 == 0 && tail < PAGE);
        let start = self.reg(base + START);
        assert_eq!(self.reg(status), start + PAGE);
        self.jobs += 1;
        if self.hang == Some(base) {
            return;
        }
        assert_eq!(self.busy, None);
        let words: Vec<u32> = (0..tail / 4).map(|i| self.read(start + i * 4)).collect();
        if self.reg(base + PER_PROCESS) & 512 != 0 && !self.ignores {
            // What was loaded last; a card that took nothing has nothing.
            self.view = Some(self.loaded.get(&base).copied().unwrap_or(0));
        }
        if base == COPY.base {
            self.copies(&words);
        } else {
            self.draws(&words);
        }
        self.view = None;
        if self.busy.is_some() {
            return;
        }
        self.regs.insert(base + HEAD, tail);
    }

    /// Work with a private table: does the engine get stuck on it?
    fn stuck_inside(&mut self, base: u32) -> bool {
        let Some(directory) = self.view else {
            return false;
        };
        let patient = self.patience != Some(0);
        self.patience = self.patience.map(|n| n.saturating_sub(1));
        if directory != 0 && patient {
            return false;
        }
        self.faults += 1;
        let fault = if base == COPY.base { 0x4294 } else { 0x4094 };
        self.regs.insert(fault, 5);
        self.busy = Some(base);
        true
    }

    fn copies(&mut self, mut w: &[u32]) {
        while let Some(&op) = w.first() {
            let n = match op {
                0 => 1,
                0x1100_0001 => {
                    self.load_register(COPY.base, &w[..3]);
                    3
                }
                0x1880_0000 => {
                    let there = self.shared(|c| [c.read(w[1]), c.read(w[1] + 4)]);
                    assert_eq!(there, [op, w[1]]);
                    self.busy = Some(COPY.base);
                    return;
                }
                0x54f0_0006 => {
                    if self.stuck_inside(COPY.base) {
                        return;
                    }
                    let shared = |at: u32| self.reg(GTT + at / PAGE * 4) & SHARED;
                    assert_eq!(shared(w[4]) & shared(w[7]), 0, "not supported");
                    assert_eq!(w[1] >> 16, 0x03cc);
                    let (to, from) = (w[1] & 0xffff, w[6]);
                    assert!(to <= 32767 && from <= 32767);
                    let (x1, y1, x2, y2) = (w[2] & 0xffff, w[2] >> 16, w[3] & 0xffff, w[3] >> 16);
                    let (sx, sy) = (w[5] & 0xffff, w[5] >> 16);
                    assert!(x2 > x1 && y2 > y1);
                    for y in 0..y2 - y1 {
                        for x in 0..x2 - x1 {
                            let v = self.read(w[7] + (sy + y) * from + (sx + x) * 4);
                            self.put(w[4] + (y1 + y) * to + (x1 + x) * 4, v);
                        }
                    }
                    if let Some(at) = self.wrong_pixel {
                        self.put(at, 0);
                    }
                    8
                }
                0x1300_4002 => {
                    assert_eq!(w[1] & 7, 4);
                    self.shared(|c| c.put(w[1] & !7, w[2]));
                    4
                }
                _ => panic!("unknown copy command {op:#x}"),
            };
            w = &w[n..];
        }
    }

    fn draws(&mut self, mut w: &[u32]) {
        let mut set: HashMap<u32, Vec<u32>> = HashMap::default();
        let mut list = Vec::new();
        while let Some(&op) = w.first() {
            let n = match op {
                0 | 0x6904_0000 => 1,
                0x1100_0001 => 3,
                _ => {
                    assert_eq!(op >> 29, 3, "unknown draw command {op:#x}");
                    (op & 0xff) as usize + 2
                }
            };
            let body = w[..n].to_vec();
            w = &w[n..];
            list.push(body.clone());
            if op >> 16 == 0x7a00 && body[1] >> 10 & 1 != 0 && !self.keeps_texels {
                self.texels.clear();
            }
            match op >> 16 {
                0x1100 => self.load_register(DRAW.base, &body),
                0x7a00 if body[1] & (1 << 14) != 0 => {
                    assert_ne!(body[1] & (1 << 24), 0);
                    self.shared(|c| c.put(body[2], body[3]));
                }
                0x7b00 => {
                    if self.stuck_inside(DRAW.base) {
                        return;
                    }
                    let program = (set[&0x6101][3] & !1) + set[&0x7820][1];
                    if (0..4)
                        .all(|i| self.read(program + i * 4) == speed::JUMP_TO_ITSELF[i as usize])
                    {
                        self.busy = Some(DRAW.base);
                        return;
                    }
                    if !self.primitive(&set, &body) {
                        self.busy = Some(DRAW.base);
                        return;
                    }
                    self.left.extend(set.clone());
                }
                _ => {
                    set.insert(op >> 16, body);
                }
            }
        }
        if list.iter().any(|c| c[0] >> 16 == 0x7b00) {
            follows_the_rules(&list);
            self.time.set(self.time.get() + self.pace);
            if let Some(all) = &mut self.lists {
                all.push(list);
            }
            // Volume 1 part 6, 1.4.1 and 1.4.2; part 3, 1.1.10.7.
            assert_eq!(self.reg(0x9404) & 0x2000, 0x2000);
            assert_eq!(self.reg(0x9400) & 0x1200, 0x1200);
            assert_eq!(self.reg(0x7004) & 0x40, 0x40);
            // The rest, unless this card keeps them to itself.
            for s in SETTINGS.iter().filter(|s| !self.silent(s.at)) {
                assert!(s.right(self.reg(s.at)), "{:#x}", s.at);
            }
        }
    }

    /// The CPU may read any line of a program's picture at any time.
    fn read_ahead(&mut self, base: u32, words: u32) {
        if self.view.is_none() {
            return;
        }
        for at in (0..words).map(|n| base + n * 4) {
            let Some((p, i)) = self.translate(at) else {
                continue;
            };
            let owner = self
                .owned
                .iter()
                .position(|&o| o != 0 && p >= o && p < o + (16 << 20));
            if let Some(n) = owner {
                let v = self.memory.get(&p).map_or(0, |m| m[i]);
                let word = (p - self.owned[n]) as usize / 4 + i;
                let line = (apps::FIRST_BANK + n, word);
                self.lines.borrow_mut().or_insert(line, (v, false));
            }
        }
    }

    /// Triangles with a program for eight pixels, as `gen7_3d.rs` sends
    /// them: every table is read from memory, the program is carried out.
    /// Whether they end.
    pub fn triangles(&mut self, set: &HashMap<u32, Vec<u32>>, prim: &[u32]) -> bool {
        let f = f32::from_bits;
        let state = set[&0x6101][3] & !1;
        let form = prim[1] & !(1 << 8);
        assert!((1..=6).contains(&form) && prim[4] == 1);
        assert!(form != 4 || prim[2] % 3 == 0);
        let ps = &set[&0x7820];
        let threads = (ps[4] >> 24) + 1;
        assert!(threads % 2 == 0 && ps[4] & 0x7ff == 0x401);
        let many = threads > 48;
        let slower = many && self.fault == Some(Fault::Slower);
        self.time.set(self.time.get() + u64::from(slower) * 500);
        if many && self.fault == Some(Fault::Crowded) {
            return false;
        }
        // Twice the speed, half the time.
        let steps = u64::from(self.regs.get(&0xa01c).map_or(0, |v| v >> 8 & 127));
        let fast = steps > 7;
        let heavy = fast && self.fault == Some(Fault::Heavy);
        let works = 14_000u64.checked_div(steps).unwrap_or(0);
        self.time
            .set(self.time.get() + if heavy { 9000 } else { works });
        self.speeds.push(steps as u32);
        if fast && self.fault == Some(Fault::Hasted) {
            return false;
        }
        // As far as a program may go, and what is read past its end.
        let mut code: Vec<u32> = Vec::new();
        while code.len() < 8 * 1024 && !code.ends_with(&[0; 32]) {
            code.push(self.read(state + ps[1] + code.len() as u32 * 4));
        }
        let numbers_at = (ps[5] >> 16) as usize;
        // One sample in the middle of each pixel, or four, and which of
        // them may change (11.4.2, 3DSTATE_SAMPLE_MASK).
        let how = &set[&0x790d];
        let mask = set[&0x7818][1];
        let several = how[1] != 0;
        let spots: Vec<[f64; 2]> = match how[1] {
            0 => {
                assert_eq!((how[2], how[3], mask), (0, 0, 1));
                vec![[0.5; 2]]
            }
            4 => {
                assert!(how[3] == 0 && mask < 16, "{mask}");
                let part = |n: u32| f64::from(how[2] >> (n * 4) & 15) / 16.0;
                (0..4).map(|n| [part(n * 2 + 1), part(n * 2)]).collect()
            }
            other => panic!("samples {other:#x}"),
        };
        let spots = match self.fault {
            Some(Fault::FourStuck) if several => return false,
            Some(Fault::FourMiddle) => vec![[0.5; 2]; spots.len()],
            _ => spots,
        };
        let only = |f: Fault| several && self.fault == Some(f);
        let [stays_on, thin, small, still] = [
            Fault::FourStay,
            Fault::FourThin,
            Fault::FourSmall,
            Fault::FourUnmoved,
        ]
        .map(only);
        let no_marks = only(Fault::FourMarks) || self.fault == Some(Fault::Marks);
        // Covered by samples or by the middle, said twice, and a program
        // once for each pixel.
        let by_samples = if several { 3 } else { 0 };
        let wants = set[&0x7814][1];
        assert_eq!(wants & !(1 << 20 | 1 << 25), 1 << 29 | 1 << 11 | by_samples);
        assert_eq!(set[&0x7814][2], u32::from(several) << 31);
        let (deep, kills) = (wants >> 20 & 1 != 0, wants >> 25 & 1 != 0);
        assert_eq!(numbers_at, 4 + usize::from(deep));

        let Some(corners) = self.corners(set, prim, state) else {
            return false;
        };
        let sbe = set[&0x781f][1];
        let (groups, length) = (sbe >> 22 & 63, sbe >> 11 & 31);
        assert_eq!((sbe >> 4 & 63, length), (1, groups.div_ceil(2)));
        assert!(corners[0].len() >= 8 + groups as usize * 4);

        // Where they lie, and what is cut away.
        let (clip, sf) = (&set[&0x7812], &set[&0x7813]);
        let cuts = clip[2] >> 31 != 0;
        assert_eq!(cuts, sf[1] & 2 != 0);
        let view = state + set[&0x7821][1];
        let m: Vec<f32> = (0..6).map(|i| f(self.read(view + i * 4))).collect();
        if cuts {
            assert_eq!(clip[1] >> 16 & 3, 1, "0 would throw all away");
            // Points are cut by their depth alone, and are 1 to 255 wide.
            let (sides, wide) = match form {
                1 => (0x0800_0000, 1 << 20 | 2040 << 6),
                _ => (0x1800_0000, 0),
            };
            assert_eq!(clip[2] & 0x1c00_e200, sides);
            assert_eq!(clip[3], wide | 1 << 5);
            assert!(view % 64 == 0);
        }
        let near = if clip[2] >> 30 & 1 == self.near_way {
            0.0
        } else {
            -1.0
        };

        // What else may not change.
        let mut may = [0, 0, u32::MAX, u32::MAX];
        if sf[2] >> 11 & 1 != 0 && self.fault != Some(Fault::Uncut) {
            let at = set[&0x780f][1];
            assert!(at % 32 == 0);
            let [low, high] = [0, 4].map(|n| self.read(state + at + n));
            may = [low & 0xffff, low >> 16, high & 0xffff, high >> 16];
        }
        // Lines without a width do not go with samples (3DSTATE_SF).
        let wide = u32::from(several) << 7 << 18;
        assert_eq!(sf[2] & !(3 << 29 | 1 << 11), wide | by_samples << 8);
        let blend_at = state + (set[&0x7824][1] & !1);
        let [mix, rest] = [0, 4].map(|n| self.read(blend_at + n));
        assert_eq!(rest & !(15 << 24), 3);

        // After the picture textures, then buffers.
        let surfaces = (ps[2] >> 18 & 255) - 1;
        assert!(surfaces < 16);
        let table = state + set[&0x782a][1];
        let kind = |c: &mut Self, n| {
            let at = c.read(table + 4 + n * 4);
            c.read(state + at) >> 29
        };
        let textures = (0..surfaces)
            .take_while(|&n| matches!(kind(self, n), 1 | 3))
            .count() as u32;
        assert_eq!(ps[2] >> 27, textures.div_ceil(4));
        let looks: Vec<Sampled> = (0..textures)
            .map(|n| self.sampled(&set, state, n))
            .collect();
        let lists: Vec<List> = (textures..surfaces)
            .map(|n| self.list(state, table + 4 + n * 4))
            .collect();

        let surface = state + self.read(state + set[&0x782a][1]);
        // Four pictures, each right below the one before, in tiles, lines
        // by fours (volume 4 part 1, "SURFACE_STATE").
        let more = if several {
            1 << 16 | 3 << 13 | 1 << 10
        } else {
            0
        };
        let kind = self.read(surface);
        assert_eq!(kind & more, more);
        assert_eq!(self.read(surface + 16), u32::from(several) << 4);
        let rgba = match kind & !more {
            0x2300_0000 => false,
            0x231c_0000 => true,
            other => panic!("a picture like {other:#x}"),
        };
        let turns = rgba && self.fault != Some(Fault::BlueFirst);
        let swap = move |v: u32| match turns {
            true => v & 0xff00_ff00 | v >> 16 & 255 | (v & 255) << 16,
            false => v,
        };
        let (base, size) = (self.read(surface + 4), self.read(surface + 8));
        let told = ((size & 0x3fff) + 1, (size >> 16) + 1);
        let line = self.read(surface + 12) + 1;
        let whole = set[&0x7900][2];
        let (w, h) = ((whole & 0xffff) + 1, (whole >> 16) + 1);
        if several {
            assert!(told.0 == w.next_multiple_of(2) && (h..h + 32).contains(&told.1));
            assert!(told.1 % 32 == 0 && line % 128 == 0 && base % PAGE == 0);
        } else {
            assert_eq!(told, (w, h));
        }
        // Where a sample's depth is in one picture of all of them.
        let order = self.order;
        let odd = self.fault == Some(Fault::FourDepths);
        let place = move |x: u32, y: u32, n: u32| match several {
            true => sefar_3d::tiles::sample_at(x, y, if odd { n ^ 3 } else { n }, order),
            false => (x, y),
        };

        // Depths, in tiles of 128 bytes by 32 lines of 16-byte columns.
        let depth = &set[&0x7805];
        let test = self.read(state + set[&0x7825][1] + 8);
        let depths = depth[1] >> 29 == 1;
        let hides = set[&0x7825][1];
        let [both, masks] = [0, 4].map(|n| self.read(state + hides + n));
        let marks = both >> 31 != 0;
        assert_eq!(depths, test >> 31 != 0 || marks);
        assert_eq!(depth[1] >> 27 & 1 != 0, marks);
        let stencil = &set[&0x7806];
        assert_eq!(stencil[2] != 0, marks);
        let given: [u32; 6] = match set.get(&0x780e) {
            Some(at) => {
                assert!(at[1] % 64 == 0);
                core::array::from_fn(|n| self.read(state + at[1] + n as u32 * 4))
            }
            None => {
                assert!(!marks);
                [0x7fc0_dead; 6]
            }
        };
        let given_color = match self.fault {
            Some(Fault::Given) => [0.0; 4],
            _ => [2, 3, 4, 5].map(|n| f(given[n])),
        };
        if depths {
            assert_eq!(depth[1] >> 18 & 7, 1);
            assert_eq!(sf[1] >> 12 & 7, 1);
            assert_eq!(depth[3], (told.1 - 1) << 18 | (told.0 - 1) << 4);
            assert_eq!(depth[2] % PAGE, 0);
        }
        let tiles = ((depth[1] & 0x3ffff) + 1) / 128;
        let turned = self.turned;
        assert!(!depths || !several || tiles * 128 >= told.0 * 8);
        let z_at = |x: u32, y: u32, n: u32| {
            let (x, y) = place(x, y, n);
            depth[2] + in_tiles(x, y, tiles, turned)
        };
        // Lines are told twice as long as they are, on most cards.
        let long = (stencil[1] + 1) / if self.half { 1 } else { 2 };
        assert!(!marks || (stencil[1] + 1) % 128 == 0 && stencil[2] % PAGE == 0);
        let s_at = |x: u32, y: u32, n: u32| {
            let (x, y) = place(x, y, n);
            let tile = y / 64 * (long / 64) + x / 64;
            let (mut u, mut v, mut n) = (x % 64, y % 64, x % 64 / 8 * 8 + y % 64 / 8);
            (u, v) = (u % 8, v % 8);
            for half in [4, 2, 1] {
                n = n * 4 + v / half * 2 + u / half;
                (u, v) = (u % half, v % half);
            }
            let n = tile * PAGE + n;
            stencil[2] + if turned { n ^ (n >> 3 & 64) } else { n }
        };
        // Where depths may lie, and how far they are moved.
        let range = set[&0x7823][1];
        let mut range = [0, 4].map(|n| f(self.read(state + range + n)));
        let mut m = m;
        if self.fault == Some(Fault::Range) {
            (range, m[2], m[5]) = ([0.0, 1.0], 1.0, 0.0);
        }
        let moves = sf[1] >> 9 & 1 != 0 && self.fault != Some(Fault::Unmoved) && !still;
        let turned_round = u32::from(self.fault == Some(Fault::FourColors));
        let color_at = |x: u32, y: u32, n: u32| match several {
            true => base + in_tiles(x, y + (n ^ turned_round) * told.1, line / 128, turned),
            false => base + y * line + x * 4,
        };

        self.read_ahead(
            base,
            if several {
                line / 4 * told.1 * 4
            } else {
                w * h
            },
        );
        // One after the other what is drawn: numbers of its corners.
        let n = corners.len();
        let three = |n: usize| (n + 2..corners.len()).map(|n| n - 2);
        let pieces: Vec<Vec<usize>> = match form {
            1 => (0..n).map(|n| vec![n]).collect(),
            2 | 3 if self.fault == Some(Fault::Lines) => {
                let first = (0..n - 1).step_by(if form == 2 { 2 } else { 1 });
                first.map(|a| vec![(a + 1) % n, (a + 2) % n]).collect()
            }
            2 => (0..n / 2).map(|n| vec![n * 2, n * 2 + 1]).collect(),
            3 => (1..n).map(|n| vec![n - 1, n]).collect(),
            4 => (0..n / 3)
                .map(|n| vec![n * 3, n * 3 + 1, n * 3 + 2])
                .collect(),
            5 => three(0)
                .map(|n| match n % 2 {
                    1 if self.fault != Some(Fault::Strips) => vec![n + 1, n, n + 2],
                    _ => vec![n, n + 1, n + 2],
                })
                .collect(),
            _ => three(0).map(|n| vec![0, n + 1, n + 2]).collect(),
        };
        let sprite = set[&0x781f][10];
        assert!(form == 1 || sprite == 0);
        for piece in pieces {
            let mut t: Vec<Vec<f32>> = piece.iter().map(|&n| corners[n].clone()).collect();
            // Volume 2 part 1, 10.3.1.
            if t.iter().any(|c| c[4..8].iter().any(|v| !v.is_finite())) {
                if self.fault != Some(Fault::NoNumber) {
                    continue;
                }
                let all = t.iter_mut().flat_map(|c| &mut c[4..8]);
                all.filter(|v| !v.is_finite()).for_each(|v| *v = 1.0);
            }
            // In pixels, times w; and the depth before it is put into its
            // range, which is what is cut.
            let p: Vec<[f64; 5]> = t
                .iter()
                .map(|c| {
                    let [x, y, z, w] = [c[4], c[5], c[6], c[7]].map(f64::from);
                    if !cuts {
                        return [x, y, z, w, z];
                    }
                    let m: Vec<f64> = m.iter().map(|&v| v.into()).collect();
                    [
                        m[0] * x + m[3] * w,
                        m[1] * y + m[4] * w,
                        m[2] * z + m[5] * w,
                        w,
                        z,
                    ]
                })
                .collect();
            let cross = |a: [f64; 5], b: [f64; 5]| {
                [
                    a[1] * b[3] - a[3] * b[1],
                    a[3] * b[0] - a[0] * b[3],
                    a[0] * b[1] - a[1] * b[0],
                ]
            };
            let (mut front, mut moved) = (true, 0.0f64);
            let (mut sides, mut whole) = ([[0.0; 3]; 3], 1.0);
            if t.len() == 3 {
                sides = [cross(p[1], p[2]), cross(p[2], p[0]), cross(p[0], p[1])];
                whole = p[0][0] * sides[0][0] + p[0][1] * sides[0][1] + p[0][3] * sides[0][2];
                // y goes down: negative turns against the clock.
                front = (whole < 0.0) == (sf[1] & 1 != 0);
                let left_out = match sf[2] >> 29 & 3 {
                    0 => true,
                    1 => false,
                    2 => front,
                    _ => !front,
                };
                if whole == 0.0 || left_out {
                    continue;
                }
                if moves {
                    let [by, slope] = [f(sf[4]), f(sf[5])].map(f64::from);
                    let z_of = |x: f64, y: f64| -> f64 {
                        (0..3)
                            .map(|n| {
                                let s = sides[n];
                                (s[0] * x + s[1] * y + s[2]) / whole * p[n][2]
                            })
                            .sum()
                    };
                    let across = (z_of(1.0, 0.0) - z_of(0.0, 0.0)).abs();
                    let down = (z_of(0.0, 1.0) - z_of(0.0, 0.0)).abs();
                    let far = p.iter().map(|p| p[2] / p[3]).fold(0.0, f64::max);
                    let step = match sf[1] >> 11 & 1 {
                        1 => 1.0,
                        _ => 2f64.powi(far.log2().floor() as i32 - 23),
                    };
                    moved = by * step + slope * across.max(down);
                }
            }
            // Where in the piece a pixel is, its depth, and the depth that
            // is cut; none if it is not in it.
            let seen = |px: f64, py: f64| -> (bool, [f64; 2], f64, f64) {
                match p.len() {
                    1 => {
                        let wide = match self.fault {
                            Some(Fault::Small) => 1.0,
                            _ if small => 1.0,
                            _ => f64::from(t[0][3].clamp(1.0, 255.0)),
                        };
                        let at = [p[0][0], p[0][1]].map(|v| v / p[0][3]);
                        let part = [px - at[0], py - at[1]].map(|v| v / wide + 0.5);
                        let inside = part.iter().all(|v| (0.0..1.0).contains(v));
                        (inside, part, p[0][2] / p[0][3], p[0][4] / p[0][3])
                    }
                    // A rectangle from end to end, as wide as a pixel (Kaby
                    // Lake's volume 7, "MSAA Lines"; volume 2 part 1, 11.4.1,
                    // says as much as that there are such).
                    2 if several && !thin => {
                        let [a, b] = [p[0], p[1]].map(|p| [p[0] / p[3], p[1] / p[3]]);
                        let way = [b[0] - a[0], b[1] - a[1]];
                        let long = way[0].hypot(way[1]);
                        let at = [px - a[0], py - a[1]];
                        let s = (at[0] * way[0] + at[1] * way[1]) / long / long;
                        let off = (at[1] * way[0] - at[0] * way[1]) / long;
                        let inside = (0.0..1.0).contains(&s) && (-0.5..0.5).contains(&off);
                        let q = (1.0 - s) / p[0][3] + s / p[1][3];
                        let mix = |n: usize| (1.0 - s) * p[0][n] / p[0][3] + s * p[1][n] / p[1][3];
                        (inside, [s / p[1][3] / q, 0.0], mix(2), mix(4))
                    }
                    2 => {
                        let [a, b] = [p[0], p[1]].map(|p| [p[0] / p[3] - px, p[1] / p[3] - py]);
                        let way = [b[0] - a[0], b[1] - a[1]];
                        let far = |s: f64| (a[0] + way[0] * s).abs() + (a[1] + way[1] * s).abs();
                        // The nearest is at an end or over one of the axes.
                        let over = [0, 1].map(|n| (-a[n] / way[n]).clamp(0.0, 1.0));
                        let near = [0.0, 1.0, over[0], over[1]];
                        let near = near.into_iter().filter(|v| v.is_finite());
                        let inside = near.map(far).fold(9.0, f64::min) < 0.5 && far(1.0) >= 0.5;
                        let long = way[0] * way[0] + way[1] * way[1];
                        let s = -(a[0] * way[0] + a[1] * way[1]) / long;
                        let q = (1.0 - s) / p[0][3] + s / p[1][3];
                        let mix = |n: usize| (1.0 - s) * p[0][n] / p[0][3] + s * p[1][n] / p[1][3];
                        (inside, [s / p[1][3] / q, 0.0], mix(2), mix(4))
                    }
                    _ => {
                        let b = [0, 1, 2].map(|n| {
                            let s: [f64; 3] = sides[n];
                            (s[0] * px + s[1] * py + s[2]) / whole
                        });
                        let sum = b[0] + b[1] + b[2];
                        let z = |k: usize| b[0] * p[0][k] + b[1] * p[1][k] + b[2] * p[2][k];
                        let inside = b.iter().all(|&b| b >= 0.0);
                        (inside, [b[1] / sum, b[2] / sum], z(2) + moved, z(4))
                    }
                }
            };
            // In squares of two by two, as the card starts them, with
            // those of their pixels that lie outside.
            let mut squares = Vec::new();
            // Only near the piece, if all of it is in front.
            let mut near_it = [0, 0, w, h];
            if p.iter().all(|p| p[3] > 0.0) {
                let wide = if form == 1 { 130.0 } else { 2.0 };
                for k in 0..2 {
                    let at = p.iter().map(|p| p[k] / p[3]);
                    let low = at.clone().fold(f64::MAX, f64::min) - wide;
                    let high = at.fold(f64::MIN, f64::max) + wide;
                    near_it[k] = low.max(0.0) as u32 & !1;
                    near_it[k + 2] = near_it[k + 2].min(high.max(0.0) as u32);
                }
            }
            for y in (near_it[1]..near_it[3]).step_by(2) {
                for x in (near_it[0]..near_it[2]).step_by(2) {
                    let four = [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)].map(|(x, y)| {
                        let (left, top) = (f64::from(x), f64::from(y));
                        let (_, part, z, _) = seen(left + 0.5, top + 0.5);
                        // The sides of the view: that far from its middle.
                        let past = |at: f64, half: f32, middle: f32| {
                            (at - f64::from(middle)).abs() > f64::from(half)
                        };
                        let (mut lit, mut deep) = (0u32, [0.0; 4]);
                        for (n, spot) in spots.iter().enumerate() {
                            let (px, py) = (left + spot[0], top + spot[1]);
                            let (inside, _, z, cut) = seen(px, py);
                            deep[n] = z as f32;
                            let out = !inside
                                || cuts && !(near..=1.0).contains(&cut)
                                || cuts
                                    && form != 1
                                    && (past(px, m[0], m[3]) || past(py, m[1], m[4]))
                                || !(may[0]..=may[2]).contains(&x)
                                || !(may[1]..=may[3]).contains(&y)
                                || x >= w
                                || y >= h;
                            lit |= u32::from(!out) << n;
                        }
                        (x, y, z as f32, part.map(|v| v as f32), lit & mask, deep)
                    });
                    if four.iter().any(|p| p.4 != 0) {
                        squares.push(four);
                    }
                }
            }
            let broken = self.fault == Some(Fault::Functions);
            let divides = self.fault != Some(Fault::Whole);
            let rough = if broken { -1.0 } else { self.rough };
            for eight in squares.chunks(2) {
                let eight = eight.as_flattened();
                // What earlier threads left behind.
                let mut r = [[0x7fc0_dead; 8]; 128];
                // Reserved bits may be anything.
                r[0][0] = 7 << 9 | u32::from(!front && self.fault != Some(Fault::Side)) << 15;
                r[1][2] = eight[0].1 << 16 | eight[0].0;
                r[1][3] = eight.get(4).map_or(!0, |p| p.1 << 16 | p.0);
                let lit = eight.iter().enumerate();
                let lit = lit.fold(0u32, |all, (n, p)| all | u32::from(p.4 != 0) << n);
                r[1][7] = lit << 16 | lit;
                for (n, at) in eight.iter().enumerate() {
                    let off = |by: u32| {
                        let n = (at.0 * 7919 + at.1 * 104_729 + by) % 257;
                        (n as f32 / 128.0 - 1.0) * self.vague
                    };
                    r[2][n] = (at.3[0] + off(0)).to_bits();
                    r[3][n] = (at.3[1] + off(97)).to_bits();
                    if at.4 == 0 && self.fault == Some(Fault::Outside) {
                        (r[2][n], r[3][n]) = (0x4120_0000, 0xc170_0000);
                    }
                    if deep {
                        let far = self.fault == Some(Fault::Deep);
                        r[4][n] = if far { 0 } else { at.2.to_bits() };
                    }
                }
                for n in 0..groups as usize * 4 {
                    let v = |c: usize| t.get(c).map_or(t[0][8 + n], |c| c[8 + n]);
                    let to = &mut r[numbers_at + n / 2][n % 2 * 4..];
                    if sprite >> (n / 4) & 1 != 0 {
                        // Where in its point, then 0 and 1.
                        let of = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0; 3], [0.0, 0.0, 1.0]];
                        let [a, b, c] = of[n % 4];
                        [to[0], to[1], to[3]] = [a, b, c].map(f32::to_bits);
                        continue;
                    }
                    to[0] = (v(1) - v(0)).to_bits();
                    to[1] = (v(2) - v(0)).to_bits();
                    to[3] = v(0).to_bits();
                }
                let started = match eight.len() {
                    _ if self.fault == Some(Fault::Alone) => lit as u8,
                    8 => 0xff,
                    _ => 0x0f,
                };
                let mut look = |ask| match ask {
                    eu::tests::Ask::Look(sampler, binding, level, [u, v], deep) => {
                        assert_eq!(sampler + 1, binding);
                        let t = &looks[sampler as usize];
                        assert_eq!(t.cube.is_some(), deep.is_some());
                        // The program divides by the largest (IVB volume 4
                        // part 1, 2.13.1.4).
                        if let Some(w) = deep
                            && [u, v, w].iter().all(|v| v.is_finite())
                        {
                            let most = u.abs().max(v.abs()).max(w.abs());
                            assert!((most - 1.0).abs() < 1e-4, "{u} {v} {w}");
                        }
                        self.look_up(t, [u, v, deep.unwrap_or(0.0)], level)
                            .map(f32::to_bits)
                    }
                    eu::tests::Ask::Entry(binding, n) => {
                        self.entry(&lists[(binding - 1 - textures) as usize], n)
                    }
                };
                let ran = eu::tests::run(&code, &mut r, started, rough, divides, &mut look);
                let jumps = code.chunks(4).any(|w| w[0] & 127 == 0x20);
                let ran = ran.filter(|_| !jumps || self.fault != Some(Fault::Loops));
                let long = code.chunks(4).any(|w| w[3] == 0x8c0b_1400);
                let ran = ran.filter(|_| !long || self.fault != Some(Fault::Header));
                let Some((color, mut stay)) = ran else {
                    return false;
                };
                assert!(kills || u32::from(stay) == lit);
                if self.fault == Some(Fault::Stays) || stays_on {
                    stay = lit as u8;
                }
                let each = eight.iter().enumerate().filter(|(n, _)| stay >> n & 1 != 0);
                let each = each.flat_map(|(n, p)| {
                    let lit = (0..4).filter(|s| p.4 >> s & 1 != 0);
                    lit.map(move |s| (n, s, p.0, p.1, p.5[s as usize]))
                });
                for (n, sample, x, y, z) in each {
                    let holds = |how: u32, a: f32, b: f32| match how & 7 {
                        0 => true,
                        1 => false,
                        2 => a < b,
                        3 => a == b,
                        4 => a <= b,
                        5 => a > b,
                        6 => a != b,
                        _ => a >= b,
                    };
                    let z = z.clamp(range[0], range[1]);
                    let close = !depths || test >> 31 == 0 || {
                        let old = f(self.read(z_at(x, y, sample)));
                        holds(test >> 27, z, old)
                    };
                    let mut stays = true;
                    if marks && !no_marks {
                        // The two faces: what to do, and with which bits.
                        assert!(both >> 15 & 1 != 0 && both >> 18 & 1 != 0);
                        let (how, bits, value) = match front {
                            true => (both >> 19, masks >> 16, given[0] >> 24),
                            false => (both >> 3, masks, given[0] >> 16 & 255),
                        };
                        let (reads, writes) = (bits >> 8 & 255, bits & 255);
                        let at = s_at(x, y, sample);
                        let word = self.read(at & !3);
                        let old = word >> (at % 4 * 8) & 255;
                        stays = holds(how >> 9, (value & reads) as f32, (old & reads) as f32);
                        let what = how
                            >> if !stays {
                                6
                            } else if close {
                                0
                            } else {
                                3
                            };
                        let new = match what & 7 {
                            0 => old,
                            1 => 0,
                            2 => value,
                            3 => (old + 1).min(255),
                            4 => old.saturating_sub(1),
                            5 => old + 1 & 255,
                            6 => old.wrapping_sub(1) & 255,
                            _ => !old & 255,
                        };
                        let new = old & !writes | new & writes;
                        let shift = at % 4 * 8;
                        self.put(at & !3, word & !(255 << shift) | new << shift);
                    }
                    if !(close && stays) {
                        continue;
                    }
                    if depths && test >> 26 & depth[1] >> 28 & 1 != 0 {
                        self.put(z_at(x, y, sample), z.to_bits());
                    }
                    let mut new = [0, 1, 2, 3].map(|c| color[c][n].clamp(0.0, 1.0));
                    if many && self.fault == Some(Fault::Crowd) && (x + y) % 64 < 8
                        || fast && self.fault == Some(Fault::Haste) && x % 8 == 0
                    {
                        new[1] = 1.0 - new[1];
                    }
                    let at = color_at(x, y, sample);
                    let there = match rest >> 24 != 0 || mix >> 31 != 0 {
                        true => swap(self.read(at)),
                        false => 0,
                    };
                    let mixed = match mix >> 31 != 0 && self.fault != Some(Fault::Over) {
                        true => mixed(mix, new, there, given_color),
                        false => new,
                    };
                    let bytes = [(16, 26), (8, 25), (0, 24), (24, 27)];
                    let v = mixed.iter().zip(bytes).fold(0, |all, (v, (shift, not))| {
                        let new = (v * 255.0).round() as u32;
                        let kept = rest >> not & 1 != 0;
                        all | if kept { there >> shift & 255 } else { new } << shift
                    });
                    self.put(at, swap(v));
                }
            }
        }
        if depths && self.fault == Some(Fault::Forgets) {
            for n in 0..w * h * spots.len() as u32 {
                let (n, sample) = (n / spots.len() as u32, n % spots.len() as u32);
                self.put(z_at(n % w, n / w, sample), 1f32.to_bits());
            }
        }
        let wrong = self.view.map_or(self.wrong_pixel, |_| self.wrong_inside);
        if let Some(at) = wrong {
            self.put(at, 0);
        }
        true
    }

    /// The corners, as the vertex fetcher puts them together, and through
    /// their program if there is one. None if that does not end.
    fn corners(
        &mut self,
        set: &HashMap<u32, Vec<u32>>,
        prim: &[u32],
        state: u32,
    ) -> Option<Vec<Vec<f32>>> {
        let (vb, ve, vs) = (&set[&0x7808], &set[&0x7809], &set[&0x7810]);
        let (pitch, from, end) = (vb[1] & 0xfff, vb[2], vb[3]);
        assert_eq!(vb[1] & !0xfff, 0x4000);
        assert!(pitch <= 2048 && from % 4 == 0);
        let own = vs[5] & 1 != 0;
        let order: Vec<u32> = match prim[1] >> 8 & 1 {
            0 => (0..prim[2]).collect(),
            _ => {
                let i = &set[&0x780a];
                assert_eq!((i[0], i[1] % 4), (0x780a_0201, 0));
                assert_eq!(i[2], i[1] + prim[2] * 4 - 1);
                (0..prim[2]).map(|n| self.read(i[1] + n * 4)).collect()
            }
        };
        let blind = self.fault == Some(Fault::InOrder);
        let size = ((set[&0x7830][1] >> 16 & 0x1ff) as usize + 1) * 16;
        let mut fetched: HashMap<u32, Vec<u32>> = HashMap::default();
        for (n, &which) in (0..).zip(&order) {
            if fetched.contains_key(&which) {
                continue;
            }
            let at = from.wrapping_add(if blind { n } else { which }.wrapping_mul(pitch));
            let mut c = Vec::new();
            for e in ve[1..].chunks(2) {
                assert_eq!(e[0] >> 25, 1);
                c.extend(self.element(e, at, end, own));
            }
            assert!(c.len() <= size);
            fetched.insert(which, c);
        }
        if own {
            // Those that are new, by twos, and some of them alone.
            let mut new: Vec<u32> = Vec::new();
            for &n in &order {
                if !new.contains(&n) {
                    new.push(n);
                }
            }
            let mut rest = &new[..];
            while !rest.is_empty() {
                let one = vs[2] >> 31 != 0 || rest.len() == 1 || rest.len() % 5 == 3;
                let (now, more) = rest.split_at(if one { 1 } else { 2 });
                rest = more;
                self.corners_thread(set, state, now, &mut fetched, size)?;
            }
        }
        let bits = |n: &u32| fetched[n].iter().map(|v| f32::from_bits(*v)).collect();
        Some(order.iter().map(bits).collect())
    }

    /// One element of a vertex that begins at `at`: four numbers.
    fn element(&mut self, e: &[u32], at: u32, end: u32, own: bool) -> [u32; 4] {
        let at = at.wrapping_add(e[0] & 0x7ff);
        let (many, bytes) = match e[0] >> 16 & 0x1ff {
            0 => (4, false),
            0x40 => (3, false),
            0x85 => (2, false),
            0xd8 => (1, false),
            0xc7 => (4, true),
            0x193 => (3, true),
            0x106 => (2, true),
            0x140 => (1, true),
            other => panic!("format {other:#x}"),
        };
        assert!(own || many == 4 && !bytes);
        assert_eq!(at % 4, 0);
        core::array::from_fn(|n| match e[1] >> (28 - n * 4) & 7 {
            1 => {
                assert!(n < many, "a part that does not exist");
                let last = if bytes { n as u32 } else { n as u32 * 4 + 3 };
                if at + last > end && self.fault == Some(Fault::InOrder) {
                    return 0;
                }
                if at.checked_add(last).is_none_or(|last| last > end) {
                    // Only a program's own numbers may say so.
                    assert!(end > apps::SHARED_AT, "past the last vertex");
                    return 0;
                }
                if bytes {
                    let turned = self.fault == Some(Fault::Bytes) && many == 4;
                    let n = if turned { n ^ 2 } else { n };
                    let v = self.read(at) >> (n * 8) & 255;
                    (v as f32 / 255.0).to_bits()
                } else {
                    let (at, v) = (at + n as u32 * 4, self.read(at + n as u32 * 4));
                    if let Some(all) = &mut self.fetched {
                        all.push((at, v));
                    }
                    v
                }
            }
            2 => 0,
            3 => 1f32.to_bits(),
            other => panic!("part {other}"),
        })
    }

    /// A thread for one or two corners. What it writes takes the place of
    /// what was fetched for them.
    fn corners_thread(
        &mut self,
        set: &HashMap<u32, Vec<u32>>,
        state: u32,
        now: &[u32],
        all: &mut HashMap<u32, Vec<u32>>,
        size: usize,
    ) -> Option<()> {
        let vs = &set[&0x7810];
        let mut code: Vec<u32> = Vec::new();
        while code.len() < 8 * 1024 && !code.ends_with(&[0; 32]) {
            code.push(self.read(state + vs[1] + code.len() as u32 * 4));
        }
        // No sampler, no scratch, the usual numbers.
        let surfaces = vs[2] >> 18 & 255;
        assert_eq!(vs[2] & !(1 << 31), surfaces << 18);
        assert_eq!(vs[3], 0);
        let given = &all[&now[0]];
        let elements = given.len() / 4;
        assert_eq!(vs[4], 1 << 20 | (elements as u32).div_ceil(2) << 11);
        let table = match self.fault {
            // Its own lists come after the textures: there they are others.
            Some(Fault::Theirs) => 0x782a,
            _ => 0x7826,
        };
        let table = state + set[&table][1];
        let mut r = [[0x7fc0_dead; 8]; 128];
        let two = now.len() == 2;
        let handles = [64, if two { 96 } else { 64 }];
        r[0] = eu::tests::vertices::own(handles);
        for n in 0..elements {
            for (half, which) in now.iter().enumerate() {
                let from = &all[which][n * 4..][..4];
                r[1 + n][half * 4..][..4].copy_from_slice(from);
            }
        }
        let broken = self.fault == Some(Fault::Functions);
        let good = self.fault != Some(Fault::Whole);
        let rough = if broken { -1.0 } else { self.rough };
        let mut look = |ask| match ask {
            eu::tests::Ask::Entry(surface, n) => {
                assert!((1..surfaces).contains(&surface));
                if self.fault == Some(Fault::Theirs) {
                    return [0x3f00_0000; 4];
                }
                let l = self.list(state, table + surface * 4);
                self.entry(&l, n)
            }
            _ => panic!("a texture for corners"),
        };
        let registers = 1 + elements.next_multiple_of(2);
        let started = if two { 0xff } else { 0x0f };
        let how = (rough, good);
        let ran = eu::tests::vertices::places(&code, &mut r, registers, started, how, &mut look);
        let jumps = code.chunks(4).any(|w| w[0] & 127 == 0x20);
        let ends = match self.fault {
            Some(Fault::Loops) => !jumps,
            Some(Fault::Corners) => false,
            _ => true,
        };
        let written = ran.filter(|_| ends)?;
        for (handle, at, v) in written {
            assert!(at < size, "past its place");
            let which = now[(handle as usize - 64) / 32];
            let to = all.get_mut(&which).unwrap();
            if to.len() <= at {
                to.resize(at + 1, 0x7fc0_dead);
            }
            to[at] = v;
        }
        if two && self.fault == Some(Fault::Twice) {
            let first = all[&now[0]].clone();
            all.insert(now[1], first);
        }
        Some(())
    }

    /// Texture `n` of a draw: the words of its sampler and its surface.
    fn sampled(&mut self, set: &HashMap<u32, Vec<u32>>, state: u32, n: u32) -> Sampled {
        let samplers = set[&0x782f][1];
        let table = set[&0x782a][1];
        assert!(samplers % 32 == 0 && table % 32 == 0);
        let sampler: [u32; 4] =
            core::array::from_fn(|i| self.read(state + samplers + n * 16 + i as u32 * 4));
        let entry = self.read(state + table + 4 + n * 4);
        assert!(entry != 0 && entry % 32 == 0);
        let s: [u32; 8] = core::array::from_fn(|i| self.read(state + entry + i as u32 * 4));
        // On, no shadows, no bias; the border's place is no binding's.
        let (small, large) = (sampler[0] >> 14 & 7, sampler[0] >> 17 & 7);
        let (mip, preclamp) = (sampler[0] >> 20 & 3, sampler[0] >> 28 & 1);
        assert_eq!(
            sampler[0],
            preclamp << 28 | mip << 20 | large << 17 | small << 14
        );
        assert!(small <= 1 && large <= 1 && mip != 2);
        match preclamp {
            0 => assert!(sampler[1] == 0 && small == large && mip == 0),
            _ => assert_eq!(sampler[1], 14 << 16),
        }
        let border = sampler[2];
        assert!(border % 32 == 0 && !(table..table + 64).contains(&border));
        assert!((0..4).all(|i| self.read(state + border + i * 4) == 0));
        assert_eq!(sampler[3] & !(63 << 13 | 0x1ff), 0);
        // Two directions or a cube, whole texels, nothing special.
        let cube = s[0] >> 29 == 3;
        assert!(cube || s[0] >> 29 == 1);
        assert_eq!([s[4], s[6], s[7]], [0; 3]);
        let levels = s[5] + 1;
        let (w, h) = ((s[2] & 0x3fff) + 1, (s[2] >> 16) + 1);
        assert!(levels <= 32 - w.max(h).leading_zeros() && (!cube || w == h));
        let (each, tight) = (s[0] >> 16 & 3, s[0] >> 10 & 1);
        let faces = if cube { 63 } else { 0 };
        // Depths: in tiles, across first.
        let deep = s[0] >> 18 & 0x1ff == 0xd8;
        let tiled = s[0] >> 13 & 3 == 3;
        assert!(tiled || s[0] >> 13 & 3 == 0 && !deep);
        assert!(!tiled || (s[3] + 1) % 128 == 0 && s[1] % PAGE == 0 && levels == 1);
        let known = 0x1ff << 18 | 1 << 16 | 3 << 13;
        assert_eq!(s[0] & !known, s[0] >> 29 << 29 | tight << 10 | faces);
        assert!(each == 1 || levels == 1 && !cube, "levels every 4 lines");
        let pitch = s[3] + 1;
        assert!(w * 4 <= pitch && pitch % 64 == 0 && s[1] % 64 == 0);
        // The distance of two sides (volume 1 part 1, "ARYSPC"): there is
        // room for all levels, or for the first alone.
        let high = |level: u32| (h >> level).max(1).next_multiple_of(4);
        let apart = match (tight, self.fault) {
            (1, _) => {
                assert_eq!(levels, 1);
                high(0)
            }
            (_, Some(Fault::Closer)) => high(0) + high(1) + 11 * 4,
            _ => high(0) + high(1) + 12 * 4,
        };
        let apart = self.sides.get(&n).copied().unwrap_or(apart);
        let t = Sampled {
            at: s[1],
            size: [w, h],
            pitch,
            format: s[0] >> 18 & 0x1ff,
            linear: [large == 1, small == 1],
            wrap: [sampler[3] >> 6 & 7, sampler[3] >> 3 & 7],
            round: match sampler[3] >> 13 {
                0 => [false; 2],
                0b10_1010 => [true, false],
                0b01_0101 => [false, true],
                63 => [true; 2],
                other => panic!("rounding {other:#x}"),
            },
            levels,
            tiles: (tiled && self.fault != Some(Fault::Flat)).then_some(self.turned),
            mip,
            cube: cube.then_some(apart),
        };
        assert_eq!(cube, sampler[3] & 0x1ff == 0o333, "past the edges");
        // All the card may touch leads somewhere: whole blocks of 4 x 2.
        for level in 0..levels {
            let ([w, h], side) = (t.level(level), if cube { 5 } else { 0 });
            let (w, h) = (w.next_multiple_of(4), h.next_multiple_of(2));
            if self.fault != Some(Fault::Closer) {
                self.read(t.texel(side, level, w - 1, h - 1));
            }
            assert!(
                t.tiles.is_some()
                    || t.texel(0, level, w - 1, 0) < s[1] + pitch * (t.top(level) + 1)
            );
        }
        t
    }

    /// Uniform numbers: a list of words, or of four each.
    fn list(&mut self, state: u32, table: u32) -> List {
        let entry = self.read(table);
        assert!(entry != 0 && entry % 32 == 0);
        let s: [u32; 8] = core::array::from_fn(|i| self.read(state + entry + i as u32 * 4));
        let each = (s[3] & 0x3ffff) + 1;
        let format = match each {
            4 => 0xd7,
            16 => 0x02,
            other => panic!("{other} bytes each"),
        };
        assert_eq!(s[0], 4 << 29 | format << 18);
        assert_eq!([s[4], s[5], s[6], s[7]], [0; 4]);
        assert!(s[1] % 16 == 0 && s[2] & !(0x3fff << 16 | 127) == 0);
        let last = s[2] & 127 | (s[2] >> 16) << 7 | (s[3] >> 21) << 21;
        List {
            at: s[1],
            each,
            count: last + 1,
        }
    }
    fn entry(&mut self, l: &List, n: u32) -> [u32; 4] {
        let mut v = [0; 4];
        if n >= l.count && self.fault == Some(Fault::PastTheEnd) {
            v[0] = 1f32.to_bits();
        }
        if n < l.count {
            for (i, v) in v.iter_mut().enumerate().take(l.each as usize / 4) {
                *v = self.kept_word(l.at + n * l.each + i as u32 * 4);
            }
        }
        if l.each == 4 {
            // What the format does not have.
            v[3] = 1;
        }
        v
    }
    /// A word through the sampler's cache.
    fn kept_word(&mut self, at: u32) -> u32 {
        match self.texels.get(&at) {
            Some(&v) => v,
            None => {
                let v = self.read(at);
                self.texels.insert(at, v);
                v
            }
        }
    }

    /// The pseudocode of volume 4 part 1, 2.2.1.5.
    fn look_up(&mut self, t: &Sampled, place: [f32; 3], lod: f32) -> [f32; 4] {
        let last = (t.levels - 1) as f32;
        let lod = match self.fault {
            Some(Fault::Level) => 0.0,
            _ => (lod.clamp(-16.0, 14.0) * 256.0).round() / 256.0,
        };
        // What is no number is as good as none.
        let small = lod > 0.0;
        if !small || t.mip == 0 {
            return self.one_level(t, place, 0, small);
        }
        let lod = lod.min(last);
        if t.mip == 1 {
            return self.one_level(t, place, (lod + 0.5).floor().min(last) as u32, small);
        }
        let (low, part) = (lod.floor(), lod.fract());
        let one = self.one_level(t, place, low as u32, small);
        if part == 0.0 {
            return one;
        }
        let two = self.one_level(t, place, low as u32 + 1, small);
        core::array::from_fn(|n| one[n] * (1.0 - part) + two[n] * part)
    }

    fn one_level(&mut self, t: &Sampled, place: [f32; 3], level: u32, small: bool) -> [f32; 4] {
        let (linear, round) = (t.linear[usize::from(small)], t.round[usize::from(small)]);
        let size = t.level(level);
        let (side, place) = match t.cube {
            Some(_) => {
                let (side, u, v) = facing(place);
                (side, [u, v].map(|v| (v + 1.0) / 2.0))
            }
            None => (0, [place[0], place[1]].map(f64::from)),
        };
        // In 1/256 of a texel, cut or rounded.
        let fine = self.fine.unwrap_or(256.0);
        let half = if linear { 0.5 } else { 0.0 };
        let at = [0, 1].map(|n| {
            let v = place[n] * f64::from(size[n]) - half;
            let v = v * fine;
            (if round { (v + 0.5).floor() } else { v.floor() }) / fine
        });
        let mut sum = [0.0; 4];
        for n in 0..4 {
            let step = [n & 1, n >> 1].map(|s| s as i64);
            let mut share = 1.0;
            let mut texel = [0; 2];
            let mut out = [0i64; 2];
            for k in 0..2 {
                let (first, size) = (at[k].floor(), i64::from(size[k]));
                let part = if linear && !self.blunt {
                    at[k] - first
                } else {
                    0.0
                };
                share *= if step[k] == 1 { part } else { 1.0 - part };
                let i = first as i64 + step[k];
                texel[k] = match t.wrap[k] {
                    0 => i.rem_euclid(size),
                    1 if i.div_euclid(size) % 2 != 0 => size - 1 - i.rem_euclid(size),
                    1 => i.rem_euclid(size),
                    2 => i.clamp(0, size - 1),
                    3 => {
                        out[k] = i - i.clamp(0, size - 1);
                        i.clamp(0, size - 1)
                    }
                    other => panic!("mode {other}"),
                } as u32;
            }
            if share == 0.0 {
                continue;
            }
            let mut which = (side, texel[0], texel[1]);
            if out != [0, 0] {
                // Past a corner there is none: any that is near.
                if out[0] != 0 {
                    out[1] = 0;
                }
                which = next_side(side, texel, out, size[0]);
            }
            let side = match (self.fault, which.0) {
                (Some(Fault::Swapped), 2) => 3,
                (Some(Fault::Swapped), 3) => 2,
                (_, side) => side,
            };
            let v = self.kept_word(t.texel(side, level, which.1, which.2));
            if t.format == 0xd8 {
                sum[0] += share * f64::from(f32::from_bits(v));
                sum[3] += share;
                continue;
            }
            let shifts = match t.format {
                0xc0 => [16, 8, 0, 24],
                0xc7 => [0, 8, 16, 24],
                other => panic!("format {other:#x}"),
            };
            for (sum, shift) in sum.iter_mut().zip(shifts) {
                *sum += share * f64::from(v >> shift & 255) / 255.0;
            }
        }
        sum.map(|v| v as f32)
    }

    fn primitive(&mut self, set: &HashMap<u32, Vec<u32>>, prim: &[u32]) -> bool {
        if set[&0x7820][4] & 1 != 0 {
            return self.triangles(set, prim);
        }
        // Nothing of a draw with programs may be left on.
        if let Some(test) = set.get(&0x7825).or(self.left.get(&0x7825)) {
            let state = set[&0x6101][3] & !1;
            assert_eq!(self.read(state + test[1] + 8), 0);
        }
        let state = set[&0x6101][3] & !1;
        assert_eq!(set[&0x6101][2], state | 1);
        let mut color = 0;
        for (i, shift) in [16, 8, 0, 24].into_iter().enumerate() {
            let program = state + set[&0x7820][1] + i as u32 * 16;
            assert_eq!(self.read(program), 0x0080_0001);
            let v = f32::from_bits(self.read(program + 12));
            color |= ((v * 255.0).round() as u32) << shift;
        }
        let surface = state + self.read(state + set[&0x782a][1]);
        assert_eq!(self.read(surface), 0x2300_0000);
        let base = self.read(surface + 4);
        let size = self.read(surface + 8);
        let (w, h) = ((size & 0x3fff) + 1, (size >> 16) + 1);
        let pitch = self.read(surface + 12) + 1;
        assert_eq!(set[&0x7900][2], (h - 1) << 16 | (w - 1));
        let corners = set[&0x7808][2];
        let v: Vec<(u32, u32)> = (0..3)
            .map(|i| self.read(corners + i * 8))
            .map(|c| (c & 0xffff, c >> 16))
            .collect();
        let blends = self.read(state + set[&0x7824][1]) >> 31 != 0;
        let triangle = prim[1] == 4;
        let (x1, y1, x2, y2) = if triangle {
            (4, 4, 28, 28)
        } else {
            assert_eq!((prim[1], v[1].0, v[1].1), (15, v[2].0, v[0].1));
            (v[2].0, v[2].1, v[0].0, v[0].1)
        };
        assert!(x2 <= w && y2 <= h);
        for y in y1..y2 {
            for x in x1..x2 {
                if triangle && x + y >= 31 {
                    continue;
                }
                let at = base + y * pitch + x * 4;
                let mut out = color;
                if blends {
                    let under = self.read(at);
                    let a = color >> 24;
                    out = 0;
                    for shift in [0, 8, 16, 24] {
                        let (s, d) = ((color >> shift) & 255, (under >> shift) & 255);
                        out |= ((s * a + d * (255 - a) + 127) / 255) << shift;
                    }
                }
                self.put(at, out);
            }
        }
        if let Some(at) = self.wrong_pixel {
            self.put(at, 0);
        }
        true
    }

    // ---- The CPU's side ----

    fn base(&self, bank: usize) -> u64 {
        match bank.checked_sub(apps::FIRST_BANK) {
            None => BANKS[bank],
            Some(n) => self.owned[n],
        }
    }
    /// The driver may touch a program's memory up to its end only.
    fn lies_in(&self, bank: usize, word: usize) {
        if bank >= apps::FIRST_BANK {
            let (base, many) = (self.base(bank), self.given.len());
            let mut known = self.end_of.get();
            if (known.0, known.1) != (base, many) {
                let mut given = self.given.iter();
                let all = given.find(|g| (g.0..g.1).contains(&base)).unwrap();
                known = (base, many, all.1);
                self.end_of.set(known);
            }
            assert!(base + (word as u64 + 1) * 4 <= known.2, "past the end");
        }
    }
    /// The bank of a program is this memory from now on.
    fn open(&mut self, bank: usize, at: u64) {
        let lines = self.lines.get_mut();
        let pages: Vec<usize> = (lines.0.keys().filter(|k| k.0 == bank).map(|k| k.1)).collect();
        for page in pages {
            let words = page * 1024..(page + 1) * 1024;
            for (word, v) in self.lines.get_mut().remove(bank, words) {
                *self.bank(bank, word as u32) = v;
            }
        }
        self.owned[bank - apps::FIRST_BANK] = at;
    }
    fn bank(&mut self, n: usize, i: u32) -> &mut u32 {
        let p = self.base(n) + u64::from(i / 1024) * 4096;
        &mut self.memory.entry(p).or_insert([0; 1024])[i as usize % 1024]
    }
    fn screen(&mut self, pitch: u32, x: u32, y: u32) -> u32 {
        let at = y * pitch / 4 + x;
        let p = KEPT.0 + u64::from(at / 1024) * 4096;
        self.memory.get(&p).map_or(0, |m| m[at as usize % 1024])
    }
}

impl Sampled {
    fn level(&self, level: u32) -> [u32; 2] {
        self.size.map(|v| (v >> level).max(1))
    }
    /// The first line of a level: the second one is below the first, the
    /// others right of that, one below the other (volume 1 part 1, 6.17).
    fn top(&self, level: u32) -> u32 {
        let high = |l: u32| self.level(l)[1].next_multiple_of(4);
        match level {
            0 => 0,
            _ => high(0) + (2..level).map(high).sum::<u32>(),
        }
    }
    fn texel(&self, side: u32, level: u32, x: u32, y: u32) -> u32 {
        let right = match level {
            0 | 1 => 0,
            _ => self.level(1)[0].next_multiple_of(4),
        };
        if let Some(turned) = self.tiles {
            return self.at + in_tiles(x, y, self.pitch / 128, turned);
        }
        let line = side * self.cube.unwrap_or(0) + self.top(level) + y;
        self.at + line * self.pitch + (right + x) * 4
    }
}

/// The sides of a cube as the figure in volume 1 part 1 has them, seen from
/// outside: what a step right and a step down are.
const FACES: [[[f64; 3]; 3]; 6] = [
    [[1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, -1.0, 0.0]],
    [[-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]],
    [[0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
    [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]],
    [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, -1.0, 0.0]],
    [[0.0, 0.0, -1.0], [-1.0, 0.0, 0.0], [0.0, -1.0, 0.0]],
];
fn along(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|n| a[n] * b[n]).sum()
}
/// The side a direction meets first, and where.
fn facing(d: [f32; 3]) -> (u32, f64, f64) {
    let d = d.map(|v| if v.is_finite() { f64::from(v) } else { 0.0 });
    let far = |n: &usize| along(FACES[*n][0], d);
    let side = (0..6).max_by(|a, b| far(a).total_cmp(&far(b))).unwrap();
    let most = far(&side).max(1e-30);
    let [_, right, down] = FACES[side];
    let part = |to| (along(to, d) / most).clamp(-1.0, 1.0);
    (side as u32, part(right), part(down))
}
/// The texel that comes after the last one (`x`, `y`) in the direction
/// `out`: half a texel round the edge.
fn next_side(side: u32, texel: [u32; 2], out: [i64; 2], size: u32) -> (u32, u32, u32) {
    let [front, right, down] = FACES[side as usize];
    let at = |v: u32| (f64::from(v) + 0.5) / f64::from(size) * 2.0 - 1.0;
    let inner = 1.0 - 1.0 / f64::from(size);
    // At the edge, and as far down its other side as a half.
    let along = |v: u32, out: i64| match out {
        0 => at(v),
        _ => out.signum() as f64,
    };
    let (u, v) = (along(texel[0], out[0]), along(texel[1], out[1]));
    let d: [f64; 3] = core::array::from_fn(|n| front[n] * inner + right[n] * u + down[n] * v);
    let (side, u, v) = facing(d.map(|v| v as f32));
    let whole = |v: f64| (((v + 1.0) / 2.0 * f64::from(size)) as u32).min(size - 1);
    (side, whole(u), whole(v))
}

/// Where a word lies among tiles of 128 bytes by 32 lines, of columns 16
/// bytes wide.
fn in_tiles(x: u32, y: u32, across: u32, turned: bool) -> u32 {
    let tile = y / 32 * across + x * 4 / 128;
    let n = tile * PAGE + (x * 4 % 128 / 16) * 512 + y % 32 * 16 + x * 4 % 16;
    if turned { n ^ (n >> 3 & 64) } else { n }
}

/// BLEND_STATE's first word on a new color and the one that is there.
fn mixed(how: u32, new: [f32; 4], there: u32, given: [f32; 4]) -> [f32; 4] {
    let old = [16, 8, 0, 24].map(|s| (there >> s & 255) as f32 / 255.0);
    let factor = |f: u32, n: usize| match f {
        1 => 1.0,
        2 => new[n],
        3 => new[3],
        4 => old[3],
        5 => old[n],
        6 if n == 3 => 1.0,
        6 => new[3].min(1.0 - old[3]),
        7 => given[n],
        8 => given[3],
        0x17 => 1.0 - given[n],
        0x18 => 1.0 - given[3],
        0x11 => 0.0,
        0x12 => 1.0 - new[n],
        0x13 => 1.0 - new[3],
        0x14 => 1.0 - old[3],
        0x15 => 1.0 - old[n],
        other => panic!("factor {other:#x}"),
    };
    // Without this the opacity would go by the colors' bits.
    assert!(how >> 30 & 1 != 0);
    core::array::from_fn(|n| {
        let (from, to, sum) = match n {
            3 => (how >> 20 & 31, how >> 15 & 31, how >> 26 & 7),
            _ => (how >> 5 & 31, how & 31, how >> 11 & 7),
        };
        // The manual has no factors of a color for the opacity here.
        assert!(n != 3 || ![from, to].iter().any(|f| matches!(f & 15, 2 | 5 | 7)));
        let (a, b) = (new[n] * factor(from, n), old[n] * factor(to, n));
        let v = match sum {
            0 => a + b,
            1 => a - b,
            2 => b - a,
            other => panic!("sum {other}"),
        };
        v.clamp(0.0, 1.0)
    })
}

impl Card {
    fn was_sent(&self, words: [u32; 3]) {
        let all = words.iter().fold(self.sent.get(), |all, &w| {
            (all.rotate_left(7) ^ u64::from(w)).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ all >> 41
        });
        self.sent.set(all | 1 << 63);
    }

    /// Registers of `SETTINGS` that do not say what was written.
    fn silent(&self, r: u32) -> bool {
        self.stuck.contains(&r) || matches!(r, 0x209c | 0x20c0)
    }
}

impl Io for Card {
    fn hands_off(&self) -> bool {
        self.hands_off
    }
    fn reg(&self, r: u32) -> u32 {
        if let (Some(all), true) = (&mut *self.looked.borrow_mut(), self.restarts.is_empty()) {
            all.push(r);
        }
        // The engines' own registers say nothing while they sleep.
        let engine = matches!(r, 0x2000..0xa000 | 0x1_2000..0x1_3000 | 0x2_2000..0x2_3000);
        if engine && self.regs.get(&AWAKE).is_none_or(|&a| a == 0) {
            return 0;
        }
        if self.half_set {
            self.sleeps.update(|n| n + 1);
        }
        if r == 0x22ac {
            return u32::from(!self.woken || self.dozes);
        }
        self.regs.get(&r).copied().unwrap_or(0)
    }
    fn write(&mut self, r: u32, v: u32) {
        self.writes += 1;
        self.was_sent([u32::MAX, r, v]);
        if self.stuck.contains(&r) {
            return;
        }
        let masked = |old: u32| old & !(v >> 16) | v & (v >> 16);
        let value = match r {
            WAKE => {
                let v = masked(self.reg(r));
                self.dropped += usize::from(v == 0 && self.busy.is_some());
                self.regs.insert(AWAKE, v);
                v
            }
            0x209c | 0x2_209c => {
                let v = masked(self.reg(r)) & STOP;
                let idle = if self.busy == Some(r - MODE) { 0 } else { IDLE };
                if v != 0 { STOP | idle } else { 0 }
            }
            0x2050 => {
                let v = masked(self.reg(r)) & 1;
                self.woken &= v != 0;
                v
            }
            0x2700 => {
                self.woken = self.reg(0x2050) & 1 != 0;
                v
            }
            0x229c | 0x1_229c | 0x2_229c => masked(self.reg(r)) & 512,
            // The speed: awake, never beyond the steady one, nothing else
            // in it.
            0xa008 => {
                let can = self.reg(0x14_5998);
                assert!(self.reg(AWAKE) & 1 != 0 && v & 0x1ff_ffff == 0);
                assert!((can >> 16 & 255..=can >> 8 & 255).contains(&(v >> 25)));
                let deaf = match self.fault {
                    Some(Fault::Lazy) => true,
                    Some(Fault::Closed) => self.reg(0xa024) & 1 << 7 == 0,
                    _ => false,
                };
                if !deaf {
                    self.regs.insert(0xa01c, v >> 25 << 8);
                }
                v
            }
            0xa024 => {
                // Nobody answers an interrupt.
                assert_eq!((self.reg(0xa168), self.reg(0x4_402c)), (u32::MAX, 0));
                v
            }
            0x20a0 | 0x2090 | 0x7000 | 0x7010 | 0x9030 | 0x9400 | 0x9404 | 0x7004 | 0xb01c
            | 0xb030 | 0xb034 | 0xe4f4 | 0xf4f4 => {
                // "GFX pipeline must be idle" (volume 1 part 3, 1.1.10.7).
                assert_eq!(self.reg(DRAW.base + MODE), STOP | IDLE);
                assert_eq!(self.reg(DRAW.base + CTL) & 1, 0);
                self.set += 1;
                match r {
                    0x2090 | 0x7000 | 0x7004 | 0x7010 | 0xe4f4 | 0xf4f4 => masked(self.reg(r)),
                    _ => v,
                }
            }
            0x2228 | 0x1_2228 | 0x2_2228 => {
                // After what it needs, and with the engine off.
                assert_eq!(self.reg(r - 8), u32::MAX);
                assert_eq!(self.reg(r - 0x228 + CTL) & 1, 0);
                if self.takes[1] {
                    self.loaded.insert(r - 0x228, v);
                }
                v
            }
            0x203c | 0x2_203c => {
                if self.forgets && v != 0 {
                    self.loaded.remove(&(r - CTL));
                }
                v
            }
            0x20c0 | 0x2_20c0 => {
                assert_eq!(self.reg(r - INSTPM + MODE), STOP | IDLE);
                let may_sleep = usize::from(r == 0x20c0 && !self.woken);
                self.sleeps.update(|n| n + may_sleep);
                if v & FORGET != 0 && !self.remembers {
                    self.looked_up.borrow_mut().clear();
                }
                0
            }
            RESTART => {
                self.restarts.push(v);
                // The manual does not say that they stay.
                self.regs.retain(|r, _| SETTINGS.iter().all(|s| s.at != *r));
                for ring in [COPY, DRAW] {
                    if v != EVERY && (v != ring.domain || self.stubborn) {
                        continue;
                    }
                    self.busy = self.busy.filter(|&b| b != ring.base);
                    for r in [TAIL, HEAD, START, CTL, MODE] {
                        self.regs.insert(ring.base + r, 0);
                    }
                }
                0
            }
            _ => v,
        };
        self.regs.insert(r, value);
        let is = |r: u32| self.regs.get(&r).copied().unwrap_or(0);
        let half = |ring: Ring| {
            is(ring.base + CTL) & 1 == 0 && is(ring.base + HEAD) != is(ring.base + TAIL)
        };
        let stopped = |tail: u32| is(tail - TAIL + MODE) & STOP != 0;
        let stopped = matches!(r, 0x2030 | 0x2_2030) && stopped(r);
        self.half_set = half(COPY) || half(DRAW) && is(0x2050) & 1 == 0;
        match r {
            // A stopped engine does not look.
            _ if stopped => {}
            0x2_2030 if v != 0 => self.ring(COPY.base, COPY.status_at, v),
            0x2030 if v != 0 => self.ring(DRAW.base, DRAW.status_at, v),
            _ => {}
        }
    }
    fn now(&self) -> u64 {
        self.time.set(self.time.get() + 10);
        self.time.get()
    }
    fn meanwhile(&mut self) {
        if let Some((x, y)) = self.moves.pop() {
            move_pointer(self, x, y).unwrap();
        }
    }
    fn failed(&self, engine: &'static str, why: &'static str) {
        self.failures.borrow_mut().push((engine, why));
        self.looked.borrow_mut().get_or_insert_default();
    }
    fn found(&self, what: Found, v: u32) {
        self.found.borrow_mut().push((what, v));
    }
    fn tell(&self, step: Step, what: core::fmt::Arguments) {
        self.told.borrow_mut().push(Told {
            step,
            line: what.to_string(),
            restarts: self.restarts.len(),
        });
    }
    fn store(&mut self, page: usize, word: usize, v: u32) {
        self.cached.insert((page, word), v);
    }
    fn load(&self, page: usize, word: usize) -> u32 {
        self.memory.get(&(place(page))).map_or(0, |m| m[word])
    }
    fn publish(&mut self, page: usize, words: usize) {
        for w in 0..words {
            if let Some(v) = self.cached.remove(&(page, w)) {
                self.was_sent([page as u32, w as u32, v]);
                let m = self.memory.entry(place(page));
                m.or_insert([0; 1024])[w] = v;
            }
        }
    }
    fn flush(&mut self, bank: usize, pitch: u32, r: Rect) {
        self.flushed.push((bank, r));
        self.was_sent([bank as u32, corner(r.x, r.y), corner(r.w, r.h)]);
        if bank >= apps::FIRST_BANK {
            self.skipped += 1;
            if self.skips.is_some_and(|(first, every)| {
                self.skipped > first && (self.skipped - 1 - first) % every == 0
            }) {
                return;
            }
        }
        if self.lines.get_mut().0.is_empty() {
            return;
        }
        for y in r.y..r.y + r.h {
            let from = (y * pitch / 4 + r.x) as usize;
            let words = from..from + r.w as usize;
            for (word, v) in self.lines.get_mut().remove(bank, words) {
                *self.bank(bank, word as u32) = v;
            }
        }
    }
    fn depths(&mut self, pages: usize) -> Option<u32> {
        assert!(pages <= apps::MOST_DEPTHS);
        Some(DEPTHS_AT as u32)
    }
    fn poke(&mut self, bank: usize, word: usize, v: u32) {
        self.lies_in(bank, word);
        self.lines.get_mut().insert((bank, word), (v, true));
    }
    fn peek(&self, bank: usize, word: usize) -> u32 {
        self.lies_in(bank, word);
        let mut lines = self.lines.borrow_mut();
        let line = &mut lines.page(bank, word)[word % 1024];
        let there = || {
            let page = self.base(bank) + word as u64 / 1024 * 4096;
            self.memory.get(&page).map_or(0, |m| m[word % 1024])
        };
        line.get_or_insert_with(|| (there(), false)).0
    }
}

/// Card address of one of the driver's pages.
fn place(page: usize) -> u64 {
    for (first, at) in [
        (apps::DEPTHS, DEPTHS_AT),
        (apps::WORK, WORK_AT),
        (apps::SPACES, SPACES_AT),
    ] {
        if page >= first {
            return at + (page - first) as u64 * 4096;
        }
    }
    match page.checked_sub(PAGES) {
        None => OURS + page as u64 * 4096,
        Some(page) => PICTURES + page as u64 * 4096,
    }
}

fn start(c: &mut Card) -> Engine {
    let e = Engine::start(c, OURS).unwrap();
    assert_eq!(e.draws, Ok(()));
    e
}
fn card() -> Card {
    Card::new(800, 600, 3200)
}
fn nothing_private(c: &Card) {
    for base in [0x229c, 0x1_229c, 0x2_229c] {
        assert_eq!(c.regs[&base], 0);
    }
}
/// So many times 50 MHz, as they are asked for and as the card says them.
fn speed(n: u32) -> u32 {
    n << 25
}
fn runs(n: u32) -> u32 {
    n << 8
}
/// From 350 to 1100 MHz.
const LIMITS: u32 = 0x1607_0000;
/// For pixels, for corners, and the places for those.
fn threads_of(list: &[Vec<u32>]) -> [u32; 3] {
    let of = |op: u32, n: usize| list.iter().rfind(|w| w[0] >> 16 == op).unwrap()[n];
    let [pixels, corners] = [of(0x7820, 4) >> 24, of(0x7810, 5) >> 25];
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
fn dot(n: usize, x: u32, y: u32) -> u32 {
    0xff00_0000 | (n as u32 + 1) << 20 | (x * 7 + y * 131) & 0xf_ffff
}

#[test]
fn every_size_copies_blends_and_fills_exactly() {
    for (w, h, pitch) in [
        (800, 600, 3200),
        (1366, 768, 5504),
        (1920, 1080, 7680),
        (2560, 1440, 10240),
    ] {
        let mut c = Card::new(w, h, pitch);
        let mut e = start(&mut c);
        c.give(&mut e, w, h);
        let screen = Surface::new(0, w, h, pitch).unwrap();
        for y in 0..h {
            for x in 0..w {
                *c.bank(0, y * w + x) = dot(0, x, y);
                *c.bank(1, y * w + x) = dot(1, x, y);
            }
        }
        // A window from the layer, a tint across its edge, all presented.
        let from = Rect {
            x: 11,
            y: 3,
            w: 301,
            h: 200,
        };
        let (x0, y0) = (w - 301, h - 200);
        e.compose(&mut c, screen, from, x0, y0).unwrap();
        let glass = Rect {
            x: x0 - 9,
            y: y0 - 5,
            w: 40,
            h: 50,
        };
        e.blend(&mut c, screen, glass, 0x4020_80f0).unwrap();
        e.present(&mut c, screen, all(screen)).unwrap();
        for y in 0..h {
            for x in 0..w {
                let mut want = dot(0, x, y);
                if x >= x0 && y >= y0 {
                    want = dot(1, x - x0 + 11, y - y0 + 3);
                }
                if x >= glass.x && x < glass.x + 40 && y >= glass.y && y < glass.y + 50 {
                    let mix = |s: u32| {
                        ((((0x20_80f0 >> s) & 255) * 0x40 + ((want >> s) & 255) * 191 + 127) / 255)
                            << s
                    };
                    want = mix(0) | mix(8) | mix(16);
                } else {
                    want &= 0xff_ffff;
                }
                assert_eq!(
                    c.screen(pitch, x, y) & 0xff_ffff,
                    want,
                    "{w}x{h} at {x},{y}"
                );
            }
        }
        e.fill(&mut c, 1024, 200, 256, 0xff12_3456).unwrap();
        for i in 0..256 * 256 {
            let want = if i % 256 < 200 { 0xff12_3456 } else { 0 };
            assert_eq!(*c.bank(2, i), want);
        }
        assert_eq!(c.stopped, 0, "the card stayed within its memory");
        assert_eq!(c.reg(AWAKE), 0, "asleep between jobs");
    }
}

#[test]
fn flushes_around_each_job_cover_what_it_touches() {
    let mut c = Card::new(800, 600, 3200);
    let mut e = start(&mut c);
    c.give(&mut e, 800, 600);
    let screen = Surface::new(0, 800, 600, 3200).unwrap();
    let r = Rect {
        x: 1,
        y: 2,
        w: 30,
        h: 40,
    };
    let to = Rect {
        x: 100,
        y: 200,
        ..r
    };
    e.present(&mut c, screen, r).unwrap();
    assert_eq!(std::mem::take(&mut c.flushed), [(0, r)]);
    e.compose(&mut c, screen, r, 100, 200).unwrap();
    assert_eq!(std::mem::take(&mut c.flushed), [(1, r), (0, to), (0, to)]);
    e.blend(&mut c, screen, r, 0x8000_0000).unwrap();
    assert_eq!(std::mem::take(&mut c.flushed), [(0, r), (0, r)]);
}

#[test]
fn refuses_what_lies_outside() {
    let mut c = Card::new(800, 600, 3200);
    let mut e = start(&mut c);
    let screen = Surface::new(0, 800, 600, 3200).unwrap();
    assert!(
        e.present(&mut c, screen, all(screen)).is_err(),
        "no banks yet"
    );
    c.give(&mut e, 800, 600);
    let jobs = c.jobs;
    let r = Rect {
        x: 700,
        y: 500,
        w: 100,
        h: 100,
    };
    for bad in [
        Rect { x: 701, ..r },
        Rect { y: 501, ..r },
        Rect { w: 0, ..r },
        Rect { x: u32::MAX, ..r },
    ] {
        assert!(e.blend(&mut c, screen, bad, 0x80ff_ffff).is_err());
        assert!(e.compose(&mut c, screen, bad, 0, 0).is_err());
    }
    assert!(e.compose(&mut c, screen, r, 701, 0).is_err());
    for (w, h) in [(257, 1), (1, 257), (0, 1)] {
        assert!(e.fill(&mut c, 1024, w, h, RED).is_err());
    }
    let larger = Surface::new(0, 1024, 768, 4096).unwrap();
    assert!(
        e.present(&mut c, larger, r).is_err(),
        "larger than its bank"
    );
    assert_eq!(c.jobs, jobs);
    e.blend(&mut c, screen, r, 0x80ff_ffff).unwrap();
    for (w, h, pitch) in [
        (0, 1, 4),
        (8192, 1, 32768),
        (8, 8, 30),
        (8, 8, 34),
        (8, 8192, 32),
    ] {
        assert_eq!(Surface::new(0, w, h, pitch), None);
    }
    assert_eq!(Surface::new(4, 8, 8, 32), None);
    assert_eq!(Surface::new(END - 4096, 1024, 2, 4096), None);
}

#[test]
fn detached_banks_are_out_of_reach() {
    let mut c = Card::new(800, 600, 3200);
    let mut e = start(&mut c);
    let screen = Surface::new(0, 800, 600, 3200).unwrap();
    for _ in 0..3 {
        c.give(&mut e, 800, 600);
        assert!(e.attach(&mut c, 0, BANKS[0], 4096).is_err(), "twice");
        e.present(&mut c, screen, all(screen)).unwrap();
        e.detach(&mut c);
        assert!(e.present(&mut c, screen, all(screen)).is_err());
        for n in 0..3 {
            let first = c.reg(GTT + bank(n) / PAGE * 4);
            assert_eq!(first, (OURS as u32 + SCRATCH as u32 * PAGE) | 1);
        }
    }
}

#[test]
fn a_new_driver_takes_over_from_a_dead_one() {
    let mut c = Card::new(800, 600, 3200);
    let mut e = start(&mut c);
    c.give(&mut e, 800, 600);
    // Died in the middle of a job: awake, the ring on, old addresses.
    c.regs
        .extend([(WAKE, 1), (AWAKE, 1), (0x2_203c, 1), (0x2_2030, 48)]);
    c.given.truncate(1);
    let mut e = start(&mut c);
    c.give(&mut e, 800, 600);
    let screen = Surface::new(0, 800, 600, 3200).unwrap();
    e.present(&mut c, screen, all(screen)).unwrap();
    assert_eq!((c.stopped, c.reg(AWAKE)), (0, 1), "an inherited wake stays");
}

#[test]
fn tests_decide_what_is_offered() {
    // Wrong pixels inside, on the edge and outside the copied square.
    for at in [0, 4 * 132, 4 * 1023] {
        let mut c = Card::new(800, 600, 3200);
        c.wrong_pixel = Some(own(TARGET) + at);
        assert_eq!(
            Engine::start(&mut c, OURS).err(),
            Some("the copy test has wrong pixels")
        );
    }
    let mut c = Card::new(800, 600, 3200);
    c.hang = Some(COPY.base);
    assert_eq!(
        Engine::start(&mut c, OURS).err(),
        Some("the engine did not finish in time")
    );
    assert_eq!((c.reg(AWAKE), c.reg(0x2_203c)), (0, 0));
    // Only the render engine fails: copies still work.
    let mut c = Card::new(800, 600, 3200);
    c.hang = Some(DRAW.base);
    let mut e = Engine::start(&mut c, OURS).unwrap();
    assert!(e.draws.is_err());
    c.give(&mut e, 800, 600);
    let screen = Surface::new(0, 800, 600, 3200).unwrap();
    e.present(&mut c, screen, all(screen)).unwrap();
}

#[test]
fn nothing_is_sent_after_a_failure() {
    let mut c = Card::new(800, 600, 3200);
    let mut e = start(&mut c);
    c.give(&mut e, 800, 600);
    let screen = Surface::new(0, 800, 600, 3200).unwrap();
    c.hang = Some(COPY.base);
    assert!(e.present(&mut c, screen, all(screen)).is_err());
    c.hang = None;
    let jobs = c.jobs;
    assert!(e.present(&mut c, screen, all(screen)).is_err());
    assert_eq!((c.jobs, c.reg(AWAKE)), (jobs, 0));
}

/// The steps against a card that waits for ever are taken, but one that
/// never says its engine is awake still draws, and the log says so.
#[test]
fn a_drowsy_engine_still_draws() {
    let mut c = Card::new(800, 600, 3200);
    c.dozes = true;
    let mut e = start(&mut c);
    c.give(&mut e, 800, 600);
    let screen = Surface::new(0, 800, 600, 3200).unwrap();
    e.blend(&mut c, screen, all(screen), 0x8000_0000).unwrap();
    assert!(e.spent[2].to_string().ends_with("; not seen awake 1 times"));
}

#[test]
fn a_card_that_does_not_follow_is_left_alone() {
    let entry = GTT + own(3) / PAGE * 4;
    for r in [WAKE, 0x2_209c, 0x209c, entry, 0x2_2038, 0x4280, 0x2_203c] {
        let mut c = Card::new(800, 600, 3200);
        c.stuck.push(r);
        assert!(Engine::start(&mut c, OURS).is_err(), "{r:#x}");
        assert_eq!(c.jobs, 0, "{r:#x}");
    }
    for (r, v) in [(FIFO, 5), (WAKE, u32::MAX), (0x1_203c, 1), (THREADS, 1)] {
        let mut c = Card::new(800, 600, 3200);
        c.regs.insert(r, v);
        assert!(Engine::start(&mut c, OURS).is_err(), "{r:#x}");
        assert_eq!(c.jobs, 0);
    }
    // Private tables left on: turned off, unless the card keeps them.
    for keeps in [false, true] {
        let mut c = Card::new(800, 600, 3200);
        c.regs.insert(0x2_229c, 512);
        c.stuck.extend(keeps.then_some(0x2_229c));
        assert_eq!(Engine::start(&mut c, OURS).is_err(), keeps);
        assert_eq!(c.jobs == 0, keeps);
    }
    for bad in [0, 5, 1 << 32, 0xffff_f000] {
        assert!(Engine::start(&mut Card::new(800, 600, 3200), bad).is_err());
    }
}

#[test]
fn the_picture_must_survive_the_kernel_taking_over() {
    let len = 5504 * 768;
    let look = |c: &Card, kept: &[(u64, u64)]| picture_is_kept(c, kept, 0, len);
    let mut c = Card::new(1366, 768, 5504);
    assert_eq!(look(&c, &[KEPT]), Ok(0));
    assert!(look(&c, &[]).is_err());
    // The reserved range ends inside the picture, or right after it.
    let end = KEPT.0 + u64::from(len.div_ceil(PAGE)) * 4096;
    assert!(look(&c, &[(KEPT.0, end - 4096)]).is_err());
    assert_eq!(look(&c, &[(KEPT.0, end)]), Ok(128));
    for r in [0x7_0080, 0x7_1280, 0x7_2180] {
        c.regs.insert(r, 0x8000_0027);
        assert!(look(&c, &[KEPT]).is_err(), "{r:#x}");
        c.regs.remove(&r);
    }
    // One page without an entry, or above 4 GiB.
    for v in [0xdb80_1000, 0xdb80_1011, u32::MAX] {
        c.regs.insert(GTT + 4, v);
        assert!(look(&c, &[KEPT]).is_err(), "{v:#x}");
    }
}

#[test]
fn the_pointer_follows_and_leaves() {
    for pipe in PIPES {
        let mut c = Card::new(800, 600, 3200);
        c.regs.remove(&0x7_0180);
        c.regs.insert(0x7_0180 + pipe, 1 << 31);
        let mut e = start(&mut c);
        e.draw_pointer(&mut c, |x, y| (y * 64 + x) as u32);
        for (x, y) in [(5, 6), (799, 599)] {
            move_pointer(&mut c, x, y).unwrap();
            let shown = [POINTER_CTL, POINTER_POS, POINTER_BASE].map(|r| c.reg(r + pipe));
            assert_eq!(shown, [POINTER_ON, y << 16 | x, POINTER_AT]);
        }
        // What the display reads there, and the two pages it reads ahead.
        for i in [0, 1023, 1024, 4095] {
            assert_eq!(c.read(POINTER_AT + i * 4), i);
        }
        let ahead = [4, 5].map(|p| c.reg(GTT + (POINTER_AT / PAGE + p) * 4));
        assert_eq!(ahead, [(OURS as u32 + SCRATCH as u32 * PAGE) | 1; 2]);
        // A new driver finds it on the screen and starts from nothing.
        let len = 3200 * 600;
        assert!(picture_is_kept(&c, &[KEPT], 0, len).is_err());
        hide_pointer(&mut c);
        assert_eq!(c.reg(POINTER_CTL + pipe), 0);
        assert_eq!(picture_is_kept(&c, &[KEPT], 0, len), Ok(0));
        c.stuck.push(POINTER_BASE + pipe);
        assert!(move_pointer(&mut c, 1, 1).is_err());
    }
    // Somebody else's pointer is not touched.
    let mut c = Card::new(800, 600, 3200);
    c.regs
        .extend([(POINTER_CTL, 0x27), (POINTER_BASE, 0x10_0000)]);
    hide_pointer(&mut c);
    assert_eq!(c.reg(POINTER_CTL), 0x27);
}

include!("gen7_program_tests.rs");

#[test]
fn a_3d_test_that_fails_leaves_the_desktop_its_engines() {
    // A picture that is wrong: said so, and all goes on.
    let mut c = Card::new(800, 600, 3200);
    let mut e = start(&mut c);
    let color = own(PAGES + three::CORNERS_FROM + 4) + 120 * 960 + 120 * 4;
    c.wrong_pixel = Some(color);
    let (done, said) = try_3d(&mut c, &mut e);
    assert_eq!((done, e.draws), (Ok(false), Ok(())));
    assert!(said[0].contains("WRONG, 1 pixels"), "{}", said[0]);
    assert!(said[0].contains("at 120,120 00000000"), "{}", said[0]);

    // An engine that does not finish: no more 3D, no more tints.
    let mut c = Card::new(800, 600, 3200);
    let mut e = start(&mut c);
    c.hang = Some(DRAW.base);
    let (done, said) = try_3d(&mut c, &mut e);
    assert!(done.is_err() && e.draws.is_err());
    assert_eq!(said.len(), 1);
    // Copies still work.
    c.give(&mut e, 800, 600);
    let screen = Surface::new(0, 800, 600, 3200).unwrap();
    e.present(&mut c, screen, all(screen)).unwrap();
}

/// The banks of `measure`, as the driver sets them up.
fn measure(c: &mut Card, e: &mut Engine) -> (Done, Vec<String>) {
    for (n, at) in BANKS.into_iter().enumerate().take(2) {
        c.given.push((at, at + speed::BYTES));
        e.attach(c, n, at, speed::BYTES).unwrap();
    }
    let mut said = Vec::new();
    let done = e.measure(c, &mut |line| said.push(line.to_string()));
    e.detach(c);
    c.given.truncate(1);
    println!("{}", said.join("\n"));
    (done, said)
}

#[test]
fn the_shared_cache_is_seen_to_work_or_not() {
    for shares in [true, false] {
        let mut c = Card::new(800, 600, 3200);
        c.shares = shares;
        let mut e = start(&mut c);
        let (done, said) = measure(&mut c, &mut e);
        assert_eq!((done, said.len()), (Ok(()), 7));
        for line in &said[4..] {
            assert_eq!(line.contains(" 0 of "), shares, "{line}");
        }
        assert_eq!(c.stopped, 0);
        assert_eq!(e.spent, [Stages::default(); 4]);
        // Ordinary entries again, and the desktop's work goes on.
        c.give(&mut e, 800, 600);
        assert_eq!(c.reg(GTT + bank(0) / PAGE * 4), BANKS[0] as u32 | 1);
        let screen = Surface::new(0, 800, 600, 3200).unwrap();
        e.present(&mut c, screen, all(screen)).unwrap();
        assert_eq!((e.spent[0].jobs, e.spent[1].jobs), (1, 0));
    }
}

#[test]
fn the_pointer_moves_during_a_job() {
    let mut c = Card::new(800, 600, 3200);
    let mut e = start(&mut c);
    e.draw_pointer(&mut c, |_, _| 1);
    move_pointer(&mut c, 5, 6).unwrap();
    c.moves = vec![(40, 50), (20, 30)];
    // It never ends: the pointer has moved, and the engine is right again.
    assert!(
        e.job(&mut c, DRAW, |e, io| e.endless_draw(io, DRAW))
            .is_err()
    );
    assert!(c.moves.is_empty() && e.works());
    let shown = [POINTER_CTL, POINTER_POS, POINTER_BASE].map(|r| c.reg(r));
    assert_eq!(shown, [POINTER_ON, 50 << 16 | 40, POINTER_AT]);
}

#[test]
fn an_endless_program_is_ended() {
    for stubborn in [false, true] {
        an_endless_program_ends(stubborn);
    }
}
fn an_endless_program_ends(stubborn: bool) {
    let mut c = Card::new(800, 600, 3200);
    c.stubborn = stubborn;
    let mut e = start(&mut c);
    let mut said = Vec::new();
    e.try_endless(&mut c, &mut |line| said.push(line.to_string()));
    println!("{}", said.join("\n"));
    let (one, all_of_them) = (&[COPY.domain, DRAW.domain][..], &[8, EVERY, 2, EVERY][..]);
    assert_eq!(c.restarts, if stubborn { all_of_them } else { one });
    let how = if stubborn {
        "all engines"
    } else {
        "one engine"
    };
    assert!(
        said.len() == 2
            && said
                .iter()
                .all(|l| l.contains("right again") && l.contains(how))
    );
    assert!(e.works() && c.busy.is_none());
    // The time all this may take: the kernel gives the driver half a second.
    c.give(&mut e, 800, 600);
    let screen = Surface::new(0, 800, 600, 3200).unwrap();
    e.blend(&mut c, screen, all(screen), 0x8000_0000).unwrap();
    e.present(&mut c, screen, all(screen)).unwrap();
}

#[test]
fn a_card_that_gets_stuck_again_and_again_is_left_alone() {
    let mut c = Card::new(800, 600, 3200);
    let mut e = start(&mut c);
    c.give(&mut e, 800, 600);
    let screen = Surface::new(0, 800, 600, 3200).unwrap();
    for n in 1..=RESTARTS + 1 {
        let from = c.now();
        let done = e.job(&mut c, DRAW, |e, io| e.endless_draw(io, DRAW));
        assert!(done.is_err() && c.now() - from < 200_000);
        assert_eq!(e.works(), n <= RESTARTS, "{n}");
        assert_eq!(
            e.present(&mut c, screen, all(screen)).is_ok(),
            n <= RESTARTS
        );
    }
    // One whose engine does not restart.
    let mut c = Card::new(800, 600, 3200);
    let mut e = start(&mut c);
    c.stuck.push(RESTART);
    c.regs.insert(RESTART, DRAW.domain);
    let mut said = Vec::new();
    e.try_endless(&mut c, &mut |line| said.push(line.to_string()));
    assert!(said.last().unwrap().contains("NOT gone") && !e.works());
}

#[test]
fn the_settings_the_manual_demands_are_there_for_every_draw() {
    let mut c = Card::new(800, 600, 3200);
    c.regs.insert(0x9400, 0x02f0_0000);
    c.regs.insert(0x7004, 0x180);
    let mut e = start(&mut c);
    assert_eq!(e.draws, Ok(()));
    assert_eq!(e.before[..3], [0, 0x02f0_0000, 0x180]);
    // Only those bits changed, once; what was right was not written.
    let is = |c: &Card| [0x9404, 0x9400, 0x7004].map(|r| c.regs[&r]);
    let right = [0x2000, 0x02f0_1200, 0x1c0];
    let set = c.set;
    assert_eq!((is(&c), set), (right, 9));
    for (s, v) in SETTINGS.iter().zip(e.after) {
        assert!(c.silent(s.at) || s.right(v), "{:#x}", s.at);
    }
    c.give(&mut e, 800, 600);
    let draw = |c: &mut Card, e: &mut Engine| {
        let to = Surface::new(0, 800, 600, 3200).unwrap();
        e.blend(c, to, all(to), 0x8000_0000)
    };
    draw(&mut c, &mut e).unwrap();
    assert_eq!(c.set, set);
    // The card lost one while it slept.
    c.regs.insert(0x7004, 0x180);
    draw(&mut c, &mut e).unwrap();
    assert_eq!((is(&c), c.set), (right, set + 1));
    // What the firmware left wrong the other way round.
    let mut c = Card::new(800, 600, 3200);
    c.regs
        .extend([(0x7000, 0x81), (0x7010, 0x401), (0xb034, 0x0800_0002)]);
    c.regs.extend([(0x20a0, 0x0a11_1010), (0xb01c, 7)]);
    start(&mut c);
    let is = [0x7000, 0x7010, 0xb034, 0x20a0, 0xb01c].map(|r| c.regs[&r]);
    assert_eq!(is, [0x80, 1, 2, 0x0a10_0000, 0x3c47_ff8c]);
    // One of the manual's that does not hold: no draw, and the copies go on.
    // Of the others nobody knows what they read as.
    for (n, s) in SETTINGS.iter().enumerate() {
        let mut c = Card::new(800, 600, 3200);
        c.stuck.push(s.at);
        c.regs.insert(s.at, !s.value);
        if matches!(s.at, 0x209c | 0x20c0) {
            continue;
        }
        let e = Engine::start(&mut c, OURS).unwrap();
        let no = Err("a setting of the render engine does not hold");
        assert_eq!(e.draws, if n < 3 { no } else { Ok(()) }, "{:#x}", s.at);
    }
}

#[test]
fn an_engine_that_hangs_is_only_looked_at_when_nothing_is_to_be_done() {
    let mut c = Card::new(800, 600, 3200);
    let mut e = start_for_programs(&mut c);
    assert_eq!(try_apps(&mut c, &mut e).0, Ok(true));
    c.given.push((owned(0), owned(0) + (1 << 20)));
    let (own, words) = order((120, 90));
    let bank = e.admit(&mut c, 1, owned(0), 1 << 20).unwrap();
    c.open(bank, owned(0));
    e.draw_order(&mut c, 1, &own[..words]).unwrap();
    // As after the tests at the start.
    c.hands_off = true;
    c.regs
        .extend([(0x2068, 0x7a00_0003), (0x206c, 0xffff_fffe)]);
    c.regs.extend([(0x7100, 3), (0xe160, 4), (0xe164, 5)]);
    let restarts = c.restarts.len();
    c.told.take();
    c.found.take();
    c.patience = Some(0);
    let done = e.draw_order(&mut c, 1, &own[..words]);
    assert!(matches!(done, Err(apps::No::Never(_))), "{done:?}");
    assert!(!e.works() && !e.takes_programs() && c.busy.is_some());
    // It stays awake, and was never restarted or stopped.
    assert_eq!((c.regs[&AWAKE], c.dropped), (1, 0));
    assert_eq!(c.restarts.len(), restarts);
    assert_eq!(c.regs[&(DRAW.base + MODE)] & STOP, 0);
    let found = c.found.take();
    assert_eq!(found[0].0, Found::Head);
    use Found::*;
    let parts = [
        (DrawFault, 5),
        (Command, 0x7a00_0003),
        (Units, 0xffff_fffe),
        (Pixels, 3),
        (Samplers, 4),
        (Rows, 5),
    ];
    assert_eq!(found[1..], parts);
    assert_eq!(c.told.take().last().unwrap().step, Step::Left);
    // From then on nothing reaches the card but the pointer.
    let (writes, jobs) = (c.writes, c.jobs);
    let table = c.regs.clone();
    let screen = Surface::new(0, 800, 600, 3200).unwrap();
    assert!(e.present(&mut c, screen, all(screen)).is_err());
    assert!(e.blend(&mut c, screen, all(screen), 0x8000_0000).is_err());
    assert!(e.draw_order(&mut c, 1, &own[..words]).is_err());
    e.dismiss(&mut c, 1);
    e.detach(&mut c);
    assert_eq!((c.writes, c.jobs), (writes, jobs));
    assert!(table == c.regs);
}

#[test]
fn every_step_after_a_failure_is_told_before_it_is_taken() {
    for stubborn in [false, true] {
        let mut c = Card::new(800, 600, 3200);
        let mut e = start(&mut c);
        c.give(&mut e, 800, 600);
        let screen = Surface::new(0, 800, 600, 3200).unwrap();
        e.present(&mut c, screen, all(screen)).unwrap();
        e.blend(&mut c, screen, all(screen), 0x8000_0000).unwrap();
        assert!(c.told.take().is_empty() && c.failures.take().is_empty());
        c.stubborn = stubborn;
        let done = e.job(&mut c, DRAW, |e, io| e.endless_draw(io, DRAW));
        assert!(done.is_err() && e.works());
        assert_eq!(c.dropped, 0, "it hangs and may sleep");
        let told = c.told.take();
        told.iter()
            .for_each(|t| println!("{} {:?} {}", t.restarts, t.step, t.line));
        use Step::*;
        let steps: Vec<_> = told.iter().map(|t| (t.step, t.restarts)).collect();
        let (first, second) = (
            [(Off, 0), (Restart, 0), (Restarted, 1)],
            [(Restart, 1), (Restarted, 2)],
        );
        let mut right = first.to_vec();
        if stubborn {
            right.extend(second);
        }
        let n = c.restarts.len();
        right.extend([(Test, n), (Look, n), (Over, n)]);
        assert_eq!(steps, right);
        assert_eq!(
            c.failures.take()[0],
            ("render", "the engine did not finish in time")
        );
        assert_eq!(
            c.found.take().iter().map(|f| f.0).collect::<Vec<_>>(),
            [Found::Head, Found::DrawFault, Found::CopyFault]
        );
        // While it hangs nothing is read but what a good job reads too, and
        // HEAD; no fault, and nothing of the other engine.
        let looked = c.looked.take().unwrap();
        let usual = [
            FIFO,
            DRAW.base + MODE,
            DRAW.base + HEAD,
            WAKE,
            AWAKE,
            THREADS,
            STIRRED,
        ];
        assert!(looked.iter().all(|r| usual.contains(r)), "{looked:x?}");
    }
}

#[test]
fn a_new_driver_ends_what_a_dead_one_left_running() {
    let mut c = Card::new(800, 600, 3200);
    c.busy = Some(DRAW.base);
    c.regs.extend([(WAKE, 1), (AWAKE, 1), (0x203c, 1)]);
    let e = start(&mut c);
    assert_eq!((c.restarts.clone(), e.draws), (vec![DRAW.domain], Ok(())));
}

fn try_private(c: &mut Card, e: &mut Engine) -> (Done<bool>, Vec<String>) {
    c.given
        .push((PICTURES, PICTURES + private::PAGES as u64 * 4096));
    let mut said = Vec::new();
    let done = e.try_private(c, PICTURES, &mut |line| said.push(line.to_string()));
    println!("{}", said.join("\n"));
    c.given.pop();
    (done, said)
}
/// The desktop's work is as before, and nothing private is left on.
fn goes_on(c: &mut Card, e: &mut Engine) {
    for base in [0x229c, 0x1_229c, 0x2_229c] {
        assert_eq!(c.regs[&base], 0);
    }
    c.give(e, 800, 600);
    let screen = Surface::new(0, 800, 600, 3200).unwrap();
    *c.bank(0, 5) = 0x1234_5678;
    e.present(c, screen, all(screen)).unwrap();
    assert_eq!(c.screen(3200, 5, 0), 0x1234_5678);
    e.blend(c, screen, all(screen), 0x8000_0000).unwrap();
    assert_eq!(c.stopped, 0);
}

#[test]
fn programs_stay_in_their_own_memory() {
    for (takes, forgets, how) in [
        ([true, true], false, "in front of the work"),
        ([true, false], true, "in front of the work"),
        ([false, true], false, "written directly"),
    ] {
        let mut c = Card::new(800, 600, 3200);
        (c.takes, c.forgets) = (takes, forgets);
        let mut e = start(&mut c);
        let (done, said) = try_private(&mut c, &mut e);
        assert_eq!(done, Ok(true));
        assert!(said.iter().any(|l| l.contains(&format!("{how}: right"))));
        // The directories are gone from the shared table.
        let scratch = OURS as u32 + SCRATCH as u32 * PAGE | 1;
        for at in (OWN + (2 << 20)..OWN + (6 << 20)).step_by(PAGE as usize) {
            assert_eq!(c.reg(GTT + at / PAGE * 4), scratch);
        }
        goes_on(&mut c, &mut e);
    }
}

#[test]
fn a_card_without_private_tables_is_found_out_and_still_used() {
    // It takes the directory in neither way: its jobs do not end.
    let mut c = Card::new(800, 600, 3200);
    c.takes = [false; 2];
    let mut e = start(&mut c);
    let (done, said) = try_private(&mut c, &mut e);
    assert_eq!(done, Ok(false));
    assert!(c.faults == 3 && said.iter().any(|l| l.contains("0x5")));
    goes_on(&mut c, &mut e);
    // It works with the shared table all the same.
    let mut c = Card::new(800, 600, 3200);
    c.ignores = true;
    let mut e = start(&mut c);
    let (done, said) = try_private(&mut c, &mut e);
    assert_eq!(done, Ok(false));
    assert!(!said.iter().any(|l| l.contains("right")));
    goes_on(&mut c, &mut e);
    // The table is loaded, and then every private job hangs.
    for after in 2..6 {
        let mut c = Card::new(800, 600, 3200);
        c.patience = Some(after);
        let mut e = start(&mut c);
        let (done, said) = try_private(&mut c, &mut e);
        assert_eq!((done, e.draws), (Ok(false), Ok(())));
        assert!(said.last().unwrap().contains("no more is tried"));
        assert_eq!(c.restarts.len(), 1);
        goes_on(&mut c, &mut e);
    }
    // The bit cannot be set.
    let mut c = Card::new(800, 600, 3200);
    let mut e = start(&mut c);
    c.stuck = vec![0x2_229c];
    assert_eq!(try_private(&mut c, &mut e).0, Ok(false));
    goes_on(&mut c, &mut e);
}

#[test]
fn a_driver_that_died_in_a_private_job_costs_nothing() {
    let mut c = Card::new(800, 600, 3200);
    let mut e = start(&mut c);
    drop(try_private(&mut c, &mut e));
    c.busy = Some(COPY.base);
    c.regs.insert(0x2_229c, 512);
    c.regs.insert(0x229c, 512);
    let mut e = start(&mut c);
    goes_on(&mut c, &mut e);
}
#[test]
fn sides_that_are_elsewhere_are_left_to_the_cpu() {
    one_more_wrong(
        Fault::Closer,
        three::More {
            cube_levels: false,
            ..ALL_MORE
        },
    );
}

/// What the CPU's side of the tests costs a start of the driver, row by row.
#[test]
#[ignore = "only measures"]
fn how_long_the_references_pictures_take() {
    for (name, us) in three::reference_costs() {
        println!("{us:>8} us {name}");
    }
    for (name, parts) in [("a room", three::room::ALL)] {
        let start = std::time::Instant::now();
        apps::cube(
            &mut sefar_3d::Reference,
            (180, 132),
            apps::Side::Room(parts, 1.1),
        )
        .unwrap();
        println!("{:>8} us {name}", start.elapsed().as_micros());
    }
}

/// As the firmware of a real one leaves it: 350 MHz of 350 to 1100, 650 for
/// ever.
fn at_lowest_speed(fault: Option<Fault>) -> Card {
    let mut c = Card::new(800, 600, 3200);
    c.regs.insert(0xa008, 7 << 25);
    c.regs.insert(0xa01c, 7 << 8);
    c.regs.insert(0x14_5998, 7 << 16 | 13 << 8 | 22);
    c.fault = fault;
    c
}

/// A card that is left alone after a draw that did not end keeps its speed:
/// nothing is written any more.
#[test]
fn nobody_slows_down_a_card_that_hangs() {
    let mut c = at_lowest_speed(None);
    let mut e = start_for_programs(&mut c);
    assert_eq!(try_apps(&mut c, &mut e).0, Ok(true));
    c.hands_off = true;
    program_seven(&mut c, &mut e);
    let (bad, bad_words) = apps::endless(false).unwrap();
    assert!(e.draw_order(&mut c, 7, &bad[..bad_words]).is_err());
    assert!(!e.works());
    assert_eq!(c.regs[&0xa008] >> 25, 13);
    let writes = c.writes;
    c.time.set(c.time.get() + 2_000_000);
    let screen = Surface::new(0, 800, 600, 3200).unwrap();
    assert!(e.present(&mut c, screen, all(screen)).is_err());
    e.dismiss(&mut c, 7);
    e.detach(&mut c);
    assert_eq!(c.writes, writes);
}

/// What the card is told for orders older drivers take too: every command,
/// and the pages of tables, programs and corners. New things for new orders
/// must not change a word of it.
#[test]
fn old_orders_are_told_word_for_word_as_before() {
    let (all, lists) = old_orders(false);
    assert_eq!(all, OLD_ORDERS);
    // After orders of the seventh version too. Those leave words behind in
    // the same pages, so only the commands are compared.
    assert_eq!(old_orders(true).1, lists);
}
/// Commands and pages, and the commands alone.
fn old_orders(new_ones_first: bool) -> (Vec<u64>, Vec<u64>) {
    let mut c = Card::new(800, 600, 3200);
    let mut e = start_for_programs(&mut c);
    if !new_ones_first {
        e.rest = Default::default();
    }
    assert_eq!(try_apps(&mut c, &mut e).0, Ok(true));
    assert_eq!(e.apps.shared, new_ones_first);
    // Driver 0.16.0 tells of more threads if they came out right, which it
    // tries last of all. That and nothing else is new.
    let crew = if new_ones_first {
        Crew::MANY
    } else {
        Crew::FEW
    };
    assert_eq!(e.apps.crew, crew);
    e.apps.crew = Crew::FEW;
    let bytes = 1 << 20;
    c.given.push((owned(0), owned(0) + bytes));
    let bank = e.admit(&mut c, 7, owned(0), bytes).unwrap();
    c.open(bank, owned(0));
    let parts = apps::parts_with(e.apps.uses, e.apps.more).unwrap();
    let all = [
        (apps::Side::Plain, false),
        (apps::Side::Plain, true),
        (apps::Side::Picture, false),
        (apps::Side::Dream(1.1), false),
        (apps::Side::Room(parts, 1.1), false),
        (apps::Side::Room(parts, 2.6), true),
        (apps::Side::Crossing, true),
    ];
    let (mut sums, mut commands) = (Vec::new(), Vec::new());
    for (side, raw) in all {
        // Crossing is only ever several in one.
        let (own, words) = orders((120, 90), side, raw, side == apps::Side::Crossing);
        let words = *words.last().unwrap();
        own.iter()
            .enumerate()
            .for_each(|(i, &v)| c.poke(bank, i, v));
        c.lists = Some(Vec::new());
        assert_eq!(e.draw_order(&mut c, 7, &own[..words]), Ok(()));
        let mut sum = 0xcbf2_9ce4_8422_2325u64;
        let mut add = |v: u32| sum = (sum ^ u64::from(v)).wrapping_mul(0x100_0000_01b3);
        let lists = c.lists.take().unwrap();
        assert!(!lists.is_empty());
        // The serial number counts all jobs before: it stands in the write
        // at the end of each list.
        let after = |l: &[Vec<u32>]| l.iter().position(|c| c[0] >> 16 == 0x7b00).unwrap();
        for l in &lists {
            l[..=after(l)].iter().flatten().for_each(|&v| add(v));
        }
        commands.push(sum);
        let mut add = |v: u32| sum = (sum ^ u64::from(v)).wrapping_mul(0x100_0000_01b3);
        own[..words].iter().for_each(|&v| add(v));
        for page in 0..apps::WORK_PAGES as u64 {
            if let Some(p) = c.memory.get(&(WORK_AT + page * 4096)) {
                p.iter().for_each(|&v| add(v));
            }
        }
        sums.push(sum);
    }
    (sums, commands)
}
/// Taken from driver 0.13.1, 2026-12-26.
const OLD_ORDERS: [u64; 7] = [
    0xcd95_a4de_fa63_5ff7,
    0x8154_1dda_ccc3_9942,
    0x8553_999d_0ed1_3e71,
    0x8c43_db26_6897_cbf9,
    0x4353_6003_7e9d_1cb6,
    0x67e2_66ac_913e_f09b,
    0xddea_d0e1_d21e_1706,
];
