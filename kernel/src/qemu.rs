// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! QEMU `isa-debug-exit` device, used by automated tests.

#[repr(u32)]
#[cfg_attr(not(feature = "ktest"), allow(dead_code))]
pub enum ExitCode {
    /// QEMU process exits with (0x10 << 1) | 1 = 33.
    Success = 0x10,
    /// QEMU process exits with 35.
    Failure = 0x11,
}

pub fn exit(code: ExitCode) -> ! {
    // SAFETY: port 0xF4 is only present when QEMU is started with
    // `-device isa-debug-exit,iobase=0xf4`; elsewhere the write is ignored.
    unsafe { crate::arch::port::outl(0xF4, code as u32) };
    crate::arch::halt_forever()
}
