// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! A directory of the system image with a directory of the ext2 data
//! volume laid over it: `/usr`, `/etc`, `/lib` and `/var` once Debian
//! packages are installed on the disk (`/data/sys/usr`, ...), so programs
//! find their files at the usual Linux paths.
//!
//! Reading looks on the disk first, then in the image. Everything written
//! goes to the disk: a new file, directory or link is made there (with the
//! directories above it), and an image file opened for writing is first
//! copied there, so the image itself never changes and a later Sefar OS
//! update still brings its own files. An image-only file cannot be deleted
//! (`EROFS`).

use super::file::{self, FileRef, flags};
use super::{FileSystem, Kind, Node};
use crate::errno::{Errno, KResult};
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

pub struct Union {
    /// The image's directory (in memory), as it was before the mount.
    lower: Arc<Node>,
    /// The data volume and the directory on it.
    upper: Arc<dyn FileSystem>,
    prefix: Vec<String>,
}

impl Union {
    pub fn new(lower: Arc<Node>, upper: Arc<dyn FileSystem>, prefix: &[&str]) -> Union {
        Union {
            lower,
            upper,
            prefix: prefix.iter().map(|s| String::from(*s)).collect(),
        }
    }

    fn up<'a>(&'a self, path: &[&'a str]) -> Vec<&'a str> {
        self.prefix
            .iter()
            .map(String::as_str)
            .chain(path.iter().copied())
            .collect()
    }

    fn in_upper(&self, path: &[&str]) -> bool {
        self.upper.stat(&self.up(path)).is_ok()
    }

    fn low(&self, path: &[&str]) -> Option<Arc<Node>> {
        let mut n = self.lower.clone();
        for c in path {
            let next = n.child(c)?;
            n = next;
        }
        Some(n)
    }

    /// Make the directories above `path` on the disk (those the image has).
    fn parents(&self, path: &[&str]) -> KResult<()> {
        for i in 0..path.len().saturating_sub(1) {
            let p = &path[..=i];
            match self.upper.stat(&self.up(p)) {
                Ok((Kind::Dir, _)) => continue,
                Ok(_) => return Err(Errno::NotDir),
                Err(_) => {}
            }
            match self.low(p) {
                Some(n) if n.kind == Kind::Dir => self.upper.mkdir(&self.up(p))?,
                Some(_) => return Err(Errno::NotDir),
                None => return Err(Errno::NoEnt),
            }
        }
        Ok(())
    }

    /// Copy an image file to the disk before it is changed.
    fn copy_up(&self, path: &[&str], node: &Arc<Node>) -> KResult<()> {
        self.parents(path)?;
        let storage;
        let image = node.load_program()?;
        let data: &[u8] = match node.resident {
            None if image.is_some() => {
                let program = image.as_ref().unwrap();
                let mut bytes = Vec::new();
                bytes
                    .try_reserve_exact(program.len())
                    .map_err(|_| Errno::NoMem)?;
                bytes.resize(program.len(), 0);
                program.read_at(0, &mut bytes)?;
                storage = bytes;
                &storage
            }
            Some(bytes) => bytes,
            None => {
                storage = node.data.lock().clone();
                &storage
            }
        };
        let f = self.upper.open(
            &self.up(path),
            flags::WRITE | flags::CREATE | flags::TRUNCATE,
        )?;
        let mut done = 0;
        while done < data.len() {
            done += f.write(&data[done..])?;
        }
        Ok(())
    }
}

impl FileSystem for Union {
    fn stat(&self, path: &[&str]) -> KResult<(Kind, u64)> {
        match self.upper.stat(&self.up(path)) {
            Ok(s) => Ok(s),
            Err(e) => match self.low(path) {
                Some(n) => Ok((n.kind, n.size())),
                None => Err(e),
            },
        }
    }

    fn program_node(&self, path: &[&str]) -> Option<Arc<Node>> {
        if self.in_upper(path) {
            None
        } else {
            self.low(path)
        }
    }
    fn resident(&self, path: &[&str]) -> Option<&'static [u8]> {
        if self.in_upper(path) {
            return None;
        }
        self.low(path)?.resident
    }

    fn readdir(&self, path: &[&str]) -> KResult<Vec<(String, Kind)>> {
        let top = self.upper.readdir(&self.up(path));
        let low = self.low(path).map(|n| n.entries());
        match (top, low) {
            (Ok(mut t), Some(Ok(l))) => {
                for (name, kind) in l {
                    if !t.iter().any(|(n, _)| *n == name) {
                        t.push((name, kind));
                    }
                }
                Ok(t)
            }
            (Ok(t), _) => Ok(t),
            (Err(_), Some(Ok(l))) => Ok(l),
            (Err(e), _) => Err(e),
        }
    }

