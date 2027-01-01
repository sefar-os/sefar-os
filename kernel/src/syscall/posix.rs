// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Shared file, VM, process and socket operations for Sefar C and Linux binaries.

use super::linux_net as ln;
use super::linux_proc as lp;
use super::user::{check_range, copy_from_user, copy_to_user, put_u64s};
use super::{MAX_IO, mkdir_path, open_or_make, open_path, sys_read, sys_write, unlink_path};
use crate::arch::syscall::SyscallFrame;
use crate::errno::{Errno, KResult};
use crate::fs::{self, file::flags as fl, perm};
use crate::memory::vmm::USER_END;
use crate::process::{self, Process};
use crate::{sched, time};
use alloc::string::String;
use alloc::sync::Arc;
use core::sync::atomic::{AtomicU64, Ordering};

// Independent of either ABI's public numbers. The decoder selects the
// operation before reaching the shared validation and implementation.
#[derive(Clone, Copy, PartialEq, Eq)]
#[allow(non_camel_case_types, clippy::upper_case_acronyms)]
pub(super) enum Op {
    READ,
    WRITE,
    OPEN,
    CLOSE,
    STAT,
    FSTAT,
    LSTAT,
    POLL,
    SENDFILE,
    EPOLL_CREATE,
    EPOLL_WAIT,
    EPOLL_CTL,
    EPOLL_PWAIT,
    EPOLL_CREATE1,
    EPOLL_PWAIT2,
    LSEEK,
    MMAP,
    MPROTECT,
    MUNMAP,
    BRK,
    RT_SIGACTION,
    RT_SIGPROCMASK,
    RT_SIGRETURN,
    IOCTL,
    PREAD64,
    PWRITE64,
    READV,
    WRITEV,
    ACCESS,
    PIPE,
    SELECT,
    SCHED_YIELD,
    MREMAP,
    MADVISE,
    DUP,
    DUP2,
    PAUSE,
    NANOSLEEP,
    ALARM,
    GETPID,
    SOCKET,
    CONNECT,
    ACCEPT,
    SENDTO,
    RECVFROM,
    SENDMSG,
    RECVMSG,
    SHUTDOWN,
    BIND,
    LISTEN,
    GETSOCKNAME,
    GETPEERNAME,
    SOCKETPAIR,
    SETSOCKOPT,
    GETSOCKOPT,
    CLONE,
    FORK,
    VFORK,
    EXECVE,
    EXIT,
    WAIT4,
    KILL,
    UNAME,
    FCNTL,
    FSYNC,
    FDATASYNC,
    SYNC,
    SYNCFS,
    TRUNCATE,
    FTRUNCATE,
    GETCWD,
    CHDIR,
    FCHDIR,
    RENAME,
    MKDIR,
    RMDIR,
    UNLINK,
    READLINK,
    CHMOD,
    FCHMOD,
    CHOWN,
    FCHOWN,
    UMASK,
    GETTIMEOFDAY,
    GETRLIMIT,
    GETRUSAGE,
    SYSINFO,
    TIMES,
    GETUID,
    GETGID,
    GETEUID,
    GETEGID,
    SETUID,
    SETGID,
    SETPGID,
    GETPPID,
    GETPGRP,
    SETSID,
    GETGROUPS,
    GETPGID,
    GETSID,
    RT_SIGSUSPEND,
    SIGALTSTACK,
    PRCTL,
    SETRLIMIT,
    ARCH_PRCTL,
    GETTID,
    TKILL,
    FUTEX,
    TIME,
    SCHED_GETAFFINITY,
    GETDENTS64,
    SET_TID_ADDRESS,
    CLOCK_GETTIME,
    CLOCK_GETRES,
    CLOCK_NANOSLEEP,
    EXIT_GROUP,
    TGKILL,
    OPENAT,
    MKDIRAT,
    NEWFSTATAT,
    UNLINKAT,
    RENAMEAT,
    FCHMODAT,
    READLINKAT,
    FACCESSAT,
    PSELECT6,
    PPOLL,
    SET_ROBUST_LIST,
    UTIMENSAT,
    DUP3,
    PIPE2,
    ACCEPT4,
    PRLIMIT64,
    RENAMEAT2,
    RSEQ,
    LINK,
    SYMLINK,
    LINKAT,
    SYMLINKAT,
    GETRANDOM,
    MEMFD_CREATE,
    STATFS,
    FSTATFS,
    FADVISE64,
    WAITID,
    STATX,
    XATTR,
    EVENTFD,
    EVENTFD2,
    FALLOCATE,
    GETPRIORITY,
    SETPRIORITY,
    SCHED_GET_PRIORITY_MAX,
    SCHED_GET_PRIORITY_MIN,
    READAHEAD,
    GETRESUID,
    GETRESGID,
    Unknown,
}

/// `openat`/`*at` directory argument meaning "the working directory".
const AT_FDCWD: i64 = -100;
/// `open` flag: fail on a symbolic link instead of following it.
const O_NOFOLLOW: u64 = 0o400000;
/// `open` flags that together make a new file or fail with `EEXIST`.
const O_CREAT_EXCL: u64 = 0o100 | 0o200;

/// Whether `open` with `flags` goes where a symbolic link points: not when
/// it must make a new file, for the link's name is taken (POSIX).
fn follows(flags: u64) -> bool {
    flags & O_NOFOLLOW == 0 && flags & O_CREAT_EXCL != O_CREAT_EXCL
}

/// readlink: the target, cut to `len` bytes, without a NUL.
fn readlink(p: &Process, path: &str, buf: u64, len: u64) -> KResult<u64> {
    let t = super::readlink_path(p, path)?;
    let n = t.len().min(len as usize);
    copy_to_user(buf, &t.as_bytes()[..n]).map(|_| n as u64)
}
const AT_REMOVEDIR: u64 = 0x200;

/// One bit per syscall number already reported as unsupported.
static REPORTED: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];

/// `LINUX_TRACE=<program name>` at build time logs every system call of
/// that program (number and arguments on entry, result on return), like
/// `strace`. For debugging ports; normal builds have none.
const TRACE: Option<&str> = option_env!("LINUX_TRACE");
/// `LINUX_TRACE_ERRORS=<program name>`: only the calls that fail, with
/// their arguments (fast enough to keep timing-sensitive programs as they are).
const TRACE_ERRORS: Option<&str> = option_env!("LINUX_TRACE_ERRORS");

