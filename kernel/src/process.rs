// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Processes: a user address space, open files, and the threads running in
//! it. Linux programs may also `fork` (copy-on-write), `execve` another
//! program in place, and receive signals.

use crate::elf;
use crate::errno::{Errno, KResult};
use crate::fs::file::{self, FileRef};
use crate::memory::vmm::{AddressSpace, MapError, flags};
use crate::memory::{PAGE_SIZE, align_down, phys_to_virt, pmm};
use crate::sched::{self, ThreadId};
use crate::sync::SpinLock;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};

pub type Pid = u64;

/// Where flat test programs are loaded and where the user stack ends.
#[cfg_attr(not(feature = "ktest"), allow(dead_code))]
pub const USER_CODE_BASE: u64 = 0x40_0000;
pub const USER_STACK_TOP: u64 = 0x7fff_ffff_f000;
pub const USER_STACK_PAGES: u64 = 16;
/// The stack may grow to this size (mapped on first touch), like Linux's
/// default 8 MiB limit.
pub const USER_STACK_MAX: u64 = 8 << 20;
/// Descriptors per process (Linux's usual soft limit; Firefox needs more
/// than a hundred).
pub const MAX_FDS: usize = 1024;
/// Anonymous memory region and framebuffer window in every process.
/// Physical pages user allocations must leave free for the kernel.
pub const KERNEL_RESERVE_PAGES: u64 = 2048;
pub const MMAP_BASE: u64 = 0x1000_0000_0000;
/// Size of a process's anonymous memory window.
/// Addresses only: pages are taken when mapped. Places are handed out in
/// order and not reused, so programs that map and unmap a lot (GTK, which
/// also reserves 128 MiB per thread for glibc's malloc) need a wide window;
/// 1 GiB ran out under GTK. It ends below the framebuffer's place.
pub const MMAP_SIZE: u64 = 0x800_0000_0000; // 8 TiB
/// ASLR: the stack top moves down by up to 2^16 pages (256 MiB) plus a
/// random 16-byte-aligned offset inside the page; the mmap window starts
/// up to 2^20 pages (4 GiB) above `MMAP_BASE`. Fresh for every process.
const STACK_RANDOM_PAGES: u64 = 1 << 16;
const MMAP_RANDOM_PAGES: u64 = 1 << 20;
pub const FB_USER_BASE: u64 = 0x2000_0000_0000;
const _: () = assert!(MMAP_BASE + MMAP_RANDOM_PAGES * 4096 + MMAP_SIZE <= FB_USER_BASE);
const MAX_ARGS: usize = 64;
const MAX_ARG_BYTES: usize = 4096;

/// Capability bits (kernel-enforced least privilege). A process can only
/// ever drop capabilities; children inherit the parent's sandbox.
pub mod cap {
    pub const FS_WRITE: u64 = 1;
    pub const NET: u64 = 2;
    pub const SPAWN: u64 = 4;
    pub const DISPLAY: u64 = 8;
    pub const ALL: u64 = 0xF;
}

#[derive(Clone, Debug)]
pub struct Sandbox {
    pub caps: u64,
    /// Directories writes are confined to; `None` = anywhere.
    pub write_roots: Option<Vec<Vec<String>>>,
    /// Files the process may read are confined to these directories (and
    /// files); `None` = anywhere. For programs that handle what strangers
    /// send (a web page's process): what is already open stays usable.
    pub read_roots: Option<Vec<Vec<String>>>,
    /// User id (0 = root). Inherited; only root may change it (`setuid`).
    pub uid: u32,
    /// Files are checked as this user instead of `uid` (the `fs_as` system
    /// call; root only, for the desktop's Files acting for the person who
    /// logged in). Never inherited: a new process starts without it.
    pub fs_as: Option<u32>,
    /// Programs this process starts run as this user, writing only under
    /// these directories (the `spawn_as` system call; root only, for the
    /// desktop starting the terminal and apps for the person logged in).
    /// Never inherited.
    pub spawn_as: Option<(u32, Vec<Vec<String>>)>,
    /// A display driver the kernel started from a package signed with the
    /// Sefar OS key (`gfx::driver_start`): the one card (bus/device/function)
    /// it may claim. Never inherited.
    pub driver_for: Option<u16>,
    /// The sound service the kernel started from a package signed with the
    /// Sefar OS key: it alone writes to the sound card's stream
    /// (`AUDIO_WRITE`). Never inherited.
    pub audio: bool,
    /// The program may make code while it runs, in the region of `mmap_jit`
    /// (still never writable and executable at once). Given to a worker by
    /// the program that starts it, and never inherited.
    pub jit: bool,
    /// Of the programs with `read_roots`, one that may ask the graphics card
    /// for drawings: the worker that draws for web pages and reaches nothing
    /// else, and an installed app. Given and lost as `jit`, and never
    /// together with it.
    pub card: bool,
}

/// Files only root may read or change (password hashes, system settings,
/// the user list). Paths are compared after normalisation and ignoring
/// case, since FAT names are case-insensitive (`/disk/SHADOW` is the same file).
const ROOT_ONLY: [&[&str]; 11] = [
    &["disk", "admins"],
    &["disk", "admins.new"],
    &["disk", "agents.db"],
    &["disk", "shadow"],
    &["disk", "shadow.new"],
    &["disk", "passwd"],
    &["disk", "passwd.new"],
    &["disk", "system.cfg"],
    &["disk", "system.cfg.new"],
    &["disk", "system.cfg.old"],
    &["disk", "perms"],
];
/// Of those, the ones others may not even read.
const ROOT_READ_ONLY: [&[&str]; 2] = [&["disk", "shadow"], &["disk", "shadow.new"]];

/// Secrets for the system's own programs (the assistant's API key): no
/// sandboxed process (an agent, or anything it runs) may read, list or
/// change anything here. Unsandboxed programs read them at start-up,
/// before entering their sandbox.
const SECRETS: &[&str] = &["disk", "secrets"];

/// Is `path` /disk/secrets or inside it? (Ignoring case, as on FAT.)
pub fn is_secret(path: &str) -> bool {
    let Ok(c) = crate::fs::components(path) else {
        return true; // unreadable paths: refuse rather than guess
    };
    c.len() >= SECRETS.len()
        && SECRETS
            .iter()
            .zip(&c)
            .all(|(a, b)| a.eq_ignore_ascii_case(b))
}

fn matches_any(path: &str, list: &[&[&str]]) -> bool {
    let Ok(c) = crate::fs::components(path) else {
        return false;
    };
    list.iter()
        .any(|l| l.len() == c.len() && l.iter().zip(&c).all(|(a, b)| a.eq_ignore_ascii_case(b)))
}

impl Sandbox {
    pub const fn unrestricted() -> Self {
        Self {
            caps: cap::ALL,
            write_roots: None,
            read_roots: None,
            uid: 0,
            fs_as: None,
            spawn_as: None,
            driver_for: None,
            audio: false,
            jit: false,
            card: false,
        }
    }

    /// The user file permissions are checked as.
    pub fn file_uid(&self) -> u32 {
        self.fs_as.unwrap_or(self.uid)
    }

    /// Root and not sandboxed: may manage the machine (power, any process).
    pub fn is_admin(&self) -> bool {
        self.uid == 0 && !self.is_sandboxed()
    }

    /// Is this process confined (capabilities dropped or writes confined)?
    pub fn is_sandboxed(&self) -> bool {
        self.caps != cap::ALL || self.write_roots.is_some() || self.read_roots.is_some()
    }

    /// login and spawn_as confine a person's writes to their home and tmp.
    /// This exception applies only to interactive session operations. Never
    /// use it to grant administrative rights or bypass filesystem checks.
    pub fn session_access(&self) -> bool {
        self.is_admin()
            || (self.uid != 0
                && !crate::agents::is_agent(self.uid)
                && self.caps == cap::ALL
                && self.read_roots.is_none())
    }

    /// May the process read `path`? (Only a few root-only files, and the
    /// secrets for sandboxed processes, are hidden.)
    pub fn check_read(&self, path: &str) -> KResult<()> {
        if (self.file_uid() != 0 && matches_any(path, &ROOT_READ_ONLY))
            || (self.is_sandboxed() && is_secret(path))
        {
            return Err(Errno::Acces);
        }
        let Some(roots) = &self.read_roots else {
            return Ok(());
        };
        let comps = crate::fs::components(path)?;
        let under =
            |r: &Vec<String>| comps.len() >= r.len() && r.iter().zip(&comps).all(|(a, b)| a == b);
        // What it is told about itself (/proc/<its pid>) is not a file of
        // anyone's: the C library asks there for the paths of its own files.
        let itself = || {
            comps.len() > 1
                && comps[0] == "proc"
                && crate::sched::current_process()
                    .is_some_and(|p| comps[1] == alloc::format!("{}", p.pid))
        };
        if roots.iter().any(under) || itself() {
            Ok(())
        } else {
            Err(Errno::Acces)
        }
    }

    pub fn require(&self, c: u64) -> KResult<()> {
        if self.caps & c == c {
            Ok(())
        } else {
            Err(Errno::Acces)
        }
    }

    /// May the process create, change or delete `path`?
    pub fn check_write(&self, path: &str) -> KResult<()> {
        self.require(cap::FS_WRITE)?;
        if (self.file_uid() != 0 && matches_any(path, &ROOT_ONLY))
            || (self.is_sandboxed() && is_secret(path))
        {
            return Err(Errno::Acces);
        }
        let Some(roots) = &self.write_roots else {
            return Ok(());
        };
        let comps = crate::fs::components(path)?;
        let inside = roots
            .iter()
            // Inside a root, or the root itself when it is a file that is there (the
            // Wayland socket; its owner and mode still decide), never a
            // folder given as a root.
            .any(|r| {
                r.iter().zip(&comps).all(|(a, b)| a == b)
                    && (comps.len() > r.len()
                        || (comps.len() == r.len()
                            && matches!(crate::fs::stat(path),
                                Ok((k, _)) if k != crate::fs::Kind::Dir)))
            });
        // Outside its folders, an agent may still write where the person
        // gave it a permit that has not run out (step 10).
        if inside
            || (self.read_roots.is_none() && crate::consent::write_permitted(self.uid, &comps))
        {
            Ok(())
        } else {
            Err(Errno::Acces)
        }
    }

    /// Narrow the sandbox: drop capabilities and/or confine writes to
    /// `roots`, each of which must lie inside the current roots.
    pub fn restrict(&mut self, keep: u64, roots: Option<Vec<Vec<String>>>) -> KResult<()> {
        if let (Some(new), Some(cur)) = (&roots, &self.write_roots) {
            let ok = new.iter().all(|n| {
                cur.iter()
                    .any(|c| n.len() >= c.len() && c.iter().zip(n).all(|(a, b)| a == b))
            });
            if !ok {
                return Err(Errno::Acces);
            }
        }
        self.caps &= keep;
        if roots.is_some() {
            self.write_roots = roots;
        }
        Ok(())
    }
}

/// Exit code for a process killed by CPU exception `vector`.
pub const fn killed_by(vector: u8) -> i64 {
    -1000 - vector as i64
}

/// One signal disposition (Linux `struct sigaction`).
#[derive(Clone, Copy, Default, Debug)]
pub struct SigAction {
    pub handler: u64,
    pub flags: u64,
    pub restorer: u64,
    pub mask: u64,
}

/// Where a pending signal came from, for the handler's `siginfo`
/// (`si_code`, `si_pid`, `si_uid`).
#[derive(Clone, Copy, Default, Debug)]
pub struct SigSource {
    pub code: i32,
    pub pid: u32,
    pub uid: u32,
}

/// `si_code` values (Linux `asm-generic/siginfo.h`).
pub const SI_USER: i32 = 0;
pub const SI_KERNEL: i32 = 0x80;
pub const SI_TKILL: i32 = -6;

impl SigSource {
    pub const KERNEL: Self = Self {
        code: SI_KERNEL,
        pid: 0,
        uid: 0,
    };
}

/// A thread's alternate signal stack (`sigaltstack`); size 0 = none.
#[derive(Clone, Copy, Default, Debug)]
pub struct AltStack {
    pub sp: u64,
    pub size: u64,
    /// `SS_AUTODISARM`: disabled while a handler runs on it.
    pub autodisarm: bool,
}

impl AltStack {
    /// Is `sp` on this stack? (It grows down from `sp + size`.)
    pub fn on(&self, sp: u64) -> bool {
        !self.autodisarm && sp > self.sp && sp - self.sp <= self.size
    }
}

/// Signal state of one thread, as Linux keeps it per task: its blocked
/// mask, signals sent to it alone (`tgkill`), its alternate stack.
#[derive(Clone, Copy, Debug)]
pub struct ThreadSignals {
    pub mask: u64,
    pub pending: u64,
    pub src: [SigSource; 65],
    pub alt: AltStack,
    /// Mask to restore once a handler returns (`rt_sigsuspend` waits
    /// with a temporary one).
    pub saved_mask: Option<u64>,
}

