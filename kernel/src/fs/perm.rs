// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! File ownership and permission bits (owner and "others": `rwx rwx`).
//!
//! FAT has no place for an owner, so the kernel keeps a table of
//! `path -> (owner uid, mode)` for paths that have one, saved as text in
//! `/disk/perms` (root-only). Paths without an entry belong to root and are
//! readable by everyone (`0755` / `0644`); writing them is governed by the
//! sandbox rules as before.
//!
//! A Unix file system (ext2, `/data`) keeps owners and modes in its
//! inodes: there they are read from and written to the file itself, and
//! the table is not used.
//!
//! New files and directories made by a normal user are private: `0600` and
//! `0700`. Root bypasses every check. Directories need `x` to be passed
//! through and `w` + `x` to create or delete entries in them.

use super::Kind;
use crate::errno::{Errno, KResult};
use crate::sync::Mutex;
use alloc::collections::BTreeMap;
use alloc::string::String;

pub const R: u16 = 4;
pub const W: u16 = 2;
pub const X: u16 = 1;

const DB: &str = "/disk/perms";

static TABLE: Mutex<BTreeMap<String, (u32, u16)>> = Mutex::new(BTreeMap::new());

/// Normalised key: absolute path; lower case on FAT (case-insensitive).
pub(crate) fn key(path: &str) -> KResult<String> {
    let comps = super::components(path)?;
    let mut k = String::new();
    for c in &comps {
        k.push('/');
        k.push_str(c);
    }
    if k.is_empty() {
        k.push('/');
    }
    if comps.first() == Some(&"disk") {
        k.make_ascii_lowercase();
    }
    Ok(k)
}

fn allowed(uid: u32, owner: u32, mode: u16, want: u16) -> bool {
    let bits = if uid == owner { mode >> 6 } else { mode };
    uid == 0 || bits & 7 & want == want
}

/// The recorded owner and mode of `path`: from its file system if that
/// keeps them, else the table's entry (None: no entry, the defaults).
fn entry(path: &str) -> KResult<Option<(u32, u16)>> {
    if let Some(r) = super::fs_owner(path) {
        return match r {
            Ok(v) => Ok(Some(v)),
            Err(Errno::NoEnt) | Err(Errno::NotDir) => Ok(None),
            Err(e) => Err(e),
        };
    }
    Ok(TABLE.lock().get(&key(path)?).copied())
}

/// Owner and mode of `path` (defaults for paths without an entry).
pub fn info(path: &str) -> KResult<(u32, u16)> {
    if let Some(e) = entry(path)? {
        return Ok(e);
    }
    let k = key(path)?;
    if let Some(&e) = TABLE.lock().get(&k) {
        return Ok(e);
    }
    let dir = matches!(super::stat(path), Ok((Kind::Dir, _)));
    Ok((0, if dir { 0o755 } else { 0o644 }))
}

/// May `uid` access `path` with `want` (R/W/X)? Every directory on the
/// way must allow `x`. `want = 0` only checks the way there.
pub fn check(uid: u32, path: &str, want: u16) -> KResult<()> {
    if uid == 0 {
        return Ok(());
    }
    let full = key(path)?;
    // Each proper prefix "/a", "/a/b", ... is a directory on the way.
    for (i, _) in full.match_indices('/').skip(1) {
        if let Some((owner, mode)) = entry(&full[..i])?
            && !allowed(uid, owner, mode, X)
        {
            return Err(Errno::Acces);
        }
    }
    match entry(&full)? {
        Some((owner, mode)) if !allowed(uid, owner, mode, want) => Err(Errno::Acces),
        _ => Ok(()),
    }
}

/// May `uid` create or delete `path` (needs `w` + `x` on its directory)?
pub fn check_parent(uid: u32, path: &str) -> KResult<()> {
    let comps = super::components(path)?;
    let (_, parent) = comps.split_last().ok_or(Errno::Inval)?;
    let mut p = String::from("/");
    p.push_str(&parent.join("/"));
    check(uid, &p, W | X)
}

/// May `uid` delete `path`? Besides `w` + `x` on its directory, a file
/// that has an owner may only be deleted by that owner (like the sticky
/// bit on Linux's /tmp): otherwise one agent could delete another's files
/// in a directory they share.
pub fn check_delete(uid: u32, path: &str) -> KResult<()> {
    check_parent(uid, path)?;
    if uid == 0 {
        return Ok(());
    }
    match entry(path)? {
        Some((owner, _)) if owner != uid => Err(Errno::Acces),
        _ => Ok(()),
    }
}

/// Record a new file or directory; private if a normal user made it.
pub fn created(path: &str, uid: u32, dir: bool) {
    if uid == 0 {
        return;
    }
    let mode = if dir { 0o700 } else { 0o600 };
    if let Some(r) = super::fs_set_owner(path, uid, mode) {
        if let Err(e) = r {
            crate::kprintln!("[perm] could not set the owner of {}: {:?}", path, e);
        }
        return;
    }
    if let Ok(k) = key(path) {
        let mut t = TABLE.lock();
        t.insert(k, (uid, mode));
        save(&t);
    }
}

