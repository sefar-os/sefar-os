// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Linux process calls: `fork`/`vfork`/`clone`, `execve`, `wait4`,
//! signals (`kill`, `rt_sigaction`, delivery and `rt_sigreturn`), `futex`,
//! process groups and the working directory.
//!
//! Signals sent with `kill`/`tgkill` are delivered when a Linux thread
//! returns from a system call (blocking calls are interrupted with `EINTR`
//! when one is pending). Faults in user code (SIGSEGV, SIGILL, SIGFPE,
//! SIGBUS) go to the faulting thread at once. Masks, thread-directed
//! signals and alternate stacks are per thread. The frame is Linux's
//! `rt_sigframe` with a `ucontext_t` (see "signal frames" below).

use super::user::{check_range, copy_from_user, copy_to_user, put_u64s};
use crate::arch::gdt::{USER_CODE, USER_DATA};
use crate::arch::syscall::{SyscallFrame, USER_FLAGS, UserRegs};
use crate::errno::{Errno, KResult};
use crate::process::{self, Pid, Process, SigAction, WaitFor, sig};
use crate::sched::{self, ThreadId};
use crate::sync::SpinLock;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::Ordering;

pub const CLONE_VM: u64 = 0x100;
pub const CLONE_THREAD: u64 = 0x10000;
pub const CLONE_SETTLS: u64 = 0x80000;
pub const CLONE_PARENT_SETTID: u64 = 0x100000;
pub const CLONE_CHILD_CLEARTID: u64 = 0x200000;
pub const CLONE_CHILD_SETTID: u64 = 0x1000000;

const SA_NODEFER: u64 = 0x4000_0000;
const SA_RESETHAND: u64 = 0x8000_0000;
const SA_RESTORER: u64 = 0x0400_0000;

/// A Linux `sigset_t` has signal `n` in bit `n - 1`; the kernel keeps
/// signal `n` in bit `n`.
pub fn from_user_set(set: u64) -> u64 {
    set << 1
}
pub fn to_user_set(mask: u64) -> u64 {
    mask >> 1
}

/// Signals that can never be caught, blocked or ignored.
const UNBLOCKABLE: u64 = (1 << sig::SIGKILL) | (1 << sig::SIGSTOP);

/// `clone(flags, stack, parent_tid, child_tid, tls)`; `fork` and `vfork`
/// come here too. A new process gets a copy-on-write copy of memory (also
/// for `CLONE_VM` without `CLONE_THREAD`, as musl's `posix_spawn` and
/// `vfork` use it: the child only runs until it calls `execve`).
pub fn clone(
    p: &Arc<Process>,
    f: &SyscallFrame,
    flags: u64,
    stack: u64,
    ptid: u64,
    ctid: u64,
    tls: u64,
) -> KResult<u64> {
    let mut regs = UserRegs::from_syscall(f);
    regs.rax = 0;
    if stack != 0 {
        regs.rsp = stack;
    }
    let fs = if flags & CLONE_SETTLS != 0 {
        tls
    } else {
        sched::fs_base()
    };
    if flags & CLONE_THREAD != 0 {
        if flags & CLONE_VM == 0 {
            return Err(Errno::Inval);
        }
        let settid = [
            if flags & CLONE_PARENT_SETTID != 0 {
                ptid
            } else {
                0
            },
            if flags & CLONE_CHILD_SETTID != 0 {
                ctid
            } else {
                0
            },
        ];
        // The new thread starts with this thread's mask and no alternate
        // stack (Linux clears it for CLONE_VM).
        let thread_sig = {
            let mut s = p.signals.lock();
            process::ThreadSignals::inherit(s.thread(sched::current()), false)
        };
        let tid = p.spawn_thread_regs(regs, fs, settid, thread_sig)?;
        if flags & CLONE_PARENT_SETTID != 0 {
            copy_to_user(ptid, &(tid as u32).to_le_bytes())?;
        }
        if flags & CLONE_CHILD_SETTID != 0 {
            copy_to_user(ctid, &(tid as u32).to_le_bytes())?;
        }
        if flags & CLONE_CHILD_CLEARTID != 0 {
            p.clear_tid.lock().insert(tid, ctid);
        }
        return Ok(tid);
    }
    p.sandbox.lock().require(process::cap::SPAWN)?;
    let child = process::fork(p, regs, fs)?;
    if flags & CLONE_PARENT_SETTID != 0 {
        copy_to_user(ptid, &(child.pid as u32).to_le_bytes())?;
    }
    Ok(child.pid)
}

/// A NULL-terminated array of string pointers (argv, envp).
fn string_array(addr: u64) -> KResult<Vec<String>> {
    let mut out = Vec::new();
    if addr == 0 {
        return Ok(out);
    }
    let mut total = 0;
    for i in 0..4096u64 {
        let w = copy_from_user(addr + i * 8, 8)?;
        let ptr = u64::from_le_bytes(w.try_into().unwrap());
        if ptr == 0 {
            return Ok(out);
        }
        let s = super::posix::cstring(ptr)?;
        total += s.len() + 1;
        if total > 128 * 1024 {
            return Err(Errno::TooBig);
        }
        out.push(s);
    }
    Err(Errno::TooBig)
}

/// `execve(path, argv, envp)`: on success the calling thread continues in
/// the new program (the frame is rewritten); on error the old program
/// continues with the error.
pub fn execve(
    p: &Arc<Process>,
    f: &mut SyscallFrame,
    path: String,
    argv: u64,
    envp: u64,
) -> KResult<u64> {
    let args = string_array(argv)?;
    let env = string_array(envp)?;
    p.sandbox.lock().check_read(&path)?;
    crate::fs::perm::check(super::uid(p), &path, crate::fs::perm::R)?;
    if let Ok((crate::fs::Kind::Dir, _)) = crate::fs::stat(&path) {
        return Err(Errno::Acces);
    }
    let argv: Vec<&str> = args.iter().map(String::as_str).collect();
    let envv: Vec<&str> = env.iter().map(String::as_str).collect();
    let (entry, rsp) = process::exec(p, &path, &argv, &envv)?;
    crate::audit::record(p, &alloc::format!("execve {}", path));
    // Start the new program with clean registers.
    *f = SyscallFrame {
        rax: 0,
        rdi: 0,
        rsi: 0,
        rdx: 0,
        r10: 0,
        r8: 0,
        r9: 0,
        r15: 0,
        r14: 0,
        r13: 0,
        r12: 0,
        rbx: 0,
        rbp: 0,
        rflags: 0x202,
        rip: entry,
        rsp,
    };
    // A fresh program starts with the initial FPU/SSE/AVX state.
    crate::arch::fpu::reset();
    Ok(0)
}

