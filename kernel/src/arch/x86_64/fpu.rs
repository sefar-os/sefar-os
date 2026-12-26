// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! User FPU/SSE/AVX state. With XSAVE (and AVX) the CPU saves x87, SSE
//! and the upper halves of the AVX registers; without it, `fxsave` (x87 and
//! SSE only) as before. Programs see AVX in CPUID only once the OS has set
//! CR4.OSXSAVE and XCR0, so glibc picks its AVX code only then (Linux
//! `arch/x86/kernel/fpu/xstate.c`). AVX-512 is not enabled: its state is
//! large and not needed yet.

use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// Bytes of a saved area (the largest we enable: x87 + SSE + AVX = 832).
pub const AREA: usize = 1024;
/// x87, SSE, AVX.
const FEATURES: u64 = 0b111;

static XSAVE: AtomicBool = AtomicBool::new(false);
/// Bytes `xsave` writes for `FEATURES` (CPUID 0xD), or 512.
static SIZE: AtomicUsize = AtomicUsize::new(512);

/// A saved state, aligned as `xsave` needs.
#[repr(C, align(64))]
pub struct Area(pub [u8; AREA]);

impl Area {
    /// The state a new program starts with: x87 control word 0x37F,
    /// MXCSR 0x1F80, everything else in its initial state.
    pub const fn initial() -> Self {
        let mut a = [0u8; AREA];
        a[0] = 0x7f;
        a[1] = 0x03;
        a[24] = 0x80;
        a[25] = 0x1f;
        Self(a)
    }
}

static INITIAL: Area = Area::initial();

/// Turn on XSAVE and AVX on this CPU, if it has them. Run on every CPU
/// after `enable_sse`; all CPUs of one machine agree.
pub fn enable() {
    use core::arch::x86_64::{__cpuid, __cpuid_count};
    let ecx = __cpuid(1).ecx;
    if ecx & (1 << 26) == 0 || ecx & (1 << 28) == 0 {
        return; // no XSAVE or no AVX: keep fxsave
    }
    let supported = __cpuid_count(0xd, 0).eax as u64;
    if supported & FEATURES != FEATURES {
        return;
    }
    // SAFETY: the CPU has XSAVE (checked above); OSXSAVE only allows
    // XGETBV/XSETBV/XSAVE, and XCR0 gets only bits the CPU supports.
    unsafe {
        super::regs::write_cr4(super::regs::read_cr4() | (1 << 18));
        core::arch::asm!("xsetbv", in("ecx") 0u32, in("eax") FEATURES as u32, in("edx") 0u32,
            options(nomem, nostack));
    }
    // SAFETY: as above.
    let size = __cpuid_count(0xd, 0).ebx as usize;
    assert!((576..=AREA).contains(&size), "xsave area of {} bytes", size);
    SIZE.store(size, Ordering::Relaxed);
    XSAVE.store(true, Ordering::Relaxed);
}

/// Whether the AVX state is saved too.
pub fn xsave() -> bool {
    XSAVE.load(Ordering::Relaxed)
}

/// Bytes of the saved state (512 without XSAVE).
pub fn size() -> usize {
    SIZE.load(Ordering::Relaxed)
}

/// Save this CPU's user FPU state.
///
/// # Safety
/// `area` points to a writable, 64-byte aligned `AREA`-byte buffer.
pub unsafe fn save(area: *mut u8) {
    if xsave() {
        // SAFETY: caller's buffer; XSAVE is on (`enable`).
        unsafe {
            core::arch::asm!("xsave64 [{}]", in(reg) area, in("eax") u32::MAX, in("edx") u32::MAX,
                options(nostack))
        };
    } else {
        // SAFETY: caller's buffer (16-byte alignment suffices).
        unsafe { core::arch::asm!("fxsave64 [{}]", in(reg) area, options(nostack)) };
    }
}

/// Load a state saved by `save` (or one checked by `sanitize`).
///
/// # Safety
/// `area` points to a valid, 64-byte aligned saved state.
pub unsafe fn restore(area: *const u8) {
    if xsave() {
        // SAFETY: caller's valid area; XSAVE is on.
        unsafe {
            core::arch::asm!("xrstor64 [{}]", in(reg) area, in("eax") u32::MAX, in("edx") u32::MAX,
                options(nostack))
        };
    } else {
        // SAFETY: caller's valid area.
        unsafe { core::arch::asm!("fxrstor64 [{}]", in(reg) area, options(nostack)) };
    }
}

/// Put this CPU's user FPU state back to the initial one.
pub fn reset() {
    // SAFETY: a valid static initial state (header all zero, so every
    // component is set to its initial value; MXCSR comes from the area).
    unsafe { restore(INITIAL.0.as_ptr()) };
}

/// Make a state that came from a program safe to load: MXCSR bits the CPU
/// lacks and a bad XSAVE header would fault inside the kernel. `mxcsr_mask`
/// is this CPU's (from an `fxsave`).
pub fn sanitize(a: &mut Area, mxcsr_mask: u32) {
    let allowed = if mxcsr_mask == 0 { 0xFFBF } else { mxcsr_mask };
    let mx = u32::from_le_bytes(a.0[24..28].try_into().unwrap()) & allowed;
    a.0[24..28].copy_from_slice(&mx.to_le_bytes());
    if xsave() {
        let bv = u64::from_le_bytes(a.0[512..520].try_into().unwrap()) & FEATURES;
        a.0[512..520].copy_from_slice(&bv.to_le_bytes());
        a.0[520..576].fill(0); // XCOMP_BV (standard format) and reserved
    }
}
