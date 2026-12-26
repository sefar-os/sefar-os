// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! `/dev/shm`: files that are shared memory, as on Linux (glibc's
//! `shm_open` makes its regions there). Opening one gives the region
//! itself, so every process that maps it sees the same pages: what a
//! Wayland program draws in is what the desktop reads.
//!
//! Flat (no directories), at most `MAX_FILES` names; the usual permission
//! checks apply to the paths like anywhere else.

use super::file::{FileRef, flags};
use super::{FileSystem, Kind};
use crate::errno::{Errno, KResult};
use crate::shm::Memfd;
use crate::sync::SpinLock;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

const MAX_FILES: usize = 256;

pub struct ShmFs {
    files: SpinLock<BTreeMap<String, Arc<Memfd>>>,
}

pub fn mount() {
    let _ = super::mount(
        "/dev/shm",
        Arc::new(ShmFs {
            files: SpinLock::new(BTreeMap::new()),
        }),
    );
}

fn name<'a>(path: &[&'a str]) -> KResult<&'a str> {
    match path {
        [n] => Ok(n),
        [] => Err(Errno::IsDir),
        _ => Err(Errno::NoEnt),
    }
}

impl FileSystem for ShmFs {
    fn stat(&self, path: &[&str]) -> KResult<(Kind, u64)> {
        if path.is_empty() {
            return Ok((Kind::Dir, 0));
        }
        let f = self
            .files
            .lock()
            .get(name(path)?)
            .cloned()
            .ok_or(Errno::NoEnt)?;
        use crate::fs::file::FileObj;
        Ok(f.stat().unwrap_or((Kind::File, 0)))
    }
    fn readdir(&self, path: &[&str]) -> KResult<Vec<(String, Kind)>> {
        if !path.is_empty() {
            return Err(Errno::NotDir);
        }
        Ok(self
            .files
            .lock()
            .keys()
            .map(|k| (k.clone(), Kind::File))
            .collect())
    }
    fn open(&self, path: &[&str], fl: u64) -> KResult<FileRef> {
        let n = name(path)?;
        let mut files = self.files.lock();
        let f = match files.get(n) {
            Some(f) => f.clone(),
            None if fl & flags::CREATE != 0 => {
                if files.len() >= MAX_FILES {
                    return Err(Errno::NoSpc);
                }
                let f = crate::shm::memfd();
                files.insert(String::from(n), f.clone());
                f
            }
            None => return Err(Errno::NoEnt),
        };
        drop(files);
        if fl & flags::TRUNCATE != 0 {
            use crate::fs::file::FileObj;
            f.truncate(0)?;
        }
        Ok(f)
    }
    fn mkdir(&self, _path: &[&str]) -> KResult<()> {
        Err(Errno::Perm)
    }
    fn unlink(&self, path: &[&str]) -> KResult<()> {
        self.files
            .lock()
            .remove(name(path)?)
            .map(|_| ())
            .ok_or(Errno::NoEnt)
    }
}
