// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! The calculator that comes with the system. It is the SDK's example app,
//! from the same sources; only how it starts differs: the desktop starts it
//! isolated, with nothing but its window.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "../../../examples/calculator/src/calc.rs"]
mod calc;
#[path = "../../../examples/calculator/src/decimal.rs"]
mod decimal;
#[path = "../../../examples/calculator/src/layout.rs"]
mod layout;

sefar_sdk::libsefar::entry!(main);

fn main(args: &[&str]) -> i32 {
    let mut app = calc::Calc::default();
    sefar_sdk::run_isolated(
        ("Calculator", "الحاسبة"),
        "org.sefar.calculator",
        calc::OPENS,
        args,
        &mut app,
    )
}
