// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Threads and a preemptive round-robin scheduler (single CPU for now;
//! all state is behind one lock so SMP can split it later).

pub mod stats;
mod switch;

use crate::arch::{interrupts_disable_save, interrupts_enable};
use crate::memory::kstack::KernelStack;
use crate::process::Process;
use crate::smp::MAX_CPUS;
use crate::sync::SpinLock;
use crate::time::TICK_US;
use alloc::boxed::Box;
use alloc::collections::{BTreeMap, VecDeque};
use alloc::string::String;
use alloc::sync::Arc;
use core::sync::atomic::{AtomicBool, Ordering};

pub type ThreadId = u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Ready,
    Running,
    /// Until this time, an `uptime_us` value.
    Sleeping {
        until: u64,
    },
    Terminated,
}

pub struct Thread {
    pub id: ThreadId,
    pub name: String,
    pub state: State,
    rsp: u64,
    /// `None` for the boot thread, which keeps the Limine boot stack.
    stack: Option<KernelStack>,
    /// Owning user process; `None` for kernel threads.
    process: Option<Arc<Process>>,
    /// True while a CPU runs this thread *or is still switching away from
    /// it* (its registers are not saved yet). Other CPUs must not pick it.
    on_cpu: bool,
    /// User FS base (thread-local storage of Linux programs), loaded into
    /// the FS_BASE MSR whenever this thread runs.
    fs_base: u64,
    /// This thread was in its process's writing view (`vmm`, compiled code)
    /// when it last left a CPU.
    writes_code: bool,
    /// User SSE/x87 registers, saved while another thread runs (user
    /// threads only).
    fpu: Option<Box<Fpu>>,
    /// `wake` came while this thread was not asleep: its next
    /// `nap_wakeable` returns at once (Linux sets the task running before
    /// the waiter sleeps, so that wake-up is not lost either).
    wakeup: bool,
    /// When it was made (microseconds), for `/proc/sefar-perf`.
    born_us: u64,
}

use crate::arch::fpu::Area as Fpu;

struct Scheduler {
    /// Boxed so `rsp` has a stable address while the map rebalances.
    threads: BTreeMap<ThreadId, Box<Thread>>,
    ready: VecDeque<ThreadId>,
    /// Running thread and idle thread of each CPU.
    current: [ThreadId; MAX_CPUS],
    idle: [ThreadId; MAX_CPUS],
    /// Thread each CPU is switching away from (cleared by `finish_switch`).
    prev: [Option<ThreadId>; MAX_CPUS],
    // Earliest possible timeout (`uptime_us`). Waking early can make this
    // conservative.
    next_scan: u64,
    next_id: ThreadId,
}

impl Scheduler {
    /// `until`: an `uptime_us` value.
    fn sleep_until(&mut self, id: ThreadId, until: u64) {
        self.next_scan = self.next_scan.min(until);
        self.threads.get_mut(&id).unwrap().state = State::Sleeping { until };
    }

    fn cur(&self) -> ThreadId {
        self.current[cpu()]
    }
}

fn cpu() -> usize {
    crate::smp::cpu_index()
}

static SCHED: SpinLock<Scheduler> = SpinLock::new(Scheduler {
    threads: BTreeMap::new(),
    ready: VecDeque::new(),
    current: [0; MAX_CPUS],
    idle: [0; MAX_CPUS],
    prev: [None; MAX_CPUS],
    next_scan: u64::MAX,
    next_id: 0,
});
static RUNNING: AtomicBool = AtomicBool::new(false);

type Entry = Box<dyn FnOnce() + Send + 'static>;

/// Adopt the boot context as thread 0 and create the idle thread.
pub fn init() {
    {
        let mut s = SCHED.lock();
        s.threads.insert(
            0,
            Box::new(Thread {
                id: 0,
                name: "kmain".into(),
                state: State::Running,
                rsp: 0,
                stack: None,
                process: None,
                on_cpu: true,
                fs_base: 0,
                writes_code: false,
                fpu: None,
                wakeup: false,
                born_us: crate::time::now_us(),
            }),
        );
        s.next_id = 1;
    }
    let idle = spawn_inner("idle", Box::new(idle_loop), false);
    SCHED.lock().idle[0] = idle;
    RUNNING.store(true, Ordering::SeqCst);
    let r = spawn("reaper", reaper_loop);
    REAPER.store(r, Ordering::Relaxed);
    crate::kprintln!(
        "[sched] round-robin scheduler running (idle = thread {})",
        idle
    );
}

