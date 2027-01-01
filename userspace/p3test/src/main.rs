// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Phase-3 kernel feature checks, run by the kernel tests.
//! `p3test heap MB` | `threads` | `poll` | `shm-writer` | `shm-reader` | `mmap FILE`
//! | `perms` (phase 4: owner and mode; run as root, it becomes uid 1000)
//! | `fsas` (run as root: file checks as uid 1000 with `fs_as`, then back)
//! | `jit [write|run|none]` (compiled code: all of it, or one wrong step
//!   that must stop the program, or what a program without leave is told)
//! | `rename` (the rename and disk_space calls: root, uid 1000, sandboxed)
//! | `gpu` (drawing with the card: a system built with SEFAR_TEST_PROGRAMS=1,
//!   scripts/test-gpu-programs.py)
//! | `end-told` (a service, with SEFAR_TEST_END_TOLD=1: ends the process whose
//!   number is in /tmp/end; scripts/test-browser.py, "gone")
//! Prints `ok ...` and exits 0, or prints what failed and exits 1.
#![no_std]
#![no_main]
extern crate alloc;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};
use libsefar::thread::{self, Mutex};
use libsefar::{self as os, entry, o, println};

mod gpu;

entry!(main);

/// A person's Terminal may not end the browser's processes, a test has to.
fn end_told() -> ! {
    const TOLD: &str = "/tmp/end";
    loop {
        os::sleep_ms(500);
        let Some(pid) = os::users::read_file(TOLD).and_then(|t| t.trim().parse().ok()) else {
            continue;
        };
        let _ = os::unlink(TOLD);
        println!("end-told: {} {:?}", pid, os::kill(pid));
    }
}

fn main(args: &[&str]) -> i32 {
    let ok = match args.get(1).copied() {
        Some("heap") => heap(args.get(2).and_then(|a| a.parse().ok()).unwrap_or(50)),
        Some("threads") => threads(),
        Some("poll") => poll(),
        Some("shm-writer") => shm_writer(),
        Some("end-told") => end_told(),
        Some("jit") => jit(args.get(2).copied().unwrap_or("")),
        Some("mic") => mic(args.get(2).copied().unwrap_or("")),
        Some("shm-reader") => shm_reader(),
        // Keeps one CPU busy until it is ended (scripts/test-monitor.py).
        Some("spin") => loop {
            core::hint::spin_loop();
        },
        Some("spin-exit") => {
            let _ = thread::spawn(|| {
                loop {
                    core::hint::spin_loop();
                }
            });
            os::sleep_ms(30);
            os::exit(7)
        }
        Some("mmap") => mmap(args.get(2).copied().unwrap_or("/etc/motd")),
        Some("perms") => perms(),
        Some("fsas") => fsas(),
        Some("fsas-child") => fsas_child(),
        Some("spawnas") => spawnas(),
        Some("spawnas-child") => spawnas_child(),
        Some("rename") => rename(),
        Some("gfx") => gfx(),
        Some("gfx-sandboxed") => gfx_sandboxed(),
        Some("gfx-driver") => gfx_driver(),
        Some("gfxdrv") => gfxdrv(),
        Some("gfx-silent") => gfx_silent(),
        Some("gfxwatch") => gfxwatch(),
        Some("gpu") => gpu::all(),
        Some("gpu-card") => gpu::card(),
        Some("gpu-long") => gpu::long(args.get(2).and_then(|s| s.parse().ok()).unwrap_or(60)),
        Some("gpu-beside") => gpu::behind(),
        Some("gpu-child") => return gpu::child(args.get(2).copied().unwrap_or("")),
        _ => Err("usage: p3test heap|threads|poll|shm-writer|shm-reader|mmap|perms|rename"),
    };
    match ok {
        Ok(()) => 0,
        Err(e) => {
            println!("p3test: FAILED: {}", e);
            1
        }
    }
}

/// The microphone from a program nobody allowed. `never`: one that may not
/// even ask.
fn mic(kind: &str) -> Result<(), &'static str> {
    use os::Errno;
    const PERM: Errno = Errno(1);
    let mut b = [0x55u8; 64];
    let pid = os::getpid();
    if os::mic_start(pid) != Err(PERM) || os::mic_read(&mut b) != Err(PERM) {
        return Err("a program reached the microphone by itself");
    }
    if b != [0x55; 64] {
        return Err("a refused read wrote something");
    }
    match os::mic_ask("test") {
        Err(PERM) if kind == "never" => Ok(()),
        Ok(_) => Err("allowed with nobody at the screen"),
        Err(PERM) => Err("an ordinary program may not ask"),
        Err(_) if kind == "never" => Err("this program may ask"),
        Err(_) => Ok(()),
    }
}

/// Allocate `mb` MiB in 1 MiB blocks, touch every page, check, free.
fn heap(mb: usize) -> Result<(), &'static str> {
    let mut blocks: Vec<Vec<u8>> = Vec::new();
    for i in 0..mb {
        let mut v = Vec::new();
        v.try_reserve_exact(1 << 20).map_err(|_| "out of memory")?;
        v.resize(1 << 20, (i % 251) as u8);
        blocks.push(v);
    }
    for (i, b) in blocks.iter().enumerate() {
        if b.iter().step_by(4096).any(|&x| x != (i % 251) as u8) {
            return Err("heap data corrupted");
        }
    }
    drop(blocks);
    // Freed memory is reused: this must not need new chunks.
    let again: Vec<u8> = alloc::vec![1; 8 << 20];
    println!("ok heap {} MiB (then {} MiB reused)", mb, again.len() >> 20);
    Ok(())
}

