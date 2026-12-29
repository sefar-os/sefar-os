// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! A stand-in for `libsefar` on the developer's computer: enough for `gui`
//! and the SDK to build there and draw into memory (scripts/preview-app.py).
//! There is no kernel under it: whatever needs one fails, except pipes.
#![allow(clippy::missing_safety_doc)]

use std::string::String;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Errno(pub i64);
impl std::fmt::Display for Errno {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "errno {}", self.0)
    }
}
pub type Result<T> = std::result::Result<T, Errno>;
pub const EAGAIN: i64 = 11;
const NONE: Errno = Errno(38);

#[derive(Default)]
pub struct FbInfo {
    pub addr: u64,
    pub width: u64,
    pub height: u64,
    pub pitch: u64,
    pub red_shift: u64,
    pub green_shift: u64,
    pub blue_shift: u64,
}
#[derive(Default)]
pub struct SysInfo {
    pub uptime_ms: u64,
}

pub fn fb_acquire() -> Result<FbInfo> {
    Err(NONE)
}
pub fn sysinfo() -> SysInfo {
    SysInfo::default()
}
/// Stands still until a test moves it on.
static CLOCK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub fn uptime_ms() -> u64 {
    CLOCK.load(std::sync::atomic::Ordering::Relaxed)
}
pub fn time_goes_on(ms: u64) {
    CLOCK.fetch_add(ms, std::sync::atomic::Ordering::Relaxed);
}
/// Always the same, for pictures that can be compared.
pub fn local_time() -> (i64, u32, u32, u32, u32, u32) {
    (2026, 12, 27, 14, 32, 0)
}
pub fn getpid() -> u64 {
    1
}
pub fn getrandom(b: &mut [u8]) {
    b.fill(7)
}
pub fn sleep_ms(_: u64) {}
pub fn poll(_: &[u64], _: u64) -> Result<u64> {
    Err(NONE)
}
pub fn close(fd: u64) -> Result<()> {
    if let Some(p) = PIPES.lock().unwrap().get_mut(fd as usize / 2)
        && fd % 2 == 1
    {
        p.1 = true;
    }
    Ok(())
}
/// Pipes, never given back: what is in each, and whether that is all. The
/// ends of number N are 2N (to read) and 2N + 1.
static PIPES: std::sync::Mutex<Vec<(std::collections::VecDeque<u8>, bool)>> =
    std::sync::Mutex::new(Vec::new());
pub fn fd_ready(fd: u64) -> bool {
    let all = PIPES.lock().unwrap();
    all.get(fd as usize / 2)
        .is_none_or(|p| p.1 || !p.0.is_empty())
}
pub fn unix_connect(_: &str) -> Result<u64> {
    Err(NONE)
}
pub fn unix_send(_: u64, _: &[u8], _: &[u64]) -> Result<usize> {
    Err(NONE)
}
pub fn unix_recv(_: u64, _: &mut [u8], _: &mut [u64]) -> Result<(usize, usize)> {
    Err(NONE)
}
pub fn memfd(_: usize) -> Result<u64> {
    Err(NONE)
}
pub fn pipe() -> Result<(u64, u64)> {
    let mut all = PIPES.lock().unwrap();
    all.push(Default::default());
    let n = all.len() as u64 - 1;
    Ok((2 * n, 2 * n + 1))
}
/// Fails where the system would wait.
pub fn read(fd: u64, buf: &mut [u8]) -> Result<usize> {
    let mut all = PIPES.lock().unwrap();
    let p = all.get_mut(fd as usize / 2).ok_or(NONE)?;
    if p.0.is_empty() && !p.1 {
        return Err(Errno(EAGAIN));
    }
    let n = buf.len().min(p.0.len());
    for (to, b) in buf.iter_mut().zip(p.0.drain(..n)) {
        *to = b;
    }
    Ok(n)
}
pub fn write(fd: u64, data: &[u8]) -> Result<usize> {
    let mut all = PIPES.lock().unwrap();
    let p = all.get_mut(fd as usize / 2).ok_or(NONE)?;
    p.0.extend(data);
    Ok(data.len())
}
pub mod thread {
    /// The lock that `gui` keeps its larger letters behind.
    pub struct Mutex<T>(std::sync::Mutex<T>);

    impl<T> Mutex<T> {
        pub const fn new(v: T) -> Self {
            Mutex(std::sync::Mutex::new(v))
        }
        pub fn lock(&self) -> std::sync::MutexGuard<'_, T> {
            self.0.lock().unwrap()
        }
    }

    pub type JoinHandle = std::thread::JoinHandle<()>;
    pub fn spawn(f: impl FnOnce() + Send + 'static) -> super::Result<JoinHandle> {
        Ok(std::thread::spawn(f))
    }
}
pub fn shm_open(_: &str, _: usize) -> Result<u64> {
    Err(NONE)
}
pub fn mmap_fd(_: u64) -> Result<&'static mut [u8]> {
    Err(NONE)
}
pub fn munmap(_: &mut [u8]) -> Result<()> {
    Ok(())
}
/// Zeroed memory for a `Canvas`, never given back.
pub fn mmap_anon(bytes: usize) -> Result<*mut u8> {
    Ok(Box::leak(vec![0u64; bytes.div_ceil(8)].into_boxed_slice()).as_mut_ptr().cast())
}

pub mod users {
    pub fn read_file(_: &str) -> Option<super::String> {
        None
    }
}
pub mod audio {}

/// Swallowed: the picture is the output.
#[macro_export]
macro_rules! println {
    ($($t:tt)*) => {{ let _ = format_args!($($t)*); }};
}