impl Default for ThreadSignals {
    fn default() -> Self {
        Self {
            mask: 0,
            pending: 0,
            src: [SigSource::default(); 65],
            alt: AltStack::default(),
            saved_mask: None,
        }
    }
}

impl ThreadSignals {
    /// A new thread or forked child: the creator's mask (and for a fork,
    /// its alternate stack); nothing pending.
    pub fn inherit(from: &ThreadSignals, keep_alt: bool) -> Self {
        Self {
            mask: from.mask,
            alt: if keep_alt {
                from.alt
            } else {
                AltStack::default()
            },
            ..Self::default()
        }
    }
}

/// Signal state of a process: dispositions and signals sent to the whole
/// process (shared by its threads), then each thread's own state
/// (bit `n` = signal `n`).
#[derive(Clone)]
pub struct Signals {
    pub actions: [SigAction; 65],
    pub pending: u64,
    pub src: [SigSource; 65],
    pub threads: BTreeMap<ThreadId, ThreadSignals>,
}

impl Default for Signals {
    fn default() -> Self {
        Self {
            actions: [SigAction::default(); 65],
            pending: 0,
            src: [SigSource::default(); 65],
            threads: BTreeMap::new(),
        }
    }
}

impl Signals {
    /// The state of thread `tid` (created on first use).
    pub fn thread(&mut self, tid: ThreadId) -> &mut ThreadSignals {
        self.threads.entry(tid).or_default()
    }

    /// Signals thread `tid` could take now (pending and not blocked).
    pub fn deliverable(&self, tid: ThreadId) -> u64 {
        let (own, mask) = self
            .threads
            .get(&tid)
            .map_or((0, 0), |t| (t.pending, t.mask));
        (self.pending | own) & !mask
    }

    /// Take the next signal for `tid`: its own first, then the
    /// process's, lowest number first (as Linux `dequeue_signal`).
    pub fn dequeue(&mut self, tid: ThreadId) -> Option<(u64, SigSource)> {
        let t = self.thread(tid);
        let own = t.pending & !t.mask;
        if own != 0 {
            let n = own.trailing_zeros() as u64;
            t.pending &= !(1 << n);
            return Some((n, t.src[n as usize]));
        }
        let mask = t.mask;
        let shared = self.pending & !mask;
        if shared != 0 {
            let n = shared.trailing_zeros() as u64;
            self.pending &= !(1 << n);
            return Some((n, self.src[n as usize]));
        }
        None
    }

    /// Would signal `n` do nothing (ignored, or ignored by default)?
    pub fn ignores(&self, n: u64) -> bool {
        let a = self.actions[n as usize];
        a.handler == sig::SIG_IGN || (a.handler == sig::SIG_DFL && sig::ignored_by_default(n))
    }
}

pub mod sig {
    pub const SIGHUP: u64 = 1;
    pub const SIGINT: u64 = 2;
    pub const SIGQUIT: u64 = 3;
    pub const SIGILL: u64 = 4;
    pub const SIGBUS: u64 = 7;
    pub const SIGFPE: u64 = 8;
    pub const SIGKILL: u64 = 9;
    pub const SIGSEGV: u64 = 11;
    pub const SIGPIPE: u64 = 13;
    pub const SIGCHLD: u64 = 17;
    pub const SIGSTOP: u64 = 19;
    pub const SIGWINCH: u64 = 28;
    pub const SIG_DFL: u64 = 0;
    pub const SIG_IGN: u64 = 1;

    /// Signals whose default action is to do nothing (no job control yet,
    /// so the stop signals are ignored too).
    pub fn ignored_by_default(n: u64) -> bool {
        matches!(n, 17 | 18 | 19 | 20 | 21 | 22 | 23 | 28)
    }
}

/// The last system calls of a Linux program that failed (the common,
/// harmless answers left out), shown once if it dies badly: a crash or an
/// error exit. Firefox's "out of memory" message names no call; this does.
pub struct FailLog {
    calls: [(u64, [u64; 4], crate::errno::Errno); FailLog::LEN],
    count: usize,
    shown: bool,
}

impl FailLog {
    const LEN: usize = 16;

    const fn new() -> Self {
        Self {
            calls: [(0, [0; 4], crate::errno::Errno::Io); FailLog::LEN],
            count: 0,
            shown: false,
        }
    }

    pub fn push(&mut self, nr: u64, args: [u64; 4], e: crate::errno::Errno) {
        use crate::errno::Errno::*;
        // Answers programs expect all the time: not why they die.
        if matches!(e, Again | TimedOut | Intr | NoEnt | NotDir | Exist) {
            return;
        }
        self.calls[self.count % Self::LEN] = (nr, args, e);
        self.count += 1;
    }
}

/// Print `p`'s last failed calls (once a process).
pub fn report_failures(p: &Process, why: &str) {
    let mut f = p.fails.lock();
    if f.shown || f.count == 0 {
        return;
    }
    f.shown = true;
    let n = f.count.min(FailLog::LEN);
    crate::kprintln!(
        "[fail] pid {} {} ({}): its last {} failed calls, oldest first:",
        p.pid,
        p.name(),
        why,
        n
    );
    for k in f.count - n..f.count {
        let (nr, a, e) = f.calls[k % FailLog::LEN];
        crate::kprintln!(
            "[fail]   {}({:#x}, {:#x}, {:#x}, {:#x}) = {:?}",
            nr,
            a[0],
            a[1],
            a[2],
            a[3],
            e
        );
    }
}

pub struct Process {
    pub pid: Pid,
    /// Program name (changes on `execve`).
    name: SpinLock<String>,
    /// Failed system calls, for [`report_failures`].
    pub fails: SpinLock<FailLog>,
    pub space: SpinLock<AddressSpace>,
    /// Shared regions mapped into `space` (declared after it, so the page
    /// tables are gone before the frames can be freed).
    /// Shared regions mapped here: (start, length, region). Kept until the
    /// whole mapping is unmapped, so the frames outlive every page table
    /// entry that points at them.
    shm_maps: SpinLock<Vec<(u64, u64, Arc<crate::shm::Shm>)>>,
    /// Which file is mapped where, for crash reports (kept inside the
    /// kernel: /proc/<pid>/maps does not show it).
    named: SpinLock<Vec<Named>>,
    /// The paths of files a Linux program opened, by descriptor, for
    /// naming their mappings (only while that same file is behind it).
    opened: SpinLock<BTreeMap<u64, OpenedName>>,
    /// Its threads' last fault: what, at which instruction, which address.
    last_fault: SpinLock<Option<(&'static str, u64, u64)>>,
    /// Physical address of `space`'s top table (replaced by `execve`).
    pml4: AtomicU64,
    /// The same of its writing view, once it has one (`mmap_jit`), else 0.
    twin: AtomicU64,
    /// Next free address for compiled code; 0 before the first.
    jit_next: AtomicU64,
    pub fds: SpinLock<Vec<Option<FileRef>>>,
    tid: AtomicU64,
    exit_code: AtomicI64,
    /// Next free address for anonymous memory (`mmap_anon`).
    pub mmap_next: AtomicU64,
    /// End of this process's (randomly placed) anonymous memory window.
    mmap_end: AtomicU64,
    pub sandbox: SpinLock<Sandbox>,
    /// Parent process (0 = started by the kernel, e.g. init).
    pub ppid: AtomicU64,
    /// Set by `kill`; the process exits at the next safe point.
    pub killed: core::sync::atomic::AtomicBool,
    /// Extra threads started with `thread_spawn` (the main thread is `tid`).
    pub threads: SpinLock<Vec<ThreadId>>,
    /// Set once by the first `exit` of any thread; keeps that exit code.
    exiting: core::sync::atomic::AtomicBool,
    /// A Linux program (no "Sefar" ELF note): Linux system calls.
    pub linux: AtomicBool,
    /// Linux `brk` heap: (start, current end, end of mapped pages).
    pub brk: SpinLock<(u64, u64, u64)>,
    /// Working directory (absolute, normalised).
    pub cwd: SpinLock<String>,
    /// Descriptors closed by `execve` (bit `fd`).
    /// Close-on-exec, one bit per descriptor.
    pub cloexec: SpinLock<[u64; MAX_FDS / 64]>,
    pub signals: SpinLock<Signals>,
    /// Process group and session (Linux shells use them for job control).
    pub pgid: AtomicU64,
    pub sid: AtomicU64,
    /// Its parent exited: nobody will wait for it, so it removes itself.
    orphan: AtomicBool,
    /// Exit cleanup has reached the point where an orphan may be unlinked.
    ready_to_reap: AtomicBool,
    /// Per thread: address to clear and wake when the thread exits
    /// (`set_tid_address`, `CLONE_CHILD_CLEARTID`).
    pub clear_tid: SpinLock<BTreeMap<ThreadId, u64>>,
    /// The program's path and its arguments (NUL after each), for
    /// `/proc/<pid>/exe` and `cmdline`.
    pub cmd: SpinLock<(String, Vec<u8>)>,
    /// When it started (ms since boot).
    pub started: u64,
    /// Timer ticks its threads were found running at, on any CPU.
    pub ticks: AtomicU64,
    /// Pages of memory it had, and when that was counted (ms).
    held: (AtomicU64, AtomicU64),
}

/// Most extra threads one process may have alive.
pub const MAX_THREADS: usize = 512;

impl Process {
    pub fn pml4(&self) -> u64 {
        self.pml4.load(Ordering::SeqCst)
    }
    pub fn twin(&self) -> u64 {
        self.twin.load(Ordering::SeqCst)
    }
    pub fn name(&self) -> String {
        self.name.lock().clone()
    }
    /// The clock this program's timeouts are measured with, and the one
    /// `clock_gettime` gives it for CLOCK_MONOTONIC. Sefar's own programs
    /// get the exact one. Linux programs keep, for now, the one that moves a
    /// timer tick (10 ms) at a time, and their waits end at a tick.
    pub fn clock_us(&self) -> u64 {
        if self.is_linux() {
            crate::time::ticks() * crate::time::TICK_US
        } else {
            crate::time::uptime_us()
        }
    }

    /// When a wait of this program that ends at `deadline` (`clock_us`) is
    /// over by its clock.
    pub fn wait_end(&self, deadline: u64) -> u64 {
        const T: u64 = crate::time::TICK_US;
        if self.is_linux() {
            deadline.div_ceil(T).saturating_mul(T)
        } else {
            deadline
        }
    }

    pub fn is_linux(&self) -> bool {
        self.linux.load(Ordering::SeqCst)
    }
    pub fn exit_code(&self) -> i64 {
        self.exit_code.load(Ordering::SeqCst)
    }

    pub fn fd(&self, fd: u64) -> KResult<FileRef> {
        self.fds
            .lock()
            .get(fd as usize)
            .and_then(|f| f.clone())
            .ok_or(Errno::BadF)
    }

    /// Install `f` at the lowest free descriptor.
    pub fn add_fd(&self, f: FileRef) -> KResult<u64> {
        self.add_fd_from(f, 0)
    }

    /// Install `f` at the lowest free descriptor not below `min`. A new
    /// descriptor is never close-on-exec.
    pub fn add_fd_from(&self, f: FileRef, min: u64) -> KResult<u64> {
        let mut fds = self.fds.lock();
        let min = min as usize;
        if min >= MAX_FDS {
            return Err(Errno::Inval);
        }
        if fds.len() < min {
            fds.resize(min, None);
        }
        let i = match fds.iter().skip(min).position(|s| s.is_none()) {
            Some(k) => min + k,
            None if fds.len() >= MAX_FDS => return Err(Errno::MFile),
            None => {
                fds.push(None);
                fds.len() - 1
            }
        };
        fds[i] = Some(f);
        self.set_cloexec(i as u64, false);
        Ok(i as u64)
    }

    /// Mark descriptor `fd` close-on-exec (or not).
    pub fn set_cloexec(&self, fd: u64, on: bool) {
        if (fd as usize) < MAX_FDS {
            let mut m = self.cloexec.lock();
            let (w, b) = (fd as usize / 64, fd % 64);
            if on {
                m[w] |= 1 << b;
            } else {
                m[w] &= !(1 << b);
            }
        }
    }

    pub fn is_cloexec(&self, fd: u64) -> bool {
        (fd as usize) < MAX_FDS && self.cloexec.lock()[fd as usize / 64] & (1 << (fd % 64)) != 0
    }

    /// Make `new` refer to the same open file as `old`.
    pub fn dup2(&self, old: u64, new: u64) -> KResult<u64> {
        let f = self.fd(old)?;
        if new as usize >= MAX_FDS {
            return Err(Errno::BadF);
        }
        let prev = {
            let mut fds = self.fds.lock();
            if fds.len() <= new as usize {
                fds.resize(new as usize + 1, None);
            }
            fds[new as usize].replace(f)
        };
        self.set_cloexec(new, false);
        drop(prev);
        Ok(new)
    }