/// Forget `path` (and everything under it, for a directory).
pub fn removed(path: &str) {
    let Ok(k) = key(path) else {
        return;
    };
    let mut t = TABLE.lock();
    let inside = alloc::format!("{}/", k);
    let before = t.len();
    t.retain(|p, _| *p != k && !p.starts_with(&inside));
    if t.len() != before {
        save(&t);
    }
}

/// `old` (and what is under it) is now called `new`: owners and modes
/// move with it, and whatever `new` replaced is forgotten.
pub fn renamed(old: &str, new: &str) {
    let (Ok(a), Ok(b)) = (key(old), key(new)) else {
        return;
    };
    if a == b {
        // The same file (`rename(x, x)`, or another case of its name on
        // the disk): nothing moves, and its entry must stay.
        return;
    }
    let mut t = TABLE.lock();
    let (a_in, b_in) = (alloc::format!("{}/", a), alloc::format!("{}/", b));
    let before = t.len();
    t.retain(|p, _| *p != b && !p.starts_with(&b_in));
    let moved: alloc::vec::Vec<(String, (u32, u16))> = t
        .iter()
        .filter(|(p, _)| **p == a || p.starts_with(&a_in))
        .map(|(p, v)| (alloc::format!("{}{}", b, &p[a.len()..]), *v))
        .collect();
    t.retain(|p, _| *p != a && !p.starts_with(&a_in));
    let changed = t.len() != before || !moved.is_empty();
    t.extend(moved);
    // Not for nothing: the file is written in place.
    if changed {
        save(&t);
    }
}

/// `new` is a second name of the file `old`: it gets the same owner and
/// mode (a link must not make a private file readable by others).
pub fn linked(old: &str, new: &str) {
    if super::fs_owner(new).is_some() {
        return; // the same inode: the same owner and mode
    }
    let (Ok((owner, mode)), Ok(b)) = (info(old), key(new)) else {
        return;
    };
    let mut t = TABLE.lock();
    t.insert(b, (owner, mode));
    save(&t);
}

/// Change the mode bits (owner or root).
pub fn chmod(uid: u32, path: &str, mode: u16) -> KResult<()> {
    let (owner, _) = info(path)?;
    if uid != 0 && uid != owner {
        return Err(Errno::Acces);
    }
    if let Some(r) = super::fs_set_owner(path, owner, mode & 0o777) {
        return r;
    }
    let mut t = TABLE.lock();
    t.insert(key(path)?, (owner, mode & 0o777));
    save(&t);
    Ok(())
}

/// Put back an owner and mode recorded earlier (undo of an agent's work).
pub fn restore(path: &str, owner: u32, mode: u16) {
    if let Some(r) = super::fs_set_owner(path, owner, mode) {
        let _ = r;
        return;
    }
    if let Ok(k) = key(path) {
        let mut t = TABLE.lock();
        t.insert(k, (owner, mode));
        save(&t);
    }
}

/// Give `path` to another user (root only).
pub fn chown(uid: u32, path: &str, new_owner: u32) -> KResult<()> {
    if uid != 0 {
        return Err(Errno::Acces);
    }
    let (_, mode) = info(path)?;
    if let Some(r) = super::fs_set_owner(path, new_owner, mode) {
        return r;
    }
    let mut t = TABLE.lock();
    t.insert(key(path)?, (new_owner, mode));
    save(&t);
    Ok(())
}

/// Read `/disk/perms` after the disk is mounted. Lines: `uid mode path`
/// (mode in octal).
pub fn load() {
    let Ok(data) = super::read_file(DB) else {
        return;
    };
    let text = String::from_utf8_lossy(&data);
    let mut t = TABLE.lock();
    for line in text.lines() {
        let mut f = line.splitn(3, ' ');
        if let (Some(u), Some(m), Some(p)) = (f.next(), f.next(), f.next())
            && let (Ok(u), Ok(m), Ok(k)) = (u.parse(), u16::from_str_radix(m, 8), key(p))
        {
            t.insert(k, (u, m & 0o777));
        }
    }
    crate::kprintln!("[perm] {} entries from {}", t.len(), DB);
}

/// Write the entries for files on the disk to `/disk/perms` (the table
/// lock is held, so saves do not interleave).
fn save(t: &BTreeMap<String, (u32, u16)>) {
    let mut text = String::new();
    for (p, (u, m)) in t.iter().filter(|(p, _)| p.starts_with("/disk/")) {
        text.push_str(&alloc::format!("{} {:o} {}\n", u, m, p));
    }
    use super::file::flags;
    let r = super::file::open(DB, flags::WRITE | flags::CREATE | flags::TRUNCATE)
        .and_then(|f| f.write(text.as_bytes()));
    if let Err(e) = r
        && super::stat("/disk").is_ok()
    {
        crate::kprintln!("[perm] could not save {}: {:?}", DB, e);
    }
}
