// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Undo an agent's changes to files (roadmap phase C, step 11; ADR 0024).
//!
//! Before an agent (`agents::is_agent`) first changes a path (opens it for
//! writing, deletes it, makes it as a folder, or changes its mode), the
//! kernel keeps what was there: the file's contents, its owner and mode, or
//! the fact that nothing was there. The first change of a path is the one
//! kept; later changes by the same agent add nothing, so rewriting a file
//! many times costs nothing more.
//!
//! - The journal is in kernel memory only: no agent can read or change it.
//!   It is lost when the computer restarts.
//! - It is limited (per file, per agent, in all). A change whose earlier
//!   state does not fit is refused, not let through unrecorded: otherwise an
//!   agent could fill the journal and then destroy something for good.
//! - When someone else (a person, root, another agent) later changes a path
//!   in an agent's journal, the entry is marked; undo leaves that path as it
//!   is and says so, rather than overwrite the later work.
//! - Only the person at the screen (the display owner, not an agent) can
//!   list or undo. Undo first ends the agent's running programs, so a file
//!   it still has open cannot be written after it is put back.

use crate::errno::{Errno, KResult};
use crate::fs::{self, Kind, perm};
use crate::process::Process;
use crate::sync::Mutex;
use alloc::string::String;
use alloc::vec::Vec;

const PER_FILE: usize = 2 << 20;
const PER_AGENT: usize = 16 << 20;
const TOTAL: usize = 64 << 20;

enum Before {
    /// Nothing was there: undo removes what the agent made.
    Missing,
    /// A file: its contents, owner and mode.
    File(Vec<u8>, u32, u16),
    /// A folder: its owner and mode.
    Dir(u32, u16),
}

struct Entry {
    uid: u32,
    /// Normalised path (the permission table's key).
    path: String,
    before: Before,
    /// Someone else changed the path after the agent did.
    changed_later: bool,
}

impl Entry {
    fn size(&self) -> usize {
        match &self.before {
            Before::File(d, _, _) => d.len(),
            _ => 0,
        }
    }
}

static JOURNAL: Mutex<Vec<Entry>> = Mutex::new(Vec::new());

/// Called before `p` changes `path`, after its permission checks passed.
/// An agent's first change of a path records what was there; anyone else's
/// change marks agents' entries for that path.
pub fn note(p: &Process, path: &str) -> KResult<()> {
    let uid = p.sandbox.lock().uid;
    let key = perm::key(path)?;
    if !crate::agents::is_agent(uid) {
        mark_others(uid, &key);
        return Ok(());
    }
    mark_others(uid, &key);
    if JOURNAL.lock().iter().any(|e| e.uid == uid && e.path == key) {
        return Ok(());
    }
    // Read what is there without holding the journal lock (file I/O).
    let before = match fs::stat(&key) {
        Err(_) => Before::Missing,
        Ok((Kind::Dir, _)) => {
            let (o, m) = perm::info(&key)?;
            Before::Dir(o, m)
        }
        Ok((_, size)) => {
            if size as usize > PER_FILE {
                return refuse(p, &key, "the file is too large to keep a copy");
            }
            let (o, m) = perm::info(&key)?;
            Before::File(fs::read_file(&key)?, o, m)
        }
    };
    let mut j = JOURNAL.lock();
    if j.iter().any(|e| e.uid == uid && e.path == key) {
        return Ok(());
    }
    let entry = Entry {
        uid,
        path: key.clone(),
        before,
        changed_later: false,
    };
    let mine: usize = j.iter().filter(|e| e.uid == uid).map(Entry::size).sum();
    let all: usize = j.iter().map(Entry::size).sum();
    if mine + entry.size() > PER_AGENT || all + entry.size() > TOTAL {
        drop(j);
        return refuse(p, &key, "the undo journal is full");
    }
    j.push(entry);
    Ok(())
}

fn mark_others(uid: u32, key: &str) {
    for e in JOURNAL.lock().iter_mut() {
        if e.uid != uid && e.path == key {
            e.changed_later = true;
        }
    }
}

fn refuse(p: &Process, key: &str, why: &str) -> KResult<()> {
    crate::audit::record(
        p,
        &alloc::format!(
            "change of {} refused: {} (it could not be undone)",
            key,
            why
        ),
    );
    Err(Errno::NoSpc)
}

/// Only the person at the screen, never an agent.
fn person(p: &Process) -> KResult<()> {
    if crate::input::owner() != p.pid || crate::agents::is_agent(p.sandbox.lock().uid) {
        return Err(Errno::Acces);
    }
    Ok(())
}

