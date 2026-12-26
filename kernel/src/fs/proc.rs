// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! `/proc` and `/sys`: what Linux programs read to learn about the
//! system and its processes (`ps`, `free`, `top`, glibc's CPU count,
//! Python's `os.cpu_count`). Every file is made when it is opened, from
//! the kernel's own state, and cannot be written.
//!
//! What a process may see: a sandboxed program (an agent, an app with
//! fewer rights) sees only itself and the processes it started; other
//! processes do not exist for it. For the rest, a process's memory map,
//! descriptors, working directory and program path are for its own user
//! (and root) only, as on Linux.

use super::file::{self, FileRef};
use super::{FileSystem, Kind};
use crate::errno::{Errno, KResult};
use crate::process::{self, Process};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::Ordering;

pub struct ProcFs;
pub struct SysFs;

pub fn mount() {
    let _ = super::mount("/proc", Arc::new(ProcFs));
    let _ = super::mount("/sys", Arc::new(SysFs));
    super::shmfs::mount();
}

fn me() -> Option<Arc<Process>> {
    crate::sched::current_process()
}

/// Kept to a sandbox (fewer capabilities or confined writes).
fn confined(p: &Process) -> bool {
    let s = p.sandbox.lock();
    s.caps != process::cap::ALL || s.write_roots.is_some()
}

/// May the caller know that `target` exists? The kernel itself (no
/// process) sees everything.
fn visible(target: &Process) -> bool {
    match me() {
        None => true,
        Some(v) => {
            !confined(&v) || target.pid == v.pid || process::is_descendant(target.pid, v.pid)
        }
    }
}

/// May the caller see `target`'s private details?
fn private_ok(target: &Process) -> bool {
    match me() {
        None => true,
        Some(v) => {
            let uid = v.sandbox.lock().uid;
            visible(target) && (uid == 0 || uid == target.sandbox.lock().uid)
        }
    }
}

fn find(pid: &str) -> KResult<Arc<Process>> {
    let pid: u64 = pid.parse().map_err(|_| Errno::NoEnt)?;
    let p = process::get(pid).ok_or(Errno::NoEnt)?;
    if process::finished(&p) || !visible(&p) {
        return Err(Errno::NoEnt);
    }
    Ok(p)
}

/// The name a /proc file had before 0.80 (`openos-…`, `miux-display`) still
/// opens it under its Sefar name, so older programs and scripts keep working.
fn current_name(n: &str) -> String {
    match n.strip_prefix("sefar-") {
        Some(rest) => format!("sefar-{rest}"),
        None if n == "sefar-display" => String::from("sefar-display"),
        None => String::from(n),
    }
}

const TOP: [&str; 19] = [
    "sefar-audio",
    "sefar-disks",
    "sefar-perf",
    "sefar-programs",
    "sefar-locks",
    "sefar-mem",
    "sefar-net",
    "sefar-sched",
    "sefar-display",
    "sefar-gpu",
    "kmsg",
    "meminfo",
    "cpuinfo",
    "uptime",
    "loadavg",
    "stat",
    "version",
    "mounts",
    "filesystems",
];
const PER: [&str; 8] = [
    "stat", "status", "cmdline", "comm", "statm", "environ", "maps", "mounts",
];
const LINKS: [&str; 2] = ["exe", "cwd"];

fn kb(pages: u64) -> u64 {
    pages * 4
}

