// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Interrupt Descriptor Table and CPU exception handlers.

use super::gdt::{DOUBLE_FAULT_IST, DescriptorPointer, KERNEL_CODE, NMI_IST, USER_CODE, USER_DATA};
use super::syscall::{USER_FLAGS, UserRegs};
use crate::kprintln;
use crate::process::{SI_KERNEL, sig};
use crate::syscall::linux_proc::Trap;
use core::arch::{asm, global_asm};
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Frame pushed by the CPU on interrupt entry.
#[repr(C)]
#[derive(Debug)]
pub struct InterruptStackFrame {
    pub rip: u64,
    pub cs: u64,
    pub rflags: u64,
    pub rsp: u64,
    pub ss: u64,
}

#[derive(Clone, Copy)]
#[repr(C)]
struct Entry {
    offset_low: u16,
    selector: u16,
    ist: u8,
    attrs: u8,
    offset_mid: u16,
    offset_high: u32,
    _reserved: u32,
}

impl Entry {
    const MISSING: Self = Self {
        offset_low: 0,
        selector: 0,
        ist: 0,
        attrs: 0,
        offset_mid: 0,
        offset_high: 0,
        _reserved: 0,
    };

    fn new(handler: u64, ist: u8) -> Self {
        Self {
            offset_low: handler as u16,
            selector: KERNEL_CODE,
            ist,
            attrs: 0x8E, // present, ring 0, 64-bit interrupt gate
            offset_mid: (handler >> 16) as u16,
            offset_high: (handler >> 32) as u32,
            _reserved: 0,
        }
    }
}

struct Idt(UnsafeCell<[Entry; 256]>);
// SAFETY: written only in `init` on the boot CPU before interrupts are enabled.
unsafe impl Sync for Idt {}
static IDT: Idt = Idt(UnsafeCell::new([Entry::MISSING; 256]));

/// Count of NMIs handled (observable by tests).
pub static NMIS: AtomicU64 = AtomicU64::new(0);
/// Count of breakpoint exceptions handled (observable by tests).
pub static BREAKPOINTS: AtomicU64 = AtomicU64::new(0);
/// When set, the next page fault ends the test run successfully.
#[cfg_attr(not(feature = "ktest"), allow(dead_code))]
pub static EXPECT_PAGE_FAULT: AtomicBool = AtomicBool::new(false);

type Handler = extern "x86-interrupt" fn(InterruptStackFrame);
type HandlerErrDiverge = extern "x86-interrupt" fn(InterruptStackFrame, u64) -> !;

pub fn init() {
    // SAFETY: single-threaded init with interrupts disabled; handler
    // addresses are valid kernel functions with the matching ABI.
    unsafe {
        let idt = &mut *IDT.0.get();
        let set = |i: usize, h: u64, ist: u8, idt: &mut [Entry; 256]| idt[i] = Entry::new(h, ist);
        // Faults user code can cause go through `trap_entry` with every
        // register saved, so they can become signals.
        let stub = |f: unsafe extern "C" fn()| f as usize as u64;
        set(0, stub(trap_de), 0, idt);
        set(2, nmi as Handler as usize as u64, NMI_IST, idt);
        set(3, breakpoint as Handler as usize as u64, 0, idt);
        set(6, stub(trap_ud), 0, idt);
        set(13, stub(trap_gp), 0, idt);
        set(14, stub(trap_pf), 0, idt);
        set(16, stub(trap_mf), 0, idt);
        set(17, stub(trap_ac), 0, idt);
        set(19, stub(trap_xm), 0, idt);
        set(
            8,
            double_fault as HandlerErrDiverge as usize as u64,
            DOUBLE_FAULT_IST,
            idt,
        );
        set(
            super::apic::VECTOR_TIMER as usize,
            timer as Handler as usize as u64,
            0,
            idt,
        );
        set(
            super::apic::VECTOR_RESCHED as usize,
            resched as Handler as usize as u64,
            0,
            idt,
        );
        set(
            super::apic::VECTOR_KEYBOARD as usize,
            keyboard as Handler as usize as u64,
            0,
            idt,
        );
        set(
            super::apic::VECTOR_MOUSE as usize,
            mouse as Handler as usize as u64,
            0,
            idt,
        );
        set(
            super::apic::VECTOR_NET as usize,
            net_irq as Handler as usize as u64,
            0,
            idt,
        );
        set(
            super::apic::VECTOR_DISK as usize,
            disk_irq as Handler as usize as u64,
            0,
            idt,
        );
        set(
            super::apic::VECTOR_SERIAL as usize,
            serial_irq as Handler as usize as u64,
            0,
            idt,
        );
        set(
            super::apic::VECTOR_SCI as usize,
            sci_irq as Handler as usize as u64,
            0,
            idt,
        );
        set(
            super::apic::VECTOR_SPURIOUS as usize,
            spurious as Handler as usize as u64,
            0,
            idt,
        );
    }
    load();
}

