// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Kernel heap: first-fit free list sorted by address, with coalescing.
//!
//! The heap lives at a fixed higher-half window and grows on demand by
//! mapping fresh frames, up to `HEAP_MAX`.
//!
//! Large allocations (`LARGE` and up, such as file contents) do not use the
//! free list: each gets its own pages in a separate window, and freeing it
//! returns the frames to the system at once. Its address range is reused
//! only after every CPU has flushed its TLB (`memory::tlb`), so no CPU can
//! reach the new pages through a stale translation of the old ones.
//!
//! Free pieces of exactly one page (what the file system's cache takes and
//! gives back for every block) wait on a stack of their own, so that neither
//! walks the list. They return to it when the heap cannot grow.

use super::vmm::{KERNEL_SPACE, flags};
use super::{PAGE_SIZE, align_up, pmm};
use crate::sync::SpinLock;
use core::alloc::{GlobalAlloc, Layout};
use core::ptr::null_mut;

pub const HEAP_START: u64 = 0xffff_c000_0000_0000;
const HEAP_INITIAL: u64 = 1024 * 1024;
const HEAP_MAX: u64 = 256 * 1024 * 1024;
const MIN_GROW: u64 = 64 * 1024;
const ALIGN: usize = 16;
/// Allocations of this size and up get pages of their own.
const LARGE: usize = 128 * 1024;
const LARGE_START: u64 = HEAP_START + (1 << 40);
const LARGE_END: u64 = LARGE_START + (1 << 40);
/// Address ranges freed by large allocations, waiting to be reused.
const FREE_RANGES: usize = 256;

/// The one size with a stack, and how many wait there at most (4 MiB).
const PIECE: usize = 4096;
const PIECES: usize = 1024;

/// Header of a free block, stored inside the block itself.
#[repr(C)]
struct FreeBlock {
    size: usize,
    next: *mut FreeBlock,
}

struct Heap {
    head: *mut FreeBlock,
    /// Free pieces of `PIECE` bytes, not in the list above.
    pieces: *mut FreeBlock,
    piece_count: usize,
    mapped_end: u64,
    used: usize,
    /// Next never-used address of the large window.
    large_next: u64,
    /// Bytes mapped for large allocations.
    large_mapped: u64,
    /// (start, pages, TLB flush request after which it may be reused).
    free_ranges: [(u64, u64, u64); FREE_RANGES],
    free_count: usize,
}

// SAFETY: the pointers refer to heap memory owned by this allocator and are
// only touched under the SpinLock.
unsafe impl Send for Heap {}

pub struct KernelHeap(SpinLock<Heap>);

#[global_allocator]
static HEAP: KernelHeap = KernelHeap(SpinLock::new(Heap {
    head: null_mut(),
    pieces: null_mut(),
    piece_count: 0,
    mapped_end: HEAP_START,
    used: 0,
    large_next: LARGE_START,
    large_mapped: 0,
    free_ranges: [(0, 0, 0); FREE_RANGES],
    free_count: 0,
}));

#[derive(Debug, Clone, Copy)]
pub struct Stats {
    pub mapped: u64,
    pub used: usize,
}

fn block_size(layout: &Layout) -> usize {
    align_up(
        layout.size().max(size_of::<FreeBlock>()) as u64,
        ALIGN as u64,
    ) as usize
}

impl Heap {
    /// Insert a free region, keeping the list sorted and merging neighbours.
    ///
    /// # Safety
    /// `[addr, addr+size)` must be mapped heap memory not in use.
    unsafe fn insert(&mut self, addr: usize, size: usize) {
        let mut prev: *mut FreeBlock = null_mut();
        let mut cur = self.head;
        while !cur.is_null() && (cur as usize) < addr {
            prev = cur;
            // SAFETY: list nodes are valid free blocks.
            cur = unsafe { (*cur).next };
        }
        let node = addr as *mut FreeBlock;
        // SAFETY: caller guarantees `addr` is free, mapped and 16-aligned.
        unsafe {
            node.write(FreeBlock { size, next: cur });
            if !cur.is_null() && addr + size == cur as usize {
                (*node).size += (*cur).size;
                (*node).next = (*cur).next;
            }
            if prev.is_null() {
                self.head = node;
            } else if prev as usize + (*prev).size == addr {
                (*prev).size += (*node).size;
                (*prev).next = (*node).next;
            } else {
                (*prev).next = node;
            }
        }
    }