fn top_file(name: &str) -> KResult<String> {
    let m = crate::memory::pmm::stats();
    let up = crate::time::uptime_ms();
    let cpus = crate::smp::online();
    Ok(match name {
        "meminfo" => format!(
            "MemTotal:       {:8} kB\nMemFree:        {:8} kB\nMemAvailable:   {:8} kB\n\
             Buffers:               0 kB\nCached:         {:8} kB\nSwapCached:            0 kB\n\
             SwapTotal:             0 kB\nSwapFree:              0 kB\nShmem:                 0 kB\n",
            kb(m.total_pages),
            kb(m.free_pages),
            kb(m.free_pages),
            kb(crate::memory::pagecache::pages() as u64)
        ),
        "cpuinfo" => {
            let brand = cpu_brand();
            (0..cpus)
                .map(|i| {
                    format!(
                        "processor\t: {}\nvendor_id\t: {}\nmodel name\t: {}\n\
                         cpu cores\t: {}\nflags\t\t: fpu sse sse2 lm{}\n\n",
                        i,
                        cpu_vendor(),
                        brand,
                        cpus,
                        if crate::arch::fpu::xsave() {
                            " xsave avx"
                        } else {
                            ""
                        }
                    )
                })
                .collect()
        }
        "uptime" => {
            let s = up / 1000;
            format!("{}.{:02} 0.00\n", s, (up % 1000) / 10)
        }
        "loadavg" => format!(
            "0.00 0.00 0.00 1/{} {}\n",
            process::count(),
            process::all().iter().map(|p| p.pid).max().unwrap_or(0)
        ),
        "stat" => {
            let mut s = String::from("cpu  0 0 0 0 0 0 0 0 0 0\n");
            for i in 0..cpus {
                s += &format!("cpu{} 0 0 0 0 0 0 0 0 0 0\n", i);
            }
            let boot = crate::time::unix_now().0 - (up / 1000) as i64;
            s += &format!(
                "ctxt 0\nbtime {}\nprocesses {}\nprocs_running 1\nprocs_blocked 0\n",
                boot,
                process::count()
            );
            s
        }
        "version" => format!(
            "Linux version 5.15.0-sefar (Sefar OS {}) #1 SMP\n",
            env!("CARGO_PKG_VERSION")
        ),
        "mounts" => mounts(),
        "sefar-net" => crate::net::counters::report(),
        "sefar-sched" => crate::sched::stats::report(),
        "sefar-display" => crate::gfx::describe(),
        "sefar-gpu" => crate::gfx::apps::report(),
        "sefar-audio" => {
            let d = crate::drivers::hda::describe();
            if d.is_empty() {
                String::from("no audio controller\n")
            } else {
                d + "\n"
            }
        }
        "sefar-perf" => crate::perf::report(),
        "sefar-programs" => programs(),
        "sefar-locks" => crate::stalls::report(),
        "sefar-mem" => crate::memory::usage::report(visible),
        "sefar-disks" => {
            let mut s: String = crate::drivers::block::devices()
                .into_iter()
                .map(super::fat::diagnose)
                .collect();
            s += &super::ext2::stats::report();
            s
        }
        "filesystems" => String::from("nodev\tproc\nnodev\tsysfs\nnodev\ttmpfs\n\tvfat\n"),
        _ => return Err(Errno::NoEnt),
    })
}

/// What System Monitor shows of every process: what it uses and what it
/// may do. One line each, fields between tabs: pid, parent, user, timer
/// ticks on a CPU, KiB of memory used, threads; then where it may read and
/// write files (`all`, `home`: writes only in some folders, `given`: reads
/// only what it was given, `none`: writes nothing), the network, the
/// microphone, whether it is a driver or service, its name and its program.
fn programs() -> String {
    let mut s = String::from(
        "pid\tparent\tuser\tticks\tKiB\tthreads\tfiles\tnetwork\tmicrophone\tservice\tname\tprogram\n",
    );
    for p in process::all() {
        if process::finished(&p) || !visible(&p) {
            continue;
        }
        let (uid, files, net, serves) = {
            let b = p.sandbox.lock();
            let files = if b.read_roots.is_some() {
                "given"
            } else if b.caps & process::cap::FS_WRITE == 0 {
                "none"
            } else if b.write_roots.is_some() {
                "home"
            } else {
                "all"
            };
            let net = b.caps & process::cap::NET != 0;
            (b.uid, files, net, b.audio || b.driver_for.is_some())
        };
        s += &format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            p.pid,
            p.ppid.load(Ordering::SeqCst),
            uid,
            p.ticks.load(Ordering::Relaxed),
            kb(p.held_pages()),
            1 + p.threads.lock().len(),
            files,
            if net { "net" } else { "-" },
            if crate::drivers::hda::capture::allowed(p.pid) {
                "mic"
            } else {
                "-"
            },
            if serves { "service" } else { "-" },
            p.name().replace(['\t', '\n'], " "),
            p.cmd.lock().0.replace(['\t', '\n'], " "),
        );
    }
    s
}

