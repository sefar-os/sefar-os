// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Raw system calls (ABI v0).

use alloc::string::String;
use alloc::vec::Vec;
use core::arch::asm;

pub mod nr {
    pub const EXIT: u64 = 0;
    pub const WRITE: u64 = 1;
    pub const READ: u64 = 2;
    pub const OPEN: u64 = 3;
    pub const CLOSE: u64 = 4;
    pub const YIELD: u64 = 5;
    pub const SLEEP_MS: u64 = 6;
    pub const SPAWN: u64 = 7;
    pub const WAIT: u64 = 8;
    pub const STAT: u64 = 9;
    pub const READDIR: u64 = 10;
    pub const PIPE: u64 = 11;
    pub const GETPID: u64 = 12;
    pub const SYSINFO: u64 = 13;
    pub const UNLINK: u64 = 14;
    pub const MKDIR: u64 = 15;
    pub const PS: u64 = 16;
    pub const FB_ACQUIRE: u64 = 17;
    pub const INPUT_POLL: u64 = 18;
    pub const MMAP_ANON: u64 = 19;
    pub const FD_READY: u64 = 20;
    pub const FB_RELEASE: u64 = 21;
    pub const DUP2: u64 = 22;
    pub const SOCKET: u64 = 23;
    pub const CONNECT: u64 = 24;
    pub const BIND: u64 = 25;
    pub const LISTEN: u64 = 26;
    pub const ACCEPT: u64 = 27;
    pub const SENDTO: u64 = 28;
    pub const RECVFROM: u64 = 29;
    pub const PING: u64 = 30;
    pub const NETINFO: u64 = 31;
    pub const SANDBOX: u64 = 32;
    pub const AUDIT: u64 = 33;
    pub const KILL: u64 = 34;
    pub const CONSOLE_LEADER: u64 = 35;
    pub const POWER: u64 = 36;
    pub const GETRANDOM: u64 = 37;
    pub const CLOCK: u64 = 38;
    pub const GETUID: u64 = 39;
    pub const SETUID: u64 = 40;
    pub const THREAD_SPAWN: u64 = 41;
    pub const THREAD_EXIT: u64 = 42;
    pub const THREAD_JOIN: u64 = 43;
    pub const POLL: u64 = 44;
    pub const SHM_OPEN: u64 = 45;
    pub const MMAP_FD: u64 = 46;
    pub const CHMOD: u64 = 47;
    pub const CHOWN: u64 = 48;
    pub const PERM: u64 = 49;
    pub const CONSENT_ASK: u64 = 50;
    pub const CONSENT_NEXT: u64 = 51;
    pub const CONSENT_REPLY: u64 = 52;
    pub const AUDIT_READ: u64 = 53;
    pub const CONSENT_GRANTS: u64 = 54;
    pub const CONSENT_REVOKE: u64 = 55;
    pub const DISK_LIST: u64 = 56;
    pub const INSTALL: u64 = 57;
    pub const SYSTEM_UPDATE: u64 = 90;
    pub const CONFIG_LOAD: u64 = 91;
    pub const EJECT: u64 = 92;
    pub const INPUT_WAIT: u64 = 93;
    pub const SPAWN_LIMITED: u64 = 94;
    pub const AGENT_BEGIN: u64 = 58;
    pub const UNDO_LIST: u64 = 59;
    pub const UNDO: u64 = 60;
    pub const UNDO_KEEP: u64 = 61;
    pub const BATTERY: u64 = 62;
    pub const SET_CLOCK: u64 = 63;
    pub const PCI_LIST: u64 = 64;
    pub const WIFI: u64 = 65;
    pub const PTY: u64 = 66;
    pub const UNIX: u64 = 67;
    pub const MUNMAP: u64 = 68;
    pub const RENAME: u64 = 69;
    pub const DISK_SPACE: u64 = 70;
    pub const SPLASH: u64 = 71;
    pub const FS_AS: u64 = 72;
    pub const SPAWN_AS: u64 = 73;
    pub const GFX_CLAIM: u64 = 74;
    pub const GFX_MAP_BAR: u64 = 75;
    pub const GFX_SET_SCANOUT: u64 = 76;
    pub const GFX_REQUEST: u64 = 77;
    pub const GFX_NEXT: u64 = 78;
    pub const GFX_MODES: u64 = 79;
    pub const DRIVER_START: u64 = 80;
    pub const AUDIO_WRITE: u64 = 81;
    pub const ARCH_PRCTL: u64 = 82;
    pub const FUTEX: u64 = 83;
    pub const SPAWN_WORKER: u64 = 85;
    pub const GPU: u64 = 86;
    pub const AUDIO_HDMI: u64 = 87;
    pub const MIC: u64 = 89;
    pub const CLOCK_GETTIME: u64 = 307;
}

/// Open flags.
pub mod o {
    pub const READ: u64 = 1;
    pub const WRITE: u64 = 2;
    pub const CREATE: u64 = 4;
    pub const TRUNCATE: u64 = 8;
    pub const APPEND: u64 = 16;
}

/// Use the caller's own descriptor for a child's stdin/stdout.
pub const INHERIT: u64 = u64::MAX;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Errno(pub i64);

/// "Try again": nothing to read, or no connection waiting yet.
pub const EAGAIN: i64 = 11;

impl Errno {
    pub fn name(self) -> &'static str {
        match self.0 {
            2 => "no such file or directory",
            3 => "no such process",
            4 => "interrupted",
            5 => "I/O error",
            7 => "argument or directory too large",
            8 => "not an executable",
            9 => "bad file descriptor",
            10 => "no such process",
            12 => "out of memory",
            16 => "device or resource busy",
            13 => "permission denied",
            14 => "bad address",
            17 => "already exists",
            20 => "not a directory",
            1 => "not permitted",
            21 => "is a directory",
            22 => "invalid argument",
            24 => "too many open files",
            28 => "no space left on device",
            30 => "read-only file system",
            32 => "broken pipe",
            34 => "result too large",
            36 => "name too long",
            38 => "not implemented",
            39 => "directory not empty",
            11 => "try again",
            88 => "not a socket",
            98 => "address in use",
            101 => "network unreachable",
            104 => "connection reset",
            106 => "already connected",
            107 => "not connected",
            110 => "timed out",
            111 => "connection refused",
            113 => "host unreachable",
            _ => "unknown error",
        }
    }
}

impl core::fmt::Display for Errno {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        f.write_str(self.name())
    }
}

pub type Result<T> = core::result::Result<T, Errno>;

#[inline(always)]
pub(crate) fn syscall(n: u64, a: [u64; 6]) -> i64 {
    let r: i64;
    // SAFETY: the kernel validates every argument; rcx/r11 are clobbered
    // by the `syscall` instruction itself.
    unsafe {
        asm!("syscall",
            inlateout("rax") n as i64 => r,
            in("rdi") a[0], in("rsi") a[1], in("rdx") a[2],
            in("r10") a[3], in("r8") a[4], in("r9") a[5],
            lateout("rcx") _, lateout("r11") _,
            options(nostack));
    }
    r
}

/// Raw system call, for tests and fuzzing.
pub fn raw_syscall(n: u64, a: [u64; 6]) -> i64 {
    syscall(n, a)
}