/// `wait4(pid, status, options, rusage)`.
pub fn wait4(p: &Process, pid: i64, status: u64, options: u64, rusage: u64) -> KResult<u64> {
    const WNOHANG: u64 = 1;
    let which = match pid {
        -1 => WaitFor::Any,
        0 => WaitFor::Group(p.pgid.load(Ordering::SeqCst)),
        n if n < -1 => WaitFor::Group((-n) as Pid),
        n => WaitFor::Pid(n as Pid),
    };
    match process::wait_child(p, which, options & WNOHANG != 0)? {
        None => Ok(0),
        Some((child, code)) => {
            if status != 0 {
                copy_to_user(status, &process::linux_status(code).to_le_bytes())?;
            }
            if rusage != 0 {
                copy_to_user(rusage, &[0u8; 144])?;
            }
            Ok(child)
        }
    }
}

/// `waitid(idtype, id, infop, options, rusage)`: as `wait4`, reporting
/// in a `siginfo`; `WNOWAIT` leaves the child waitable. Only exits are
/// reported (no process here stops or continues).
pub fn waitid(
    p: &Process,
    idtype: u64,
    id: u64,
    info: u64,
    options: u64,
    rusage: u64,
) -> KResult<u64> {
    const WNOHANG: u64 = 1;
    const WSTOPPED: u64 = 2;
    const WEXITED: u64 = 4;
    const WCONTINUED: u64 = 8;
    const WNOWAIT: u64 = 0x0100_0000;
    const KNOWN: u64 = WNOHANG | WSTOPPED | WEXITED | WCONTINUED | WNOWAIT | 0xe000_0000;
    if options & !KNOWN != 0 || options & (WSTOPPED | WEXITED | WCONTINUED) == 0 {
        return Err(Errno::Inval);
    }
    let which = match idtype {
        0 => WaitFor::Any,
        1 if id > 0 => WaitFor::Pid(id as Pid),
        2 => WaitFor::Group(if id == 0 {
            p.pgid.load(Ordering::SeqCst)
        } else {
            id as Pid
        }),
        _ => return Err(Errno::Inval), // P_PIDFD: no pidfds here
    };
    if options & WEXITED == 0 {
        // Only stops or continues asked for: none ever happen.
        if options & WNOHANG == 0 {
            return Err(Errno::Child);
        }
        return copy_to_user(info, &[0u8; 128]).map(|_| 0);
    }
    let found = process::wait_child_opt(p, which, options & WNOHANG != 0, options & WNOWAIT == 0)?;
    let mut si = [0u8; 128];
    if let Some((child, code)) = found {
        const SIGCHLD: u32 = 17;
        let ws = process::linux_status(code);
        let (cld, status) = if ws & 0x7f == 0 {
            (1u32, (ws >> 8) & 0xff) // CLD_EXITED
        } else {
            (2u32, ws & 0x7f) // CLD_KILLED
        };
        si[0..4].copy_from_slice(&SIGCHLD.to_le_bytes());
        si[8..12].copy_from_slice(&cld.to_le_bytes());
        si[16..20].copy_from_slice(&(child as u32).to_le_bytes());
        si[20..24].copy_from_slice(&super::uid(p).to_le_bytes());
        si[24..28].copy_from_slice(&status.to_le_bytes());
    }
    if info != 0 {
        copy_to_user(info, &si)?;
    }
    if rusage != 0 {
        copy_to_user(rusage, &[0u8; 144])?;
    }
    Ok(0)
}

/// May `from` signal `to`? Root may signal anyone but kernel-started
/// processes; others their own processes, descendants or group.
pub(crate) fn may_signal(from: &Process, to: &Process) -> bool {
    if from.pid == to.pid {
        return true;
    }
    if to.ppid.load(Ordering::SeqCst) == 0 && to.pgid.load(Ordering::SeqCst) == to.pid {
        return false; // started by the kernel (init and its services)
    }
    let (u1, u2) = (from.sandbox.lock().uid, to.sandbox.lock().uid);
    u1 == 0 || u1 == u2 || process::is_descendant(to.pid, from.pid)
}

/// `kill(pid, sig)`: a process, a group (`pid <= 0`), or every
/// descendant (`-1`).
pub fn kill(p: &Process, pid: i64, n: u64) -> KResult<u64> {
    if n > 64 {
        return Err(Errno::Inval);
    }
    let targets: Vec<Arc<Process>> = match pid {
        n if n > 0 => alloc::vec![process::get(n as Pid).ok_or(Errno::Srch)?],
        0 => process::group(p.pgid.load(Ordering::SeqCst)),
        -1 => process::all()
            .into_iter()
            .filter(|t| process::is_descendant(t.pid, p.pid))
            .collect(),
        n => process::group((-n) as Pid),
    };
    if targets.is_empty() {
        return Err(Errno::Srch);
    }
    let mut sent = 0;
    for t in &targets {
        if may_signal(p, t) {
            if n != 0 {
                let src = process::SigSource {
                    code: process::SI_USER,
                    pid: p.pid as u32,
                    uid: super::uid(p),
                };
                process::send_signal_from(t, n, src);
            }
            sent += 1;
        }
    }
    if sent == 0 { Err(Errno::Perm) } else { Ok(0) }
}

/// `rt_sigaction(sig, act, oldact, sigsetsize)`. Linux layout: handler,
/// flags, restorer, mask (8 bytes each).
pub fn sigaction(p: &Process, n: u64, act: u64, old: u64) -> KResult<u64> {
    if n == 0 || n > 64 {
        return Err(Errno::Inval);
    }
    let new = if act != 0 {
        let b = copy_from_user(act, 32)?;
        let w = |i: usize| u64::from_le_bytes(b[i * 8..i * 8 + 8].try_into().unwrap());
        Some(SigAction {
            handler: w(0),
            flags: w(1),
            restorer: w(2),
            mask: from_user_set(w(3)),
        })
    } else {
        None
    };
    if new.is_some() && UNBLOCKABLE & (1 << n) != 0 {
        return Err(Errno::Inval);
    }
    let prev = {
        let mut s = p.signals.lock();
        let prev = s.actions[n as usize];
        if let Some(a) = new {
            s.actions[n as usize] = a;
            // A signal now ignored is dropped if it was pending.
            if s.ignores(n) {
                s.pending &= !(1 << n);
                for t in s.threads.values_mut() {
                    t.pending &= !(1 << n);
                }
            }
        }
        prev
    };
    if old != 0 {
        put_u64s(
            old,
            &[
                prev.handler,
                prev.flags,
                prev.restorer,
                to_user_set(prev.mask),
            ],
        )?;
    }
    Ok(0)
}