/// Load the (shared) IDT on the calling CPU.
pub fn load() {
    let ptr = DescriptorPointer {
        limit: (core::mem::size_of::<[Entry; 256]>() - 1) as u16,
        base: IDT.0.get() as u64,
    };
    // SAFETY: the IDT is a static that lives forever; entries were set up
    // by `init` on the boot CPU before any AP starts.
    unsafe { asm!("lidt [{}]", in(reg) &ptr, options(readonly, nostack, preserves_flags)) };
}

/// Registers saved by the exception entry stubs (`trap_common`), lowest
/// address first: the general registers in `UserRegs` order, the vector,
/// the error code (0 when the CPU pushes none), then the CPU's own frame.
#[repr(C)]
#[derive(Debug)]
pub struct TrapFrame {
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
    pub vector: u64,
    pub err: u64,
    pub rip: u64,
    pub cs: u64,
    pub rflags: u64,
    pub rsp: u64,
    pub ss: u64,
}

impl TrapFrame {
    fn is_user(&self) -> bool {
        self.cs & 3 == 3
    }

    fn user_regs(&self) -> UserRegs {
        UserRegs {
            rax: self.rax,
            rbx: self.rbx,
            rcx: self.rcx,
            rdx: self.rdx,
            rsi: self.rsi,
            rdi: self.rdi,
            rbp: self.rbp,
            r8: self.r8,
            r9: self.r9,
            r10: self.r10,
            r11: self.r11,
            r12: self.r12,
            r13: self.r13,
            r14: self.r14,
            r15: self.r15,
            rip: self.rip,
            rsp: self.rsp,
            rflags: self.rflags,
        }
    }

    /// Return to user mode with `r` (always ring 3, interrupts on).
    fn set_user_regs(&mut self, r: &UserRegs) {
        self.rax = r.rax;
        self.rbx = r.rbx;
        self.rcx = r.rcx;
        self.rdx = r.rdx;
        self.rsi = r.rsi;
        self.rdi = r.rdi;
        self.rbp = r.rbp;
        self.r8 = r.r8;
        self.r9 = r.r9;
        self.r10 = r.r10;
        self.r11 = r.r11;
        self.r12 = r.r12;
        self.r13 = r.r13;
        self.r14 = r.r14;
        self.r15 = r.r15;
        self.rip = r.rip;
        self.rsp = r.rsp;
        self.rflags = (r.rflags & USER_FLAGS) | 0x202;
        self.cs = USER_CODE as u64;
        self.ss = USER_DATA as u64;
    }
}

unsafe extern "C" {
    fn trap_de();
    fn trap_ud();
    fn trap_gp();
    fn trap_pf();
    fn trap_mf();
    fn trap_ac();
    fn trap_xm();
}