pub(crate) fn check(r: i64) -> Result<u64> {
    if (-4095..0).contains(&r) {
        Err(Errno(-r))
    } else {
        Ok(r as u64)
    }
}

pub fn exit(code: i64) -> ! {
    syscall(nr::EXIT, [code as u64, 0, 0, 0, 0, 0]);
    unreachable!()
}

pub fn write(fd: u64, b: &[u8]) -> Result<usize> {
    check(syscall(
        nr::WRITE,
        [fd, b.as_ptr() as u64, b.len() as u64, 0, 0, 0],
    ))
    .map(|n| n as usize)
}

pub fn read(fd: u64, b: &mut [u8]) -> Result<usize> {
    check(syscall(
        nr::READ,
        [fd, b.as_mut_ptr() as u64, b.len() as u64, 0, 0, 0],
    ))
    .map(|n| n as usize)
}

pub fn open(path: &str, flags: u64) -> Result<u64> {
    check(syscall(
        nr::OPEN,
        [path.as_ptr() as u64, path.len() as u64, flags, 0, 0, 0],
    ))
}

pub fn close(fd: u64) -> Result<()> {
    check(syscall(nr::CLOSE, [fd, 0, 0, 0, 0, 0])).map(|_| ())
}

pub fn yield_now() {
    syscall(nr::YIELD, [0; 6]);
}

pub fn sleep_ms(ms: u64) {
    syscall(nr::SLEEP_MS, [ms, 0, 0, 0, 0, 0]);
}

/// Start an installed app with a capability ceiling and no inherited descriptors.
pub fn spawn_limited(path: &str, id: &str, keep: u64) -> Result<u64> {
    check(syscall(
        nr::SPAWN_LIMITED,
        [
            path.as_ptr() as u64,
            path.len() as u64,
            id.as_ptr() as u64,
            id.len() as u64,
            keep,
            0,
        ],
    ))
}
/// Start `path` with `args` (args[0] is the program name by convention).
pub fn spawn(path: &str, args: &[&str], stdin: u64, stdout: u64) -> Result<u64> {
    let mut packed = Vec::new();
    for a in args {
        packed.extend_from_slice(a.as_bytes());
        packed.push(0);
    }
    check(syscall(
        nr::SPAWN,
        [
            path.as_ptr() as u64,
            path.len() as u64,
            packed.as_ptr() as u64,
            packed.len() as u64,
            stdin,
            stdout,
        ],
    ))
}

/// Wait for process `pid` and return its exit code.
pub fn wait(pid: u64) -> Result<i64> {
    let mut code: i64 = 0;
    check(syscall(
        nr::WAIT,
        [pid, &mut code as *mut i64 as u64, 0, 0, 0, 0],
    ))?;
    Ok(code)
}

#[derive(Debug, Default, Clone, Copy)]
#[repr(C)]
pub struct Stat {
    /// 1 = file, 2 = directory, 3 = device.
    pub kind: u64,
    pub size: u64,
}

pub fn stat(path: &str) -> Result<Stat> {
    let mut s = Stat::default();
    check(syscall(
        nr::STAT,
        [
            path.as_ptr() as u64,
            path.len() as u64,
            &mut s as *mut Stat as u64,
            0,
            0,
            0,
        ],
    ))?;
    Ok(s)
}

/// Directory listing: (kind char 'd'/'f'/'c', name).
pub fn readdir(path: &str) -> Result<Vec<(char, String)>> {
    let mut buf = alloc::vec![0u8; 4096];
    loop {
        let r = syscall(
            nr::READDIR,
            [
                path.as_ptr() as u64,
                path.len() as u64,
                buf.as_mut_ptr() as u64,
                buf.len() as u64,
                0,
                0,
            ],
        );
        match check(r) {
            Ok(n) => {
                let text = core::str::from_utf8(&buf[..n as usize]).unwrap_or("");
                return Ok(text
                    .lines()
                    .filter(|l| l.len() > 1)
                    .map(|l| (l.chars().next().unwrap(), String::from(&l[1..])))
                    .collect());
            }
            Err(Errno(34)) if buf.len() < 1 << 20 => buf.resize(buf.len() * 4, 0),
            Err(e) => return Err(e),
        }
    }
}

/// Returns (read end, write end).
pub fn pipe() -> Result<(u64, u64)> {
    let mut fds = [0u64; 2];
    check(syscall(nr::PIPE, [fds.as_mut_ptr() as u64, 0, 0, 0, 0, 0]))?;
    Ok((fds[0], fds[1]))
}

/// A new pseudo-terminal sized `cols` by `rows`: (master, slave).
pub fn pty_open(cols: u32, rows: u32) -> Result<(u64, u64)> {
    let mut fds = [0u64; 2];
    check(syscall(
        nr::PTY,
        [0, cols as u64, rows as u64, fds.as_mut_ptr() as u64, 0, 0],
    ))?;
    Ok((fds[0], fds[1]))
}

/// Tell the terminal on `fd` its new size.
pub fn pty_resize(fd: u64, cols: u32, rows: u32) -> Result<u64> {
    check(syscall(nr::PTY, [1, fd, cols as u64, rows as u64, 0, 0]))
}

/// Raw mode on the terminal on `fd`; returns whether it was raw already.
/// Fails when `fd` is not a pseudo-terminal.
pub fn pty_raw(fd: u64, raw: bool) -> Result<bool> {
    check(syscall(nr::PTY, [2, fd, raw as u64, 0, 0, 0])).map(|r| r != 0)
}

/// The process whose children Ctrl+C on the terminal stops.
pub fn pty_leader(fd: u64, pid: u64) -> Result<u64> {
    check(syscall(nr::PTY, [3, fd, pid, 0, 0, 0]))
}

pub fn getpid() -> u64 {
    syscall(nr::GETPID, [0; 6]) as u64
}

#[derive(Debug, Default, Clone, Copy)]
#[repr(C)]
pub struct SysInfo {
    pub uptime_ms: u64,
    pub mem_total_kib: u64,
    pub mem_free_kib: u64,
    pub heap_used_bytes: u64,
    pub threads: u64,
    pub processes: u64,
    pub cpus: u64,
}

/// Monotonic milliseconds without sampling the heap, scheduler and process
/// tables. Older kernels can still supply uptime through SYSINFO.
pub fn uptime_ms() -> u64 {
    let mut ts = [0u64; 2];
    if syscall(nr::CLOCK_GETTIME, [1, ts.as_mut_ptr() as u64, 0, 0, 0, 0]) == 0 {
        ts[0] * 1000 + ts[1] / 1_000_000
    } else {
        sysinfo().uptime_ms
    }
}

pub fn sysinfo() -> SysInfo {
    let mut s = SysInfo::default();
    syscall(nr::SYSINFO, [&mut s as *mut SysInfo as u64, 0, 0, 0, 0, 0]);
    s
}

pub fn unlink(path: &str) -> Result<()> {
    check(syscall(
        nr::UNLINK,
        [path.as_ptr() as u64, path.len() as u64, 0, 0, 0, 0],
    ))
    .map(|_| ())
}

pub fn mkdir(path: &str) -> Result<()> {
    check(syscall(
        nr::MKDIR,
        [path.as_ptr() as u64, path.len() as u64, 0, 0, 0, 0],
    ))
    .map(|_| ())
}