pub(super) fn dispatch(p: Arc<Process>, f: &mut SyscallFrame, op: Op) {
    let (a, b, c, d, e) = (f.rdi, f.rsi, f.rdx, f.r10, f.r8);
    let traced = TRACE.is_some_and(|t| p.name() == t);
    let nr_in = f.rax;
    if traced {
        crate::kprintln!(
            "[trace] {} {}({:#x}, {:#x}, {:#x}, {:#x})",
            p.pid,
            nr_in,
            a,
            b,
            c,
            d
        );
    }
    let r = match op {
        Op::EXIT => {
            lp::thread_exit(&p);
            drop(p);
            process::exit_thread(a as i32 as i64)
        }
        Op::SOCKET => ln::socket(&p, a, b, c),
        Op::BIND => ln::bind(&p, a, b, c),
        Op::LISTEN => ln::listen(&p, a, b),
        Op::ACCEPT => ln::accept(&p, a, b, c, 0),
        Op::ACCEPT4 => ln::accept(&p, a, b, c, d),
        Op::CONNECT => ln::connect(&p, a, b, c),
        Op::GETSOCKNAME => ln::getsockname(&p, a, b, c),
        Op::GETPEERNAME => ln::getpeername(&p, a, b, c),
        Op::SENDTO => ln::sendto(&p, a, b, c, d, e, f.r9),
        Op::RECVFROM => ln::recvfrom(&p, a, b, c, d, e, f.r9),
        Op::SENDMSG => ln::sendmsg(&p, a, b, c),
        Op::RECVMSG => ln::recvmsg(&p, a, b, c),
        Op::SHUTDOWN => p.fd(a).map(|_| 0),
        Op::SOCKETPAIR => ln::socketpair(&p, a, b, d),
        Op::SETSOCKOPT => ln::setsockopt(&p, a),
        Op::GETSOCKOPT => ln::getsockopt(&p, a, b, c, d, e),
        Op::CLONE => lp::clone(&p, f, a, b, c, d, e),
        Op::FORK | Op::VFORK => lp::clone(&p, f, 17, 0, 0, 0, 0),
        Op::EXECVE => cpath(&p, a).and_then(|path| lp::execve(&p, f, path, b, c)),
        Op::WAIT4 => lp::wait4(&p, a as i32 as i64, b, c, d),
        Op::WAITID => lp::waitid(&p, a, b, c, d, e),
        Op::KILL => lp::kill(&p, a as i32 as i64, b),
        Op::TKILL => lp::tgkill(&p, None, a, b),
        Op::TGKILL => lp::tgkill(&p, Some(a), b, c),
        Op::RT_SIGACTION => lp::sigaction(&p, a, b, c),
        Op::RT_SIGPROCMASK => lp::sigprocmask(&p, a, b, c),
        Op::RT_SIGRETURN => {
            // Every register comes back (RCX and R11 too, which `sysret`
            // would overwrite), so return with `iretq`.
            let mut regs = lp::sigreturn(&p, f);
            lp::deliver_regs(&p, &mut regs);
            drop(p);
            process::exit_if_killed();
            // SAFETY: `sigreturn` checked RIP and RSP are user addresses;
            // RFLAGS is sanitised by `resume_user_regs`.
            unsafe { crate::arch::syscall::resume_user_regs(&regs) }
        }
        Op::PAUSE | Op::RT_SIGSUSPEND => {
            if op == Op::RT_SIGSUSPEND
                && let Ok(m) = copy_from_user(a, 8)
            {
                // Wait with this mask; the old one comes back when the
                // handler returns (it is saved in the frame), or at once
                // if no handler runs.
                let m = u64::from_le_bytes(m.try_into().unwrap());
                let mut s = p.signals.lock();
                let t = s.thread(sched::current());
                if t.saved_mask.is_none() {
                    t.saved_mask = Some(t.mask);
                }
                t.mask = lp::from_user_set(m) & !((1 << 9) | (1 << 19));
            }
            loop {
                if process::check_interrupt().is_err() {
                    break;
                }
                sched::sleep_ticks(2);
            }
            Err(Errno::Intr)
        }
        Op::ALARM => Ok(0),
        Op::FUTEX => lp::futex(&p, a, b, c, d, f.r9),
        Op::SETPGID => lp::setpgid(&p, a, b),
        Op::GETPGRP => Ok(p.pgid.load(Ordering::SeqCst)),
        Op::GETPGID => lp::getpgid(&p, a),
        Op::SETSID => lp::setsid(&p),
        Op::GETSID => Ok(p.sid.load(Ordering::SeqCst)),
        Op::GETGROUPS => Ok(0),
        Op::SETUID | Op::SETGID if a as u32 == super::uid(&p) || super::uid(&p) == 0 => Ok(0),
        Op::SETUID | Op::SETGID => Err(Errno::Perm),
        Op::FCHDIR => dir_path(&p, a).map(|d| {
            *p.cwd.lock() = d;
            0
        }),
        Op::POLL => lp::poll(&p, a, b, timeout_ms(c as i32 as i64)),
        Op::EPOLL_CREATE => lp::epoll_create(&p, 0),
        Op::EPOLL_CREATE1 => lp::epoll_create(&p, a),
        Op::EPOLL_CTL => lp::epoll_ctl(&p, a, b, c, d),
        Op::EPOLL_WAIT | Op::EPOLL_PWAIT => {
            lp::epoll_wait(&p, a, b, c, timeout_ms(d as i32 as i64))
        }
        Op::EPOLL_PWAIT2 => timeout_at(d, false).and_then(|t| lp::epoll_wait(&p, a, b, c, t)),
        Op::SENDFILE => sendfile(&p, a, b, c, d),
        Op::PPOLL => timeout_at(c, false).and_then(|t| lp::poll(&p, a, b, t)),
        Op::SELECT | Op::PSELECT6 => {
            timeout_at(e, op == Op::SELECT).and_then(|t| lp::select(&p, a, b, c, d, t))
        }
        // Outside the memory tree: EXDEV, and programs copy instead.
        Op::RENAME => (|| -> KResult<u64> {
            let (from, to) = (lpath(&p, a)?, lpath(&p, b)?);
            super::rename_path(&p, &from, &to, false)
        })(),
        Op::RENAMEAT | Op::RENAMEAT2 => (|| -> KResult<u64> {
            const NOREPLACE: u64 = 1;
            let flags = if op == Op::RENAMEAT2 { e } else { 0 };
            if flags & !NOREPLACE != 0 {
                return Err(Errno::Inval); // RENAME_EXCHANGE, WHITEOUT
            }
            let from = at_path_follow(&p, a, b, false)?;
            let to = at_path_follow(&p, c, d, false)?;
            super::rename_path(&p, &from, &to, flags & NOREPLACE != 0)
        })(),
        Op::SYMLINK => (|| -> KResult<u64> {
            let target = cstring(a)?;
            lpath(&p, b).and_then(|path| super::symlink_path(&p, &target, &path))
        })(),
        Op::SYMLINKAT => (|| -> KResult<u64> {
            let target = cstring(a)?;
            at_path_follow(&p, b, c, false).and_then(|path| super::symlink_path(&p, &target, &path))
        })(),
        Op::LINK => (|| -> KResult<u64> {
            let (old, new) = (lpath(&p, a)?, lpath(&p, b)?);
            super::link_path(&p, &old, &new)
        })(),
        Op::LINKAT => (|| -> KResult<u64> {
            const AT_SYMLINK_FOLLOW: u64 = 0x400;
            let old = at_path_follow(&p, a, b, e & AT_SYMLINK_FOLLOW != 0)?;
            let new = at_path_follow(&p, c, d, false)?;
            super::link_path(&p, &old, &new)
        })(),
        Op::CHMOD => cpath(&p, a).and_then(|path| super::chmod_path(&p, &path, b)),
        Op::FCHMODAT => at_path(&p, a, b).and_then(|path| super::chmod_path(&p, &path, c)),
        Op::CHOWN | Op::UTIMENSAT => Ok(0),
        Op::GETRUSAGE => copy_to_user(b, &[0u8; 144]).map(|_| 0),
        Op::TIMES => {
            let t = time::uptime_ms() / 10;
            let stored = if a != 0 {
                put_u64s(a, &[t, 0, 0, 0])
            } else {
                Ok(())
            };
            stored.map(|_| t)
        }
        Op::SYSINFO => sysinfo(a),
        Op::EXIT_GROUP => {
            drop(p);
            process::exit_current(a as i32 as i64)
        }
        Op::READ => sys_read(&p, a, b, c),
        Op::WRITE => sys_write(&p, a, b, c),
        Op::READV => vectored(&p, a, b, c, false),
        Op::WRITEV => vectored(&p, a, b, c, true),
        Op::OPEN => at_path_follow(&p, AT_FDCWD as u64, a, follows(b))
            .and_then(|path| open(&p, path, b))
            .inspect(|&fd| cloexec_flag(&p, fd, b)),
        Op::OPENAT => at_path_follow(&p, a, b, follows(c))
            .and_then(|path| open(&p, path, c))
            .inspect(|&fd| cloexec_flag(&p, fd, c)),
        Op::CLOSE => p.close_fd(a).map(|_| 0),
        Op::STAT => cpath(&p, a).and_then(|path| stat_path(&p, &path, b)),
        Op::LSTAT => lpath(&p, a).and_then(|path| stat_path(&p, &path, b)),
        Op::NEWFSTATAT => (|| -> KResult<u64> {
            const AT_SYMLINK_NOFOLLOW: u64 = 0x100;
            const AT_EMPTY_PATH: u64 = 0x1000;
            // glibc's fstat: fstatat(fd, "", AT_EMPTY_PATH).
            if d & AT_EMPTY_PATH != 0 && copy_from_user(b, 1)?[0] == 0 {
                return fstat(&p, a, c);
            }
            at_path_follow(&p, a, b, d & AT_SYMLINK_NOFOLLOW == 0)
                .and_then(|path| stat_path(&p, &path, c))
        })(),
        Op::FSTAT => fstat(&p, a, b),
        // statx(dirfd, path, flags, mask, buf): the `stat` answer, written
        // first into the caller's (larger) buffer and then rearranged.
        Op::STATX => (|| -> KResult<u64> {
            const AT_SYMLINK_NOFOLLOW: u64 = 0x100;
            const AT_EMPTY_PATH: u64 = 0x1000;
            check_range(e, 256, true)?;
            if c & AT_EMPTY_PATH != 0 && copy_from_user(b, 1)?[0] == 0 {
                fstat(&p, a, e)?;
            } else {
                stat_path(
                    &p,
                    &at_path_follow(&p, a, b, c & AT_SYMLINK_NOFOLLOW == 0)?,
                    e,
                )?;
            }
            let st = copy_from_user(e, 144)?;
            let q = |o: usize| le64(&st, o);
            let mut x = [0u8; 256];
            // mask: TYPE MODE NLINK UID GID ATIME MTIME CTIME INO SIZE BLOCKS
            x[0..4].copy_from_slice(&0x7ffu32.to_le_bytes());
            x[4..8].copy_from_slice(&(q(56) as u32).to_le_bytes()); // blksize
            x[16..20].copy_from_slice(&(q(16) as u32).to_le_bytes()); // nlink
            x[20..28].copy_from_slice(&st[28..36]); // uid, gid
            x[28..30].copy_from_slice(&st[24..26]); // mode
            x[32..40].copy_from_slice(&st[8..16]); // ino
            x[40..48].copy_from_slice(&st[48..56]); // size
            x[48..56].copy_from_slice(&st[64..72]); // blocks
            for (to, from) in [(64, 72), (96, 104), (112, 88)] {
                // atime, ctime, mtime: seconds, then nanoseconds (u32)
                x[to..to + 8].copy_from_slice(&st[from..from + 8]);
                x[to + 8..to + 12].copy_from_slice(&st[from + 8..from + 12]);
            }
            let (dev, rdev) = (q(0), q(40));
            let major = |d: u64| ((d >> 8) & 0xfff) as u32 | ((d >> 32) & !0xfff) as u32;
            let minor = |d: u64| (d & 0xff) as u32 | ((d >> 12) & !0xff) as u32;
            x[128..132].copy_from_slice(&major(rdev).to_le_bytes());
            x[132..136].copy_from_slice(&minor(rdev).to_le_bytes());
            x[136..140].copy_from_slice(&major(dev).to_le_bytes());
            x[140..144].copy_from_slice(&minor(dev).to_le_bytes());
            copy_to_user(e, &x).map(|_| 0)
        })(),
        Op::ACCESS => cpath(&p, a).and_then(|path| access(&p, &path)),
        Op::FACCESSAT => at_path(&p, a, b).and_then(|path| access(&p, &path)),
        Op::MKDIR => lpath(&p, a).and_then(|path| mkdir_path(&p, &path)),
        Op::MKDIRAT => at_path_follow(&p, a, b, false).and_then(|path| mkdir_path(&p, &path)),
        Op::UNLINK | Op::RMDIR => lpath(&p, a).and_then(|path| unlink_path(&p, &path)),
        Op::UNLINKAT => at_path_follow(&p, a, b, false).and_then(|path| {
            let _ = c & AT_REMOVEDIR; // one remove call handles both
            unlink_path(&p, &path)
        }),
        Op::LSEEK => p.fd(a).and_then(|f| f.seek(b as i64, c as u32)),
        Op::PREAD64 => positioned(&p, a, b, c, d as i64, false),
        Op::PWRITE64 => positioned(&p, a, b, c, d as i64, true),
        // Extended attributes (ACLs, SELinux labels): no file system here
        // has them, which programs take as "not supported", not an error.
        Op::XATTR => Err(Errno::OpNotSupp),
        Op::FADVISE64 => p.fd(a).map(|_| 0),
        Op::STATFS => cpath(&p, a).and_then(|path| fs::stat(&path).and_then(|_| statfs(&path, b))),
        Op::FSTATFS => p.fd(a).and_then(|_| statfs("/", b)),
        // eventfd(initval) and eventfd2(initval, flags)
        Op::EVENTFD | Op::EVENTFD2 => (|| -> KResult<u64> {
            const EFD_SEMAPHORE: u64 = 1;
            const EFD_NONBLOCK: u64 = 0o4000;
            const EFD_CLOEXEC: u64 = 0o2000000;
            let fl = if op == Op::EVENTFD2 { b } else { 0 };
            if fl & !(EFD_SEMAPHORE | EFD_NONBLOCK | EFD_CLOEXEC) != 0 {
                return Err(Errno::Inval);
            }
            let e = crate::fs::file::EventFd::new(
                a & 0xffff_ffff,
                fl & EFD_SEMAPHORE != 0,
                fl & EFD_NONBLOCK != 0,
            );
            let fd = p.add_fd(alloc::sync::Arc::new(e))?;
            p.set_cloexec(fd, fl & EFD_CLOEXEC != 0);
            Ok(fd)
        })(),
        Op::MEMFD_CREATE => (|| -> KResult<u64> {
            const MFD_CLOEXEC: u64 = 1;
            const MFD_ALLOW_SEALING: u64 = 2;
            // Sealing is accepted and not enforced; nothing here is executable
            // memory anyway (NOEXEC_SEAL) or needs to be (EXEC).
            const MFD_NOEXEC_SEAL: u64 = 8;
            const MFD_EXEC: u64 = 0x10;
            cstring(a)?; // the name is only for show on Linux
            if b & !(MFD_CLOEXEC | MFD_ALLOW_SEALING | MFD_NOEXEC_SEAL | MFD_EXEC) != 0 {
                return Err(Errno::Inval);
            }
            let fd = p.add_fd(crate::shm::memfd())?;
            p.set_cloexec(fd, b & MFD_CLOEXEC != 0);
            Ok(fd)
        })(),
        Op::FTRUNCATE => p.fd(a).and_then(|f| f.truncate(b)).map(|_| 0),
        // fallocate(fd, mode, offset, len): plain mode 0 only, by growing the
        // file (nothing is reserved ahead; the disk fills on write as usual).
        Op::FALLOCATE => p.fd(a).and_then(|f| {
            if b != 0 {
                return Err(Errno::OpNotSupp);
            }
            let end = c.checked_add(d).ok_or(Errno::Inval)?;
            let size = f.stat().map(|s| s.1).ok_or(Errno::Inval)?;
            if end > size {
                f.truncate(end)?;
            }
            Ok(0)
        }),
        Op::TRUNCATE => cpath(&p, a).and_then(|path| {
            let fd = open_path(&p, path, fl::WRITE)?;
            let r = p.fd(fd).and_then(|f| f.truncate(b));
            let _ = p.close_fd(fd);
            r.map(|_| 0)
        }),
        // Writes go straight to the disk (write-through cache).
        // The whole volume is written (as on ext2, an fsync writes the
        // file's blocks and the metadata they need; writing all of it is
        // simpler and as safe).
        Op::FSYNC | Op::FDATASYNC | Op::SYNCFS => p.fd(a).and_then(|f| {
            crate::fs::ext2::stats::SYNCS.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
            f.sync()?;
            crate::fs::ext2::flush_all().map(|_| 0)
        }),
        Op::SYNC => {
            crate::fs::ext2::stats::SYNCS.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
            let _ = crate::fs::ext2::flush_all(); // sync(2) cannot fail
            Ok(0)
        }
        Op::FCHMOD | Op::FCHOWN => p.fd(a).map(|_| 0),
        Op::GETDENTS64 => getdents64(&p, a, b, c),
        Op::IOCTL => ioctl(&p, a, b, c),
        Op::FCNTL => fcntl(&p, a, b, c),
        Op::DUP => p.fd(a).and_then(|f| p.add_fd(f)),
        Op::DUP2 => p.dup2(a, b),
        Op::DUP3 if a == b => Err(Errno::Inval),
        Op::DUP3 => p.dup2(a, b).inspect(|&fd| cloexec_flag(&p, fd, c)),
        Op::PIPE => pipe(&p, a, 0),
        Op::PIPE2 => pipe(&p, a, b),
        Op::MMAP => mmap(&p, a, b, c, d, e, f.r9),
        Op::MPROTECT => p.mprotect(a, b, c).map(|_| 0),
        Op::MADVISE => p.madvise(a, b, c).map(|_| 0),
        Op::MUNMAP => p.munmap(a, b).map(|_| 0),
        Op::MREMAP => p.mremap(a, b, c, d & 1 != 0), // MREMAP_MAYMOVE
        Op::BRK => Ok(p.linux_brk(a)),
        Op::SIGALTSTACK => lp::sigaltstack(&p, a, b, f.rsp),
        Op::SCHED_YIELD => {
            sched::yield_now();
            Ok(0)
        }
        Op::NANOSLEEP => copy_from_user(a, 16).and_then(|t| sleep_for(&p, timespec_us(&t))),
        // glibc's `nanosleep` and `sleep` use this one.
        Op::CLOCK_NANOSLEEP => copy_from_user(c, 16).and_then(|t| {
            const TIMER_ABSTIME: u64 = 1;
            let want = timespec_us(&t);
            let us = if b & TIMER_ABSTIME == 0 {
                want
            } else {
                let now = match a {
                    0 => {
                        let (s, us) = time::unix_now();
                        s.max(0) as u64 * 1_000_000 + us as u64
                    }
                    1 | 4 | 7 => p.clock_us(), // MONOTONIC, _RAW, BOOTTIME
                    _ => return Err(Errno::Inval),
                };
                want.saturating_sub(now)
            };
            sleep_for(&p, us)
        }),
        Op::GETPID => Ok(p.pid),
        Op::GETPPID => Ok(p.ppid.load(Ordering::SeqCst)),
        Op::GETTID => Ok(sched::current()),
        Op::SET_TID_ADDRESS => {
            p.clear_tid.lock().insert(sched::current(), a);
            Ok(sched::current())
        }
        Op::GETUID | Op::GETEUID => Ok(super::uid(&p) as u64),
        Op::GETGID | Op::GETEGID => Ok(0),
        // getpriority: everyone runs at nice 0, which the raw call returns
        // as 20 - nice; setpriority is accepted and changes nothing.
        Op::GETPRIORITY => Ok(20),
        Op::SETPRIORITY => Ok(0),
        // sched_get_priority_max / min: SCHED_OTHER has the single priority 0.
        Op::SCHED_GET_PRIORITY_MAX | Op::SCHED_GET_PRIORITY_MIN => Ok(0),
        // readahead: a hint; the file is read when it is read.
        Op::READAHEAD => p.fd(a).map(|_| 0),
        // getresuid / getresgid: real, effective and saved are one id here.
        Op::GETRESUID | Op::GETRESGID => {
            let id = if op == Op::GETRESUID {
                super::uid(&p)
            } else {
                0
            };
            [a, b, c]
                .into_iter()
                .try_for_each(|at| copy_to_user(at, &id.to_ne_bytes()).map(|_| ()))
                .map(|_| 0)
        }
        Op::UMASK => Ok(0o077),
        Op::SET_ROBUST_LIST => Ok(0),
        Op::UNAME => uname(a, p.is_linux()),
        Op::GETCWD => lp::getcwd(&p, a, b),
        Op::CHDIR => cpath(&p, a).and_then(|path| lp::chdir(&p, path)),
        Op::READLINK => lpath(&p, a).and_then(|path| readlink(&p, &path, b, c)),
        Op::READLINKAT => {
            at_path_follow(&p, a, b, false).and_then(|path| readlink(&p, &path, c, d))
        }
        Op::PRCTL => Ok(0), // PR_SET_NAME and friends: accepted
        Op::ARCH_PRCTL => arch_prctl(a, b),
        Op::TIME => {
            let secs = time::unix_now().0 as u64;
            let stored = if a != 0 { put_u64s(a, &[secs]) } else { Ok(()) };
            stored.map(|_| secs)
        }
        Op::GETTIMEOFDAY => {
            let (secs, us) = time::unix_now();
            if a != 0 {
                put_u64s(a, &[secs as u64, us as u64]).map(|_| 0)
            } else {
                Ok(0)
            }
        }
        // Clocks tick in microseconds (from the TSC).
        Op::CLOCK_GETRES if b == 0 => Ok(0),
        Op::CLOCK_GETRES => put_u64s(b, &[0, 1000]).map(|_| 0),
        Op::CLOCK_GETTIME => {
            let (secs, ns) = match a {
                0 | 8 => {
                    let (s, us) = time::unix_now(); // REALTIME, REALTIME_ALARM
                    (s as u64, us as u64 * 1000)
                }
                _ => {
                    let us = p.clock_us(); // MONOTONIC and the rest
                    (us / 1_000_000, (us % 1_000_000) * 1000)
                }
            };
            put_u64s(b, &[secs, ns]).map(|_| 0)
        }
        Op::GETRANDOM => {
            let n = (b as usize).min(4096);
            let mut tmp = alloc::vec![0u8; n];
            crate::random::fill(&mut tmp);
            copy_to_user(a, &tmp).map(|_| n as u64)
        }
        Op::GETRLIMIT => rlimit(a, b),
        Op::SETRLIMIT => Ok(0), // accepted; the kernel's own limits apply
        // prlimit64(pid, resource, new, old): new limits are accepted
        // (the kernel's own apply); the current one goes to `old`.
        Op::PRLIMIT64 if a == 0 || a == p.pid => {
            if d != 0 {
                rlimit(b, d)
            } else {
                Ok(0)
            }
        }
        Op::PRLIMIT64 => Err(Errno::Perm),
        // glibc registers restartable sequences when it can, and does
        // without them on ENOSYS (no message: it is expected).
        Op::RSEQ => Err(Errno::NoSys),
        Op::SCHED_GETAFFINITY => {
            // Every online CPU; musl counts them for sysconf(_SC_NPROCESSORS_*).
            let n = crate::smp::online().min(64);
            let mask: u64 = if n == 64 { u64::MAX } else { (1 << n) - 1 };
            if b < 8 {
                Err(Errno::Inval)
            } else {
                copy_to_user(c, &mask.to_le_bytes()).map(|_| 8)
            }
        }
        Op::Unknown => {
            report_unsupported(&p, nr_in);
            Err(Errno::NoSys)
        }
    };
    // Mojo uses MSG_NOSIGNAL when a peer may disconnect during a write.
    // Preserve EPIPE but suppress SIGPIPE for this send only.
    const MSG_NOSIGNAL: u64 = 0x4000;
    let send_flags = match op {
        Op::SENDMSG => c,
        Op::SENDTO => d,
        _ => 0,
    };
    if r == Err(Errno::Pipe) && send_flags & MSG_NOSIGNAL == 0 {
        process::send_signal(&p, process::sig::SIGPIPE);
    }
    report_refused_memory(&p, op, nr_in, [a, b, c, d, e], &r);
    if let Err(err) = r {
        p.fails.lock().push(nr_in, [a, b, c, d], err);
    }
    if traced {
        crate::kprintln!("[trace] {} {} = {:?}", p.pid, nr_in, r);
    } else if r.is_err() && TRACE_ERRORS.is_some_and(|t| p.name() == t) {
        crate::kprintln!(
            "[trace] {} {}({:#x}, {:#x}, {:#x}, {:#x}) = {:?}",
            p.pid,
            nr_in,
            a,
            b,
            c,
            d,
            r
        );
    }
    f.rax = match r {
        Ok(v) => v,
        Err(e) => (-(e as i64)) as u64,
    };
    lp::deliver(&p, f);
    // As in the native dispatcher: no reference to the process may be held
    // across `exit_if_killed`, which does not return for a killed process.
    drop(p);
    process::exit_if_killed();
}