// Entry stubs: make every exception look the same (vector and error code
// on the stack), save all general registers, call `trap_entry` with a
// pointer to the `TrapFrame`, then restore them (as changed, e.g. to run
// a signal handler) and return with `iretq`. The CPU aligns RSP to 16
// before pushing its 5-word frame; with 2 + 15 more words, RSP is
// 16-aligned at the `call`. In the kernel GS already holds the user's
// value (`syscall_entry` swaps it back), so no `swapgs` is needed.
global_asm!(
    "trap_de:",
    "    push 0",
    "    push 0",
    "    jmp trap_common",
    "trap_ud:",
    "    push 0",
    "    push 6",
    "    jmp trap_common",
    "trap_gp:",
    "    push 13",
    "    jmp trap_common",
    "trap_pf:",
    "    push 14",
    "    jmp trap_common",
    "trap_mf:",
    "    push 0",
    "    push 16",
    "    jmp trap_common",
    "trap_ac:",
    "    push 17",
    "    jmp trap_common",
    "trap_xm:",
    "    push 0",
    "    push 19",
    "    jmp trap_common",
    "trap_common:",
    "    push r15",
    "    push r14",
    "    push r13",
    "    push r12",
    "    push r11",
    "    push r10",
    "    push r9",
    "    push r8",
    "    push rbp",
    "    push rdi",
    "    push rsi",
    "    push rdx",
    "    push rcx",
    "    push rbx",
    "    push rax",
    "    mov rdi, rsp",
    "    cld",
    "    call {entry}",
    "    pop rax",
    "    pop rbx",
    "    pop rcx",
    "    pop rdx",
    "    pop rsi",
    "    pop rdi",
    "    pop rbp",
    "    pop r8",
    "    pop r9",
    "    pop r10",
    "    pop r11",
    "    pop r12",
    "    pop r13",
    "    pop r14",
    "    pop r15",
    "    add rsp, 16",
    "    iretq",
    entry = sym trap_entry,
);

/// `si_code` values for faults (Linux `asm-generic/siginfo.h`).
const SEGV_MAPERR: i32 = 1;
const SEGV_ACCERR: i32 = 2;
const ILL_ILLOPN: i32 = 2;
const FPE_INTDIV: i32 = 1;
const FPE_FLTDIV: i32 = 3;
const FPE_FLTOVF: i32 = 4;
const FPE_FLTUND: i32 = 5;
const FPE_FLTRES: i32 = 6;
const FPE_FLTINV: i32 = 7;
const BUS_ADRALN: i32 = 1;

extern "C" fn trap_entry(f: &mut TrapFrame) {
    if crate::efi::caught(f) {
        return;
    }
    match f.vector {
        0 => fault(f, "#DE divide error", sig::SIGFPE, FPE_INTDIV, f.rip, 0),
        6 => fault(f, "#UD invalid opcode", sig::SIGILL, ILL_ILLOPN, f.rip, 0),
        13 => fault(f, "#GP general protection", sig::SIGSEGV, SI_KERNEL, 0, 0),
        14 => page_fault(f),
        16 => fault(
            f,
            "#MF x87 floating point",
            sig::SIGFPE,
            FPE_FLTINV,
            f.rip,
            0,
        ),
        17 => fault(f, "#AC alignment check", sig::SIGBUS, BUS_ADRALN, 0, 0),
        19 => fault(
            f,
            "#XM SIMD floating point",
            sig::SIGFPE,
            simd_code(),
            f.rip,
            0,
        ),
        _ => fatal(f, "unexpected exception"),
    }
}

/// `si_code` for a SIMD floating-point exception, from MXCSR's flags that
/// are not masked (as Linux `fpu__exception_code`).
fn simd_code() -> i32 {
    let mut mx: u32 = 0;
    // SAFETY: stores MXCSR into a local.
    unsafe { asm!("stmxcsr [{}]", in(reg) &mut mx, options(nostack)) };
    let raised = mx & !(mx >> 7) & 0x3f;
    if raised & 1 != 0 {
        FPE_FLTINV
    } else if raised & 4 != 0 {
        FPE_FLTDIV
    } else if raised & 8 != 0 {
        FPE_FLTOVF
    } else if raised & 0x10 != 0 {
        FPE_FLTUND
    } else if raised & 0x20 != 0 {
        FPE_FLTRES
    } else {
        FPE_FLTINV
    }
}