    /// Map `bytes` of zeroed, writable memory; returns its address.
    pub fn mmap_anon(&self, bytes: u64) -> KResult<u64> {
        crate::memory::tlb::drain();
        let len = bytes.checked_add(PAGE_SIZE - 1).ok_or(Errno::Inval)? / PAGE_SIZE * PAGE_SIZE;
        if len == 0 {
            return Err(Errno::Inval);
        }
        // Never let one process starve the kernel: keep a reserve of
        // physical memory free (8 MiB) after the mapping.
        if pmm::stats().free_pages < len / PAGE_SIZE + KERNEL_RESERVE_PAGES {
            return Err(Errno::NoMem);
        }
        let start = self.reserve(len)?;
        map_user(
            &mut self.space.lock(),
            start,
            len / PAGE_SIZE,
            flags::WRITABLE | flags::NO_EXECUTE,
        )
        .map_err(map_err)?;
        Ok(start)
    }

    /// Linux `brk`: move the end of the heap to `addr` (0 = query) and
    /// return the new end. Growing maps zeroed pages; it fails (returning
    /// the old end, as Linux does) past 1 GiB or when memory is low.
    /// Shrinking keeps the pages mapped, to be reused when it grows again.
    pub fn linux_brk(&self, addr: u64) -> u64 {
        let mut b = self.brk.lock();
        let (start, cur, mapped) = *b;
        if addr < start || addr > start + BRK_MAX {
            return cur;
        }
        let want = addr.next_multiple_of(PAGE_SIZE);
        if want > mapped {
            let pages = (want - mapped) / PAGE_SIZE;
            if too_large(pages)
                || map_lazy(
                    &mut self.space.lock(),
                    mapped,
                    pages,
                    flags::WRITABLE | flags::NO_EXECUTE,
                )
                .is_err()
            {
                return cur;
            }
            b.2 = want;
        }
        b.1 = addr;
        addr
    }