/// Move `old` to `new` on the same disk (a file, or a folder with all it
/// holds). Never replaces: if `new` exists the answer is `EEXIST`.
pub fn rename(old: &str, new: &str) -> Result<()> {
    check(syscall(
        nr::RENAME,
        [
            old.as_ptr() as u64,
            old.len() as u64,
            new.as_ptr() as u64,
            new.len() as u64,
            0,
            0,
        ],
    ))
    .map(|_| ())
}

/// Bytes in all and bytes free on the disk holding `path`.
pub fn disk_space(path: &str) -> Result<(u64, u64)> {
    let mut out = [0u64; 2];
    check(syscall(
        nr::DISK_SPACE,
        [
            path.as_ptr() as u64,
            path.len() as u64,
            out.as_mut_ptr() as u64,
            0,
            0,
            0,
        ],
    ))?;
    Ok((out[0], out[1]))
}

/// Text table of threads, one per line.
pub fn ps() -> Result<String> {
    let mut buf = alloc::vec![0u8; 8192];
    let n = check(syscall(
        nr::PS,
        [buf.as_mut_ptr() as u64, buf.len() as u64, 0, 0, 0, 0],
    ))?;
    buf.truncate(n as usize);
    Ok(String::from_utf8(buf).unwrap_or_default())
}

#[derive(Debug, Default, Clone, Copy)]
#[repr(C)]
pub struct FbInfo {
    pub addr: u64,
    pub width: u64,
    pub height: u64,
    /// Bytes per row.
    pub pitch: u64,
    pub bpp: u64,
    pub red_shift: u64,
    pub green_shift: u64,
    pub blue_shift: u64,
}

/// Take over the screen and input (one owner at a time).
pub fn fb_acquire() -> Result<FbInfo> {
    let mut i = FbInfo::default();
    check(syscall(
        nr::FB_ACQUIRE,
        [&mut i as *mut FbInfo as u64, 0, 0, 0, 0, 0],
    ))?;
    Ok(i)
}

/// Hand the screen back to the text console.
pub fn fb_release() -> Result<()> {
    check(syscall(nr::FB_RELEASE, [0; 6])).map(|_| ())
}

pub const EV_KEY: u32 = 1;
pub const EV_MOUSE: u32 = 2;
/// The computer's power button (from the kernel).
pub const EV_POWER: u32 = 3;
/// The mouse wheel: `c` = notches, positive towards the user (scroll down).
pub const EV_WHEEL: u32 = 4;
/// The picture on the screen changed size (a display driver set a mode):
/// call `fb_acquire` again for the new one. `a` = its generation.
pub const EV_DISPLAY: u32 = 5;
/// The lid was closed (`a` = 1) or opened (`a` = 0).
pub const EV_LID: u32 = 6;

/// Held with the key: bits of `Event::c` for key events, and of
/// `Event::a` from bit `MOUSE_HELD` for mouse events.
pub const HELD_SHIFT: i32 = 2;
pub const HELD_CTRL: i32 = 4;
pub const HELD_ALT: i32 = 8;
/// The Alt at the right, AltGr on many keyboards (`HELD_ALT` is set too).
pub const HELD_ALTGR: i32 = 16;
/// Caps Lock is on.
pub const HELD_CAPS: i32 = 32;
/// The key is held down and says so again.
pub const HELD_REPEAT: i32 = 64;
pub const MOUSE_HELD: u32 = 8;
/// Also in `Event::a` then: the pointer went from one place on the screen to
/// another (a tablet, a touchscreen), and `b`, `c` count its own pixels. A
/// mouse's are steps, whatever the screen.
pub const MOUSE_OWN_PIXELS: u32 = 1 << 7;
/// Also there: it came from a touchpad.
pub const MOUSE_TOUCHPAD: u32 = 1 << 6;

/// Key codes in `Event::b` for key events.
pub mod key {
    pub const ENTER: i32 = 1;
    pub const BACKSPACE: i32 = 2;
    pub const TAB: i32 = 3;
    pub const ESCAPE: i32 = 4;
    pub const UP: i32 = 5;
    pub const DOWN: i32 = 6;
    pub const LEFT: i32 = 7;
    pub const RIGHT: i32 = 8;
    pub const ALT_TAB: i32 = 9;
    pub const SUPER: i32 = 10;
    pub const HOME: i32 = 11;
    pub const END: i32 = 12;
    pub const DELETE: i32 = 13;
    pub const PAGE_UP: i32 = 14;
    pub const PAGE_DOWN: i32 = 15;
    /// Alt+Shift: switch the keyboard layout.
    pub const LAYOUT: i32 = 16;
    /// Shift+Page Up / Shift+Page Down: scroll back in a terminal.
    pub const SHIFT_PAGE_UP: i32 = 17;
    pub const SHIFT_PAGE_DOWN: i32 = 18;
    /// Print Screen, on its own or with what `Event::c` says is held.
    pub const PRINT_SCREEN: i32 = 19;
    /// The key beside the left Shift on European keyboards (`a` = < or >).
    pub const EXTRA: i32 = 20;
    pub const CTRL_BASE: i32 = 100;
    pub const CTRL_TAB: i32 = 126;
    pub const CTRL_SHIFT_TAB: i32 = 127;
    /// Ctrl + 1 through Ctrl + 9, starting at 1.
    pub const CTRL_ONE: i32 = 128;
}

/// Key: `a` = character (0 if none), `b` = key code. Mouse: `a` = buttons
/// (bit 0 left, bit 1 right), `b`/`c` = relative motion (positive c = down).
#[derive(Debug, Default, Clone, Copy)]
#[repr(C)]
pub struct Event {
    pub kind: u32,
    pub a: u32,
    pub b: i32,
    pub c: i32,
}

/// Wait for input as the display owner for up to 250 milliseconds.
pub fn input_wait(ms: u64) {
    if check(syscall(nr::INPUT_WAIT, [ms, 0, 0, 0, 0, 0])).is_err() {
        sleep_ms(10);
    }
}
/// Non-blocking: fill `buf` with pending events, return how many.
pub fn input_poll(buf: &mut [Event]) -> usize {
    check(syscall(
        nr::INPUT_POLL,
        [buf.as_mut_ptr() as u64, buf.len() as u64, 0, 0, 0, 0],
    ))
    .unwrap_or(0) as usize
}

/// Map `bytes` of zeroed memory.
pub fn mmap_anon(bytes: usize) -> Result<*mut u8> {
    check(syscall(nr::MMAP_ANON, [bytes as u64, 0, 0, 0, 0, 0])).map(|a| a as *mut u8)
}

/// Would `read(fd)` return immediately (data or end of file)?
pub fn fd_ready(fd: u64) -> bool {
    check(syscall(nr::FD_READY, [fd, 0, 0, 0, 0, 0])).unwrap_or(0) != 0
}

pub fn dup2(old: u64, new: u64) -> Result<u64> {
    check(syscall(nr::DUP2, [old, new, 0, 0, 0, 0]))
}

/// Like `wait`, but `Ok(None)` if the process is still running.
pub fn try_wait(pid: u64) -> Result<Option<i64>> {
    let mut code: i64 = 0;
    match check(syscall(
        nr::WAIT,
        [pid, &mut code as *mut i64 as u64, 1, 0, 0, 0],
    )) {
        Ok(_) => Ok(Some(code)),
        Err(Errno(16)) => Ok(None),
        Err(e) => Err(e),
    }
}

