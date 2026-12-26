// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! `passwd [NAME]`: set a password (root only, since the hashes in
//! `/disk/shadow` are readable and writable only by root).
//! `passwd -a NAME`: add a user (uid from 1000, home `/data/users/NAME`).
#![no_std]
#![no_main]
extern crate alloc;
use alloc::format;
use libsefar::users;
use libsefar::{self as os, entry, eprintln, print};

entry!(main);

fn main(args: &[&str]) -> i32 {
    if os::getuid() != 0 {
        eprintln!("passwd: only root can change passwords");
        return 1;
    }
    let (add, name) = match args.get(1..).unwrap_or(&[]) {
        [] => (false, "root"),
        ["-a", n] => (true, *n),
        [n] if !n.starts_with('-') => (false, *n),
        _ => {
            eprintln!("usage: passwd [NAME] | passwd -a NAME");
            return 2;
        }
    };
    if !users::valid_name(name) {
        eprintln!("passwd: bad user name (use a-z, 0-9, _)");
        return 2;
    }
    if add {
        match users::add_user(name) {
            Ok(u) => print!("Added {} (uid {}).\n", u.name, u.uid),
            Err(e) => {
                eprintln!("passwd: {}", e);
                return 1;
            }
        }
    } else if !users::users().iter().any(|u| u.name == name) {
        eprintln!("passwd: no user {}", name);
        return 1;
    }
    print!("New password for {}: ", name);
    let Some(a) = users::read_line(false) else {
        return 1;
    };
    print!("Repeat it: ");
    let Some(b) = users::read_line(false) else {
        return 1;
    };
    if a != b || a.len() < 4 {
        eprintln!("passwd: passwords differ or are shorter than 4 characters");
        return 1;
    }
    let mut shadow = users::shadow();
    if users::save_hash(&mut shadow, users::make_hash(name, &a)).is_err() {
        eprintln!("passwd: cannot write {}", users::SHADOW);
        return 1;
    }
    os::audit(&format!("password set for {}", name));
    print!("Password updated.\n");
    0
}