/// Lines printed so far by `report_refused_memory` (at most 64 a boot).
static MEM_REFUSALS: AtomicU64 = AtomicU64::new(0);

/// A program told "no memory" usually dies with a message of its own
/// (Firefox: `out of memory: 0x10 bytes requested`) that does not say
/// which request failed. Log the request the kernel refused, with free
/// memory, so one photo of the screen tells why.
fn report_refused_memory(p: &Process, op: Op, nr_in: u64, args: [u64; 5], r: &KResult<u64>) {
    let refused = match (op, r) {
        (Op::MMAP | Op::MREMAP | Op::MPROTECT | Op::FTRUNCATE | Op::MEMFD_CREATE, Err(e)) => {
            *e == Errno::NoMem
        }
        // `brk` refuses by returning the old end.
        (Op::BRK, Ok(end)) => args[0] > *end,
        _ => false,
    };
    if !refused || MEM_REFUSALS.fetch_add(1, Ordering::Relaxed) >= 64 {
        return;
    }
    let m = crate::memory::pmm::stats();
    crate::kprintln!(
        "[mem] pid {} {}: call {}({:#x}, {:#x}, {:#x}, {:#x}, {:#x}) refused: {:?}; free {} MiB of {} MiB",
        p.pid,
        p.name(),
        nr_in,
        args[0],
        args[1],
        args[2],
        args[3],
        args[4],
        r.as_ref().err(),
        m.free_pages * 4 / 1024,
        m.total_pages * 4 / 1024
    );
}