    fn open(&self, path: &[&str], fl: u64) -> KResult<FileRef> {
        if self.in_upper(path) {
            return self.upper.open(&self.up(path), fl);
        }
        let writes = fl & (flags::WRITE | flags::CREATE | flags::TRUNCATE | flags::APPEND) != 0;
        match self.low(path) {
            Some(n) if writes && n.kind == Kind::File => {
                self.copy_up(path, &n)?;
                self.upper.open(&self.up(path), fl)
            }
            Some(n) => file::open_node(n, fl),
            None if fl & flags::CREATE != 0 => {
                self.parents(path)?;
                self.upper.open(&self.up(path), fl)
            }
            None => Err(Errno::NoEnt),
        }
    }

    fn mkdir(&self, path: &[&str]) -> KResult<()> {
        if self.low(path).is_some() && !self.in_upper(path) {
            // The image has it; make it on the disk too only when needed.
            return Err(Errno::Exist);
        }
        self.parents(path)?;
        self.upper.mkdir(&self.up(path))
    }

    fn unlink(&self, path: &[&str]) -> KResult<()> {
        if self.in_upper(path) {
            return self.upper.unlink(&self.up(path));
        }
        match self.low(path) {
            Some(_) => Err(Errno::RoFs),
            None => Err(Errno::NoEnt),
        }
    }

    /// The disk's numbers for its files, the memory tree's for the image's
    /// (what their open files report: `tar` compares the two).
    fn id(&self, path: &[&str]) -> Option<KResult<(u64, u64)>> {
        if self.in_upper(path) {
            let up = self.up(path);
            return Some(super::mounted_id(&*self.upper, &up));
        }
        Some(
            self.low(path)
                .map(|n| (super::DEV_MEMORY, super::node_id(&n)))
                .ok_or(Errno::NoEnt),
        )
    }

    fn ino(&self, path: &[&str]) -> KResult<u64> {
        if self.in_upper(path) {
            return self.upper.ino(&self.up(path));
        }
        // Memory nodes: their address, far above ext2's inode numbers.
        self.low(path)
            .map(|n| Arc::as_ptr(&n) as u64)
            .ok_or(Errno::NoEnt)
    }

    fn readlink(&self, path: &[&str]) -> KResult<String> {
        if self.in_upper(path) {
            return self.upper.readlink(&self.up(path));
        }
        match self.low(path) {
            Some(n) if n.kind == Kind::Symlink => {
                String::from_utf8(n.data.lock().clone()).map_err(|_| Errno::Inval)
            }
            Some(_) => Err(Errno::Inval),
            None => Err(Errno::NoEnt),
        }
    }

    fn symlink(&self, target: &str, path: &[&str]) -> KResult<()> {
        if self.low(path).is_some() {
            return Err(Errno::Exist);
        }
        self.parents(path)?;
        self.upper.symlink(target, &self.up(path))
    }

    fn link(&self, old: &[&str], new: &[&str]) -> KResult<()> {
        if !self.in_upper(old) {
            return Err(Errno::XDev); // an image file has no inode on the disk
        }
        self.parents(new)?;
        self.upper.link(&self.up(old), &self.up(new))
    }

    fn rename(&self, old: &[&str], new: &[&str]) -> KResult<()> {
        if !self.in_upper(old) {
            return Err(if self.low(old).is_some() {
                Errno::RoFs
            } else {
                Errno::NoEnt
            });
        }
        self.parents(new)?;
        self.upper.rename(&self.up(old), &self.up(new))
    }

    fn mksock(&self, path: &[&str]) -> KResult<()> {
        self.parents(path)?;
        self.upper.mksock(&self.up(path))
    }

    fn link_count(&self, path: &[&str]) -> u64 {
        if self.in_upper(path) {
            self.upper.link_count(&self.up(path))
        } else {
            1
        }
    }

    fn owner(&self, path: &[&str]) -> Option<KResult<(u32, u16)>> {
        if self.in_upper(path) {
            return self.upper.owner(&self.up(path));
        }
        None // image files: the permission table's defaults (root, 755/644)
    }

    fn set_owner(&self, path: &[&str], uid: u32, mode: u16) -> KResult<()> {
        if self.in_upper(path) {
            return self.upper.set_owner(&self.up(path), uid, mode);
        }
        Err(Errno::RoFs)
    }
}
