// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Where threads wait, to find what makes Linux programs slow
//! (`cat /proc/sefar-sched`). A "nap" is one sleep of a timer tick
//! (10 ms) in a loop that checks again afterwards: the waits that Linux
//! ends at once when the awaited event happens. Linux shows similar
//! numbers in `/proc/<pid>/sched` and `/proc/stat`.

use crate::net::counters::Counter;
use alloc::format;
use alloc::string::String;

pub static NAP_EPOLL: Counter = Counter::new();
pub static NAP_POLL: Counter = Counter::new();
pub static NAP_SELECT: Counter = Counter::new();
pub static NAP_PIPE_READ: Counter = Counter::new();
pub static NAP_PIPE_WRITE: Counter = Counter::new();
pub static NAP_EVENTFD: Counter = Counter::new();
pub static NAP_ACCEPT: Counter = Counter::new();
pub static NAP_FUTEX: Counter = Counter::new();
/// Naps that ended early because the awaited kind of event happened.
pub static NAP_WOKEN: Counter = Counter::new();
/// Timer ticks on a CPU that was idle, and on one running a thread.
pub static TICK_IDLE: Counter = Counter::new();
pub static TICK_BUSY: Counter = Counter::new();
/// Timer interrupts between two ticks, for waits that end there.
pub static SOLO_FAST: Counter = Counter::new();
pub static IDLE_FAST: Counter = Counter::new();
pub static SHOTS: Counter = Counter::new();

/// The text of `/proc/sefar-sched`; its last line is for System Monitor,
/// which reads this file once a second.
pub fn report() -> String {
    use crate::drivers::block::{READ, WRITTEN};
    use core::sync::atomic::Ordering::Relaxed;
    let c = |x: &Counter| x.get();
    let idle = c(&TICK_IDLE);
    let busy = c(&TICK_BUSY);
    let all = (idle + busy).max(1);
    format!(
        "cpu ticks: busy {}  idle {}  ({}% idle)\n\
         naps (10 ms each): epoll {}  poll {}  select {}  pipe read {}  pipe write {}  eventfd {}  accept {}  futex {}\n\
         naps ended early by an event: {}\n\
         timer interrupts between ticks: {}  idle shortcuts: {}\n\
         solo shortcuts: {} powerd passes: {} events: {}\n\
         drives: read {}  written {} bytes\n",
        busy,
        idle,
        idle * 100 / all,
        c(&NAP_EPOLL),
        c(&NAP_POLL),
        c(&NAP_SELECT),
        c(&NAP_PIPE_READ),
        c(&NAP_PIPE_WRITE),
        c(&NAP_EVENTFD),
        c(&NAP_ACCEPT),
        c(&NAP_FUTEX),
        c(&NAP_WOKEN),
        c(&SHOTS),
        c(&IDLE_FAST),
        c(&SOLO_FAST),
        crate::power::PASSES.load(Relaxed),
        crate::power::EVENTS.load(Relaxed),
        READ.load(Relaxed),
        WRITTEN.load(Relaxed),
    )
}