fn report_unsupported(p: &Process, n: u64) {
    let fresh = match REPORTED.get((n / 64) as usize) {
        Some(w) => w.fetch_or(1 << (n % 64), Ordering::Relaxed) & (1 << (n % 64)) == 0,
        None => true,
    };
    if fresh {
        crate::kprintln!(
            "[linux] {} (pid {}): unsupported system call {}",
            p.name(),
            p.pid,
            n
        );
    }
}

fn le64(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}

/// A NUL-terminated path from user memory, made absolute against the
/// process's working directory, with symbolic links resolved (see
/// `fs::resolve`: every check afterwards sees the real path).
fn cpath(p: &Process, addr: u64) -> KResult<String> {
    let base = p.cwd.lock().clone();
    path_from(&base, addr, true)
}

/// Like `cpath`, but a link as the last component is not followed (the
/// call acts on the link itself).
fn lpath(p: &Process, addr: u64) -> KResult<String> {
    let base = p.cwd.lock().clone();
    path_from(&base, addr, false)
}

/// The path at user address `addr`, made absolute against `base`.
fn path_from(base: &str, addr: u64, follow: bool) -> KResult<String> {
    let s = cstring(addr)?;
    if s.is_empty() {
        return Err(Errno::NoEnt);
    }
    let full = if s.starts_with('/') {
        s
    } else {
        alloc::format!("{}/{}", base, s)
    };
    fs::resolve(&full, follow)
}

