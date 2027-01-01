// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Validated access to user memory.
//!
//! Every user pointer is checked against the *current process's* page
//! tables: it must lie in the user half, must not wrap, and every page must
//! be present with USER (and WRITABLE for writes). Data is then copied
//! through the HHDM, so the kernel never dereferences a user address.

use crate::memory::vmm::{USER_END, flags};
use crate::memory::{PAGE_SIZE, phys_to_virt};
use crate::sched;
use alloc::vec::Vec;

pub use crate::errno::Errno;

/// Validate `[addr, addr+len)` and call `f(kernel_ptr, n)` per page chunk.
fn for_each_chunk(
    addr: u64,
    len: usize,
    write: bool,
    mut f: impl FnMut(*mut u8, usize) -> Result<(), Errno>,
) -> Result<(), Errno> {
    let end = addr.checked_add(len as u64).ok_or(Errno::Fault)?;
    if end > USER_END {
        return Err(Errno::Fault);
    }
    let proc = sched::current_process().ok_or(Errno::Fault)?;
    let mut space = proc.space.lock();
    let mut v = addr;
    while v < end {
        // Untouched stack pages below the mapped stack are mapped now.
        // So are promised pages not touched yet.
        let mut mapping = space.translate(v);
        if mapping.is_none() {
            space.grow_stack(v).map_err(|_| Errno::NoMem)?;
            space
                .fault_in(v & !(PAGE_SIZE - 1))
                .map_err(|_| Errno::NoMem)?;
            mapping = space.translate(v);
        }
        let (_, fl) = mapping.ok_or(Errno::Fault)?;
        // A copy-on-write page (after fork) gets its own copy first.
        if write && fl & flags::COW != 0 {
            space
                .break_cow(v & !(PAGE_SIZE - 1))
                .map_err(|_| Errno::NoMem)?;
            mapping = space.translate(v);
        }
        let (phys, fl) = mapping.ok_or(Errno::Fault)?;
        if fl & flags::USER == 0 || (write && fl & flags::WRITABLE == 0) {
            return Err(Errno::Fault);
        }
        let n = ((PAGE_SIZE - v % PAGE_SIZE).min(end - v)) as usize;
        f(phys_to_virt(phys) as *mut u8, n)?;
        v += n as u64;
    }
    Ok(())
}

/// Write a packed tile with one address-space lock. Never copy from
/// the device buffer after validation, only repeat the requested colour.
pub(crate) fn solid_tile(addr: u64, pixels: usize, color: u32) -> Result<(), Errno> {
    if addr % 4 != 0 || pixels > 256 * 256 {
        return Err(Errno::Inval);
    }
    for_each_chunk(addr, pixels * 4, true, |ptr, n| {
        for i in 0..n / 4 {
            // SAFETY: the writable page chunk and both endpoints are word-aligned.
            // No reference into potentially shared user memory is constructed.
            unsafe { ptr.cast::<u32>().add(i).write(color) };
        }
        Ok(())
    })
}

pub fn check_range(addr: u64, len: usize, write: bool) -> Result<(), Errno> {
    for_each_chunk(addr, len, write, |_, _| Ok(()))
}

pub fn copy_from_user(addr: u64, len: usize) -> Result<Vec<u8>, Errno> {
    // Most calls fit in one page. Reserve inside the validated callback
    // so those calls still take one lock and one translation. A spanning
    // read must check its tail too before reserving the whole buffer.
    if len as u64 > PAGE_SIZE - addr % PAGE_SIZE {
        check_range(addr, len, false)?;
    }
    let mut out = Vec::new();
    for_each_chunk(addr, len, false, |p, n| {
        if out.is_empty() {
            out.try_reserve_exact(len).map_err(|_| Errno::NoMem)?;
        }
        // SAFETY: `p..p+n` is inside a validated, present user frame,
        // reached through the HHDM.
        out.extend_from_slice(unsafe { core::slice::from_raw_parts(p, n) });
        Ok(())
    })?;
    Ok(out)
}

pub fn copy_to_user(addr: u64, data: &[u8]) -> Result<(), Errno> {
    let mut off = 0;
    for_each_chunk(addr, data.len(), true, |p, n| {
        // SAFETY: as above, and the page is user-writable.
        unsafe { core::ptr::copy_nonoverlapping(data[off..].as_ptr(), p, n) };
        off += n;
        Ok(())
    })
}

/// Copy a path argument (at most `MAX_PATH` bytes of UTF-8).
pub fn copy_path(addr: u64, len: u64) -> Result<alloc::string::String, Errno> {
    if len as usize > crate::fs::MAX_PATH {
        return Err(Errno::NameTooLong);
    }
    let bytes = copy_from_user(addr, len as usize)?;
    alloc::string::String::from_utf8(bytes).map_err(|_| Errno::Inval)
}

pub fn put_u64s(addr: u64, words: &[u64]) -> Result<(), Errno> {
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    copy_to_user(addr, &bytes)
}
