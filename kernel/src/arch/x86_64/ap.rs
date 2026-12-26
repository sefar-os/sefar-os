// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Starting application processors (APs) ourselves: INIT, then a startup
//! IPI at a small program below 1 MiB that takes the CPU from real mode to
//! long mode and into the kernel.
//!
//! The pages come from `pmm::ap_pages` (reserved before anything else is
//! allocated): the program, then a private PML4, PDPT and PD. That table
//! maps the first 2 MiB at their physical addresses, which the program
//! needs while paging goes on, plus the shared kernel half. It is used only
//! until the AP loads the kernel's own table.

use crate::memory::{phys_to_virt, pmm, vmm};

core::arch::global_asm!(
    ".section .rodata.ap_trampoline, \"a\"",
    ".balign 16",
    ".global __ap_start, __ap_end, __ap_code32, __ap_code64",
    ".global __ap_far32, __ap_far64, __ap_gdtr, __ap_gdt",
    ".global __ap_cr3, __ap_stack, __ap_arg, __ap_entry",
    "__ap_start:",
    ".code16",
    "cli",
    "cld",
    "xorl %ebx, %ebx",
    "movw %cs, %bx",
    "movw %bx, %ds",
    "shll $4, %ebx", // ebx = physical address of this page
    "lgdtl (__ap_gdtr - __ap_start)",
    "movl %cr0, %eax",
    "orl $1, %eax",
    "movl %eax, %cr0",
    "ljmpl *(__ap_far32 - __ap_start)",
    ".code32",
    "__ap_code32:",
    "movw $0x10, %ax",
    "movw %ax, %ds",
    "movw %ax, %es",
    "movw %ax, %ss",
    "movl $0x20, %eax", // CR4.PAE
    "movl %eax, %cr4",
    "movl (__ap_cr3 - __ap_start)(%ebx), %eax",
    "movl %eax, %cr3",
    "movl $0xC0000080, %ecx",
    "rdmsr",
    "orl $0x900, %eax", // EFER.LME and NXE (the kernel half uses NX)
    "wrmsr",
    // PG, WP, NE, ET, MP, PE; clears CD and NW, which INIT sets.
    "movl $0x80010033, %eax",
    "movl %eax, %cr0",
    "ljmpl *(__ap_far64 - __ap_start)(%ebx)",
    ".code64",
    "__ap_code64:",
    "movl %ebx, %ebx",
    "movq (__ap_stack - __ap_start)(%rbx), %rsp",
    "movq (__ap_arg - __ap_start)(%rbx), %rdi",
    "movq (__ap_entry - __ap_start)(%rbx), %rax",
    "xorl %ebp, %ebp",
    "pushq $0",
    "jmpq *%rax",
    ".balign 8",
    "__ap_gdt: .quad 0, 0x00CF9A000000FFFF, 0x00CF92000000FFFF, 0x00AF9A000000FFFF",
    "__ap_gdtr: .word 31",
    ".long 0",
    ".balign 4",
    "__ap_far32: .long 0",
    ".word 0x08",
    ".balign 4",
    "__ap_far64: .long 0",
    ".word 0x18",
    ".balign 8",
    "__ap_cr3: .quad 0",
    "__ap_stack: .quad 0",
    "__ap_arg: .quad 0",
    "__ap_entry: .quad 0",
    "__ap_end:",
    ".text",
    options(att_syntax)
);

unsafe extern "C" {
    static __ap_start: u8;
    static __ap_end: u8;
    static __ap_code32: u8;
    static __ap_code64: u8;
    static __ap_far32: u8;
    static __ap_far64: u8;
    static __ap_gdtr: u8;
    static __ap_gdt: u8;
    static __ap_cr3: u8;
    static __ap_stack: u8;
    static __ap_arg: u8;
    static __ap_entry: u8;
}

const PAGE: u64 = 4096;
const STACK_PAGES: u64 = 16;

/// The startup program, copied to its low page. One CPU uses it at a time.
pub struct Trampoline {
    phys: u64,
}

impl Trampoline {
    /// `None` when no memory below 1 MiB was free.
    pub fn new() -> Option<Self> {
        let phys = pmm::ap_pages()?;
        let (pml4, pdpt, pd) = (phys + PAGE, phys + 2 * PAGE, phys + 3 * PAGE);
        // SAFETY: the four pages are reserved for this and reachable through
        // the HHDM; the kernel's PML4 is only read, and its upper half never
        // changes after `vmm::init`. The program is smaller than a page.
        unsafe {
            core::ptr::write_bytes(phys_to_virt(phys) as *mut u8, 0, 4 * PAGE as usize);
            let len = &raw const __ap_end as usize - &raw const __ap_start as usize;
            core::ptr::copy_nonoverlapping(
                &raw const __ap_start,
                phys_to_virt(phys) as *mut u8,
                len,
            );
            let kernel = phys_to_virt(vmm::kernel_pml4()) as *const u64;
            let top = phys_to_virt(pml4) as *mut u64;
            core::ptr::copy_nonoverlapping(kernel.add(256), top.add(256), 256);
            let table = vmm::flags::PRESENT | vmm::flags::WRITABLE;
            *top = pdpt | table;
            *(phys_to_virt(pdpt) as *mut u64) = pd | table;
            *(phys_to_virt(pd) as *mut u64) = table | vmm::flags::HUGE;
        }
        let t = Self { phys };
        t.put32(&raw const __ap_gdtr, 2, t.address(&raw const __ap_gdt));
        t.put32(&raw const __ap_far32, 0, t.address(&raw const __ap_code32));
        t.put32(&raw const __ap_far64, 0, t.address(&raw const __ap_code64));
        t.put64(&raw const __ap_cr3, pml4);
        Some(t)
    }

    /// Give the next CPU its argument, entry point and a new stack.
    pub fn prepare(&self, arg: u64, entry: extern "C" fn(usize) -> !) -> bool {
        // Never freed: it stays the CPU's idle stack.
        let Some(stack) = pmm::alloc_contiguous(STACK_PAGES) else {
            return false;
        };
        self.put64(
            &raw const __ap_stack,
            phys_to_virt(stack) + STACK_PAGES * PAGE,
        );
        self.put64(&raw const __ap_arg, arg);
        self.put64(&raw const __ap_entry, entry as usize as u64);
        true
    }

    /// The startup IPI's vector: the page number of the program.
    pub fn vector(&self) -> u8 {
        (self.phys / PAGE) as u8
    }

    /// Physical address of `symbol` in the copy.
    fn address(&self, symbol: *const u8) -> u32 {
        (self.phys + (symbol as u64 - &raw const __ap_start as u64)) as u32
    }

    fn put32(&self, symbol: *const u8, offset: u64, v: u32) {
        let at = phys_to_virt(self.address(symbol) as u64) + offset;
        // SAFETY: a field inside our copy of the program; volatile because
        // another CPU reads it.
        unsafe {
            (at as *mut u8)
                .cast::<[u8; 4]>()
                .write_volatile(v.to_le_bytes())
        };
    }

    fn put64(&self, symbol: *const u8, v: u64) {
        self.put32(symbol, 0, v as u32);
        self.put32(symbol, 4, (v >> 32) as u32);
    }
}