/// A fault in user code becomes signal `n` for the faulting thread when
/// a Linux program handles it; otherwise the process ends. In the kernel
/// it is fatal.
fn fault(f: &mut TrapFrame, name: &'static str, n: u64, code: i32, addr: u64, cr2: u64) {
    if f.is_user() {
        crate::process::note_fault(name, f.rip, addr);
        if user_signal(f, n, code, addr, cr2) {
            return;
        }
        crate::process::kill_current(f.vector as u8, name, f.rip);
    }
    fatal(f, name)
}

/// Run the thread's handler for signal `n`; false if it has none.
fn user_signal(f: &mut TrapFrame, n: u64, code: i32, addr: u64, cr2: u64) -> bool {
    let mut r = f.user_regs();
    let trap = Trap {
        err: f.err,
        trapno: f.vector,
        cr2,
    };
    if crate::syscall::linux_proc::fault_signal(&mut r, n, code, addr, trap) {
        f.set_user_regs(&r);
        true
    } else {
        false
    }
}

fn fatal(f: &TrapFrame, name: &str) -> ! {
    kprintln!("[exception] {}", name);
    kprintln!("  error code: {:#x}", f.err);
    kprintln!("  {:#x?}", f);
    // Where it was goes on the screen with the panic (`lockup`): a computer
    // without a serial port has nothing else to say it with.
    let mut from = [0; 10];
    let n = crate::lockup::callers(f.rsp, &mut from);
    panic!(
        "unrecoverable CPU exception: {name}\n  at {:x}, address {:x}, error {:x}, from {:x?}",
        f.rip,
        crate::arch::regs::read_cr2(),
        f.err,
        crate::lockup::Short(&from[..n])
    );
}

/// Non-maskable interrupt. Runs on its own IST stack. Nothing here may
/// take a lock: the NMI can interrupt code that holds one.
extern "x86-interrupt" fn nmi(f: InterruptStackFrame) {
    NMIS.fetch_add(1, Ordering::SeqCst);
    crate::lockup::on_nmi(&f);
}

extern "x86-interrupt" fn breakpoint(f: InterruptStackFrame) {
    BREAKPOINTS.fetch_add(1, Ordering::SeqCst);
    kprintln!("[exception] #BP breakpoint at {:#x}", f.rip);
}

extern "x86-interrupt" fn double_fault(f: InterruptStackFrame, e: u64) -> ! {
    kprintln!("[exception] #DF double fault");
    kprintln!("  error code: {:#x}", e);
    kprintln!("  {:#x?}", f);
    panic!(
        "unrecoverable CPU exception: #DF double fault\n  at {:x}, stack {:x}, address {:x}",
        f.rip,
        f.rsp,
        crate::arch::regs::read_cr2()
    );
}