/// A NUL-terminated string from user memory (at most `MAX_PATH` bytes).
pub(super) fn cstring(addr: u64) -> KResult<String> {
    let mut bytes = alloc::vec::Vec::new();
    let mut at = addr;
    loop {
        // Read up to the next page boundary, so we never touch a page
        // past the end of the string.
        let n = (4096 - (at % 4096) as usize).min(fs::MAX_PATH + 1 - bytes.len());
        let chunk = copy_from_user(at, n)?;
        if let Some(end) = chunk.iter().position(|&c| c == 0) {
            bytes.extend_from_slice(&chunk[..end]);
            break;
        }
        bytes.extend_from_slice(&chunk);
        if bytes.len() > fs::MAX_PATH {
            return Err(Errno::NameTooLong);
        }
        at += n as u64;
    }
    String::from_utf8(bytes).map_err(|_| Errno::Inval)
}

/// Path argument of an `*at` call: relative to `dirfd` (or the working
/// directory), links followed.
fn at_path(p: &Process, dirfd: u64, path: u64) -> KResult<String> {
    at_path_follow(p, dirfd, path, true)
}

/// `at_path`, following a link as the last component only if `follow`.
fn at_path_follow(p: &Process, dirfd: u64, path: u64, follow: bool) -> KResult<String> {
    // The descriptor is an `int`: glibc passes -100 in 32 bits.
    if dirfd as i32 as i64 == AT_FDCWD || copy_from_user(path, 1)?.starts_with(b"/") {
        let base = p.cwd.lock().clone();
        return path_from(&base, path, follow);
    }
    // Relative to a directory descriptor.
    path_from(&dir_path(p, dirfd)?, path, follow)
}

/// Linux `O_*` flags to Sefar OS open flags.
fn open_flags(f: u64) -> u64 {
    let mut o = match f & 3 {
        0 => fl::READ,
        1 => fl::WRITE,
        _ => fl::READ | fl::WRITE,
    };
    if f & 0x40 != 0 {
        o |= fl::CREATE;
    }
    if f & 0x200 != 0 {
        o |= fl::TRUNCATE;
    }
    if f & 0x400 != 0 {
        o |= fl::APPEND;
    }
    o
}

/// readv / writev: an array of `{base, len}` pairs.
fn vectored(p: &Process, fd: u64, iov: u64, n: u64, write: bool) -> KResult<u64> {
    if n > 1024 {
        return Err(Errno::Inval);
    }
    let raw = copy_from_user(iov, n as usize * 16)?;
    let mut total = 0u64;
    for v in raw.as_chunks::<16>().0 {
        let (base, len) = (le64(v, 0), le64(v, 8).min(MAX_IO as u64));
        if len == 0 {
            continue;
        }
        let got = if write {
            sys_write(p, fd, base, len)
        } else {
            sys_read(p, fd, base, len)
        };
        match got {
            Ok(k) => {
                total += k;
                if k < len {
                    break; // short read/write: stop here, like Linux
                }
            }
            Err(e) if total == 0 => return Err(e),
            Err(_) => break,
        }
    }
    Ok(total)
}

/// `O_CLOEXEC` (also `SOCK_CLOEXEC`) in `flags`: mark `fd` close-on-exec.
fn cloexec_flag(p: &Process, fd: u64, flags: u64) {
    if flags & 0x80000 != 0 {
        p.set_cloexec(fd, true);
    }
}

fn pipe(p: &Process, out: u64, flags: u64) -> KResult<u64> {
    check_range(out, 8, true)?;
    let (r, w) = fs::file::pipe();
    let rfd = p.add_fd(r)?;
    let wfd = match p.add_fd(w) {
        Ok(fd) => fd,
        Err(e) => {
            let _ = p.close_fd(rfd);
            return Err(e);
        }
    };
    cloexec_flag(p, rfd, flags);
    cloexec_flag(p, wfd, flags);
    let mut b = [0u8; 8];
    b[..4].copy_from_slice(&(rfd as u32).to_le_bytes());
    b[4..].copy_from_slice(&(wfd as u32).to_le_bytes());
    copy_to_user(out, &b).map(|_| 0)
}

/// `struct stat` (x86-64, 144 bytes) for `path`.
fn stat_path(p: &Process, path: &str, out: u64) -> KResult<u64> {
    p.sandbox.lock().check_read(path)?;
    perm::check(super::fs_uid(p), path, 0)?;
    let (kind, size) = fs::stat(path)?;
    let (owner, mode) = perm::info(path)?;
    let id = fs::file_id(path).unwrap_or((fs::DEV_MEMORY, 0));
    write_stat(out, kind, size, owner, mode, id)?;
    let links = fs::link_count(path);
    if links > 1 {
        copy_to_user(out + 16, &links.to_le_bytes())?; // st_nlink
    }
    Ok(0)
}

