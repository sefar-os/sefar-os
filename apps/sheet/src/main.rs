// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The spreadsheet: tables of numbers and texts, with formulas. The desktop
//! starts it isolated, gives it the file the person opened and saves what it
//! sends; what a table is and does is in the crate `sheet-core`.
#![no_std]
#![no_main]
extern crate alloc;

mod typing;
mod view;
mod window;
mod words;

sefar_sdk::main!(window::OPENS, window::Window::new());