/// `rt_sigprocmask(how, set, oldset)`.
pub fn sigprocmask(p: &Process, how: u64, set: u64, old: u64) -> KResult<u64> {
    let new = if set != 0 {
        Some(from_user_set(u64::from_le_bytes(
            copy_from_user(set, 8)?.try_into().unwrap(),
        )))
    } else {
        None
    };
    let prev = {
        let mut s = p.signals.lock();
        let t = s.thread(sched::current());
        let prev = t.mask;
        if let Some(m) = new {
            t.mask = match how {
                0 => t.mask | m,  // SIG_BLOCK
                1 => t.mask & !m, // SIG_UNBLOCK
                2 => m,           // SIG_SETMASK
                _ => return Err(Errno::Inval),
            } & !UNBLOCKABLE;
        }
        prev
    };
    if old != 0 {
        copy_to_user(old, &to_user_set(prev).to_le_bytes())?;
    }
    Ok(0)
}

// ---- signal frames (Linux `arch/x86/kernel/signal.c`, `signal_64.c`) ----
//
// The frame a handler runs on is Linux's `struct rt_sigframe`, so that C
// libraries and programs (Firefox's JavaScript engine, Rust's stack
// overflow handler) can read and change the interrupted registers through
// `ucontext_t`:
//
//   frame + 0    return address (`sa_restorer`, which calls rt_sigreturn)
//   frame + 8    struct ucontext (304 bytes): flags, link, stack_t,
//                struct sigcontext (the registers), sigset_t
//   frame + 312  siginfo_t (128 bytes)
//   above        the FXSAVE area (`uc_mcontext.fpstate` points to it)
//
// Offsets checked against Linux's uapi headers (asm/sigcontext.h,
// asm/ucontext.h, asm-generic/ucontext.h).

const SIGINFO_SIZE: usize = 128;
const UC_SIZE: usize = 304;
const FRAME_SIZE: usize = 8 + UC_SIZE + SIGINFO_SIZE;
const UC_MCONTEXT: usize = 40;
const UC_SIGMASK: usize = 296;
const FPU_SIZE: usize = 512;
const SA_ONSTACK: u64 = 0x0800_0000;
const SS_ONSTACK: u32 = 1;
const SS_DISABLE: u32 = 2;
const SS_AUTODISARM: u32 = 1 << 31;
const MINSIGSTKSZ: u64 = 2048;
const UC_SIGCONTEXT_SS: u64 = 2;
const UC_STRICT_RESTORE_SS: u64 = 4;
/// RFLAGS cleared for the handler: TF, DF, RF (as Linux).
const HANDLER_CLEARS: u64 = 0x100 | 0x400 | 0x1_0000;

use crate::arch::fpu::{self, Area as FpuArea};
/// `struct _fpx_sw_bytes` magics: an XSAVE frame (Linux `sigcontext.h`).
const FP_XSTATE_MAGIC1: u32 = 0x4650_5853;
const FP_XSTATE_MAGIC2: u32 = 0x4650_5845;

/// Bytes of the FPU part of a signal frame: the plain `fxsave` area, or
/// the XSAVE area followed by `FP_XSTATE_MAGIC2` (as Linux).
fn fpu_frame_size() -> usize {
    if fpu::xsave() {
        fpu::size() + 4
    } else {
        FPU_SIZE
    }
}

/// Registers in `struct sigcontext` order (r8 .. rip, eflags).
fn sigcontext_regs(r: &UserRegs) -> [u64; 18] {
    [
        r.r8, r.r9, r.r10, r.r11, r.r12, r.r13, r.r14, r.r15, r.rdi, r.rsi, r.rbp, r.rbx, r.rdx,
        r.rax, r.rcx, r.rsp, r.rip, r.rflags,
    ]
}

/// A `siginfo_t`: number, code, then the sender (`si_pid`, `si_uid`) or
/// the faulting address (`si_addr`), both at offset 16.
fn siginfo(n: u64, code: i32, pid: u32, uid: u32, addr: Option<u64>) -> [u8; SIGINFO_SIZE] {
    let mut b = [0u8; SIGINFO_SIZE];
    b[0..4].copy_from_slice(&(n as u32).to_le_bytes());
    b[8..12].copy_from_slice(&code.to_le_bytes());
    match addr {
        Some(a) => b[16..24].copy_from_slice(&a.to_le_bytes()),
        None => {
            b[16..20].copy_from_slice(&pid.to_le_bytes());
            b[20..24].copy_from_slice(&uid.to_le_bytes());
        }
    }
    b
}

/// What the CPU reported for a fault (`err`, `trapno`, `cr2` in the
/// sigcontext); zero for signals that were sent.
#[derive(Clone, Copy, Default)]
pub struct Trap {
    pub err: u64,
    pub trapno: u64,
    pub cr2: u64,
}

