// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Wi-Fi station for Sefar OS (no_std + alloc), written from scratch:
//! 802.11 frames, WPA2-Personal (PSK, 4-way and group handshakes) and CCMP.
//! The hardware driver (kernel) feeds it frames; it never touches hardware.
#![no_std]
extern crate alloc;

pub mod crypto;
pub mod frame;
pub mod sha1;
pub mod station;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod vectors;