    pub fn close_fd(&self, fd: u64) -> KResult<()> {
        let f = self
            .fds
            .lock()
            .get_mut(fd as usize)
            .and_then(|s| s.take())
            .ok_or(Errno::BadF)?;
        drop(f); // outside the fd-table lock: may wake pipe readers
        Ok(())
    }
}

static NEXT_PID: AtomicU64 = AtomicU64::new(1);
/// Live and exited-but-not-yet-waited processes.
static PROCS: SpinLock<BTreeMap<Pid, Arc<Process>>> = SpinLock::new(BTreeMap::new());

pub fn count() -> usize {
    PROCS.lock().len()
}

pub fn get(pid: Pid) -> Option<Arc<Process>> {
    PROCS.lock().get(&pid).cloned()
}

/// Copy bytes into user memory of `space` through the HHDM (the kernel never
/// touches user pages directly, which keeps SMAP happy).
fn write_user(space: &AddressSpace, mut virt: u64, mut data: &[u8]) {
    while !data.is_empty() {
        let (phys, _) = space.translate(virt).expect("write_user: unmapped");
        let n = data.len().min((PAGE_SIZE - virt % PAGE_SIZE) as usize);
        // SAFETY: `phys` is a frame we just mapped for this process; n bytes
        // stay inside that page.
        unsafe { core::ptr::copy_nonoverlapping(data.as_ptr(), phys_to_virt(phys) as *mut u8, n) };
        virt += n as u64;
        data = &data[n..];
    }
}

fn map_user(space: &mut AddressSpace, base: u64, pages: u64, fl: u64) -> Result<(), MapError> {
    for i in 0..pages {
        let frame = pmm::alloc_zeroed().ok_or(MapError::OutOfMemory)?;
        space
            .map_4k(base + i * PAGE_SIZE, frame, fl | flags::USER)
            .inspect_err(|_| pmm::free_frame(frame))?;
    }
    Ok(())
}

/// Most pages of a file read at once while mapping it.
const PART_PAGES: u64 = 64;

/// `len` bytes of `f` at `at` (fewer at the end of the file), leaving its
/// position as it was. Without memory for them it fails: `len` may come
/// from a program, which must not be able to stop the kernel with it.
fn read_part(f: &FileRef, at: u64, len: usize) -> KResult<Vec<u8>> {
    let mut d = Vec::new();
    d.try_reserve_exact(len).map_err(|_| Errno::NoMem)?;
    d.resize(len, 0);
    let saved = f.seek(0, 1)?;
    f.seek(at as i64, 0)?;
    let mut n = 0;
    let r = loop {
        match f.read(&mut d[n..]) {
            Ok(0) => break Ok(()),
            Ok(k) => n += k,
            Err(e) => break Err(e),
        }
        if n == d.len() {
            break Ok(());
        }
    };
    f.seek(saved as i64, 0)?;
    r?;
    d.truncate(n);
    Ok(d)
}

/// Promise `pages` zeroed pages from `base`, given on first touch.
fn map_lazy(space: &mut AddressSpace, base: u64, pages: u64, fl: u64) -> Result<(), MapError> {
    for i in 0..pages {
        space.map_lazy(base + i * PAGE_SIZE, fl | flags::USER)?;
    }
    Ok(())
}

/// Linux's default overcommit (mode 0) refuses only a request plainly too
/// large: more pages than the machine has. Others are promised and given
/// on first touch.
fn too_large(pages: u64) -> bool {
    pages > pmm::stats().total_pages
}

fn map_err(e: MapError) -> Errno {
    match e {
        MapError::OutOfMemory => Errno::NoMem,
        _ => Errno::NoExec,
    }
}

/// Page flags for a Linux `prot`; `None` for `PROT_NONE`. W^X: writable
/// and executable together is refused.
fn prot_flags(prot: u64) -> KResult<Option<u64>> {
    const READ: u64 = 1;
    const WRITE: u64 = 2;
    const EXEC: u64 = 4;
    // PROT_SEM, PROT_GROWSDOWN and PROT_GROWSUP change nothing here.
    let prot = prot & !(0x8 | 0x0100_0000 | 0x0200_0000);
    if prot & !(READ | WRITE | EXEC) != 0 {
        return Err(Errno::Inval);
    }
    if prot & WRITE != 0 && prot & EXEC != 0 {
        return Err(Errno::Acces);
    }
    if prot == 0 {
        return Ok(None);
    }
    let mut f = flags::USER;
    if prot & WRITE != 0 {
        f |= flags::WRITABLE;
    }
    if prot & EXEC == 0 {
        f |= flags::NO_EXECUTE;
    }
    Ok(Some(f))
}

/// The same in the region for compiled code: writable and executable
/// together means one or the other, by the view each thread is in.
fn jit_flags(prot: u64) -> KResult<Option<u64>> {
    if prot & 6 == 6 {
        prot_flags(prot & !2)?;
        return Ok(Some(flags::USER | flags::JIT));
    }
    prot_flags(prot)
}

/// Random offset of the Linux brk heap after the image (up to 32 MiB).
const BRK_RANDOM_PAGES: u64 = 8192;
/// Largest Linux brk heap.
const BRK_MAX: u64 = 1 << 30;

/// Map the stack and lay out argc/argv (SysV style). Returns the initial
/// RSP. ELF programs (`elf_img` = their image and the interpreter's load
/// address, 0 for none), Linux and native alike, also get the auxiliary
/// vector a C library needs (musl, relibc): program headers, page size,
/// entry, 16 random bytes. Native programs on libsefar ignore it.
fn setup_stack(
    space: &mut AddressSpace,
    args: &[&str],
    env: &[&str],
    elf_img: Option<(&elf::Image, u64)>,
) -> KResult<u64> {
    let r = crate::random::u64();
    let top = USER_STACK_TOP - (r % STACK_RANDOM_PAGES) * PAGE_SIZE;
    let base = top - USER_STACK_PAGES * PAGE_SIZE;
    map_user(
        space,
        base,
        USER_STACK_PAGES,
        flags::WRITABLE | flags::NO_EXECUTE,
    )
    .map_err(map_err)?;
    space.set_stack_window(top - USER_STACK_MAX, base);
    // Strings at the very top, then the pointer block below them.
    let mut sp = top - ((r >> 32) % (PAGE_SIZE / 16)) * 16;
    let put_strings = |list: &[&str], sp: &mut u64| {
        let mut ptrs = Vec::with_capacity(list.len());
        for a in list.iter().rev() {
            *sp -= a.len() as u64 + 1;
            let mut bytes = Vec::from(a.as_bytes());
            bytes.push(0);
            write_user(space, *sp, &bytes);
            ptrs.push(*sp);
        }
        ptrs.reverse();
        ptrs
    };
    let envp = put_strings(env, &mut sp);
    let ptrs = put_strings(args, &mut sp);
    let mut aux: Vec<(u64, u64)> = Vec::new();
    if let Some((img, interp_base)) = elf_img {
        let mut random = [0u8; 16];
        crate::random::fill(&mut random);
        sp -= 16;
        write_user(space, sp, &random);
        aux.extend([
            (3, img.phdr),         // AT_PHDR
            (4, 56),               // AT_PHENT
            (5, img.phnum as u64), // AT_PHNUM
            (6, PAGE_SIZE),        // AT_PAGESZ
            (7, interp_base),      // AT_BASE: the interpreter (0: none)
            (9, img.entry),        // AT_ENTRY
            (11, 0),               // AT_UID ... AT_EGID (the sandbox decides)
            (12, 0),
            (13, 0),
            (14, 0),
            (17, crate::arch::apic::TIMER_HZ), // AT_CLKTCK
            (23, 0),                           // AT_SECURE
            (25, sp),                          // AT_RANDOM
        ]);
        if !img.linux {
            // Native relibc reports the initial thread's randomized stack
            // reservation, including pages grown on demand, to pthreads.
            aux.push((0x5346_0001, top - USER_STACK_MAX));
            aux.push((0x5346_0002, top));
        }
    }
    // argc, argv[..], NULL, envp[..], NULL, auxv pairs, AT_NULL (2 words)
    let words = 1 + ptrs.len() + 1 + envp.len() + 1 + 2 * aux.len() + 2;
    sp = align_down(sp - words as u64 * 8, 16);
    let mut block: Vec<u64> = Vec::with_capacity(words);
    block.push(ptrs.len() as u64);
    block.extend(&ptrs);
    block.push(0);
    block.extend(&envp);
    block.push(0);
    for (k, v) in aux {
        block.extend([k, v]);
    }
    block.extend([0, 0]);
    let bytes: Vec<u8> = block.iter().flat_map(|w| w.to_le_bytes()).collect();
    write_user(space, sp, &bytes);
    Ok(sp)
}

/// A file a Linux program opened, while it is still open, and its path.
type OpenedName = (alloc::sync::Weak<dyn file::FileObj>, Arc<str>);

/// Part of a file mapped into a process: `[start, end)` holds the file
/// from offset `off` on.
#[derive(Clone)]
struct Named {
    start: u64,
    end: u64,
    off: u64,
    name: Arc<str>,
}

/// Forget the names in `[start, end)`; a mapping partly inside keeps
/// its other parts.
fn forget_named(v: &mut Vec<Named>, start: u64, end: u64) {
    let mut kept = Vec::new();
    v.retain(|n| {
        if n.end <= start || end <= n.start {
            return true;
        }
        if n.start < start {
            kept.push(Named {
                end: start,
                ..n.clone()
            });
        }
        if end < n.end {
            kept.push(Named {
                start: end,
                off: n.off + (end - n.start),
                ..n.clone()
            });
        }
        false
    });
    v.extend(kept);
}

/// A loaded program: its address space, where it starts, its ABI and
/// where its file (and its interpreter's) is mapped.
struct Loaded {
    space: AddressSpace,
    entry: u64,
    rsp: u64,
    abi: Abi,
    named: Vec<Named>,
}

/// How a program was loaded: which system calls it uses and where its
/// `brk` heap starts (Linux programs only).
#[derive(Clone, Copy, Default)]
struct Abi {
    linux: bool,
    brk: u64,
}

#[allow(clippy::too_many_arguments)]
fn start(
    name: String,
    space: AddressSpace,
    entry: u64,
    rsp: u64,
    fds: Vec<Option<FileRef>>,
    sandbox: Sandbox,
    ppid: Pid,
    abi: Abi,
) -> Arc<Process> {
    let mmap_base = MMAP_BASE + (crate::random::u64() % MMAP_RANDOM_PAGES) * PAGE_SIZE;
    let parent = get(ppid);
    let proc = new_process(
        name.clone(),
        space,
        fds,
        sandbox,
        ppid,
        abi,
        mmap_base,
        parent.as_deref(),
    );
    PROCS.lock().insert(proc.pid, proc.clone());
    let tid = sched::spawn_user(name, proc.clone(), move || {
        // SAFETY: image and stack are mapped and CR3 already points at
        // this process (the scheduler switched it in).
        unsafe { crate::arch::syscall::enter_user(entry, rsp) }
    });
    proc.tid.store(tid, Ordering::SeqCst);
    proc
}

/// A process object (not yet listed or running). Working directory and
/// process group come from `parent` when there is one.
#[allow(clippy::too_many_arguments)]
fn new_process(
    name: String,
    space: AddressSpace,
    fds: Vec<Option<FileRef>>,
    sandbox: Sandbox,
    ppid: Pid,
    abi: Abi,
    mmap_base: u64,
    parent: Option<&Process>,
) -> Arc<Process> {
    let pid = NEXT_PID.fetch_add(1, Ordering::SeqCst);
    let pml4 = space.pml4_phys();
    Arc::new(Process {
        pid,
        name: SpinLock::new(name),
        fails: SpinLock::new(FailLog::new()),
        space: SpinLock::new(space),
        shm_maps: SpinLock::new(Vec::new()),
        named: SpinLock::new(Vec::new()),
        opened: SpinLock::new(BTreeMap::new()),
        last_fault: SpinLock::new(None),
        pml4: AtomicU64::new(pml4),
        twin: AtomicU64::new(0),
        jit_next: AtomicU64::new(0),
        fds: SpinLock::new(fds),
        tid: AtomicU64::new(0),
        exit_code: AtomicI64::new(0),
        mmap_next: AtomicU64::new(mmap_base),
        mmap_end: AtomicU64::new(mmap_base + MMAP_SIZE),
        sandbox: SpinLock::new(sandbox),
        ppid: AtomicU64::new(ppid),
        killed: AtomicBool::new(false),
        threads: SpinLock::new(Vec::new()),
        exiting: AtomicBool::new(false),
        linux: AtomicBool::new(abi.linux),
        brk: SpinLock::new((abi.brk, abi.brk, abi.brk)),
        cwd: SpinLock::new(parent.map_or(String::from("/"), |p| p.cwd.lock().clone())),
        cloexec: SpinLock::new([0; MAX_FDS / 64]),
        signals: SpinLock::new(Signals::default()),
        pgid: AtomicU64::new(parent.map_or(pid, |p| p.pgid.load(Ordering::SeqCst))),
        sid: AtomicU64::new(parent.map_or(pid, |p| p.sid.load(Ordering::SeqCst))),
        orphan: AtomicBool::new(false),
        ready_to_reap: AtomicBool::new(false),
        clear_tid: SpinLock::new(BTreeMap::new()),
        cmd: SpinLock::new(parent.map_or_else(Default::default, |p| p.cmd.lock().clone())),
        started: crate::time::uptime_ms(),
        ticks: AtomicU64::new(0),
        held: (AtomicU64::new(0), AtomicU64::new(0)),
    })
}

/// Standard descriptors: console for 0, 1 and 2.
pub fn console_fds() -> Vec<Option<FileRef>> {
    let c = file::console();
    alloc::vec![Some(c.clone()), Some(c.clone()), Some(c)]
}

/// Load and start an ELF program from the VFS (unrestricted, no parent).
pub fn spawn_elf(path: &str, args: &[&str], fds: Vec<Option<FileRef>>) -> KResult<Arc<Process>> {
    spawn_sandboxed(path, args, fds, Sandbox::unrestricted())
}

/// Load and start an ELF program inside `sandbox` with no parent process.
pub fn spawn_sandboxed(
    path: &str,
    args: &[&str],
    fds: Vec<Option<FileRef>>,
    sandbox: Sandbox,
) -> KResult<Arc<Process>> {
    spawn_child(0, path, args, fds, sandbox)
}

/// The home directory Linux programs started by Sefar OS get: on the data
/// volume when there is one (`/data/home`, made for `uid` if missing), so
/// what they keep there (font and icon caches, settings, Firefox's
/// profile) survives a restart; else `/`, in memory.
fn linux_home(uid: u32) -> String {
    const HOME: &str = "/data/home";
    if crate::fs::data_device().is_none() {
        return String::from("/");
    }
    if crate::fs::stat(HOME).is_err() {
        if crate::fs::mkdir(HOME).is_err() {
            return String::from("/");
        }
        if uid != 0 {
            let _ = crate::fs::perm::chown(0, HOME, uid);
        }
    }
    // Made by another user and closed to this one: the memory root, as
    // before, rather than a home it cannot write.
    use crate::fs::perm::{W, X, check};
    if check(uid, HOME, W | X).is_err() {
        return String::from("/");
    }
    String::from(HOME)
}

/// Load and start an ELF program as a child of `ppid`, inside `sandbox`.
pub fn spawn_child(
    ppid: Pid,
    path: &str,
    args: &[&str],
    fds: Vec<Option<FileRef>>,
    sandbox: Sandbox,
) -> KResult<Arc<Process>> {
    if args.len() > MAX_ARGS || args.iter().map(|a| a.len() + 1).sum::<usize>() > MAX_ARG_BYTES {
        return Err(Errno::Inval);
    }
    if let Some(program) = crate::fs::demand_image(path)? {
        return spawn_backed(
            ppid,
            path,
            program.bytes(),
            args,
            fds,
            sandbox,
            Some(program.clone()),
        );
    }
    if let Some(data) = crate::fs::resident_image(path) {
        return spawn_image(ppid, path, data, args, fds, sandbox);
    }
    let data = crate::fs::read_file(path)?;
    spawn_image(ppid, path, &data, args, fds, sandbox)
}

/// Start ELF `data` (named `path`) as a child of `ppid`, inside `sandbox`:
/// a program already in memory (a display driver checked in its package).
pub fn spawn_image(
    ppid: Pid,
    path: &str,
    data: &[u8],
    args: &[&str],
    fds: Vec<Option<FileRef>>,
    sandbox: Sandbox,
) -> KResult<Arc<Process>> {
    spawn_backed(ppid, path, data, args, fds, sandbox, None)
}

fn spawn_backed(
    ppid: Pid,
    path: &str,
    data: &[u8],
    args: &[&str],
    fds: Vec<Option<FileRef>>,
    sandbox: Sandbox,
    program: Option<Arc<crate::fs::demand::Image>>,
) -> KResult<Arc<Process>> {
    if args.len() > MAX_ARGS || args.iter().map(|a| a.len() + 1).sum::<usize>() > MAX_ARG_BYTES {
        return Err(Errno::Inval);
    }
    // Started by Sefar OS (not by a Linux `execve`, which passes its own):
    // the environment Linux programs expect. TERM only on a terminal
    // window (a pseudo-terminal), which speaks xterm's codes.
    let tty = fds
        .first()
        .and_then(|f| f.as_ref())
        .is_some_and(|f| crate::pty::of(f).is_some());
    let home = String::from("HOME=") + &linux_home(sandbox.uid);
    let mut env = alloc::vec![
        "PATH=/usr/local/bin:/usr/bin:/bin",
        home.as_str(),
        "LANG=C.UTF-8",
        // Where the desktop's Wayland server listens (/run/wayland-0).
        "XDG_RUNTIME_DIR=/run",
        "WAYLAND_DISPLAY=wayland-0"
    ];
    if tty {
        env.push("TERM=xterm-256color");
    }
    let l = build_image(data, path, args, &env, program)?;
    let name: String = path.rsplit('/').next().unwrap_or(path).into();
    let p = start(name, l.space, l.entry, l.rsp, fds, sandbox, ppid, l.abi);
    // Added to, not replaced: the program may already be mapping files.
    p.named.lock().extend(l.named);
    p.set_cmd(path, args);
    Ok(p)
}

/// Load ELF `data` into a fresh address space with a stack holding `args`
/// and `env`. Returns (space, entry point, initial RSP, ABI).
/// Where position-independent programs are loaded (plus a random number
/// of pages, up to 4 GiB), and where their interpreter goes.
const PIE_BASE: u64 = 0x5555_0000_0000;
const INTERP_BASE: u64 = 0x6000_0000_0000;
const LOAD_RANDOM_PAGES: u64 = 1 << 20;

fn random_base(base: u64) -> u64 {
    base + (crate::random::u64() % LOAD_RANDOM_PAGES) * PAGE_SIZE
}

/// Map the segments of a placed image and copy in their file contents.
fn load_segments(
    space: &mut AddressSpace,
    image: &elf::Image,
    data: &[u8],
    resident: Option<&[u8]>,
) -> KResult<()> {
    let mut shared = 0;
    let mut deferred = 0u64;
    for seg in &image.segments {
        let start = align_down(seg.vaddr, PAGE_SIZE);
        let pages = (seg.vaddr + seg.memsz).div_ceil(PAGE_SIZE) - start / PAGE_SIZE;
        let mut fl = 0;
        if seg.writable {
            fl |= flags::WRITABLE;
        }
        if !seg.executable {
            fl |= flags::NO_EXECUTE;
        }
        // A deferred executable pins its backing across fork and exec.
        // Full read-only pages share immutable frames on first fault.
        // Private writable pages are copied on touch, never shared writable.
        if let Some(program) = space.program.clone()
            && core::ptr::eq(program.bytes(), data)
            && (seg.writable || program.paged())
        {
            let end = seg.vaddr + seg.file_len as u64;
            for i in 0..pages {
                let va = start + i * PAGE_SIZE;
                let lo = va.max(seg.vaddr);
                let hi = (va + PAGE_SIZE).min(end);
                if lo >= hi {
                    map_lazy(space, va, 1, fl).map_err(map_err)?;
                } else {
                    let off = seg.file_off + (lo - seg.vaddr) as usize;
                    if hi - lo == PAGE_SIZE && (off as u64).is_multiple_of(PAGE_SIZE) {
                        let view = if seg.writable {
                            0
                        } else {
                            flags::NOT_OWNED | flags::READ_ONLY_VIEW
                        };
                        space
                            .promise_image(va, off as u64, fl | flags::USER | view)
                            .map_err(map_err)?;
                    } else {
                        map_user(space, va, 1, fl).map_err(map_err)?;
                        let mut buf = [0u8; 4096];
                        let n = (hi - lo) as usize;
                        if program.read_at(off, &mut buf[..n])? != n {
                            return Err(Errno::NoExec);
                        }
                        write_user(space, lo, &buf[..n]);
                        continue;
                    }
                }
                deferred += 1;
            }
            continue;
        }
        // Only full, aligned, immutable file pages may alias the initrd.
        // Fresh private pages preserve ELF zero padding at both boundaries.
        if let Some(bytes) = resident
            && !seg.writable
            && core::ptr::eq(bytes, data)
            && (bytes.as_ptr() as u64 + seg.file_off as u64) % PAGE_SIZE == seg.vaddr % PAGE_SIZE
        {
            let end = seg.vaddr + seg.file_len as u64;
            for i in 0..pages {
                let va = start + i * PAGE_SIZE;
                if va >= seg.vaddr && va + PAGE_SIZE <= end {
                    let off = seg.file_off + (va - seg.vaddr) as usize;
                    let src = bytes[off..].as_ptr() as u64;
                    let (phys, _) = space.translate(src).ok_or(Errno::NoMem)?;
                    space
                        .map_4k(
                            va,
                            phys,
                            fl | flags::USER | flags::NOT_OWNED | flags::READ_ONLY_VIEW,
                        )
                        .map_err(map_err)?;
                    shared += 1u64;
                } else {
                    map_user(space, va, 1, fl).map_err(map_err)?;
                    let lo = va.max(seg.vaddr);
                    let hi = (va + PAGE_SIZE).min(end);
                    if lo < hi {
                        let off = seg.file_off + (lo - seg.vaddr) as usize;
                        write_user(space, lo, &bytes[off..off + (hi - lo) as usize]);
                    }
                }
            }
            continue;
        }
        map_user(space, start, pages, fl).map_err(map_err)?;
        write_user(
            space,
            seg.vaddr,
            &data[seg.file_off..seg.file_off + seg.file_len],
        );
    }
    if deferred != 0 {
        crate::kprintln!(
            "[elf] image pages deferred {} KiB",
            deferred * PAGE_SIZE / 1024
        );
    }
    if shared != 0 {
        crate::kprintln!(
            "[elf] shared {} KiB of immutable boot image",
            shared * PAGE_SIZE / 1024
        );
    }
    Ok(())
}

fn build_image(
    data: &[u8],
    path: &str,
    args: &[&str],
    env: &[&str],
    program: Option<Arc<crate::fs::demand::Image>>,
) -> KResult<Loaded> {
    let mut image = elf::parse_prefix(data, program.as_ref().map_or(data.len(), |p| p.len()))?;
    if cfg!(feature = "native-only") && image.linux {
        return Err(Errno::NoExec);
    }
    let bias = if image.relocatable {
        random_base(PIE_BASE)
    } else {
        0
    };
    image.relocate(bias)?;
    let mut space = AddressSpace::new_user().map_err(map_err)?;
    space.program = program;
    let resident = if let Some(owned) = &space.program {
        if !core::ptr::eq(owned.bytes(), data) {
            return Err(Errno::NoExec);
        }
        Some(data)
    } else if !image.linux && image.interp.is_none() {
        crate::fs::resident_image(path)
    } else {
        None
    };
    load_segments(&mut space, &image, data, resident)?;
    // A dynamically linked Linux program: load its interpreter (the
    // dynamic loader) too and start there; it finds the program through
    // the auxiliary vector and loads the libraries.
    let mut named = segment_names(&image, path);
    let mut entry = image.entry;
    let mut interp_base = 0;
    if let Some(path) = image.interp.as_deref().filter(|_| image.linux) {
        // Debian's is a link: /lib64/ld-linux-x86-64.so.2 -> /lib/x86_64-linux-gnu/...
        let real = crate::fs::resolve(path, true).map_err(|_| Errno::NoEnt)?;
        let idata = crate::fs::read_file(&real).map_err(|_| Errno::NoEnt)?;
        let mut interp = elf::parse(&idata)?;
        if !interp.relocatable || interp.interp.is_some() {
            return Err(Errno::NoExec);
        }
        interp_base = random_base(INTERP_BASE);
        interp.relocate(interp_base)?;
        load_segments(&mut space, &interp, &idata, None)?;
        named.extend(segment_names(&interp, &real));
        entry = interp.entry;
    }
    let rsp = setup_stack(&mut space, args, env, Some((&image, interp_base)))?;
    // The brk heap starts a random number of pages after the image.
    let end = image.end().next_multiple_of(PAGE_SIZE);
    let abi = Abi {
        linux: image.linux,
        brk: end + (crate::random::u64() % BRK_RANDOM_PAGES) * PAGE_SIZE,
    };
    Ok(Loaded {
        space,
        entry,
        rsp,
        abi,
        named,
    })
}

/// Where a placed image's segments hold the file `path`.
fn segment_names(image: &elf::Image, path: &str) -> Vec<Named> {
    let name: Arc<str> = path.into();
    image
        .segments
        .iter()
        .map(|seg| {
            let start = align_down(seg.vaddr, PAGE_SIZE);
            Named {
                start,
                end: (seg.vaddr + seg.memsz).next_multiple_of(PAGE_SIZE),
                off: (seg.file_off as u64).saturating_sub(seg.vaddr - start),
                name: name.clone(),
            }
        })
        .collect()
}

pub use crate::arch::syscall::UserRegs;

/// Woken whenever a process exits (for `wait4`).
pub static CHILD_EXITED: sched::WaitQueue = sched::WaitQueue::new();

/// Is `v` a user address `sysret`/`iretq` can return to?
pub fn user_address(v: u64) -> bool {
    v < crate::memory::vmm::USER_END && v != 0
}

/// `fork`: a copy of `parent` whose single thread resumes with `regs`
/// (RAX = 0) and FS base `fs_base`. Memory is shared copy-on-write.
pub fn fork(parent: &Arc<Process>, regs: UserRegs, fs_base: u64) -> KResult<Arc<Process>> {
    if !user_address(regs.rip) || !user_address(regs.rsp) {
        return Err(Errno::Inval);
    }
    if pmm::stats().free_pages < KERNEL_RESERVE_PAGES * 2 {
        return Err(Errno::NoMem);
    }
    let space = parent.space.lock().fork_user().map_err(map_err)?;
    // Our own pages just became read-only copy-on-write: drop stale
    // writable translations from this CPU's TLB.
    // SAFETY: reloading CR3 with its current value only flushes the TLB.
    unsafe { crate::arch::regs::write_cr3(crate::arch::regs::read_cr3()) };
    let fds = parent.fds.lock().clone();
    let mut sandbox = parent.sandbox.lock().clone();
    sandbox.fs_as = None; // never inherited
    sandbox.spawn_as = None;
    sandbox.driver_for = None;
    sandbox.audio = false;
    let abi = Abi {
        linux: parent.is_linux(),
        brk: 0,
    };
    let base = parent.mmap_end.load(Ordering::SeqCst) - MMAP_SIZE;
    let child = new_process(
        parent.name(),
        space,
        fds,
        sandbox,
        parent.pid,
        abi,
        base,
        Some(parent),
    );
    *child.brk.lock() = *parent.brk.lock();
    child
        .mmap_next
        .store(parent.mmap_next.load(Ordering::SeqCst), Ordering::SeqCst);
    child
        .cloexec
        .lock()
        .copy_from_slice(&*parent.cloexec.lock());
    // The child's thread starts with the calling thread's mask and
    // alternate stack (set by the child itself, before it runs any user
    // code, so nothing can race with it).
    let thread_sig = {
        let mut ps = parent.signals.lock();
        child.signals.lock().actions = ps.actions;
        ThreadSignals::inherit(ps.thread(sched::current()), true)
    };
    *child.shm_maps.lock() = parent.shm_maps.lock().clone();
    *child.named.lock() = parent.named.lock().clone();
    *child.opened.lock() = parent.opened.lock().clone();
    PROCS.lock().insert(child.pid, child.clone());
    let tid = sched::spawn_user(child.name(), child.clone(), move || {
        sched::set_fs_base(fs_base);
        set_thread_signals(thread_sig);
        // SAFETY: `regs` was validated above; CR3 is the child's space.
        unsafe { crate::arch::syscall::enter_user_regs(&regs) }
    });
    child.tid.store(tid, Ordering::SeqCst);
    Ok(child)
}

/// `execve`: replace the program of `p` (single-threaded) with `path`.
/// Returns the new entry point and stack pointer. On error nothing has
/// changed.
pub fn exec(p: &Arc<Process>, path: &str, args: &[&str], env: &[&str]) -> KResult<(u64, u64)> {
    if !p.single_threaded() {
        return Err(Errno::Busy);
    }
    let program = crate::fs::demand_image(path)?;
    let storage;
    let data = if let Some(image) = &program {
        image.bytes()
    } else {
        storage = crate::fs::read_file(path)?;
        &storage
    };
    let Loaded {
        space,
        entry,
        rsp,
        abi,
        named,
    } = build_image(data, path, args, env, program.clone())?;
    // From here on the old program is gone.
    let pml4 = space.pml4_phys();
    let old = core::mem::replace(&mut *p.space.lock(), space);
    p.twin.store(0, Ordering::SeqCst);
    p.jit_next.store(0, Ordering::SeqCst);
    p.pml4.store(pml4, Ordering::SeqCst);
    // SAFETY: the new space shares the kernel half, so this code and the
    // kernel stack stay mapped.
    unsafe { crate::arch::regs::write_cr3(pml4) };
    drop(old);
    p.shm_maps.lock().clear();
    *p.named.lock() = named;
    *p.last_fault.lock() = None;
    p.linux.store(abi.linux, Ordering::SeqCst);
    *p.brk.lock() = (abi.brk, abi.brk, abi.brk);
    let base = MMAP_BASE + (crate::random::u64() % MMAP_RANDOM_PAGES) * PAGE_SIZE;
    p.mmap_next.store(base, Ordering::SeqCst);
    p.mmap_end.store(base + MMAP_SIZE, Ordering::SeqCst);
    *p.name.lock() = path.rsplit('/').next().unwrap_or(path).into();
    p.set_cmd(path, args);
    // Close close-on-exec descriptors.
    let mask = core::mem::replace(&mut *p.cloexec.lock(), [0; MAX_FDS / 64]);
    let closing: Vec<Option<FileRef>> = {
        let mut fds = p.fds.lock();
        (0..fds.len().min(MAX_FDS))
            .filter(|&i| mask[i / 64] & (1 << (i % 64)) != 0)
            .map(|i| fds[i].take())
            .collect()
    };
    drop(closing);
    // Caught signals go back to their default; ignored ones stay ignored.
    // The thread keeps its mask and pending signals, not its alternate
    // stack (it was in the old program's memory).
    {
        let mut s = p.signals.lock();
        for a in s.actions.iter_mut() {
            if a.handler > sig::SIG_IGN {
                *a = SigAction::default();
            }
        }
        let me = sched::current();
        s.threads.retain(|&t, _| t == me);
        s.thread(me).alt = AltStack::default();
    }
    p.clear_tid.lock().clear();
    sched::set_fs_base(0);
    Ok((entry, rsp))
}

/// Which children `wait4` waits for.
pub enum WaitFor {
    Any,
    Pid(Pid),
    Group(Pid),
}

/// Wait for a child of `parent` to finish and reap it: (pid, exit code).
/// `None` with `nohang` when none has finished yet.
pub fn wait_child(parent: &Process, which: WaitFor, nohang: bool) -> KResult<Option<(Pid, i64)>> {
    wait_child_opt(parent, which, nohang, true)
}

/// As [`wait_child`]; with `reap` false the child stays waitable
/// (`waitid`'s `WNOWAIT`).
pub fn wait_child_opt(
    parent: &Process,
    which: WaitFor,
    nohang: bool,
    reap: bool,
) -> KResult<Option<(Pid, i64)>> {
    loop {
        let kids: Vec<Arc<Process>> = PROCS
            .lock()
            .values()
            .filter(|c| c.ppid.load(Ordering::SeqCst) == parent.pid)
            .filter(|c| match which {
                WaitFor::Any => true,
                WaitFor::Pid(pid) => c.pid == pid,
                WaitFor::Group(g) => c.pgid.load(Ordering::SeqCst) == g,
            })
            .cloned()
            .collect();
        if kids.is_empty() {
            return Err(Errno::Child);
        }
        if let Some(k) = kids.iter().find(|k| finished(k)) {
            if reap {
                PROCS.lock().remove(&k.pid);
            }
            return Ok(Some((k.pid, k.exit_code())));
        }
        if nohang {
            return Ok(None);
        }
        check_interrupt()?;
        CHILD_EXITED.wait(5);
    }
}

/// Every listed process.
pub fn all() -> Vec<Arc<Process>> {
    PROCS.lock().values().cloned().collect()
}

/// Every process in group `pgid`.
pub fn group(pgid: Pid) -> Vec<Arc<Process>> {
    PROCS
        .lock()
        .values()
        .filter(|p| p.pgid.load(Ordering::SeqCst) == pgid && !finished(p))
        .cloned()
        .collect()
}

/// Send signal `n` (1..=64) to `p`. SIGKILL always kills. Signals the
/// process ignores are dropped. A native (Sefar) program gets the signal
/// like a Linux program only if it set a handler for it (C programs on
/// relibc); otherwise anything not ignored by default ends it.
pub fn send_signal(p: &Process, n: u64) {
    send_signal_from(p, n, SigSource::KERNEL);
}

/// As [`send_signal`], saying who sent it (for the handler's `siginfo`).
pub fn send_signal_from(p: &Process, n: u64, src: SigSource) {
    if n == 0 || n > 64 {
        return;
    }
    if n == sig::SIGKILL {
        kill(p);
        return;
    }
    if !takes_signals(p, n) {
        if !sig::ignored_by_default(n) {
            kill(p);
        }
        return;
    }
    {
        let mut s = p.signals.lock();
        if s.ignores(n) {
            return;
        }
        s.pending |= 1 << n;
        s.src[n as usize] = src;
    }
    sched::wake(p.tid.load(Ordering::SeqCst));
    for &t in p.threads.lock().iter() {
        sched::wake(t);
    }
}

/// Does `p` take signal `n` through its handlers: every Linux program,
/// and a native one that set a handler (or SIG_IGN) for `n`.
pub(crate) fn takes_signals(p: &Process, n: u64) -> bool {
    p.is_linux() || p.signals.lock().actions[n as usize].handler != sig::SIG_DFL
}

/// Is `tid` a live thread of `p`?
pub fn has_thread(p: &Process, tid: ThreadId) -> bool {
    (tid == p.main_tid() || p.threads.lock().contains(&tid)) && !sched::is_finished(tid)
}

/// Send signal `n` to thread `tid` of `p` alone (`tgkill`); the caller
/// checked that the thread belongs to `p`.
pub fn send_thread_signal(p: &Process, tid: ThreadId, n: u64, src: SigSource) {
    if n == 0 || n > 64 {
        return;
    }
    if n == sig::SIGKILL || !takes_signals(p, n) {
        send_signal_from(p, n, src);
        return;
    }
    {
        let mut s = p.signals.lock();
        if s.ignores(n) {
            return;
        }
        let t = s.thread(tid);
        t.pending |= 1 << n;
        t.src[n as usize] = src;
    }
    sched::wake(tid);
}

/// Called by a new thread before it first enters user mode: its signal
/// mask and alternate stack, inherited from the thread that created it.
pub fn set_thread_signals(ts: ThreadSignals) {
    if let Some(p) = sched::current_process() {
        p.signals.lock().threads.insert(sched::current(), ts);
    }
}

/// Is a signal waiting that the calling thread does not block?
pub fn signal_pending(p: &Process) -> bool {
    p.signals.lock().deliverable(sched::current()) != 0
}

/// Linux wait status for one of our exit codes.
pub fn linux_status(code: i64) -> u32 {
    if code >= 0 {
        ((code & 0xff) as u32) << 8
    } else if code <= -1000 {
        match -1000 - code {
            0 => 8,  // divide error: SIGFPE
            6 => 4,  // invalid opcode: SIGILL
            3 => 5,  // breakpoint: SIGTRAP
            _ => 11, // SIGSEGV
        }
    } else {
        ((-code) & 0x7f) as u32
    }
}

/// A user write hit a copy-on-write page of the current process: give it
/// its own copy. Called from the page-fault handler.
pub fn handle_cow_fault(addr: u64) -> bool {
    let Some(p) = sched::current_process() else {
        return false;
    };
    let r = p.space.lock().break_cow(align_down(addr, PAGE_SIZE));
    matches!(r, Ok(true))
}

/// A user fault on a page whose entry now allows the access: another CPU
/// changed it (mprotect, mmap or a copy-on-write copy by another thread)
/// after this CPU had cached the old one, since other CPUs flush their
/// TLBs at their next scheduler pass rather than at once. Drop the stale
/// entry and retry, as Linux's spurious-fault handling does.
/// `write`/`exec`: what the faulting access was.
pub fn handle_stale_fault(addr: u64, write: bool, exec: bool) -> bool {
    let Some(p) = sched::current_process() else {
        return false;
    };
    let space = p.space.lock();
    let Some((_, fl)) = space.translate(addr) else {
        return false;
    };
    let ok = crate::memory::vmm::allows(addr, fl, write, exec, space.writing());
    drop(space);
    if ok {
        crate::arch::regs::invlpg(align_down(addr, PAGE_SIZE));
    }
    ok
}

/// A user access to a promised page: give it its zeroed frame now (Linux
/// `do_anonymous_page`). False if `addr` is not one, or if the access is
/// one the page does not allow (the fault then becomes SIGSEGV). With no
/// memory left, the program is told so in the kernel log and stopped by the
/// fault, as Linux's out-of-memory killer would.
pub fn handle_lazy_fault(addr: u64, write: bool, exec: bool) -> bool {
    let Some(p) = sched::current_process() else {
        return false;
    };
    let mut space = p.space.lock();
    let page = align_down(addr, PAGE_SIZE);
    let Some(fl) = space.lazy_flags(page) else {
        return false;
    };
    if !crate::memory::vmm::allows(page, fl, write, exec, space.writing()) {
        return false;
    }
    match space.fault_in(page) {
        Ok(done) => done,
        Err(_) => {
            drop(space);
            crate::kprintln!("[oom] {} (pid {}): out of memory, stopped", p.name(), p.pid);
            false
        }
    }
}

/// A user access below the mapped stack, inside its growth window: map the
/// page. Called from the page-fault handler.
pub fn handle_stack_fault(addr: u64) -> bool {
    let Some(p) = sched::current_process() else {
        return false;
    };
    let r = p.space.lock().grow_stack(addr);
    matches!(r, Ok(true))
}

/// Start a flat, position-independent code image (test programs).
#[cfg_attr(not(feature = "ktest"), allow(dead_code))]
pub fn spawn_flat(name: &str, code: &[u8]) -> KResult<Arc<Process>> {
    let mut space = AddressSpace::new_user().map_err(map_err)?;
    let pages = (code.len() as u64).div_ceil(PAGE_SIZE).max(1);
    map_user(&mut space, USER_CODE_BASE, pages, 0).map_err(map_err)?;
    write_user(&space, USER_CODE_BASE, code);
    let rsp = setup_stack(&mut space, &[name], &[], None)?;
    Ok(start(
        name.into(),
        space,
        USER_CODE_BASE,
        rsp,
        console_fds(),
        Sandbox::unrestricted(),
        0,
        Abi::default(),
    ))
}

/// Has the process's thread exited?
pub fn finished(p: &Process) -> bool {
    sched::is_finished(p.tid.load(Ordering::SeqCst))
        && p.threads.lock().iter().all(|&t| sched::is_finished(t))
}

impl Process {
    /// Take `len` bytes (page multiple) of the anonymous-memory window.
    /// True if no thread but the caller's may run in this address space,
    /// so no other CPU can hold a stale TLB entry for it.
    fn set_cmd(&self, path: &str, args: &[&str]) {
        let mut line = Vec::new();
        for a in args {
            line.extend_from_slice(a.as_bytes());
            line.push(0);
        }
        *self.cmd.lock() = (String::from(path), line);
    }