/// Push a frame for signal `n` on the calling thread's stack (or its
/// alternate stack) and point `regs` at the handler, as Linux
/// `setup_rt_frame`. `old_mask` is what `rt_sigreturn` restores.
/// False if the frame could not be written (the caller ends the process).
fn setup_frame(
    p: &Process,
    regs: &mut UserRegs,
    n: u64,
    action: &SigAction,
    old_mask: u64,
    info: &[u8; SIGINFO_SIZE],
    trap: Trap,
) -> bool {
    if action.flags & SA_RESTORER == 0 || !process::user_address(action.restorer) {
        return false; // nowhere to return to
    }
    let tid = sched::current();
    let alt = p.signals.lock().thread(tid).alt;
    // Below the interrupted code's red zone, or at the top of the
    // alternate stack when the handler asks for it and we are not on it.
    let on_alt = alt.size != 0 && alt.on(regs.rsp);
    let mut sp = regs.rsp.wrapping_sub(128);
    let switch = action.flags & SA_ONSTACK != 0 && alt.size != 0 && !on_alt;
    if switch {
        sp = alt.sp.wrapping_add(alt.size);
    }
    // The stack pointer is the program's: wrapping arithmetic, and a
    // frame outside user memory fails at `copy_to_user` below.
    let fpu_len = fpu_frame_size();
    let fp = sp.wrapping_sub(fpu_len as u64) & !63;
    let frame = (fp.wrapping_sub(FRAME_SIZE as u64) & !15).wrapping_sub(8); // (rsp + 8) 16-aligned
    if frame >= fp || fp >= crate::memory::vmm::USER_END {
        return false;
    }
    // A frame that overflows the alternate stack is a fault (Linux too).
    if (switch || on_alt) && frame < alt.sp {
        return false;
    }
    let mut fpu = alloc::boxed::Box::new(FpuArea([0; fpu::AREA]));
    // SAFETY: a 64-byte aligned `AREA` buffer; saves this thread's user
    // FPU state (the kernel itself does not use SSE).
    unsafe { fpu::save(fpu.0.as_mut_ptr()) };
    // Bytes 464..512 are for software (`struct _fpx_sw_bytes`): zero for a
    // plain FXSAVE frame; with XSAVE, what follows and its size.
    fpu.0[464..512].fill(0);
    if fpu::xsave() {
        let size = fpu::size();
        fpu.0[464..468].copy_from_slice(&FP_XSTATE_MAGIC1.to_le_bytes());
        fpu.0[468..472].copy_from_slice(&((size + 4) as u32).to_le_bytes());
        fpu.0[472..480].copy_from_slice(&7u64.to_le_bytes());
        fpu.0[480..484].copy_from_slice(&(size as u32).to_le_bytes());
        fpu.0[size..size + 4].copy_from_slice(&FP_XSTATE_MAGIC2.to_le_bytes());
    }

    let mut f = [0u8; FRAME_SIZE];
    let put = |f: &mut [u8; FRAME_SIZE], at: usize, v: u64| {
        f[at..at + 8].copy_from_slice(&v.to_le_bytes())
    };
    put(&mut f, 0, action.restorer);
    let uc = 8;
    // UC_FP_XSTATE: the FPU part is an XSAVE frame (Linux `frame_uc_flags`).
    let fp_xstate = if fpu::xsave() { 1 } else { 0 };
    put(
        &mut f,
        uc,
        fp_xstate | UC_SIGCONTEXT_SS | UC_STRICT_RESTORE_SS,
    );
    // uc_stack: the alternate stack as it was (Linux `__save_altstack`).
    let ss_flags =
        if alt.size == 0 { SS_DISABLE } else { 0 } | if alt.autodisarm { SS_AUTODISARM } else { 0 };
    put(&mut f, uc + 16, alt.sp);
    f[uc + 24..uc + 28].copy_from_slice(&ss_flags.to_le_bytes());
    put(&mut f, uc + 32, alt.size);
    let mc = uc + UC_MCONTEXT;
    for (i, v) in sigcontext_regs(regs).iter().enumerate() {
        put(&mut f, mc + i * 8, *v);
    }
    // cs, gs, fs, ss (16 bits each).
    let segs = [USER_CODE, 0, 0, USER_DATA];
    for (i, v) in segs.iter().enumerate() {
        f[mc + 144 + i * 2..mc + 146 + i * 2].copy_from_slice(&v.to_le_bytes());
    }
    put(&mut f, mc + 152, trap.err);
    put(&mut f, mc + 160, trap.trapno);
    put(&mut f, mc + 168, to_user_set(old_mask));
    put(&mut f, mc + 176, trap.cr2);
    put(&mut f, mc + 184, fp);
    put(&mut f, uc + UC_SIGMASK, to_user_set(old_mask));
    f[uc + UC_SIZE..].copy_from_slice(info);
    if copy_to_user(fp, &fpu.0[..fpu_len]).is_err() || copy_to_user(frame, &f).is_err() {
        return false;
    }
    // Delivered: block what the action asks for while it runs.
    {
        let mut s = p.signals.lock();
        if action.flags & SA_RESETHAND != 0 {
            s.actions[n as usize] = SigAction::default();
        }
        let t = s.thread(tid);
        if action.flags & SA_NODEFER == 0 {
            t.mask |= 1 << n;
        }
        t.mask = (t.mask | action.mask) & !UNBLOCKABLE;
        if alt.autodisarm {
            t.alt = process::AltStack::default();
        }
    }
    regs.rip = action.handler;
    regs.rsp = frame;
    regs.rdi = n;
    regs.rsi = frame + 8 + UC_SIZE as u64;
    regs.rdx = frame + 8;
    regs.rax = 0;
    regs.rflags &= !HANDLER_CLEARS;
    // The handler starts with the default FPU state (Linux
    // `fpu__clear_user_states`); the old one is in the frame.
    fpu::reset();
    true
}

/// Deliver one pending, unblocked signal to the calling Linux thread,
/// rewriting the frame it returns to (on the way out of a system call).
/// Default actions end the process.
pub fn deliver(p: &Process, f: &mut SyscallFrame) {
    let mut r = UserRegs::from_syscall(f);
    if deliver_regs(p, &mut r) {
        f.rip = r.rip;
        f.rsp = r.rsp;
        f.rdi = r.rdi;
        f.rsi = r.rsi;
        f.rdx = r.rdx;
        f.rax = r.rax;
        f.rflags = r.rflags;
    }
}

/// As [`deliver`], for a full register set. True if a handler will run.
pub fn deliver_regs(p: &Process, regs: &mut UserRegs) -> bool {
    let tid = sched::current();
    loop {
        let (n, src, action, old_mask) = {
            let mut s = p.signals.lock();
            let Some((n, src)) = s.dequeue(tid) else {
                // No handler runs: a mask `rt_sigsuspend` set goes back now.
                let t = s.thread(tid);
                if let Some(m) = t.saved_mask.take() {
                    t.mask = m;
                }
                return false;
            };
            let a = s.actions[n as usize];
            let t = s.thread(tid);
            let old = if a.handler > sig::SIG_IGN {
                t.saved_mask.take().unwrap_or(t.mask)
            } else {
                t.mask
            };
            (n, src, a, old)
        };
        match action.handler {
            sig::SIG_IGN => continue,
            sig::SIG_DFL if sig::ignored_by_default(n) => continue,
            sig::SIG_DFL => process::exit_current(-(n as i64)),
            _ => {}
        }
        let info = siginfo(n, src.code, src.pid, src.uid, None);
        if !setup_frame(p, regs, n, &action, old_mask, &info, Trap::default()) {
            process::exit_current(-(sig::SIGSEGV as i64)); // stack unusable
        }
        return true;
    }
}

/// A fault in user code (page fault, invalid opcode, divide error...)
/// becomes signal `n` for the faulting thread, as Linux `force_sig_fault`:
/// delivered at once with `si_code` and `si_addr`. False when no handler
/// can take it (none, blocked or ignored, or no room for the frame): the
/// caller ends the process, as Linux does then.
pub fn fault_signal(regs: &mut UserRegs, n: u64, code: i32, addr: u64, trap: Trap) -> bool {
    let Some(p) = sched::current_process() else {
        return false;
    };
    let tid = sched::current();
    let (action, old_mask) = {
        let mut s = p.signals.lock();
        let a = s.actions[n as usize];
        let t = s.thread(tid);
        if a.handler <= sig::SIG_IGN || t.mask & (1 << n) != 0 {
            return false;
        }
        (a, t.saved_mask.take().unwrap_or(t.mask))
    };
    let info = siginfo(n, code, 0, 0, Some(addr));
    setup_frame(&p, regs, n, &action, old_mask, &info, trap)
}

