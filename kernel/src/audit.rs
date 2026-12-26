// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Kernel audit log: an append-only record of security-relevant actions.
//!
//! Entries are written by the kernel, not by the process: a sandboxed
//! process can add entries (tagged with its pid and name) but can never
//! edit or delete them. Kept in memory (last 256) and appended to
//! /disk/audit.log when a disk is mounted.

use crate::process::Process;
use crate::sync::SpinLock;
use alloc::collections::VecDeque;
use alloc::string::String;

static RING: SpinLock<VecDeque<String>> = SpinLock::new(VecDeque::new());
pub const LOG_PATH: &str = "/disk/audit.log";

pub fn record(p: &Process, msg: &str) {
    let clean: String = msg
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(400)
        .collect();
    // An agent's lines name the agent (its identity, not the program's).
    let uid = p.sandbox.lock().uid;
    let who = if crate::agents::is_agent(uid) {
        alloc::format!(
            " agent={}",
            crate::agents::name(uid).unwrap_or_else(|| alloc::format!("{}", uid))
        )
    } else {
        String::new()
    };
    let line = alloc::format!(
        "[{}.{:03}] pid {} {}{}: {}\n",
        crate::time::uptime_ms() / 1000,
        crate::time::uptime_ms() % 1000,
        p.pid,
        p.name(),
        who,
        clean
    );
    write_line(line);
}

/// A line from the kernel itself (no process acted), e.g. the power button.
pub fn record_kernel(msg: &str) {
    let line = alloc::format!(
        "[{}.{:03}] pid 0 kernel: {}\n",
        crate::time::uptime_ms() / 1000,
        crate::time::uptime_ms() % 1000,
        msg
    );
    write_line(line);
}

fn write_line(line: String) {
    crate::serial::log(format_args!("[audit] {}", line));
    {
        let mut r = RING.lock();
        if r.len() == 256 {
            r.pop_front();
        }
        r.push_back(line.clone());
    }
    if crate::fs::stat("/disk").is_ok() {
        use crate::fs::file::{self, flags::*};
        if let Ok(f) = file::open(LOG_PATH, WRITE | CREATE | APPEND) {
            let _ = f.write(line.as_bytes());
        }
    }
}

pub fn recent() -> alloc::vec::Vec<String> {
    RING.lock().iter().cloned().collect()
}