fn mounts() -> String {
    let mut s = String::from("rootfs / rootfs rw 0 0\n");
    if let Some(d) = super::disk_device() {
        s += &format!("/dev/{} /disk vfat rw 0 0\n", d);
    }
    if let Some(d) = super::data_device() {
        s += &format!("/dev/{} /data ext2 rw 0 0\n", d);
    }
    s + "proc /proc proc rw,nosuid,nodev,noexec 0 0\nsysfs /sys sysfs ro,nosuid,nodev,noexec 0 0\n"
}

fn cpuid(leaf: u32) -> [u32; 4] {
    let r = core::arch::x86_64::__cpuid(leaf);
    [r.eax, r.ebx, r.ecx, r.edx]
}

fn cpu_vendor() -> String {
    let r = cpuid(0);
    let b: Vec<u8> = [r[1], r[3], r[2]]
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect();
    String::from_utf8_lossy(&b).into_owned()
}

fn cpu_brand() -> String {
    if cpuid(0x8000_0000)[0] < 0x8000_0004 {
        return String::from("x86_64 processor");
    }
    let b: Vec<u8> = (0x8000_0002..=0x8000_0004)
        .flat_map(cpuid)
        .flat_map(|w| w.to_le_bytes())
        .collect();
    String::from_utf8_lossy(&b)
        .trim_matches(|c: char| c == '\0' || c == ' ')
        .to_string()
}

fn state(p: &Process) -> char {
    match me() {
        Some(v) if v.pid == p.pid => 'R',
        _ => 'S',
    }
}

fn per_file(p: &Process, name: &str) -> KResult<Vec<u8>> {
    let vm = p.vm_bytes();
    let threads = 1 + p.threads.lock().len();
    let uid = p.sandbox.lock().uid;
    Ok(match name {
        "stat" => format!(
            "{} ({}) {} {} {} {} 0 -1 0 0 0 0 0 0 0 0 0 20 0 {} 0 {} {} 0 \
             0 0 0 0 0 0 0 0 0 0 0 0 0 17 0 0 0 0 0 0 0 0 0 0 0 0 0 0\n",
            p.pid,
            p.name(),
            state(p),
            p.ppid.load(Ordering::SeqCst),
            p.pgid.load(Ordering::SeqCst),
            p.sid.load(Ordering::SeqCst),
            threads,
            p.started / 10, // clock ticks (100 a second)
            vm,
        )
        .into_bytes(),
        "status" => format!(
            "Name:\t{}\nState:\t{}\nTgid:\t{}\nPid:\t{}\nPPid:\t{}\n\
             Uid:\t{u}\t{u}\t{u}\t{u}\nGid:\t{u}\t{u}\t{u}\t{u}\n\
             VmSize:\t{} kB\nVmRSS:\t{} kB\nThreads:\t{}\n",
            p.name(),
            match state(p) {
                'R' => "R (running)",
                _ => "S (sleeping)",
            },
            p.pid,
            p.pid,
            p.ppid.load(Ordering::SeqCst),
            vm / 1024,
            vm / 1024,
            threads,
            u = uid,
        )
        .into_bytes(),
        "cmdline" => p.cmd.lock().1.clone(),
        "comm" => format!("{}\n", p.name()).into_bytes(),
        "statm" => format!("{} {} 0 0 0 {} 0\n", vm / 4096, vm / 4096, vm / 4096).into_bytes(),
        "environ" => {
            if !private_ok(p) {
                return Err(Errno::Acces);
            }
            Vec::new()
        }
        // The heap and the main thread's stack (glibc finds the stack here
        // for pthread_getattr_np; Firefox stops without it). Other regions
        // are not listed yet.
        "maps" => {
            if !private_ok(p) {
                return Err(Errno::Acces);
            }
            let (start, _, end) = *p.brk.lock();
            let (floor, mapped) = p.space.lock().stack_window();
            let top = mapped + process::USER_STACK_PAGES * 4096;
            let mut m = String::new();
            if end > start {
                m += &format!(
                    "{:x}-{:x} rw-p 00000000 00:00 0 [heap]\n",
                    start,
                    end.next_multiple_of(4096)
                );
            }
            m += &format!("{:x}-{:x} rw-p 00000000 00:00 0 [stack]\n", floor, top);
            m.into_bytes()
        }
        "mounts" => mounts().into_bytes(),
        _ => return Err(Errno::NoEnt),
    })
}

