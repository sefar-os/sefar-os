// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The key of the person who is logged in (docs/passwords-plan.md).
//!
//! Kept wrapped in /disk/vault, which is root's alone (mode 0600), and open
//! only in this process, from login to logout. A program is given a key of
//! its own through a pipe, never this one. Nothing here prints a key or a
//! password.

use alloc::string::String;
use alloc::vec::Vec;
use libsefar::{self as os, crypto::pbkdf2_sha256, o, users::read_file};
use sefar_vault::{Entry, KEY, Key, parse};

const FILE: &str = "/disk/vault";
const NEW: &str = "/disk/vault.new";
/// Entries a password no longer opens, in case the old one is remembered.
const OLD: &str = "/disk/vault.old";
/// More than for logging in: this file is worth guessing at without the
/// computer.
const ROUNDS: u32 = 200_000;

pub struct Vault {
    name: String,
    key: Key,
}

fn from_password(password: &str, salt: &[u8], rounds: u32) -> Key {
    Key::new(pbkdf2_sha256(password.as_bytes(), salt, rounds))
}

/// The entries there are; None if there is a file that cannot be read, or
/// that is not root's: it must not be replaced as if it were empty.
fn entries(path: &str) -> Option<Vec<Entry>> {
    if os::stat(path).is_err() {
        return Some(Vec::new());
    }
    if !closed_to_others(path) {
        return None;
    }
    read_file(path).map(|t| parse(&t))
}

/// Is `path` root's, and nobody else's to read? The mode of a file on the
/// disk is kept beside it: after a power cut it can be missing, and is then
/// put back.
fn closed_to_others(path: &str) -> bool {
    let Ok((0, mode)) = os::perm(path) else {
        return false;
    };
    mode == 0o600 || os::chmod(path, 0o600).is_ok() && os::perm(path) == Ok((0, 0o600))
}

/// Write `list` to `path`: a new file, closed to everybody else before
/// anything is in it, then put in the old one's place.
fn save(path: &str, list: &[Entry]) -> Option<()> {
    let text: String = list.iter().map(Entry::line).collect();
    let _ = os::unlink(NEW);
    let made = (|| {
        let fd = os::open(NEW, o::WRITE | o::CREATE | o::TRUNCATE).ok()?;
        let written = closed_to_others(NEW) && write_all(fd, text.as_bytes());
        let closed = os::close(fd).is_ok();
        (written && closed).then_some(())?;
        os::rename_over(NEW, path).ok()?;
        closed_to_others(path).then_some(())
    })();
    if made.is_none() {
        let _ = os::unlink(NEW);
        os::eprintln!("desktop: cannot write {}", path);
    }
    made
}

fn write_all(fd: u64, mut b: &[u8]) -> bool {
    while !b.is_empty() {
        match os::write(fd, b) {
            Ok(n @ 1..) => b = &b[n..],
            _ => return false,
        }
    }
    true
}

fn wrap(name: &str, password: &str, key: &Key) -> Option<Entry> {
    let (mut salt, mut nonce) = ([0; 16], [0; 12]);
    os::getrandom(&mut salt);
    os::getrandom(&mut nonce);
    let kek = from_password(password, &salt, ROUNDS);
    Entry::seal(name, ROUNDS, salt, nonce, &kek, key)
}

impl Vault {
    /// Someone logged in with `password`: open their key, or make one the
    /// first time. If the password was changed without the old one (by an
    /// administrator, or on the text console) nobody can open the key: it
    /// is put aside and a new one made.
    pub fn unlock(name: &str, password: &str) -> Option<Vault> {
        let mut all = entries(FILE)?;
        let mine = || all.iter().filter(|e| e.name == name);
        let key = mine().find_map(|e| e.open(&from_password(password, &e.salt, e.rounds)));
        if let Some(key) = key {
            return Some(Vault {
                name: name.into(),
                key,
            });
        }
        let lost: Vec<Entry> = mine().cloned().collect();
        if !lost.is_empty() {
            let mut old = entries(OLD)?;
            old.extend(lost);
            save(OLD, &old)?;
            os::audit(&alloc::format!(
                "vault of {name}: the password was changed without the old one; new vault"
            ));
        }
        let mut k = [0; KEY];
        os::getrandom(&mut k);
        let key = Key::new(k);
        all.retain(|e| e.name != name);
        all.push(wrap(name, password, &key)?);
        save(FILE, &all)?;
        Some(Vault {
            name: name.into(),
            key,
        })
    }

    /// `name`, who has just proved the old password, is about to have another
    /// one. If the key is theirs it is wrapped with that one too: whichever password the disk has after a
    /// power cut opens it. Call `settle` once the new one is saved.
    pub fn prepare(&self, name: &str, password: &str) -> bool {
        if name != self.name {
            return true;
        }
        let Some(mut all) = entries(FILE) else {
            return false;
        };
        let Some(e) = wrap(name, password, &self.key) else {
            return false;
        };
        all.push(e);
        save(FILE, &all).is_some()
    }

    /// Forget the wrapping with the old password.
    pub fn settle(&self, name: &str) {
        if name != self.name {
            return;
        }
        if let Some(mut all) = entries(FILE)
            && let Some(last) = all.iter().rposition(|e| e.name == name)
        {
            let e = all.remove(last);
            all.retain(|e| e.name != name);
            all.push(e);
            let _ = save(FILE, &all);
        }
    }

    /// A pipe that holds the key of program `id` and nothing else, for its
    /// standard input. The caller closes it.
    pub fn pipe_for(&self, id: &str) -> Option<u64> {
        let (r, w) = os::pipe().ok()?;
        let ok = write_all(w, self.key.for_program(id).bytes());
        let _ = os::close(w);
        if !ok {
            let _ = os::close(r);
            return None;
        }
        Some(r)
    }
}

/// The account is gone: so are its keys. A later account of the same name
/// is somebody else's.
pub fn forget(name: &str) {
    for path in [FILE, OLD] {
        if let Some(mut all) = entries(path)
            && all.iter().any(|e| e.name == name)
        {
            all.retain(|e| e.name != name);
            let _ = save(path, &all);
        }
    }
}
