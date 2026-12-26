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
struct Quick(u64);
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
type HashMap<K, V> = std::collections::HashMap<K, V, BuildHasherDefault<Quick>>;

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
struct Card {
    regs: HashMap<u32, u32>,
    /// How fast the card was at each draw with triangles, in 50 MHz.
    speeds: Vec<u32>,
    /// Memory as the card sees it and as the CPU left it in its caches.
    memory: HashMap<u64, [u32; 1024]>,
    cached: HashMap<(usize, usize), u32>,
    time: Cell<u64>,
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
    lines: std::cell::RefCell<HashMap<(usize, usize), (u32, bool)>>,
    /// The shared cache is one: the card sees the CPU's words through it.
    shares: bool,
    wrong_pixel: Option<u32>,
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
    near_way: u32,
    /// Texels the sampler has kept, by card address, until it is told to
    /// forget them; a card that does not.
    texels: HashMap<u32, u32>,
    keeps_texels: bool,
    /// A sampler that mixes nothing.
    blunt: bool,
    /// Something else it does wrong.
    fault: Option<Fault>,
    /// What the manual leaves open: bit 6 of what lies in tiles is changed
    /// by bit 9, and lines of stencils are told as they are, not twice.
    turned: bool,
    half: bool,
    /// What it says of where a pixel is, is off by up to this.
    vague: f32,
    /// How far off its functions are, in what the manual allows.
    rough: f32,
    /// Turned round places, in 1/256 of a texel.
    fine: Option<f64>,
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
    fetched: Option<Vec<(u32, u32)>>,
    /// So much longer each of those takes.
    pace: u64,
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

/// No test may leave a card that could have waited for ever.
impl Drop for Card {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            assert_eq!(self.sleeps.get(), 0, "the card may hang");
        }
    }
}

