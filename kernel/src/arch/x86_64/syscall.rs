// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! `syscall`/`sysret` entry, per-CPU data and the first jump to ring 3.
//!
//! ABI v0: number in RAX, arguments in RDI, RSI, RDX, R10, R8, R9; result
//! in RAX (negative = -errno). RCX and R11 are clobbered by the CPU.

use super::gdt::{KERNEL_CODE, USER_CODE, USER_DATA};
use super::regs;
use core::arch::global_asm;
use core::cell::UnsafeCell;

/// Per-CPU block reached through GS after `swapgs`. Offsets are used by
/// the assembly below: keep the layout in sync.
#[repr(C)]
struct PerCpu {
    kernel_rsp: u64, // gs:[0]
    user_rsp: u64,   // gs:[8]
}

struct PerCpuCell(UnsafeCell<PerCpu>);
// SAFETY: entry `cpu` is only used by that CPU: written with interrupts off
// (context switch) and by the entry stub while RFLAGS.IF is masked.
unsafe impl Sync for PerCpuCell {}
static PERCPU: [PerCpuCell; crate::smp::MAX_CPUS] = [const {
    PerCpuCell(UnsafeCell::new(PerCpu {
        kernel_rsp: 0,
        user_rsp: 0,
    }))
}; crate::smp::MAX_CPUS];

/// Registers saved by `syscall_entry`, lowest address first.
#[repr(C)]
#[derive(Debug)]
pub struct SyscallFrame {
    pub rax: u64,
    pub rdi: u64,
    pub rsi: u64,
    pub rdx: u64,
    pub r10: u64,
    pub r8: u64,
    pub r9: u64,
    pub r15: u64,
    pub r14: u64,
    pub r13: u64,
    pub r12: u64,
    pub rbx: u64,
    pub rbp: u64,
    pub rflags: u64,
    pub rip: u64,
    pub rsp: u64,
}

/// A full set of user registers, to start a thread somewhere other than a
/// program's entry point (a `fork` child, a `clone` thread). The layout is
/// used by `enter_user_regs`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct UserRegs {
    pub rax: u64,
    pub rbx: u64,
    pub rcx: u64,
    pub rdx: u64,
    pub rsi: u64,
    pub rdi: u64,
    pub rbp: u64,
    pub r8: u64,
    pub r9: u64,
    pub r10: u64,
    pub r11: u64,
    pub r12: u64,
    pub r13: u64,
    pub r14: u64,
    pub r15: u64,
    pub rip: u64,
    pub rsp: u64,
    pub rflags: u64,
}

impl UserRegs {
    /// The registers user code had when it made the system call `f`.
    /// (RCX and R11 hold the return address and flags, as after `syscall`.)
    pub fn from_syscall(f: &SyscallFrame) -> Self {
        Self {
            rax: f.rax,
            rbx: f.rbx,
            rcx: f.rip,
            rdx: f.rdx,
            rsi: f.rsi,
            rdi: f.rdi,
            rbp: f.rbp,
            r8: f.r8,
            r9: f.r9,
            r10: f.r10,
            r11: f.rflags,
            r12: f.r12,
            r13: f.r13,
            r14: f.r14,
            r15: f.r15,
            rip: f.rip,
            rsp: f.rsp,
            rflags: f.rflags,
        }
    }
}

/// Only these RFLAGS bits may come from user space (carry, parity,
/// adjust, zero, sign, direction, overflow); IF is always set.
pub const USER_FLAGS: u64 = 0xCD5;

unsafe extern "C" {
    fn syscall_entry();
    /// Drop to ring 3 with all registers from `regs` (validated by the
    /// caller: canonical user RIP and RSP). Never returns.
    pub fn enter_user_regs(regs: *const UserRegs) -> !;
    /// Drop to ring 3 at `rip` with stack `rsp`. Never returns.
    pub fn enter_user(rip: u64, rsp: u64) -> !;
    /// As `enter_user_regs`, but the thread's FPU/SSE state is kept (it
    /// was just restored, e.g. by `rt_sigreturn`). Never returns.
    pub fn resume_user_regs(regs: *const UserRegs) -> !;
}

