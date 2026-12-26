// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Where the system stops (/proc/sefar-locks). Measurement only: nothing
//! here changes what the kernel does.
//!
//! - Spin locks: the longest one was held (its CPU has interrupts off all
//!   that time) and the longest a CPU spun waiting for one, with the place
//!   in the kernel.
//! - Sleeping locks (`Mutex`): the longest held and waited for, where and
//!   by which process.
//! - The clock: the longest gap between two timer ticks of CPU 0, the only
//!   CPU that advances the clock, and how many gaps were over 50 ms.
//! - The desktop (the input owner): how long input events waited for it,
//!   the longest pass of its loop, and its slow system calls.
//! - Disks: how long commands take, by kind.
//!
//! A spin lock's release reports here, so the spin-lock and clock records
//! are atomics only: they may not take a lock or print.

use crate::sync::SpinLock;
use alloc::string::String;
use core::fmt::Write;
use core::panic::Location;
use core::sync::atomic::{AtomicPtr, AtomicU64, Ordering::Relaxed};

/// The worst case so far: how long, where in the kernel, by whom (a CPU
/// or a process id) and when (uptime, ms).
pub struct Worst {
    value: AtomicU64,
    at: AtomicPtr<Location<'static>>,
    who: AtomicU64,
    when_ms: AtomicU64,
}

impl Worst {
    pub const fn new() -> Self {
        Self {
            value: AtomicU64::new(0),
            at: AtomicPtr::new(core::ptr::null_mut()),
            who: AtomicU64::new(0),
            when_ms: AtomicU64::new(0),
        }
    }

    /// Keep `value` if it is the largest yet; `who` is asked only then.
    /// True if it was.
    #[inline]
    pub fn note(
        &self,
        value: u64,
        at: Option<&'static Location<'static>>,
        who: impl FnOnce() -> u64,
    ) -> bool {
        if value <= self.value.load(Relaxed) || self.value.fetch_max(value, Relaxed) >= value {
            return false;
        }
        let at = at.map_or(core::ptr::null_mut(), |l| core::ptr::from_ref(l).cast_mut());
        self.at.store(at, Relaxed);
        self.who.store(who(), Relaxed);
        self.when_ms.store(crate::time::uptime_ms(), Relaxed);
        true
    }

    pub fn value(&self) -> u64 {
        self.value.load(Relaxed)
    }

    pub fn at(&self) -> Option<&'static Location<'static>> {
        // SAFETY: only `&'static Location`s are stored.
        unsafe { self.at.load(Relaxed).as_ref() }
    }

    pub fn who(&self) -> u64 {
        self.who.load(Relaxed)
    }

    pub fn when_ms(&self) -> u64 {
        self.when_ms.load(Relaxed)
    }

    #[cfg(feature = "ktest")]
    pub fn reset(&self) {
        self.value.store(0, Relaxed);
        self.at.store(core::ptr::null_mut(), Relaxed);
        self.who.store(0, Relaxed);
        self.when_ms.store(0, Relaxed);
    }
}

impl Default for Worst {
    fn default() -> Self {
        Self::new()
    }
}

/// A worst case by a process: the process's name is kept too, since it
/// has often exited by the time anyone reads the record. Not for spin-lock
/// paths (it takes locks when it keeps a new worst case).
pub struct ByProcess {
    worst: Worst,
    name: SpinLock<String>,
}

impl ByProcess {
    pub const fn new() -> Self {
        Self {
            worst: Worst::new(),
            name: SpinLock::new(String::new()),
        }
    }

    pub fn note(&self, value: u64, at: &'static Location<'static>) {
        // With interrupts off this CPU may hold the scheduler's lock (a
        // dead process is freed inside `schedule`): asking which process
        // runs would then wait for that lock forever.
        let irqs = crate::arch::interrupts_enabled();
        let mut name = None;
        let kept = self.worst.note(value, Some(at), || {
            if !irqs {
                name = Some(String::from("interrupts off"));
                return 0;
            }
            let p = crate::sched::current_process();
            name = p.as_ref().map(|p| p.name());
            p.map_or(0, |p| p.pid)
        });
        if kept {
            *self.name.lock() = name.unwrap_or_else(|| String::from("kernel"));
        }
    }

    #[cfg(feature = "ktest")]
    pub fn reset(&self) {
        self.worst.reset();
        self.name.lock().clear();
    }

    /// "12 ms at kernel/src/fs/ext2.rs:300 by pid 4 (dpkg), 61.2 s after boot".
    pub fn describe(&self) -> String {
        let w = &self.worst;
        let mut s = ms(w.value());
        if let Some(at) = w.at() {
            let _ = write!(
                s,
                " at {}:{} by pid {} ({}), {} after boot",
                at.file(),
                at.line(),
                w.who(),
                self.name.lock().as_str(),
                seconds(w.when_ms())
            );
        }
        s
    }
}