/// Descriptor numbers open in `p`.
fn fds(p: &Process) -> Vec<usize> {
    p.fds
        .lock()
        .iter()
        .enumerate()
        .filter(|(_, f)| f.is_some())
        .map(|(i, _)| i)
        .collect()
}

impl FileSystem for ProcFs {
    fn stat(&self, path: &[&str]) -> KResult<(Kind, u64)> {
        match path {
            [] => Ok((Kind::Dir, 0)),
            ["self"] => Ok((Kind::Symlink, 0)),
            [n] if TOP.contains(&current_name(n).as_str()) => Ok((Kind::File, 0)),
            [pid] => find(pid).map(|_| (Kind::Dir, 0)),
            [pid, n] => {
                let p = find(pid)?;
                if PER.contains(n) {
                    Ok((Kind::File, 0))
                } else if LINKS.contains(n) {
                    Ok((Kind::Symlink, 0))
                } else if *n == "fd" {
                    if !private_ok(&p) {
                        return Err(Errno::Acces);
                    }
                    Ok((Kind::Dir, 0))
                } else {
                    Err(Errno::NoEnt)
                }
            }
            [pid, "fd", n] => {
                let p = find(pid)?;
                if !private_ok(&p) {
                    return Err(Errno::Acces);
                }
                let n: usize = n.parse().map_err(|_| Errno::NoEnt)?;
                if fds(&p).contains(&n) {
                    Ok((Kind::Symlink, 0))
                } else {
                    Err(Errno::NoEnt)
                }
            }
            _ => Err(Errno::NoEnt),
        }
    }

    fn readdir(&self, path: &[&str]) -> KResult<Vec<(String, Kind)>> {
        match path {
            [] => {
                let mut v: Vec<(String, Kind)> = process::all()
                    .iter()
                    .filter(|p| !process::finished(p) && visible(p))
                    .map(|p| (p.pid.to_string(), Kind::Dir))
                    .collect();
                v.push((String::from("self"), Kind::Symlink));
                v.extend(TOP.iter().map(|n| (String::from(*n), Kind::File)));
                Ok(v)
            }
            [pid] => {
                find(pid)?;
                let mut v: Vec<(String, Kind)> =
                    PER.iter().map(|n| (String::from(*n), Kind::File)).collect();
                v.extend(LINKS.iter().map(|n| (String::from(*n), Kind::Symlink)));
                v.push((String::from("fd"), Kind::Dir));
                Ok(v)
            }
            [pid, "fd"] => {
                let p = find(pid)?;
                if !private_ok(&p) {
                    return Err(Errno::Acces);
                }
                Ok(fds(&p)
                    .into_iter()
                    .map(|n| (n.to_string(), Kind::Symlink))
                    .collect())
            }
            _ => match self.stat(path)? {
                (Kind::Dir, _) => Ok(Vec::new()),
                _ => Err(Errno::NotDir),
            },
        }
    }

    fn open(&self, path: &[&str], fl: u64) -> KResult<FileRef> {
        if fl & file::flags::WRITE != 0 {
            return Err(Errno::Acces);
        }
        let data = match path {
            ["kmsg"] => {
                // The kernel's log: for root outside any sandbox only.
                match me() {
                    Some(p) if confined(&p) || crate::syscall::uid(&p) != 0 => {
                        return Err(Errno::Acces);
                    }
                    _ => crate::serial::log_text(),
                }
            }
            [n] if TOP.contains(&current_name(n).as_str()) => {
                top_file(&current_name(n))?.into_bytes()
            }
            [pid, n] if PER.contains(n) => per_file(&*find(pid)?, n)?,
            _ => match self.stat(path)? {
                (Kind::Dir, _) => Vec::new(),
                _ => return Err(Errno::NoEnt),
            },
        };
        Ok(file::snapshot(data))
    }