    /// Bytes of memory it has asked for: its heap and mappings (an upper
    /// bound on what it uses; pages are only allocated when touched).
    /// Pages of memory it has been given. Counting them walks its page
    /// tables under their lock, so the answer may be `HELD_FOR_MS` old.
    pub fn held_pages(&self) -> u64 {
        const HELD_FOR_MS: u64 = 4000;
        let now = crate::time::uptime_ms().max(1);
        let at = self.held.1.load(Ordering::Relaxed);
        if at == 0 || now >= at + HELD_FOR_MS {
            let pages = self.space.lock().usage().2;
            self.held.0.store(pages, Ordering::Relaxed);
            self.held.1.store(now, Ordering::Relaxed);
        }
        self.held.0.load(Ordering::Relaxed)
    }

    pub fn vm_bytes(&self) -> u64 {
        let (start, end, _) = *self.brk.lock();
        let base = self.mmap_end.load(Ordering::SeqCst) - MMAP_SIZE;
        (end - start) + self.mmap_next.load(Ordering::SeqCst).saturating_sub(base)
    }

    pub fn single_threaded(&self) -> bool {
        self.threads.lock().iter().all(|&t| sched::is_finished(t))
    }

    /// Is `[addr, addr + len)` page aligned and inside the mmap window?
    /// For `MAP_FIXED_NOREPLACE`: `[addr, addr + len)` lies in the mmap
    /// window and has no page mapped (Linux answers EEXIST otherwise).
    pub fn mmap_range_free(&self, addr: u64, len: u64) -> bool {
        // Checked: a length near 2^64 from a program must not overflow.
        let Some(len) = len.checked_next_multiple_of(PAGE_SIZE) else {
            return false;
        };
        if !self.in_mmap_window(addr, len) {
            return false;
        }
        let space = self.space.lock();
        space
            .used(addr, addr + len)
            .all(|va| space.translate(va).is_none() && space.lazy_flags(va).is_none())
    }