/// Four threads increment shared counters; a mutex protects a vector.
fn threads() -> Result<(), &'static str> {
    const N: u64 = 4;
    const EACH: u64 = 20_000;
    let atomic = Arc::new(AtomicU64::new(0));
    let list = Arc::new(Mutex::new(Vec::new()));
    let mut handles = Vec::new();
    for id in 0..N {
        let (atomic, list) = (atomic.clone(), list.clone());
        handles.push(
            thread::spawn(move || {
                for i in 0..EACH {
                    atomic.fetch_add(1, Ordering::Relaxed);
                    if i % 1000 == 0 {
                        list.lock().push(id);
                    }
                }
            })
            .map_err(|_| "thread_spawn failed")?,
        );
    }
    for h in handles {
        h.join().map_err(|_| "join failed")?;
    }
    let got = atomic.load(Ordering::SeqCst);
    let pushes = list.lock().len() as u64;
    if got != N * EACH || pushes != N * EACH / 1000 {
        return Err("lost updates");
    }
    println!("ok threads {} x {} = {}", N, EACH, got);
    Ok(())
}

/// One program serves several pipes: poll reports exactly the ready ones.
fn poll() -> Result<(), &'static str> {
    let (r1, w1) = os::pipe().map_err(|_| "pipe")?;
    let (r2, w2) = os::pipe().map_err(|_| "pipe")?;
    let (r3, _w3) = os::pipe().map_err(|_| "pipe")?;
    let fds = [r1, r2, r3];
    if os::poll(&fds, 0) != Ok(0) {
        return Err("nothing should be ready yet");
    }
    let t0 = os::sysinfo().uptime_ms;
    if os::poll(&fds, 100) != Ok(0) || os::sysinfo().uptime_ms < t0 + 90 {
        return Err("timeout not honoured");
    }
    let _ = os::write(w2, b"x");
    if os::poll(&fds, u64::MAX) != Ok(0b010) {
        return Err("expected only the second pipe");
    }
    // A writer thread wakes a poll that is already waiting.
    let h = thread::spawn(move || {
        os::sleep_ms(50);
        let _ = os::write(w1, b"y");
    })
    .map_err(|_| "thread")?;
    let mut buf = [0u8; 4];
    let _ = os::read(r2, &mut buf);
    let m = os::poll(&fds, 5000).map_err(|_| "poll")?;
    h.join().map_err(|_| "join")?;
    if m != 0b001 {
        return Err("expected only the first pipe after the thread wrote");
    }
    println!("ok poll");
    Ok(())
}

fn shm_writer() -> Result<(), &'static str> {
    let fd = os::shm_open("p3test", 8192).map_err(|_| "shm_open")?;
    let m = os::mmap_fd(fd).map_err(|_| "mmap_fd")?;
    if m.len() != 8192 || m.iter().any(|&b| b != 0) {
        return Err("new region not 8 KiB of zeros");
    }
    m[..5].copy_from_slice(b"hello");
    m[8191] = 42;
    // Let a second process read it while we keep the region alive.
    let child = os::spawn(
        "/bin/p3test",
        &["p3test", "shm-reader"],
        os::INHERIT,
        os::INHERIT,
    )
    .map_err(|_| "spawn")?;
    if os::wait(child) != Ok(0) {
        return Err("reader failed");
    }
    if &m[5..10] != b"world" {
        return Err("reader's write not visible here");
    }
    println!("ok shm shared between two processes");
    Ok(())
}

fn shm_reader() -> Result<(), &'static str> {
    let fd = os::shm_open("p3test", 0).map_err(|_| "shm_open (existing)")?;
    let m = os::mmap_fd(fd).map_err(|_| "mmap_fd")?;
    if &m[..5] != b"hello" || m[8191] != 42 {
        return Err("writer's data not visible");
    }
    m[5..10].copy_from_slice(b"world");
    Ok(())
}

fn mmap(path: &str) -> Result<(), &'static str> {
    let fd = os::open(path, o::READ).map_err(|_| "open")?;
    let m = os::mmap_fd(fd).map_err(|_| "mmap_fd")?;
    let size = os::stat(path).map_err(|_| "stat")?.size as usize;
    if m.len() != size {
        return Err("mapping size differs from the file");
    }
    m[0] ^= 0xff; // private copy: writable
    println!("ok mmap {} ({} bytes)", path, m.len());
    Ok(())
}

