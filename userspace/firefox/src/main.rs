// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! `firefox [URL...]`: start Debian's Firefox ESR (installed with apt) with
//! the settings it needs on Sefar OS. Its sandboxes rely on Linux features
//! Sefar OS does not have yet (seccomp, namespaces); asked for anyway,
//! Firefox stops itself (MOZ_CRASH, a write to address 0). Its home (the
//! profile: bookmarks, history) is kept on /data when there is one.
#![no_std]
#![no_main]
extern crate alloc;
use alloc::string::String;
use alloc::vec::Vec;
use libsefar::{self as os, INHERIT, entry, eprintln};

entry!(main);

const FIREFOX: &str = "/usr/bin/firefox-esr";

fn main(args: &[&str]) -> i32 {
    if os::stat(FIREFOX).is_err() {
        eprintln!("firefox: Firefox is not installed. Install it with: apt install firefox-esr");
        return 1;
    }
    let home = if os::stat("/data").is_ok() {
        let _ = os::mkdir("/data/home");
        "/data/home"
    } else {
        "/tmp"
    };
    let home = String::from("HOME=") + home;
    let mut argv: Vec<&str> = alloc::vec![
        "env",
        &home,
        "MOZ_ENABLE_WAYLAND=1",
        "MOZ_DISABLE_CONTENT_SANDBOX=1",
        "MOZ_DISABLE_RDD_SANDBOX=1",
        "MOZ_DISABLE_SOCKET_PROCESS_SANDBOX=1",
        "MOZ_DISABLE_GMP_SANDBOX=1",
        "MOZ_DISABLE_UTILITY_SANDBOX=1",
        "MOZ_CRASHREPORTER_DISABLE=1",
        FIREFOX,
        "--no-remote",
    ];
    argv.extend(args.iter().skip(1));
    match os::spawn("/usr/bin/env", &argv, INHERIT, INHERIT) {
        Ok(pid) => os::wait(pid).map_or(1, |c| c as i32),
        Err(e) => {
            eprintln!("firefox: /usr/bin/env: {}", e);
            1
        }
    }
}
