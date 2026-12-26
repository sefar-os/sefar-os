// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! The calculator: an app built with the Sefar OS SDK, outside the
//! system's sources (`ssdk build`). Decimal arithmetic (src/decimal.rs), so
//! 0.1 + 0.2 is 0.3. It lays itself out from its own window's size
//! (src/layout.rs). Clicks, or keys: digits, `.`, `+ - * x /`, `%`, Enter
//! or `=`, Backspace, Escape or `c` to clear. Each sum done is also printed
//! (`calculator: 7 × 6 = 42`), for the tests (scripts/test-sdk.py).
#![no_std]
#![no_main]

extern crate alloc;

mod calc;
mod decimal;
mod layout;

// The window's size inside its frame; its id and title come from sefar.toml.
sefar_sdk::main!(calc::OPENS, calc::Calc::default());