    fn in_mmap_window(&self, addr: u64, len: u64) -> bool {
        let end = self.mmap_end.load(Ordering::SeqCst);
        let base = end - MMAP_SIZE;
        addr.is_multiple_of(PAGE_SIZE)
            && addr >= base
            && addr.checked_add(len).is_some_and(|e| e <= end)
    }

    /// The range lies in the region for compiled code, and there is one.
    fn in_jit_window(&self, addr: u64, len: u64) -> bool {
        use crate::memory::vmm::{JIT_BASE, JIT_SIZE};
        self.twin() != 0
            && addr.is_multiple_of(PAGE_SIZE)
            && addr >= JIT_BASE
            && addr
                .checked_add(len)
                .is_some_and(|e| e <= JIT_BASE + JIT_SIZE)
    }

    /// `mmap` of memory for compiled code, for a program that may compile
    /// (`Sandbox::jit`). Pages there may be asked for writable and
    /// executable: they are then executable in the ordinary view and
    /// writable in the writing one, and a thread is in one of them at a
    /// time (`jit_view`).
    pub fn mmap_jit(&self, len: u64, prot: u64) -> KResult<u64> {
        use crate::memory::vmm::{JIT_BASE, JIT_SIZE};
        if !self.sandbox.lock().jit {
            return Err(Errno::Perm);
        }
        crate::memory::tlb::drain();
        let len = len
            .checked_next_multiple_of(PAGE_SIZE)
            .ok_or(Errno::Inval)?;
        if len == 0 || len > JIT_SIZE {
            return Err(Errno::Inval);
        }
        let pte = jit_flags(prot)?;
        if pte.is_some() && too_large(len / PAGE_SIZE) {
            return Err(Errno::NoMem);
        }
        let mut space = self.space.lock();
        let twin = space.make_twin().map_err(map_err)?;
        self.twin.store(twin, Ordering::SeqCst);
        // Under the space's lock. Places are not reused, as in `reserve`.
        let start = match self.jit_next.load(Ordering::SeqCst) {
            0 => JIT_BASE + (crate::random::u64() % MMAP_RANDOM_PAGES) * PAGE_SIZE,
            next => next,
        };
        let end = start + len;
        if end > JIT_BASE + JIT_SIZE {
            return Err(Errno::NoMem);
        }
        self.jit_next.store(end, Ordering::SeqCst);
        if let Some(fl) = pte {
            map_lazy(&mut space, start, len / PAGE_SIZE, fl).map_err(map_err)?;
        }
        Ok(start)
    }

    /// Put the calling thread in the writing view of its compiled code
    /// (`Some(true)`) or back in the ordinary one, or only ask (`None`)
    /// whether this program may compile.
    pub fn jit_view(&self, writing: Option<bool>) -> KResult<u64> {
        let Some(writing) = writing else {
            return Ok(self.sandbox.lock().jit as u64);
        };
        let root = match (self.twin(), writing) {
            (0, _) => return Err(Errno::Perm),
            (twin, true) => twin,
            _ => self.pml4(),
        };
        // SAFETY: both tables are this process's and share the kernel half,
        // so this code and its stack stay mapped. The scheduler notes which
        // one is loaded when the thread leaves the CPU, and loads it again.
        unsafe { crate::arch::regs::write_cr3(root) };
        Ok(0)
    }

    /// Linux `mmap`: `len` bytes with protection `prot` (PROT_READ 1,
    /// PROT_WRITE 2, PROT_EXEC 4), at `addr` if `fixed` (it must lie in the
    /// process's mmap window; what was there is unmapped), else at a new
    /// place. With `src` = (file, offset), the pages hold a private copy of
    /// the file from that offset (zeros past its end). `PROT_NONE` only
    /// reserves the range; `mprotect` maps it later.
    ///
    /// W^X: writable and executable together is refused (`EACCES`).
    /// `madvise`: `MADV_DONTNEED` (and `MADV_REMOVE`) make private pages
    /// read as zeros afterwards, as on Linux; allocators such as Firefox's
    /// rely on that. Other advice changes nothing here.
    pub fn madvise(&self, addr: u64, len: u64, advice: u64) -> KResult<()> {
        const MADV_DONTNEED: u64 = 4;
        const MADV_REMOVE: u64 = 9;
        if !addr.is_multiple_of(PAGE_SIZE) {
            return Err(Errno::Inval);
        }
        let len = len
            .checked_next_multiple_of(PAGE_SIZE)
            .ok_or(Errno::Inval)?;
        let end = addr.checked_add(len).ok_or(Errno::Inval)?;
        if end > crate::memory::vmm::USER_END {
            return Err(Errno::NoMem);
        }
        if advice != MADV_DONTNEED && advice != MADV_REMOVE {
            return Ok(());
        }
        let mut space = self.space.lock();
        for at in space.used(addr, end) {
            space.zero_private(at).map_err(map_err)?;
        }
        Ok(())
    }

    /// Descriptor `fd` is the file `path` (a Linux `open`).
    pub fn note_opened(&self, fd: u64, path: &str) {
        if let Ok(f) = self.fd(fd) {
            let entry = (Arc::downgrade(&f), Arc::from(path));
            self.opened.lock().insert(fd, entry);
        }
    }

    /// `[start, start + len)` now holds the file open as `fd`, from
    /// offset `off`, if its path is known.
    pub fn note_mapped(&self, start: u64, len: u64, off: u64, fd: u64) {
        let Some((weak, name)) = self.opened.lock().get(&fd).cloned() else {
            return;
        };
        // The same open file still: not one opened since under that number.
        let same = match (weak.upgrade(), self.fd(fd)) {
            (Some(a), Ok(b)) => Arc::as_ptr(&a).cast::<()>() == Arc::as_ptr(&b).cast::<()>(),
            _ => false,
        };
        if same {
            let end = start + len.next_multiple_of(PAGE_SIZE);
            let mut named = self.named.lock();
            forget_named(&mut named, start, end);
            named.push(Named {
                start,
                end,
                off,
                name,
            });
        }
    }

    /// The file mapped at `addr` and the offset in it, as
    /// "libxul.so+0x1234 (/usr/lib/firefox-esr/libxul.so)"; or "no file".
    pub fn place(&self, addr: u64) -> String {
        let named = self.named.lock();
        match named.iter().find(|n| n.start <= addr && addr < n.end) {
            Some(n) => alloc::format!(
                "{}+{:#x} ({})",
                n.name.rsplit('/').next().unwrap_or(&*n.name),
                n.off + (addr - n.start),
                n.name
            ),
            None => String::from("no file"),
        }
    }

