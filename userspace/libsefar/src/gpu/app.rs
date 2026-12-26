// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! A program that draws with the card (docs/gpu-3d-plan.md, step B): one
//! piece of memory shared with the display driver, and "do what is written
//! there". What to write is `sefar_3d::wire`'s business.
use super::{abi::apps, call};
use crate::sys::{Errno, Result};

pub type Run = fn(usize) -> Result<()>;

/// Memory for `bytes` (whole pages, at most 128 MiB), and the way to have
/// an order in it carried out: so many words, back when it is done. The
/// memory is the program's until it ends.
///
/// `Errno` 22 is "not this order". Any other means no more orders: there is
/// no driver that takes them, or none any more.
pub fn open(bytes: u64) -> Result<(&'static mut [u32], Run)> {
    let mut at = 0u64;
    call(apps::OPEN, 0, bytes, &mut at as *mut u64 as u64)?;
    // SAFETY: zeroed pages of our own from the kernel, never unmapped. The
    // driver and the card use them only while `run` waits in the kernel.
    let memory = unsafe { core::slice::from_raw_parts_mut(at as *mut u32, bytes as usize / 4) };
    Ok((memory, run))
}

fn run(words: usize) -> Result<()> {
    call(apps::RUN, 0, words as u64, 0)
}

/// Does this error leave the way open for other orders?
pub fn refused(e: Errno) -> bool {
    // EINVAL, and EBUSY: the driver had too much to do.
    matches!(e.0, 22 | 16)
}