global_asm!(
    ".global syscall_entry",
    "syscall_entry:",
    // IF is masked by FMASK: nothing can interrupt us until `sti`.
    "    swapgs",
    "    mov gs:[8], rsp",
    "    mov rsp, gs:[0]",
    "    push qword ptr gs:[8]", // user rsp
    "    swapgs",
    "    push rcx", // user rip
    "    push r11", // user rflags
    "    push rbp",
    "    push rbx",
    "    push r12",
    "    push r13",
    "    push r14",
    "    push r15",
    "    push r9",
    "    push r8",
    "    push r10",
    "    push rdx",
    "    push rsi",
    "    push rdi",
    "    push rax",
    "    mov rdi, rsp", // 16 pushes from a 16-aligned top: aligned for call
    "    sti",
    "    call {dispatch}",
    "    cli",
    "    pop rax",
    "    pop rdi",
    "    pop rsi",
    "    pop rdx",
    "    pop r10",
    "    pop r8",
    "    pop r9",
    "    pop r15",
    "    pop r14",
    "    pop r13",
    "    pop r12",
    "    pop rbx",
    "    pop rbp",
    "    pop r11",
    "    pop rcx",
    "    pop rsp",
    "    sysretq",
    "",
    ".global enter_user",
    "enter_user:",
    "    cli",
    "    push {udata}", // ss
    "    push rsi",     // rsp
    "    push 0x202",   // rflags: IF set
    "    push {ucode}", // cs
    "    push rdi",     // rip
    // A new thread starts with clean SSE/x87 state, not whatever the
    // previous thread on this CPU left in the registers.
    "    fninit",
    "    push 0x1f80",
    "    ldmxcsr [rsp]",
    "    add rsp, 8",
    "    pxor xmm0, xmm0", "    pxor xmm1, xmm1", "    pxor xmm2, xmm2", "    pxor xmm3, xmm3",
    "    pxor xmm4, xmm4", "    pxor xmm5, xmm5", "    pxor xmm6, xmm6", "    pxor xmm7, xmm7",
    "    pxor xmm8, xmm8", "    pxor xmm9, xmm9", "    pxor xmm10, xmm10", "    pxor xmm11, xmm11",
    "    pxor xmm12, xmm12", "    pxor xmm13, xmm13", "    pxor xmm14, xmm14", "    pxor xmm15, xmm15",
    // Do not leak kernel register contents to user space.
    "    xor eax, eax",
    "    xor ebx, ebx",
    "    xor ecx, ecx",
    "    xor edx, edx",
    "    xor esi, esi",
    "    xor edi, edi",
    "    xor ebp, ebp",
    "    xor r8d, r8d",
    "    xor r9d, r9d",
    "    xor r10d, r10d",
    "    xor r11d, r11d",
    "    xor r12d, r12d",
    "    xor r13d, r13d",
    "    xor r14d, r14d",
    "    xor r15d, r15d",
    "    iretq",
    "",
    ".global enter_user_regs",
    "enter_user_regs:",
    "    cli",
    "    push {udata}",          // ss
    "    push qword ptr [rdi + 128]", // rsp
    "    mov rax, [rdi + 136]",
    "    and rax, 0xCD5",
    "    or rax, 0x202",
    "    push rax",              // rflags
    "    push {ucode}",          // cs
    "    push qword ptr [rdi + 120]", // rip
    "    fninit",
    "    push 0x1f80",
    "    ldmxcsr [rsp]",
    "    add rsp, 8",
    "    pxor xmm0, xmm0", "    pxor xmm1, xmm1", "    pxor xmm2, xmm2", "    pxor xmm3, xmm3",
    "    pxor xmm4, xmm4", "    pxor xmm5, xmm5", "    pxor xmm6, xmm6", "    pxor xmm7, xmm7",
    "    pxor xmm8, xmm8", "    pxor xmm9, xmm9", "    pxor xmm10, xmm10", "    pxor xmm11, xmm11",
    "    pxor xmm12, xmm12", "    pxor xmm13, xmm13", "    pxor xmm14, xmm14", "    pxor xmm15, xmm15",
    "    mov rax, [rdi + 0]",
    "    mov rbx, [rdi + 8]",
    "    mov rcx, [rdi + 16]",
    "    mov rdx, [rdi + 24]",
    "    mov rsi, [rdi + 32]",
    "    mov rbp, [rdi + 48]",
    "    mov r8, [rdi + 56]",
    "    mov r9, [rdi + 64]",
    "    mov r10, [rdi + 72]",
    "    mov r11, [rdi + 80]",
    "    mov r12, [rdi + 88]",
    "    mov r13, [rdi + 96]",
    "    mov r14, [rdi + 104]",
    "    mov r15, [rdi + 112]",
    "    mov rdi, [rdi + 40]",
    "    iretq",
    "",
    ".global resume_user_regs",
    "resume_user_regs:",
    "    cli",
    "    push {udata}",          // ss
    "    push qword ptr [rdi + 128]", // rsp
    "    mov rax, [rdi + 136]",
    "    and rax, 0xCD5",
    "    or rax, 0x202",
    "    push rax",              // rflags
    "    push {ucode}",          // cs
    "    push qword ptr [rdi + 120]", // rip
    "    mov rax, [rdi + 0]",
    "    mov rbx, [rdi + 8]",
    "    mov rcx, [rdi + 16]",
    "    mov rdx, [rdi + 24]",
    "    mov rsi, [rdi + 32]",
    "    mov rbp, [rdi + 48]",
    "    mov r8, [rdi + 56]",
    "    mov r9, [rdi + 64]",
    "    mov r10, [rdi + 72]",
    "    mov r11, [rdi + 80]",
    "    mov r12, [rdi + 88]",
    "    mov r13, [rdi + 96]",
    "    mov r14, [rdi + 104]",
    "    mov r15, [rdi + 112]",
    "    mov rdi, [rdi + 40]",
    "    iretq",
    dispatch = sym crate::syscall::dispatch,
    udata = const USER_DATA as u64,
    ucode = const USER_CODE as u64,
);