/// `id` = (st_dev, st_ino).
fn write_stat(
    out: u64,
    kind: fs::Kind,
    size: u64,
    owner: u32,
    mode: u16,
    id: (u64, u64),
) -> KResult<u64> {
    let ty = match kind {
        fs::Kind::Dir => 0o040000,
        fs::Kind::File => 0o100000,
        fs::Kind::Device(_) => 0o020000,
        fs::Kind::Symlink => 0o120000,
        fs::Kind::Socket => 0o140000,
    };
    // Owner bits, then "others" also for the group (there are no groups).
    let bits = (mode as u32 & 0o700) | (mode as u32 & 7) << 3 | (mode as u32 & 7);
    let mut st = [0u8; 144];
    st[0..8].copy_from_slice(&id.0.to_le_bytes());
    st[8..16].copy_from_slice(&id.1.to_le_bytes());
    st[16..24].copy_from_slice(&1u64.to_le_bytes()); // st_nlink
    st[24..28].copy_from_slice(&(ty | bits).to_le_bytes());
    st[28..32].copy_from_slice(&owner.to_le_bytes());
    st[48..56].copy_from_slice(&size.to_le_bytes());
    st[56..64].copy_from_slice(&4096u64.to_le_bytes()); // st_blksize
    st[64..72].copy_from_slice(&size.div_ceil(512).to_le_bytes()); // st_blocks
    copy_to_user(out, &st).map(|_| 0)
}

/// fstat: files and directories opened by path know their kind and size;
/// everything else (console, pipes, sockets) reports a character device.
fn fstat(p: &Process, fd: u64, out: u64) -> KResult<u64> {
    let f = p.fd(fd)?;
    let (kind, size) = f
        .stat()
        .unwrap_or((fs::Kind::Device(fs::Device::Console), 0));
    // Descriptors without a file behind them (pipes, sockets, the console)
    // get a number of their own, from the open object's address.
    let id = f
        .file_id()
        .unwrap_or((0, Arc::as_ptr(&f) as *const u8 as u64));
    write_stat(out, kind, size, super::uid(p), 0o600, id)
}

fn access(p: &Process, path: &str) -> KResult<u64> {
    p.sandbox.lock().check_read(path)?;
    perm::check(super::fs_uid(p), path, 0)?;
    fs::stat(path).map(|_| 0)
}

const TCGETS: u64 = 0x5401;
const TCSETS: u64 = 0x5402;
const TCSETSW: u64 = 0x5403;
const TCSETSF: u64 = 0x5404;
const TCFLSH: u64 = 0x540B;
const TIOCSCTTY: u64 = 0x540E;
const TIOCGPGRP: u64 = 0x540F;
const TIOCSPGRP: u64 = 0x5410;
const TIOCGWINSZ: u64 = 0x5413;
const TIOCSWINSZ: u64 = 0x5414;
const FIONREAD: u64 = 0x541B;

/// A timeout argument: a `timeval` (`micro`) or a `timespec`, or 0 for no
/// timeout. A part of a microsecond counts as one: no wait ends early.
fn timeout_at(addr: u64, micro: bool) -> KResult<lp::Timeout> {
    if addr == 0 {
        return Ok(None);
    }
    let t = copy_from_user(addr, 16)?;
    Ok(Some(if micro {
        le64(&t, 0)
            .saturating_mul(1_000_000)
            .saturating_add(le64(&t, 8))
    } else {
        timespec_us(&t)
    }))
}

/// A timeout given in milliseconds; negative: none.
fn timeout_ms(ms: i64) -> lp::Timeout {
    u64::try_from(ms).ok().map(|ms| ms.saturating_mul(1000))
}

/// `getrlimit`: open files are limited to the descriptor table, the
/// stack to its mapped size; the rest is unlimited.
fn rlimit(resource: u64, out: u64) -> KResult<u64> {
    const RLIMIT_STACK: u64 = 3;
    const RLIMIT_NOFILE: u64 = 7;
    let v = match resource {
        RLIMIT_NOFILE => process::MAX_FDS as u64,
        RLIMIT_STACK => process::USER_STACK_MAX,
        _ => u64::MAX,
    };
    put_u64s(out, &[v, v]).map(|_| 0)
}

/// `sysinfo`: uptime, memory and process count.
fn sysinfo(out: u64) -> KResult<u64> {
    let st = crate::memory::pmm::stats();
    let mut b = [0u8; 112];
    b[0..8].copy_from_slice(&(time::uptime_ms() / 1000).to_le_bytes());
    b[32..40].copy_from_slice(&(st.total_pages * 4096).to_le_bytes());
    b[40..48].copy_from_slice(&(st.free_pages * 4096).to_le_bytes());
    b[80..82].copy_from_slice(&(process::count() as u16).to_le_bytes());
    b[104..108].copy_from_slice(&1u32.to_le_bytes()); // mem_unit
    copy_to_user(out, &b).map(|_| 0)
}

/// Process group the console delivers keyboard signals to (job control).
static FG_PGRP: AtomicU64 = AtomicU64::new(0);

/// Terminal control on the console: size, termios modes and the
/// foreground process group.
fn ioctl(p: &Process, fd: u64, req: u64, arg: u64) -> KResult<u64> {
    use fs::file::TERMIOS;
    const FIONBIO: u64 = 0x5421;
    let file = p.fd(fd)?;
    if req == FIONBIO {
        let on = u32::from_le_bytes(copy_from_user(arg, 4)?.try_into().unwrap()) != 0;
        file.set_nonblock(on);
        return Ok(0);
    }
    if req == FIONREAD
        && let Some(n) = file.unread()
    {
        return copy_to_user(arg, &(n.min(i32::MAX as usize) as u32).to_le_bytes()).map(|_| 0);
    }
    if req == FIONREAD && file.socket().is_some() {
        return copy_to_user(arg, &(file.ready() as u32).to_le_bytes()).map(|_| 0);
    }
    // Either end of a pseudo-terminal keeps its own settings.
    let pty = crate::pty::of(&file).cloned();
    if !file.is_tty() && pty.is_none() {
        return Err(Errno::NoTty); // a file or pipe: not a terminal
    }
    match req {
        TIOCGWINSZ => {
            let (cols, rows) = match &pty {
                Some(t) => {
                    let (c, r) = t.size();
                    (c as usize, r as usize)
                }
                None => crate::drivers::fbcon::size()
                    .filter(|_| crate::drivers::fbcon::enabled())
                    .unwrap_or((80, 25)),
            };
            let mut ws = [0u8; 8];
            ws[0..2].copy_from_slice(&(rows.min(u16::MAX as usize) as u16).to_le_bytes());
            ws[2..4].copy_from_slice(&(cols.min(u16::MAX as usize) as u16).to_le_bytes());
            copy_to_user(arg, &ws).map(|_| 0)
        }
        TIOCSWINSZ => {
            let b = copy_from_user(arg, 8)?;
            let rows = u16::from_le_bytes([b[0], b[1]]);
            let cols = u16::from_le_bytes([b[2], b[3]]);
            if let Some(t) = &pty {
                t.set_size(cols, rows);
            }
            Ok(0)
        }
        TCGETS => {
            let t = match &pty {
                Some(t) => t.termios(),
                None => *TERMIOS.lock(),
            };
            let mut b = [0u8; 36];
            b[0..4].copy_from_slice(&t.iflag.to_le_bytes());
            b[4..8].copy_from_slice(&t.oflag.to_le_bytes());
            b[8..12].copy_from_slice(&t.cflag.to_le_bytes());
            b[12..16].copy_from_slice(&t.lflag.to_le_bytes());
            b[17..36].copy_from_slice(&t.cc);
            copy_to_user(arg, &b).map(|_| 0)
        }
        TCSETS | TCSETSW | TCSETSF => {
            let b = copy_from_user(arg, 36)?;
            let w = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap());
            let mut t = match &pty {
                Some(t) => t.termios(),
                None => *TERMIOS.lock(),
            };
            t.iflag = w(0);
            t.oflag = w(4);
            t.cflag = w(8);
            t.lflag = w(12);
            t.cc.copy_from_slice(&b[17..36]);
            match &pty {
                Some(x) => x.set_termios(t),
                None => *TERMIOS.lock() = t,
            }
            Ok(0)
        }
        TCFLSH | TIOCSCTTY => Ok(0),
        TIOCGPGRP => {
            let fg = match &pty {
                Some(t) => t.foreground(),
                None => FG_PGRP.load(Ordering::SeqCst),
            };
            let g = match fg {
                0 => p.pgid.load(Ordering::SeqCst),
                g => g,
            };
            copy_to_user(arg, &(g as u32).to_le_bytes()).map(|_| 0)
        }
        TIOCSPGRP => {
            let g = u32::from_le_bytes(copy_from_user(arg, 4)?.try_into().unwrap());
            match &pty {
                Some(t) => t.set_foreground(p.pid, g as u64)?,
                None => {
                    crate::pty::check_foreground(p.pid, g as u64)?;
                    FG_PGRP.store(g as u64, Ordering::SeqCst);
                }
            }
            Ok(0)
        }
        FIONREAD => copy_to_user(arg, &(p.fd(fd)?.ready() as u32).to_le_bytes()).map(|_| 0),
        _ => Err(Errno::Inval),
    }
}