// ---- networking ----

pub const SOCK_TCP: u64 = 1;
pub const SOCK_UDP: u64 = 2;

pub fn socket(kind: u64) -> Result<u64> {
    check(syscall(nr::SOCKET, [kind, 0, 0, 0, 0, 0]))
}

pub fn connect(fd: u64, ip: u32, port: u16) -> Result<()> {
    check(syscall(nr::CONNECT, [fd, ip as u64, port as u64, 0, 0, 0])).map(|_| ())
}

/// Bind a UDP socket (0 = any free port); returns the port.
pub fn bind(fd: u64, port: u16) -> Result<u16> {
    check(syscall(nr::BIND, [fd, port as u64, 0, 0, 0, 0])).map(|p| p as u16)
}

pub fn listen(fd: u64, port: u16) -> Result<()> {
    check(syscall(nr::LISTEN, [fd, port as u64, 0, 0, 0, 0])).map(|_| ())
}

/// Returns (new fd, peer ip, peer port).
pub fn accept(fd: u64) -> Result<(u64, u32, u16)> {
    let mut peer = [0u64; 2];
    let nfd = check(syscall(
        nr::ACCEPT,
        [fd, peer.as_mut_ptr() as u64, 0, 0, 0, 0],
    ))?;
    Ok((nfd, peer[0] as u32, peer[1] as u16))
}

pub fn send_to(fd: u64, data: &[u8], ip: u32, port: u16) -> Result<usize> {
    check(syscall(
        nr::SENDTO,
        [
            fd,
            data.as_ptr() as u64,
            data.len() as u64,
            ip as u64,
            port as u64,
            0,
        ],
    ))
    .map(|n| n as usize)
}

/// Returns (length, source ip, source port).
pub fn recv_from(fd: u64, buf: &mut [u8]) -> Result<(usize, u32, u16)> {
    let mut addr = [0u64; 2];
    let n = check(syscall(
        nr::RECVFROM,
        [
            fd,
            buf.as_mut_ptr() as u64,
            buf.len() as u64,
            addr.as_mut_ptr() as u64,
            0,
            0,
        ],
    ))?;
    Ok((n as usize, addr[0] as u32, addr[1] as u16))
}

/// ICMP echo; returns the round-trip time in microseconds.
pub fn ping(ip: u32, seq: u16, timeout_ms: u64) -> Result<u64> {
    check(syscall(
        nr::PING,
        [ip as u64, seq as u64, timeout_ms, 0, 0, 0],
    ))
}

#[derive(Debug, Default, Clone, Copy)]
#[repr(C)]
pub struct NetInfo {
    pub ip: u64,
    pub mask: u64,
    pub gateway: u64,
    pub dns: u64,
    pub mac: u64,
    pub rx_frames: u64,
    pub tx_frames: u64,
    pub rx_dropped: u64,
    pub up: u64,
    pub irqs: u64,
    pub fw_dropped: u64,
    /// 0 unknown, 1 no cable, 2 cable connected.
    pub link: u64,
    /// 1 when the address came from a DHCP server.
    pub dhcp: u64,
}

pub fn netinfo() -> NetInfo {
    let mut n = NetInfo::default();
    syscall(nr::NETINFO, [&mut n as *mut NetInfo as u64, 0, 0, 0, 0, 0]);
    n
}

/// Capability bits for [`sandbox`].
pub mod cap {
    pub const FS_WRITE: u64 = 1;
    pub const NET: u64 = 2;
    pub const SPAWN: u64 = 4;
    pub const DISPLAY: u64 = 8;
    pub const ALL: u64 = 0xF;
}

/// Restrict this process (and its future children): keep only `keep`
/// capabilities and, if `roots` is non-empty, confine writes to those
/// directories. Can only narrow, never widen. Returns remaining caps.
pub fn sandbox(keep: u64, roots: &[&str]) -> Result<u64> {
    let mut packed = Vec::new();
    for r in roots {
        packed.extend_from_slice(r.as_bytes());
        packed.push(0);
    }
    check(syscall(
        nr::SANDBOX,
        [keep, packed.as_ptr() as u64, packed.len() as u64, 0, 0, 0],
    ))
}

/// Append a line to the kernel audit log (tagged with pid and name).
pub fn audit(msg: &str) {
    syscall(
        nr::AUDIT,
        [msg.as_ptr() as u64, msg.len() as u64, 0, 0, 0, 0],
    );
}

/// Exit code of a killed process.
pub const KILLED: i64 = -9;

/// Kill process `pid` (it exits with code -9). Allowed for your own
/// descendants, or anything not started by the kernel if you are not
/// sandboxed.
pub fn kill(pid: u64) -> Result<()> {
    check(syscall(nr::KILL, [pid, 0, 0, 0, 0, 0])).map(|_| ())
}

/// Kill all descendants of `pid` (not `pid` itself); returns how many.
pub fn kill_children(pid: u64) -> Result<u64> {
    check(syscall(nr::KILL, [pid, 1, 0, 0, 0, 0]))
}

/// Ctrl+C on the text console will kill this process's children.
pub fn set_console_leader() {
    syscall(nr::CONSOLE_LEADER, [0; 6]);
}

/// Power the machine off (ACPI S5). Only for unrestricted processes.
pub fn shutdown() -> Result<()> {
    check(syscall(nr::POWER, [0, 0, 0, 0, 0, 0])).map(|_| ())
}

/// Restart the machine. Only for unrestricted processes.
pub fn reboot() -> Result<()> {
    check(syscall(nr::POWER, [1, 0, 0, 0, 0, 0])).map(|_| ())
}

/// Fill `buf` with cryptographically secure random bytes (kernel ChaCha20).
pub fn getrandom(buf: &mut [u8]) {
    for chunk in buf.chunks_mut(4096) {
        syscall(
            nr::GETRANDOM,
            [chunk.as_mut_ptr() as u64, chunk.len() as u64, 0, 0, 0, 0],
        );
    }
}

/// Wall-clock time: (Unix seconds, microseconds, local UTC offset seconds).
pub fn clock() -> (i64, u32, i64) {
    let mut v = [0u64; 3];
    syscall(nr::CLOCK, [v.as_mut_ptr() as u64, 0, 0, 0, 0, 0]);
    (v[0] as i64, v[1] as u32, v[2] as i64)
}

/// The PCI devices found at boot, one per line:
/// `bus:dev.fn vendor:device class subclass` (hex).
pub fn pci_list() -> String {
    try_pci_list().unwrap_or_default()
}