fn page_fault(f: &mut TrapFrame) {
    let cr2 = crate::arch::regs::read_cr2();
    let e = f.err;
    // A user write to a copy-on-write page: give the process its own copy
    // and retry the instruction.
    if e & 7 == 7 && crate::process::handle_cow_fault(cr2) {
        return;
    }
    // A user access to memory promised but not given yet: give it, retry.
    if e & 5 == 4 && crate::process::handle_lazy_fault(cr2, e & 2 != 0, e & 0x10 != 0) {
        return;
    }
    // A user access just below its stack: grow the stack and retry.
    if e & 5 == 4 && crate::process::handle_stack_fault(cr2) {
        return;
    }
    // A stale translation: the page allows this access now; retry.
    if e & 0xc == 4 && crate::process::handle_stale_fault(cr2, e & 2 != 0, e & 0x10 != 0) {
        return;
    }
    // A Linux program with a SIGSEGV handler gets the fault (it may fix
    // things up and continue, as JavaScript engines and Rust's stack
    // overflow check do).
    let code = if e & 1 != 0 { SEGV_ACCERR } else { SEGV_MAPERR };
    // A write near address 0 is how Firefox crashes on purpose (MOZ_CRASH,
    // e.g. after "out of memory"): show what failed before it.
    if f.is_user()
        && cr2 < 0x1000
        && let Some(p) = crate::sched::current_process()
        && p.is_linux()
    {
        crate::process::report_failures(&p, "crashed at address 0");
    }
    if f.is_user() {
        crate::process::note_fault("#PF page fault", f.rip, cr2);
    }
    if f.is_user() && user_signal(f, sig::SIGSEGV, code, cr2, cr2) {
        return;
    }
    kprintln!(
        "[exception] #PF at {:#x} (err {:#x}: {} {} {})",
        cr2,
        e,
        if e & 1 != 0 {
            "protection"
        } else {
            "not-present"
        },
        if e & 0x10 != 0 {
            "exec"
        } else if e & 2 != 0 {
            "write"
        } else {
            "read"
        },
        if e & 4 != 0 { "user" } else { "kernel" },
    );
    #[cfg(feature = "ktest")]
    if EXPECT_PAGE_FAULT.load(Ordering::SeqCst) {
        crate::ktest::page_fault_observed(cr2);
    }
    if f.is_user() {
        crate::process::kill_current(14, "#PF page fault", f.rip);
    }
    fatal(f, "#PF page fault")
}

extern "x86-interrupt" fn timer(f: InterruptStackFrame) {
    // Every CPU has a timer. It is set for the next tick before anything
    // else: a killed process does not come back from below.
    let cpu = crate::smp::cpu_index();
    let tick = super::apic::timer_fired(cpu);
    if cpu == 0 && tick {
        crate::time::tick();
    }
    super::apic::eoi();
    crate::lockup::beat(cpu);
    // A killed process running user code exits here, even in a busy loop.
    if f.cs & 3 == 3 {
        crate::process::exit_if_killed();
    }
    crate::sched::on_timer(tick);
    if f.cs & 3 == 3 {
        crate::process::exit_if_killed();
    }
}

/// Another CPU made a thread ready while this one was idle.
extern "x86-interrupt" fn resched(f: InterruptStackFrame) {
    super::apic::eoi();
    crate::sched::schedule();
    if f.cs & 3 == 3 {
        crate::process::exit_if_killed();
    }
}

extern "x86-interrupt" fn keyboard(_f: InterruptStackFrame) {
    crate::drivers::keyboard::on_interrupt();
    super::apic::eoi();
}

extern "x86-interrupt" fn mouse(_f: InterruptStackFrame) {
    crate::drivers::mouse::on_interrupt();
    super::apic::eoi();
}

extern "x86-interrupt" fn net_irq(_f: InterruptStackFrame) {
    crate::net::on_interrupt();
    super::apic::eoi();
    // Run the woken netd now instead of at the next timer tick (otherwise
    // an idle CPU just halts again and adds up to 10 ms of latency).
    crate::sched::schedule();
}

extern "x86-interrupt" fn disk_irq(_f: InterruptStackFrame) {
    crate::drivers::block::on_interrupt();
    super::apic::eoi();
    // Run the thread that waits for the disk now, not at the next tick.
    crate::sched::schedule();
}

extern "x86-interrupt" fn serial_irq(_f: InterruptStackFrame) {
    crate::serial::on_interrupt();
    super::apic::eoi();
}

extern "x86-interrupt" fn sci_irq(_f: InterruptStackFrame) {
    crate::acpi::on_sci();
    super::apic::eoi();
}

/// Spurious LAPIC interrupts must not be acknowledged with EOI.
extern "x86-interrupt" fn spurious(_f: InterruptStackFrame) {}