impl Default for ByProcess {
    fn default() -> Self {
        Self::new()
    }
}

// ------------------------------------------------------------ locks

/// TSC cycles: the longest a spin lock was held, and spun for.
pub static SPIN_HELD: Worst = Worst::new();
pub static SPIN_WAITED: Worst = Worst::new();
/// Microseconds: the longest a sleeping lock was held, and waited for.
pub static MUTEX_HELD: ByProcess = ByProcess::new();
pub static MUTEX_WAITED: ByProcess = ByProcess::new();

fn cpu() -> u64 {
    crate::smp::cpu_index() as u64
}

#[inline]
pub fn spin_waited(cycles: u64, at: &'static Location<'static>) {
    SPIN_WAITED.note(cycles, Some(at), cpu);
}

#[inline]
pub fn spin_held(cycles: u64, at: &'static Location<'static>) {
    SPIN_HELD.note(cycles, Some(at), cpu);
}

// ------------------------------------------------------------ clock

/// TSC at CPU 0's last timer tick.
static LAST_TICK: AtomicU64 = AtomicU64::new(0);
/// TSC cycles: the longest gap between two ticks of CPU 0.
pub static TICK_GAP: Worst = Worst::new();
/// Gaps over 50 ms (five ticks).
static LONG_GAPS: AtomicU64 = AtomicU64::new(0);

/// From CPU 0's timer interrupt.
pub fn clock_tick() {
    let now = crate::time::rdtsc();
    let last = LAST_TICK.swap(now, Relaxed);
    if last == 0 || now <= last {
        return;
    }
    let gap = now - last;
    TICK_GAP.note(gap, None, || 0);
    let r = crate::time::tsc_per_us();
    if r != 0 && gap / r > 50_000 {
        LONG_GAPS.fetch_add(1, Relaxed);
    }
}

// ------------------------------------------------------------ desktop

/// Microseconds an input event waited in the queue for the desktop.
pub static INPUT_WAIT: Worst = Worst::new();
/// Events that waited over 100 ms.
static INPUT_SLOW: AtomicU64 = AtomicU64::new(0);
/// The desktop's last input poll (µs since boot), and the longest gap
/// between two: one pass of its loop (drawing, then a 10 ms sleep).
static LAST_POLL: AtomicU64 = AtomicU64::new(0);
pub static LOOP_GAP: Worst = Worst::new();
/// The desktop's slow system calls (over 100 ms), newest at `SLOW_NEXT - 1`:
/// number (16 bits), milliseconds (24 bits), seconds after boot (24 bits).
static SLOW_CALLS: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
static SLOW_NEXT: AtomicU64 = AtomicU64::new(0);
const SLOW_US: u64 = 100_000;

/// An input event the desktop takes, `us` after it arrived.
pub fn input_taken(us: u64) {
    INPUT_WAIT.note(us, None, || 0);
    if us > SLOW_US {
        INPUT_SLOW.fetch_add(1, Relaxed);
    }
}

/// The desktop asks for input (once a pass of its loop).
pub fn desktop_polled() {
    crate::lockup::polled();
    let now = crate::time::now_us();
    let last = LAST_POLL.swap(now, Relaxed);
    if last != 0 && now > last {
        LOOP_GAP.note(now - last, None, || 0);
    }
}

/// A system call of the desktop took `us`; kept if over 100 ms.
pub fn desktop_call(nr: u64, us: u64) {
    if us <= SLOW_US {
        return;
    }
    let ms = (us / 1000).min(0xff_ffff);
    let secs = (crate::time::uptime_ms() / 1000).min(0xff_ffff);
    let i = SLOW_NEXT.fetch_add(1, Relaxed) as usize % SLOW_CALLS.len();
    SLOW_CALLS[i].store((nr & 0xffff) << 48 | ms << 24 | secs, Relaxed);
    crate::kprintln!(
        "[desk] system call {} took {} ms",
        crate::syscall::nr::name(nr),
        ms
    );
}

// ------------------------------------------------------------ disks

#[derive(Clone, Copy)]
pub enum Disk {
    Read = 0,
    Write = 1,
    Flush = 2,
}

/// Per kind: commands, total µs, commands over 100 ms; and the longest.
static DISK_COUNT: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
static DISK_TOTAL_US: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
static DISK_SLOW: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
static DISK_LONGEST: [Worst; 3] = [const { Worst::new() }; 3];

/// A disk command of `kind` took `us` (from issue to completion).
pub fn disk(kind: Disk, us: u64) {
    let k = kind as usize;
    DISK_COUNT[k].fetch_add(1, Relaxed);
    DISK_TOTAL_US[k].fetch_add(us, Relaxed);
    if us > SLOW_US {
        DISK_SLOW[k].fetch_add(1, Relaxed);
    }
    DISK_LONGEST[k].note(us, None, || 0);
}

