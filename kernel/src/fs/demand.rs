// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Each cold program owns one or more gzip members borrowed from the boot module.
//! Keep only a weak cache. Open descriptors and address spaces pin the bytes.
use super::{Kind, Node, inflate};
use crate::memory::{PAGE_SIZE, phys_to_virt, pmm};
use crate::{
    errno::{Errno, KResult},
    sync::{Mutex, SpinLock},
};
use alloc::collections::VecDeque;
use alloc::{
    sync::{Arc, Weak},
    vec::Vec,
};
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};

static LIVE: AtomicUsize = AtomicUsize::new(0);
static LOADS: AtomicUsize = AtomicUsize::new(0);
static HITS: AtomicUsize = AtomicUsize::new(0);

pub fn stats() -> (usize, usize, usize) {
    (LIVE.load(Relaxed), LOADS.load(Relaxed), HITS.load(Relaxed))
}

// Cache only transient decompression buffers. No PTE ever points into them.
// An in-flight read keeps its own Arc even if a concurrent fault evicts it.
// Allow a larger working set during the burst of faults at startup.
// Only sefar-browser uses multi-member packing.
const CACHE_LIMIT: usize = 768;
static PAGED: SpinLock<Weak<Image>> = SpinLock::new(Weak::new());

fn low_memory() -> bool {
    pmm::stats().free_pages < crate::process::KERNEL_RESERVE_PAGES + 8192
}

// Called in thread context by the existing reaper. No new periodic timer.
// Release buffers outside both locks, including on a pressure transition
// when the application itself is no longer faulting.
pub(crate) fn trim_idle() {
    let image = PAGED.lock().upgrade();
    let Some(image) = image else {
        return;
    };
    let low = low_memory();
    let now = crate::time::uptime_us();
    loop {
        let old = {
            let mut cache = image.cache.lock();
            if cache.len() <= 4
                || (!low && now.saturating_sub(image.last.load(Relaxed)) < 3_000_000)
            {
                return;
            }
            cache.pop_front()
        };
        drop(old);
        EVICTIONS.fetch_add(1, Relaxed);
    }
}
const PAGE: usize = PAGE_SIZE as usize;
static EVICTIONS: AtomicUsize = AtomicUsize::new(0);
static CACHED: AtomicUsize = AtomicUsize::new(0);
pub fn cache_stats() -> (usize, usize) {
    (CACHED.load(Relaxed), EVICTIONS.load(Relaxed))
}

struct Buffer(Vec<u8>);
impl Drop for Buffer {
    fn drop(&mut self) {
        CACHED.fetch_sub(self.0.len(), Relaxed);
        LIVE.fetch_sub(self.0.len(), Relaxed);
    }
}

type Cache = VecDeque<(usize, Arc<Buffer>)>;

pub(crate) struct Image {
    first: Vec<u8>,
    size: usize,
    rest: Vec<&'static [u8]>,
    cache: SpinLock<Cache>,
    last: core::sync::atomic::AtomicU64,
    // Each full read-only page has one stable frame shared by all views.
    frames: SpinLock<Vec<u64>>,
}

fn decode(member: &[u8], size: usize) -> KResult<Vec<u8>> {
    if crate::memory::pmm::stats().free_pages
        < crate::process::KERNEL_RESERVE_PAGES + (size as u64).div_ceil(4096)
    {
        return Err(Errno::NoMem);
    }
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(size.max(inflate::UNIT))
        .map_err(|_| Errno::NoMem)?;
    let (_, consumed) = inflate::member(member, &mut |piece| {
        if piece.len() > size - bytes.len() {
            return Err("oversized program");
        }
        bytes.extend_from_slice(piece);
        Ok(())
    })
    .map_err(|_| Errno::Io)?;
    if bytes.len() != size || consumed != member.len() {
        return Err(Errno::Io);
    }
    Ok(bytes)
}

impl Image {
    // Only ELF headers and notes may be parsed directly from this prefix.
    pub(crate) fn bytes(&self) -> &[u8] {
        &self.first
    }
    pub(crate) fn len(&self) -> usize {
        self.size
    }
    pub(crate) fn paged(&self) -> bool {
        !self.rest.is_empty()
    }

    fn buffer(&self, index: usize) -> KResult<Arc<Buffer>> {
        let packed = self
            .rest
            .get(index.checked_sub(1).ok_or(Errno::Io)?)
            .ok_or(Errno::Io)?;
        self.last.store(crate::time::uptime_us(), Relaxed);
        let low = low_memory();
        let limit = if low { 4 } else { CACHE_LIMIT };
        {
            let mut cache = self.cache.lock();
            while cache.len() > limit {
                cache.pop_front();
                EVICTIONS.fetch_add(1, Relaxed);
            }
            if let Some(i) = cache.iter().rposition(|(k, _)| *k == index) {
                let entry = cache.remove(i).unwrap();
                let bytes = entry.1.clone();
                cache.push_back(entry);
                return Ok(bytes);
            }
        }
        // Never hold the cache lock across decompression.
        let size = (self.size - index * inflate::UNIT).min(inflate::UNIT);
        let fresh = Arc::new(Buffer(decode(packed, size)?));
        LIVE.fetch_add(size, Relaxed);
        CACHED.fetch_add(size, Relaxed);
        let mut cache = self.cache.lock();
        if let Some((_, bytes)) = cache.iter().find(|(k, _)| *k == index) {
            return Ok(bytes.clone());
        }
        while cache.len() >= limit {
            cache.pop_front();
            EVICTIONS.fetch_add(1, Relaxed);
        }
        cache.push_back((index, fresh.clone()));
        Ok(fresh)
    }

