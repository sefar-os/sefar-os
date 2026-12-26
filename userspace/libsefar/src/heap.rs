// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Process heap: first-fit, address-sorted free list with coalescing over a
//! small region in .bss that grows on demand with `mmap_anon` chunks (at
//! least 1 MiB each). A spin lock makes it safe for threads.

use core::alloc::{GlobalAlloc, Layout};
use core::cell::UnsafeCell;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, Ordering};

const SIZE: usize = 256 * 1024;
const CHUNK: usize = 1024 * 1024;
const ALIGN: usize = 16;

#[repr(C, align(4096))]
struct Arena([u8; SIZE]);

struct Block {
    size: usize,
    next: *mut Block,
}

struct Heap {
    arena: UnsafeCell<Arena>,
    head: UnsafeCell<*mut Block>,
    init: UnsafeCell<bool>,
    lock: AtomicBool,
}

// SAFETY: all access to the cells goes through `lock`.
unsafe impl Sync for Heap {}

#[global_allocator]
static HEAP: Heap = Heap {
    arena: UnsafeCell::new(Arena([0; SIZE])),
    head: UnsafeCell::new(null_mut()),
    init: UnsafeCell::new(false),
    lock: AtomicBool::new(false),
};

struct Guard<'a>(&'a AtomicBool);
impl Drop for Guard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}
fn lock(l: &AtomicBool) -> Guard<'_> {
    while l
        .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        core::hint::spin_loop();
    }
    Guard(l)
}

fn round(n: usize) -> usize {
    (n.max(size_of::<Block>()) + ALIGN - 1) & !(ALIGN - 1)
}

impl Heap {
    unsafe fn insert(&self, addr: usize, size: usize) {
        // SAFETY: single-threaded; `addr..addr+size` is free arena memory.
        unsafe {
            let head = &mut *self.head.get();
            let mut prev: *mut Block = null_mut();
            let mut cur = *head;
            while !cur.is_null() && (cur as usize) < addr {
                prev = cur;
                cur = (*cur).next;
            }
            let node = addr as *mut Block;
            node.write(Block { size, next: cur });
            if !cur.is_null() && addr + size == cur as usize {
                (*node).size += (*cur).size;
                (*node).next = (*cur).next;
            }
            if prev.is_null() {
                *head = node;
            } else if prev as usize + (*prev).size == addr {
                (*prev).size += (*node).size;
                (*prev).next = (*node).next;
            } else {
                (*prev).next = node;
            }
        }
    }
}

impl Heap {
    /// First fit; null if no free block is big enough. Caller holds the lock.
    unsafe fn take(&self, size: usize, align: usize) -> *mut u8 {
        // SAFETY: the caller holds the lock.
        unsafe {
            let head = &mut *self.head.get();
            let mut prev: *mut Block = null_mut();
            let mut cur = *head;
            while !cur.is_null() {
                let start = cur as usize;
                let end = start + (*cur).size;
                let next = (*cur).next;
                let a = (start + align - 1) & !(align - 1);
                if a + size <= end {
                    if prev.is_null() {
                        *head = next
                    } else {
                        (*prev).next = next
                    }
                    if a > start {
                        self.insert(start, a - start)
                    }
                    if end > a + size {
                        self.insert(a + size, end - a - size)
                    }
                    return a as *mut u8;
                }
                prev = cur;
                cur = next;
            }
            null_mut()
        }
    }
}

unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let _g = lock(&self.lock);
        // SAFETY: the lock serialises access to the allocator state.
        unsafe {
            if !*self.init.get() {
                *self.init.get() = true;
                self.insert(self.arena.get() as usize, SIZE);
            }
            let size = round(l.size());
            let align = l.align().max(ALIGN);
            let p = self.take(size, align);
            if !p.is_null() {
                return p;
            }
            // Grow: map a fresh chunk (zeroed by the kernel) and retry.
            let want = (size + align).max(CHUNK).next_multiple_of(4096);
            match crate::mmap_anon(want) {
                Ok(m) => {
                    self.insert(m as usize, want);
                    self.take(size, align)
                }
                Err(_) => null_mut(),
            }
        }
    }

    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        let _g = lock(&self.lock);
        // SAFETY: `p` came from `alloc` with this layout; lock held.
        unsafe { self.insert(p as usize, round(l.size())) }
    }
}