    fn mkdir(&self, _: &[&str]) -> KResult<()> {
        Err(Errno::Acces)
    }

    fn unlink(&self, _: &[&str]) -> KResult<()> {
        Err(Errno::Acces)
    }

    fn readlink(&self, path: &[&str]) -> KResult<String> {
        match path {
            ["self"] => me().map(|p| p.pid.to_string()).ok_or(Errno::NoEnt),
            [pid, n] if LINKS.contains(n) => {
                let p = find(pid)?;
                if !private_ok(&p) {
                    return Err(Errno::Acces);
                }
                Ok(match *n {
                    "exe" => p.cmd.lock().0.clone(),
                    _ => p.cwd.lock().clone(),
                })
            }
            [pid, "fd", n] => {
                self.stat(path)?;
                let p = find(pid)?;
                let n: u64 = n.parse().map_err(|_| Errno::NoEnt)?;
                let f = p.fd(n)?;
                // relibc resolves realpath through its own directory/O_PATH fd.
                // Preserve anonymous descriptions for other processes.
                if me().is_some_and(|caller| caller.pid == p.pid)
                    && let Some(path) = f.opened_path()
                {
                    return Ok(String::from(path));
                }
                Ok(if f.is_tty() {
                    String::from("/dev/tty")
                } else if f.socket().is_some() || crate::syscall::unix::of(&f).is_some() {
                    format!("socket:[{}]", n)
                } else if f.stat().is_some() {
                    format!("anon_inode:[file {}]", n)
                } else {
                    format!("pipe:[{}]", n)
                })
            }
            _ => Err(Errno::Inval),
        }
    }

    fn dev(&self) -> u64 {
        0x50
    }
}

/// `/sys`: only what programs ask for to size themselves.
const SYS_FILES: [(&[&str], &str); 4] = [
    (&["devices", "system", "cpu", "online"], "cpus"),
    (&["devices", "system", "cpu", "possible"], "cpus"),
    (&["devices", "system", "cpu", "present"], "cpus"),
    (
        &["kernel", "mm", "transparent_hugepage", "enabled"],
        "never",
    ),
];

fn sys_content(what: &str) -> String {
    match what {
        "cpus" => match crate::smp::online() {
            1 => String::from("0\n"),
            n => format!("0-{}\n", n - 1),
        },
        _ => String::from("always madvise [never]\n"),
    }
}

impl FileSystem for SysFs {
    fn stat(&self, path: &[&str]) -> KResult<(Kind, u64)> {
        for (p, _) in SYS_FILES {
            if p == path {
                return Ok((Kind::File, 0));
            }
            if p.starts_with(path) {
                return Ok((Kind::Dir, 0));
            }
        }
        Err(Errno::NoEnt)
    }

    fn readdir(&self, path: &[&str]) -> KResult<Vec<(String, Kind)>> {
        if self.stat(path)?.0 != Kind::Dir {
            return Err(Errno::NotDir);
        }
        let mut v: Vec<(String, Kind)> = Vec::new();
        for (p, _) in SYS_FILES {
            if p.len() > path.len() && p.starts_with(path) {
                let name = String::from(p[path.len()]);
                let kind = if p.len() == path.len() + 1 {
                    Kind::File
                } else {
                    Kind::Dir
                };
                if !v.iter().any(|(n, _)| *n == name) {
                    v.push((name, kind));
                }
            }
        }
        Ok(v)
    }

    fn open(&self, path: &[&str], fl: u64) -> KResult<FileRef> {
        if fl & file::flags::WRITE != 0 {
            return Err(Errno::Acces);
        }
        for (p, what) in SYS_FILES {
            if p == path {
                return Ok(file::snapshot(sys_content(what).into_bytes()));
            }
        }
        self.stat(path)?;
        Ok(file::snapshot(Vec::new()))
    }

    fn mkdir(&self, _: &[&str]) -> KResult<()> {
        Err(Errno::Acces)
    }

    fn unlink(&self, _: &[&str]) -> KResult<()> {
        Err(Errno::Acces)
    }

    fn dev(&self) -> u64 {
        0x51
    }
}