/// Disk commands of `kind` so far (for tests).
#[cfg(feature = "ktest")]
pub fn disk_commands(kind: Disk) -> u64 {
    DISK_COUNT[kind as usize].load(Relaxed)
}

// ------------------------------------------------------------ report

fn ms(us: u64) -> String {
    alloc::format!("{}.{:03} ms", us / 1000, us % 1000)
}

fn seconds(ms: u64) -> String {
    alloc::format!("{}.{} s", ms / 1000, ms % 1000 / 100)
}

fn cycles_us(c: u64) -> u64 {
    match crate::time::tsc_per_us() {
        0 => 0,
        r => c / r,
    }
}

fn spin_line(s: &mut String, what: &str, w: &Worst) {
    let _ = write!(s, "locks: spin lock {} {}", what, ms(cycles_us(w.value())));
    if let Some(at) = w.at() {
        let _ = write!(
            s,
            " at {}:{} on CPU {}, {} after boot",
            at.file(),
            at.line(),
            w.who(),
            seconds(w.when_ms())
        );
    }
    s.push('\n');
}

/// The text of /proc/sefar-locks.
pub fn report() -> String {
    let mut s = String::new();
    s.push_str("Longest since boot. Spin locks keep interrupts off on their CPU.\n");
    spin_line(&mut s, "held at most", &SPIN_HELD);
    spin_line(&mut s, "spun for at most", &SPIN_WAITED);
    let _ = writeln!(
        s,
        "locks: sleeping lock held at most {}",
        MUTEX_HELD.describe()
    );
    let _ = writeln!(
        s,
        "locks: sleeping lock waited for at most {}",
        MUTEX_WAITED.describe()
    );
    let _ = writeln!(
        s,
        "ext2: volume lock held at most {}",
        crate::fs::ext2::stats::HOLD.describe()
    );
    let _ = writeln!(
        s,
        "ext2: volume lock waited for at most {}",
        crate::fs::ext2::stats::WAIT.describe()
    );
    let _ = writeln!(
        s,
        "clock: longest gap between two ticks of CPU 0: {}, {} after boot; gaps over 50 ms: {}",
        ms(cycles_us(TICK_GAP.value())),
        seconds(TICK_GAP.when_ms()),
        LONG_GAPS.load(Relaxed)
    );
    let _ = writeln!(
        s,
        "desktop: an input event waited at most {} ({} after boot); events that waited over 100 ms: {}",
        ms(INPUT_WAIT.value()),
        seconds(INPUT_WAIT.when_ms()),
        INPUT_SLOW.load(Relaxed)
    );
    let _ = writeln!(
        s,
        "desktop: longest pass of its loop: {} ({} after boot)",
        ms(LOOP_GAP.value()),
        seconds(LOOP_GAP.when_ms())
    );
    let n = SLOW_NEXT.load(Relaxed);
    s.push_str("desktop: system calls over 100 ms, newest last:");
    if n == 0 {
        s.push_str(" none");
    }
    for i in n.saturating_sub(SLOW_CALLS.len() as u64)..n {
        let v = SLOW_CALLS[i as usize % SLOW_CALLS.len()].load(Relaxed);
        let _ = write!(
            s,
            " {} {} ms at {} s;",
            crate::syscall::nr::name(v >> 48),
            v >> 24 & 0xff_ffff,
            v & 0xff_ffff
        );
    }
    s.push('\n');
    for (k, what) in ["reads", "writes", "flushes"].iter().enumerate() {
        let count = DISK_COUNT[k].load(Relaxed);
        let _ = writeln!(
            s,
            "disk: {} {}, average {}, longest {} ({} after boot), over 100 ms: {}",
            what,
            count,
            ms(DISK_TOTAL_US[k].load(Relaxed) / count.max(1)),
            ms(DISK_LONGEST[k].value()),
            seconds(DISK_LONGEST[k].when_ms()),
            DISK_SLOW[k].load(Relaxed)
        );
    }
    s
}

/// Forget every record (tests).
#[cfg(feature = "ktest")]
pub fn reset() {
    SPIN_HELD.reset();
    SPIN_WAITED.reset();
    MUTEX_HELD.reset();
    MUTEX_WAITED.reset();
    TICK_GAP.reset();
    LONG_GAPS.store(0, Relaxed);
    INPUT_WAIT.reset();
    INPUT_SLOW.store(0, Relaxed);
    LAST_POLL.store(0, Relaxed);
    LOOP_GAP.reset();
    SLOW_NEXT.store(0, Relaxed);
}
