// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Low-level context switch (x86-64 System V).
//!
//! Only callee-saved registers need saving: the switch is an ordinary
//! function call from the compiler's point of view. Everything else
//! (including an interrupted thread's full state) is already on its stack.

use core::arch::global_asm;

unsafe extern "C" {
    /// Save callee-saved registers on the current stack, store RSP into
    /// `*old_rsp`, load `new_rsp`, restore and return into the new thread.
    pub fn context_switch(old_rsp: *mut u64, new_rsp: u64);
    /// First "return address" of a new thread; expects r12 = closure ptr.
    pub fn thread_trampoline();
}

global_asm!(
    ".global context_switch",
    "context_switch:",
    "    push rbp",
    "    push rbx",
    "    push r12",
    "    push r13",
    "    push r14",
    "    push r15",
    "    mov [rdi], rsp",
    "    mov rsp, rsi",
    "    pop r15",
    "    pop r14",
    "    pop r13",
    "    pop r12",
    "    pop rbx",
    "    pop rbp",
    "    ret",
    "",
    ".global thread_trampoline",
    "thread_trampoline:",
    "    mov rdi, r12",
    "    and rsp, -16", // SysV: RSP 16-byte aligned before `call`
    "    call {start}",
    "    ud2",
    start = sym super::thread_start,
);

/// Build the initial stack of a new thread so that `context_switch`
/// "returns" into `thread_trampoline` with r12 = `arg`.
///
/// # Safety
/// `top` must be the 16-aligned top of a mapped, writable, unused stack.
pub unsafe fn init_stack(top: u64, arg: u64) -> u64 {
    let frame: [u64; 7] = [
        0,   // r15
        0,   // r14
        0,   // r13
        arg, // r12
        0,   // rbx
        0,   // rbp
        thread_trampoline as unsafe extern "C" fn() as usize as u64,
    ];
    let rsp = top - 8 * frame.len() as u64 - 8; // keep a dummy slot at the top
    // SAFETY: upheld by caller; the frame fits well inside the stack.
    unsafe { core::ptr::copy_nonoverlapping(frame.as_ptr(), rsp as *mut u64, frame.len()) };
    rsp
}
