// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Copy stdin to stdout in upper case (a pipe demo: `hello | upper`).
#![no_std]
#![no_main]
use libsefar::{entry, read, write};

entry!(main);

fn main(_args: &[&str]) -> i32 {
    let mut buf = [0u8; 512];
    loop {
        match read(0, &mut buf) {
            Ok(0) => return 0,
            Ok(n) => {
                buf[..n].make_ascii_uppercase();
                if write(1, &buf[..n]).is_err() {
                    return 1;
                }
            }
            Err(_) => return 1,
        }
    }
}
