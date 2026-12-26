// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! A system that has stopped says so on the screen (docs/gpu-3d-plan.md,
//! "تجمّد"). Four things are watched, by what still runs:
//!
//! - every CPU's timer: each CPU looks after the next one. CPU 0's advances
//!   the clock, and with it every sleep and time limit;
//! - spin locks waited for over 2 s, and sleeping locks;
//! - the desktop: no input asked for in 5 s;
//! - a panic, whose text otherwise goes to the firmware's picture, which a
//!   display driver has replaced.
//!
//! The text goes straight to the picture on the screen and to the serial
//! port. Nothing here takes a lock, allocates or sleeps: any lock may be the
//! one that is stuck. It mends nothing.

use crate::arch::{apic, idt::InterruptStackFrame};
use crate::drivers::fbcon;
use crate::smp::MAX_CPUS;
use core::cell::UnsafeCell;
use core::fmt::{self, Write};
use core::panic::Location;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering::Relaxed, Ordering::SeqCst};

type Place = AtomicPtr<Location<'static>>;

/// Own ticks (10 ms) a CPU sees no beat of the next one before it says so.
const SILENT: u64 = 200;
const SPUN_US: u64 = 2_000_000;
const DESKTOP_US: u64 = 5_000_000;

pub fn place(at: &'static Location<'static>) -> *mut Location<'static> {
    core::ptr::from_ref(at).cast_mut()
}

fn show(p: &Place) -> Option<&'static Location<'static>> {
    // SAFETY: only `&'static Location`s are stored.
    unsafe { p.load(Relaxed).as_ref() }
}

// ------------------------------------------------------------ what is seen

/// Timer interrupts of each CPU; what its watcher saw last, and for how
/// many of the watcher's own ticks it has not moved.
static BEATS: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static SEEN: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static STILL: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
/// The spin lock a CPU has waited for over 2 s, and who has it.
static WANTS: [Place; MAX_CPUS] = [const { AtomicPtr::new(null_mut()) }; MAX_CPUS];
static HAS: [Place; MAX_CPUS] = [const { AtomicPtr::new(null_mut()) }; MAX_CPUS];
/// The same for sleeping locks: the desktop's wait, and anybody else's last.
static SLEEPS_FOR: [Place; 2] = [const { AtomicPtr::new(null_mut()) }; 2];
static SLEEPS_ON: [Place; 2] = [const { AtomicPtr::new(null_mut()) }; 2];
/// When the desktop last asked for input (µs), its system call (0: none,
/// else the number + 1) and since when.
static POLLED: AtomicU64 = AtomicU64::new(0);
static CALL: AtomicU64 = AtomicU64::new(0);
static CALL_SINCE: AtomicU64 = AtomicU64::new(0);

/// From CPU `cpu`'s timer interrupt.
pub fn beat(cpu: usize) {
    let mine = BEATS[cpu].fetch_add(1, Relaxed);
    let next = (cpu + 1) % crate::smp::online().clamp(1, MAX_CPUS);
    if next != cpu {
        let b = BEATS[next].load(Relaxed);
        if SEEN[cpu].swap(b, Relaxed) != b {
            STILL[cpu].store(0, Relaxed);
        } else if (STILL[cpu].fetch_add(1, Relaxed) + 1).is_multiple_of(SILENT) {
            report(format_args!("CPU {next} has stopped"));
        }
    }
    // Its own ticks count too: a machine that was paused as a whole wakes
    // up with an old time, and the desktop asks again at once.
    let desktop = crate::input::owner() != 0 && {
        let now = crate::time::now_us();
        now.saturating_sub(POLLED.load(Relaxed)) > DESKTOP_US
    };
    if desktop && mine.is_multiple_of(SILENT) && LATE[cpu].swap(true, Relaxed) {
        report(format_args!("the desktop has stopped"));
    } else if !desktop {
        LATE[cpu].store(false, Relaxed);
    }
}
static LATE: [AtomicBool; MAX_CPUS] = [const { AtomicBool::new(false) }; MAX_CPUS];

