// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! x86-64 architecture layer (HAL). Keep interfaces small.

pub mod port;
pub mod syscall;

/// Halt the CPU forever with interrupts disabled.
pub fn halt_forever() -> ! {
    loop {
        // SAFETY: `cli; hlt` only stops this CPU; no memory is touched.
        unsafe { core::arch::asm!("cli", "hlt", options(nomem, nostack)) };
    }
}

pub mod ap;
pub mod apic;
pub mod fpu;
pub mod gdt;
pub mod idt;
mod pic;
mod pit;

/// Initialise CPU tables. Must run before anything can fault.
pub fn init() {
    gdt::init();
    idt::init();
    enable_sse();
    enable_write_combining();
}

/// Page attribute table: entry 1 (selected by PWT alone in a page-table
/// entry) becomes write-combining instead of write-through; the others keep
/// their power-on meaning (0 WB, 2 UC-, 3 UC, 4 WB, 5 WT, 6 UC-, 7 UC).
/// The framebuffer is mapped with it, so pixel writes are sent in bursts
/// instead of one uncached write each. Run on every CPU, the same on all.
pub fn enable_write_combining() {
    const IA32_PAT: u32 = 0x277;
    const PAT: u64 = 0x0007_0406_0007_0106;
    // SAFETY: architectural MSR; no mapping uses PAT entry 1 (PWT without
    // PCD) before this runs, so no memory changes type under a live mapping.
    unsafe { regs::wrmsr(IA32_PAT, PAT) };
}

/// Let user programs use SSE (musl and C compilers need it): CR0.EM off,
/// CR0.MP on, CR4.OSFXSR and OSXMMEXCPT on. Run on every CPU. The kernel
/// itself is built without SSE; the scheduler saves each user thread's
/// SSE state (`fxsave`) when it switches.
pub fn enable_sse() {
    // SAFETY: architectural control bits; every x86-64 CPU has SSE2.
    unsafe {
        regs::write_cr0((regs::read_cr0() & !(1 << 2)) | (1 << 1));
        regs::write_cr4(regs::read_cr4() | (1 << 9) | (1 << 10));
    }
    fpu::enable();
}

/// Disable interrupts; return whether they were enabled before.
pub fn interrupts_disable_save() -> bool {
    let flags: u64;
    // SAFETY: reads RFLAGS and clears IF; no memory is touched.
    unsafe { core::arch::asm!("pushfq", "pop {}", "cli", out(reg) flags, options(nomem)) };
    flags & (1 << 9) != 0
}

/// Are interrupts on on this CPU? (Off inside every spin lock.)
pub fn interrupts_enabled() -> bool {
    let flags: u64;
    // SAFETY: only reads RFLAGS.
    unsafe { core::arch::asm!("pushfq", "pop {}", out(reg) flags, options(nomem)) };
    flags & (1 << 9) != 0
}

pub fn interrupts_enable() {
    // SAFETY: enabling interrupts is valid once the IDT is loaded.
    unsafe { core::arch::asm!("sti", options(nomem, nostack)) };
}

/// Control registers and MSRs.
pub mod regs {
    use core::arch::asm;

    pub fn read_cr0() -> u64 {
        let v;
        // SAFETY: reading CR0 has no side effects.
        unsafe { asm!("mov {}, cr0", out(reg) v, options(nomem, nostack, preserves_flags)) };
        v
    }

    /// # Safety
    /// The new value must keep the CPU in a valid long-mode state.
    pub unsafe fn write_cr0(v: u64) {
        // SAFETY: upheld by caller.
        unsafe { asm!("mov cr0, {}", in(reg) v, options(nostack, preserves_flags)) };
    }

    pub fn read_cr4() -> u64 {
        let v;
        // SAFETY: reading CR4 has no side effects.
        unsafe { asm!("mov {}, cr4", out(reg) v, options(nomem, nostack, preserves_flags)) };
        v
    }

    /// # Safety
    /// Only enable features the CPU supports.
    pub unsafe fn write_cr4(v: u64) {
        // SAFETY: upheld by caller.
        unsafe { asm!("mov cr4, {}", in(reg) v, options(nostack, preserves_flags)) };
    }

    /// The address the last page fault was about.
    pub fn read_cr2() -> u64 {
        let v;
        // SAFETY: reading CR2 has no side effects.
        unsafe { asm!("mov {}, cr2", out(reg) v, options(nomem, nostack, preserves_flags)) };
        v
    }

    pub fn read_cr3() -> u64 {
        let v;
        // SAFETY: reading CR3 has no side effects.
        unsafe { asm!("mov {}, cr3", out(reg) v, options(nomem, nostack, preserves_flags)) };
        v
    }

    /// # Safety
    /// `pml4` must be a valid top-level page table that maps all code and
    /// data the kernel is about to touch, including the current stack.
    pub unsafe fn write_cr3(pml4: u64) {
        // SAFETY: upheld by caller.
        unsafe { asm!("mov cr3, {}", in(reg) pml4, options(nostack, preserves_flags)) };
    }

    pub fn invlpg(addr: u64) {
        // SAFETY: flushing a TLB entry is always safe.
        unsafe { asm!("invlpg [{}]", in(reg) addr, options(nostack, preserves_flags)) };
    }

    pub fn rdmsr(msr: u32) -> u64 {
        let (lo, hi): (u32, u32);
        // SAFETY: callers only pass architectural MSRs that exist on x86-64.
        unsafe {
            asm!("rdmsr", in("ecx") msr, out("eax") lo, out("edx") hi, options(nomem, nostack, preserves_flags))
        };
        ((hi as u64) << 32) | lo as u64
    }

    /// # Safety
    /// Writing an MSR can change CPU behaviour arbitrarily.
    pub unsafe fn wrmsr(msr: u32, v: u64) {
        // SAFETY: upheld by caller.
        unsafe {
            asm!("wrmsr", in("ecx") msr, in("eax") v as u32, in("edx") (v >> 32) as u32, options(nostack, preserves_flags))
        };
    }

    pub const EFER: u32 = 0xC000_0080;
    pub const STAR: u32 = 0xC000_0081;
    pub const LSTAR: u32 = 0xC000_0082;
    pub const FMASK: u32 = 0xC000_0084;
    pub const KERNEL_GS_BASE: u32 = 0xC000_0102;
}
