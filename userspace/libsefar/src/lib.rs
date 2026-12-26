// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! libsefar: the Sefar OS user-space runtime.
//!
//! Provides the `_start` entry point, raw system calls (ABI v0, see
//! docs/abi/syscalls-v0.md), `print!`-style macros, a heap allocator and a
//! panic handler. Programs use [`entry!`] to name their main function.
#![no_std]

extern crate alloc;

pub mod audio;
pub mod crypto;
pub mod gpu;
pub mod heap;
pub mod isolated;
pub mod line;
pub mod net;
pub mod sys;
pub mod thread;
pub mod tree;
pub mod users;

pub use isolated::{fsync, is_link, memfd, rename_over, socketpair, spawn_isolated};
pub use sys::*;

use alloc::vec::Vec;
use core::fmt;

core::arch::global_asm!(
    ".section .text._start",
    ".global _start",
    "_start:",
    "    mov rdi, rsp", // points at argc
    "    and rsp, -16",
    "    call {start}",
    "    ud2",
    start = sym libsefar_start,
);

unsafe extern "Rust" {
    fn __libsefar_main(args: &[&str]) -> i32;
}

/// Parse the SysV initial stack (argc, argv[], NULL) and run `main`.
extern "C" fn libsefar_start(sp: *const u64) -> ! {
    // SAFETY: the kernel builds this stack layout in the ELF loader.
    let args: Vec<&'static str> = unsafe {
        let argc = *sp as usize;
        (0..argc)
            .map(|i| {
                let p = *sp.add(1 + i) as *const core::ffi::c_char;
                core::ffi::CStr::from_ptr(p).to_str().unwrap_or("")
            })
            .collect()
    };
    // SAFETY: provided by the program through `entry!`.
    let code = unsafe { __libsefar_main(&args) };
    exit(code as i64)
}

/// Declare the program's main function: `fn(&[&str]) -> i32`.
#[macro_export]
macro_rules! entry {
    ($main:path) => {
        #[unsafe(no_mangle)]
        fn __libsefar_main(args: &[&str]) -> i32 {
            $main(args)
        }
        // ELF note "Sefar" (type 1, ABI version 1): tells the kernel this
        // is an Sefar OS program. Programs without it run with the Linux
        // system-call interface. Emitted in the program's own crate, so the
        // linker always keeps it.
        core::arch::global_asm!(
            ".pushsection .note.sefar, \"a\", @note",
            ".balign 4",
            ".long 6, 4, 1",
            ".asciz \"Sefar\"",
            ".balign 4",
            ".long 1",
            ".popsection",
        );
    };
}

pub struct Fd(pub u64);

impl fmt::Write for Fd {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let mut b = s.as_bytes();
        while !b.is_empty() {
            match write(self.0, b) {
                Ok(n) if n > 0 => b = &b[n..],
                _ => return Err(fmt::Error),
            }
        }
        Ok(())
    }
}

/// A message put together before it is written, so that lines of several
/// programs do not mix in the system's log.
struct Line {
    out: Fd,
    text: [u8; 512],
    len: usize,
}
impl Line {
    fn flush(&mut self) -> fmt::Result {
        let n = core::mem::take(&mut self.len);
        match core::str::from_utf8(&self.text[..n]) {
            Ok(s) => fmt::Write::write_str(&mut self.out, s),
            Err(_) => Err(fmt::Error),
        }
    }
}
impl fmt::Write for Line {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        if self.len + s.len() > self.text.len() {
            self.flush()?;
        }
        if s.len() > self.text.len() {
            return self.out.write_str(s);
        }
        self.text[self.len..self.len + s.len()].copy_from_slice(s.as_bytes());
        self.len += s.len();
        Ok(())
    }
}

#[doc(hidden)]
pub fn _print(fd: u64, args: fmt::Arguments) {
    if fd == 2 {
        let mut line = Line {
            out: Fd(fd),
            text: [0; 512],
            len: 0,
        };
        let _ = fmt::Write::write_fmt(&mut line, args);
        let _ = line.flush();
        return;
    }
    let _ = fmt::Write::write_fmt(&mut Fd(fd), args);
}
#[macro_export]
macro_rules! print {
    ($($a:tt)*) => ($crate::_print(1, format_args!($($a)*)));
}
#[macro_export]
macro_rules! println {
    () => ($crate::print!("\n"));
    ($($a:tt)*) => ($crate::print!("{}\n", format_args!($($a)*)));
}
#[macro_export]
macro_rules! eprintln {
    ($($a:tt)*) => ($crate::_print(2, format_args!("{}\n", format_args!($($a)*))));
}

/// Set by a program whose failure is to be found in the audit log too.
pub static LAST_WORDS: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    eprintln!("panic: {}", info);
    // Once: saying it may fail as well.
    if LAST_WORDS.swap(false, core::sync::atomic::Ordering::Relaxed) {
        sys::audit(&alloc::format!("failed: {}", info));
    }
    exit(101)
}