/// The desktop asks for input, or a program has just taken the screen.
pub fn polled() {
    POLLED.store(crate::time::now_us(), Relaxed);
}

/// The desktop enters system call `nr`, or leaves it.
pub fn call(nr: Option<u64>) {
    CALL_SINCE.store(crate::time::now_us(), Relaxed);
    CALL.store(nr.map_or(0, |n| n + 1), Relaxed);
}

/// A CPU has spun since `start` (TSC) for a lock that `has` holds.
#[cold]
pub fn spins(start: u64, at: &'static Location<'static>, has: &Place) {
    let us = crate::time::rdtsc().saturating_sub(start) / crate::time::tsc_per_us().max(1);
    if us < SPUN_US || crate::time::tsc_per_us() == 0 {
        return;
    }
    let cpu = crate::smp::cpu_index();
    WANTS[cpu].store(place(at), Relaxed);
    HAS[cpu].store(has.load(Relaxed), Relaxed);
    report(format_args!("CPU {cpu} waits for a lock"));
}

/// It has the lock after all.
#[cold]
pub fn got_it() {
    WANTS[crate::smp::cpu_index()].store(null_mut(), Relaxed);
}

/// A thread waits long for a sleeping lock; `None`: it has it now. Shown
/// when something else is reported, no reason to report by itself.
#[cold]
pub fn sleeps(at: Option<&'static Location<'static>>, has: &Place) {
    let owner = crate::input::owner();
    let desktop = owner != 0 && crate::sched::current_process().is_some_and(|p| p.pid == owner);
    SLEEPS_ON[desktop as usize].store(has.load(Relaxed), Relaxed);
    SLEEPS_FOR[desktop as usize].store(at.map_or(null_mut(), place), Relaxed);
}

// ------------------------------------------------------------ other CPUs

/// Where each CPU was when the last NMI came: the instruction, and what
/// looks like return addresses on its stack.
const DEEP: usize = 5;
static ASKED: AtomicBool = AtomicBool::new(false);
static WHERE: [[AtomicU64; DEEP]; MAX_CPUS] =
    [const { [const { AtomicU64::new(0) }; DEEP] }; MAX_CPUS];

/// What looks like return addresses on the kernel stack at `rsp`, the last
/// call first. How many there are.
pub fn callers(rsp: u64, out: &mut [u64]) -> usize {
    let (mut n, mut at) = (0, rsp & !7);
    // Not past this page: what comes after it may not be mapped.
    while n < out.len() && crate::memory::vmm::USER_END <= rsp && (at ^ rsp) < 4096 {
        // SAFETY: in the page the interrupted kernel stack is in.
        let v = unsafe { (at as *const u64).read_volatile() };
        if crate::memory::vmm::in_kernel_text(v) {
            out[n] = v;
            n += 1;
        }
        at += 8;
    }
    n
}

/// Kernel addresses, their lower half: it is within 2 GiB.
pub struct Short<'a>(pub &'a [u64]);
impl fmt::Debug for Short<'_> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        self.0
            .iter()
            .try_for_each(|v| write!(f, "{:x} ", *v as u32))
    }
}

/// In the NMI handler, on its own stack.
pub fn on_nmi(f: &InterruptStackFrame) {
    if !ASKED.load(SeqCst) {
        return;
    }
    let out = &WHERE[crate::smp::cpu_index()];
    if f.cs & 3 == 0 {
        let mut from = [0; DEEP - 1];
        callers(f.rsp, &mut from);
        for (to, v) in out[1..].iter().zip(from) {
            to.store(v, Relaxed);
        }
    }
    // Last: whoever asked waits for it.
    out[0].store(f.rip, SeqCst);
}

fn ask_the_others(me: usize) {
    let all = crate::smp::online().clamp(1, MAX_CPUS);
    for w in WHERE.iter().flatten() {
        w.store(0, SeqCst);
    }
    ASKED.store(true, SeqCst);
    for c in (0..all).filter(|c| *c != me) {
        crate::smp::nmi(c);
    }
    let start = crate::time::now_us();
    while crate::time::now_us().wrapping_sub(start) < 20_000
        && (0..all).any(|c| c != me && WHERE[c][0].load(SeqCst) == 0)
    {
        core::hint::spin_loop();
    }
    ASKED.store(false, SeqCst);
}