/// Finished threads waiting to be freed by the reaper thread. They stay
/// boxed: a thread's address is taken while it runs, so it must not move.
#[allow(clippy::vec_box)]
static GRAVE: SpinLock<alloc::vec::Vec<Box<Thread>>> = SpinLock::new(alloc::vec::Vec::new());
static REAPER: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(u64::MAX);

/// Free finished threads with interrupts on, outside the scheduler lock.
fn reaper_loop() {
    loop {
        let dead = core::mem::take(&mut *GRAVE.lock());
        drop(dead);
        crate::fs::demand::trim_idle();
        nap_wakeable(tick_after(100));
    }
}

fn idle_loop() {
    loop {
        // SAFETY: wait for the next interrupt with interrupts enabled.
        unsafe { core::arch::asm!("sti", "hlt", options(nomem, nostack)) };
    }
}

/// Start a new kernel thread running `f`.
#[cfg_attr(not(feature = "ktest"), allow(dead_code))] // used by syscalls/init from M5
pub fn spawn(name: &'static str, f: impl FnOnce() + Send + 'static) -> ThreadId {
    spawn_inner(name, Box::new(f), true)
}

/// Start a kernel thread on a large (1 MiB) stack: for threads that run
/// the AML interpreter, which recurses deeply on real firmware.
pub fn spawn_large(name: &'static str, f: impl FnOnce() + Send + 'static) -> ThreadId {
    let stack = KernelStack::new_large().expect("out of memory for kernel stack");
    spawn_on(stack, name.into(), Box::new(f), true, None)
}

/// Start a thread belonging to user process `p`; `f` normally drops to ring 3.
pub fn spawn_user(name: String, p: Arc<Process>, f: impl FnOnce() + Send + 'static) -> ThreadId {
    spawn_with(name, Box::new(f), true, Some(p))
}

fn spawn_inner(name: &'static str, f: Entry, enqueue: bool) -> ThreadId {
    spawn_with(name.into(), f, enqueue, None)
}

fn spawn_with(name: String, f: Entry, enqueue: bool, process: Option<Arc<Process>>) -> ThreadId {
    let stack = KernelStack::new().expect("out of memory for kernel stack");
    spawn_on(stack, name, f, enqueue, process)
}

fn spawn_on(
    stack: KernelStack,
    name: String,
    f: Entry,
    enqueue: bool,
    process: Option<Arc<Process>>,
) -> ThreadId {
    // `init` would replace it without a word.
    assert!(
        !SCHED.lock().threads.is_empty(),
        "thread {} started before the scheduler",
        name
    );
    let arg = Box::into_raw(Box::new(f)) as u64;
    // SAFETY: fresh, mapped, 16-aligned stack owned by this thread.
    let rsp = unsafe { switch::init_stack(stack.top(), arg) };
    // A user thread starts with the FPU state of the user thread that made
    // it (fork and clone, as Linux), else the initial one. The kernel does
    // not use SSE, so the live registers are still the caller's user ones.
    let fpu = process.as_ref().map(|_| {
        let mut a = Box::new(Fpu::initial());
        if current_process().is_some() {
            // SAFETY: a fresh, 64-byte aligned area.
            unsafe { crate::arch::fpu::save(a.0.as_mut_ptr()) };
        }
        a
    });
    let mut s = SCHED.lock();
    let id = s.next_id;
    s.next_id += 1;
    s.threads.insert(
        id,
        Box::new(Thread {
            id,
            name,
            state: State::Ready,
            rsp,
            stack: Some(stack),
            process,
            on_cpu: false,
            fs_base: 0,
            writes_code: false,
            fpu,
            wakeup: false,
            born_us: crate::time::now_us(),
        }),
    );
    if enqueue {
        s.ready.push_back(id);
        // An idle CPU would otherwise halt until its next tick (up to
        // 10 ms) before running the new thread.
        if RUNNING.load(Ordering::SeqCst) {
            kick_idle(&s, 1);
        }
    }
    id
}

