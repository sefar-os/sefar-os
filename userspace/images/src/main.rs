// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The picture viewer: PNG, JPEG and BMP. The desktop starts it isolated:
//! it can open no file and reach no network, and is given the picture the
//! person opened and the others of the same folder, to read only
//! (`App::given`). A picture made to break its readers reaches nothing.
//! `images --small`: no window; it makes the small pictures that Files
//! shows for one file, which is descriptor 3, and writes them to its output.
#![no_std]
#![no_main]

extern crate alloc;

mod small;
mod viewer;

sefar_sdk::libsefar::entry!(main);

fn main(args: &[&str]) -> i32 {
    if args.get(1) == Some(&"--small") {
        return small::run();
    }
    let mut app = viewer::Viewer::default();
    sefar_sdk::run_isolated(
        ("Images", "الصور"),
        "org.sefar.images",
        viewer::OPENS,
        args,
        &mut app,
    )
}
