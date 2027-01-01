// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! `login`: ask for a user name and password, then start that user's shell.
//!
//! Started by init (as root) on the text console in console and server
//! mode. On the first boot (no root password yet) it asks for one and saves
//! its PBKDF2 hash in `/disk/shadow`. A non-root user's shell is confined:
//! writes only under `/tmp` and their home, and it cannot regain root.
//! Exits when the shell ends; init then starts a new login.
#![no_std]
#![no_main]
extern crate alloc;
use alloc::string::String;
use libsefar::users::{self, Hash, User};
use libsefar::{self as os, INHERIT, cap, entry, eprintln, print};

entry!(main);

const MIN_LEN: usize = 4;

fn main(_args: &[&str]) -> i32 {
    if os::getuid() != 0 {
        eprintln!("login: must be started by root");
        return 1;
    }
    loop {
        print!("\n{} login: ", users::hostname());
        let Some(name) = users::read_line(true) else {
            return 1; // console closed
        };
        let name = String::from(name.trim());
        if name.is_empty() {
            continue;
        }
        if let Some(user) = authenticate(&name) {
            return session(&user);
        }
        os::audit(&alloc::format!("login failed for {:?}", name));
        os::sleep_ms(2000); // slow down guessing
        print!("Login incorrect\n");
    }
}

fn authenticate(name: &str) -> Option<User> {
    let user = users::find(name);
    let mut list = users::shadow();
    let entry = list.iter().find(|h| h.name == name).cloned();
    if let (Some(u), None) = (&user, &entry)
        && u.uid == 0
        && !list.iter().any(|h| h.name == "root")
    {
        // Not to be mistaken for a first start: whoever sits here would
        // become the administrator.
        if list.is_empty() && users::is_kept(users::SHADOW) {
            print!(
                "The password file {} is damaged. To choose new passwords, delete it from another system.\n",
                users::SHADOW
            );
            return None;
        }
        return first_password(u, &mut list).then(|| u.clone());
    }
    print!("Password: ");
    let pw = users::read_line(false)?;
    // Always do the same work, so an unknown name is not faster to reject.
    let ok = match &entry {
        Some(h) => h.verify(&pw),
        None => {
            let _ = users::make_hash("x", &pw);
            false
        }
    };
    if ok && user.is_some() {
        users::upgrade_hash(entry.as_ref()?, &pw);
        user
    } else {
        None
    }
}

fn first_password(u: &User, list: &mut alloc::vec::Vec<Hash>) -> bool {
    print!(
        "No password is set for {} yet. Choose one now (at least {} characters).\n",
        u.name, MIN_LEN
    );
    for _ in 0..3 {
        print!("New password: ");
        let Some(a) = users::read_line(false) else {
            return false;
        };
        print!("Repeat it: ");
        let Some(b) = users::read_line(false) else {
            return false;
        };
        if a != b {
            print!("They differ; try again.\n");
        } else if a.len() < MIN_LEN {
            print!("Too short; try again.\n");
        } else {
            if users::save_hash(list, users::make_hash(&u.name, &a)).is_err() {
                print!("Warning: no disk; the password lasts only until this login ends.\n");
            } else {
                print!("Password saved.\n");
            }
            os::audit(&alloc::format!("password set for {}", u.name));
            return true;
        }
    }
    false
}

fn session(u: &User) -> i32 {
    os::audit(&alloc::format!("login {} (uid {})", u.name, u.uid));
    if u.uid != 0 {
        os::users::make_home(u);
        let roots: &[&str] = if u.home == "/" {
            &["/tmp"]
        } else {
            &["/tmp", &u.home]
        };
        if os::sandbox(cap::ALL, roots).is_err() || os::setuid(u.uid).is_err() {
            eprintln!("login: cannot switch to {}", u.name);
            return 1;
        }
    }
    print!("Welcome, {}.\n", u.name);
    match os::spawn("/bin/sh", &["sh"], INHERIT, INHERIT) {
        Ok(pid) => os::wait(pid).unwrap_or(-1) as i32,
        Err(_) => {
            eprintln!("login: cannot start /bin/sh");
            1
        }
    }
}