    // A private frame belongs to the caller. A shared frame belongs to
    // this image, pinned by AddressSpace.program through fork and teardown.
    pub(crate) fn frame(&self, at: usize, shared: bool) -> KResult<u64> {
        if !at.is_multiple_of(PAGE) || self.size.saturating_sub(at) < PAGE {
            return Err(Errno::Io);
        }
        let slot = at / PAGE;
        if shared {
            let frame = self.frames.lock()[slot];
            if frame != 0 {
                return Ok(frame);
            }
        }
        let frame = pmm::alloc_frame().ok_or(Errno::NoMem)?;
        // SAFETY: newly allocated and unpublished, exclusively owned here.
        let dst = unsafe { core::slice::from_raw_parts_mut(phys_to_virt(frame) as *mut u8, PAGE) };
        if self.read_at(at, dst) != Ok(PAGE) {
            pmm::free_frame(frame);
            return Err(Errno::Io);
        }
        if !shared {
            return Ok(frame);
        }
        let mut frames = self.frames.lock();
        if frames[slot] != 0 {
            let winner = frames[slot];
            drop(frames);
            pmm::free_frame(frame);
            return Ok(winner);
        }
        frames[slot] = frame;
        LIVE.fetch_add(PAGE, Relaxed);
        Ok(frame)
    }

    pub(crate) fn read_at(&self, at: usize, buf: &mut [u8]) -> KResult<usize> {
        let n = buf.len().min(self.size.saturating_sub(at));
        let mut done = 0;
        while done < n {
            let pos = at + done;
            let take = (n - done).min(inflate::UNIT - pos % inflate::UNIT);
            let dst = &mut buf[done..done + take];
            if pos < self.first.len() {
                dst.copy_from_slice(&self.first[pos..pos + take]);
            } else {
                let bytes = self.buffer(pos / inflate::UNIT)?;
                let start = pos % inflate::UNIT;
                dst.copy_from_slice(&bytes.0[start..start + take]);
            }
            done += take;
        }
        Ok(n)
    }
}
impl Drop for Image {
    fn drop(&mut self) {
        let mut live = self.first.len();
        for &frame in self.frames.lock().iter() {
            if frame != 0 {
                pmm::free_frame(frame);
                live += PAGE;
            }
        }
        LIVE.fetch_sub(live, Relaxed);
    }
}

pub(super) struct Program {
    parts: Vec<&'static [u8]>,
    pub(super) size: usize,
    cache: Mutex<Weak<Image>>,
}
impl Program {
    pub(super) fn load(&self) -> KResult<Arc<Image>> {
        let mut cache = self.cache.lock();
        if let Some(image) = cache.upgrade() {
            HITS.fetch_add(1, Relaxed);
            return Ok(image);
        }
        let n = if self.parts.len() == 1 {
            self.size
        } else {
            inflate::UNIT
        };
        let first = decode(self.parts[0], n)?;
        if !first.starts_with(b"\x7fELF") {
            return Err(Errno::NoExec);
        }
        let rest = self.parts[1..].to_vec();
        let mut frames = Vec::new();
        let count = self.size / PAGE;
        frames.try_reserve_exact(count).map_err(|_| Errno::NoMem)?;
        frames.resize(count, 0);
        LIVE.fetch_add(n, Relaxed);
        LOADS.fetch_add(1, Relaxed);
        let image = Arc::new(Image {
            first,
            size: self.size,
            rest,
            frames: SpinLock::new(frames),
            cache: SpinLock::new(Cache::new()),
            last: core::sync::atomic::AtomicU64::new(0),
        });
        *cache = Arc::downgrade(&image);
        if image.paged() {
            *PAGED.lock() = cache.clone();
        }
        Ok(image)
    }
}

pub(super) fn register(root: &Arc<Node>, mut rest: &'static [u8]) -> Result<(), &'static str> {
    if rest.is_empty() {
        return Ok(());
    }
    let bin = root
        .child("bin")
        .filter(|n| n.kind == Kind::Dir)
        .ok_or("missing bin")?;
    let mut entries = Vec::new();
    while !rest.is_empty() {
        let (name, size, parts, len) = inflate::program_parts(rest)?;
        if bin.child(name).is_some()
            || entries.iter().any(|(n, _)| *n == name)
            || entries.len() >= 256
        {
            return Err("invalid application list");
        }
        let mut node = Node::new(Kind::File, false, Vec::new());
        Arc::get_mut(&mut node).unwrap().program = Some(Program {
            parts,
            size,
            cache: Mutex::new(Weak::new()),
        });
        entries.push((name, node));
        rest = &rest[len..];
    }
    crate::kprintln!("[vfs] {} programs deferred", entries.len());
    for (name, node) in entries {
        bin.insert(name, node);
    }
    Ok(())
}