/// Program the syscall MSRs on the boot CPU.
pub fn init() {
    init_cpu(0);
    crate::kprintln!("[cpu] syscall/sysret enabled");
}

/// Program the syscall MSRs on CPU `cpu` (each CPU has its own MSRs and
/// per-CPU block).
pub fn init_cpu(cpu: usize) {
    // SAFETY: architectural MSRs; selectors match the GDT layout
    // (sysret: CS = base+16, SS = base+8, both with RPL 3).
    unsafe {
        regs::wrmsr(regs::EFER, regs::rdmsr(regs::EFER) | 1); // SCE
        let sysret_base = (USER_DATA as u64 & !3) - 8;
        regs::wrmsr(
            regs::STAR,
            ((sysret_base | 3) << 48) | ((KERNEL_CODE as u64) << 32),
        );
        regs::wrmsr(
            regs::LSTAR,
            syscall_entry as unsafe extern "C" fn() as usize as u64,
        );
        regs::wrmsr(regs::FMASK, 0x700); // clear TF, IF, DF on entry
        regs::wrmsr(regs::KERNEL_GS_BASE, PERCPU[cpu].0.get() as u64);
    }
}

/// Kernel stack used for the next syscall or ring-3 interrupt.
pub fn set_kernel_stack(top: u64) {
    // SAFETY: called with interrupts off during this CPU's context switch.
    unsafe { (*PERCPU[crate::smp::cpu_index()].0.get()).kernel_rsp = top };
    super::gdt::set_kernel_stack(top);
}