/// `rt_sigreturn`: the registers, mask, alternate stack and FPU state
/// saved in the frame (possibly changed by the handler). RSP points just
/// past the return address, at the `ucontext`. The caller returns to user
/// mode with all of them (not through `sysret`, which loses RCX and R11).
pub fn sigreturn(p: &Process, f: &SyscallFrame) -> UserRegs {
    let uc = f.rsp;
    let Ok(b) = copy_from_user(uc, UC_SIZE) else {
        process::exit_current(-(sig::SIGSEGV as i64));
    };
    let w = |at: usize| u64::from_le_bytes(b[at..at + 8].try_into().unwrap());
    let mc = UC_MCONTEXT;
    let g = |i: usize| w(mc + i * 8);
    let regs = UserRegs {
        r8: g(0),
        r9: g(1),
        r10: g(2),
        r11: g(3),
        r12: g(4),
        r13: g(5),
        r14: g(6),
        r15: g(7),
        rdi: g(8),
        rsi: g(9),
        rbp: g(10),
        rbx: g(11),
        rdx: g(12),
        rax: g(13),
        rcx: g(14),
        rsp: g(15),
        rip: g(16),
        rflags: (g(17) & USER_FLAGS) | 0x202,
    };
    if !process::user_address(regs.rip) || !process::user_address(regs.rsp) {
        process::exit_current(-(sig::SIGSEGV as i64));
    }
    // FPU state from where `fpstate` points (0: the default state).
    let fpstate = w(mc + 184);
    if fpstate != 0 {
        let Ok(legacy) = copy_from_user(fpstate, FPU_SIZE) else {
            process::exit_current(-(sig::SIGSEGV as i64));
        };
        let mut fpu = alloc::boxed::Box::new(FpuArea([0; fpu::AREA]));
        // This CPU's MXCSR_MASK (bytes 28..32 of an `fxsave`).
        // SAFETY: aligned buffer, overwritten right after.
        unsafe { core::arch::asm!("fxsave64 [{}]", in(reg) fpu.0.as_mut_ptr(), options(nostack)) };
        let mxcsr_mask = u32::from_le_bytes(fpu.0[28..32].try_into().unwrap());
        fpu.0.fill(0);
        fpu.0[..FPU_SIZE].copy_from_slice(&legacy);
        let word = |at: usize| u32::from_le_bytes(legacy[at..at + 4].try_into().unwrap());
        let size = fpu::size();
        if fpu::xsave() {
            // An XSAVE frame (ours, or a program's own of the same shape)
            // brings the AVX state too; a plain one only x87 and SSE.
            let full = word(464) == FP_XSTATE_MAGIC1
                && word(468) as usize == size + 4
                && word(480) as usize == size;
            let mut bv: u64 = 0b011;
            if full {
                let Ok(all) = copy_from_user(fpstate, size + 4) else {
                    process::exit_current(-(sig::SIGSEGV as i64));
                };
                if u32::from_le_bytes(all[size..size + 4].try_into().unwrap()) == FP_XSTATE_MAGIC2 {
                    fpu.0[..size].copy_from_slice(&all[..size]);
                    bv = u64::from_le_bytes(all[512..520].try_into().unwrap());
                }
            }
            fpu.0[512..520].copy_from_slice(&bv.to_le_bytes());
        }
        // MXCSR bits the CPU lacks and a bad XSAVE header would fault in
        // the kernel: `sanitize` keeps only what the CPU allows.
        fpu::sanitize(&mut fpu, mxcsr_mask);
        // SAFETY: aligned area made valid by `sanitize`.
        unsafe { fpu::restore(fpu.0.as_ptr()) };
    } else {
        fpu::reset();
    }
    let mask = from_user_set(w(UC_SIGMASK)) & !UNBLOCKABLE;
    let ss_sp = w(16);
    let ss_flags = u32::from_le_bytes(b[24..28].try_into().unwrap());
    let ss_size = w(32);
    {
        let mut s = p.signals.lock();
        let t = s.thread(sched::current());
        t.mask = mask;
        // The alternate stack as saved (Linux `restore_altstack`); not
        // while still running on it.
        if !t.alt.on(f.rsp) {
            let _ = set_altstack(&mut t.alt, ss_sp, ss_flags, ss_size);
        }
    }
    regs
}

/// Apply a `stack_t` to `alt` (the checks of Linux `do_sigaltstack`).
fn set_altstack(alt: &mut process::AltStack, sp: u64, flags: u32, size: u64) -> KResult<()> {
    let mode = flags & !SS_AUTODISARM;
    if mode != 0 && mode != SS_ONSTACK && mode != SS_DISABLE {
        return Err(Errno::Inval);
    }
    if mode == SS_DISABLE {
        *alt = process::AltStack::default();
        return Ok(());
    }
    if size < MINSIGSTKSZ {
        return Err(Errno::NoMem);
    }
    *alt = process::AltStack {
        sp,
        size,
        autodisarm: flags & SS_AUTODISARM != 0,
    };
    Ok(())
}

/// `sigaltstack(ss, old_ss)` for the calling thread; `user_sp` is its
/// stack pointer (to tell whether it runs on the alternate stack).
pub fn sigaltstack(p: &Process, ss: u64, old: u64, user_sp: u64) -> KResult<u64> {
    let tid = sched::current();
    let new = if ss != 0 {
        let b = copy_from_user(ss, 24)?;
        Some((
            u64::from_le_bytes(b[0..8].try_into().unwrap()),
            u32::from_le_bytes(b[8..12].try_into().unwrap()),
            u64::from_le_bytes(b[16..24].try_into().unwrap()),
        ))
    } else {
        None
    };
    let prev = {
        let mut s = p.signals.lock();
        let t = s.thread(tid);
        let prev = t.alt;
        if let Some((sp, flags, size)) = new {
            if t.alt.size != 0 && t.alt.on(user_sp) {
                return Err(Errno::Perm);
            }
            set_altstack(&mut t.alt, sp, flags, size)?;
        }
        prev
    };
    if old != 0 {
        let state = if prev.size == 0 {
            SS_DISABLE
        } else if prev.on(user_sp) {
            SS_ONSTACK
        } else {
            0
        };
        let flags = state | if prev.autodisarm { SS_AUTODISARM } else { 0 };
        let mut st = [0u8; 24];
        st[0..8].copy_from_slice(&prev.sp.to_le_bytes());
        st[8..12].copy_from_slice(&flags.to_le_bytes());
        st[16..24].copy_from_slice(&prev.size.to_le_bytes());
        copy_to_user(old, &st)?;
    }
    Ok(0)
}