/// As root: make a private file and a public one owned by uid 1001, then
/// become uid 1000 and check what is allowed.
fn perms() -> Result<(), &'static str> {
    let dir = "/tmp/perms";
    let _ = os::mkdir(dir);
    let put = |path: &str, text: &str| -> Result<(), &'static str> {
        let fd = os::open(path, o::WRITE | o::CREATE | o::TRUNCATE).map_err(|_| "create")?;
        os::write(fd, text.as_bytes()).map_err(|_| "write")?;
        os::close(fd).map_err(|_| "close")
    };
    put("/tmp/perms/secret", "only for 1001")?;
    put("/tmp/perms/public", "anyone may read")?;
    for (f, mode) in [("/tmp/perms/secret", 0o600), ("/tmp/perms/public", 0o644)] {
        os::chown(f, 1001).map_err(|_| "root chown")?;
        os::chmod(f, mode).map_err(|_| "root chmod")?;
    }
    if os::perm("/tmp/perms/secret") != Ok((1001, 0o600)) {
        return Err("perm() after chown/chmod");
    }
    os::setuid(1000).map_err(|_| "setuid")?;

    if os::open("/tmp/perms/secret", o::READ) != Err(os::Errno(13)) {
        return Err("uid 1000 read a 0600 file of uid 1001");
    }
    let fd = os::open("/tmp/perms/public", o::READ).map_err(|_| "cannot read a 0644 file")?;
    let _ = os::close(fd);
    if os::open("/tmp/perms/public", o::WRITE).is_ok() {
        return Err("wrote a 0644 file of another user");
    }
    if os::chmod("/tmp/perms/secret", 0o666).is_ok() {
        return Err("chmod of another user's file");
    }
    if os::chown("/tmp/perms/public", 1000).is_ok() {
        return Err("chown as a normal user");
    }
    // New files and directories are private to their creator.
    put("/tmp/perms/mine", "mine")?;
    if os::perm("/tmp/perms/mine") != Ok((1000, 0o600)) {
        return Err("new file is not 0600 and mine");
    }
    os::mkdir("/tmp/perms/box").map_err(|_| "mkdir")?;
    if os::perm("/tmp/perms/box") != Ok((1000, 0o700)) {
        return Err("new directory is not 0700 and mine");
    }
    os::chmod("/tmp/perms/mine", 0o644).map_err(|_| "owner chmod")?;
    if os::perm("/tmp/perms/mine") != Ok((1000, 0o644)) {
        return Err("chmod by the owner");
    }
    println!("ok perms: private files stay private, new files are 0600");
    Ok(())
}

/// The whole of a small file, or None.
fn read_text(path: &str) -> Option<Vec<u8>> {
    let fd = os::open(path, o::READ).ok()?;
    let mut out = Vec::new();
    let mut buf = [0u8; 256];
    while let Ok(n @ 1..) = os::read(fd, &mut buf) {
        out.extend_from_slice(&buf[..n]);
    }
    let _ = os::close(fd);
    Some(out)
}

/// The `rename` and `disk_space` calls, as uid 1000 and then sandboxed:
/// another case of a name keeps the owner, nothing is replaced, and
/// neither a normal user nor an agent can move system files or secrets.
/// The kernel test removes /disk/p3r and /disk/secrets/p3r.txt after.
fn rename() -> Result<(), &'static str> {
    const EACCES: os::Errno = os::Errno(13);
    const EEXIST: os::Errno = os::Errno(17);
    let put = |path: &str, text: &str| -> Result<(), &'static str> {
        let fd = os::open(path, o::WRITE | o::CREATE | o::TRUNCATE).map_err(|_| "create")?;
        os::write(fd, text.as_bytes()).map_err(|_| "write")?;
        os::close(fd).map_err(|_| "close")
    };
    let _ = os::mkdir("/disk/secrets");
    put("/disk/secrets/p3r.txt", "secret")?;
    os::mkdir("/disk/p3r").map_err(|_| "mkdir /disk/p3r")?;
    os::setuid(1000).map_err(|_| "setuid")?;

    put("/disk/p3r/Mine.txt", "mine")?;
    for f in ["/disk/perms", "/disk/passwd", "/disk/shadow"] {
        if os::rename(f, "/disk/p3r/x") != Err(EACCES) {
            return Err("a user moved a system file away");
        }
        if os::rename("/disk/p3r/Mine.txt", f) != Err(EACCES) {
            return Err("a user put a file in a system file's place");
        }
    }
    os::rename("/disk/p3r/Mine.txt", "/disk/p3r/mine.TXT").map_err(|_| "case change")?;
    if os::perm("/disk/p3r/mine.TXT") != Ok((1000, 0o600)) {
        return Err("a case change lost the owner");
    }
    os::mkdir("/disk/p3r/a").map_err(|_| "mkdir a")?;
    os::rename("/disk/p3r/mine.TXT", "/disk/p3r/a/Moved.txt").map_err(|_| "move")?;
    if read_text("/disk/p3r/a/Moved.txt").as_deref() != Some(b"mine".as_slice())
        || os::perm("/disk/p3r/a/Moved.txt") != Ok((1000, 0o600))
    {
        return Err("moved: wrong contents or owner");
    }
    put("/disk/p3r/other.txt", "other")?;
    if os::rename("/disk/p3r/other.txt", "/disk/p3r/a/Moved.txt") != Err(EEXIST)
        || read_text("/disk/p3r/a/Moved.txt").as_deref() != Some(b"mine".as_slice())
    {
        return Err("rename replaced a file");
    }
    let (total, free) = os::disk_space("/disk").map_err(|_| "disk_space /disk")?;
    if total == 0 || free > total {
        return Err("disk_space: impossible numbers");
    }
    if os::disk_space("/tmp").is_ok() {
        return Err("disk_space of the memory tree");
    }

    if os::sandbox(os::cap::FS_WRITE, &["/disk/p3r"]) != Ok(os::cap::FS_WRITE) {
        return Err("sandbox");
    }
    if os::rename("/disk/secrets/p3r.txt", "/disk/p3r/stolen.txt") != Err(EACCES) {
        return Err("a sandboxed program moved a secret out");
    }
    if os::rename("/disk/p3r/a/Moved.txt", "/disk/secrets/planted.txt") != Err(EACCES) {
        return Err("a sandboxed program moved a file into the secrets");
    }
    if os::rename("/disk/p3r/a/Moved.txt", "/disk/elsewhere.txt") != Err(EACCES) {
        return Err("a sandboxed program moved a file out of its folder");
    }
    os::rename("/disk/p3r/a/Moved.txt", "/disk/p3r/a/again.txt")
        .map_err(|_| "rename inside the sandbox's folder")?;
    println!(
        "ok rename: owner kept, nothing replaced, system files and secrets refused; disk {} MiB, {} free",
        total >> 20,
        free >> 20
    );
    Ok(())
}

