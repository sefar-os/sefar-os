// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! sefar-vk: a small Vulkan 1.1 device over `sefar-3d`, so that ANGLE can
//! draw WebGL 1 pages with Sefar's own graphics (docs/webgl-card-plan.md).
//!
//! It answers the functions ANGLE calls, from Vulkan's public
//! specification, and offers no more than ANGLE needs. What it cannot draw
//! it leaves out and says once. It is linked into Sefar Browser next to
//! SwiftShader: `front.rs` hands every call to the device it is for.
//!
//! Pictures are drawn on the processor, or, in images for trials, with the
//! graphics card (`card.rs`); what that does not take the processor draws.
pub mod api;
mod card;
mod format;
#[cfg(sefar_front)]
mod front;
mod meter;
mod object;
mod paint;
mod record;
#[cfg(test)]
mod tests;
#[allow(clippy::all, non_camel_case_types)]
#[rustfmt::skip]
pub mod vk;

use std::{collections::BTreeSet, sync::Mutex};

/// Say once in the log what is missing.
fn say(what: &'static str) {
    say_all(&format!("cannot do: {what}"));
}
/// The same for all else worth a line.
fn say_all(what: &str) {
    static SAID: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if said.insert(what.into()) {
        let line = format!("sefar-vk: {what}\n");
        #[cfg(not(sefar_front))]
        eprint!("{line}");
        // Rust's own standard error is not connected in the browser.
        #[cfg(sefar_front)]
        {
            unsafe extern "C" {
                fn write(file: i32, from: *const u8, len: usize) -> isize;
            }
            unsafe { write(2, line.as_ptr(), line.len()) };
        }
    }
}
