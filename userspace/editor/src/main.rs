// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The text editor: UTF-8 text up to 4 MiB, in Arabic and English, with
//! undo, search and the clipboard. The desktop starts it isolated: it can
//! open no file and reach no network, and works only on the file the person
//! opened, which the desktop gives it and saves for it (`App::given`).
#![no_std]
#![no_main]

extern crate alloc;

mod doc;
mod editor;
mod page;

sefar_sdk::libsefar::entry!(main);

fn main(args: &[&str]) -> i32 {
    let mut app = editor::Editor::default();
    sefar_sdk::run_isolated(
        ("Text Editor", "محرر النصوص"),
        "org.sefar.editor",
        editor::OPENS,
        args,
        &mut app,
    )
}
