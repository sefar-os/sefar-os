// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Agent identities.
//!
//! An agent is a program acting for someone (the AI assistant, or anything
//! started with `agent NAME ...`). The kernel gives each agent its own user
//! id, from `FIRST_UID` up, so the usual file ownership keeps agents apart:
//! what an agent creates is private to it (0600 / 0700), and its home
//! directory `/disk/agents/NAME` is 0700. Another agent, a sandboxed
//! program or a normal user cannot read, list or change it; root can.
//!
//! The identity is not the agent's to choose:
//! - only a process that is not an agent may become one, once: an agent,
//!   and every program it starts, keeps its identity for good;
//! - the id belongs to (the launching user, NAME), so a user can only ever
//!   become their own agents, never someone else's;
//! - an agent's uid is not root, so it cannot `setuid` away, and children
//!   inherit it.
//!
//! The table `uid owner name` is kept in `/disk/agents.db` (root only), so an
//! agent finds its files again after a restart.

use crate::errno::{Errno, KResult};
use crate::fs;
use crate::sync::Mutex;
use alloc::string::String;
use alloc::vec::Vec;

/// First user id given to agents (people's ids stay below it).
pub const FIRST_UID: u32 = 100_000;
const DB: &str = "/disk/agents.db";
const MAX_AGENTS: usize = 4096;

struct Entry {
    uid: u32,
    owner: u32,
    name: String,
}

static TABLE: Mutex<Vec<Entry>> = Mutex::new(Vec::new());
static LOADED: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Is `uid` an agent's?
pub fn is_agent(uid: u32) -> bool {
    uid >= FIRST_UID
}

/// Names are short and plain: lower-case letters, digits and `-`.
fn valid_name(n: &str) -> bool {
    (1..=32).contains(&n.len())
        && n.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !n.starts_with('-')
}

fn load(t: &mut Vec<Entry>) {
    if LOADED.swap(true, core::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let text = fs::read_file(DB).unwrap_or_default();
    for line in String::from_utf8_lossy(&text).lines() {
        let mut w = line.split_whitespace();
        if let (Some(u), Some(o), Some(n)) = (w.next(), w.next(), w.next())
            && let (Ok(uid), Ok(owner)) = (u.parse::<u32>(), o.parse::<u32>())
            && is_agent(uid)
            && valid_name(n)
            && !t.iter().any(|e| e.uid == uid)
        {
            t.push(Entry {
                uid,
                owner,
                name: n.into(),
            });
        }
    }
}

fn save(t: &[Entry]) {
    let mut text = String::new();
    for e in t {
        text.push_str(&alloc::format!("{} {} {}\n", e.uid, e.owner, e.name));
    }
    use fs::file::flags;
    let r = fs::file::open(DB, flags::WRITE | flags::CREATE | flags::TRUNCATE)
        .and_then(|f| f.write(text.as_bytes()));
    if r.is_err() && fs::stat("/disk").is_ok() {
        crate::kprintln!("[agents] could not save {}", DB);
    }
}

/// The home directory of agent `name` started by `owner`.
pub fn home(owner: u32, name: &str) -> String {
    if owner == 0 {
        alloc::format!("/disk/agents/{}", name)
    } else {
        alloc::format!("/disk/agents/{}-u{}", name, owner)
    }
}

/// The uid of agent `name` for `owner`, made on first use.
fn uid_for(owner: u32, name: &str) -> KResult<u32> {
    let mut t = TABLE.lock();
    load(&mut t);
    if let Some(e) = t.iter().find(|e| e.owner == owner && e.name == name) {
        return Ok(e.uid);
    }
    if t.len() >= MAX_AGENTS {
        return Err(Errno::NoSpc);
    }
    let uid = t.iter().map(|e| e.uid + 1).max().unwrap_or(FIRST_UID);
    t.push(Entry {
        uid,
        owner,
        name: name.into(),
    });
    save(&t);
    Ok(uid)
}

/// Name of the agent with `uid` (for the audit log and `ps`).
pub fn name(uid: u32) -> Option<String> {
    let mut t = TABLE.lock();
    load(&mut t);
    t.iter().find(|e| e.uid == uid).map(|e| e.name.clone())
}

/// Turn a process of user `uid` into agent `name`. An agent (and so any
/// program an agent started) can never become another one. Returns the
/// agent's uid and home directory (made, private to it, when `/disk`
/// exists).
pub fn begin(uid: u32, name: &str) -> KResult<(u32, String)> {
    if is_agent(uid) {
        return Err(Errno::Perm);
    }
    if !valid_name(name) {
        return Err(Errno::Inval);
    }
    let agent = uid_for(uid, name)?;
    let home = home(uid, name);
    if fs::stat("/disk").is_ok() {
        let _ = fs::make_dir("/disk/agents");
        match fs::make_dir(&home) {
            Ok(()) | Err(Errno::Exist) => {}
            Err(e) => return Err(e),
        }
        // Private to the agent, whatever was recorded before.
        fs::perm::created(&home, agent, true);
    }
    Ok((agent, home))
}
