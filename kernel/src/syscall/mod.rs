// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Sefar core and C extensions, see docs/abi/{syscalls-v0,sefar-c-v1}.md.

mod linux;
mod linux_net;
pub mod linux_proc;
mod posix;
mod sefar;
pub mod unix;
pub mod user;

use crate::arch::syscall::SyscallFrame;
use crate::errno::{Errno, KResult};
use crate::fs::file::FileRef;
use crate::fs::perm;
use crate::fs::{self, file};
use crate::memory::vmm::USER_END;
use crate::process::{self, Process};
use crate::{sched, time};
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use user::{check_range, copy_from_user, copy_path, copy_to_user, put_u64s};

pub mod nr {
    /// The numbers, and `name` for reports.
    macro_rules! numbers {
        ($($(#[$doc:meta])* $name:ident = $n:literal,)*) => {
            $($(#[$doc])* pub const $name: u64 = $n;)*
            /// The call's name ("?" for an unknown number).
            pub fn name(n: u64) -> &'static str {
                match n {
                    $($n => stringify!($name),)*
                    _ => super::sefar::name(n),
                }
            }
        };
    }
    numbers! {
        EXIT = 0,
        WRITE = 1,
        READ = 2,
        OPEN = 3,
        CLOSE = 4,
        YIELD = 5,
        SLEEP_MS = 6,
        SPAWN = 7,
        WAIT = 8,
        STAT = 9,
        READDIR = 10,
        PIPE = 11,
        GETPID = 12,
        SYSINFO = 13,
        UNLINK = 14,
        MKDIR = 15,
        PS = 16,
        FB_ACQUIRE = 17,
        INPUT_POLL = 18,
        MMAP_ANON = 19,
        FD_READY = 20,
        FB_RELEASE = 21,
        DUP2 = 22,
        SOCKET = 23,
        CONNECT = 24,
        BIND = 25,
        LISTEN = 26,
        ACCEPT = 27,
        SENDTO = 28,
        RECVFROM = 29,
        PING = 30,
        NETINFO = 31,
        SANDBOX = 32,
        AUDIT = 33,
        KILL = 34,
        CONSOLE_LEADER = 35,
        POWER = 36,
        GETRANDOM = 37,
        CLOCK = 38,
        GETUID = 39,
        SETUID = 40,
        THREAD_SPAWN = 41,
        THREAD_EXIT = 42,
        THREAD_JOIN = 43,
        POLL = 44,
        SHM_OPEN = 45,
        MMAP_FD = 46,
        CHMOD = 47,
        CHOWN = 48,
        PERM = 49,
        CONSENT_ASK = 50,
        CONSENT_NEXT = 51,
        CONSENT_REPLY = 52,
        AUDIT_READ = 53,
        CONSENT_GRANTS = 54,
        CONSENT_REVOKE = 55,
        DISK_LIST = 56,
        INSTALL = 57,
        AGENT_BEGIN = 58,
        UNDO_LIST = 59,
        UNDO = 60,
        UNDO_KEEP = 61,
        /// Battery and AC adapter state (power::pack); 0: nothing known.
        BATTERY = 62,
        SET_CLOCK = 63,
        PCI_LIST = 64,
        WIFI = 65,
        PTY = 66,
        UNIX = 67,
        MUNMAP = 68,
        /// Move a file or folder on the same disk; never replaces one.
        RENAME = 69,
        /// Bytes in all and free on the disk holding a path.
        DISK_SPACE = 70,
        /// Boot splash: init reports a stage, or `u64::MAX` to show the log.
        SPLASH = 71,
        /// Check this process's file operations as another user (root only).
        FS_AS = 72,
        /// Start programs as another user, confined to some folders (root only).
        SPAWN_AS = 73,
        /// MKGI: claim a display device (driver programs, root only).
        GFX_CLAIM = 74,
        /// MKGI: map a BAR of the claimed device.
        GFX_MAP_BAR = 75,
        /// MKGI: the picture after a mode change.
        GFX_SET_SCANOUT = 76,
        /// MKGI: the desktop asks the driver (a mode); waits for the answer.
        GFX_REQUEST = 77,
        /// MKGI: the driver answers the last request and waits for the next.
        GFX_NEXT = 78,
        /// MKGI: the driver's list of modes (for Settings > Display).
        GFX_MODES = 79,
        /// Start the display driver in a `.sr` package signed with the
        /// Sefar OS key, for a card this computer has.
        DRIVER_START = 80,
        AUDIO_WRITE = 81,
        ARCH_PRCTL = 82,
        FUTEX = 83,
        /// Spawn with explicit (parent fd, child fd) pairs.
        SPAWN_FDS = 84,
        /// Drop all capabilities before starting a child with explicit fds.
        SPAWN_WORKER = 85,
        GPU = 86,
        AUDIO_HDMI = 87,
        /// Compiled code: 0 run it, 1 write it (this thread), 2 may I?
        JIT_VIEW = 88,
        /// The microphone: 0 ask the person, 1 is there one, and for the
        /// sound service 2 start for a program, 3 read, 4 stop.
        MIC = 89,
        /// Update the running system from an open `.update` file.
        SYSTEM_UPDATE = 90,
        /// Read /disk/system.cfg again and apply what changed.
        CONFIG_LOAD = 91,
        /// Let go of the drive at /media/NAME, to pull it out.
        EJECT = 92,
        INPUT_WAIT = 93,
        SPAWN_LIMITED = 94,
    }
    // The C ABI already uses KILL for the POSIX signal operation.
    pub const TERMINATE: u64 = KILL;
}

pub(crate) const MAX_IO: usize = 64 * 1024;
/// `spawn` stdin/stdout argument meaning "use my own fd 0 / 1".
const INHERIT: u64 = u64::MAX;

/// Called from `syscall_entry` with interrupts enabled.
pub extern "C" fn dispatch(f: &mut SyscallFrame) {
    // sysret to a non-canonical RIP faults in ring 0; refuse it here.
    if f.rip >= USER_END {
        process::kill_current(13, "non-canonical return address", f.rip);
    }
    let Some(p) = sched::current_process() else {
        f.rax = (-(Errno::Fault as i64)) as u64;
        return;
    };
    if !cfg!(feature = "native-only") && p.is_linux() {
        posix::dispatch(p, f, linux::decode(f.rax));
        return;
    }
    if let Some(op) = sefar::decode(f.rax) {
        if !sefar::permitted(&p, op, f) {
            f.rax = (-(Errno::Perm as i64)) as u64;
            return;
        }
        posix::dispatch(p, f, op);
        return;
    }
    let (a, b, c, d, e, g) = (f.rdi, f.rsi, f.rdx, f.r10, f.r8, f.r9);
    // The desktop's slow calls are kept (/proc/sefar-locks); its sleep
    // between two passes of its loop is not one.
    let call = f.rax;
    let timed = crate::input::owner() == p.pid
        && call != nr::INPUT_WAIT
        && call != nr::SLEEP_MS
        && call != nr::YIELD;
    let start = if timed { crate::time::now_us() } else { 0 };
    let desktop = crate::input::owner() == p.pid;
    if desktop {
        crate::lockup::call(Some(call));
    }
    let r = match f.rax {
        nr::EXIT => {
            drop(p);
            process::exit_current(a as i64)
        }
        nr::WRITE => sys_write(&p, a, b, c),
        nr::READ => sys_read(&p, a, b, c),
        nr::OPEN => sys_open(&p, a, b, c),
        nr::CLOSE => p.close_fd(a).map(|_| 0),
        nr::YIELD => {
            sched::yield_now();
            Ok(0)
        }
        nr::SLEEP_MS => {
            time::sleep_ms(a.min(3_600_000));
            Ok(0)
        }
        nr::SPAWN => sys_spawn(&p, a, b, c, d, SpawnFiles::Streams(e, g)),
        nr::SPAWN_FDS => sys_spawn(&p, a, b, c, d, SpawnFiles::Map(e, g)),
        nr::JIT_VIEW => match a {
            0 | 1 => p.jit_view(Some(a == 1)),
            2 => p.jit_view(None),
            _ => Err(Errno::Inval),
        },
        nr::SPAWN_WORKER => sys_spawn(&p, a, b, c, d, SpawnFiles::Worker(e, g)),
        nr::WAIT => sys_wait(&p, a, b, c),
        nr::STAT => sys_stat(&p, a, b, c),
        nr::READDIR => sys_readdir(&p, a, b, c, d),
        nr::PIPE => sys_pipe(&p, a),
        nr::PTY => sys_pty(&p, a, b, c, d),
        nr::UNIX => sys_unix(&p, a, b, c, d, e, g),
        nr::MUNMAP => p.munmap(a, b).map(|_| 0),
        nr::GETPID => Ok(p.pid),
        nr::SYSINFO => sys_sysinfo(a),
        nr::UNLINK => native_path(a, b, false).and_then(|path| unlink_path(&p, &path)),
        nr::MKDIR => native_path(a, b, false).and_then(|path| mkdir_path(&p, &path)),
        nr::RENAME => (|| {
            let old = native_path(a, b, false)?;
            let new = native_path(c, d, false)?;
            rename_path(&p, &old, &new, true)
        })(),
        nr::DISK_SPACE => sys_disk_space(&p, a, b, c),
        nr::SPLASH => sys_splash(&p, a),
        nr::FS_AS => sys_fs_as(&p, a),
        nr::SPAWN_AS => sys_spawn_as(&p, a, b, c),
        nr::GPU => crate::gfx::api::call(&p, a, b, c, d, e),
        nr::GFX_CLAIM => crate::gfx::claim(&p, a),
        nr::GFX_MAP_BAR => crate::gfx::map_bar(&p, a, b != 0, c),
        nr::GFX_SET_SCANOUT => crate::gfx::set_scanout(&p, a, b, c, d),
        nr::GFX_REQUEST => crate::gfx::request(&p, a, b, c),
        nr::GFX_NEXT => crate::gfx::next(&p, a, b, c),
        nr::GFX_MODES => crate::gfx::set_modes(&p, a, b),
        nr::DRIVER_START => (|| {
            let path = native_path(a, b, true)?;
            crate::gfx::driver_start(&p, &path, c, d)
        })(),
        // The thread's FS base (thread-local storage of C programs on
        // relibc): the same call Linux programs make.
        nr::ARCH_PRCTL => posix::arch_prctl(a, b),
        // Wait on and wake a 32-bit word (locks of C programs on relibc):
        // Linux's futex, arguments in Linux's order.
        nr::FUTEX => linux_proc::futex(&p, a, b, c, d, g),
        nr::AUDIO_HDMI => {
            if (3..=6).contains(&a) && crate::input::owner() == p.pid {
                crate::drivers::hda::hdmi::output(a)
            } else if !p.sandbox.lock().is_admin() {
                Err(Errno::Perm)
            } else if (3..=6).contains(&a) {
                crate::drivers::hda::hdmi::output(a)
            } else if a == 2 {
                crate::drivers::hda::hdmi::request(true, true)
            } else if a > 1 {
                Err(Errno::Inval)
            } else {
                crate::drivers::hda::hdmi::select(a == 1)
            }
        }
        nr::AUDIO_WRITE => (|| {
            if !p.sandbox.lock().audio {
                return Err(Errno::Perm);
            }
            let data = copy_from_user(a, (b as usize).min(MAX_IO))?;
            crate::drivers::hda::write(&data).map(|n| n as u64)
        })(),
        nr::MIC => sys_mic(&p, a, b, c),
        nr::DISK_LIST if p.sandbox.lock().is_sandboxed() => Err(Errno::Perm),
        nr::PS => session_ps(&p).and_then(|t| {
            let n = t.len().min(b as usize);
            copy_to_user(a, &t.as_bytes()[..n]).map(|_| n as u64)
        }),
        nr::FB_ACQUIRE => p
            .sandbox
            .lock()
            .require(process::cap::DISPLAY)
            .and_then(|_| sys_fb_acquire(&p, a)),
        nr::SANDBOX => sys_sandbox(&p, a, b, c),
        nr::AUDIT => copy_from_user(a, (b as usize).min(512)).map(|m| {
            crate::audit::record(&p, &String::from_utf8_lossy(&m));
            0
        }),
        nr::INPUT_WAIT => {
            if crate::input::owner() != p.pid {
                Err(Errno::Acces)
            } else {
                crate::input::wait(a);
                Ok(0)
            }
        }
        nr::SPAWN_LIMITED => sys_spawn(&p, a, b, c, d, SpawnFiles::Limited(e)),
        nr::INPUT_POLL => sys_input_poll(&p, a, b),
        nr::MMAP_ANON => p.mmap_anon(a),
        nr::FD_READY => p.fd(a).map(|f| f.ready() as u64),
        nr::FB_RELEASE => {
            if crate::input::owner() != p.pid {
                Err(Errno::Inval)
            } else {
                release_display(p.pid);
                Ok(0)
            }
        }
        nr::DUP2 => p.dup2(a, b),
        nr::KILL => sys_kill(&p, a, b),
        nr::GETUID => Ok(p.sandbox.lock().uid as u64),
        nr::SETUID => sys_setuid(&p, a),
        nr::THREAD_SPAWN => p.spawn_thread(a, b),
        nr::THREAD_EXIT => {
            drop(p);
            process::exit_thread(a as i64)
        }
        nr::THREAD_JOIN => sys_thread_join(&p, a),
        nr::POLL => sys_poll(&p, a, b, c),
        nr::SHM_OPEN => sys_shm_open(&p, a, b, c),
        nr::CHMOD => sys_chmod(&p, a, b, c),
        nr::CHOWN => sys_chown(&p, a, b, c),
        nr::PERM => native_path(a, b, true)
            .and_then(|path| p.sandbox.lock().check_read(&path).map(|_| path))
            .and_then(|path| perm::check(fs_uid(&p), &path, 0).map(|_| path))
            .and_then(|path| perm::info(&path))
            .and_then(|(u, m)| put_u64s(c, &[u as u64, m as u64]))
            .map(|_| 0),
        nr::CONSENT_ASK => sys_consent_ask(&p, a, b, c, d, e, g),
        nr::CONSENT_NEXT => {
            let mut tmp = alloc::vec![0u8; (b as usize).min(4096)];
            crate::consent::next(&p, &mut tmp)
                .and_then(|n| copy_to_user(a, &tmp[..n]).map(|_| n as u64))
        }
        nr::CONSENT_REPLY => crate::consent::reply(&p, a, b).map(|_| 0),
        nr::CONSENT_GRANTS => crate::consent::grants(&p).and_then(|t| {
            let n = t.len().min(b as usize);
            copy_to_user(a, &t.as_bytes()[..n]).map(|_| n as u64)
        }),
        // An agent's uid withdraws its permits; anything else is a pid.
        nr::CONSENT_REVOKE if a >= crate::agents::FIRST_UID as u64 => {
            crate::consent::revoke_agent(&p, a as u32).map(|_| 0)
        }
        nr::CONSENT_REVOKE => crate::consent::revoke(&p, a).map(|_| 0),
        nr::AUDIT_READ => sys_audit_read(&p, a, b),
        nr::DISK_LIST => sys_disk_list(a, b),
        nr::INSTALL if c & 2 != 0 => sys_update(&p, Some((a, b)), 0),
        nr::INSTALL => sys_install(&p, a, b, c),
        nr::SYSTEM_UPDATE => sys_update(&p, None, a),
        nr::AGENT_BEGIN => sys_agent_begin(&p, a, b, c, d),
        nr::UNDO_LIST => crate::undo::list(&p).and_then(|t| {
            let n = t.len().min(b as usize);
            copy_to_user(a, &t.as_bytes()[..n]).map(|_| n as u64)
        }),
        // Set the wall clock (timesync, from NTP): the system's own
        // unrestricted programs only. Certificates are checked against it.
        nr::SET_CLOCK => {
            let secs = a as i64;
            if !p.sandbox.lock().is_admin() {
                Err(Errno::Acces)
            // 2020-01-01 .. 2200-01-01: anything else is a mistake.
            } else if !(1_577_836_800..7_258_118_400).contains(&secs) {
                Err(Errno::Inval)
            } else {
                let before = time::unix_now().0;
                time::set_unix(secs, (b as u32).min(999_999));
                crate::audit::record(
                    &p,
                    &alloc::format!("clock set: {} -> {} (Unix seconds)", before, secs),
                );
                Ok(0)
            }
        }
        nr::CONFIG_LOAD | nr::EJECT if !p.sandbox.lock().is_admin() => Err(Errno::Acces),
        nr::CONFIG_LOAD => {
            crate::audit::record(&p, "system.cfg read again");
            crate::config::reload();
            Ok(0)
        }
        nr::EJECT => copy_path(a, b).and_then(|path| fs::eject(&path)).map(|_| 0),
        nr::WIFI => crate::net::wifi::syscall(&p, a, b, c, d),
        nr::PCI_LIST => (|| {
            let t = pci_listing(&p)?;
            let n = t.len().min(b as usize);
            copy_to_user(a, &t.as_bytes()[..n]).map(|_| n as u64)
        })(),
        nr::BATTERY => Ok(crate::power::STATE.load(core::sync::atomic::Ordering::SeqCst)),
        nr::UNDO_KEEP => u32::try_from(a)
            .map_err(|_| Errno::Inval)
            .and_then(|uid| crate::undo::keep(&p, uid))
            .map(|n| n as u64),
        nr::UNDO => u32::try_from(a)
            .map_err(|_| Errno::Inval)
            .and_then(|uid| crate::undo::undo(&p, uid))
            .and_then(|t| {
                let n = t.len().min(c as usize);
                copy_to_user(b, &t.as_bytes()[..n]).map(|_| n as u64)
            }),
        nr::MMAP_FD => {
            let f = p.fd(a);
            f.and_then(|f| p.mmap_file(f)).and_then(|(addr, len)| {
                if b != 0 {
                    put_u64s(b, &[len])?;
                }
                Ok(addr)
            })
        }
        nr::CLOCK => {
            let (secs, us) = time::unix_now();
            put_u64s(a, &[secs as u64, us as u64, time::tz_offset() as u64]).map(|_| 0)
        }
        nr::GETRANDOM => {
            let n = (b as usize).min(4096);
            let mut tmp = alloc::vec![0u8; n];
            crate::random::fill(&mut tmp);
            copy_to_user(a, &tmp).map(|_| n as u64)
        }
        nr::POWER => {
            // Only unrestricted processes may switch the machine off.
            let ok = p.sandbox.lock().is_admin();
            if !ok {
                Err(Errno::Acces)
            } else {
                crate::audit::record(&p, if a == 1 { "reboot" } else { "shutdown" });
                if a <= 1 {
                    let _ = crate::fs::ext2::flush_all();
                    // Every drive writes its own cache to the medium: FAT
                    // writes (the save volume, an install's boot files) do
                    // not ask for it themselves.
                    crate::drivers::block::flush_all();
                }
                match a {
                    0 => crate::acpi::shutdown(),
                    1 => crate::acpi::reboot(),
                    _ => Err(Errno::Inval),
                }
            }
        }
        nr::CONSOLE_LEADER => process::claim_console(&p),
        // A socket needs the network capability, or a permit for some
        // address (each destination is then checked on connect / send).
        nr::SOCKET => {
            let (net, uid, agent_permits) = {
                let s = p.sandbox.lock();
                (
                    s.require(process::cap::NET).is_ok(),
                    s.uid,
                    s.read_roots.is_none(),
                )
            };
            if net || (agent_permits && crate::consent::any_net_permit(uid)) {
                Ok(())
            } else {
                Err(Errno::Acces)
            }
        }
        .and_then(|_| crate::net::socket::Socket::create(a))
        .and_then(|f| p.add_fd(f)),
        nr::CONNECT => crate::consent::check_dest(&p, b as u32, c as u16)
            .and_then(|_| with_sock(&p, a, |s| s.connect(b as u32, c as u16).map(|_| 0))),
        // Serving needs the network capability itself (permits name
        // destinations only).
        nr::BIND | nr::LISTEN if p.sandbox.lock().require(process::cap::NET).is_err() => {
            Err(Errno::Acces)
        }
        nr::BIND => with_sock(&p, a, |s| s.bind(b as u16).map(|p| p as u64)),
        nr::LISTEN => with_sock(&p, a, |s| s.listen(b as u16).map(|_| 0)),
        nr::ACCEPT => sys_accept(&p, a, b),
        nr::SENDTO => {
            let data = copy_from_user(b, (c as usize).min(MAX_IO));
            let data = data
                .and_then(|buf| crate::consent::check_dest(&p, d as u32, e as u16).map(|_| buf));
            data.and_then(|buf| {
                with_sock(&p, a, |s| {
                    s.send_to(&buf, d as u32, e as u16).map(|n| n as u64)
                })
            })
        }
        nr::RECVFROM => sys_recvfrom(&p, a, b, c, d),
        nr::PING if p.sandbox.lock().require(process::cap::NET).is_err() => Err(Errno::Acces),
        nr::PING => crate::net::ping(a as u32, p.pid as u16, b as u16, c.clamp(1, 10_000)),
        nr::NETINFO => sys_netinfo(a),
        _ => Err(Errno::NoSys),
    };
    if desktop {
        crate::lockup::call(None);
    }
    if timed {
        crate::stalls::desktop_call(call, crate::time::now_us().saturating_sub(start));
    }
    // Leave libsefar's default EPIPE semantics alone. A C program can
    // register a handler even for calls shared with libsefar.
    if r == Err(Errno::Pipe) && process::takes_signals(&p, process::sig::SIGPIPE) {
        process::send_signal(&p, process::sig::SIGPIPE);
    }
    f.rax = match r {
        Ok(v) => v,
        Err(e) => (-(e as i64)) as u64,
    };
    if process::signal_pending(&p) {
        linux_proc::deliver(&p, f);
    }
    // `exit_if_killed` does not return for a killed process: a reference
    // held across it would keep the process and all its memory forever.
    drop(p);
    process::exit_if_killed();
}

pub(crate) fn sys_write(p: &Process, fd: u64, buf: u64, len: u64) -> KResult<u64> {
    let f = p.fd(fd)?;
    let data = copy_from_user(buf, (len as usize).min(MAX_IO))?;
    f.write(&data).map(|n| n as u64)
}

pub(crate) fn sys_read(p: &Process, fd: u64, buf: u64, len: u64) -> KResult<u64> {
    let f = p.fd(fd)?;
    let len = (len as usize).min(MAX_IO);
    check_range(buf, len, true)?; // fail fast, before blocking
    let mut tmp = alloc::vec![0u8; len];
    let n = f.read(&mut tmp)?;
    copy_to_user(buf, &tmp[..n])?;
    Ok(n as u64)
}

pub(crate) fn unlink_path(p: &Process, path: &str) -> KResult<u64> {
    p.sandbox.lock().check_write(path)?;
    perm::check_delete(fs_uid(p), path)?;
    crate::undo::note(p, path)?;
    fs::remove(path)?;
    perm::removed(path);
    Ok(0)
}

/// A symbolic link at `path` (already resolved, not followed) to `target`.
/// The target is only text: what it names is checked when it is used.
pub(crate) fn symlink_path(p: &Process, target: &str, path: &str) -> KResult<u64> {
    if fs::stat(path).is_ok() {
        return Err(Errno::Exist);
    }
    p.sandbox.lock().check_write(path)?;
    perm::check_parent(fs_uid(p), path)?;
    crate::undo::note(p, path)?;
    fs::symlink(target, path)?;
    perm::created(path, fs_uid(p), false);
    Ok(0)
}

/// A second name `new` for the file `old` (both resolved). The caller
/// must be able to read and change the file, as well as create `new`.
pub(crate) fn link_path(p: &Process, old: &str, new: &str) -> KResult<u64> {
    {
        let s = p.sandbox.lock();
        s.check_read(old)?;
        s.check_write(old)?;
        s.check_write(new)?;
    }
    perm::check(fs_uid(p), old, perm::R | perm::W)?;
    perm::check_parent(fs_uid(p), new)?;
    crate::undo::note(p, new)?;
    fs::link(old, new)?;
    perm::linked(old, new);
    Ok(0)
}

/// Move `old` to `new` (both resolved, neither followed). Outside the
/// memory tree this is `EXDEV`, and programs copy instead.
pub(crate) fn rename_path(p: &Process, old: &str, new: &str, no_replace: bool) -> KResult<u64> {
    {
        let s = p.sandbox.lock();
        s.check_write(old)?;
        s.check_write(new)?;
    }
    perm::check_delete(fs_uid(p), old)?;
    perm::check_parent(fs_uid(p), new)?;
    // Another case of the same name on the disk (`notes` to `Notes`: FAT
    // ignores case) is the file itself, not a file in the way.
    let case_only = old != new && perm::key(old)? == perm::key(new)?;
    if !case_only && fs::stat(new).is_ok() {
        if no_replace {
            return Err(Errno::Exist);
        }
        perm::check_delete(fs_uid(p), new)?;
    }
    crate::undo::note(p, old)?;
    crate::undo::note(p, new)?;
    fs::rename(old, new)?;
    perm::renamed(old, new);
    Ok(0)
}

/// The target of the link at `path` (resolved, not followed).
pub(crate) fn readlink_path(p: &Process, path: &str) -> KResult<String> {
    p.sandbox.lock().check_read(path)?;
    perm::check(fs_uid(p), path, 0)?;
    fs::readlink(path)
}

pub(crate) fn mkdir_path(p: &Process, path: &str) -> KResult<u64> {
    // Something already there (the root included): EEXIST, as `mkdir -p`
    // expects, before any permission question.
    if fs::components(path)?.is_empty() || fs::stat(path).is_ok() {
        return Err(Errno::Exist);
    }
    p.sandbox.lock().check_write(path)?;
    perm::check_parent(fs_uid(p), path)?;
    crate::undo::note(p, path)?;
    let _turn = MAKING.lock();
    fs::make_dir(path)?;
    perm::created(path, fs_uid(p), true);
    Ok(0)
}

/// A path argument of an Sefar OS call, symbolic links resolved (the last
/// one only if `follow`), so that every check sees the real path.
fn native_path(addr: u64, len: u64, follow: bool) -> KResult<String> {
    fs::resolve(&copy_path(addr, len)?, follow)
}

/// Show an ordinary interactive user only their own processes.
pub(crate) fn session_ps(p: &Process) -> KResult<String> {
    let uid = {
        let sb = p.sandbox.lock();
        if !sb.session_access() {
            return Err(Errno::Perm);
        }
        sb.uid
    };
    if uid == 0 {
        return Ok(sched::table());
    }
    // Snapshot before taking the scheduler lock. Kernel threads and other
    // accounts never appear in an ordinary user's ps output.
    let visible = process::all()
        .into_iter()
        .filter(|q| q.sandbox.lock().uid == uid)
        .map(|q| q.pid)
        .collect::<alloc::collections::BTreeSet<_>>();
    Ok(sched::table_for(|pid| {
        pid.is_some_and(|v| visible.contains(&v))
    }))
}

/// Signed drivers call first_display(). Limit their view to the device
/// assigned at launch and release the sandbox lock before reading PCI.
pub(crate) fn pci_listing(p: &Process) -> KResult<String> {
    let only = {
        let sb = p.sandbox.lock();
        if !sb.session_access() || sb.driver_for.is_some() {
            Some(sb.driver_for.ok_or(Errno::Perm)?)
        } else {
            None
        }
    };
    Ok(crate::pci::listing(only))
}

pub(crate) fn uid(p: &Process) -> u32 {
    p.sandbox.lock().uid
}

/// The user a process's file operations are checked as: its uid, or the
/// one root set with `fs_as`.
pub(crate) fn fs_uid(p: &Process) -> u32 {
    p.sandbox.lock().file_uid()
}

fn sys_open(p: &Process, path: u64, len: u64, flags: u64) -> KResult<u64> {
    open_path(p, native_path(path, len, true)?, flags)
}

/// Held from the look whether a name exists until its new file has an owner:
/// in between, the file would pass for root's, readable by everyone.
static MAKING: crate::sync::Mutex<()> = crate::sync::Mutex::new(());

/// Open `path` with Sefar OS `flags`, after the sandbox and permission
/// checks (shared with the Linux `open`/`openat`).
pub(crate) fn open_path(p: &Process, path: String, flags: u64) -> KResult<u64> {
    open_or_make(p, path, flags, false)
}

/// `open_path`; `new`: the file must not be there yet (`O_EXCL`).
pub(crate) fn open_or_make(p: &Process, path: String, flags: u64, new: bool) -> KResult<u64> {
    p.sandbox.lock().check_read(&path)?;
    use file::flags as fl;
    let writes = flags & (fl::WRITE | fl::CREATE | fl::TRUNCATE | fl::APPEND) != 0;
    if writes && path_is_regular(&path) {
        p.sandbox.lock().check_write(&path)?;
    }
    // Owner and mode: an existing file needs r and/or w; a new one needs
    // w + x on its directory, and is recorded as the caller's.
    let makes = new || flags & fl::CREATE != 0;
    let turn = (makes || writes).then(|| MAKING.lock());
    let exists = fs::stat(&path).is_ok();
    if new && exists {
        return Err(Errno::Exist);
    }
    let u = fs_uid(p);
    if exists {
        let want =
            if flags & fl::READ != 0 { perm::R } else { 0 } | if writes { perm::W } else { 0 };
        perm::check(u, &path, want)?;
    } else {
        perm::check_parent(u, &path)?;
    }
    if writes && path_is_regular(&path) {
        crate::undo::note(p, &path)?;
    }
    let f = file::open(&path, flags)?;
    if !exists && flags & fl::CREATE != 0 {
        perm::created(&path, u, false);
    }
    drop(turn);
    if !makes && !writes && u != 0 {
        // Another program may have been making this very file: once it is
        // done, ask again, now that the file has its owner.
        drop(MAKING.lock());
        let want =
            if flags & fl::READ != 0 { perm::R } else { 0 } | if writes { perm::W } else { 0 };
        perm::check(u, &path, want)?;
    }
    p.add_fd(f)
}

/// chmod(path, mode): owner or root; needs FS_WRITE.
fn sys_chmod(p: &Process, path: u64, len: u64, mode: u64) -> KResult<u64> {
    let path = native_path(path, len, true)?;
    chmod_path(p, &path, mode)
}

/// chmod for an already absolute path (native and Linux calls).
pub(crate) fn chmod_path(p: &Process, path: &str, mode: u64) -> KResult<u64> {
    let path = String::from(path);
    // A change to the file as any other: only where it may write.
    p.sandbox.lock().check_write(&path)?;
    perm::check(fs_uid(p), &path, 0)?;
    fs::stat(&path)?;
    crate::undo::note(p, &path)?;
    perm::chmod(fs_uid(p), &path, (mode & 0o777) as u16)?;
    Ok(0)
}

/// chown(path, uid): root only.
fn sys_chown(p: &Process, path: u64, len: u64, owner: u64) -> KResult<u64> {
    let path = native_path(path, len, true)?;
    p.sandbox.lock().check_write(&path)?;
    fs::stat(&path)?;
    let owner = u32::try_from(owner).map_err(|_| Errno::Inval)?;
    perm::chown(fs_uid(p), &path, owner)?;
    Ok(0)
}

/// In the pair count of `SPAWN_WORKER`: the worker may compile code while it
/// runs (`Process::mmap_jit`).
const WORKER_JIT: u64 = 1 << 63;
/// The same: the worker may use the graphics card (`Sandbox::card`).
const WORKER_CARD: u64 = 1 << 62;

/// All that a worker (`SPAWN_WORKER`) may open: the system's programs with
/// their data (fonts, languages, time zones), how much memory there is, and
/// the devices that hold nothing. No file of a person is among them.
const WORKER_READS: [&[&str]; 7] = [
    &["bin"],
    &["usr", "share"],
    &["etc", "localtime"],
    &["proc", "meminfo"],
    &["dev", "null"],
    &["dev", "zero"],
    &["dev", "urandom"],
];

enum SpawnFiles {
    Limited(u64),
    Streams(u64, u64),
    Map(u64, u64),
    Worker(u64, u64),
}

fn sys_spawn(
    p: &Process,
    path: u64,
    path_len: u64,
    args: u64,
    args_len: u64,
    files: SpawnFiles,
) -> KResult<u64> {
    p.sandbox.lock().require(process::cap::SPAWN)?;
    let path = native_path(path, path_len, true)?;
    p.sandbox.lock().check_read(&path)?;
    perm::check(fs_uid(p), &path, perm::R)?;
    if args_len as usize > 4096 {
        return Err(Errno::Inval);
    }
    let raw = copy_from_user(args, args_len as usize)?;
    let text = core::str::from_utf8(&raw).map_err(|_| Errno::Inval)?;
    let mut argv: Vec<&str> = text.split('\0').collect();
    if argv.last() == Some(&"") {
        argv.pop();
    }
    if argv.is_empty() {
        argv.push(&path);
    }
    let worker = matches!(files, SpawnFiles::Worker(..));
    let may = |right| matches!(files, SpawnFiles::Worker(_, n) if n & right != 0);
    let (jit, card) = (may(WORKER_JIT), may(WORKER_CARD));
    if jit && card {
        return Err(Errno::Inval);
    }
    let keep = if let SpawnFiles::Limited(mask) = files {
        if mask & !process::cap::ALL != 0 {
            return Err(Errno::Inval);
        }
        mask
    } else {
        process::cap::ALL
    };
    let fds = match files {
        // Nothing of the desktop's: only a place for its own messages.
        SpawnFiles::Limited(_) => {
            let messages: FileRef = Arc::new(fs::file::Messages);
            alloc::vec![None, Some(messages.clone()), Some(messages)]
        }
        SpawnFiles::Streams(stdin, stdout) => {
            let pick = |fd: u64, default: u64| p.fd(if fd == INHERIT { default } else { fd });
            alloc::vec![
                Some(pick(stdin, 0)?),
                Some(pick(stdout, 1)?),
                Some(p.fd(2)?)
            ]
        }
        SpawnFiles::Map(ptr, count) | SpawnFiles::Worker(ptr, count) => {
            let count = if worker {
                count & !(WORKER_JIT | WORKER_CARD)
            } else {
                count
            };
            if count > process::MAX_FDS as u64 {
                return Err(Errno::Inval);
            }
            // Resolve every source against one snapshot. No file descriptor is
            // installed in the parent, even for overlapping or cyclic mappings.
            let mut sources = alloc::vec![None; 3];
            if count != 0 {
                let pairs = copy_from_user(ptr, count as usize * 8)?;
                for pair in pairs.as_chunks::<8>().0 {
                    let src = u32::from_le_bytes(pair[..4].try_into().unwrap()) as usize;
                    let dst = u32::from_le_bytes(pair[4..].try_into().unwrap()) as usize;
                    if dst >= process::MAX_FDS {
                        return Err(Errno::Inval);
                    }
                    if dst >= sources.len() {
                        sources.resize(dst + 1, None);
                    }
                    if sources[dst].replace(src).is_some() {
                        return Err(Errno::Inval);
                    }
                }
            }
            let mut child = alloc::vec![None; sources.len()];
            let parent = p.fds.lock();
            for (dst, src) in sources.iter().enumerate() {
                if let Some(src) = *src {
                    child[dst] = Some(
                        parent
                            .get(src)
                            .and_then(Option::as_ref)
                            .ok_or(Errno::BadF)?
                            .clone(),
                    );
                } else if !worker && dst < 3 {
                    child[dst] = parent.get(dst).cloned().flatten();
                }
            }
            child
        }
    };
    let mut sandbox = p.sandbox.lock().clone();
    sandbox.fs_as = None; // never inherited
    sandbox.driver_for = None;
    sandbox.audio = false;
    sandbox.restrict(keep, None)?;
    sandbox.jit = jit;
    sandbox.card = card;
    if let Some((uid, roots)) = sandbox.spawn_as.take() {
        // Started for the person logged in: their uid, writes confined.
        sandbox.uid = uid;
        sandbox.write_roots = Some(roots);
    }
    if matches!(files, SpawnFiles::Limited(_)) {
        // The desktop can only launch an installed program by its package id.
        // Never replace existing file limits on behalf of another sandbox.
        if !p.sandbox.lock().is_admin()
            || sandbox.read_roots.is_some()
            || sandbox.uid == 0 && sandbox.write_roots.is_some()
        {
            return Err(Errno::Acces);
        }
        let parts = fs::components(&path)?;
        let ["disk", "apps", id, "program"] = parts.as_slice() else {
            return Err(Errno::Inval);
        };
        if !sefar_manifest::valid_id(id) || argv.as_slice() != [*id] {
            return Err(Errno::Inval);
        }
        let mut reads: Vec<Vec<String>> = WORKER_READS
            .iter()
            .map(|r| r.iter().map(|c| String::from(*c)).collect())
            .collect();
        reads.push(parts[..3].iter().map(|c| String::from(*c)).collect());
        // The language and the colours, which the SDK reads at the start.
        reads.push(alloc::vec!["disk".into(), "desktop.cfg".into()]);
        let mut writes = Vec::new();
        for socket in ["/run/wayland-0", "/run/audio/0"] {
            let root: Vec<String> = fs::components(socket)?
                .into_iter()
                .map(String::from)
                .collect();
            reads.push(root.clone());
            writes.push(root);
        }
        sandbox.restrict(
            process::cap::FS_WRITE | process::cap::NET | process::cap::SPAWN,
            Some(writes),
        )?;
        sandbox.read_roots = Some(reads);
        // It draws its own window: with the graphics card too, as the kernel
        // lets every program that shows something. What it starts does not.
        sandbox.card = true;
        crate::audit::record(p, &alloc::format!("launch {} caps={:#x}", id, sandbox.caps));
    }
    if worker {
        // Restrict the child's own copy before it can execute any user code.
        sandbox.restrict(0, Some(Vec::new()))?;
        // Only the system's programs and their data. A worker gets anything
        // else as a descriptor from the program that started it.
        sandbox.read_roots = Some(
            WORKER_READS
                .iter()
                .map(|r| r.iter().map(|c| String::from(*c)).collect())
                .collect(),
        );
    }
    process::spawn_child(p.pid, &path, &argv, fds, sandbox).map(|c| c.pid)
}

/// `nohang != 0`: return EBUSY instead of blocking if still running.
pub(crate) fn sys_wait(p: &Process, pid: u64, code_out: u64, nohang: u64) -> KResult<u64> {
    let child: Arc<Process> = process::get(pid).ok_or(Errno::Child)?;
    if child.ppid.load(core::sync::atomic::Ordering::SeqCst) != p.pid {
        return Err(Errno::Child);
    }
    if code_out != 0 {
        check_range(code_out, 8, true)?;
    }
    if nohang != 0 && !process::finished(&child) {
        return Err(Errno::Busy);
    }
    // Wait in a loop so the waiter itself can be killed (e.g. Ctrl+C on a
    // shell that waits for a child).
    while !process::finished(&child) {
        process::check_interrupt()?;
        sched::sleep_ticks(1);
    }
    let code = process::wait(&child);
    if code_out != 0 {
        put_u64s(code_out, &[code as u64])?;
    }
    Ok(0)
}

fn sys_stat(p: &Process, path: u64, len: u64, out: u64) -> KResult<u64> {
    let path = native_path(path, len, true)?;
    p.sandbox.lock().check_read(&path)?;
    perm::check(fs_uid(p), &path, 0)?;
    let (kind, size) = fs::stat(&path)?;
    put_u64s(out, &[kind.code(), size])?;
    Ok(0)
}

/// Bytes in all and bytes free on the disk holding `path` (`EOPNOTSUPP`
/// for the memory tree, which has no fixed size).
fn sys_disk_space(p: &Process, path: u64, len: u64, out: u64) -> KResult<u64> {
    let path = native_path(path, len, true)?;
    p.sandbox.lock().check_read(&path)?;
    perm::check(fs_uid(p), &path, 0)?;
    fs::stat(&path)?;
    let (bsize, blocks, free) = fs::space(&path).ok_or(Errno::OpNotSupp)?;
    put_u64s(out, &[bsize * blocks, bsize * free])?;
    Ok(0)
}

/// Entries as lines: one kind char ('d', 'f', 'c') followed by the name.
fn sys_readdir(p: &Process, path: u64, len: u64, buf: u64, buf_len: u64) -> KResult<u64> {
    let path = native_path(path, len, true)?;
    p.sandbox.lock().check_read(&path)?;
    perm::check(fs_uid(p), &path, perm::R)?;
    let mut text = String::new();
    for (name, kind) in fs::readdir(&path)? {
        text.push(match kind {
            fs::Kind::Dir => 'd',
            fs::Kind::File => 'f',
            fs::Kind::Device(_) => 'c',
            fs::Kind::Symlink => 'l',
            fs::Kind::Socket => 's',
        });
        text.push_str(&name);
        text.push('\n');
    }
    if text.len() > buf_len as usize {
        return Err(Errno::Range);
    }
    copy_to_user(buf, text.as_bytes())?;
    Ok(text.len() as u64)
}

fn sys_pipe(p: &Process, out: u64) -> KResult<u64> {
    check_range(out, 16, true)?;
    let (r, w) = file::pipe();
    let rfd = p.add_fd(r)?;
    let wfd = match p.add_fd(w) {
        Ok(fd) => fd,
        Err(e) => {
            let _ = p.close_fd(rfd);
            return Err(e);
        }
    };
    put_u64s(out, &[rfd, wfd])?;
    Ok(0)
}

/// Pseudo-terminals. 0: open a pair sized `b` columns by `c` rows, the
/// descriptors (master, slave) written to `d`; 1: resize the terminal on
/// fd `b`; 2: raw mode on fd `b` on (`c` = 1) or off, returning whether it
/// was raw; 3: name process `c` the one Ctrl+C stops (fd `b`).
/// Unix sockets for native programs (the Wayland server in the desktop),
/// always non-blocking. `op`:
/// 0 listen on the path (b, c): a new socket bound there, listening;
/// 1 accept on fd b: the new connection, or `EAGAIN`;
/// 2 receive on fd b into (c, d), the descriptors passed with the bytes
///   installed and their numbers written to the u64 array e (room for g);
///   returns bytes | count << 32 (descriptors beyond g are closed);
/// 3 send (c, d) on fd b with the g descriptors listed in the u64 array e;
/// 4 connect to the socket at the path (b, c): a new connected socket (a
///   program opening a window on the desktop's Wayland server);
/// 5 which process (its pid) made the connection on fd b.
/// The same checks as Linux `bind`/`connect`/`sendmsg` apply.
fn sys_unix(p: &Process, op: u64, b: u64, c: u64, d: u64, e: u64, g: u64) -> KResult<u64> {
    use crate::syscall::unix;
    let sock = |fd: u64| -> KResult<FileRef> {
        let f = p.fd(fd)?;
        unix::of(&f).ok_or(Errno::NotSock)?;
        Ok(f)
    };
    match op {
        0 => {
            let path = native_path(b, c, false)?;
            p.sandbox.lock().check_write(&path)?;
            perm::check_parent(fs_uid(p), &path)?;
            let f = unix::socket();
            let u = unix::of(&f).ok_or(Errno::NotSock)?;
            u.bind(&path)?;
            perm::created(&path, fs_uid(p), false);
            u.listen(64, unix::Credentials::of(p))?;
            f.set_nonblock(true);
            p.add_fd(f)
        }
        1 => {
            let f = sock(b)?;
            let conn = unix::of(&f).ok_or(Errno::NotSock)?.accept()?;
            conn.set_nonblock(true);
            p.add_fd(conn)
        }
        2 => {
            let f = sock(b)?;
            let mut buf = alloc::vec![0u8; (d as usize).min(MAX_IO)];
            let (n, fds) = unix::of(&f).ok_or(Errno::NotSock)?.recv(&mut buf)?;
            copy_to_user(c, &buf[..n])?;
            let mut got = Vec::new();
            for f in fds.into_iter().take(g.min(unix::MAX_FDS as u64) as usize) {
                got.push(p.add_fd(f)?);
            }
            if !got.is_empty() {
                put_u64s(e, &got)?;
            }
            Ok(n as u64 | (got.len() as u64) << 32)
        }
        3 => {
            if g as usize > unix::MAX_FDS {
                return Err(Errno::Inval);
            }
            let f = sock(b)?;
            let data = copy_from_user(c, (d as usize).min(MAX_IO))?;
            let mut fds = Vec::new();
            if g > 0 {
                for w in copy_from_user(e, g as usize * 8)?.chunks(8) {
                    fds.push(p.fd(u64::from_le_bytes(w.try_into().unwrap()))?);
                }
            }
            unix::of(&f)
                .ok_or(Errno::NotSock)?
                .send(&data, fds)
                .map(|n| n as u64)
        }
        4 => {
            let path = native_path(b, c, true)?;
            p.sandbox.lock().check_write(&path)?;
            perm::check(fs_uid(p), &path, perm::W)?;
            let f = unix::socket();
            unix::of(&f)
                .ok_or(Errno::NotSock)?
                .connect(&path, unix::Credentials::of(p))?;
            f.set_nonblock(true);
            p.add_fd(f)
        }
        5 => Ok(unix::of(&sock(b)?)
            .ok_or(Errno::NotSock)?
            .peer_credentials()?
            .pid as u64),
        _ => Err(Errno::Inval),
    }
}

/// The microphone (`drivers::hda::capture`).
fn sys_mic(p: &Process, op: u64, b: u64, c: u64) -> KResult<u64> {
    use crate::drivers::hda::capture;
    if (2..=4).contains(&op) && !p.sandbox.lock().audio {
        return Err(Errno::Perm);
    }
    match op {
        0 => {
            let why = copy_from_user(b, (c as usize).min(200))?;
            capture::ask(p, &String::from_utf8_lossy(&why)).map(u64::from)
        }
        1 => Ok(capture::exists() as u64),
        2 => capture::start(b).map(|_| 0),
        3 => {
            let data = capture::read((c as usize).min(MAX_IO))?;
            copy_to_user(b, &data)?;
            Ok(data.len() as u64)
        }
        4 => {
            capture::stop();
            Ok(0)
        }
        _ => Err(Errno::Inval),
    }
}

fn sys_pty(p: &Process, a: u64, b: u64, c: u64, d: u64) -> KResult<u64> {
    let term = |fd: u64| -> KResult<alloc::sync::Arc<crate::pty::Pty>> {
        let f = p.fd(fd)?;
        crate::pty::of(&f).cloned().ok_or(Errno::NoTty)
    };
    match a {
        0 => {
            check_range(d, 16, true)?;
            let (m, s) = crate::pty::open(p.pid, b.clamp(1, 1000) as u16, c.clamp(1, 1000) as u16);
            let mfd = p.add_fd(m)?;
            let sfd = match p.add_fd(s) {
                Ok(fd) => fd,
                Err(e) => {
                    let _ = p.close_fd(mfd);
                    return Err(e);
                }
            };
            put_u64s(d, &[mfd, sfd])?;
            Ok(0)
        }
        1 => {
            term(b)?.set_size(c.clamp(1, 1000) as u16, d.clamp(1, 1000) as u16);
            Ok(0)
        }
        2 => Ok(term(b)?.set_raw(c == 1) as u64),
        3 => {
            term(b)?.set_leader(p.pid, c)?;
            Ok(0)
        }
        _ => Err(Errno::Inval),
    }
}

fn sys_sysinfo(out: u64) -> KResult<u64> {
    let m = crate::memory::pmm::stats();
    let h = crate::memory::heap::stats();
    put_u64s(
        out,
        &[
            time::uptime_ms(),
            m.total_pages * 4,
            m.free_pages * 4,
            h.used as u64,
            sched::thread_count() as u64,
            process::count() as u64,
            crate::smp::online() as u64,
        ],
    )?;
    Ok(0)
}

/// Map the framebuffer into the caller, take the input grab and stop the
/// kernel text console from drawing. Writes 8 x u64: address, width,
/// height, pitch (bytes), bpp, red shift, green shift, blue shift.
/// `FB_ACQUIRE`: take the screen and input and map the picture shown now
/// (a driver's, else the firmware's). The owner calls it again after a
/// `KIND_DISPLAY` event: the old mapping goes and the new picture is mapped
/// in its place.
fn sys_fb_acquire(p: &Process, out: u64) -> KResult<u64> {
    use crate::memory::vmm::flags as f;
    let fb = crate::boot::framebuffer().ok_or(Errno::NoEnt)?;
    if fb.bpp != 32 {
        return Err(Errno::NoEnt);
    }
    let pic = crate::gfx::picture().ok_or(Errno::NoEnt)?;
    check_range(out, 64, true)?;
    let again = crate::input::owner() == p.pid;
    if !again && !crate::input::grab(p.pid) {
        return Err(Errno::Busy);
    }
    let fail = |e| {
        if !again {
            crate::input::release(p.pid);
        }
        Err(e)
    };
    let bytes = pic.pitch * pic.height;
    let mut space = p.space.lock();
    // The earlier picture's pages (NOT_OWNED: no frame is freed). A thread
    // on another CPU may draw a moment longer into the old picture: device
    // memory, never RAM, so the worst is a stray line on the screen.
    let mut off = 0;
    while off < 1 << 30 && space.translate(process::FB_USER_BASE + off).is_some() {
        space.unmap_4k(process::FB_USER_BASE + off);
        off += crate::memory::PAGE_SIZE;
    }
    if off > 0 {
        crate::memory::tlb::flush_others();
    }
    let mut off = 0;
    while off < bytes {
        let v = process::FB_USER_BASE + off;
        // WRITE_THROUGH alone selects PAT entry 1: write-combining.
        let fl = f::WRITABLE | f::NO_EXECUTE | f::USER | f::NOT_OWNED | f::WRITE_THROUGH;
        if space.map_4k(v, pic.phys + off, fl).is_err() {
            drop(space);
            return fail(Errno::NoMem);
        }
        off += crate::memory::PAGE_SIZE;
    }
    drop(space);
    crate::drivers::fbcon::set_enabled(false);
    if again {
        crate::kprintln!(
            "[desktop] pid {} took the new picture {}x{}",
            p.pid,
            pic.width,
            pic.height
        );
    } else {
        crate::kprintln!("[desktop] pid {} took over the screen and input", p.pid);
    }
    put_u64s(
        out,
        &[
            process::FB_USER_BASE,
            pic.width,
            pic.height,
            pic.pitch,
            fb.bpp as u64,
            fb.red_mask_shift as u64,
            fb.green_mask_shift as u64,
            fb.blue_mask_shift as u64,
        ],
    )?;
    Ok(0)
}

/// Give the screen and keyboard back to the text console. The mapping stays
/// in the process (it is NOT_OWNED, so freeing the address space is safe).
pub fn release_display(pid: u64) {
    if crate::input::owner() == pid {
        crate::input::release(pid);
        crate::consent::display_released();
        crate::drivers::fbcon::set_enabled(true);
        crate::kprintln!(
            "[desktop] pid {} released the screen; text console active",
            pid
        );
    }
}

/// `consent_ask(text, len, detail, len, scope, len)`: detail and scope
/// may be empty (pointer 0).
fn sys_consent_ask(p: &Process, a: u64, b: u64, c: u64, d: u64, e: u64, g: u64) -> KResult<u64> {
    use crate::consent::{MAX_DETAIL, MAX_SCOPE, MAX_TEXT};
    let text = copy_from_user(a, (b as usize).min(MAX_TEXT * 4))?;
    let opt = |ptr: u64, len: u64, max: usize| -> KResult<String> {
        if ptr == 0 || len == 0 {
            return Ok(String::new());
        }
        copy_from_user(ptr, (len as usize).min(max * 4))
            .map(|m| String::from_utf8_lossy(&m).into_owned())
    };
    let detail = opt(c, d, MAX_DETAIL)?;
    let scope = opt(e, g, MAX_SCOPE)?;
    crate::consent::ask(p, &String::from_utf8_lossy(&text), &detail, &scope)
}

/// The most recent audit-log lines (newest last), for the display owner or
/// an unrestricted process. Returns the number of bytes written.
/// `disk_list(buf, len)`: one line per disk, `index TAB name TAB sectors
/// TAB flags`, flags being `r` (read-only), `m` (holds /disk), `p`
/// (already partitioned), `b` (the system started from it) and `o` (an
/// earlier Sefar OS install) and `a` (a member of a firmware RAID array).
/// Returns the bytes written.
fn sys_disk_list(buf: u64, len: u64) -> KResult<u64> {
    let mut out = String::new();
    for (i, d) in crate::install::disks().iter().enumerate() {
        out.push_str(&alloc::format!(
            "{}\t{}\t{}\t{}{}{}{}{}{}\n",
            i,
            d.name,
            d.sectors,
            if d.read_only { "r" } else { "" },
            if d.in_use { "m" } else { "" },
            if d.partitioned { "p" } else { "" },
            if d.boot { "b" } else { "" },
            if d.earlier { "o" } else { "" },
            if d.raid { "a" } else { "" },
        ));
    }
    let b = out.as_bytes();
    let n = b.len().min(len as usize);
    copy_to_user(buf, &b[..n])?;
    Ok(n as u64)
}

/// `install(index, sectors, flags)`: erase disk `index` (which must have
/// `sectors` sectors) and install this system on it; flag 1 allows erasing
/// a disk that is already partitioned. Root without a sandbox only, never
/// an agent; every attempt is audited.
fn sys_install(p: &Arc<Process>, index: u64, sectors: u64, flags: u64) -> KResult<u64> {
    let disk = crate::install::disks()
        .get(index as usize)
        .map(|d| d.name.clone())
        .unwrap_or_default();
    if !p.sandbox.lock().is_admin() {
        crate::audit::record(
            p,
            &alloc::format!("install on {}: refused (not an administrator)", disk),
        );
        return Err(Errno::Perm);
    }
    // The screen's owner (the desktop) may not install by itself: it starts
    // a separate program, whose request the kernel shows on the screen.
    if crate::input::owner() == p.pid {
        return Err(Errno::Perm);
    }
    crate::audit::record(
        p,
        &alloc::format!("install on {} ({} sectors): started", disk, sectors),
    );
    // With a desktop running, the person approves in the system request
    // sheet, which the kernel shows and no program can answer; once only
    // (no scope, so no "for 10 minutes"). Without one (server and console
    // mode), `install` has asked on its terminal.
    let mut approve = |d: &crate::install::DiskInfo| -> KResult<bool> {
        let size = d.sectors / 2048;
        let text = alloc::format!(
            "Erase the disk {} ({} MiB) and install Sefar OS on it? Everything on it will be lost.",
            d.name,
            size
        );
        let detail = alloc::format!(
            "Disk: {}\nSize: {} MiB\nNew partitions: boot, and SEFAR for files",
            d.name,
            size
        );
        match crate::consent::ask(p, &text, &detail, "") {
            Ok(a) => Ok(a != crate::consent::REFUSED),
            Err(Errno::NoEnt) => Ok(true),
            Err(e) => Err(e),
        }
    };
    let r = crate::install::install(
        index as usize,
        sectors,
        flags & 1 != 0,
        &mut approve,
        &mut |stage| {
            crate::kprintln!("[install] {}: {}", disk, stage);
        },
    );
    crate::audit::record(
        p,
        &alloc::format!(
            "install on {}: {}",
            disk,
            match r {
                Ok(()) => "done".into(),
                Err(e) => alloc::format!("failed ({:?})", e),
            }
        ),
    );
    r.map(|_| 0)
}

/// Update an installed system, keeping its accounts and files: the disk
/// `(index, sectors)` from this running one (`install` with flag 2), or the
/// disk this system started from with the `.update` file `fd`. The same
/// rules as `sys_install`; the file must be signed with the system's key.
fn sys_update(p: &Arc<Process>, disk: Option<(u64, u64)>, fd: u64) -> KResult<u64> {
    use sefar_system_update::title;
    if !p.sandbox.lock().is_admin() {
        crate::audit::record(p, "system update: refused (not an administrator)");
        return Err(Errno::Perm);
    }
    if crate::input::owner() == p.pid {
        return Err(Errno::Perm);
    }
    let mut what = String::from("system update");
    let mut approve = |r: &crate::update::Request| -> KResult<bool> {
        let (old, new) = (title(r.old), title(r.new));
        what = alloc::format!("system update of {} from {} to {}", r.disk, old, new);
        crate::audit::record(p, &alloc::format!("{what}: asked"));
        let text = alloc::format!(
            "Update the disk {} to {}? Your accounts, settings and files stay.",
            r.disk,
            new
        );
        let detail = alloc::format!(
            "Disk: {}\nNow: {}\nNew: {}\n{}",
            r.disk,
            old,
            new,
            if r.keeps {
                "The version there now stays, to go back to"
            } else {
                "The version there now is replaced"
            }
        );
        match crate::consent::ask(p, &text, &detail, "") {
            Ok(a) => Ok(a != crate::consent::REFUSED),
            Err(Errno::NoEnt) => Ok(true),
            Err(e) => Err(e),
        }
    };
    let mut progress = |stage: &str| crate::kprintln!("[update] {}", stage);
    let r = match disk {
        Some((i, n)) => crate::update::from_usb(i as usize, n, &mut approve, &mut progress),
        None => crate::update::from_file(&p.fd(fd)?, &mut approve, &mut progress),
    };
    let end = match r {
        Ok(()) => "done".into(),
        Err(e) => alloc::format!("failed ({:?})", e),
    };
    crate::audit::record(p, &alloc::format!("{what}: {end}"));
    r.map(|_| 0)
}

fn sys_audit_read(p: &Process, buf: u64, len: u64) -> KResult<u64> {
    if crate::input::owner() != p.pid && !p.sandbox.lock().is_admin() {
        return Err(Errno::Acces);
    }
    let lines = crate::audit::recent();
    let max = (len as usize).min(16384);
    // Keep the newest lines that fit.
    let mut take = 0;
    let mut size = 0;
    for l in lines.iter().rev() {
        if size + l.len() > max {
            break;
        }
        size += l.len();
        take += 1;
    }
    let mut out = String::with_capacity(size);
    for l in &lines[lines.len() - take..] {
        out.push_str(l);
    }
    copy_to_user(buf, out.as_bytes()).map(|_| out.len() as u64)
}

fn sys_input_poll(p: &Process, buf: u64, max: u64) -> KResult<u64> {
    if crate::input::owner() != p.pid {
        return Err(Errno::Inval);
    }
    crate::stalls::desktop_polled();
    let max = (max as usize).min(256);
    check_range(buf, max * 16, true)?;
    let mut bytes = Vec::new();
    while bytes.len() / 16 < max {
        let Some(e) = crate::input::pop() else { break };
        bytes.extend_from_slice(&e.kind.to_le_bytes());
        bytes.extend_from_slice(&e.a.to_le_bytes());
        bytes.extend_from_slice(&e.b.to_le_bytes());
        bytes.extend_from_slice(&e.c.to_le_bytes());
    }
    copy_to_user(buf, &bytes)?;
    Ok(bytes.len() as u64 / 16)
}

fn with_sock(
    p: &Process,
    fd: u64,
    f: impl FnOnce(&crate::net::socket::Socket) -> KResult<u64>,
) -> KResult<u64> {
    let file = p.fd(fd)?;
    let sock = file.socket().ok_or(Errno::NotSock)?;
    f(sock)
}

fn sys_accept(p: &Process, fd: u64, peer_out: u64) -> KResult<u64> {
    let file = p.fd(fd)?;
    let sock = file.socket().ok_or(Errno::NotSock)?;
    if peer_out != 0 {
        check_range(peer_out, 16, true)?;
    }
    let (conn, ip, port) = sock.accept()?;
    let nfd = p.add_fd(conn)?;
    if peer_out != 0 {
        put_u64s(peer_out, &[ip as u64, port as u64])?;
    }
    Ok(nfd)
}

fn sys_recvfrom(p: &Process, fd: u64, buf: u64, len: u64, addr_out: u64) -> KResult<u64> {
    let file = p.fd(fd)?;
    let sock = file.socket().ok_or(Errno::NotSock)?;
    let len = (len as usize).min(MAX_IO);
    check_range(buf, len, true)?;
    if addr_out != 0 {
        check_range(addr_out, 16, true)?;
    }
    let mut tmp = alloc::vec![0u8; len];
    let (n, ip, port) = sock.recv_from(&mut tmp)?;
    copy_to_user(buf, &tmp[..n])?;
    if addr_out != 0 {
        put_u64s(addr_out, &[ip as u64, port as u64])?;
    }
    Ok(n as u64)
}

/// 13 x u64: ip, mask, gateway, dns, mac, rx frames, tx frames, dropped,
/// available (0/1), device interrupts, firewall drops, link state, DHCP.
fn sys_netinfo(out: u64) -> KResult<u64> {
    let c = crate::net::config();
    // link: 0 unknown, 1 no cable, 2 cable; dhcp: 1 when the address came
    // from a DHCP server (not the static fallback).
    let (mac, st, up, link, dhcp) = match crate::net::info() {
        Some(i) => (
            i.mac,
            i.stats,
            1,
            i.link.map_or(0, |l| 1 + l as u64),
            i.bound as u64,
        ),
        None => ([0; 6], crate::net::Stats::default(), 0, 0, 0),
    };
    let mac64 = mac.iter().fold(0u64, |a, &b| a << 8 | b as u64);
    put_u64s(
        out,
        &[
            c.ip as u64,
            c.mask as u64,
            c.gateway as u64,
            c.dns as u64,
            mac64,
            st.rx_frames,
            st.tx_frames,
            st.rx_dropped,
            up,
            crate::net::IRQS.load(core::sync::atomic::Ordering::Relaxed),
            crate::net::firewall::DROPPED.load(core::sync::atomic::Ordering::Relaxed),
            link,
            dhcp,
        ],
    )?;
    Ok(0)
}

/// Devices (console, null) are not files: writing to them is not a file
/// system change, so the write sandbox does not apply.
fn path_is_regular(path: &str) -> bool {
    !matches!(fs::stat(path), Ok((fs::Kind::Device(_), _)))
}

/// sandbox(keep_caps, roots, roots_len): drop capabilities and optionally
/// confine writes to the NUL-separated absolute `roots`. Only narrows.
/// Returns the remaining capability bits.
fn sys_sandbox(p: &Process, keep: u64, roots: u64, roots_len: u64) -> KResult<u64> {
    let new_roots = if roots_len == 0 {
        None
    } else {
        if roots_len > 4096 {
            return Err(Errno::Inval);
        }
        let raw = copy_from_user(roots, roots_len as usize)?;
        let text = core::str::from_utf8(&raw).map_err(|_| Errno::Inval)?;
        let mut list = Vec::new();
        for r in text.split('\0').filter(|r| !r.is_empty()) {
            list.push(
                fs::components(r)?
                    .into_iter()
                    .map(String::from)
                    .collect::<Vec<_>>(),
            );
        }
        Some(list)
    };
    let mut sb = p.sandbox.lock();
    let first = sb.caps == process::cap::ALL && sb.write_roots.is_none();
    sb.restrict(keep, new_roots)?;
    let caps = sb.caps;
    drop(sb);
    // Record when a process first leaves the unrestricted state; further
    // narrowing (e.g. per-request workers) is not worth a disk write.
    if first {
        crate::audit::record(p, &alloc::format!("sandbox caps={:#x}", caps));
    }
    Ok(caps)
}

/// poll(fds, n, timeout_ms): wait until at least one of the `n` (≤ 64)
/// descriptors in the u64 array `fds` is readable, or the timeout passes
/// (`u64::MAX` = forever, 0 = just check). Returns a bit mask: bit i set =
/// `fds[i]` is ready. Polls once per timer tick, like the blocking calls.
fn sys_poll(p: &Process, fds: u64, n: u64, timeout_ms: u64) -> KResult<u64> {
    if n == 0 || n > 64 {
        return Err(Errno::Inval);
    }
    let raw = copy_from_user(fds, n as usize * 8)?;
    let files: Vec<FileRef> = raw
        .as_chunks::<8>()
        .0
        .iter()
        .map(|c| p.fd(u64::from_le_bytes(*c)))
        .collect::<KResult<_>>()?;
    let deadline = time::uptime_ms().saturating_add(timeout_ms);
    loop {
        let mask = files
            .iter()
            .enumerate()
            .filter(|(_, f)| f.ready())
            .fold(0u64, |m, (i, _)| m | 1 << i);
        if mask != 0 || time::uptime_ms() >= deadline {
            return Ok(mask);
        }
        process::check_interrupt()?;
        sched::sleep_ticks(1);
    }
}

/// shm_open(name, len, size) -> fd (needs FS_WRITE).
fn sys_shm_open(p: &Process, name: u64, len: u64, size: u64) -> KResult<u64> {
    let uid = {
        let sandbox = p.sandbox.lock();
        sandbox.require(process::cap::FS_WRITE)?;
        sandbox.uid
    };
    let name = copy_path(name, len)?;
    let s = crate::shm::open(uid, &name, size)?;
    p.add_fd(s)
}

/// Wait for thread `tid` of the calling process to end.
fn sys_thread_join(p: &Process, tid: u64) -> KResult<u64> {
    if tid == sched::current() || !p.threads.lock().contains(&tid) {
        return Err(Errno::Srch);
    }
    while !sched::is_finished(tid) {
        process::check_interrupt()?;
        sched::sleep_ticks(1);
    }
    p.threads.lock().retain(|&t| t != tid);
    Ok(0)
}

/// setuid(uid): root may become any user; nobody can become root again.
/// agent_begin(name, name_len, home_buf, home_len): become agent `name`
/// (see `agents`). Only from a process that is neither an agent nor
/// sandboxed, once. Writes the agent's home directory to `home_buf` and
/// returns the agent's uid. Audited.
fn sys_agent_begin(p: &Process, name: u64, len: u64, out: u64, out_len: u64) -> KResult<u64> {
    if len > 64 {
        return Err(Errno::Inval);
    }
    let raw = copy_from_user(name, len as usize)?;
    let name = core::str::from_utf8(&raw).map_err(|_| Errno::Inval)?;
    let mut sb = p.sandbox.lock();
    let r = crate::agents::begin(sb.uid, name);
    let (uid, home) = match r {
        Ok(v) => v,
        Err(e) => {
            drop(sb);
            crate::audit::record(p, &alloc::format!("agent {}: refused ({:?})", name, e));
            return Err(e);
        }
    };
    let owner = sb.uid;
    sb.uid = uid;
    sb.fs_as = None;
    sb.spawn_as = None;
    // Confined writes (a normal user's session): from now on the agent's
    // own home, and /tmp if it was allowed. The user's home is the user's,
    // not the agent's (and no longer accessible to it by ownership anyway).
    if let Some(old) = &sb.write_roots {
        let tmp = alloc::vec![String::from("tmp")];
        let mut new: Vec<Vec<String>> = Vec::new();
        new.push(
            fs::components(&home)?
                .into_iter()
                .map(String::from)
                .collect(),
        );
        if old.contains(&tmp) {
            new.push(tmp);
        }
        sb.write_roots = Some(new);
    }
    drop(sb);
    crate::audit::record(
        p,
        &alloc::format!(
            "became agent {} (uid {}, for uid {}, home {})",
            name,
            uid,
            owner,
            home
        ),
    );
    let h = home.as_bytes();
    if (out_len as usize) < h.len() + 1 {
        return Err(Errno::Range);
    }
    let mut buf = h.to_vec();
    buf.push(0);
    user::copy_to_user(out, &buf)?;
    Ok(uid as u64)
}

/// splash(stage): init reports how far booting got (the bar of the boot
/// splash), or with `u64::MAX` ends the splash and shows the text log (it is
/// about to use the text console). Root only; once the splash has ended it
/// does nothing.
fn sys_splash(p: &Process, stage: u64) -> KResult<u64> {
    if p.sandbox.lock().uid != 0 {
        return Err(Errno::Perm);
    }
    if stage == u64::MAX {
        crate::drivers::splash::show_log();
    } else {
        crate::drivers::splash::stage(stage.min(u64::from(u32::MAX)) as u32);
    }
    Ok(0)
}

/// fs_as(uid): until called again with `u64::MAX`, this process's file
/// operations (open, create, delete, rename, list, chmod, chown) are checked
/// as user `uid` instead of root, as Linux's `setfsuid`. Other rights stay
/// root's. Only an unsandboxed root process may use it (the desktop, whose
/// Files window acts for the person who logged in); programs it starts do
/// not inherit it.
fn sys_fs_as(p: &Process, uid: u64) -> KResult<u64> {
    let mut sb = p.sandbox.lock();
    if !sb.is_admin() {
        return Err(Errno::Perm);
    }
    sb.fs_as = if uid == u64::MAX {
        None
    } else {
        Some(u32::try_from(uid).map_err(|_| Errno::Inval)?)
    };
    Ok(0)
}

/// spawn_as(uid, roots): until called with `u64::MAX`, the programs this
/// process starts run as user `uid` (not 0) and may write only under
/// `roots` (NUL-separated paths), as `login` confines a user's shell. Only an
/// unsandboxed root process may use it (the desktop starting the terminal,
/// the editor and apps for the person logged in). Not inherited.
fn sys_spawn_as(p: &Process, uid: u64, roots: u64, roots_len: u64) -> KResult<u64> {
    if !p.sandbox.lock().is_admin() {
        return Err(Errno::Perm);
    }
    if uid == u64::MAX {
        p.sandbox.lock().spawn_as = None;
        return Ok(0);
    }
    let uid = u32::try_from(uid).map_err(|_| Errno::Inval)?;
    if uid == 0 || roots_len == 0 || roots_len > 4096 {
        return Err(Errno::Inval);
    }
    let raw = copy_from_user(roots, roots_len as usize)?;
    let text = core::str::from_utf8(&raw).map_err(|_| Errno::Inval)?;
    let mut list = Vec::new();
    for r in text.split('\0').filter(|r| !r.is_empty()) {
        list.push(
            fs::components(r)?
                .into_iter()
                .map(String::from)
                .collect::<Vec<_>>(),
        );
    }
    p.sandbox.lock().spawn_as = Some((uid, list));
    Ok(0)
}

fn sys_setuid(p: &Process, uid: u64) -> KResult<u64> {
    let uid = u32::try_from(uid).map_err(|_| Errno::Inval)?;
    let mut sb = p.sandbox.lock();
    if sb.uid != 0 {
        return Err(Errno::Acces);
    }
    sb.uid = uid;
    sb.fs_as = None;
    sb.spawn_as = None;
    drop(sb);
    crate::audit::record(p, &alloc::format!("setuid {}", uid));
    Ok(0)
}

/// kill(pid, flags): flags 0 = kill `pid`; flags 1 = kill all descendants
/// of `pid` (not `pid` itself). Returns how many processes were signalled.
fn sys_kill(p: &Process, pid: u64, flags: u64) -> KResult<u64> {
    let target = process::get(pid).ok_or(Errno::Srch)?;
    match flags {
        0 => {
            if !process::may_kill(p, &target) && target.pid != p.pid {
                return Err(Errno::Acces);
            }
            process::kill(&target);
            Ok(1)
        }
        1 => {
            // Allowed for the process itself or anyone allowed to kill it.
            if target.pid != p.pid && !process::may_kill(p, &target) {
                return Err(Errno::Acces);
            }
            Ok(process::kill_descendants(target.pid) as u64)
        }
        _ => Err(Errno::Inval),
    }
}