// ------------------------------------------------------------ the text

struct Text<const N: usize> {
    buf: [u8; N],
    len: usize,
}
impl<const N: usize> Text<N> {
    const NEW: Self = Self {
        buf: [0; N],
        len: 0,
    };
}
impl<const N: usize> Write for Text<N> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for b in s.bytes().take(N - self.len) {
            self.buf[self.len] = b;
            self.len += 1;
        }
        Ok(())
    }
}

struct Board {
    text: Text<4096>,
    /// Why the kernel panicked first; it stays on every later report.
    panic: Text<512>,
}
struct Shared(UnsafeCell<Board>);
// SAFETY: only used by the one CPU that set WRITING.
unsafe impl Sync for Shared {}
static BOARD: Shared = Shared(UnsafeCell::new(Board {
    text: Text::NEW,
    panic: Text::NEW,
}));
static WRITING: AtomicBool = AtomicBool::new(false);
/// Reports so far, and when the last one was (µs).
pub static REPORTS: AtomicU64 = AtomicU64::new(0);
static LAST: AtomicU64 = AtomicU64::new(0);

/// `file:line` without the directories every file is in.
struct At(Option<&'static Location<'static>>);
impl fmt::Display for At {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(l) => {
                let name = l.file();
                let name = name.rsplit_once("src/").map_or(name, |n| n.1);
                write!(f, "{}:{}", name, l.line())
            }
            None => f.write_str("?"),
        }
    }
}

fn report(why: fmt::Arguments) {
    let now = crate::time::now_us();
    if now.saturating_sub(LAST.load(SeqCst)) < 1_000_000 {
        return;
    }
    write(why, None);
}

fn write(why: fmt::Arguments, panic: Option<&core::panic::PanicInfo>) {
    let were = crate::arch::interrupts_disable_save();
    if !WRITING.swap(true, SeqCst) {
        let me = crate::smp::cpu_index();
        ask_the_others(me);
        // SAFETY: WRITING is ours.
        let board = unsafe { &mut *BOARD.0.get() };
        if let Some(info) = panic
            && board.panic.len == 0
        {
            let _ = write!(board.panic, "{} {}", At(info.location()), info.message());
        }
        fill(board, me, why);
        let text = &board.text.buf[..board.text.len];
        paint(text);
        for &b in text {
            crate::serial::raw(b);
        }
        LAST.store(crate::time::now_us(), SeqCst);
        REPORTS.fetch_add(1, SeqCst);
        WRITING.store(false, SeqCst);
    }
    if were {
        crate::arch::interrupts_enable();
    }
}

/// From the panic handler, before anything that takes a lock.
pub fn panicked(info: &core::panic::PanicInfo) {
    write(format_args!("the kernel panicked"), Some(info));
}