/// Rust entry of every new thread (called from `thread_trampoline`).
extern "C" fn thread_start(arg: u64) -> ! {
    // We arrive here from `schedule` (interrupts off): complete the switch
    // the same way `schedule` does after `context_switch` returns.
    finish_switch();
    // A user thread loads its own FPU state instead of running on with the
    // registers of the thread this CPU ran before.
    let area = {
        let s = SCHED.lock();
        let t = &s.threads[&s.cur()];
        crate::perf::THREAD_START_US.note(crate::time::now_us().saturating_sub(t.born_us));
        t.fpu.as_ref().map(|f| f.0.as_ptr())
    };
    if let Some(a) = area {
        // SAFETY: this thread's boxed area, valid while it lives.
        unsafe { crate::arch::fpu::restore(a) };
    }
    interrupts_enable();
    // SAFETY: `arg` came from `Box::into_raw` in `spawn_inner`, used once.
    let f = unsafe { Box::from_raw(arg as *mut Entry) };
    f();
    exit()
}

#[cfg_attr(not(feature = "ktest"), allow(dead_code))]
pub fn current() -> ThreadId {
    SCHED.lock().cur()
}

const FS_BASE_MSR: u32 = 0xC000_0100;

/// Set the running thread's FS base (Linux `arch_prctl(ARCH_SET_FS)`).
pub fn set_fs_base(v: u64) {
    let were = interrupts_disable_save();
    {
        let mut s = SCHED.lock();
        let cur = s.cur();
        if let Some(t) = s.threads.get_mut(&cur) {
            t.fs_base = v;
        }
    }
    // SAFETY: as in `schedule`; the value is a canonical user address.
    unsafe { crate::arch::regs::wrmsr(FS_BASE_MSR, v) };
    if were {
        interrupts_enable();
    }
}

/// The running thread's FS base.
pub fn fs_base() -> u64 {
    let s = SCHED.lock();
    s.threads.get(&s.cur()).map_or(0, |t| t.fs_base)
}

/// User process of the running thread, if any.
pub fn current_process() -> Option<Arc<Process>> {
    let s = SCHED.lock();
    // None before `init` adopts the boot context as a thread.
    s.threads.get(&s.cur()).and_then(|t| t.process.clone())
}