/// What could be undone: one line per path, `UID:NAME STATE PATH`, where STATE is
/// `new` (the agent made it), `changed`, or `kept` (someone else changed it
/// later; undo leaves it).
pub fn list(p: &Process) -> KResult<String> {
    person(p)?;
    let rows: Vec<(u32, &'static str, String)> = JOURNAL
        .lock()
        .iter()
        .map(|e| {
            let state = if e.changed_later {
                "kept"
            } else if matches!(e.before, Before::Missing) {
                "new"
            } else {
                "changed"
            };
            (e.uid, state, e.path.clone())
        })
        .collect();
    // Names are looked up without the journal lock (may read the disk).
    let mut out = String::new();
    for (uid, state, path) in rows {
        let name = crate::agents::name(uid).unwrap_or_default();
        out.push_str(&alloc::format!("{}:{} {} {}\n", uid, name, state, path));
    }
    Ok(out)
}

/// Keep agent `uid`'s changes: forget what was there before, so they can
/// no longer be undone and the journal has room again (the person only).
pub fn keep(p: &Process, uid: u32) -> KResult<usize> {
    person(p)?;
    if !crate::agents::is_agent(uid) {
        return Err(Errno::Inval);
    }
    let n = {
        let mut j = JOURNAL.lock();
        let before = j.len();
        j.retain(|e| e.uid != uid);
        before - j.len()
    };
    let name = crate::agents::name(uid).unwrap_or_default();
    crate::audit::record(
        p,
        &alloc::format!(
            "changes of agent {} (uid {}) kept: {} entries forgotten",
            name,
            uid,
            n
        ),
    );
    Ok(n)
}

/// Put back everything agent `uid` changed, newest first, and say what was
/// done. Paths someone else changed later are left as they are.
pub fn undo(p: &Process, uid: u32) -> KResult<String> {
    person(p)?;
    if !crate::agents::is_agent(uid) {
        return Err(Errno::Inval);
    }
    // End the agent's programs first: a file it still has open must not be
    // written after it is put back.
    for _ in 0..200 {
        let running: Vec<_> = crate::process::all()
            .into_iter()
            .filter(|q| q.sandbox.lock().uid == uid)
            .collect();
        if running.is_empty() {
            break;
        }
        for q in &running {
            crate::process::kill(q);
        }
        crate::time::sleep_ms(10);
    }
    let mine: Vec<Entry> = {
        let mut j = JOURNAL.lock();
        let (mine, rest): (Vec<Entry>, Vec<Entry>) = j.drain(..).partition(|e| e.uid == uid);
        *j = rest;
        mine
    };
    let mut report = String::new();
    let (mut done, mut kept) = (0, 0);
    for e in mine.iter().rev() {
        if e.changed_later {
            kept += 1;
            report.push_str(&alloc::format!(
                "kept {} (changed later by someone else)\n",
                e.path
            ));
            continue;
        }
        match put_back(e) {
            Ok(()) => done += 1,
            Err(err) => {
                kept += 1;
                report.push_str(&alloc::format!("kept {} ({:?})\n", e.path, err));
            }
        }
    }
    let name = crate::agents::name(uid).unwrap_or_default();
    crate::audit::record(
        p,
        &alloc::format!(
            "undo of agent {} (uid {}): {} put back, {} kept",
            name,
            uid,
            done,
            kept
        ),
    );
    Ok(alloc::format!("put back {}\n{}", done, report))
}

fn put_back(e: &Entry) -> KResult<()> {
    let path = e.path.as_str();
    let now = fs::stat(path).ok().map(|(k, _)| k);
    match &e.before {
        Before::Missing => {
            if now.is_some() {
                fs::remove(path)?;
                perm::removed(path);
            }
        }
        Before::Dir(o, m) => {
            match now {
                Some(Kind::Dir) => {}
                Some(_) => {
                    fs::remove(path)?;
                    fs::make_dir(path)?;
                }
                None => fs::make_dir(path)?,
            }
            perm::restore(path, *o, *m);
        }
        Before::File(data, o, m) => {
            if now == Some(Kind::Dir) {
                fs::remove(path)?;
            }
            use fs::file::flags;
            let f = fs::file::open(path, flags::WRITE | flags::CREATE | flags::TRUNCATE)?;
            let mut at = 0;
            while at < data.len() {
                let n = f.write(&data[at..])?;
                if n == 0 {
                    return Err(Errno::Io);
                }
                at += n;
            }
            perm::restore(path, *o, *m);
        }
    }
    Ok(())
}
