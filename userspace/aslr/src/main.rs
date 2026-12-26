// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Print where this run's stack and anonymous memory landed (ASLR check):
//! `stack=0x... mmap=0x...`. Two runs should print different addresses.
#![no_std]
#![no_main]
use libsefar::{self as os, entry};

entry!(main);

fn main(_args: &[&str]) -> i32 {
    let local = 0u64;
    let stack = core::ptr::addr_of!(local) as u64;
    let Ok(mem) = os::mmap_anon(4096) else {
        return 1;
    };
    os::println!("stack={:#x} mmap={:#x}", stack, mem as u64);
    0
}