pub fn try_pci_list() -> Result<String> {
    let mut buf = alloc::vec![0u8; 16384];
    let n = check(syscall(
        nr::PCI_LIST,
        [buf.as_mut_ptr() as u64, buf.len() as u64, 0, 0, 0, 0],
    ))?;
    buf.truncate((n as usize).min(buf.len()));
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

fn wifi_text(op: u64) -> Result<String> {
    let mut buf = alloc::vec![0u8; 32768];
    let n = check(syscall(
        nr::WIFI,
        [op, buf.as_mut_ptr() as u64, buf.len() as u64, 0, 0, 0],
    ))?;
    buf.truncate((n as usize).min(buf.len()));
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

/// Wi-Fi state and recent log lines (`card: none` without a card).
pub fn wifi_status() -> Result<String> {
    wifi_text(0)
}

/// Networks heard in the last scan: `ssid TAB bssid TAB channel TAB dBm TAB security`.
pub fn wifi_networks() -> Result<String> {
    wifi_text(1)
}

/// Ask for a new scan (results a few seconds later).
pub fn wifi_scan() -> Result<u64> {
    check(syscall(nr::WIFI, [2, 0, 0, 0, 0, 0]))
}

/// Join a WPA2 network with its pre-shared key (administrator only).
pub fn wifi_connect(ssid: &[u8], pmk: &[u8; 32]) -> Result<u64> {
    check(syscall(
        nr::WIFI,
        [
            3,
            ssid.as_ptr() as u64,
            ssid.len() as u64,
            pmk.as_ptr() as u64,
            0,
            0,
        ],
    ))
}

/// Leave the network (administrator only).
pub fn wifi_disconnect() -> Result<u64> {
    check(syscall(nr::WIFI, [4, 0, 0, 0, 0, 0]))
}

/// Set the wall clock (Unix seconds and microseconds, UTC). Only the
/// system's unrestricted programs may.
pub fn set_clock(secs: i64, us: u32) -> Result<u64> {
    check(syscall(nr::SET_CLOCK, [secs as u64, us as u64, 0, 0, 0, 0]))
}

/// Local date and time as (year, month, day, hour, minute, second).
pub fn local_time() -> (i64, u32, u32, u32, u32, u32) {
    let (secs, _, tz) = clock();
    let t = secs + tz;
    let z = t.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let s = t.rem_euclid(86_400) as u32;
    (
        yoe + era * 400 + (m <= 2) as i64,
        m,
        d,
        s / 3600,
        s / 60 % 60,
        s % 60,
    )
}

/// This process's user id (0 = root).
pub fn getuid() -> u32 {
    syscall(nr::GETUID, [0; 6]) as u32
}

/// Become user `uid`. Only root may do this, and it cannot be undone.
pub fn setuid(uid: u32) -> Result<()> {
    check(syscall(nr::SETUID, [uid as u64, 0, 0, 0, 0, 0])).map(|_| ())
}

/// Wait until one of `fds` is readable or `timeout_ms` passes (`u64::MAX`:
/// forever). Returns a bit mask: bit i set = `fds[i]` is ready.
pub fn poll(fds: &[u64], timeout_ms: u64) -> Result<u64> {
    check(syscall(
        nr::POLL,
        [fds.as_ptr() as u64, fds.len() as u64, timeout_ms, 0, 0, 0],
    ))
}

// ---- Unix sockets (non-blocking; for servers such as Wayland's) ----

/// A listening Unix socket bound to `path` (created there).
pub fn unix_listen(path: &str) -> Result<u64> {
    check(syscall(
        nr::UNIX,
        [0, path.as_ptr() as u64, path.len() as u64, 0, 0, 0],
    ))
}

/// The next connection on `fd`, or `Err(EAGAIN)` if none waits.
pub fn unix_accept(fd: u64) -> Result<u64> {
    check(syscall(nr::UNIX, [1, fd, 0, 0, 0, 0]))
}

/// A socket connected to the listening socket at `path` (non-blocking,
/// like the others).
pub fn unix_connect(path: &str) -> Result<u64> {
    check(syscall(
        nr::UNIX,
        [4, path.as_ptr() as u64, path.len() as u64, 0, 0, 0],
    ))
}

/// Receive bytes into `buf` and the descriptors sent with them into
/// `fds`: (bytes, descriptors). 0 bytes: the peer closed.
pub fn unix_recv(fd: u64, buf: &mut [u8], fds: &mut [u64]) -> Result<(usize, usize)> {
    let r = check(syscall(
        nr::UNIX,
        [
            2,
            fd,
            buf.as_mut_ptr() as u64,
            buf.len() as u64,
            fds.as_mut_ptr() as u64,
            fds.len() as u64,
        ],
    ))?;
    Ok(((r & 0xffff_ffff) as usize, (r >> 32) as usize))
}

/// Send `data` with the descriptors `fds` attached.
pub fn unix_send(fd: u64, data: &[u8], fds: &[u64]) -> Result<usize> {
    check(syscall(
        nr::UNIX,
        [
            3,
            fd,
            data.as_ptr() as u64,
            data.len() as u64,
            fds.as_ptr() as u64,
            fds.len() as u64,
        ],
    ))
    .map(|n| n as usize)
}

/// Unmap memory mapped by `mmap_fd` (the whole mapping).
pub fn munmap(m: &mut [u8]) -> Result<()> {
    check(syscall(
        nr::MUNMAP,
        [m.as_mut_ptr() as u64, m.len() as u64, 0, 0, 0, 0],
    ))
    .map(|_| ())
}

/// Open (or create with `size` bytes) the shared-memory region `name`.
pub fn shm_open(name: &str, size: usize) -> Result<u64> {
    check(syscall(
        nr::SHM_OPEN,
        [
            name.as_ptr() as u64,
            name.len() as u64,
            size as u64,
            0,
            0,
            0,
        ],
    ))
}

/// Map descriptor `fd` into memory: shared for a shared-memory region, a
/// private copy for a file. Returns the mapping as a slice.
pub fn mmap_fd(fd: u64) -> Result<&'static mut [u8]> {
    let mut len = 0u64;
    let addr = check(syscall(
        nr::MMAP_FD,
        [fd, &mut len as *mut u64 as u64, 0, 0, 0, 0],
    ))?;
    // SAFETY: the kernel mapped `len` bytes at `addr` for this process,
    // and nothing ever unmaps them.
    Ok(unsafe { core::slice::from_raw_parts_mut(addr as *mut u8, len as usize) })
}

/// Change the permission bits of `path` (owner `rwx`, others `rwx`, e.g.
/// `0o640`). Only the owner or root may.
pub fn chmod(path: &str, mode: u16) -> Result<()> {
    check(syscall(
        nr::CHMOD,
        [
            path.as_ptr() as u64,
            path.len() as u64,
            mode as u64,
            0,
            0,
            0,
        ],
    ))
    .map(|_| ())
}

/// Give `path` to user `uid` (root only).
pub fn chown(path: &str, uid: u32) -> Result<()> {
    check(syscall(
        nr::CHOWN,
        [path.as_ptr() as u64, path.len() as u64, uid as u64, 0, 0, 0],
    ))
    .map(|_| ())
}

/// Owner uid and mode bits of `path`.
pub fn perm(path: &str) -> Result<(u32, u16)> {
    let mut out = [0u64; 2];
    check(syscall(
        nr::PERM,
        [
            path.as_ptr() as u64,
            path.len() as u64,
            out.as_mut_ptr() as u64,
            0,
            0,
            0,
        ],
    ))?;
    Ok((out[0] as u32, out[1] as u16))
}

/// `rwx---` text for mode bits: owner, then others (there are no groups).
pub fn mode_text(mode: u16) -> alloc::string::String {
    let mut t = alloc::string::String::new();
    for shift in [6, 0] {
        let b = (mode >> shift) & 7;
        t.push(if b & 4 != 0 { 'r' } else { '-' });
        t.push(if b & 2 != 0 { 'w' } else { '-' });
        t.push(if b & 1 != 0 { 'x' } else { '-' });
    }
    t
}

/// Answers to a consent request.
pub mod consent_answer {
    pub const REFUSED: u64 = 0;
    pub const ONCE: u64 = 1;
    /// Allowed for ten minutes for requests with the same scope.
    pub const SESSION: u64 = 2;
}

/// Ask the person at the screen through the desktop's system request
/// sheet (which this program cannot draw or answer itself). Blocks until
/// they answer. `Err(NOENT)` when no desktop is running.
pub fn consent(question: &str) -> Result<bool> {
    consent_ex(question, "", "").map(|v| v != consent_answer::REFUSED)
}

/// Like [`consent`], with `detail` (shown under the question, for example
/// the new content of a file) and a `scope` (for example
/// `write_file:/disk/agents/assistant`) that the person may allow for the session.
/// Returns a [`consent_answer`] value.
pub fn consent_ex(question: &str, detail: &str, scope: &str) -> Result<u64> {
    let opt = |s: &str| if s.is_empty() { 0 } else { s.as_ptr() as u64 };
    check(syscall(
        nr::CONSENT_ASK,
        [
            question.as_ptr() as u64,
            question.len() as u64,
            opt(detail),
            detail.len() as u64,
            opt(scope),
            scope.len() as u64,
        ],
    ))
}

/// A consent request waiting for an answer (desktop side).
#[derive(Debug, Clone, Default)]
pub struct ConsentRequest {
    pub id: u64,
    pub pid: u64,
    pub uid: u32,
    /// Sandbox capability bits of the asking process.
    pub caps: u64,
    pub program: alloc::string::String,
    pub text: alloc::string::String,
    pub detail: alloc::string::String,
    pub scope: alloc::string::String,
}

/// The oldest pending consent request (display owner only).
pub fn consent_next() -> Result<Option<ConsentRequest>> {
    let mut buf = alloc::vec![0u8; 4096];
    let n = check(syscall(
        nr::CONSENT_NEXT,
        [buf.as_mut_ptr() as u64, buf.len() as u64, 0, 0, 0, 0],
    ))? as usize;
    if n < 64 {
        return Ok(None);
    }
    let u = |i: usize| u64::from_le_bytes(buf[i * 8..i * 8 + 8].try_into().unwrap());
    let mut at = 64;
    let mut take = |len: u64| {
        let end = (at + len as usize).min(n);
        let s = alloc::string::String::from_utf8_lossy(&buf[at..end]).into_owned();
        at = end;
        s
    };
    let (l1, l2, l3, l4) = (u(4), u(5), u(6), u(7));
    let (id, pid, uid, caps) = (u(0), u(1), u(2) as u32, u(3));
    Ok(Some(ConsentRequest {
        id,
        pid,
        uid,
        caps,
        program: take(l1),
        text: take(l2),
        detail: take(l3),
        scope: take(l4),
    }))
}

/// Answer a consent request (display owner only) with a [`consent_answer`].
pub fn consent_reply(id: u64, answer: u64) -> Result<()> {
    check(syscall(nr::CONSENT_REPLY, [id, answer, 0, 0, 0, 0])).map(|_| ())
}

/// Session grants in force: (pid, seconds left, scope). Display owner only.
pub fn consent_grants() -> Result<alloc::vec::Vec<(u64, u64, alloc::string::String)>> {
    let mut buf = alloc::vec![0u8; 4096];
    let n = check(syscall(
        nr::CONSENT_GRANTS,
        [buf.as_mut_ptr() as u64, buf.len() as u64, 0, 0, 0, 0],
    ))? as usize;
    let text = alloc::string::String::from_utf8_lossy(&buf[..n]).into_owned();
    Ok(text
        .lines()
        .filter_map(|l| {
            let mut f = l.splitn(3, ' ');
            Some((
                f.next()?.parse().ok()?,
                f.next()?.parse().ok()?,
                f.next()?.into(),
            ))
        })
        .collect())
}

/// What agents changed that can be undone: lines `UID:NAME STATE PATH`
/// (display owner only, never an agent).
pub fn undo_list() -> Result<alloc::string::String> {
    let mut buf = alloc::vec![0u8; 16384];
    let n = check(syscall(
        nr::UNDO_LIST,
        [buf.as_mut_ptr() as u64, buf.len() as u64, 0, 0, 0, 0],
    ))? as usize;
    Ok(alloc::string::String::from_utf8_lossy(&buf[..n]).into_owned())
}

/// Put back what agent `uid` changed (display owner only); ends its
/// programs first. Returns what was done.
pub fn undo(uid: u32) -> Result<alloc::string::String> {
    let mut buf = alloc::vec![0u8; 8192];
    let n = check(syscall(
        nr::UNDO,
        [
            uid as u64,
            buf.as_mut_ptr() as u64,
            buf.len() as u64,
            0,
            0,
            0,
        ],
    ))? as usize;
    Ok(alloc::string::String::from_utf8_lossy(&buf[..n]).into_owned())
}

/// Keep what agent `uid` changed: forget the earlier states, so it can no
/// longer be undone (display owner only). Returns how many were forgotten.
pub fn undo_keep(uid: u32) -> Result<u64> {
    check(syscall(nr::UNDO_KEEP, [uid as u64, 0, 0, 0, 0, 0]))
}

/// The battery as the firmware reports it, if there is one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Battery {
    pub percent: u8,
    pub charging: bool,
    pub critical: bool,
    /// On mains power (None: the firmware does not say).
    pub ac: Option<bool>,
}