/// `tgkill(tgid, tid, sig)` and `tkill(tid, sig)` (`tgid` None): a signal
/// for one thread.
pub fn tgkill(p: &Process, tgid: Option<u64>, tid: u64, n: u64) -> KResult<u64> {
    if n > 64 {
        return Err(Errno::Inval);
    }
    let target = match tgid {
        Some(g) => process::get(g as Pid).filter(|t| process::has_thread(t, tid)),
        None => process::all()
            .into_iter()
            .find(|t| process::has_thread(t, tid)),
    }
    .ok_or(Errno::Srch)?;
    if !may_signal(p, &target) {
        return Err(Errno::Perm);
    }
    if n != 0 {
        let src = process::SigSource {
            code: process::SI_TKILL,
            pid: p.pid as u32,
            uid: super::uid(p),
        };
        process::send_thread_signal(&target, tid, n, src);
    }
    Ok(0)
}

// ---- futex ----

struct Waiter {
    space: u64,
    addr: u64,
    tid: ThreadId,
    woken: bool,
    /// FUTEX_WAIT_BITSET's bitset (every bit for FUTEX_WAIT).
    bitset: u32,
}

static FUTEX: SpinLock<Vec<Waiter>> = SpinLock::new(Vec::new());

// Operations and flags, from Linux's include/uapi/linux/futex.h.
const FUTEX_WAIT: u32 = 0;
const FUTEX_WAKE: u32 = 1;
const FUTEX_WAIT_BITSET: u32 = 9;
const FUTEX_WAKE_BITSET: u32 = 10;
const FUTEX_PRIVATE_FLAG: u32 = 128;
const FUTEX_CLOCK_REALTIME: u32 = 256;
const MATCH_ANY: u32 = u32::MAX;

/// `futex(addr, op, val, timeout, addr2, val3)`: WAIT and WAKE and their
/// BITSET forms; other operations are not supported. As on Linux, `op`,
/// `val` and `val3` are 32-bit, FUTEX_WAIT's timeout is relative and
/// FUTEX_WAIT_BITSET's absolute, on CLOCK_MONOTONIC or (with
/// FUTEX_CLOCK_REALTIME) CLOCK_REALTIME: glibc's timed waits
/// (`pthread_cond_timedwait`, `sem_timedwait`...) pass an absolute time.
pub fn futex(p: &Process, addr: u64, op: u64, val: u64, timeout: u64, val3: u64) -> KResult<u64> {
    if addr % 4 != 0 {
        return Err(Errno::Inval);
    }
    let op = op as u32;
    let cmd = op & !(FUTEX_PRIVATE_FLAG | FUTEX_CLOCK_REALTIME);
    let realtime = op & FUTEX_CLOCK_REALTIME != 0;
    // Linux takes the clock flag only with a wait.
    if realtime && cmd != FUTEX_WAIT && cmd != FUTEX_WAIT_BITSET {
        return Err(Errno::NoSys);
    }
    let space = p.pml4();
    match cmd {
        FUTEX_WAIT | FUTEX_WAIT_BITSET => {
            let bitset = if cmd == FUTEX_WAIT {
                MATCH_ANY
            } else {
                val3 as u32
            };
            if bitset == 0 {
                return Err(Errno::Inval);
            }
            let deadline = match timeout {
                0 => None,
                t => Some(wait_deadline(p, t, cmd == FUTEX_WAIT_BITSET, realtime)?),
            };
            let me = sched::current();
            let t0 = crate::time::now_us();
            sched::clear_wakeup();
            {
                let mut q = FUTEX.lock();
                let cur = u32::from_le_bytes(copy_from_user(addr, 4)?.try_into().unwrap());
                if cur != val as u32 {
                    return Err(Errno::Again);
                }
                q.push(Waiter {
                    space,
                    addr,
                    tid: me,
                    woken: false,
                    bitset,
                });
            }
            loop {
                let now = p.clock_us();
                let late = deadline.is_some_and(|d| now >= d);
                let intr = process::check_interrupt().is_err();
                {
                    // Decide and dequeue under one lock: a concurrent wake
                    // must not be consumed by a thread returning ETIMEDOUT.
                    let mut q = FUTEX.lock();
                    let woken = q.iter().any(|w| w.tid == me && w.woken);
                    if woken || late || intr {
                        q.retain(|w| w.tid != me);
                        drop(q);
                        return if woken {
                            crate::perf::FUTEX_WAIT_US
                                .note(crate::time::now_us().saturating_sub(t0));
                            Ok(0)
                        } else if late {
                            Err(Errno::TimedOut)
                        } else {
                            Err(Errno::Intr)
                        };
                    }
                }
                // wake_matching and signals wake the thread directly. Avoid
                // scheduling every idle renderer worker on every timer tick.
                // Keep a bounded recheck for interrupts without an explicit wake.
                const MAX_NAP: u64 = 100_000;
                crate::sched::stats::NAP_FUTEX.inc();
                sched::nap_wakeable(p.wait_end(deadline.unwrap_or(u64::MAX).min(now + MAX_NAP)));
            }
        }
        FUTEX_WAKE => Ok(wake_matching(space, addr, val as u32 as usize, MATCH_ANY) as u64),
        FUTEX_WAKE_BITSET => match val3 as u32 {
            0 => Err(Errno::Inval),
            bits => Ok(wake_matching(space, addr, val as u32 as usize, bits) as u64),
        },
        _ => Err(Errno::NoSys),
    }
}

/// When a futex wait whose `timeout` is the user `timespec` at that
/// address ends, as a `clock_us` value. FUTEX_WAIT's time is relative;
/// FUTEX_WAIT_BITSET's is absolute, on the clock `clock_gettime` gives for
/// CLOCK_MONOTONIC (`clock_us`) or, `realtime`, for CLOCK_REALTIME. An
/// invalid time is EINVAL, as on Linux; a wait never ends early.
fn wait_deadline(p: &Process, timeout: u64, absolute: bool, realtime: bool) -> KResult<u64> {
    let t = copy_from_user(timeout, 16)?;
    let s = i64::from_le_bytes(t[0..8].try_into().unwrap());
    let ns = i64::from_le_bytes(t[8..16].try_into().unwrap());
    if s < 0 || !(0..1_000_000_000).contains(&ns) {
        return Err(Errno::Inval);
    }
    let now = p.clock_us();
    let us = (s as u64)
        .saturating_mul(1_000_000)
        .saturating_add((ns as u64).div_ceil(1000));
    if !absolute {
        return Ok(now.saturating_add(us));
    }
    if !realtime {
        return Ok(us);
    }
    // CLOCK_REALTIME: what is left until then, counted from now.
    let (now_s, now_us) = crate::time::unix_now();
    let then_us = (s as i128) * 1_000_000 + (ns as u64).div_ceil(1000) as i128;
    let left_us = then_us - ((now_s as i128) * 1_000_000 + now_us as i128);
    Ok(now.saturating_add(u64::try_from(left_us.max(0)).unwrap_or(u64::MAX)))
}