/// `fs_as`: root checks files as user 1000, as the desktop's Files will for
/// the person logged in. Its other rights stay root's, a program it starts
/// does not inherit it, and it ends with `fs_as(None)`.
fn fsas() -> Result<(), &'static str> {
    let put = |path: &str| -> Result<(), &'static str> {
        let fd = os::open(path, o::WRITE | o::CREATE | o::TRUNCATE).map_err(|_| "create")?;
        os::write(fd, b"x").map_err(|_| "write")?;
        os::close(fd).map_err(|_| "close")
    };
    let _ = os::mkdir("/tmp/fsas");
    let _ = os::mkdir("/tmp/fsas/home1001");
    put("/tmp/fsas/home1001/note")?;
    put("/tmp/fsas/theirs")?;
    for (f, mode) in [
        ("/tmp/fsas/home1001", 0o700),
        ("/tmp/fsas/home1001/note", 0o600),
        ("/tmp/fsas/theirs", 0o644),
    ] {
        os::chown(f, 1001).map_err(|_| "root chown")?;
        os::chmod(f, mode).map_err(|_| "root chmod")?;
    }
    os::fs_as(Some(1000)).map_err(|_| "fs_as as root")?;
    if os::open("/tmp/fsas/home1001/note", o::READ).is_ok() {
        return Err("as 1000: read a file in another user's private home");
    }
    if os::open("/tmp/fsas/home1001/new", o::WRITE | o::CREATE).is_ok() {
        return Err("as 1000: created a file in another user's home");
    }
    if os::open("/tmp/fsas/theirs", o::WRITE).is_ok() {
        return Err("as 1000: wrote another user's 0644 file");
    }
    if os::unlink("/tmp/fsas/theirs").is_ok() {
        return Err("as 1000: deleted another user's file");
    }
    if os::open("/disk/shadow", o::READ).is_ok() {
        return Err("as 1000: read /disk/shadow");
    }
    let fd =
        os::open("/tmp/fsas/theirs", o::READ).map_err(|_| "as 1000: cannot read a 0644 file")?;
    let _ = os::close(fd);
    put("/tmp/fsas/mine")?;
    if os::perm("/tmp/fsas/mine") != Ok((1000, 0o600)) {
        return Err("as 1000: a new file is not 1000's");
    }
    if os::getuid() != 0 {
        return Err("fs_as changed the uid");
    }
    // A program started now is root, without fs_as.
    let child = os::spawn(
        "/bin/p3test",
        &["p3test", "fsas-child"],
        os::INHERIT,
        os::INHERIT,
    )
    .map_err(|_| "spawn")?;
    if os::wait(child) != Ok(0) {
        return Err("the child inherited fs_as");
    }
    os::fs_as(None).map_err(|_| "fs_as(None)")?;
    let fd = os::open("/tmp/fsas/home1001/note", o::READ).map_err(|_| "not root again")?;
    let _ = os::close(fd);
    // Only root may use it.
    os::setuid(1000).map_err(|_| "setuid")?;
    if os::fs_as(Some(0)).is_ok() {
        return Err("a normal user used fs_as");
    }
    println!("ok fs_as: files checked as 1000, not inherited, root again after");
    Ok(())
}

fn fsas_child() -> Result<(), &'static str> {
    let fd = os::open("/tmp/fsas/home1001/note", o::READ).map_err(|_| "child is not root")?;
    let _ = os::close(fd);
    Ok(())
}

/// `spawn_as`: root starts a program as user 1000, writing only in one
/// folder; root itself is unchanged, and a normal user cannot use it.
fn spawnas() -> Result<(), &'static str> {
    let _ = os::mkdir("/tmp/spawnas");
    let _ = os::mkdir("/tmp/spawnas/home");
    os::chown("/tmp/spawnas/home", 1000).map_err(|_| "root chown")?;
    if os::spawn_as(Some((0, &["/tmp/spawnas/home"]))).is_ok() {
        return Err("spawn_as accepted uid 0");
    }
    os::spawn_as(Some((1000, &["/tmp/spawnas/home"]))).map_err(|_| "spawn_as as root")?;
    let child = os::spawn(
        "/bin/p3test",
        &["p3test", "spawnas-child"],
        os::INHERIT,
        os::INHERIT,
    )
    .map_err(|_| "spawn")?;
    let code = os::wait(child);
    os::spawn_as(None).map_err(|_| "spawn_as(None)")?;
    if code != Ok(0) {
        return Err("the child did not run as 1000, confined");
    }
    if os::getuid() != 0 {
        return Err("spawn_as changed the caller");
    }
    os::setuid(1000).map_err(|_| "setuid")?;
    if os::spawn_as(Some((1001, &["/tmp"]))).is_ok() {
        return Err("a normal user used spawn_as");
    }
    println!("ok spawn_as: child runs as 1000, writes only in its folder");
    Ok(())
}