/// Read the battery (refreshed by the kernel every few seconds).
pub fn battery() -> Option<Battery> {
    let v = check(syscall(nr::BATTERY, [0; 6])).ok()?;
    if v & (1 << 63) == 0 {
        return None;
    }
    Some(Battery {
        percent: (v & 0xff) as u8,
        charging: v & (1 << 8) != 0,
        critical: v & (1 << 10) != 0,
        ac: (v & (1 << 16) != 0).then_some(v & (1 << 17) != 0),
    })
}

/// Is the lid closed? None: the computer has no lid, or does not say.
pub fn lid_closed() -> Option<bool> {
    let v = check(syscall(nr::BATTERY, [0; 6])).ok()?;
    (v & (1 << 18) != 0).then_some(v & (1 << 19) != 0)
}

/// Withdraw the session grants of `pid` (display owner only).
pub fn consent_revoke(pid: u64) -> Result<()> {
    check(syscall(nr::CONSENT_REVOKE, [pid, 0, 0, 0, 0, 0])).map(|_| ())
}

/// The newest kernel audit-log lines (display owner or root).
pub fn audit_read(buf: &mut [u8]) -> Result<usize> {
    check(syscall(
        nr::AUDIT_READ,
        [buf.as_mut_ptr() as u64, buf.len() as u64, 0, 0, 0, 0],
    ))
    .map(|n| n as usize)
}

/// A disk the system can install on (`disk_list`).
pub struct Disk {
    pub index: u64,
    pub name: alloc::string::String,
    pub sectors: u64,
    pub read_only: bool,
    /// It holds the volume mounted at /disk.
    pub in_use: bool,
    /// It already has a partition table.
    pub partitioned: bool,
    /// The running system started from it.
    pub boot: bool,
    /// It holds an earlier Sefar OS install: it may be installed over even
    /// while it holds /disk.
    pub earlier: bool,
    /// It belongs to a firmware RAID array (Intel RST): never installed on.
    pub raid: bool,
}