/// Wake up to `n` threads waiting on `addr` in address space `space`.
pub fn wake(space: u64, addr: u64, n: usize) -> usize {
    wake_matching(space, addr, n, MATCH_ANY)
}

/// Wake up to `n` threads waiting on `addr` in `space` whose bitset shares
/// a bit with `bits` (FUTEX_WAKE_BITSET; every waiter for `MATCH_ANY`).
fn wake_matching(space: u64, addr: u64, n: usize, bits: u32) -> usize {
    let mut q = FUTEX.lock();
    let mut woke = 0;
    for w in q.iter_mut() {
        if woke == n {
            break;
        }
        if w.space == space && w.addr == addr && !w.woken && w.bitset & bits != 0 {
            w.woken = true;
            sched::wake(w.tid);
            woke += 1;
        }
    }
    woke
}

/// A thread is ending: clear its `clear_tid` word and wake a waiter
/// (`pthread_join` waits on it).
pub fn thread_exit(p: &Process) {
    let tid = sched::current();
    p.signals.lock().threads.remove(&tid);
    let addr = p.clear_tid.lock().remove(&tid);
    if let Some(a) = addr
        && a != 0
        && copy_to_user(a, &0u32.to_le_bytes()).is_ok()
    {
        wake(p.pml4(), a, 1);
    }
}

// ---- process groups, working directory ----

pub fn setpgid(p: &Process, pid: u64, pgid: u64) -> KResult<u64> {
    let target = if pid == 0 {
        process::get(p.pid)
    } else {
        process::get(pid)
    }
    .ok_or(Errno::Srch)?;
    if target.pid != p.pid && target.ppid.load(Ordering::SeqCst) != p.pid {
        return Err(Errno::Srch);
    }
    let g = if pgid == 0 { target.pid } else { pgid };
    target.pgid.store(g, Ordering::SeqCst);
    Ok(0)
}

pub fn getpgid(p: &Process, pid: u64) -> KResult<u64> {
    let t = if pid == 0 {
        process::get(p.pid)
    } else {
        process::get(pid)
    }
    .ok_or(Errno::Srch)?;
    Ok(t.pgid.load(Ordering::SeqCst))
}

pub fn setsid(p: &Process) -> KResult<u64> {
    p.sid.store(p.pid, Ordering::SeqCst);
    p.pgid.store(p.pid, Ordering::SeqCst);
    Ok(p.pid)
}

/// `chdir`: the directory must exist and be searchable.
pub fn chdir(p: &Process, path: String) -> KResult<u64> {
    match crate::fs::stat(&path)? {
        (crate::fs::Kind::Dir, _) => {}
        _ => return Err(Errno::NotDir),
    }
    crate::fs::perm::check(super::uid(p), &path, crate::fs::perm::X)?;
    *p.cwd.lock() = path;
    Ok(0)
}

pub fn getcwd(p: &Process, buf: u64, len: u64) -> KResult<u64> {
    let cwd = p.cwd.lock().clone();
    if (len as usize) < cwd.len() + 1 {
        return Err(Errno::Range);
    }
    let mut b = cwd.into_bytes();
    b.push(0);
    copy_to_user(buf, &b).map(|_| b.len() as u64)
}

// ---- epoll ----

/// An `epoll` instance: descriptors of the owning process and the events
/// wanted for each. Level-triggered (edge-triggered requests get level
/// behaviour, which only reports more often); `EPOLLONESHOT` disarms an
/// entry after it is reported. Closed descriptors are dropped when seen.
pub struct Epoll {
    /// fd -> (events, user data)
    set: SpinLock<alloc::collections::BTreeMap<u64, (u32, u64)>>,
}

impl crate::fs::file::FileObj for Epoll {
    fn read(&self, _buf: &mut [u8]) -> KResult<usize> {
        Err(Errno::Inval)
    }
    fn write(&self, _data: &[u8]) -> KResult<usize> {
        Err(Errno::Inval)
    }
    fn ready(&self) -> bool {
        false
    }
    fn as_any(&self) -> Option<&dyn core::any::Any> {
        Some(self)
    }
}

const EPOLLIN: u32 = 0x1;
const EPOLLOUT: u32 = 0x4;
const EPOLLONESHOT: u32 = 1 << 30;

/// `epoll_create1(flags)` (and `epoll_create`, whose size is ignored).
pub fn epoll_create(p: &Process, flags: u64) -> KResult<u64> {
    let e: crate::fs::file::FileRef = Arc::new(Epoll {
        set: SpinLock::new(alloc::collections::BTreeMap::new()),
    });
    let fd = p.add_fd(e)?;
    p.set_cloexec(fd, flags & 0o2000000 != 0);
    Ok(fd)
}

fn with_epoll<T>(p: &Process, epfd: u64, f: impl FnOnce(&Epoll) -> KResult<T>) -> KResult<T> {
    let file = p.fd(epfd)?;
    let ep = file
        .as_any()
        .and_then(|a| a.downcast_ref::<Epoll>())
        .ok_or(Errno::Inval)?;
    f(ep)
}

/// `epoll_ctl(epfd, op, fd, event)`: 1 = add, 2 = delete, 3 = modify.
pub fn epoll_ctl(p: &Process, epfd: u64, op: u64, fd: u64, ev: u64) -> KResult<u64> {
    p.fd(fd)?;
    if fd == epfd {
        return Err(Errno::Inval);
    }
    let event = if op == 2 {
        (0, 0)
    } else {
        let b = copy_from_user(ev, 12)?;
        (
            u32::from_le_bytes(b[0..4].try_into().unwrap()),
            u64::from_le_bytes(b[4..12].try_into().unwrap()),
        )
    };
    with_epoll(p, epfd, |ep| {
        let mut set = ep.set.lock();
        match op {
            1 if set.contains_key(&fd) => Err(Errno::Exist),
            1 => {
                set.insert(fd, event);
                Ok(0)
            }
            2 => set.remove(&fd).map(|_| 0).ok_or(Errno::NoEnt),
            3 => match set.get_mut(&fd) {
                Some(e) => {
                    *e = event;
                    Ok(0)
                }
                None => Err(Errno::NoEnt),
            },
            _ => Err(Errno::Inval),
        }
    })?;
    // A newly armed descriptor may already be ready.
    sched::io_event();
    Ok(0)
}