    /// Give the pieces back to the list. False: there were none.
    fn release_pieces(&mut self) -> bool {
        let some = !self.pieces.is_null();
        while !self.pieces.is_null() {
            let p = self.pieces;
            // SAFETY: pieces on the stack are free, mapped and in no list.
            unsafe {
                self.pieces = (*p).next;
                self.insert(p as usize, PIECE);
            }
        }
        self.piece_count = 0;
        some
    }

    fn take(&mut self, size: usize, align: usize) -> Option<usize> {
        if size == PIECE && align == ALIGN && !self.pieces.is_null() {
            let p = self.pieces;
            // SAFETY: as in `release_pieces`.
            self.pieces = unsafe { (*p).next };
            self.piece_count -= 1;
            return Some(p as usize);
        }
        let mut prev: *mut FreeBlock = null_mut();
        let mut cur = self.head;
        let mut walked = 0u64;
        while !cur.is_null() {
            walked += 1;
            // SAFETY: list nodes are valid free blocks.
            let (start, bsize, next) = unsafe { (cur as usize, (*cur).size, (*cur).next) };
            let alloc = align_up(start as u64, align as u64) as usize;
            let end = start + bsize;
            if alloc + size <= end {
                // Unlink, then give back the unused front and back parts.
                if prev.is_null() {
                    self.head = next;
                } else {
                    // SAFETY: `prev` is a valid node.
                    unsafe { (*prev).next = next };
                }
                // SAFETY: the remainders are mapped, free, 16-aligned and
                // (since all sizes are multiples of 16) either empty or
                // large enough for a header.
                unsafe {
                    if alloc > start {
                        self.insert(start, alloc - start);
                    }
                    if end > alloc + size {
                        self.insert(alloc + size, end - alloc - size);
                    }
                }
                crate::perf::HEAP_WALK.note(walked);
                return Some(alloc);
            }
            prev = cur;
            cur = next;
        }
        None
    }

    /// An address range of `pages` pages for a large allocation: a freed
    /// one every CPU has flushed since, or a new one.
    fn large_range(&mut self, pages: u64) -> Option<u64> {
        for i in 0..self.free_count {
            let (start, n, req) = self.free_ranges[i];
            if n >= pages && super::tlb::flushed(req) {
                if n == pages {
                    self.free_count -= 1;
                    self.free_ranges[i] = self.free_ranges[self.free_count];
                } else {
                    self.free_ranges[i] = (start + pages * PAGE_SIZE, n - pages, req);
                }
                return Some(start);
            }
        }
        let start = self.large_next;
        let end = start.checked_add(pages * PAGE_SIZE)?;
        if end > LARGE_END {
            return None;
        }
        self.large_next = end;
        Some(start)
    }

    fn alloc_large(&mut self, size: usize) -> *mut u8 {
        let pages = (size as u64).div_ceil(PAGE_SIZE);
        // Not even tried: it would leave nobody else a page meanwhile.
        if pages > pmm::stats().free_pages {
            return null_mut();
        }
        let Some(start) = self.large_range(pages) else {
            return null_mut();
        };
        let mut space = KERNEL_SPACE.lock();
        for i in 0..pages {
            let v = start + i * PAGE_SIZE;
            let ok = match pmm::alloc_frame() {
                Some(frame) => space
                    .map_4k(v, frame, flags::WRITABLE | flags::NO_EXECUTE)
                    .inspect_err(|_| pmm::free_private_frame(frame))
                    .is_ok(),
                None => false,
            };
            if !ok {
                // Undo: free what was mapped, give the range back.
                for j in 0..i {
                    if let Some(f) = space.unmap_4k(start + j * PAGE_SIZE) {
                        pmm::free_private_frame(f);
                    }
                }
                drop(space);
                self.release_range(start, pages);
                return null_mut();
            }
        }
        self.large_mapped += pages * PAGE_SIZE;
        start as *mut u8
    }