impl Disk {
    /// Can the system be installed on it (size aside)?
    pub fn installable(&self) -> bool {
        !self.boot && !self.raid && !self.read_only && (!self.in_use || self.earlier)
    }
}

/// The disks the system knows.
pub fn disk_list() -> Result<alloc::vec::Vec<Disk>> {
    let mut buf = alloc::vec![0u8; 4096];
    let n = check(syscall(
        nr::DISK_LIST,
        [buf.as_mut_ptr() as u64, buf.len() as u64, 0, 0, 0, 0],
    ))? as usize;
    let text = alloc::string::String::from_utf8_lossy(&buf[..n]).into_owned();
    Ok(text
        .lines()
        .filter_map(|l| {
            let f: alloc::vec::Vec<&str> = l.split('\t').collect();
            let flags = f.get(3).copied().unwrap_or("");
            Some(Disk {
                index: f.first()?.parse().ok()?,
                name: (*f.get(1)?).into(),
                sectors: f.get(2)?.parse().ok()?,
                read_only: flags.contains('r'),
                in_use: flags.contains('m'),
                partitioned: flags.contains('p'),
                boot: flags.contains('b'),
                earlier: flags.contains('o'),
                raid: flags.contains('a'),
            })
        })
        .collect())
}

/// Erase disk `index` (which must have `sectors` sectors) and install the
/// running system on it. `erase` allows a disk that is already partitioned.
/// Root without a sandbox only.
pub fn install(index: u64, sectors: u64, erase: bool) -> Result<()> {
    check(syscall(
        nr::INSTALL,
        [index, sectors, erase as u64, 0, 0, 0],
    ))
    .map(|_| ())
}

/// Put this running system on a disk that has an earlier one, keeping its
/// accounts, settings and files. `Exist`: the one there is newer; `NoSpc`:
/// its boot partition is too small.
pub fn update_disk(index: u64, sectors: u64) -> Result<()> {
    check(syscall(nr::INSTALL, [index, sectors, 2, 0, 0, 0])).map(|_| ())
}

/// Have the kernel read /disk/system.cfg again and apply what changed: the
/// time zone, the name, the address, the firewall. Administrators only.
pub fn config_load() -> Result<()> {
    check(syscall(nr::CONFIG_LOAD, [0; 6])).map(|_| ())
}

/// Let go of the USB drive at `path` (`/media/NAME`), so it can be pulled
/// out. `EBUSY`: a file on it is open. Administrators only.
pub fn eject(path: &str) -> Result<()> {
    let (p, n) = (path.as_ptr() as u64, path.len() as u64);
    check(syscall(nr::EJECT, [p, n, 0, 0, 0, 0])).map(|_| ())
}

/// Update the running system from the open `.update` file `fd`
/// (docs/system-update-plan.md); the new one starts at the next restart.
pub fn system_update(fd: u64) -> Result<()> {
    check(syscall(nr::SYSTEM_UPDATE, [fd, 0, 0, 0, 0, 0])).map(|_| ())
}

/// Become agent `name` for good: a user id of its own (so its files are
/// private to it) and a home directory. Refused for an agent (and anything
/// an agent started). Returns (uid, home).
pub fn agent_begin(name: &str) -> Result<(u32, alloc::string::String)> {
    let mut buf = [0u8; 128];
    let uid = check(syscall(
        nr::AGENT_BEGIN,
        [
            name.as_ptr() as u64,
            name.len() as u64,
            buf.as_mut_ptr() as u64,
            buf.len() as u64,
            0,
            0,
        ],
    ))?;
    let end = buf.iter().position(|b| *b == 0).unwrap_or(0);
    Ok((
        uid as u32,
        alloc::string::String::from_utf8_lossy(&buf[..end]).into_owned(),
    ))
}

/// Boot splash (init only, root): report a boot stage (the kernel's are
/// 1 to 8 of 10), or `u64::MAX` to end the splash and show the text log.
pub fn splash(stage: u64) {
    let _ = syscall(nr::SPLASH, [stage, 0, 0, 0, 0, 0]);
}

/// Check this process's file operations as user `uid` (`None`: as itself
/// again), as Linux's `setfsuid`. Root only, not sandboxed (the desktop's
/// Files window acting for the person who logged in). Not inherited.
pub fn fs_as(uid: Option<u32>) -> Result<u64> {
    check(syscall(
        nr::FS_AS,
        [uid.map_or(u64::MAX, u64::from), 0, 0, 0, 0, 0],
    ))
}

/// Programs this process starts run as user `uid`, writing only under
/// `roots` (`None`: as itself again). Root only, not sandboxed (the desktop
/// starting programs for the person logged in). Not inherited.
pub fn spawn_as(who: Option<(u32, &[&str])>) -> Result<u64> {
    let Some((uid, roots)) = who else {
        return check(syscall(nr::SPAWN_AS, [u64::MAX, 0, 0, 0, 0, 0]));
    };
    let mut packed = Vec::new();
    for r in roots {
        packed.extend_from_slice(r.as_bytes());
        packed.push(0);
    }
    check(syscall(
        nr::SPAWN_AS,
        [
            u64::from(uid),
            packed.as_ptr() as u64,
            packed.len() as u64,
            0,
            0,
            0,
        ],
    ))
}

/// MKGI (display drivers): claim the display device at `bdf`
/// (bus << 8 | dev << 3 | func). Returns `vendor << 16 | device`.
/// Start the display driver packaged in `path` (a `.sr` signed with the
/// Sefar OS key, for a card this computer has; the kernel checks both).
/// `arg`: its one argument ("" for none). Returns its pid; it is this
/// process's child. Root, not sandboxed.
pub fn driver_start(path: &str, arg: &str) -> Result<u64> {
    check(syscall(
        nr::DRIVER_START,
        [
            path.as_ptr() as u64,
            path.len() as u64,
            arg.as_ptr() as u64,
            arg.len() as u64,
            0,
            0,
        ],
    ))
}

pub fn gfx_claim(bdf: u16) -> Result<u32> {
    check(syscall(nr::GFX_CLAIM, [u64::from(bdf), 0, 0, 0, 0, 0])).map(|v| v as u32)
}

/// MKGI: map BAR `n` of the claimed device (write-combining when `wc`,
/// else uncached). Returns its address and size.
pub fn gfx_map_bar(n: u8, wc: bool) -> Result<(u64, u64)> {
    let mut size = 0u64;
    let addr = check(syscall(
        nr::GFX_MAP_BAR,
        [
            u64::from(n),
            u64::from(wc),
            &mut size as *mut u64 as u64,
            0,
            0,
            0,
        ],
    ))?;
    Ok((addr, size))
}

/// MKGI: the picture is now `w` x `h`, `pitch` bytes a line, at `offset`
/// in BAR `n`. Returns the picture's generation.
pub fn gfx_set_scanout(n: u8, offset: u64, w: u32, h: u32, pitch: u64) -> Result<u64> {
    check(syscall(
        nr::GFX_SET_SCANOUT,
        [
            u64::from(n),
            offset,
            u64::from(w) << 32 | u64::from(h),
            pitch,
            0,
            0,
        ],
    ))
}

