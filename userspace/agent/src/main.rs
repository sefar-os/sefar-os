// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! `agent NAME PROGRAM [ARGS...]`: run PROGRAM as agent NAME.
//!
//! The kernel gives the agent a user id of its own and a home directory
//! (`/disk/agents/NAME`, private to it). Files it makes are private to it:
//! other agents cannot read, list or change them. The identity is for good:
//! the program, and everything it starts, stays that agent.
#![no_std]
#![no_main]
extern crate alloc;
use alloc::string::String;
use libsefar::{self as os, INHERIT, entry, eprintln, println};

entry!(main);

fn main(args: &[&str]) -> i32 {
    let (Some(&name), Some(&prog)) = (args.get(1), args.get(2)) else {
        eprintln!("usage: agent NAME PROGRAM [ARGS...]");
        return 2;
    };
    let (uid, home) = match os::agent_begin(name) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("agent: cannot become agent {}: {}", name, e);
            return 1;
        }
    };
    println!("agent {} (uid {}), home {}", name, uid, home);
    let path: String = if prog.contains('/') {
        prog.into()
    } else {
        alloc::format!("/bin/{}", prog)
    };
    match os::spawn(&path, &args[2..], INHERIT, INHERIT).and_then(os::wait) {
        Ok(code) => code as i32,
        Err(e) => {
            eprintln!("agent: {}: {}", prog, e);
            127
        }
    }
}
