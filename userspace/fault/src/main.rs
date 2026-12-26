// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Deliberately crash, to show that a faulting program does not take the
//! system down. `fault read` (default) or `fault exec`.
#![no_std]
#![no_main]
use libsefar::{entry, println};

entry!(main);

fn main(args: &[&str]) -> i32 {
    println!("fault: about to touch kernel memory...");
    // SAFETY: intentionally unsound: this must page-fault.
    unsafe {
        if args.get(1) == Some(&"exec") {
            let f: extern "C" fn() = core::mem::transmute(0xffff_ffff_8000_1000usize);
            f();
        }
        core::ptr::read_volatile(0xffff_ffff_8000_0000 as *const u8);
    }
    println!("fault: this line must never print");
    1
}