fn spawnas_child() -> Result<(), &'static str> {
    if os::getuid() != 1000 {
        return Err("child uid is not 1000");
    }
    let fd = os::open("/tmp/spawnas/home/f", o::WRITE | o::CREATE)
        .map_err(|_| "cannot write in its home")?;
    let _ = os::close(fd);
    if os::open("/tmp/spawnas/outside", o::WRITE | o::CREATE).is_ok() {
        return Err("wrote outside its folder");
    }
    Ok(())
}

/// Display drivers (docs/display-step-b-plan.md): only a package signed
/// with the Sefar OS key, for a card this computer has, starts; root alone
/// cannot claim the card; the driver may claim only its own card.
const TEST_DRIVER: &str = "/lib/drivers/tests/gfx.sr";

fn gfx() -> Result<(), &'static str> {
    let (bdf, _, _) = os::first_display().ok_or("no display device")?;
    if os::gfx_claim(bdf).is_ok() {
        return Err("root claimed the display without being a signed driver");
    }
    if os::driver_start("/lib/drivers/tests/otherkey.sr", "").is_ok() {
        return Err("a driver signed by another key started");
    }
    if os::driver_start("/lib/drivers/tests/nocard.sr", "").is_ok() {
        return Err("a driver for a card this computer lacks started");
    }
    if os::driver_start("/bin/p3test", "").is_ok() {
        return Err("a program that is not a package started as a driver");
    }
    // One byte changed in the middle of a signed driver: refused.
    let mut data = os::users::read_file(TEST_DRIVER)
        .ok_or("cannot read the test driver")?
        .into_bytes();
    let mid = data.len() / 2;
    data[mid] ^= 1;
    let fd = os::open("/tmp/changed.sr", o::WRITE | o::CREATE | o::TRUNCATE)
        .map_err(|_| "cannot write /tmp/changed.sr")?;
    let _ = os::write(fd, &data);
    let _ = os::close(fd);
    if os::driver_start("/tmp/changed.sr", "").is_ok() {
        return Err("a driver changed after signing started");
    }
    let _ = os::unlink("/tmp/changed.sr");
    // A sandboxed program can neither start a driver nor claim the card.
    let c = os::spawn(
        "/bin/p3test",
        &["p3test", "gfx-sandboxed"],
        os::INHERIT,
        os::INHERIT,
    )
    .map_err(|_| "spawn")?;
    if os::wait(c) != Ok(0) {
        return Err("a sandboxed program started a driver or claimed the display");
    }
    // The signed one starts, and checks the rest from inside.
    let drv =
        os::driver_start(TEST_DRIVER, "gfx-driver").map_err(|_| "the signed driver was refused")?;
    if os::wait(drv) != Ok(0) {
        return Err("the driver's own checks failed");
    }
    println!("ok gfx: only a signed driver for a card here starts; root cannot claim");
    Ok(())
}

/// Memory for the card: only behind an IOMMU, never by physical address,
/// within the limit.
fn gfx_dma() -> Result<&'static str, &'static str> {
    use os::gpu::driver::Dma;
    match Dma::look() {
        Ok(kept) if kept.len() <= 8 => {}
        Err(e) if e.0 == 19 && Dma::open().is_err() => {
            return Ok("no IOMMU: no memory for the card");
        }
        _ => return Err("looking at the card's unit"),
    }
    let dma = Dma::open().map_err(|_| "opening the card's memory")?;
    let a = dma.alloc(8192).map_err(|_| "memory for the card")?;
    let b = dma.alloc(4096).map_err(|_| "more memory for the card")?;
    if a.card == b.card || a.card % 4096 != 0 || a.card + 8192 > 1 << 32 {
        return Err("bad card addresses");
    }
    // SAFETY: the two pages just given to this program.
    unsafe {
        let p = (a.at + 8184) as *mut u64;
        if p.read_volatile() != 0 {
            return Err("the card's memory is not zeroed");
        }
        p.write_volatile(5);
    }
    for bad in [0, 1, 4095, (64 << 20) + 4096, !4095] {
        if dma.alloc(bad).is_ok() {
            return Err("a bad size was accepted");
        }
    }
    if dma.alloc(64 << 20).is_ok() {
        return Err("the memory limit was passed");
    }
    if dma.bank(1, 0).is_ok() {
        return Err("a bank before the picture");
    }
    dma.free(b);
    let c = dma.alloc(4096).map_err(|_| "memory after freeing")?;
    if c.card != b.card {
        return Err("a freed card address was not reused");
    }
    Ok("card memory behind the IOMMU")
}