const PROT_EXEC: u64 = 4;
const MAP_FIXED: u64 = 0x10;
const MAP_ANONYMOUS: u64 = 0x20;
/// Native programs only: memory for compiled code (`Process::mmap_jit`).
const MAP_JIT: u64 = 0x4000_0000;

/// `mmap`: anonymous memory, or a private copy of part of a file (shared
/// memory regions are mapped shared, whole). See `Process::mmap_posix`.
fn mmap(
    p: &Process,
    addr: u64,
    len: u64,
    prot: u64,
    flags: u64,
    fd: u64,
    off: u64,
) -> KResult<u64> {
    const MAP_FIXED_NOREPLACE: u64 = 0x10_0000;
    if !off.is_multiple_of(4096) {
        return Err(Errno::Inval);
    }
    let fixed = flags & (MAP_FIXED | MAP_FIXED_NOREPLACE) != 0;
    // NOREPLACE never replaces a mapping: Linux answers EEXIST, and the
    // caller then asks elsewhere.
    if flags & MAP_FIXED == 0 && flags & MAP_FIXED_NOREPLACE != 0 && !p.mmap_range_free(addr, len) {
        return Err(Errno::Exist);
    }
    if flags & MAP_JIT != 0 && !p.is_linux() {
        if fixed || flags & MAP_ANONYMOUS == 0 {
            return Err(Errno::Inval);
        }
        return p.mmap_jit(len, prot);
    }
    if flags & MAP_ANONYMOUS != 0 {
        return p.mmap_posix(addr, len, prot, fixed, None);
    }
    let f = p.fd(fd)?;
    if f.clone().shm().is_some() {
        if fixed || prot & PROT_EXEC != 0 {
            return Err(Errno::Inval);
        }
        if f.access_mode() == 0 && prot & 2 != 0 {
            return Err(Errno::Acces);
        }
        return p.mmap_file(f).map(|(a, _)| a);
    }
    let start = p.mmap_posix(addr, len, prot, fixed, Some((&f, off)))?;
    p.note_mapped(start, len, off, fd);
    Ok(start)
}

const ARCH_SET_FS: u64 = 0x1002;
const ARCH_GET_FS: u64 = 0x1003;

/// Thread-local storage: musl points FS at its thread block.
pub(super) fn arch_prctl(code: u64, addr: u64) -> KResult<u64> {
    match code {
        ARCH_SET_FS if addr < USER_END => {
            sched::set_fs_base(addr);
            Ok(0)
        }
        ARCH_GET_FS => put_u64s(addr, &[sched::fs_base()]).map(|_| 0),
        _ => Err(Errno::Inval),
    }
}

/// `struct statfs` for the file system holding `path`: the disk's FAT
/// volume and the data volume with their real size and free space, else
/// sizes from free memory (the memory tree).
fn statfs(path: &str, out: u64) -> KResult<u64> {
    const TMPFS_MAGIC: u64 = 0x0102_1994;
    const MSDOS_MAGIC: u64 = 0x4d44;
    const EXT2_MAGIC: u64 = 0xef53;
    let m = crate::memory::pmm::stats();
    let under = |d: &str| {
        path.strip_prefix(d)
            .is_some_and(|r| r.is_empty() || r.starts_with('/'))
    };
    let magic = match (under("/disk"), under("/data")) {
        (true, _) => MSDOS_MAGIC,
        (_, true) => EXT2_MAGIC,
        _ => TMPFS_MAGIC,
    };
    let real = if magic == TMPFS_MAGIC {
        None
    } else {
        fs::space(path)
    };
    let (bsize, blocks, free) = real.unwrap_or((4096, m.total_pages, m.free_pages));
    let w = [
        magic, bsize,  // f_bsize
        blocks, // f_blocks
        free,   // f_bfree
        free,   // f_bavail
        0,      // f_files
        0,      // f_ffree
        0,      // f_fsid
        255,    // f_namelen
        bsize,  // f_frsize
        0,      // f_flags
        0, 0, 0, 0,
    ];
    put_u64s(out, &w).map(|_| 0)
}

fn timespec_us(t: &[u8]) -> u64 {
    le64(t, 0)
        .saturating_mul(1_000_000)
        .saturating_add(le64(t, 8).div_ceil(1000))
}

/// Sleep `us`, at most a tick at a time so that a signal (Ctrl+C) ends it.
fn sleep_for(p: &Process, us: u64) -> KResult<u64> {
    let end = p.clock_us().saturating_add(us);
    while p.clock_us() < end {
        crate::process::check_interrupt()?;
        sched::sleep_until(sched::next_look(Some(p.wait_end(end))));
    }
    Ok(0)
}

/// `struct utsname`: six fields of 65 bytes.
fn uname(out: u64, linux: bool) -> KResult<u64> {
    let host = crate::config::get("hostname").unwrap_or_else(|| "sefar".into());
    let fields = [
        if linux { "Linux" } else { "Sefar" },
        host.as_str(),
        if linux {
            "5.15.0-sefar"
        } else {
            env!("CARGO_PKG_VERSION")
        },
        concat!("Sefar OS ", env!("CARGO_PKG_VERSION")),
        "x86_64",
        "(none)",
    ];
    let mut u = [0u8; 65 * 6];
    for (i, f) in fields.iter().enumerate() {
        let b = f.as_bytes();
        let n = b.len().min(64);
        u[i * 65..i * 65 + n].copy_from_slice(&b[..n]);
    }
    copy_to_user(out, &u).map(|_| 0)
}

/// open/openat: like the native open; a directory becomes a [`Dir`] so
/// that `getdents64` can list it.
fn open(p: &Process, path: String, flags: u64) -> KResult<u64> {
    const O_DIRECTORY: u64 = 0x10000;
    const O_PATH: u64 = 0o10000000;
    // Lock files and mkstemp count on it: of several programs that make the
    // same new file, one gets it (`open_or_make` looks and makes in turns).
    let new = flags & O_CREAT_EXCL == O_CREAT_EXCL && flags & O_PATH == 0;
    if new {
        p.sandbox.lock().check_read(&path)?;
        if fs::stat(&path).is_ok() {
            return Err(Errno::Exist);
        }
    }
    let is_dir = matches!(fs::stat(&path), Ok((fs::Kind::Dir, _)));
    // O_PATH: only a handle on the name (glibc uses it to look at a
    // symbolic link itself); nothing can be read or written through it.
    if flags & O_PATH != 0 && !is_dir {
        p.sandbox.lock().check_read(&path)?;
        perm::check(super::fs_uid(p), &path, 0)?;
        let (kind, size) = fs::stat(&path)?;
        return p.add_fd(Arc::new(PathFd {
            kind,
            size,
            id: fs::file_id(&path).ok(),
            path,
        }));
    }
    if flags & O_DIRECTORY != 0 && !is_dir {
        return Err(Errno::NotDir);
    }
    if !is_dir {
        // The path is kept to name the file's mappings in crash reports.
        let fd = open_or_make(p, path.clone(), open_flags(flags), new)?;
        p.note_opened(fd, &path);
        return Ok(fd);
    }
    if flags & 3 != 0 {
        return Err(Errno::IsDir); // directories cannot be written
    }
    p.sandbox.lock().check_read(&path)?;
    perm::check(super::fs_uid(p), &path, perm::R)?;
    let mut entries = alloc::vec![(".".into(), fs::Kind::Dir), ("..".into(), fs::Kind::Dir)];
    entries.extend(
        fs::readdir(&path)?
            .into_iter()
            .filter(|(n, _)| n != "." && n != ".."),
    );
    p.add_fd(Arc::new(Dir {
        path,
        entries,
        next: crate::sync::SpinLock::new(0),
    }))
}

