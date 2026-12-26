// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! `filejob UID`: copies, moves and deletes for the desktop's Files window,
//! outside the desktop, so that the pointer and the windows go on while a
//! slow drive works.
//!
//! The desktop starts it as root and names the person logged in: the
//! kernel then checks every file operation as that person (`fs_as`), as it
//! does for the Files window itself. Started by anyone else it has only
//! their own rights.
//!
//! Standard input: what to do, each part ended by a NUL, an empty part at
//! the end: `copy`, `move`, `delete` or `purge` (from the Trash, with the
//! note of where the thing was), the folder to put things in (`-` when
//! deleting), then the paths. Anything after that, or the end of the
//! input, means stop: what is half copied is taken away again.
//!
//! Standard output, a line each: `total BYTES FILES`, `at BYTES FILES
//! NAME`, `made NAME`, `failed ERRNO NAME`, and at last `end` or `stopped`.
#![no_std]
#![no_main]
extern crate alloc;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use libsefar::tree::{self, FULL, STOPPED, is_dir, join, name_of};
use libsefar::{self as os, Errno, entry};

entry!(main);

/// How often the desktop hears where it is, in ms.
const EVERY: u64 = 100;
/// "On another disk" (EXDEV): a move must copy.
const OTHER_DISK: Errno = Errno(18);

fn say(line: &str) {
    // A name may hold anything but a slash; a line must stay one line.
    let mut t: String = line
        .chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .collect();
    t.push('\n');
    let mut rest = t.as_bytes();
    while let Ok(n @ 1..) = os::write(1, rest) {
        rest = &rest[n..];
        if rest.is_empty() {
            break;
        }
    }
}

/// The parts of what to do; None if the input ended early.
fn asked() -> Option<Vec<String>> {
    let mut parts = Vec::new();
    let mut now = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let n = os::read(0, &mut buf).ok().filter(|n| *n > 0)?;
        for &b in &buf[..n] {
            if b != 0 {
                now.push(b);
            } else if now.is_empty() {
                return Some(parts);
            } else {
                parts.push(String::from_utf8(core::mem::take(&mut now)).ok()?);
            }
        }
    }
}

/// How far it is, told to the desktop now and then.
struct Told {
    bytes: u64,
    files: u64,
    last: u64,
}

impl Told {
    /// `tree::Step`: false once the desktop said stop.
    fn step(&mut self, name: &str, bytes: u64, files: u64) -> bool {
        self.bytes += bytes;
        self.files += files;
        let now = os::uptime_ms();
        if now >= self.last + EVERY {
            self.last = now;
            say(&format!("at {} {} {}", self.bytes, self.files, name));
        }
        !os::fd_ready(0)
    }
}

/// Where the thing `path` of the Trash came from is noted in `info`,
/// beside `files`.
fn note_of(path: &str) -> Option<String> {
    let (files, name) = path.rsplit_once('/')?;
    let trash = files.strip_suffix("/files")?;
    Some(format!("{trash}/info/{name}.trashinfo"))
}

/// Wait until the copy at `path` would outlast its drive's being pulled
/// out: "done" is what a person waits for before they do.
fn saved(path: &str) -> os::Result<()> {
    let Ok(fd) = os::open(path, os::o::READ) else {
        return Ok(());
    };
    let done = os::fsync(fd);
    let _ = os::close(fd);
    done
}

fn delete(paths: &[String], purge: bool, told: &mut Told) -> bool {
    let files = paths.iter().map(|p| tree::measure(p).1).sum::<u64>();
    say(&format!("total 0 {files}"));
    for p in paths {
        let gone = purge && os::stat(p).is_err();
        let r = if gone {
            Ok(())
        } else {
            tree::remove_with(p, is_dir(p), &mut |n, b, f| told.step(n, b, f))
        };
        match r {
            Ok(()) => {
                if purge && let Some(note) = note_of(p) {
                    let _ = os::unlink(&note);
                }
            }
            Err(STOPPED) => return false,
            Err(e) => say(&format!("failed {} {}", e.0, name_of(p))),
        }
    }
    true
}

fn put(dest: &str, paths: Vec<String>, cut: bool, told: &mut Told) -> bool {
    // On the same disk a move is only another name.
    let mut left = Vec::new();
    for p in paths {
        if !cut {
            left.push(p);
            continue;
        }
        let name = tree::free_name(dest, name_of(&p), |_| false);
        match os::rename(&p, &join(dest, &name)) {
            Ok(()) => say(&format!("made {name}")),
            Err(OTHER_DISK) => left.push(p),
            Err(e) => say(&format!("failed {} {}", e.0, name_of(&p))),
        }
    }
    let sizes: Vec<(u64, u64)> = left.iter().map(|p| tree::measure(p)).collect();
    let (bytes, files) = sizes.iter().fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
    say(&format!("total {bytes} {files}"));
    if !left.is_empty()
        && let Ok((all, free)) = os::disk_space(dest)
        && all > 0
        && bytes > free
    {
        // Known before a byte is written.
        for p in &left {
            say(&format!("failed {} {}", FULL.0, name_of(p)));
        }
        return true;
    }
    let mut last = None;
    for (n, p) in left.iter().enumerate() {
        // The name is chosen now: another copy may have taken it meanwhile.
        let name = tree::free_name(dest, name_of(p), |_| false);
        let before = (told.bytes, told.files);
        let to = join(dest, &name);
        let copied = tree::copy_tree(p, &to, &mut |n, b, f| told.step(n, b, f));
        // The original goes only when the copy is safe.
        match copied.and_then(|()| if cut { saved(&to) } else { Ok(()) }) {
            Ok(()) => {
                last = Some(to);
                say(&format!("made {name}"));
                // Only now that all of the copy is there, and not stopped
                // half way through.
                if cut && let Err(e) = tree::remove_all(p, is_dir(p)) {
                    say(&format!("failed {} {}", e.0, name_of(p)));
                }
            }
            Err(STOPPED) => return false,
            Err(e) => {
                say(&format!("failed {} {}", e.0, name_of(p)));
                // The bar goes on from where this one would have ended.
                told.bytes = before.0 + sizes[n].0;
                told.files = before.1 + sizes[n].1;
            }
        }
    }
    if let Some(to) = last
        && let Err(e) = saved(&to)
    {
        say(&format!("failed {} {}", e.0, name_of(&to)));
    }
    true
}

fn main(args: &[&str]) -> i32 {
    let Some(uid) = args.get(1).and_then(|u| u.parse::<u32>().ok()) else {
        libsefar::eprintln!("usage: filejob UID (started by the desktop's Files window)");
        return 2;
    };
    if uid != 0 && uid != os::getuid() && os::fs_as(Some(uid)).is_err() {
        return 1;
    }
    let Some(mut parts) = asked().filter(|p| p.len() >= 3) else {
        return 2;
    };
    let paths = parts.split_off(2);
    let (what, dest) = (parts[0].as_str(), parts[1].as_str());
    let mut told = Told {
        bytes: 0,
        files: 0,
        last: 0,
    };
    let whole = match what {
        "copy" | "move" => put(dest, paths, what == "move", &mut told),
        "delete" | "purge" => delete(&paths, what == "purge", &mut told),
        _ => return 2,
    };
    say(if whole { "end" } else { "stopped" });
    i32::from(!whole)
}
