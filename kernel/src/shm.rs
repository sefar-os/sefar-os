// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Named shared memory: `shm_open(name, size)` returns a descriptor;
//! `mmap_fd` maps the same physical pages into every process that maps it.
//! The pages live as long as a descriptor or a mapping refers to them.

use crate::errno::{Errno, KResult};
use crate::fs::file::FileObj;
use crate::memory::{PAGE_SIZE, pmm};
use crate::sync::SpinLock;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;

/// Largest shared region (16 MiB) and most named regions at once.
pub const MAX_BYTES: u64 = 16 << 20;
/// Largest `memfd` (Linux has no such limit beyond memory; Firefox shares
/// images and fonts between its processes this way). Free memory is
/// checked as well.
const MEMFD_MAX: u64 = 1 << 30;
const MAX_NAMES: usize = 64;

pub struct Shm {
    pub frames: Vec<u64>,
    /// A grown region (`Memfd`): the first frames belong to the region it
    /// grew from, which it keeps alive; only the rest are its own.
    owned_from: usize,
    _prev: Option<Arc<Shm>>,
}

impl Shm {
    fn new(frames: Vec<u64>) -> Shm {
        Shm {
            frames,
            owned_from: 0,
            _prev: None,
        }
    }
}

impl Drop for Shm {
    fn drop(&mut self) {
        for &f in &self.frames[self.owned_from..] {
            pmm::free_frame(f);
        }
    }
}

impl FileObj for Shm {
    fn read(&self, _: &mut [u8]) -> KResult<usize> {
        Err(Errno::Inval)
    }
    fn write(&self, _: &[u8]) -> KResult<usize> {
        Err(Errno::Inval)
    }
    fn shm(self: Arc<Self>) -> Option<Arc<Shm>> {
        Some(self)
    }
}

static NAMES: SpinLock<BTreeMap<(u32, String), Weak<Shm>>> = SpinLock::new(BTreeMap::new());

/// Open the region `name`, creating it with `size` bytes if it does not
/// exist (an existing region keeps its size).
pub fn open(uid: u32, name: &str, size: u64) -> KResult<Arc<Shm>> {
    if name.is_empty() || name.len() > 64 {
        return Err(Errno::Inval);
    }
    let key = (uid, String::from(name));
    let mut names = NAMES.lock();
    names.retain(|_, w| w.strong_count() > 0);
    if let Some(s) = names.get(&key).and_then(Weak::upgrade) {
        return Ok(s);
    }
    if size == 0 || size > MAX_BYTES || names.len() >= MAX_NAMES {
        return Err(Errno::Inval);
    }
    let pages = size.div_ceil(PAGE_SIZE);
    if pmm::stats().free_pages < pages + crate::process::KERNEL_RESERVE_PAGES {
        return Err(Errno::NoMem);
    }
    let mut frames = Vec::with_capacity(pages as usize);
    for _ in 0..pages {
        match pmm::alloc_zeroed() {
            Some(f) => frames.push(f),
            None => {
                drop(Shm::new(frames));
                return Err(Errno::NoMem);
            }
        }
    }
    let s = Arc::new(Shm::new(frames));
    names.insert(key, Arc::downgrade(&s));
    Ok(s)
}

/// An anonymous file in memory (`memfd_create`): read, written, resized
/// and mapped shared, which is how a Wayland program hands its window's
/// pixels to the compositor. Growing keeps the pages already there, so
/// existing mappings stay valid.
pub struct Memfd(SpinLock<MemInner>);

/// A mapping-only view of the current frames. It cannot resize the backing
/// file or obtain a writable mapping, even after transfer via SCM_RIGHTS.
pub struct ReadOnlyRegion(pub Arc<Shm>, pub u64);

impl FileObj for ReadOnlyRegion {
    fn read(&self, _: &mut [u8]) -> KResult<usize> {
        Err(Errno::Inval)
    }
    fn write(&self, _: &[u8]) -> KResult<usize> {
        Err(Errno::BadF)
    }
    fn access_mode(&self) -> u64 {
        0
    }
    fn shm(self: Arc<Self>) -> Option<Arc<Shm>> {
        Some(self.0.clone())
    }
    fn stat(&self) -> Option<(crate::fs::Kind, u64)> {
        Some((crate::fs::Kind::File, self.1))
    }
}

struct MemInner {
    shm: Option<Arc<Shm>>,
    size: u64,
    pos: u64,
}

