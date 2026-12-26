// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

include!("../crates/sefar-icon/wordmark.rs");

fn main() {
    println!("cargo:rerun-if-changed=linker.ld");
    // The system's version, for the screen of a system that stopped: it says
    // which symbols its addresses belong to.
    println!("cargo:rerun-if-changed=../VERSION");
    let version = std::fs::read_to_string("../VERSION").expect("VERSION");
    println!("cargo:rustc-env=SYSTEM_VERSION={}", version.trim());
    wordmark("..", "Sefar OS");
}
