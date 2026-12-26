// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! What Sefar Boot (`boot/sefar-boot`) hands to the Sefar Kernel.
//!
//! State at the kernel's entry point:
//! - `rdi` holds the address of a [`BootInfo`]; every pointer in it is an
//!   address in the direct map (physical address + [`HHDM`]);
//! - long mode, 4-level paging, interrupts off, boot services exited, the
//!   firmware's virtual address map never set;
//! - the page tables hold the kernel at its linked addresses and all RAM at
//!   [`HHDM`] (and at its physical address, which the kernel must not use);
//! - the kernel's image is physically contiguous;
//! - a 64 KiB stack in memory the map calls `BOOTLOADER_RECLAIMABLE`.
#![no_std]

/// The direct map of physical memory starts here (PML4 entry 256).
pub const HHDM: u64 = 0xFFFF_8000_0000_0000;
pub const MAGIC: [u8; 8] = *b"SEFARBT1";
/// Pages the kernel needs in low memory to start another CPU.
pub const AP_PAGES: u64 = 4;
/// Goes up with every change of a structure below.
pub const VERSION: u32 = 1;

#[repr(C)]
pub struct BootInfo {
    pub magic: [u8; 8],
    pub version: u32,
    /// Bytes of this structure.
    pub size: u32,
    pub loader_version: Text,
    pub cmdline: Text,
    /// The kernel's file, as read.
    pub kernel_file: File,
    /// Where the kernel's image is: physical, and linked.
    pub kernel_phys: u64,
    pub kernel_virt: u64,
    pub modules: *const File,
    pub module_count: u64,
    /// Sorted by address, without overlaps.
    pub memmap: *const MemmapEntry,
    pub memmap_count: u64,
    /// `framebuffer.address` is null without a screen.
    pub framebuffer: Framebuffer,
    /// Physical addresses; 0 when missing.
    pub rsdp: u64,
    pub efi_system_table: u64,
    /// The firmware's own memory map, from the ExitBootServices that worked.
    pub efi_memmap: u64,
    pub efi_memmap_size: u64,
    pub efi_desc_size: u64,
    /// The whole disk the files came from: its MBR signature and GPT disk
    /// GUID (in on-disk byte order); zero when unknown or a CD.
    pub mbr_disk_id: u32,
    pub _pad: u32,
    pub gpt_disk_guid: [u8; 16],
    /// `AP_PAGES` pages below 640 KiB for starting the other CPUs; 0 if the
    /// firmware had none.
    pub ap_pages: u64,
}

/// UTF-8 text.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Text {
    pub ptr: *const u8,
    pub len: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct File {
    pub path: Text,
    pub data: *const u8,
    pub size: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemmapEntry {
    pub base: u64,
    pub length: u64,
    pub kind: u64,
}

/// Kinds of memory (`MemmapEntry::kind`), numbered as Limine numbers them.
pub mod memtype {
    pub const USABLE: u64 = 0;
    pub const RESERVED: u64 = 1;
    pub const ACPI_RECLAIMABLE: u64 = 2;
    pub const ACPI_NVS: u64 = 3;
    pub const BAD: u64 = 4;
    pub const BOOTLOADER_RECLAIMABLE: u64 = 5;
    pub const EXECUTABLE_AND_MODULES: u64 = 6;
    pub const FRAMEBUFFER: u64 = 7;
}

/// The screen (the same layout as Limine's, so the kernel has one type).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Framebuffer {
    pub address: *mut u8,
    pub width: u64,
    pub height: u64,
    pub pitch: u64,
    pub bpp: u16,
    /// 1: red, green and blue at the shifts below.
    pub memory_model: u8,
    pub red_mask_size: u8,
    pub red_mask_shift: u8,
    pub green_mask_size: u8,
    pub green_mask_shift: u8,
    pub blue_mask_size: u8,
    pub blue_mask_shift: u8,
}