pub fn memfd() -> Arc<Memfd> {
    Arc::new(Memfd(SpinLock::new(MemInner {
        shm: None,
        size: 0,
        pos: 0,
    })))
}

impl MemInner {
    fn frames(&self) -> &[u64] {
        self.shm.as_ref().map_or(&[], |s| &s.frames)
    }

    fn resize(&mut self, len: u64) -> KResult<()> {
        if len > MEMFD_MAX {
            return Err(Errno::NoMem);
        }
        let have = self.frames().len();
        let need = len.div_ceil(PAGE_SIZE) as usize;
        if need > have {
            if pmm::stats().free_pages < (need - have) as u64 + crate::process::KERNEL_RESERVE_PAGES
            {
                return Err(Errno::NoMem);
            }
            let mut frames = self.frames().to_vec();
            let mut fresh = Shm {
                frames: Vec::new(),
                owned_from: 0,
                _prev: None,
            };
            for _ in have..need {
                match pmm::alloc_zeroed() {
                    Some(f) => fresh.frames.push(f),
                    None => return Err(Errno::NoMem), // `fresh` frees them
                }
            }
            frames.extend(core::mem::take(&mut fresh.frames));
            self.shm = Some(Arc::new(Shm {
                frames,
                owned_from: have,
                _prev: self.shm.take(),
            }));
        } else if len < self.size {
            // Shrinking: what was past the end reads as zeros if it grows again.
            self.copy(len, None, (self.size - len) as usize);
        }
        self.size = len;
        Ok(())
    }

    /// Copy `n` bytes at `off` out to `out`, or zero them when `out` is None.
    fn copy(&self, off: u64, mut out: Option<&mut [u8]>, n: usize) {
        let mut done = 0;
        while done < n {
            let at = off + done as u64;
            let frame = self.frames()[(at / PAGE_SIZE) as usize];
            let inpage = (at % PAGE_SIZE) as usize;
            let k = (n - done).min(PAGE_SIZE as usize - inpage);
            let p = (crate::memory::phys_to_virt(frame) as usize + inpage) as *mut u8;
            // SAFETY: the frame is ours while `self.shm` holds it, and
            // `inpage + k` stays inside the page.
            unsafe {
                match out.as_deref_mut() {
                    Some(o) => core::ptr::copy_nonoverlapping(p, o[done..].as_mut_ptr(), k),
                    None => core::ptr::write_bytes(p, 0, k),
                }
            }
            done += k;
        }
    }

    fn put(&self, off: u64, data: &[u8]) {
        let mut done = 0;
        while done < data.len() {
            let at = off + done as u64;
            let frame = self.frames()[(at / PAGE_SIZE) as usize];
            let inpage = (at % PAGE_SIZE) as usize;
            let k = (data.len() - done).min(PAGE_SIZE as usize - inpage);
            let p = (crate::memory::phys_to_virt(frame) as usize + inpage) as *mut u8;
            // SAFETY: as in `copy`.
            unsafe { core::ptr::copy_nonoverlapping(data[done..].as_ptr(), p, k) };
            done += k;
        }
    }
}

impl FileObj for Memfd {
    fn read(&self, buf: &mut [u8]) -> KResult<usize> {
        let mut m = self.0.lock();
        let n = (m.size.saturating_sub(m.pos) as usize).min(buf.len());
        m.copy(m.pos, Some(buf), n);
        m.pos += n as u64;
        Ok(n)
    }
    fn write(&self, data: &[u8]) -> KResult<usize> {
        let mut m = self.0.lock();
        let end = m.pos.checked_add(data.len() as u64).ok_or(Errno::Inval)?;
        if end > m.size {
            m.resize(end)?;
        }
        m.put(m.pos, data);
        m.pos = end;
        Ok(data.len())
    }
    fn seek(&self, off: i64, whence: u32) -> KResult<u64> {
        let mut m = self.0.lock();
        m.pos = crate::fs::file::seek_to(m.pos, m.size, off, whence)?;
        Ok(m.pos)
    }
    fn truncate(&self, len: u64) -> KResult<()> {
        self.0.lock().resize(len)
    }
    fn stat(&self) -> Option<(crate::fs::Kind, u64)> {
        Some((crate::fs::Kind::File, self.0.lock().size))
    }
    fn shm(self: Arc<Self>) -> Option<Arc<Shm>> {
        self.0.lock().shm.clone()
    }
}