/// Pick the next thread and switch to it. Safe to call from thread context
/// or from the timer interrupt (after EOI), on any CPU.
pub fn schedule() {
    if !RUNNING.load(Ordering::SeqCst) {
        return;
    }
    let were_enabled = interrupts_disable_save();
    let t0;
    let switch = {
        let mut guard = SCHED.lock();
        t0 = crate::time::rdtsc();
        let s = &mut *guard;
        let c = cpu();
        let now = crate::time::uptime_us();
        crate::memory::tlb::on_schedule(c);

        let mut woken = 0;
        // A yield or explicit wake usually arrives well before any timeout.
        if now >= s.next_scan {
            crate::perf::SCHED_SCAN.note(s.threads.len() as u64);
            s.next_scan = u64::MAX;
            for t in s.threads.values_mut() {
                match t.state {
                    State::Sleeping { until } if until <= now => {
                        t.state = State::Ready;
                        s.ready.push_back(t.id);
                        woken += 1;
                    }
                    State::Sleeping { until } => {
                        s.next_scan = s.next_scan.min(until);
                    }
                    _ => {}
                }
            }
        } else {
            crate::perf::SCHED_SCAN.note(0);
            crate::perf::SCHED_SKIPPED.inc();
        }

        let cur = s.current[c];
        let cur_state = s.threads[&cur].state;
        // If nobody else can run, keep the current thread in place.
        // Deadline rearming and TLB maintenance still run on every tick.
        if !s.ready.is_empty() && cur_state == State::Running && cur != s.idle[c] {
            s.threads.get_mut(&cur).unwrap().state = State::Ready;
            s.ready.push_back(cur);
        }
        // First ready thread that no CPU is still switching away from.
        // (`cur` itself is on this CPU, which is fine to pick again.)
        let pick = s
            .ready
            .iter()
            .position(|id| *id == cur || !s.threads[id].on_cpu);
        let next = match pick {
            Some(i) => s.ready.remove(i).unwrap(),
            None if cur_state == State::Running => cur,
            None => s.idle[c],
        };
        // Even a reselected current thread may have been marked Ready
        // during a concurrent wakeup or by the enqueue above.
        s.threads.get_mut(&next).unwrap().state = State::Running;
        // This CPU runs one of those whose time has come; idle ones would
        // find the others only at their next tick.
        if woken > 0 && !s.ready.is_empty() {
            kick_idle(s, woken.min(s.ready.len()));
        }
        if s.next_scan != u64::MAX {
            crate::arch::apic::look_at(c, now, s.next_scan);
        }
        if next == cur {
            None
        } else {
            s.current[c] = next;
            s.prev[c] = Some(cur);
            s.threads.get_mut(&next).unwrap().on_cpu = true;
            let view = crate::arch::regs::read_cr3() & 0x000f_ffff_ffff_f000;
            let old = s.threads.get_mut(&cur).unwrap();
            old.writes_code = old.process.as_ref().is_some_and(|p| p.twin() == view);
            let old_rsp = &mut old.rsp as *mut u64;
            let n = &s.threads[&next];
            let cr3 = n
                .process
                .as_ref()
                .map_or_else(crate::memory::vmm::kernel_pml4, |p| match p.twin() {
                    0 => p.pml4(),
                    twin if n.writes_code => twin,
                    _ => p.pml4(),
                });
            let fs = n.process.as_ref().map(|_| n.fs_base);
            let fpu = s.threads[&cur].fpu.as_ref().map(|f| f.0.as_ptr() as u64);
            Some((
                old_rsp,
                n.rsp,
                cr3,
                n.stack.as_ref().map(|k| k.top()),
                fs,
                fpu,
            ))
        }
    }; // lock released; interrupts stay off until we are back
    crate::perf::SCHED_CYCLES.note(crate::time::rdtsc().saturating_sub(t0));
    if let Some((old_rsp, new_rsp, cr3, kstack_top, fs, fpu)) = switch {
        if let Some(area) = fpu {
            // SAFETY: our own boxed, 16-byte aligned 512-byte area; the
            // Box lives as long as this thread, which is running here.
            unsafe { crate::arch::fpu::save(area as *mut u8) };
        }
        if let Some(fs) = fs {
            // SAFETY: FS_BASE only affects user `fs:` accesses; the kernel
            // uses GS for its per-CPU data.
            unsafe { crate::arch::regs::wrmsr(FS_BASE_MSR, fs) };
        }
        if let Some(top) = kstack_top {
            crate::arch::syscall::set_kernel_stack(top);
        }
        if crate::arch::regs::read_cr3() & 0x000f_ffff_ffff_f000 != cr3 {
            // SAFETY: every address space shares the kernel half, so the
            // code and stack we are running on stay mapped.
            unsafe { crate::arch::regs::write_cr3(cr3) };
        }
        // SAFETY: `old_rsp` points into a boxed Thread that cannot be
        // freed or picked by another CPU while `on_cpu` is set; `new_rsp`
        // was saved by `context_switch` or `init_stack`.
        unsafe { switch::context_switch(old_rsp, new_rsp) };
        // We are back on some CPU (maybe a different one).
        finish_switch();
        if let Some(area) = fpu {
            // SAFETY: as above; restores what this thread saved before.
            unsafe { crate::arch::fpu::restore(area as *const u8) };
        }
    }
    if were_enabled {
        interrupts_enable();
    }
}

/// After a context switch: the thread this CPU switched away from has its
/// registers saved now, so other CPUs may run it.
fn finish_switch() {
    let mut s = SCHED.lock();
    let c = cpu();
    if let Some(prev) = s.prev[c].take()
        && let Some(t) = s.threads.get_mut(&prev)
    {
        t.on_cpu = false;
        if t.state == State::Terminated {
            // No CPU is using this stack now. Retire just this thread rather
            // than searching every thread on the next scheduling pass.
            let dead = s.threads.remove(&prev).unwrap();
            GRAVE.lock().push(dead);
            let r = REAPER.load(Ordering::Relaxed);
            if let Some(reaper) = s.threads.get_mut(&r) {
                if matches!(reaper.state, State::Sleeping { .. }) {
                    reaper.state = State::Ready;
                    s.ready.push_back(r);
                    kick_idle(&s, 1);
                } else {
                    reaper.wakeup = true;
                }
            }
        }
    }
}