/// Inside the test driver: not root, writes nothing, claims only its card.
fn gfx_driver() -> Result<(), &'static str> {
    let (bdf, vendor, device) = os::first_display().ok_or("no display device")?;
    if os::getuid() == 0 {
        return Err("the driver runs as root");
    }
    if os::open("/tmp/driver-wrote", o::WRITE | o::CREATE).is_ok() {
        return Err("the driver wrote a file");
    }
    if os::spawn("/bin/hello", &["hello"], os::INHERIT, os::INHERIT).is_ok() {
        return Err("the driver started a program");
    }
    // Only its own card: 00:00.0 is the host bridge.
    if bdf != 0 && os::gfx_claim(0).is_ok() {
        return Err("claimed a device that is not its card");
    }
    if os::gfx_map_bar(0, true).is_ok() {
        return Err("mapped a BAR without a claim");
    }
    let id = os::gfx_claim(bdf).map_err(|_| "the driver cannot claim its card")?;
    if id != (u32::from(vendor) << 16 | u32::from(device)) {
        return Err("the claim returned another device");
    }
    let (addr, size) = os::gfx_map_bar(0, true).map_err(|_| "map BAR 0")?;
    if addr == 0 || size < 1 << 20 {
        return Err("BAR 0 is too small for a picture");
    }
    // Reading the picture memory works (no fault).
    let _ = unsafe { core::ptr::read_volatile(addr as *const u32) };
    if os::gfx_map_bar(5, false).is_ok() {
        return Err("mapped a BAR the device does not have");
    }
    if os::gfx_set_scanout(0, size - 4096, 640, 480, 2560).is_ok() {
        return Err("a picture past the end of the BAR was accepted");
    }
    if os::gfx_set_scanout(0, 0, 640, 480, 100).is_ok() {
        return Err("a pitch smaller than a line was accepted");
    }
    let engine = gfx_dma()?;
    let generation = os::gfx_set_scanout(0, 0, 640, 480, 2560).map_err(|_| "set the picture")?;
    if os::gpu::driver::Dma::open().is_ok() {
        return Err("memory for the card was opened after the picture");
    }
    let proc_text = os::users::read_file("/proc/sefar-display").unwrap_or_default();
    if !proc_text.contains("picture 640x480") || !proc_text.contains("driver pid") {
        return Err("/proc/sefar-display does not show the driver and picture");
    }
    println!(
        "ok gfx-driver: {:04x}:{:04x} claimed by uid {}, BAR 0 {} KiB, generation {}, {engine}",
        vendor,
        device,
        os::getuid(),
        size >> 10,
        generation
    );
    Ok(())
}

fn gfx_sandboxed() -> Result<(), &'static str> {
    let (bdf, _, _) = os::first_display().ok_or("no display device")?;
    os::sandbox(0, &[]).map_err(|_| "sandbox")?;
    if os::driver_start(TEST_DRIVER, "gfx-driver").is_ok() {
        return Err("started a driver");
    }
    if os::gfx_claim(bdf).is_ok() {
        return Err("claimed");
    }
    Ok(())
}

/// A display driver that takes the card and then never answers.
fn gfx_silent() -> Result<(), &'static str> {
    let (bdf, _, _) = os::first_display().ok_or("no display device")?;
    os::gfx_claim(bdf).map_err(|_| "claim")?;
    loop {
        os::sleep_ms(1000);
    }
}

/// The watchdog: a mode change asked of a driver that never answers fails
/// after about 15 s, the driver is stopped and its claim ends.
fn gfxwatch() -> Result<(), &'static str> {
    let drv = os::driver_start(TEST_DRIVER, "gfx-silent").map_err(|_| "start the silent driver")?;
    let proc_has = |t: &str| {
        os::users::read_file("/proc/sefar-display")
            .unwrap_or_default()
            .contains(t)
    };
    let mut up = false;
    for _ in 0..50 {
        if proc_has("driver pid") {
            up = true;
            break;
        }
        os::sleep_ms(100);
    }
    if !up {
        let _ = os::kill(drv);
        let _ = os::wait(drv);
        return Err("the silent driver did not claim the card");
    }
    let t0 = os::clock().0;
    let r = os::gfx_set_mode(1024, 768);
    let took = os::clock().0 - t0;
    // The watchdog killed it: wait returns at once.
    let _ = os::wait(drv);
    if r.is_ok() {
        return Err("a driver that never answers made the change succeed");
    }
    if !(13..=30).contains(&took) {
        return Err("the watchdog did not stop the driver after about 15 s");
    }
    if os::gpu::info().is_ok() {
        return Err("GPU registration survived driver");
    }
    if proc_has("driver pid") {
        return Err("the claim stayed after the watchdog stopped the driver");
    }
    println!("ok gfxwatch: a silent driver is stopped after {} s", took);
    Ok(())
}

/// The bochs driver as a program: it takes the card, a mode change goes
/// through it, and when it is killed the claim ends and the picture stays.
fn gfxdrv() -> Result<(), &'static str> {
    let drv = os::driver_start("/lib/drivers/bochs.sr", "").map_err(|_| "start the driver")?;
    let r = gfxdrv_with(drv);
    // Never leave the driver behind, whatever happened.
    let _ = os::kill(drv);
    let _ = os::wait(drv);
    r
}