/// How many microseconds a call may wait; `None`: for ever.
pub type Timeout = Option<u64>;

/// `epoll_wait(epfd, events, max, timeout_ms)` (-1 = no timeout).
pub fn epoll_wait(p: &Process, epfd: u64, out: u64, max: u64, timeout: Timeout) -> KResult<u64> {
    if max == 0 || max > 4096 {
        return Err(Errno::Inval);
    }
    check_range(out, max as usize * 12, true)?;
    let deadline = timeout.map(|us| p.clock_us().saturating_add(us));
    loop {
        let seq = crate::sched::io_seq();
        let mut notified = !p.is_linux();
        let found = with_epoll(p, epfd, |ep| {
            let mut set = ep.set.lock();
            let mut found: Vec<(u32, u64)> = Vec::new();
            let mut gone = Vec::new();
            for (&fd, e) in set.iter_mut() {
                if found.len() as u64 >= max {
                    break;
                }
                let Ok(f) = p.fd(fd) else {
                    gone.push(fd);
                    continue;
                };
                if e.0 == 0 {
                    continue;
                }
                notified = notified && f.reports_ready();
                let mut rev = 0;
                if e.0 & EPOLLIN != 0 && f.ready() {
                    rev |= EPOLLIN;
                }
                if e.0 & EPOLLOUT != 0 && f.writable() {
                    rev |= EPOLLOUT;
                }
                if rev != 0 {
                    found.push((rev, e.1));
                    if e.0 & EPOLLONESHOT != 0 {
                        e.0 = 0;
                    }
                }
            }
            for fd in gone {
                set.remove(&fd);
            }
            Ok(found)
        })?;
        if !found.is_empty() || deadline.is_some_and(|d| p.clock_us() >= d) {
            let mut b = Vec::with_capacity(found.len() * 12);
            for (rev, data) in &found {
                b.extend_from_slice(&rev.to_le_bytes());
                b.extend_from_slice(&data.to_le_bytes());
            }
            copy_to_user(out, &b)?;
            return Ok(found.len() as u64);
        }
        process::check_interrupt()?;
        crate::sched::stats::NAP_EPOLL.inc();
        let end = deadline.map(|d| p.wait_end(d));
        // Keep exact short timeouts. For native event-driven IPC, wait for
        // an event with a bounded fallback for fd replacement and signals.
        let until = if notified {
            // Indefinite event waits can stay asleep through more idle ticks.
            let fallback = if end.is_none() { 100_000 } else { 50_000 };
            end.unwrap_or(u64::MAX)
                .min(crate::time::uptime_us().saturating_add(fallback))
        } else {
            sched::next_look(end)
        };
        sched::io_wait_until(seq, until);
    }
}

// ---- poll and select ----

/// Is descriptor `fd` ready for reading (`read`) or writing?
fn ready(p: &Process, fd: u64, read: bool) -> Option<bool> {
    let f = p.fd(fd).ok()?;
    Some(if read { f.ready() } else { f.writable() })
}

/// `poll(fds, n, timeout_ms)` / `ppoll`.
pub fn poll(p: &Process, fds: u64, n: u64, timeout: Timeout) -> KResult<u64> {
    if n > 1024 {
        return Err(Errno::Inval);
    }
    let deadline = timeout.map(|us| p.clock_us().saturating_add(us));
    loop {
        let seq = crate::sched::io_seq();
        let mut raw = copy_from_user(fds, n as usize * 8)?;
        let mut count = 0;
        for i in 0..n as usize {
            let e = &mut raw[i * 8..i * 8 + 8];
            let fd = i32::from_le_bytes(e[0..4].try_into().unwrap());
            let events = u16::from_le_bytes(e[4..6].try_into().unwrap());
            let mut rev: u16 = 0;
            if fd >= 0 {
                match ready(p, fd as u64, true) {
                    None => rev = 0x20, // POLLNVAL
                    Some(r) => {
                        if events & 1 != 0 && r {
                            rev |= 1; // POLLIN
                        }
                        if events & 4 != 0 && ready(p, fd as u64, false) == Some(true) {
                            rev |= 4; // POLLOUT
                        }
                    }
                }
            }
            e[6..8].copy_from_slice(&rev.to_le_bytes());
            if rev != 0 {
                count += 1;
            }
        }
        if count > 0 || deadline.is_some_and(|d| p.clock_us() >= d) {
            copy_to_user(fds, &raw)?;
            return Ok(count);
        }
        process::check_interrupt()?;
        crate::sched::stats::NAP_POLL.inc();
        sched::io_wait_until(seq, sched::next_look(deadline.map(|d| p.wait_end(d))));
    }
}

/// `select(n, readfds, writefds, exceptfds, timeout)`.
pub fn select(p: &Process, n: u64, rd: u64, wr: u64, ex: u64, timeout: Timeout) -> KResult<u64> {
    let n = n.min(1024) as usize;
    let bytes = n.div_ceil(64) * 8;
    let load = |a: u64| -> KResult<Vec<u8>> {
        if a == 0 {
            Ok(alloc::vec![0; bytes])
        } else {
            copy_from_user(a, bytes)
        }
    };
    let (want_r, want_w) = (load(rd)?, load(wr)?);
    let deadline = timeout.map(|us| p.clock_us().saturating_add(us));
    loop {
        let seq = crate::sched::io_seq();
        let mut out_r = alloc::vec![0u8; bytes];
        let mut out_w = alloc::vec![0u8; bytes];
        let mut count = 0;
        for fd in 0..n {
            let bit = |v: &[u8]| v[fd / 8] & (1 << (fd % 8)) != 0;
            if bit(&want_r) {
                match ready(p, fd as u64, true) {
                    None => return Err(Errno::BadF),
                    Some(true) => {
                        out_r[fd / 8] |= 1 << (fd % 8);
                        count += 1;
                    }
                    _ => {}
                }
            }
            if bit(&want_w) {
                if ready(p, fd as u64, false).is_none() {
                    return Err(Errno::BadF);
                }
                out_w[fd / 8] |= 1 << (fd % 8);
                count += 1;
            }
        }
        if count > 0 || deadline.is_some_and(|d| p.clock_us() >= d) {
            if rd != 0 {
                copy_to_user(rd, &out_r)?;
            }
            if wr != 0 {
                copy_to_user(wr, &out_w)?;
            }
            if ex != 0 {
                copy_to_user(ex, &alloc::vec![0u8; bytes])?;
            }
            return Ok(count);
        }
        process::check_interrupt()?;
        crate::sched::stats::NAP_SELECT.inc();
        sched::io_wait_until(seq, sched::next_look(deadline.map(|d| p.wait_end(d))));
    }
}