/// Make this application processor's boot context its idle thread.
pub fn adopt_ap(cpu_idx: usize) {
    let mut s = SCHED.lock();
    let id = s.next_id;
    s.next_id += 1;
    s.threads.insert(
        id,
        Box::new(Thread {
            id,
            name: alloc::format!("idle{}", cpu_idx),
            state: State::Running,
            rsp: 0,
            stack: None,
            process: None,
            on_cpu: true,
            fs_base: 0,
            writes_code: false,
            fpu: None,
            wakeup: false,
            born_us: crate::time::now_us(),
        }),
    );
    s.current[cpu_idx] = id;
    s.idle[cpu_idx] = id;
}

/// Give up the CPU voluntarily.
pub fn yield_now() {
    schedule();
    // Free finished threads now rather than at the reaper's next turn
    // (interrupts are on here, outside the scheduler lock).
    if crate::arch::interrupts_enabled() {
        let dead = core::mem::take(&mut *GRAVE.lock());
        drop(dead);
    }
}

/// Called by the timer interrupt after EOI. `tick`: 10 ms have passed on
/// this CPU; else it only comes for a wait that ends between two ticks.
pub fn on_timer(tick: bool) {
    // Drop may run under SCHED. Deliver close notifications here instead,
    // outside that lock, even when epoll can otherwise sleep much longer.
    if tick && IO_DEFERRED.load(Ordering::Acquire) && IO_DEFERRED.swap(false, Ordering::AcqRel) {
        IO_WAITERS.wake_all();
    }
    if !tick {
        stats::SHOTS.inc();
    } else {
        let s = SCHED.lock();
        let c = cpu();
        if s.current[c] == s.idle[c] {
            stats::TICK_IDLE.inc();
        } else {
            stats::TICK_BUSY.inc();
            let thread = s.threads.get(&s.current[c]);
            if let Some(p) = thread.and_then(|t| t.process.as_ref()) {
                p.ticks.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
            }
        }
        // Idle or running alone: no preemption target. Still acknowledge
        // TLB requests and arm the next deadline. Never skip a blocked
        // or already requeued thread during a wake/sleep transition.
        let now = crate::time::uptime_us();
        if s.ready.is_empty()
            && now < s.next_scan
            && s.threads
                .get(&s.current[c])
                .is_some_and(|t| t.state == State::Running)
        {
            crate::memory::tlb::on_schedule(c);
            if s.next_scan != u64::MAX {
                crate::arch::apic::look_at(c, now, s.next_scan);
            }
            if s.current[c] == s.idle[c] {
                stats::IDLE_FAST.inc();
            } else {
                stats::SOLO_FAST.inc();
            }
            return;
        }
    }
    schedule();
}

/// When the `ticks`th tick from now comes (`uptime_us`).
fn tick_after(ticks: u64) -> u64 {
    crate::time::ticks()
        .saturating_add(ticks)
        .saturating_mul(TICK_US)
}

/// When to look again what a thread waits for: at `deadline` (`uptime_us`),
/// or at the next tick, for events nobody reports.
pub fn next_look(deadline: Option<u64>) -> u64 {
    deadline.unwrap_or(u64::MAX).min(tick_after(1))
}

/// Block the current thread until the `ticks`th timer tick from now.
pub fn sleep_ticks(ticks: u64) {
    sleep_until(tick_after(ticks));
}

/// Block the current thread until `until` (`uptime_us`), between two ticks
/// too.
pub fn sleep_until(until: u64) {
    {
        let mut s = SCHED.lock();
        let cur = s.cur();
        s.sleep_until(cur, until);
    }
    schedule();
}

/// Make a sleeping thread runnable now. A thread that is not asleep yet
/// (between checking its condition and sleeping) keeps the wake-up for its
/// next `nap_wakeable`.
pub fn wake(id: ThreadId) {
    let mut s = SCHED.lock();
    let Some(t) = s.threads.get_mut(&id) else {
        return;
    };
    match t.state {
        State::Sleeping { .. } => {
            t.state = State::Ready;
            s.ready.push_back(id);
            kick_idle(&s, 1);
        }
        State::Terminated => {}
        _ => t.wakeup = true,
    }
}