fn gfxdrv_with(drv: u64) -> Result<(), &'static str> {
    let proc_has = |t: &str| {
        os::users::read_file("/proc/sefar-display")
            .unwrap_or_default()
            .contains(t)
    };
    let mut up = false;
    for _ in 0..50 {
        if proc_has("driver pid") {
            up = true;
            break;
        }
        os::sleep_ms(100);
    }
    if !up {
        return Err("the driver did not claim the card");
    }
    os::gfx_set_mode(1024, 768).map_err(|_| "mode 1024x768 refused")?;
    // Permission is checked before touching any device, even for root.
    if os::gfx_cursor(0, 0) != Err(os::Errno(1)) {
        return Err("cursor request without display ownership");
    }
    let gpu = os::gpu::info().map_err(|_| "GPU info")?;
    if (
        gpu.vendor, gpu.device, gpu.width, gpu.height, gpu.pitch, gpu.caps,
    ) != (0x1234, 0x1111, 1024, 768, 4096, os::gpu::COPY_RECT)
    {
        return Err("wrong GPU v1 identity, layout or backend");
    }
    let rect = os::gpu::CopyRect {
        src: (2, 2),
        dst: (16, 4),
        width: 3,
        height: 2,
    };
    if os::gpu::register(gpu.generation, os::gpu::HARDWARE_COPY) != Err(os::Errno(1))
        || os::gpu::copy(gpu.generation, rect) != Err(os::Errno(1))
    {
        return Err("GPU registration or copy without ownership");
    }
    let fb = os::fb_acquire().map_err(|_| "take Bochs screen")?;
    if (fb.width, fb.height, fb.pitch) != (gpu.width, gpu.height, gpu.pitch) {
        return Err("wrong framebuffer mapping");
    }
    if os::gpu::copy(
        gpu.generation,
        os::gpu::CopyRect {
            dst: (1023, 0),
            ..rect
        },
    ) != Err(os::Errno(22))
        || os::gpu::copy(
            gpu.generation,
            os::gpu::CopyRect {
                dst: (3, 2),
                ..rect
            },
        ) != Err(os::Errno(22))
    {
        return Err("accepted invalid GPU rectangle");
    }
    // SAFETY: the exclusive 1024x768 mapping and pitch were checked above.
    // Use two rows with different values and guard pixels on either side.
    let pixel = |x: u64, y: u64| (fb.addr + y * fb.pitch + 4 * x) as *mut u32;
    for y in 0..2 {
        for x in 0..3 {
            unsafe {
                pixel(2 + x, 2 + y).write_volatile((11 + x + y * 3) as u32);
            }
        }
        for x in 15..20 {
            unsafe {
                pixel(x, 4 + y).write_volatile(255);
            }
        }
    }
    unsafe {
        core::arch::x86_64::_mm_sfence();
    }
    os::gpu::copy(gpu.generation, rect).map_err(|_| "GPU v1 copy")?;
    for y in 0..2 {
        for x in 15..20 {
            let expected = if x == 15 || x == 19 {
                255
            } else {
                (11 + x - 16 + y * 3) as u32
            };
            if unsafe { pixel(x, 4 + y).read_volatile() } != expected {
                return Err("GPU copy pixels or guard");
            }
        }
    }
    println!("ok GPU v1: signed software driver, two rows and guard pixels");
    let fallback = os::gfx_cursor(0, 0);
    os::fb_release().map_err(|_| "release Bochs screen")?;
    if fallback != Err(os::Errno(19)) || !proc_has("cursor software") {
        return Err("Bochs did not use software cursor");
    }
    if !proc_has("picture 1024x768 pitch 4096") {
        return Err("the picture is not 1024x768 after the mode change");
    }
    if os::gfx_set_mode(1002, 700).is_ok() {
        return Err("a width the card cannot take was accepted");
    }
    os::gfx_set_mode(800, 600).map_err(|_| "mode 800x600 refused")?;
    os::fb_acquire().map_err(|_| "take new screen")?;
    let stale = os::gpu::copy(gpu.generation, rect);
    os::fb_release().map_err(|_| "release new screen")?;
    if stale != Err(os::Errno(11)) {
        return Err("GPU stale generation");
    }
    let _ = os::kill(drv);
    let _ = os::wait(drv);
    if os::gpu::info().is_ok() {
        return Err("GPU registration survived driver");
    }
    if proc_has("driver pid") {
        return Err("the claim stayed after the driver died");
    }
    if !proc_has("picture 800x600") {
        return Err("the last picture was not kept");
    }
    if os::gfx_set_mode(1024, 768).is_ok() {
        return Err("a mode change without a driver succeeded");
    }
    println!("ok gfxdrv: modes through the driver; its death ends the claim, the picture stays");
    Ok(())
}

/// A system call libsefar has no function for.
fn raw(n: u64, a: [u64; 6]) -> i64 {
    let r: i64;
    // SAFETY: the kernel validates every argument.
    unsafe {
        core::arch::asm!("syscall", inlateout("rax") n as i64 => r,
            in("rdi") a[0], in("rsi") a[1], in("rdx") a[2],
            in("r10") a[3], in("r8") a[4], in("r9") a[5],
            lateout("rcx") _, lateout("r11") _)
    };
    r
}

