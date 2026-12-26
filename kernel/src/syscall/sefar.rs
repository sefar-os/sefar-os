// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Sefar C ABI v1 extensions. The core numbers must agree with libsefar.
use super::posix::Op;
use crate::arch::syscall::SyscallFrame;
use crate::process::{self, Process};

macro_rules! sefar_abi {
    (core { $($core:ident = $id:literal,)* } posix { $($name:ident = $num:literal,)* }) => {
        $(const _: () = assert!(super::nr::$core == $id);)*
        pub(super) fn name(number: u64) -> &'static str {
            match number {
                $($num => stringify!($name),)*
                _ => "?",
            }
        }
        pub(super) fn decode(number: u64) -> Option<Op> {
            match number {
                $($num => Some(Op::$name),)*
                _ => None,
            }
        }
    };
}
include!("../../../ports/relibc/overlay/sefar-sc/src/abi.rs");

/// Native clone is for pthreads only. Sending signals to another process
/// still requires Sefar's KILL permission checks.
pub(super) fn permitted(p: &Process, op: Op, f: &SyscallFrame) -> bool {
    use super::linux_proc::{CLONE_THREAD, CLONE_VM};
    match op {
        Op::CLONE => f.rdi & (CLONE_VM | CLONE_THREAD) == CLONE_VM | CLONE_THREAD,
        Op::KILL | Op::TGKILL => f.rdi == p.pid,
        Op::TKILL => process::has_thread(p, f.rdi),
        _ => true,
    }
}