/// Forget a wake-up kept for this thread (before registering a new wait).
pub fn clear_wakeup() {
    let mut s = SCHED.lock();
    let cur = s.cur();
    s.threads.get_mut(&cur).unwrap().wakeup = false;
}

/// Sleep until `until` (`uptime_us`), unless `wake` came since the last `clear_wakeup`
/// or nap; `wake` also ends the sleep early. The caller checks again
/// afterwards what it waits for.
pub fn nap_wakeable(until: u64) {
    let were = interrupts_disable_save();
    {
        let mut s = SCHED.lock();
        let cur = s.cur();
        let t = s.threads.get_mut(&cur).unwrap();
        if core::mem::take(&mut t.wakeup) {
            drop(s);
            if were {
                interrupts_enable();
            }
            return;
        }
        s.sleep_until(cur, until);
    }
    schedule();
    if were {
        interrupts_enable();
    }
}

/// Interrupt up to `n` other CPUs that sit idle, so threads just made
/// ready run now; an idle CPU otherwise halts until its next timer tick.
fn kick_idle(s: &Scheduler, n: usize) {
    let me = cpu();
    let mut left = n;
    for c in 0..crate::smp::online().min(MAX_CPUS) {
        if left == 0 {
            break;
        }
        if c != me && s.current[c] == s.idle[c] && s.idle[c] != 0 {
            crate::smp::kick(c);
            left -= 1;
        }
    }
}

/// Counts events that may end a wait for I/O: data written to a pipe or
/// socket, space freed in one, an end closed, an eventfd changed, a
/// connection queued. Waiters read it before checking their descriptors
/// and sleep only if it has not moved since (see [`io_wait`]).
static IO_SEQ: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static IO_DEFERRED: AtomicBool = AtomicBool::new(false);
static IO_WAITERS: WaitQueue = WaitQueue::new();

/// The current I/O event count, read before checking whether a wait is
/// over.
pub fn io_seq() -> u64 {
    IO_SEQ.load(Ordering::SeqCst)
}

/// Something a thread waiting for I/O may be waiting for happened: wake
/// them all to look again (Linux wakes only the waiters of that file;
/// one queue for all keeps this simple and can't miss one).
pub fn io_event() {
    IO_SEQ.fetch_add(1, Ordering::SeqCst);
    IO_WAITERS.wake_all();
}

/// An I/O event noted without waking anyone now: for `Drop` code, which
/// may run where the scheduler's lock is held (a dead thread's last
/// reference to its process). Waiters see it within a tick.
pub fn io_event_quiet() {
    IO_SEQ.fetch_add(1, Ordering::SeqCst);
    IO_DEFERRED.store(true, Ordering::Release);
}

/// Sleep until the next I/O event after `seq` was read, or at most until
/// `until` (from [`next_look`]: the old 10 ms polling stays as a safety net
/// for events not reported, such as a TCP segment or a key press). Returns
/// at once if an event came already. True if an event ended the wait.
pub fn io_wait_until(seq: u64, until: u64) -> bool {
    let woken = IO_WAITERS.wait_until(until, || io_seq() != seq);
    if woken {
        stats::NAP_WOKEN.inc();
    }
    woken
}

/// [`io_wait_until`] a tick, or `max_ticks`.
pub fn io_wait(seq: u64, max_ticks: u64) -> bool {
    io_wait_until(seq, tick_after(max_ticks.max(1)))
}

/// A set of threads waiting for an event (e.g. "network data arrived").
pub struct WaitQueue(SpinLock<alloc::vec::Vec<ThreadId>>);

impl WaitQueue {
    pub const fn new() -> Self {
        Self(SpinLock::new(alloc::vec::Vec::new()))
    }

    /// Sleep until `wake_all` is called or `max_ticks` pass. Registering and
    /// going to sleep happen with interrupts off, so a wake-up from an
    /// interrupt handler cannot be lost in between.
    pub fn wait(&self, max_ticks: u64) {
        let were = interrupts_disable_save();
        {
            let mut s = SCHED.lock();
            let cur = s.cur();
            self.0.lock().push(cur);
            s.sleep_until(cur, tick_after(max_ticks.max(1)));
        }
        schedule();
        if were {
            interrupts_enable();
        }
    }

