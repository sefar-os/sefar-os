// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Files and folders with everything in them: copied, deleted, counted.
//! Shared by the desktop's Files window and `/bin/filejob`, which does the
//! long work outside the desktop.
//!
//! What takes long reports each step to a `Step` and stops when it says so.

use crate::{self as os, Errno, Result, o};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// The person stopped it (ECANCELED).
pub const STOPPED: Errno = Errno(125);
/// The disk is full (ENOSPC).
pub const FULL: Errno = Errno(28);

/// Told what was just done (the name being worked on, bytes, files) and
/// asked whether to go on.
pub type Step<'a> = &'a mut dyn FnMut(&str, u64, u64) -> bool;

/// One write holds the whole volume in the kernel, and a slow USB drive
/// needs a second and more for 64 KiB: pieces shrink until one takes about
/// a tenth of a second, so that other programs get their turn between them.
const LEAST: usize = 4 * 1024;
const MOST: usize = 256 * 1024;

pub fn join(dir: &str, name: &str) -> String {
    if dir.ends_with('/') {
        format!("{dir}{name}")
    } else {
        format!("{dir}/{name}")
    }
}

/// The last part of a path.
pub fn name_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

pub fn is_dir(p: &str) -> bool {
    os::stat(p).is_ok_and(|s| s.kind == 2)
}

/// `name`, or `name 2`, `name 3`… (before the extension) if `dir` has it,
/// or `taken` says so.
pub fn free_name(dir: &str, name: &str, taken: impl Fn(&str) -> bool) -> String {
    let (base, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    let mut n = 1;
    loop {
        let cand = if n == 1 {
            String::from(name)
        } else {
            format!("{} {}{}", base, n, ext)
        };
        if os::stat(&join(dir, &cand)).is_err() && !taken(&cand) {
            return cand;
        }
        n += 1;
    }
}

/// Bytes and files in `path`.
pub fn measure(path: &str) -> (u64, u64) {
    if !is_dir(path) {
        return (os::stat(path).map_or(0, |s| s.size), 1);
    }
    os::readdir(path)
        .unwrap_or_default()
        .iter()
        .map(|(_, n)| measure(&join(path, n)))
        .fold((0, 1), |a, b| (a.0 + b.0, a.1 + b.1))
}

/// Delete `path`; a folder with everything in it.
pub fn remove_all(path: &str, dir: bool) -> Result<()> {
    remove_with(path, dir, &mut |_, _, _| true)
}

pub fn remove_with(path: &str, dir: bool, step: Step) -> Result<()> {
    if dir {
        for (k, name) in os::readdir(path)? {
            remove_with(&join(path, &name), k == 'd', step)?;
        }
    }
    if !step(name_of(path), 0, 0) {
        return Err(STOPPED);
    }
    os::unlink(path)?;
    step(name_of(path), 0, 1);
    Ok(())
}

/// Copy `src` (a folder with everything in it) to `dst`, which does not
/// exist yet, keeping who owns each file and who may use it. If it fails or
/// is stopped part way, what was copied is taken away again: nothing half
/// done stays.
pub fn copy_tree(src: &str, dst: &str, step: Step) -> Result<()> {
    let r = copy_inner(src, dst, step);
    if r.is_err() {
        let _ = remove_all(dst, is_dir(dst));
    }
    r
}

fn copy_inner(src: &str, dst: &str, step: Step) -> Result<()> {
    if is_dir(src) {
        os::mkdir(dst)?;
        keep_owner(src, dst);
        for (_, name) in os::readdir(src)? {
            copy_inner(&join(src, &name), &join(dst, &name), step)?;
        }
        step(name_of(src), 0, 1);
        return Ok(());
    }
    let from = os::open(src, o::READ)?;
    let to = match os::open(dst, o::WRITE | o::CREATE | o::TRUNCATE) {
        Ok(fd) => fd,
        Err(e) => {
            let _ = os::close(from);
            return Err(e);
        }
    };
    let r = copy_bytes(from, to, name_of(src), step);
    let _ = os::close(from);
    // A failed close of the copy is a failure.
    let r = r.and(os::close(to));
    keep_owner(src, dst);
    r
}

fn copy_bytes(from: u64, to: u64, name: &str, step: Step) -> Result<()> {
    let mut buf: Vec<u8> = alloc::vec![0u8; MOST];
    let mut piece = 16 * 1024;
    loop {
        if !step(name, 0, 0) {
            return Err(STOPPED);
        }
        let n = os::read(from, &mut buf[..piece])?;
        if n == 0 {
            step(name, 0, 1);
            return Ok(());
        }
        let began = os::uptime_ms();
        let mut done = 0;
        while done < n {
            match os::write(to, &buf[done..n])? {
                0 => return Err(FULL),
                k => done += k,
            }
        }
        match os::uptime_ms().saturating_sub(began) {
            0..=20 if n == piece => piece = (piece * 2).min(MOST),
            0..=120 => {}
            _ => piece = (piece / 2).max(LEAST),
        }
        step(name, n as u64, 0);
    }
}

/// Give the copy `dst` the owner and rights of `src` (the desktop copies as
/// root: a private file must not become everyone's).
fn keep_owner(src: &str, dst: &str) {
    if let Ok(want) = os::perm(src)
        && os::perm(dst).ok() != Some(want)
    {
        let _ = os::chown(dst, want.0);
        let _ = os::chmod(dst, want.1);
    }
}