/// An `O_PATH` descriptor of something that is not a directory.
struct PathFd {
    path: String,
    kind: fs::Kind,
    size: u64,
    id: Option<(u64, u64)>,
}

impl fs::file::FileObj for PathFd {
    fn opened_path(&self) -> Option<&str> {
        Some(&self.path)
    }
    fn read(&self, _buf: &mut [u8]) -> KResult<usize> {
        Err(Errno::BadF)
    }
    fn write(&self, _data: &[u8]) -> KResult<usize> {
        Err(Errno::BadF)
    }
    fn stat(&self) -> Option<(fs::Kind, u64)> {
        Some((self.kind, self.size))
    }
    fn file_id(&self) -> Option<(u64, u64)> {
        self.id
    }
}

/// The path of directory descriptor `fd` (`ENOTDIR` for other files).
fn dir_path(p: &Process, fd: u64) -> KResult<String> {
    let f = p.fd(fd)?;
    f.as_any()
        .and_then(|a| a.downcast_ref::<Dir>())
        .map(|d| d.path.clone())
        .ok_or(Errno::NotDir)
}

/// A directory opened by a Linux program: a snapshot of its entries, with
/// the entry index as the position, and its path (for `openat` and
/// friends relative to it, and `fchdir`).
struct Dir {
    path: String,
    entries: alloc::vec::Vec<(String, fs::Kind)>,
    next: crate::sync::SpinLock<usize>,
}

impl fs::file::FileObj for Dir {
    fn opened_path(&self) -> Option<&str> {
        Some(&self.path)
    }
    fn file_id(&self) -> Option<(u64, u64)> {
        fs::file_id(&self.path).ok()
    }
    fn as_any(&self) -> Option<&dyn core::any::Any> {
        Some(self)
    }
    fn read(&self, _: &mut [u8]) -> KResult<usize> {
        Err(Errno::IsDir)
    }
    fn write(&self, _: &[u8]) -> KResult<usize> {
        Err(Errno::IsDir)
    }
    fn stat(&self) -> Option<(fs::Kind, u64)> {
        Some((fs::Kind::Dir, 0))
    }
    fn seek(&self, off: i64, whence: u32) -> KResult<u64> {
        let mut next = self.next.lock();
        let new = fs::file::seek_to(*next as u64, self.entries.len() as u64, off, whence)?;
        *next = new as usize;
        Ok(new)
    }
    fn dir_entries(&self) -> Option<alloc::vec::Vec<(String, fs::Kind)>> {
        Some(self.entries.clone())
    }
}

/// getdents64: `struct linux_dirent64` records (inode, next offset,
/// length, type, NUL-terminated name), each padded to 8 bytes.
fn getdents64(p: &Process, fd: u64, buf: u64, len: u64) -> KResult<u64> {
    let f = p.fd(fd)?;
    let entries = f.dir_entries().ok_or(Errno::NotDir)?;
    let mut i = f.seek(0, 1)? as usize;
    let mut out = alloc::vec::Vec::new();
    while let Some((name, kind)) = entries.get(i) {
        let reclen = (19 + name.len() + 1).next_multiple_of(8);
        if out.len() + reclen > len as usize {
            break;
        }
        let ty: u8 = match kind {
            fs::Kind::Dir => 4,
            fs::Kind::File => 8,
            fs::Kind::Device(_) => 2,
            fs::Kind::Symlink => 10,
            fs::Kind::Socket => 12,
        };
        let mut rec = alloc::vec![0u8; reclen];
        rec[0..8].copy_from_slice(&(i as u64 + 1).to_le_bytes());
        rec[8..16].copy_from_slice(&(i as u64 + 1).to_le_bytes());
        rec[16..18].copy_from_slice(&(reclen as u16).to_le_bytes());
        rec[18] = ty;
        rec[19..19 + name.len()].copy_from_slice(name.as_bytes());
        out.extend_from_slice(&rec);
        i += 1;
    }
    if out.is_empty() && i < entries.len() {
        return Err(Errno::Inval); // buffer too small for one entry
    }
    f.seek(i as i64, 0)?;
    copy_to_user(buf, &out).map(|_| out.len() as u64)
}

/// pread64 / pwrite64: at offset `off`, then back to the old position.
fn positioned(p: &Process, fd: u64, buf: u64, len: u64, off: i64, write: bool) -> KResult<u64> {
    let f = p.fd(fd)?;
    let saved = f.seek(0, 1)?;
    f.seek(off, 0)?;
    let r = if write {
        sys_write(p, fd, buf, len)
    } else {
        sys_read(p, fd, buf, len)
    };
    f.seek(saved as i64, 0)?;
    r
}

/// `sendfile(out, in, offset, count)`: copy from one descriptor to
/// another through a kernel buffer. With `offset`, `in` is read from there
/// and its own position is left alone; `*offset` is advanced.
fn sendfile(p: &Process, out: u64, inp: u64, off_ptr: u64, count: u64) -> KResult<u64> {
    let (src, dst) = (p.fd(inp)?, p.fd(out)?);
    let saved = if off_ptr != 0 {
        let off = u64::from_le_bytes(copy_from_user(off_ptr, 8)?[..].try_into().unwrap());
        let saved = src.seek(0, 1)?;
        src.seek(off as i64, 0)?;
        Some((saved, off))
    } else {
        None
    };
    let mut buf = alloc::vec![0u8; 64 * 1024];
    let mut done = 0u64;
    let mut result = Ok(());
    while done < count {
        let want = ((count - done) as usize).min(buf.len());
        let n = match src.read(&mut buf[..want]) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => {
                result = Err(e);
                break;
            }
        };
        match dst.write(&buf[..n]) {
            Ok(w) => {
                done += w as u64;
                if w < n {
                    break;
                }
            }
            Err(e) => {
                result = Err(e);
                break;
            }
        }
    }
    if let Some((saved, off)) = saved {
        src.seek(saved as i64, 0)?;
        copy_to_user(off_ptr, &(off + done).to_le_bytes())?;
    }
    match result {
        Err(e) if done == 0 => Err(e),
        _ => Ok(done),
    }
}

/// fcntl: descriptor flags are accepted; POSIX record locks always
/// succeed (no two programs share a database yet); F_GETLK says
/// "unlocked".
fn fcntl(p: &Process, fd: u64, cmd: u64, arg: u64) -> KResult<u64> {
    const F_DUPFD: u64 = 0;
    const F_GETFD: u64 = 1;
    const F_SETFD: u64 = 2;
    const F_GETFL: u64 = 3;
    const F_SETFL: u64 = 4;
    const F_GETLK: u64 = 5;
    const F_DUPFD_CLOEXEC: u64 = 1030;
    const SEFAR_DUP_READ_ONLY: u64 = 0x5346;
    const O_NONBLOCK: u64 = 0x800;
    let f = p.fd(fd)?;
    match cmd {
        SEFAR_DUP_READ_ONLY if !p.is_linux() => {
            let (_, size) = f.stat().ok_or(Errno::Inval)?;
            let frames = f.shm().ok_or(Errno::Inval)?;
            if size.div_ceil(4096) != frames.frames.len() as u64 {
                return Err(Errno::Inval);
            }
            let view = Arc::new(crate::shm::ReadOnlyRegion(frames, size));
            p.add_fd(view).inspect(|&n| p.set_cloexec(n, true))
        }
        F_DUPFD => p.add_fd_from(f, arg),
        F_DUPFD_CLOEXEC => p.add_fd_from(f, arg).inspect(|&n| p.set_cloexec(n, true)),
        F_GETFD => Ok(p.is_cloexec(fd) as u64),
        F_SETFD => {
            p.set_cloexec(fd, arg & 1 != 0);
            Ok(0)
        }
        F_GETFL => {
            let nb = f.is_nonblock();
            Ok(f.access_mode() | if nb { O_NONBLOCK } else { 0 })
        }
        F_SETFL => {
            f.set_nonblock(arg & O_NONBLOCK != 0);
            Ok(0)
        }
        F_GETLK => copy_to_user(arg, &2u16.to_le_bytes()).map(|_| 0), // F_UNLCK
        _ => Ok(0),
    }
}
