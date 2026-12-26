// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The parts of Sefar Boot that need no firmware: reading the ISO's file
//! system, the kernel's ELF file, the boot menu and the memory map.
#![no_std]
extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod config;
pub mod disk;
pub mod elf;
pub mod iso9660;
pub mod memmap;

/// `N` bytes at `at`, if `data` has them.
fn bytes<const N: usize>(data: &[u8], at: usize) -> Option<[u8; N]> {
    data.get(at..at.checked_add(N)?)?.try_into().ok()
}
