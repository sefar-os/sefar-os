// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The page tables the kernel starts on: all RAM at its physical address
//! (this program runs there) and at the direct map's, and the kernel's
//! image at its linked address. The kernel replaces them early on.

use crate::uefi;
use boot_info::HHDM;

const PRESENT: u64 = 1;
const WRITABLE: u64 = 1 << 1;
const HUGE: u64 = 1 << 7;
const NO_EXECUTE: u64 = 1 << 63;
const ADDRESS: u64 = 0x000F_FFFF_FFFF_F000;
const SMALL: u64 = 4096;
const LARGE: u64 = 2 << 20;

pub struct Tables {
    pub top: u64,
}

impl Tables {
    pub fn new() -> Option<Self> {
        Some(Self {
            top: uefi::allocate_pages(1)?,
        })
    }

    /// The entry for `virt` in the table of `level` (1: 4 KiB pages, 2:
    /// 2 MiB pages), making the tables above it; the entry of a large page
    /// if one already covers `virt`. `None` without memory.
    fn entry(&mut self, virt: u64, level: u32) -> Option<*mut u64> {
        let mut table = self.top;
        for l in (level..=4).rev() {
            let index = virt >> (12 + 9 * (l - 1)) & 511;
            let e = (table + index * 8) as *mut u64;
            if l == level {
                return Some(e);
            }
            // SAFETY: an entry of one of our own tables.
            unsafe {
                if *e == 0 {
                    *e = uefi::allocate_pages(1)? | PRESENT | WRITABLE;
                } else if *e & HUGE != 0 {
                    return Some(e);
                }
                table = *e & ADDRESS;
            }
        }
        None
    }

    /// Map `[phys, phys + len)` (whole pages) in the direct map.
    pub fn map_ram(&mut self, phys: u64, len: u64) -> Option<()> {
        let (mut p, end) = (phys, phys + len);
        while p < end {
            let large = p.is_multiple_of(LARGE) && end - p >= LARGE;
            let e = self.entry(p + HHDM, if large { 2 } else { 1 })?;
            // SAFETY: as in `entry`. A large page already there (firmware
            // descriptors that overlap) maps the same address: it stays.
            unsafe {
                if *e & HUGE == 0 {
                    *e = p | PRESENT | WRITABLE | if large { HUGE } else { 0 };
                }
            }
            p += if large { LARGE } else { SMALL };
        }
        Some(())
    }

    /// Map pages of the kernel's image.
    pub fn map_kernel(
        &mut self,
        virt: u64,
        phys: u64,
        len: u64,
        write: bool,
        execute: bool,
    ) -> Option<()> {
        for at in (0..len).step_by(SMALL as usize) {
            let e = self.entry(virt + at, 1)?;
            let mut v = (phys + at) | PRESENT;
            if write {
                v |= WRITABLE;
            }
            if !execute {
                v |= NO_EXECUTE;
            }
            // SAFETY: as in `entry`.
            unsafe {
                if *e & HUGE != 0 {
                    return None; // cannot be: the direct map is elsewhere
                }
                *e = v;
            }
        }
        Some(())
    }

    /// Make the direct map visible at physical addresses too.
    pub fn finish(&mut self) {
        let top = self.top as *mut u64;
        // SAFETY: our top table: the entries from 256 (HHDM) on hold the
        // direct map; the kernel's entry 511 stays where it is.
        unsafe {
            for i in 0..255 {
                *top.add(i) = *top.add(256 + i);
            }
        }
    }
}