/// The display card (PCI class 03) as (bdf, vendor, device): the one the
/// firmware's picture is on, or the first.
pub fn first_display() -> Option<(u16, u16, u16)> {
    let list = pci_list();
    let cards = || {
        list.lines()
            .filter(|l| l.split_whitespace().nth(2) == Some("03"))
    };
    let line = cards()
        .find(|l| l.ends_with(" screen"))
        .or(cards().next())?;
    let mut f = line.split_whitespace();
    let (bd, func) = f.next()?.split_once('.')?;
    let (bus, dev) = bd.split_once(':')?;
    let (v, d) = f.next()?.split_once(':')?;
    let hex = |s| u16::from_str_radix(s, 16).ok();
    Some((
        hex(bus)? << 8 | hex(dev)? << 3 | hex(func)?,
        hex(v)?,
        hex(d)?,
    ))
}

/// MKGI: ask the display driver for the mode `w` x `h` (the display owner,
/// or root). Waits for its answer.
pub fn gfx_set_mode(w: u32, h: u32) -> Result<u64> {
    check(syscall(
        nr::GFX_REQUEST,
        [1, u64::from(w), u64::from(h), 0, 0, 0],
    ))
}

/// Ask the display driver to set the screen's backlight to `pct` percent
/// (1 to 100). Refused when the driver has no backlight to set.
pub fn gfx_set_brightness(pct: u32) -> Result<u64> {
    check(syscall(nr::GFX_REQUEST, [2, u64::from(pct), 0, 0, 0, 0]))
}

/// Move the fixed hardware pointer if available. Display owner only.
pub fn gfx_cursor(x: u32, y: u32) -> Result<u64> {
    check(syscall(
        nr::GFX_REQUEST,
        [3, u64::from(x), u64::from(y), 0, 0, 0],
    ))
}

/// MKGI (the driver): the modes it offers, for Settings > Display.
pub fn gfx_modes(modes: &[(u32, u32)]) -> Result<u64> {
    let words: Vec<u64> = modes
        .iter()
        .map(|&(w, h)| u64::from(w) << 32 | u64::from(h))
        .collect();
    check(syscall(
        nr::GFX_MODES,
        [words.as_ptr() as u64, words.len() as u64, 0, 0, 0, 0],
    ))
}

/// The display: the modes the driver offers, the picture now and the mode
/// the computer started in (from /proc/sefar-display). Empty modes: no
/// driver, the resolution cannot change.
#[derive(Default, Clone, Debug, PartialEq)]
pub struct DisplayInfo {
    pub driver: bool,
    pub modes: Vec<(u32, u32)>,
    pub picture: Option<(u32, u32)>,
    pub firmware: Option<(u32, u32)>,
    /// The display card (`vendor`, `device`), with or without a driver.
    pub card: Option<(u16, u16)>,
    /// The fingerprint of the key drivers must be signed with.
    pub system_key: String,
    /// The brightness last set through the driver (percent), if any.
    pub brightness: Option<u32>,
}

pub fn display_info() -> DisplayInfo {
    fn size(t: &str) -> Option<(u32, u32)> {
        let (w, h) = t.split_once('x')?;
        Some((w.trim().parse().ok()?, h.trim().parse().ok()?))
    }
    let text = crate::users::read_file("/proc/sefar-display").unwrap_or_default();
    let mut d = DisplayInfo::default();
    for l in text.lines() {
        if l.starts_with("driver pid") {
            d.driver = true;
        } else if let Some(m) = l.strip_prefix("modes ") {
            d.modes = m.split_whitespace().filter_map(size).collect();
        } else if let Some(p) = l.strip_prefix("picture ") {
            d.picture = p.split_whitespace().next().and_then(size);
        } else if let Some(f) = l.strip_prefix("firmware ") {
            d.firmware = size(f);
        } else if let Some(b) = l.strip_prefix("brightness ") {
            d.brightness = b.trim().parse().ok();
        } else if let Some(k) = l.strip_prefix("system key ") {
            d.system_key = String::from(k.trim());
        }
    }
    d.card = first_display().map(|(_, v, dev)| (v, dev));
    if !d.driver {
        d.modes.clear();
    }
    d
}

/// MKGI (the driver): answer request `prev` with `result` (0 = done), then
/// wait for the next one: `[id, op, w, h]`.
pub fn gfx_next(prev: u64, result: u64) -> Result<[u64; 4]> {
    let mut out = [0u64; 4];
    check(syscall(
        nr::GFX_NEXT,
        [prev, result, out.as_mut_ptr() as u64, 0, 0, 0],
    ))?;
    Ok(out)
}

/// The sound service only: queue 48 kHz 16-bit stereo for the sound card.
/// Waits while 40 ms are already queued; returns the bytes taken.
pub fn audio_write(data: &[u8]) -> Result<usize> {
    check(syscall(
        nr::AUDIO_WRITE,
        [data.as_ptr() as u64, data.len() as u64, 0, 0, 0, 0],
    ))
    .map(|n| n as usize)
}

/// Ask the person for the microphone; `why` is shown as this program's own
/// words. Waits for the answer. True: allowed until this program ends.
pub fn mic_ask(why: &str) -> Result<bool> {
    check(syscall(
        nr::MIC,
        [0, why.as_ptr() as u64, why.len() as u64, 0, 0, 0],
    ))
    .map(|n| n == 1)
}

/// Does the sound card have a microphone or an input?
pub fn mic_exists() -> bool {
    check(syscall(nr::MIC, [1, 0, 0, 0, 0, 0])) == Ok(1)
}

/// The sound service only: record for the program `pid`, which the person
/// has allowed.
pub fn mic_start(pid: u64) -> Result<()> {
    check(syscall(nr::MIC, [2, pid, 0, 0, 0, 0])).map(|_| ())
}

/// The sound service only: what was heard since the last call, 48 kHz
/// 16-bit stereo. Does not wait; 0: nothing new.
pub fn mic_read(buf: &mut [u8]) -> Result<usize> {
    check(syscall(
        nr::MIC,
        [3, buf.as_mut_ptr() as u64, buf.len() as u64, 0, 0, 0],
    ))
    .map(|n| n as usize)
}

/// The sound service only: stop recording.
pub fn mic_stop() {
    let _ = syscall(nr::MIC, [4, 0, 0, 0, 0, 0]);
}

/// The pid of the process that made the connection `fd`.
pub fn unix_peer(fd: u64) -> Result<u64> {
    check(syscall(nr::UNIX, [5, fd, 0, 0, 0, 0]))
}

/// Mirror audio to an active HDMI sink (administrator only).
pub fn audio_hdmi(enable: bool) -> Result<usize> {
    check(syscall(nr::AUDIO_HDMI, [enable as u64, 0, 0, 0, 0, 0])).map(|n| n as usize)
}

/// Explicit basic stereo on a firmware HDMI link without readable ELD.
pub fn audio_hdmi_basic() -> Result<usize> {
    check(syscall(nr::AUDIO_HDMI, [2, 0, 0, 0, 0, 0])).map(|n| n as usize)
}

/// Desktop sound output: 3 auto, 4 local, 5 HDMI, 6 poll.
/// Low three bits are the preference, bit 3 active HDMI, bit 4 supported codec.
pub fn audio_output(mode: u64) -> Result<u64> {
    check(syscall(nr::AUDIO_HDMI, [mode, 0, 0, 0, 0, 0]))
}
