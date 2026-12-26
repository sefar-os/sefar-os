// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Programs that see only what they are given: started with no right to
//! write, reach the network or start others, and reading no file of the
//! person's. What they work on comes to them already open.

use crate::sys::{check, syscall};
use crate::{Result, nr};
use alloc::vec::Vec;

/// Native numbers of the file calls this needs (docs/abi/sefar-c-v1.md).
const RENAME_OVER: u64 = 280;
const READLINK: u64 = 282;
const FSYNC: u64 = 289;
const FTRUNCATE: u64 = 292;
const SOCKETPAIR: u64 = 345;
const MEMFD_CREATE: u64 = 352;

/// Start `path` isolated. `fds`: the only descriptors it has, as (this
/// program's, its own) pairs. Returns its process id.
pub fn spawn_isolated(path: &str, args: &[&str], fds: &[(u64, u64)]) -> Result<u64> {
    spawn(path, args, fds, 0)
}

/// The same, and it may ask the graphics card for drawings (`gpu::app`).
pub fn spawn_for_card(path: &str, args: &[&str], fds: &[(u64, u64)]) -> Result<u64> {
    spawn(path, args, fds, 1 << 62)
}

fn spawn(path: &str, args: &[&str], fds: &[(u64, u64)], rights: u64) -> Result<u64> {
    let mut packed = Vec::new();
    for a in args {
        packed.extend_from_slice(a.as_bytes());
        packed.push(0);
    }
    let pairs: Vec<[u32; 2]> = fds.iter().map(|&(a, b)| [a as u32, b as u32]).collect();
    check(syscall(
        nr::SPAWN_WORKER,
        [
            path.as_ptr() as u64,
            path.len() as u64,
            packed.as_ptr() as u64,
            packed.len() as u64,
            pairs.as_ptr() as u64,
            pairs.len() as u64 | rights,
        ],
    ))
}

/// Memory of `size` bytes that can be given to another program: a
/// descriptor, for `mmap_fd`. Unlike `shm_open` it has no name, and an
/// isolated program may make it.
pub fn memfd(size: usize) -> Result<u64> {
    let fd = check(syscall(
        MEMFD_CREATE,
        [c"sefar".as_ptr() as u64, 0, 0, 0, 0, 0],
    ))?;
    match check(syscall(FTRUNCATE, [fd, size as u64, 0, 0, 0, 0])) {
        Ok(_) => Ok(fd),
        Err(e) => {
            let _ = crate::close(fd);
            Err(e)
        }
    }
}

/// Give a file another name, taking the place of the file that has it.
pub fn rename_over(old: &str, new: &str) -> Result<()> {
    let c = |s: &str| {
        let mut v = Vec::from(s.as_bytes());
        v.push(0);
        v
    };
    let (old, new) = (c(old), c(new));
    check(syscall(
        RENAME_OVER,
        [old.as_ptr() as u64, new.as_ptr() as u64, 0, 0, 0, 0],
    ))
    .map(|_| ())
}

/// Is the last part of `path` a symbolic link?
pub fn is_link(path: &str) -> bool {
    let mut p = Vec::from(path.as_bytes());
    p.push(0);
    let mut to = [0u8; 8];
    check(syscall(
        READLINK,
        [p.as_ptr() as u64, to.as_mut_ptr() as u64, 8, 0, 0, 0],
    ))
    .is_ok()
}

/// Wait until what was written to `fd` is on the disk.
pub fn fsync(fd: u64) -> Result<()> {
    check(syscall(FSYNC, [fd, 0, 0, 0, 0, 0])).map(|_| ())
}

/// Two connected sockets, as `unix_connect` and `unix_accept` give them:
/// what is sent on one comes out of the other. Reading never waits.
pub fn socketpair() -> Result<(u64, u64)> {
    const AF_UNIX: u64 = 1;
    const STREAM_NONBLOCK: u64 = 1 | 0x800;
    let mut fds = [0u32; 2];
    check(syscall(
        SOCKETPAIR,
        [AF_UNIX, STREAM_NONBLOCK, 0, fds.as_mut_ptr() as u64, 0, 0],
    ))?;
    Ok((fds[0].into(), fds[1].into()))
}
