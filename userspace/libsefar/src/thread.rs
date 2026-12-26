// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Threads inside one process (they share memory and file descriptors).
//!
//! ```ignore
//! let t = thread::spawn(|| work())?;
//! t.join();
//! ```
//! `exit` from any thread ends the whole process. Stacks (64 KiB) are
//! reused after `join`.
use crate::sys::{nr, syscall};
use crate::{Errno, Result};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, Ordering};

const STACK: usize = 64 * 1024;

type Job = Box<dyn FnOnce() + Send>;

core::arch::global_asm!(
    ".global libsefar_thread_trampoline",
    "libsefar_thread_trampoline:",
    "    mov rdi, [rsp]", // the job pointer the spawner left on the stack
    "    call {main}",
    "    ud2",
    main = sym thread_main,
);

unsafe extern "C" {
    fn libsefar_thread_trampoline();
}

extern "C" fn thread_main(job: *mut Job) -> ! {
    // SAFETY: `job` came from `Box::into_raw` in `spawn`, used exactly once.
    let f = unsafe { Box::from_raw(job) };
    f();
    syscall(nr::THREAD_EXIT, [0; 6]);
    unreachable!()
}

static FREE_STACKS: Mutex<Vec<usize>> = Mutex::new(Vec::new());

pub struct JoinHandle {
    tid: u64,
    stack: usize,
}

/// Start `f` on a new thread.
pub fn spawn(f: impl FnOnce() + Send + 'static) -> Result<JoinHandle> {
    let stack = match FREE_STACKS.lock().pop() {
        Some(s) => s,
        None => crate::mmap_anon(STACK)? as usize,
    };
    let job: *mut Job = Box::into_raw(Box::new(Box::new(f) as Job));
    let sp = stack + STACK - 16;
    // SAFETY: `sp` is inside the fresh (or returned) stack we own.
    unsafe { (sp as *mut u64).write(job as u64) };
    let r = syscall(
        nr::THREAD_SPAWN,
        [
            libsefar_thread_trampoline as *const () as u64,
            sp as u64,
            0,
            0,
            0,
            0,
        ],
    );
    if r < 0 {
        // SAFETY: the thread never started, so the job is still ours.
        drop(unsafe { Box::from_raw(job) });
        FREE_STACKS.lock().push(stack);
        return Err(Errno(-r));
    }
    Ok(JoinHandle {
        tid: r as u64,
        stack,
    })
}

impl JoinHandle {
    pub fn id(&self) -> u64 {
        self.tid
    }
    /// Wait for the thread to finish.
    pub fn join(self) -> Result<()> {
        let r = syscall(nr::THREAD_JOIN, [self.tid, 0, 0, 0, 0, 0]);
        if r < 0 {
            return Err(Errno(-r));
        }
        FREE_STACKS.lock().push(self.stack);
        Ok(())
    }
}

/// A simple mutual-exclusion lock (spins, yielding to the scheduler).
pub struct Mutex<T> {
    locked: AtomicBool,
    value: UnsafeCell<T>,
}

// SAFETY: access to `value` is serialised by `locked`.
unsafe impl<T: Send> Sync for Mutex<T> {}
unsafe impl<T: Send> Send for Mutex<T> {}

pub struct MutexGuard<'a, T>(&'a Mutex<T>);

impl<T> Mutex<T> {
    pub const fn new(v: T) -> Self {
        Mutex {
            locked: AtomicBool::new(false),
            value: UnsafeCell::new(v),
        }
    }
    pub fn lock(&self) -> MutexGuard<'_, T> {
        let mut spins = 0;
        while self
            .locked
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            spins += 1;
            if spins > 64 {
                crate::yield_now();
            } else {
                core::hint::spin_loop();
            }
        }
        MutexGuard(self)
    }
}

impl<T> core::ops::Deref for MutexGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: we hold the lock.
        unsafe { &*self.0.value.get() }
    }
}
impl<T> core::ops::DerefMut for MutexGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: we hold the lock.
        unsafe { &mut *self.0.value.get() }
    }
}
impl<T> Drop for MutexGuard<'_, T> {
    fn drop(&mut self) {
        self.0.locked.store(false, Ordering::Release);
    }
}