    pub fn mmap_posix(
        &self,
        addr: u64,
        len: u64,
        prot: u64,
        fixed: bool,
        src: Option<(&FileRef, u64)>,
    ) -> KResult<u64> {
        crate::memory::tlb::drain();
        let len = len
            .checked_next_multiple_of(PAGE_SIZE)
            .ok_or(Errno::Inval)?;
        if len == 0 || len > MMAP_SIZE {
            return Err(Errno::Inval);
        }
        let jit = fixed && src.is_none() && self.in_jit_window(addr, len);
        let pte = if jit {
            jit_flags(prot)?
        } else {
            prot_flags(prot)?
        };
        let pages = len / PAGE_SIZE;
        let t0 = crate::time::now_us();
        // A file part is copied now, so its pages must exist now; anonymous
        // memory is only promised (given on first touch).
        // A file whose pages the page cache may share: (device, inode,
        // change count, size). Its pages are taken from the cache or read
        // into it, and shared by every process that maps them.
        let cached = src.and_then(|(f, _)| {
            if !f.page_cacheable() {
                return None;
            }
            let (dev, ino) = f.file_id()?;
            let stamp = crate::memory::pagecache::generation(ino);
            let size = f.stat()?.1;
            Some((dev, ino, stamp, size))
        });
        let short = match src {
            Some(_) if cached.is_some() => too_large(pages),
            // Held twice for a moment: as read, and in the program's pages.
            Some(_) => pmm::stats().free_pages < pages.saturating_mul(2) + KERNEL_RESERVE_PAGES,
            None => too_large(pages),
        };
        if pte.is_some() && short {
            return Err(Errno::NoMem);
        }
        // A file outside the cache is read first, so a failure changes
        // nothing.
        if let Some((_, off)) = src {
            off.checked_add(len).ok_or(Errno::Inval)?;
        }
        let boot = src.and_then(|(f, off)| {
            let bytes = f.boot_bytes()?;
            let from = usize::try_from(off).ok()?.min(bytes.len());
            Some(&bytes[from..bytes.len().min(from.saturating_add(len as usize))])
        });
        let data = match src {
            // `map_cached` reads what is missing, a part at a time.
            Some(_) if cached.is_some() || boot.is_some() => Vec::new(),
            Some((f, off)) => read_part(f, off, len as usize)?,
            None => Vec::new(),
        };
        let start = if fixed {
            if !jit && !self.in_mmap_window(addr, len) {
                return Err(Errno::Inval);
            }
            self.munmap(addr, len)?;
            addr
        } else {
            self.reserve(len)?
        };
        let Some(fl) = pte else {
            return Ok(start);
        };
        if let (Some((dev, ino, stamp, size)), Some((f, off))) = (cached, src) {
            let r = self.map_cached(start, pages, fl, (dev, ino, stamp, size), f, off, boot);
            if r.is_err() {
                self.munmap(start, len)?; // the pages mapped before it
            }
            crate::perf::MMAP_FILE_BYTES.note(r.as_ref().copied().unwrap_or(0));
            crate::perf::MMAP_FILE_US.note(crate::time::now_us().saturating_sub(t0));
            let copied = r?;
            if boot.is_some() {
                let loaded = copied.div_ceil(PAGE_SIZE);
                let mapped = pages.min(size.saturating_sub(off).div_ceil(PAGE_SIZE));
                crate::perf::BOOT_PAGE_HITS.add(mapped.saturating_sub(loaded));
                crate::perf::BOOT_PAGE_LOADS.add(loaded);
            }
            return Ok(start);
        }
        let mut space = self.space.lock();
        if src.is_some() {
            map_user(&mut space, start, pages, fl).map_err(map_err)?;
        } else {
            map_lazy(&mut space, start, pages, fl).map_err(map_err)?;
        }
        if !data.is_empty() {
            write_user(&space, start, &data);
        }
        drop(space);
        if src.is_some() {
            crate::memory::usage::file_mapped(data.len() as u64);
            crate::perf::MMAP_FILE_BYTES.note(data.len() as u64);
            crate::perf::MMAP_FILE_US.note(crate::time::now_us().saturating_sub(t0));
        } else {
            crate::perf::MMAP_ANON_PAGES.note(pages);
        }
        Ok(start)
    }

    /// Map `pages` pages of a cached file from `start`, file offset `off`:
    /// each page is the cache's frame (copied from `boot`, the file part of
    /// a boot image, or read from the file when missing), shared read-only,
    /// copy-on-write if `fl` is writable. Pages past the end of the file
    /// read as zeros. Refused, leaving what it mapped to the caller, when
    /// only the kernel's reserve of memory is left.
    #[allow(clippy::too_many_arguments)]
    fn map_cached(
        &self,
        start: u64,
        pages: u64,
        fl: u64,
        (dev, ino, stamp, size): (u64, u64, u64, u64),
        f: &FileRef,
        off: u64,
        boot: Option<&[u8]>,
    ) -> KResult<u64> {
        use crate::memory::pagecache;
        let mut copied = 0;
        // The part of the file read last, and the page it starts at.
        let mut part = Vec::new();
        let mut part_at = pages;
        let leaf = if fl & flags::WRITABLE != 0 {
            (fl & !flags::WRITABLE) | flags::COW | flags::USER
        } else {
            fl | flags::USER
        };
        for i in 0..pages {
            let va = start + i * PAGE_SIZE;
            let pg = off / PAGE_SIZE + i;
            if pg * PAGE_SIZE >= size {
                // Past the end: zeros, promised like anonymous memory.
                self.space
                    .lock()
                    .map_lazy(va, fl | flags::USER)
                    .map_err(map_err)?;
                continue;
            }
            let frame = match pagecache::get(dev, ino, pg) {
                Some(fr) => fr,
                None => {
                    if pmm::stats().free_pages < KERNEL_RESERVE_PAGES + PART_PAGES {
                        return Err(Errno::NoMem);
                    }
                    if boot.is_none() && !(part_at..part_at + PART_PAGES).contains(&i) {
                        let n = PART_PAGES.min(pages - i) * PAGE_SIZE;
                        part = read_part(f, pg * PAGE_SIZE, n as usize)?;
                        part_at = i;
                    }
                    let (from, first) = boot.map_or((&part[..], part_at), |b| (b, 0));
                    let at = (((i - first) * PAGE_SIZE) as usize).min(from.len());
                    let page = &from[at..from.len().min(at + PAGE_SIZE as usize)];
                    let fresh = pagecache::frame_with(page).ok_or(Errno::NoMem)?;
                    copied += page.len() as u64;
                    pagecache::insert(dev, ino, pg, stamp, fresh)
                }
            };
            self.space
                .lock()
                .map_4k(va, frame, leaf)
                .inspect_err(|_| pmm::free_frame(frame))
                .map_err(map_err)?;
        }
        Ok(copied)
    }

    /// POSIX `mprotect`: give the mapped pages in `[addr, addr + len)` the
    /// protection `prot`. Pages of the mmap window reserved with
    /// `PROT_NONE` are mapped (zeroed) when they become accessible;
    /// `PROT_NONE` makes pages kernel-only, so user accesses fault. Pages
    /// still shared after `fork` stay copy-on-write. W^X as for `mmap`.
    pub fn mprotect(&self, addr: u64, len: u64, prot: u64) -> KResult<()> {
        let len = len
            .checked_next_multiple_of(PAGE_SIZE)
            .ok_or(Errno::Inval)?;
        let end = addr.checked_add(len).ok_or(Errno::NoMem)?;
        if !addr.is_multiple_of(PAGE_SIZE) || end > elf::MAX_VADDR.max(USER_STACK_TOP) {
            return Err(Errno::Inval);
        }
        let jit = self.in_jit_window(addr, len);
        let pte = if jit {
            jit_flags(prot)?
        } else {
            prot_flags(prot)?
        };
        let window = jit || self.in_mmap_window(addr, len);
        let mut space = self.space.lock();
        // Shared buffers and device mappings are owned by their provider.
        // The native C ABI must not turn them into executable mappings.
        if prot & 6 != 0
            && space.used(addr, end).any(|va| {
                space
                    .translate(va)
                    .map(|(_, fl)| fl)
                    .or_else(|| space.lazy_flags(va))
                    .is_some_and(|fl| {
                        fl & flags::READ_ONLY_VIEW != 0
                            || (!self.is_linux() && prot & 4 != 0 && fl & flags::NOT_OWNED != 0)
                    })
            })
        {
            return Err(Errno::Acces);
        }
        // Where nothing is to be promised, empty ranges are passed over.
        let promises = window && pte.is_some();
        let mut used = space.used(addr, end);
        let mut every = (addr..end).step_by(PAGE_SIZE as usize);
        while let Some(va) = if promises { every.next() } else { used.next() } {
            // A frame others share (the page cache's, or a parent's after
            // fork) must not become writable in place: copy on write.
            let shared = space.translate(va).is_some_and(|(ph, fl)| {
                fl & flags::NOT_OWNED == 0 && pmm::is_shared(ph & !(PAGE_SIZE - 1))
            });
            let changed = space.update_flags(va, |old| match pte {
                None => old & !flags::USER,
                Some(new) => {
                    let mut f =
                        (old & (flags::COW | flags::NOT_OWNED | flags::READ_ONLY_VIEW)) | new;
                    if shared && f & flags::WRITABLE != 0 {
                        f |= flags::COW;
                    }
                    if f & flags::COW != 0 {
                        f &= !flags::WRITABLE; // the first write still copies
                    }
                    f
                }
            });
            if !changed
                && window
                && let Some(fl) = pte
            {
                map_lazy(&mut space, va, 1, fl).map_err(map_err)?;
            }
        }
        drop(space);
        // Other CPUs may cache the old permissions until they flush.
        crate::memory::tlb::flush_others();
        Ok(())
    }

    /// Linux `munmap` for anonymous memory: unmap the pages and free their
    /// frames. With other threads alive, another CPU may still cache the
    /// old translations, so the frames are freed once every CPU has
    /// flushed its TLB (`memory::tlb`).
    pub fn munmap(&self, addr: u64, len: u64) -> KResult<()> {
        let len = len
            .checked_next_multiple_of(PAGE_SIZE)
            .ok_or(Errno::Inval)?;
        if len == 0 || !(self.in_mmap_window(addr, len) || self.in_jit_window(addr, len)) {
            return Err(Errno::Inval);
        }
        crate::memory::tlb::drain();
        let now = self.single_threaded();
        let mut later = Vec::new();
        let mut space = self.space.lock();
        for va in space.used(addr, addr + len) {
            let Some((_, fl)) = space.translate(va) else {
                space.unmap_4k(va); // forgets a promised page
                continue;
            };
            if let Some(frame) = space.unmap_4k(va)
                && fl & flags::NOT_OWNED == 0
            {
                if now {
                    pmm::free_frame(frame);
                } else {
                    later.push(frame);
                }
            }
        }
        drop(space);
        crate::memory::tlb::free_later(later);
        forget_named(&mut self.named.lock(), addr, addr + len);
        // Shared regions no longer mapped anywhere here can go. Only with
        // one thread: then no other CPU can hold a stale TLB entry for
        // their frames (with more, they stay until exit, as before).
        if now {
            self.shm_maps
                .lock()
                .retain(|&(s, l, _)| !(s >= addr && s + l <= addr + len));
        }
        Ok(())
    }

    /// Linux `mremap`: shrink in place, or grow by moving the frames to a
    /// new, larger range (`may_move`), with zeroed pages after them.
    pub fn mremap(&self, old: u64, old_len: u64, new_len: u64, may_move: bool) -> KResult<u64> {
        let up = |n: u64| n.checked_next_multiple_of(PAGE_SIZE).ok_or(Errno::Inval);
        let (old_len, new_len) = (up(old_len)?, up(new_len)?);
        if new_len == 0 || !self.in_mmap_window(old, old_len) {
            return Err(Errno::Inval);
        }
        if new_len <= old_len {
            if new_len < old_len {
                self.munmap(old + new_len, old_len - new_len)?;
            }
            return Ok(old);
        }
        if !may_move {
            return Err(Errno::NoMem);
        }
        let extra = (new_len - old_len) / PAGE_SIZE;
        if too_large(extra) {
            return Err(Errno::NoMem);
        }
        let mut space = self.space.lock();
        // Shared memory and devices stay where they were mapped: what keeps
        // their frames alive, and read-only, is noted by address.
        if space.used(old, old + old_len).any(|va| {
            space
                .translate(va)
                .map(|(_, fl)| fl)
                .or_else(|| space.lazy_flags(va))
                .is_some_and(|fl| fl & (flags::NOT_OWNED | flags::READ_ONLY_VIEW) != 0)
        }) {
            return Err(Errno::Inval);
        }
        let new = self.reserve(new_len)?;
        for off in space.used(old, old + old_len).map(|va| va - old) {
            if space.lazy_flags(old + off).is_some() {
                space.move_promise(old + off, new + off).map_err(map_err)?;
            } else if let Some((_, fl)) = space.translate(old + off)
                && let Some(frame) = space.unmap_4k(old + off)
            {
                space
                    .map_4k(new + off, frame, fl & 0xFFF | fl & flags::NO_EXECUTE)
                    .map_err(map_err)?;
            }
        }
        map_lazy(
            &mut space,
            new + old_len,
            extra,
            flags::WRITABLE | flags::NO_EXECUTE,
        )
        .map_err(map_err)?;
        drop(space);
        // File names move with their pages.
        let mut named = self.named.lock();
        let end = old + old_len;
        let moved: Vec<Named> = named
            .iter()
            .filter(|n| n.start < end && old < n.end)
            .map(|n| {
                let (s, e) = (n.start.max(old), n.end.min(end));
                Named {
                    start: new + (s - old),
                    end: new + (e - old),
                    off: n.off + (s - n.start),
                    name: n.name.clone(),
                }
            })
            .collect();
        forget_named(&mut named, old, end);
        named.extend(moved);
        Ok(new)
    }

    fn reserve(&self, len: u64) -> KResult<u64> {
        let start = self.mmap_next.fetch_add(len, Ordering::SeqCst);
        if start
            .checked_add(len)
            .is_none_or(|e| e > self.mmap_end.load(Ordering::SeqCst))
        {
            return Err(Errno::NoMem);
        }
        Ok(start)
    }