/// Memory for compiled code: a thread writes it or runs it, never both.
fn jit(step: &str) -> Result<(), &'static str> {
    const MMAP: u64 = 348;
    const MPROTECT: u64 = 349;
    const VIEW: u64 = 88;
    const ANON: u64 = 0x22;
    const JIT: u64 = 0x4000_0000;
    const PAGE: u64 = 4096;
    const ACCES: i64 = -13;
    const WRONG: u64 = 1 << 40;
    let call = |n: u64, a: [u64; 6]| raw(n, a);
    let map = |at: u64, pages: u64, prot: u64, flags: u64| {
        call(MMAP, [at, pages * PAGE, prot, flags, u64::MAX, 0])
    };
    let protect =
        |at: u64, pages: u64, prot: u64| call(MPROTECT, [at, pages * PAGE, prot, 0, 0, 0]);
    fn view(writing: bool) {
        assert_eq!(raw(88, [writing as u64, 0, 0, 0, 0, 0]), 0);
    }
    /// `mov eax, value; ret`
    fn put(at: u64, value: u32) {
        let code = 0xc300_0000_00b8 | (value as u64) << 8;
        // SAFETY: the test's own page, written in the writing view.
        unsafe { (at as *mut u64).write_volatile(code) };
    }
    fn run(at: u64) -> u32 {
        // SAFETY: `put` wrote a whole function there.
        unsafe { core::mem::transmute::<u64, extern "C" fn() -> u32>(at)() }
    }
    let may = call(VIEW, [2, 0, 0, 0, 0, 0]);
    if step == "none" {
        let refused = map(0, 1, 0, ANON | JIT) < 0 && call(VIEW, [1, 0, 0, 0, 0, 0]) < 0;
        println!("jit: may {} refused {}", may, refused);
        return if may == 0 && refused && map(0, 1, 7, ANON) == ACCES {
            Ok(())
        } else {
            Err("a program without leave may compile")
        };
    }
    // Ordinary memory is never both, for this program either.
    let plain = map(0, 1, 3, ANON);
    if may != 1 || map(0, 1, 7, ANON) != ACCES || plain < 0 || protect(plain as u64, 1, 7) != ACCES
    {
        return Err("ordinary memory may be both, or no leave");
    }
    let at = map(0, 64, 0, ANON | JIT);
    if at < 0 || protect(at as u64, 4, 7) != 0 {
        return Err("no memory for code");
    }
    let at = at as u64;
    view(true);
    put(at, 41);
    match step {
        "write" => {
            view(false);
            put(at, 1); // must stop the program
            return Err("wrote what it runs");
        }
        "run" => {
            run(at); // must stop the program
            return Err("ran what it writes");
        }
        _ => {}
    }
    // The view is the thread's, also after it has left the processor.
    os::sys::sleep_ms(30);
    put(at, 42);
    put(at + PAGE, 7); // first touched in the writing view
    view(false);
    if run(at) != 42 || run(at + PAGE) != 7 {
        return Err("the code is not what was written");
    }
    // The kernel does not write code for a program either.
    let into = raw(37, [at, 8, 0, 0, 0, 0]);
    view(true);
    let into2 = raw(37, [at, 8, 0, 0, 0, 0]);
    view(false);
    if into >= 0 || into2 >= 0 || run(at) != 42 {
        return Err("the kernel wrote code");
    }
    // One thread runs it while another writes it.
    let stop = Arc::new(AtomicU64::new(0));
    let (s, runs) = (stop.clone(), Arc::new(AtomicU64::new(0)));
    let r = runs.clone();
    let other = thread::spawn(move || {
        while s.load(Ordering::SeqCst) == 0 {
            let v = run(at);
            if !(42..2042).contains(&v) {
                r.store(WRONG + v as u64, Ordering::SeqCst);
                return;
            }
            r.fetch_add(1, Ordering::SeqCst);
        }
    });
    let other = other.map_err(|_| "thread_spawn failed")?;
    view(true);
    for i in 0..2000 {
        put(at, 42 + i);
        if i % 200 == 0 {
            os::sys::sleep_ms(2);
        }
    }
    view(false);
    stop.store(1, Ordering::SeqCst);
    other.join().map_err(|_| "join failed")?;
    let n = runs.load(Ordering::SeqCst);
    if n >= WRONG {
        println!("jit: the other thread got {}", n - WRONG);
        return Err("a thread ran something never written");
    }
    if n == 0 {
        return Err("the other thread never ran it");
    }
    // Written once more with nobody running it. (Not the loop's last value:
    // QEMU with parallel processors may keep a translation of code that was
    // rewritten while another processor ran it.)
    view(true);
    put(at, 2042);
    view(false);
    if run(at) != 2042 {
        return Err("the last code written is not what runs");
    }
    // Given back and taken again: empty. Data there is seen in both views.
    let again = map(at, 2, 0, ANON | 0x10);
    if again != at as i64 || protect(at, 1, 7) != 0 || protect(at + PAGE, 1, 3) != 0 {
        return Err("not mapped again");
    }
    let word = |a: u64| {
        // SAFETY: a mapped page of the test's own.
        unsafe { (a as *const u64).read_volatile() }
    };
    let empty = word(at) == 0 && word(at + PAGE) == 0;
    put(at + PAGE, 5);
    view(true);
    let seen = word(at + PAGE) != 0;
    put(at + PAGE, 6);
    put(at, 43);
    view(false);
    let ok = empty && seen && word(at + PAGE) >> 8 & 0xff == 6 && run(at) == 43;
    if !ok || call(68, [at, 64 * PAGE, 0, 0, 0, 0]) != 0 {
        return Err("memory taken again");
    }
    println!("ok jit: {} runs beside the writer", n);
    Ok(())
}