    /// Like `wait`, but returns at once if `changed()` is already true.
    /// It is checked while this thread is in the queue and before it
    /// sleeps, so an event signalled by changing what `changed` reads and
    /// then calling `wake_all` either is seen here or wakes this thread.
    /// True if the wait ended early (an event, not the time limit).
    /// `until`: an `uptime_us` value.
    pub fn wait_until(&self, until: u64, changed: impl Fn() -> bool) -> bool {
        let were = interrupts_disable_save();
        let cur;
        {
            let mut s = SCHED.lock();
            cur = s.cur();
            let mut q = self.0.lock();
            if changed() {
                drop(q);
                drop(s);
                if were {
                    interrupts_enable();
                }
                return true;
            }
            q.push(cur);
            drop(q);
            s.sleep_until(cur, until);
        }
        schedule();
        // Woken by the time limit: leave the queue, so a later event does
        // not cut another sleep of this thread short.
        self.0.lock().retain(|&t| t != cur);
        if were {
            interrupts_enable();
        }
        crate::time::uptime_us() < until
    }

    /// [`Self::wait_until`], for at most `max_ticks`.
    pub fn wait_unless(&self, max_ticks: u64, changed: impl Fn() -> bool) -> bool {
        self.wait_until(tick_after(max_ticks.max(1)), changed)
    }

    /// Make every waiting thread runnable now. Safe from interrupt handlers.
    pub fn wake_all(&self) {
        let waiters = core::mem::take(&mut *self.0.lock());
        if waiters.is_empty() {
            return;
        }
        let mut s = SCHED.lock();
        let mut woke = 0;
        for id in waiters {
            if let Some(t) = s.threads.get_mut(&id)
                && matches!(t.state, State::Sleeping { .. })
            {
                t.state = State::Ready;
                s.ready.push_back(id);
                woke += 1;
            }
        }
        kick_idle(&s, woke);
    }
}

/// Terminate the current thread. Its stack is freed by a later `schedule`.
pub fn exit() -> ! {
    {
        let mut s = SCHED.lock();
        let cur = s.cur();
        assert_ne!(cur, 0, "kmain must not exit");
        s.threads.get_mut(&cur).unwrap().state = State::Terminated;
    }
    EXITS.wake_all();
    schedule();
    unreachable!("terminated thread was scheduled again");
}

/// True once thread `id` has exited (or no longer exists).
pub fn is_finished(id: ThreadId) -> bool {
    SCHED
        .lock()
        .threads
        .get(&id)
        .is_none_or(|t| t.state == State::Terminated)
}

/// Wait until thread `id` has finished (polling with yield for now).
/// Threads waiting in `join`; woken whenever any thread exits.
static EXITS: WaitQueue = WaitQueue::new();

/// Wait until thread `id` has finished. Sleeps instead of spinning: a busy
/// yield loop keeps interrupts disabled almost all the time, and under some
/// emulators (and wastefully on hardware) the timer then never gets in.
pub fn join(id: ThreadId) {
    while !is_finished(id) {
        EXITS.wait(1);
    }
}

pub fn thread_count() -> usize {
    SCHED.lock().threads.len()
}

/// Thread table as text (for the `ps` syscall).
pub fn table() -> String {
    table_for(|_| true)
}

pub(crate) fn table_for(visible: impl Fn(Option<u64>) -> bool) -> String {
    use core::fmt::Write;
    let s = SCHED.lock();
    let mut out = String::from("  TID  PID  NAME         STATE\n");
    for t in s.threads.values() {
        if !visible(t.process.as_ref().map(|p| p.pid)) {
            continue;
        }
        let pid = t
            .process
            .as_ref()
            .map_or(alloc::string::String::from("-"), |p| {
                alloc::format!("{}", p.pid)
            });
        let state = match t.state {
            State::Ready => "ready",
            State::Running => "running",
            State::Sleeping { .. } => "sleeping",
            State::Terminated => "exited",
        };
        let _ = writeln!(out, "  {:>3}  {:>3}  {:<12} {}", t.id, pid, t.name, state);
    }
    out
}

/// Threads that own a kernel stack (all except kmain and AP idle threads).
#[cfg_attr(not(feature = "ktest"), allow(dead_code))]
pub fn threads_with_stacks() -> usize {
    SCHED
        .lock()
        .threads
        .values()
        .filter(|t| t.stack.is_some())
        .count()
}