fn fill(board: &mut Board, me: usize, why: fmt::Arguments) {
    let now = crate::time::now_us();
    let ago = |us: u64| now.saturating_sub(us) / 1000;
    let t = &mut board.text;
    t.len = 0;
    let _ = writeln!(
        t,
        "SEFAR STOPPED: {why} (report {}, by CPU {me})",
        REPORTS.load(Relaxed) + 1
    );
    let _ = writeln!(
        t,
        "up {} s, clock {} s, power interrupts {}, version {}",
        now / 1_000_000,
        crate::time::ticks() / apic::TIMER_HZ,
        crate::acpi::SCI_COUNT.load(Relaxed),
        env!("SYSTEM_VERSION"),
    );
    if board.panic.len != 0 {
        let s = core::str::from_utf8(&board.panic.buf[..board.panic.len]).unwrap_or("?");
        let _ = writeln!(t, "panic: {s}");
    }
    for c in 0..crate::smp::online().clamp(1, MAX_CPUS) {
        let _ = write!(t, "CPU {c}: beat {}", BEATS[c].load(Relaxed));
        if c != me {
            let at = &WHERE[c];
            match at[0].load(Relaxed) {
                0 => {
                    let _ = write!(t, ", no answer");
                }
                rip => {
                    let _ = write!(t, ", at {rip:x}");
                }
            }
            for v in at[1..].iter().map(|v| v.load(Relaxed)).filter(|v| *v != 0) {
                // The kernel is within 2 GiB: the upper half says nothing.
                let _ = write!(t, " {:x}", v as u32);
            }
        }
        if let Some(at) = show(&WANTS[c]) {
            let _ = write!(t, "\n  wants lock {}", At(Some(at)));
            let _ = write!(t, ", held by {}", At(show(&HAS[c])));
        }
        let _ = writeln!(t);
    }
    let owner = crate::input::owner();
    if owner != 0 {
        let _ = write!(
            t,
            "desktop {owner}: asked {} ms ago, ",
            ago(POLLED.load(Relaxed))
        );
        let _ = match CALL.load(Relaxed) {
            0 => writeln!(t, "in no system call"),
            n => writeln!(
                t,
                "in {} for {} ms",
                crate::syscall::nr::name(n - 1),
                ago(CALL_SINCE.load(Relaxed))
            ),
        };
    }
    for (i, who) in ["a thread", "the desktop"].iter().enumerate() {
        if let Some(at) = show(&SLEEPS_FOR[i]) {
            let has = At(show(&SLEEPS_ON[i]));
            let _ = writeln!(t, "{who} waits at {}, held by {has}", At(Some(at)));
        }
    }
}

// ------------------------------------------------------------ the screen

/// Address, bytes a line, width and height of the picture; address 0: none.
static PICTURE: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// The picture on the screen is now this one. Maps it: not for a moment
/// when something is wrong.
pub fn picture(s: &crate::gfx::Scanout) {
    use crate::memory::vmm::{self, flags};
    // As the driver has it: write-combining.
    let at = vmm::map_phys(
        s.phys,
        s.pitch * s.height,
        flags::WRITABLE | flags::WRITE_THROUGH,
    );
    PICTURE[0].store(0, SeqCst);
    for (to, v) in PICTURE[1..].iter().zip([s.pitch, s.width, s.height]) {
        to.store(v, SeqCst);
    }
    PICTURE[0].store(at, SeqCst);
}

/// White on black, from the upper left corner.
fn paint(text: &[u8]) {
    let [at, pitch, width, height] = [0, 1, 2, 3].map(|i| PICTURE[i].load(SeqCst) as usize);
    if at == 0 {
        return;
    }
    let cols = (width / fbcon::CW).min(112);
    let lines = text
        .strip_suffix(b"\n")
        .unwrap_or(text)
        .split(|b| *b == b'\n')
        .flat_map(|l| l.chunks(cols.max(1)));
    for (row, line) in lines.take(height / fbcon::CH).enumerate() {
        for y in 0..fbcon::CH {
            let to = (at + (row * fbcon::CH + y) * pitch) as *mut u32;
            for x in 0..cols * fbcon::CW {
                let letter = line.get(x / fbcon::CW).copied().unwrap_or(b' ');
                let ink = fbcon::letter(letter)[y] & (0x80 >> (x % fbcon::CW)) != 0;
                // SAFETY: `x` and the row are inside the mapped picture.
                unsafe { to.add(x).write_volatile(if ink { 0xff_ffff } else { 0 }) };
            }
        }
    }
    // SAFETY: only orders the writes: out of the CPU's buffers with them.
    unsafe { core::arch::asm!("sfence", options(nostack, preserves_flags)) };
}

/// The last report (tests).
#[cfg(feature = "ktest")]
pub fn last() -> alloc::string::String {
    while WRITING.swap(true, SeqCst) {
        core::hint::spin_loop();
    }
    // SAFETY: WRITING is ours.
    let board = unsafe { &*BOARD.0.get() };
    let s = alloc::string::String::from_utf8_lossy(&board.text.buf[..board.text.len]).into_owned();
    WRITING.store(false, SeqCst);
    s
}