    fn free_large(&mut self, ptr: *mut u8, size: usize) {
        let pages = (size as u64).div_ceil(PAGE_SIZE);
        let start = ptr as u64;
        let mut space = KERNEL_SPACE.lock();
        for i in 0..pages {
            if let Some(f) = space.unmap_4k(start + i * PAGE_SIZE) {
                pmm::free_private_frame(f);
            }
        }
        drop(space);
        self.large_mapped -= pages * PAGE_SIZE;
        self.release_range(start, pages);
    }

    /// Remember a freed range for reuse once every CPU has flushed (if the
    /// list is full, the addresses are simply not reused: the window is
    /// large).
    fn release_range(&mut self, start: u64, pages: u64) {
        let req = super::tlb::request_flush();
        if self.free_count < FREE_RANGES {
            self.free_ranges[self.free_count] = (start, pages, req);
            self.free_count += 1;
        }
    }

    /// Map at least `bytes` more heap memory.
    fn grow(&mut self, bytes: u64) -> bool {
        let bytes = align_up(bytes.max(MIN_GROW), PAGE_SIZE);
        if self.mapped_end + bytes > HEAP_START + HEAP_MAX {
            return false;
        }
        let start = self.mapped_end;
        let mut space = KERNEL_SPACE.lock();
        let mut v = start;
        while v < start + bytes {
            let Some(frame) = pmm::alloc_frame() else {
                break;
            };
            if space
                .map_4k(v, frame, flags::WRITABLE | flags::NO_EXECUTE)
                .is_err()
            {
                pmm::free_private_frame(frame);
                break;
            }
            v += PAGE_SIZE;
        }
        drop(space);
        if v == start {
            return false;
        }
        self.mapped_end = v;
        // SAFETY: `[start, v)` was just mapped and is unused.
        unsafe { self.insert(start as usize, (v - start) as usize) };
        true
    }
}

// SAFETY: blocks handed out never overlap, honour the requested alignment
// and stay mapped until returned.
unsafe impl GlobalAlloc for KernelHeap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let size = block_size(&layout);
        let align = layout.align().max(ALIGN);
        let t0 = crate::time::rdtsc();
        let mut heap = self.0.lock();
        crate::perf::HEAP_WAIT.note(crate::time::rdtsc().saturating_sub(t0));
        if size >= LARGE && align <= PAGE_SIZE as usize {
            crate::perf::HEAP_LARGE.inc();
            let p = heap.alloc_large(size);
            if !p.is_null() {
                heap.used += size;
            }
            return p;
        }
        loop {
            if let Some(p) = heap.take(size, align) {
                heap.used += size;
                return p as *mut u8;
            }
            if !heap.grow((size + align) as u64) && !heap.release_pieces() {
                return null_mut();
            }
        }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        let size = block_size(&layout);
        let mut heap = self.0.lock();
        heap.used -= size;
        if ptr as u64 >= LARGE_START {
            heap.free_large(ptr, size);
            return;
        }
        if size == PIECE && heap.piece_count < PIECES {
            let p = ptr as *mut FreeBlock;
            let next = heap.pieces;
            // SAFETY: `ptr` was returned by `alloc` with the same layout.
            unsafe { p.write(FreeBlock { size, next }) };
            heap.pieces = p;
            heap.piece_count += 1;
            return;
        }
        // SAFETY: as above.
        unsafe { heap.insert(ptr as usize, size) };
    }
}

pub fn init() {
    assert!(
        HEAP.0.lock().grow(HEAP_INITIAL),
        "cannot map initial kernel heap"
    );
    crate::kprintln!("[heap] {} KiB at {:#x}", HEAP_INITIAL / 1024, HEAP_START);
}

pub fn stats() -> Stats {
    let h = HEAP.0.lock();
    Stats {
        mapped: h.mapped_end - HEAP_START + h.large_mapped,
        used: h.used,
    }
}