/// What a card may have wrong of the newer things.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fault {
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
        let Some((p, i)) = self.translate(at) else {
            return 0;
        };
        if let Some(l) = self.line(at, p, i)
            && let Some(&(v, _)) = self.lines.borrow().get(&l)
        {
            return v;
        }
        self.memory.get(&p).map_or(0, |m| m[i])
    }
    fn put(&mut self, at: u32, v: u32) {
        if let Some((p, i)) = self.translate(at) {
            if let Some(l) = self.line(at, p, i) {
                self.lines.borrow_mut().remove(&l);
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
                self.lines.borrow_mut().entry(line).or_insert((v, false));
            }
        }
    }

    /// Triangles with a program for eight pixels, as `gen7_3d.rs` sends
    /// them: every table is read from memory, the program is carried out.
    /// Whether they end.
    fn triangles(&mut self, set: &HashMap<u32, Vec<u32>>, prim: &[u32]) -> bool {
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
        let wants = set[&0x7814][1];
        assert_eq!(wants & !(1 << 20 | 1 << 25), 1 << 29 | 1 << 11);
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
        assert_eq!(sf[2] & !(3 << 29 | 1 << 11), 0);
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
        let rgba = match self.read(surface) {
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
        let (w, h) = ((size & 0x3fff) + 1, (size >> 16) + 1);
        let line = self.read(surface + 12) + 1;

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
            assert_eq!(depth[3], (h - 1) << 18 | (w - 1) << 4);
            assert_eq!(depth[2] % PAGE, 0);
        }
        let tiles = ((depth[1] & 0x3ffff) + 1) / 128;
        let turned = self.turned;
        let z_at = |x: u32, y: u32| depth[2] + in_tiles(x, y, tiles, turned);
        // Lines are told twice as long as they are, on most cards.
        let long = (stencil[1] + 1) / if self.half { 1 } else { 2 };
        assert!(!marks || (stencil[1] + 1) % 128 == 0 && stencil[2] % PAGE == 0);
        let s_at = |x: u32, y: u32| {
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
        let moves = sf[1] >> 9 & 1 != 0 && self.fault != Some(Fault::Unmoved);

        self.read_ahead(base, w * h);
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
            let seen = |x: u32, y: u32| -> (bool, [f64; 2], f64, f64) {
                let (px, py) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
                match p.len() {
                    1 => {
                        let wide = match self.fault {
                            Some(Fault::Small) => 1.0,
                            _ => f64::from(t[0][3].clamp(1.0, 255.0)),
                        };
                        let at = [p[0][0], p[0][1]].map(|v| v / p[0][3]);
                        let part = [px - at[0], py - at[1]].map(|v| v / wide + 0.5);
                        let inside = part.iter().all(|v| (0.0..1.0).contains(v));
                        (inside, part, p[0][2] / p[0][3], p[0][4] / p[0][3])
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
                        let (inside, part, z, cut) = seen(x, y);
                        // The sides of the view: that far from its middle.
                        let past = |at: u32, half: f32, middle: f32| {
                            (f64::from(at) + 0.5 - f64::from(middle)).abs() > f64::from(half)
                        };
                        let out = !inside
                            || cuts && !(near..=1.0).contains(&cut)
                            || cuts && form != 1 && (past(x, m[0], m[3]) || past(y, m[1], m[4]))
                            || !(may[0]..=may[2]).contains(&x)
                            || !(may[1]..=may[3]).contains(&y)
                            || x >= w
                            || y >= h;
                        (x, y, z as f32, part.map(|v| v as f32), !out)
                    });
                    if four.iter().any(|p| p.4) {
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
                let lit = lit.fold(0u32, |all, (n, p)| all | u32::from(p.4) << n);
                r[1][7] = lit << 16 | lit;
                for (n, at) in eight.iter().enumerate() {
                    let off = |by: u32| {
                        let n = (at.0 * 7919 + at.1 * 104_729 + by) % 257;
                        (n as f32 / 128.0 - 1.0) * self.vague
                    };
                    r[2][n] = (at.3[0] + off(0)).to_bits();
                    r[3][n] = (at.3[1] + off(97)).to_bits();
                    if !at.4 && self.fault == Some(Fault::Outside) {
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
                if self.fault == Some(Fault::Stays) {
                    stay = lit as u8;
                }
                for (n, &(x, y, z, ..)) in eight.iter().enumerate() {
                    if stay >> n & 1 == 0 {
                        continue;
                    }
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
                        let old = f(self.read(z_at(x, y)));
                        holds(test >> 27, z, old)
                    };
                    let mut stays = true;
                    if marks && self.fault != Some(Fault::Marks) {
                        // The two faces: what to do, and with which bits.
                        assert!(both >> 15 & 1 != 0 && both >> 18 & 1 != 0);
                        let (how, bits, value) = match front {
                            true => (both >> 19, masks >> 16, given[0] >> 24),
                            false => (both >> 3, masks, given[0] >> 16 & 255),
                        };
                        let (reads, writes) = (bits >> 8 & 255, bits & 255);
                        let at = s_at(x, y);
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
                        self.put(z_at(x, y), z.to_bits());
                    }
                    let mut new = [0, 1, 2, 3].map(|c| color[c][n].clamp(0.0, 1.0));
                    if many && self.fault == Some(Fault::Crowd) && (x + y) % 64 < 8
                        || fast && self.fault == Some(Fault::Haste) && x % 8 == 0
                    {
                        new[1] = 1.0 - new[1];
                    }
                    let at = base + y * line + x * 4;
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
            for n in 0..w * h {
                self.put(z_at(n % w, n / w), 1f32.to_bits());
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
        assert_eq!(s[0] >> 13 & 3, if deep { 3 } else { 0 });
        assert!(!deep || (s[3] + 1) % 128 == 0 && s[1] % PAGE == 0 && levels == 1);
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
            tiles: (deep && self.fault != Some(Fault::Flat)).then_some(self.turned),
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
            let base = self.base(bank);
            let mut given = self.given.iter();
            let all = given.find(|g| (g.0..g.1).contains(&base)).unwrap();
            assert!(base + (word as u64 + 1) * 4 <= all.1, "past the end");
        }
    }
    /// The bank of a program is this memory from now on.
    fn open(&mut self, bank: usize, at: u64) {
        let old: Vec<_> = self.lines.borrow().iter().map(|(&k, &v)| (k, v)).collect();
        for ((b, word), (v, written)) in old {
            if b == bank {
                self.lines.borrow_mut().remove(&(b, word));
                if written {
                    *self.bank(b, word as u32) = v;
                }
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
                let m = self.memory.entry(place(page));
                m.or_insert([0; 1024])[w] = v;
            }
        }
    }
    fn flush(&mut self, bank: usize, pitch: u32, r: Rect) {
        self.flushed.push((bank, r));
        if bank >= apps::FIRST_BANK {
            self.skipped += 1;
            if self.skips.is_some_and(|(first, every)| {
                self.skipped > first && (self.skipped - 1 - first) % every == 0
            }) {
                return;
            }
        }
        if self.lines.borrow().is_empty() {
            return;
        }
        for y in r.y..r.y + r.h {
            for x in r.x..r.x + r.w {
                let word = y * pitch / 4 + x;
                let line = self.lines.borrow_mut().remove(&(bank, word as usize));
                if let Some((v, true)) = line {
                    *self.bank(bank, word) = v;
                }
            }
        }
    }
    fn depths(&mut self, pages: usize) -> Option<u32> {
        assert!(pages <= apps::MOST_DEPTHS);
        Some(DEPTHS_AT as u32)
    }
    fn poke(&mut self, bank: usize, word: usize, v: u32) {
        self.lies_in(bank, word);
        self.lines.borrow_mut().insert((bank, word), (v, true));
    }
    fn peek(&self, bank: usize, word: usize) -> u32 {
        self.lies_in(bank, word);
        let page = self.base(bank) + word as u64 / 1024 * 4096;
        let there = self.memory.get(&page).map_or(0, |m| m[word % 1024]);
        self.lines
            .borrow_mut()
            .entry((bank, word))
            .or_insert((there, false))
            .0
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
    let mut c = Card::new(800, 600, 3200);
    let mut e = start(&mut c);
    let (done, said) = try_3d(&mut c, &mut e);
    assert_eq!((done, said.len()), (Ok(true), 59));
    assert!(e.looks);
    assert_eq!((e.draws, c.stopped), (Ok(()), 0));
    // Its pages may go: nothing of ours leads there any more.
    let card = Card::new(800, 600, 3200);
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
    let mut c = Card::new(800, 600, 3200);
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
    let mut c = Card::new(800, 600, 3200);
    c.near_way = 0;
    let mut e = start(&mut c);
    let (done, said) = try_3d(&mut c, &mut e);
    assert_eq!((done, said.len()), (Ok(true), 60));
}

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
    for base in [0x229c, 0x1_229c, 0x2_229c] {
        assert_eq!(c.regs[&base], 0);
    }
    let screen = Surface::new(0, 800, 600, 3200).unwrap();
    *c.bank(0, 5) = 0x1234_5678;
    e.present(c, screen, all(screen)).unwrap();
    assert_eq!(c.screen(3200, 5, 0), 0x1234_5678);
    e.blend(c, screen, all(screen), 0x8000_0000).unwrap();
    assert_eq!(c.stopped, stopped);
}

#[test]
fn programs_draw_into_their_own_memory() {
    let mut c = Card::new(800, 600, 3200);
    let mut e = start_for_programs(&mut c);
    assert!(!e.takes_programs());
    let (done, said) = try_apps(&mut c, &mut e);
    assert_eq!((done, said.len(), c.stopped), (Ok(true), 40, 0));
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
        let mut c = Card::new(800, 600, 3200);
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
        let mut c = Card::new(800, 600, 3200);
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
        let mut c = Card::new(800, 600, 3200);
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
    let mut c = Card::new(800, 600, 3200);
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
    let mut c = Card::new(800, 600, 3200);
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
    let mut c = Card::new(800, 600, 3200);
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
    let mut c = Card::new(800, 600, 3200);
    c.fault = Some(Fault::Header);
    let mut e = start(&mut c);
    let said = try_3d(&mut c, &mut e).1;
    let about = |s: &str| said.iter().filter(|l| l.contains(s)).count();
    assert_eq!(about("a message with a header: FAILED"), 1);
    assert_eq!(about("not tried, it has pixels that are left out"), 4);
    assert_eq!(about("where a pixel is: right"), 1);
    assert_eq!(c.restarts, vec![DRAW.domain]);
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
    let mut c = Card::new(800, 600, 3200);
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
fn sides_that_are_elsewhere_are_left_to_the_cpu() {
    one_more_wrong(
        Fault::Closer,
        three::More {
            cube_levels: false,
            ..ALL_MORE
        },
    );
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
    let mut c = Card::new(800, 600, 3200);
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

// ---- Corners the card works out (step C4) ----

/// Something wrong with vertex programs costs those and nothing else.
fn corners_wrong(fault: Fault, want: Option<eu::Uses>) {
    let mut c = Card::new(800, 600, 3200);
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
    let mut c = Card::new(800, 600, 3200);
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
    let mut c = Card::new(800, 600, 3200);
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
    let mut c = Card::new(800, 600, 3200);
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
    let mut c = Card::new(800, 600, 3200);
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
    let mut c = Card::new(800, 600, 3200);
    c.fault = Some(fault);
    let mut e = start_for_programs(&mut c);
    let (done, said) = try_apps(&mut c, &mut e);
    assert_eq!((done, e.apps.crew), (Ok(true), Crew::FEW));
    assert!(e.apps.shared && e.apps.together && e.apps.vertices.is_some());
    assert!(said.iter().any(|l| l.contains(about)), "{about}");
    let stays = "threads: 40 for pixels, 36 for corners from here on";
    assert!(said.iter().any(|l| l == stays));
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
    too_many_threads(Fault::Slower, "with 86 for pixels, 128 for corners: right");
}

/// With many, a job that never ends leaves few for all.
#[test]
fn many_threads_are_few_after_a_job_that_did_not_end() {
    let mut c = Card::new(800, 600, 3200);
    c.regs.insert(0xa01c, 7 << 8);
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
    let threads = |c: &mut Card| {
        let lists = c.lists.replace(Vec::new()).unwrap();
        let list = lists.last().unwrap();
        let of = |op: u32, n: usize| list.iter().rfind(|w| w[0] >> 16 == op).unwrap()[n];
        let [pixels, corners] = [of(0x7820, 4) >> 24, of(0x7810, 5) >> 25];
        [pixels + 1, corners + 1, of(0x7830, 1) & 0xffff]
    };
    c.lists = Some(Vec::new());
    let (own, words) = any_order((120, 90), apps::Side::Plain, true);
    let put = |c: &mut Card, bank: usize, own: &[u32]| {
        let own = own.iter().enumerate();
        own.for_each(|(i, &v)| c.poke(bank, i, v))
    };
    put(&mut c, bank, &own);
    assert_eq!(e.draw_order(&mut c, 7, &own[..words]), Ok(()));
    assert_eq!(threads(&mut c), [86, 128, 704]);
    // The desktop's own draws never have more than before.
    desktop_goes_on(&mut c, &mut e);
    assert_eq!(threads(&mut c)[0], 40);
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
    assert_eq!(threads(&mut c), [40, 36, 64]);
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
    assert_eq!((done, e.pace.steady), (Ok(true), 13));
    assert!(said.contains(&"clock: 650 MHz while programs draw, else 350".into()));
    // Slow for the desktop, until a program draws.
    let asked = |c: &Card| c.regs[&0xa008] >> 25;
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
    c.regs.insert(0xa008, 7 << 25);
    c.regs.insert(0xa01c, 7 << 8);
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
    assert_eq!((c.regs[&0xa008] >> 25, c.speeds.last()), (7, Some(&7)));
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
    assert_eq!((done, e.pace.steady), (Ok(true), 13));
    assert!(said.iter().any(|l| l.contains("it did not follow")));
    assert_eq!((c.regs[&0xa024], c.regs[&0xa014]), (0xd92, 0x1607_0000));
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
    for (asked, can) in [(20 << 25, 7 << 16 | 13 << 8 | 22), (7 << 25, 0)] {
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

/// What the start says of all that pages have beside, on a card of either
/// kind in what the manual leaves open.
#[test]
fn stencils_lines_and_points_are_the_references() {
    for (turned, half) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut c = Card::new(800, 600, 3200);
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
        let mut c = Card::new(800, 600, 3200);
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
        let mut c = Card::new(800, 600, 3200);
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
    let mut c = Card::new(800, 600, 3200);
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
    let mut c = Card::new(800, 600, 3200);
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
    let mut c = Card::new(800, 600, 3200);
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
    let mut c = Card::new(800, 600, 3200);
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
    let mut c = Card::new(800, 600, 3200);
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
