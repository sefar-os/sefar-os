// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Synchronisation primitives.
//!
//! `SpinLock` disables interrupts while held, so an interrupt handler on the
//! same CPU can never deadlock against the code it interrupted.
//!
//! Lock order (acquire left before right, never the reverse):
//! scheduler -> kstack slots -> heap -> kernel address space (vmm) -> pmm
//!
//! `Mutex` (sleeping, interrupts stay on) is taken before any SpinLock:
//! fat -> block device -> (spin locks above)

use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};
use core::panic::Location;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, Ordering};

pub struct SpinLock<T> {
    locked: AtomicBool,
    /// Who took it last, for `lockup`.
    by: AtomicPtr<Location<'static>>,
    data: UnsafeCell<T>,
}

// SAFETY: access to `data` is serialised by `locked`.
unsafe impl<T: Send> Sync for SpinLock<T> {}
// SAFETY: moving the lock moves the data; requires T: Send.
unsafe impl<T: Send> Send for SpinLock<T> {}

impl<T> SpinLock<T> {
    pub const fn new(value: T) -> Self {
        Self {
            locked: AtomicBool::new(false),
            by: AtomicPtr::new(core::ptr::null_mut()),
            data: UnsafeCell::new(value),
        }
    }

    /// The caller's place in the kernel is kept for /proc/sefar-locks.
    #[track_caller]
    pub fn lock(&self) -> SpinLockGuard<'_, T> {
        let at = Location::caller();
        let were_enabled = crate::arch::interrupts_disable_save();
        let start = crate::time::rdtsc();
        let mut rounds = 0u32;
        while self
            .locked
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            core::hint::spin_loop();
            rounds = rounds.wrapping_add(1);
            if rounds.is_multiple_of(1 << 20) {
                crate::lockup::spins(start, at, &self.by);
            }
        }
        if rounds >= 1 << 20 {
            crate::lockup::got_it();
        }
        self.by.store(crate::lockup::place(at), Ordering::Relaxed);
        let since = crate::time::rdtsc();
        crate::stalls::spin_waited(since.saturating_sub(start), at);
        SpinLockGuard {
            lock: self,
            were_enabled,
            since,
            at,
        }
    }
}

pub struct SpinLockGuard<'a, T> {
    lock: &'a SpinLock<T>,
    were_enabled: bool,
    /// TSC when the lock was taken, and by which line of the kernel.
    since: u64,
    at: &'static Location<'static>,
}

impl<T> Deref for SpinLockGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: the guard proves exclusive access.
        unsafe { &*self.lock.data.get() }
    }
}

impl<T> DerefMut for SpinLockGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: the guard proves exclusive access.
        unsafe { &mut *self.lock.data.get() }
    }
}

impl<T> Drop for SpinLockGuard<'_, T> {
    fn drop(&mut self) {
        let held = crate::time::rdtsc().saturating_sub(self.since);
        self.lock.locked.store(false, Ordering::Release);
        crate::stalls::spin_held(held, self.at);
        if self.were_enabled {
            crate::arch::interrupts_enable();
        }
    }
}

/// A lock for long operations (disk I/O). Waiters yield to the scheduler
/// instead of spinning with interrupts off. Never use from interrupt context.
pub struct Mutex<T> {
    locked: AtomicBool,
    /// Who took it last, for `lockup`.
    by: AtomicPtr<Location<'static>>,
    /// Threads asleep until it is free, and how many.
    queue: crate::sched::WaitQueue,
    asleep: AtomicU32,
    /// The thread (id + 1) that has waited long: it is the next one, whoever
    /// comes first. 0: anybody.
    turn: AtomicU64,
    data: UnsafeCell<T>,
}

// SAFETY: access to `data` is serialised by `locked`.
unsafe impl<T: Send> Sync for Mutex<T> {}
// SAFETY: moving the mutex moves the data; requires T: Send.
unsafe impl<T: Send> Send for Mutex<T> {}

impl<T> Mutex<T> {
    pub const fn new(value: T) -> Self {
        Self {
            locked: AtomicBool::new(false),
            by: AtomicPtr::new(core::ptr::null_mut()),
            queue: crate::sched::WaitQueue::new(),
            asleep: AtomicU32::new(0),
            turn: AtomicU64::new(0),
            data: UnsafeCell::new(value),
        }
    }

    /// The caller's place in the kernel is kept for /proc/sefar-locks.
    #[track_caller]
    pub fn lock(&self) -> MutexGuard<'_, T> {
        let at = Location::caller();
        let start = crate::time::now_us();
        let mut spins = 0u32;
        let mut me = 0;
        let mine = |me: u64| matches!(self.turn.load(Ordering::SeqCst), t if t == 0 || t == me);
        while !mine(me)
            || self
                .locked
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::Relaxed)
                .is_err()
        {
            // Yield a few times, then sleep until it is free.
            if me == 0 {
                me = crate::sched::current() + 1;
            }
            spins += 1;
            if spins < 8 {
                crate::sched::yield_now();
            } else {
                // Threads that wake at the same tick come in the same order
                // each time: without a turn, the last may never get it.
                if spins > 9 {
                    let _ = self
                        .turn
                        .compare_exchange(0, me, Ordering::SeqCst, Ordering::Relaxed);
                }
                self.asleep.fetch_add(1, Ordering::SeqCst);
                self.queue
                    .wait_unless(1, || mine(me) && !self.locked.load(Ordering::SeqCst));
                self.asleep.fetch_sub(1, Ordering::SeqCst);
            }
            if spins.is_multiple_of(200) {
                crate::lockup::sleeps(Some(at), &self.by);
            }
        }
        if spins >= 200 {
            crate::lockup::sleeps(None, &self.by);
        }
        if me != 0 {
            let _ = self
                .turn
                .compare_exchange(me, 0, Ordering::SeqCst, Ordering::Relaxed);
        }
        self.by.store(crate::lockup::place(at), Ordering::Relaxed);
        let since = crate::time::now_us();
        crate::stalls::MUTEX_WAITED.note(since.saturating_sub(start), at);
        MutexGuard {
            lock: self,
            since,
            at,
        }
    }
}

pub struct MutexGuard<'a, T> {
    lock: &'a Mutex<T>,
    /// When the lock was taken (µs since boot), and by which line.
    since: u64,
    at: &'static Location<'static>,
}

impl<T> Deref for MutexGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: the guard proves exclusive access.
        unsafe { &*self.lock.data.get() }
    }
}

impl<T> DerefMut for MutexGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: the guard proves exclusive access.
        unsafe { &mut *self.lock.data.get() }
    }
}

impl<T> Drop for MutexGuard<'_, T> {
    fn drop(&mut self) {
        let held = crate::time::now_us().saturating_sub(self.since);
        self.lock.locked.store(false, Ordering::SeqCst);
        // With interrupts off this CPU may hold the scheduler's lock: the
        // sleepers then look by themselves at the next tick.
        if self.lock.asleep.load(Ordering::SeqCst) != 0 && crate::arch::interrupts_enabled() {
            self.lock.queue.wake_all();
        }
        crate::stalls::MUTEX_HELD.note(held, self.at);
    }
}