    /// Map descriptor `f`: a shared-memory region is mapped shared; any
    /// other file is copied into fresh private pages (a private, read-write
    /// copy: changes are not written back). Returns (address, bytes).
    pub fn mmap_file(&self, f: FileRef) -> KResult<(u64, u64)> {
        let access = if f.access_mode() == 0 {
            flags::READ_ONLY_VIEW
        } else {
            flags::WRITABLE
        };
        if let Some(s) = f.clone().shm() {
            let len = s.frames.len() as u64 * PAGE_SIZE;
            let start = self.reserve(len)?;
            // Keep the region alive first: even a half-done mapping must
            // never outlive its frames.
            self.shm_maps.lock().push((start, len, s.clone()));
            let mut space = self.space.lock();
            for (i, &fr) in s.frames.iter().enumerate() {
                space
                    .map_4k(
                        start + i as u64 * PAGE_SIZE,
                        fr,
                        flags::USER | access | flags::NO_EXECUTE | flags::NOT_OWNED,
                    )
                    .map_err(map_err)?;
            }
            return Ok((start, len));
        }
        const MAX: usize = 64 << 20;
        let mut data = Vec::new();
        let mut buf = alloc::vec![0u8; 64 * 1024];
        loop {
            let n = f.read(&mut buf)?;
            if n == 0 {
                break;
            }
            if data.len() + n > MAX || data.try_reserve(n).is_err() {
                return Err(Errno::NoMem);
            }
            data.extend_from_slice(&buf[..n]);
        }
        if data.is_empty() {
            return Err(Errno::Inval);
        }
        let start = self.mmap_anon(data.len() as u64)?;
        write_user(&self.space.lock(), start, &data);
        Ok((start, data.len() as u64))
    }

    /// `clone` with `CLONE_THREAD`: a new thread resuming with `regs` and
    /// FS base `fs_base`.
    /// `settid`: user addresses where the new thread's id is stored before
    /// it runs (clone's CLONE_PARENT_SETTID and CLONE_CHILD_SETTID), so
    /// that it never sees its own id unset (glibc reads it at once).
    pub fn spawn_thread_regs(
        self: &Arc<Self>,
        regs: UserRegs,
        fs_base: u64,
        settid: [u64; 2],
        thread_sig: ThreadSignals,
    ) -> KResult<ThreadId> {
        if !user_address(regs.rip) || !user_address(regs.rsp) {
            return Err(Errno::Inval);
        }
        let mut list = self.threads.lock();
        if list.len() >= 4 * MAX_THREADS {
            list.retain(|&t| !sched::is_finished(t));
        }
        if list.iter().filter(|&&t| !sched::is_finished(t)).count() >= MAX_THREADS {
            return Err(Errno::Again);
        }
        let tid = sched::spawn_user(
            alloc::format!("{}.t", self.name()),
            self.clone(),
            move || {
                sched::set_fs_base(fs_base);
                let me = sched::current() as u32;
                for at in settid.into_iter().filter(|&a| a != 0) {
                    let _ = crate::syscall::user::copy_to_user(at, &me.to_le_bytes());
                }
                set_thread_signals(thread_sig);
                // SAFETY: `regs` validated above; CR3 is this process.
                unsafe { crate::arch::syscall::enter_user_regs(&regs) }
            },
        );
        list.push(tid);
        Ok(tid)
    }

    pub fn main_tid(&self) -> ThreadId {
        self.tid.load(Ordering::SeqCst)
    }

    /// Start another thread in this process at `entry` with stack `rsp`.
    pub fn spawn_thread(self: &Arc<Self>, entry: u64, rsp: u64) -> KResult<ThreadId> {
        // iretq to a non-canonical address would fault in the kernel.
        if entry >= crate::memory::vmm::USER_END
            || rsp >= crate::memory::vmm::USER_END
            || entry == 0
        {
            return Err(Errno::Inval);
        }
        let mut list = self.threads.lock();
        // Finished threads stay listed until joined (`thread_join` looks
        // them up). Only threads nobody joins are dropped, once many pile up.
        if list.len() >= 4 * MAX_THREADS {
            list.retain(|&t| !sched::is_finished(t));
        }
        if list.iter().filter(|&&t| !sched::is_finished(t)).count() >= MAX_THREADS {
            return Err(Errno::Again);
        }
        let tid = sched::spawn_user(
            alloc::format!("{}.t", self.name()),
            self.clone(),
            move || {
                // SAFETY: CR3 is this process; bad addresses only fault in ring 3.
                unsafe { crate::arch::syscall::enter_user(entry, rsp) }
            },
        );
        list.push(tid);
        Ok(tid)
    }
}

/// Wait for a process to finish, forget it, and return its exit code.
pub fn wait(p: &Process) -> i64 {
    sched::join(p.tid.load(Ordering::SeqCst));
    let extra = p.threads.lock().clone();
    for t in extra {
        sched::join(t);
    }
    PROCS.lock().remove(&p.pid);
    p.exit_code()
}

/// Terminate the calling process with `code`.
pub fn exit_current(code: i64) -> ! {
    if let Some(p) = sched::current_process()
        && !p.exiting.swap(true, Ordering::SeqCst)
    {
        // Native handlers can re-raise a CPU fault before exiting too.
        if code < 0 && !p.is_linux() {
            report_crash(&p, "native");
        }
        if code != 0 && p.is_linux() {
            let why = if code < 0 {
                // A CPU exception is encoded as its vector (`killed_by`).
                alloc::format!("killed by signal {}", linux_status(code) & 0x7f)
            } else {
                alloc::format!("exit {}", code)
            };
            report_failures(&p, &why);
            report_crash(&p, &why);
        }
        if p.is_linux() {
            let (mapped, touched, _) = p.space.lock().usage();
            crate::memory::usage::ended(&p, mapped, touched);
        }
        p.exit_code.store(code, Ordering::SeqCst);
        crate::memory::tlb::drain();
        // Close files now so pipe readers see EOF without waiting for reaping.
        let fds = core::mem::take(&mut *p.fds.lock());
        drop(fds);
        crate::syscall::release_display(p.pid);
        crate::gfx::process_exited(p.pid);
        crate::drivers::hda::capture::process_exited(p.pid);
        if p.sandbox.lock().audio {
            crate::drivers::hda::service_exited();
        }
        // The whole process ends: stop its other threads too.
        if !p.threads.lock().is_empty() {
            kill(&p);
        }
        // Children nobody can wait for any more remove themselves; finished
        // ones go now.
        let kids: Vec<Arc<Process>> = PROCS
            .lock()
            .values()
            .filter(|c| c.ppid.load(Ordering::SeqCst) == p.pid)
            .cloned()
            .collect();
        for c in kids {
            c.ppid.store(1, Ordering::SeqCst);
            c.orphan.store(true, Ordering::SeqCst);
            if c.ready_to_reap.load(Ordering::SeqCst) {
                PROCS.lock().remove(&c.pid);
            }
        }
        // Pair with the parent's store to orphan and load of ready_to_reap.
        // At least one side sees the other store, even if both exit on
        // different CPUs before the scheduler marks either thread finished.
        // A live parent still waits for the scheduler's completion as usual.
        p.ready_to_reap.store(true, Ordering::SeqCst);
        if p.orphan.load(Ordering::SeqCst) {
            PROCS.lock().remove(&p.pid);
        }
        if let Some(parent) = get(p.ppid.load(Ordering::SeqCst)) {
            send_signal(&parent, sig::SIGCHLD);
        }
        CHILD_EXITED.wake_all();
    }
    sched::exit()
}

/// End only the calling thread (the main thread ends the whole process).
pub fn exit_thread(code: i64) -> ! {
    match sched::current_process() {
        Some(p) if p.main_tid() != sched::current() => {
            drop(p);
            sched::exit()
        }
        _ => exit_current(code),
    }
}

/// Exit code of a process that was killed (like Unix signal 9).
pub const KILLED: i64 = -9;

/// Is the calling process marked for termination?
pub fn interrupted() -> bool {
    sched::current_process().is_some_and(|p| p.killed.load(Ordering::SeqCst))
}

/// For blocking loops: `EINTR` once the caller has been killed, so the
/// syscall unwinds and the process exits on its way back to user mode.
pub fn check_interrupt() -> KResult<()> {
    let signalled = sched::current_process().is_some_and(|p| signal_pending(&p));
    if interrupted() || signalled {
        Err(Errno::Intr)
    } else {
        Ok(())
    }
}

/// Exit now if the current process was killed (called on return to ring 3).
pub fn exit_if_killed() {
    if interrupted() {
        exit_current(KILLED);
    }
}

/// Is `pid` a (grand)child of `ancestor`?
pub fn is_descendant(pid: Pid, ancestor: Pid) -> bool {
    let procs = PROCS.lock();
    let mut cur = pid;
    for _ in 0..64 {
        match procs.get(&cur) {
            Some(p) if p.ppid.load(Ordering::SeqCst) == ancestor => return true,
            Some(p) if p.ppid.load(Ordering::SeqCst) != 0 => cur = p.ppid.load(Ordering::SeqCst),
            _ => return false,
        }
    }
    false
}

/// May `caller` kill `target`? Kernel-started processes (init, services
/// started by the kernel) are never killable from user space. Otherwise an
/// unrestricted process may kill anything; a sandboxed one only its own
/// descendants.
pub fn may_kill(caller: &Process, target: &Process) -> bool {
    if target.ppid.load(Ordering::SeqCst) == 0 {
        return false;
    }
    let admin = caller.sandbox.lock().is_admin();
    admin || is_descendant(target.pid, caller.pid)
}

/// Mark `p` killed and wake its thread so it notices promptly.
/// Safe from interrupt context (spin locks only).
pub fn kill(p: &Process) {
    p.killed.store(true, Ordering::SeqCst);
    sched::wake(p.tid.load(Ordering::SeqCst));
    // SpinLock masks interrupts, so this is safe from interrupt context.
    for &t in p.threads.lock().iter() {
        sched::wake(t);
    }
}

/// Interrupt every descendant of `ancestor` (not `ancestor` itself), as
/// Ctrl+C does: SIGINT, which ends programs that do not handle it.
/// Returns how many processes were signalled.
pub fn kill_descendants(ancestor: Pid) -> usize {
    signal_descendants(ancestor, sig::SIGINT)
}

pub(crate) fn signal_descendants(ancestor: Pid, signal: u64) -> usize {
    let victims: Vec<Arc<Process>> = PROCS.lock().values().cloned().collect();
    let mut n = 0;
    for v in victims {
        if !v.killed.load(Ordering::SeqCst) && is_descendant(v.pid, ancestor) {
            send_signal(&v, signal);
            n += 1;
        }
    }
    n
}

/// Process whose children Ctrl+C on the text console kills (the shell).
pub static CONSOLE_LEADER: AtomicU64 = AtomicU64::new(0);

/// A session shell keeps its claim until it exits, including while a job
/// inherits stdin. A terminal window must never replace the console shell.
pub(crate) fn claim_console(p: &Process) -> KResult<u64> {
    if !p.sandbox.lock().session_access()
        || crate::input::grabbed()
        || !p.fd(0).is_ok_and(|fd| fd.is_console())
    {
        return Err(Errno::Perm);
    }
    let old = CONSOLE_LEADER.load(Ordering::SeqCst);
    if old != 0 && old != p.pid && get(old).is_some_and(|shell| !finished(&shell)) {
        return Err(Errno::Busy);
    }
    CONSOLE_LEADER
        .compare_exchange(old, p.pid, Ordering::SeqCst, Ordering::SeqCst)
        .map(|_| 0)
        .map_err(|_| Errno::Busy)
}

/// Ctrl+C on the console (interrupt context).
pub fn console_interrupt() {
    let leader = CONSOLE_LEADER.load(Ordering::SeqCst);
    if leader != 0 && kill_descendants(leader) > 0 {
        crate::kprint!("^C\n");
    }
}

/// Called by exception handlers when the fault came from ring 3.
pub fn kill_current(vector: u8, what: &str, rip: u64) -> ! {
    if let Some(p) = sched::current_process() {
        crate::kprintln!(
            "[proc] pid {} ({}) killed: {} at rip {:#x} in {}",
            p.pid,
            p.name(),
            what,
            rip,
            p.place(rip)
        );
    }
    exit_current(killed_by(vector))
}

/// A fault in user code (before the process's handler, if any, runs):
/// kept for the report if the process then ends badly.
pub fn note_fault(what: &'static str, rip: u64, addr: u64) {
    if let Some(p) = sched::current_process() {
        *p.last_fault.lock() = Some((what, rip, addr));
    }
}

/// A Linux program ends badly (`why`): where its last fault was.
fn report_crash(p: &Process, why: &str) {
    let Some((what, rip, addr)) = *p.last_fault.lock() else {
        return;
    };
    crate::kprintln!(
        "[crash] pid {} {} ({}): its last fault: {} at rip {:#x} in {}, address {:#x}",
        p.pid,
        p.name(),
        why,
        what,
        rip,
        p.place(rip),
        addr
    );
}
