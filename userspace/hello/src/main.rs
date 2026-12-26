// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

#![no_std]
#![no_main]
use libsefar::{entry, println};

entry!(main);

fn main(args: &[&str]) -> i32 {
    println!(
        "Hello from an ELF program in user space! (pid {})",
        libsefar::getpid()
    );
    if args.len() > 1 {
        println!("arguments: {:?}", &args[1..]);
    }
    0
}
