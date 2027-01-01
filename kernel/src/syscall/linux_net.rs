// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Linux socket calls: BSD sockets over the kernel's TCP/IP stack.
//!
//! IPv4 TCP (`SOCK_STREAM`) and UDP (`SOCK_DGRAM`), blocking or not, and
//! `AF_UNIX` stream sockets (`super::unix`). There is one interface, so
//! the address given to `bind` only has to be ours, 127.x or "any". The
//! sandbox's NET capability is required, as for native sockets.

use super::unix;
use super::user::{copy_from_user, copy_to_user};
use crate::errno::{Errno, KResult};
use crate::fs::file::FileRef;
use crate::fs::perm;
use crate::net::socket::{KIND_TCP, KIND_UDP, Socket};
use crate::process::{self, Process};
use alloc::vec::Vec;

const AF_UNIX: u64 = 1;
const AF_INET: u64 = 2;
const SOCK_STREAM: u64 = 1;
const SOCK_DGRAM: u64 = 2;
pub const SOCK_NONBLOCK: u64 = 0x800;
pub const SOCK_CLOEXEC: u64 = 0x80000;
const MSG_PEEK: u64 = 2;
const MSG_DONTWAIT: u64 = 0x40;

fn sock<R>(p: &Process, fd: u64, f: impl FnOnce(&Socket) -> KResult<R>) -> KResult<R> {
    let file = p.fd(fd)?;
    let s = file.socket().ok_or(Errno::NotSock)?;
    f(s)
}

/// Install `f` and apply `SOCK_NONBLOCK` / `SOCK_CLOEXEC` from `flags`.
fn install(p: &Process, f: FileRef, flags: u64) -> KResult<u64> {
    if flags & SOCK_NONBLOCK != 0 {
        match f.socket() {
            Some(s) => s.set_nonblock(true),
            None => f.set_nonblock(true),
        }
    }
    let fd = p.add_fd(f)?;
    if flags & SOCK_CLOEXEC != 0 {
        p.set_cloexec(fd, true);
    }
    Ok(fd)
}

pub fn socket(p: &Process, domain: u64, ty: u64, _proto: u64) -> KResult<u64> {
    if domain == AF_UNIX {
        // Local: no network permission needed; names are paths, checked
        // like files.
        if ty & 0xf != SOCK_STREAM {
            return Err(Errno::ProtoNoSupport);
        }
        return install(p, unix::socket(), ty);
    }
    let (net, uid, agent_permits) = {
        let s = p.sandbox.lock();
        (
            s.require(process::cap::NET).is_ok(),
            s.uid,
            s.read_roots.is_none(),
        )
    };
    if !net && !(agent_permits && crate::consent::any_net_permit(uid)) {
        return Err(Errno::Acces);
    }
    if domain != AF_INET {
        return Err(Errno::AfNoSupport);
    }
    let kind = match ty & 0xf {
        SOCK_STREAM => KIND_TCP,
        SOCK_DGRAM => KIND_UDP,
        _ => return Err(Errno::ProtoNoSupport),
    };
    install(p, Socket::create(kind)?, ty)
}

/// A `sockaddr_in`: (IP, port).
fn read_addr(addr: u64, len: u64) -> KResult<(u32, u16)> {
    if len < 8 {
        return Err(Errno::Inval);
    }
    let b = copy_from_user(addr, 8)?;
    if u16::from_le_bytes([b[0], b[1]]) as u64 != AF_INET {
        return Err(Errno::AfNoSupport);
    }
    let port = u16::from_be_bytes([b[2], b[3]]);
    let ip = u32::from_be_bytes([b[4], b[5], b[6], b[7]]);
    Ok((ip, port))
}

/// Store a `sockaddr_in` and its length, as much as fits.
fn write_addr(addr: u64, len_ptr: u64, ip: u32, port: u16) -> KResult<()> {
    if addr == 0 || len_ptr == 0 {
        return Ok(());
    }
    let cap = u32::from_le_bytes(copy_from_user(len_ptr, 4)?.try_into().unwrap()) as usize;
    let mut b = [0u8; 16];
    b[0..2].copy_from_slice(&(AF_INET as u16).to_le_bytes());
    b[2..4].copy_from_slice(&port.to_be_bytes());
    b[4..8].copy_from_slice(&ip.to_be_bytes());
    copy_to_user(addr, &b[..cap.min(16)])?;
    copy_to_user(len_ptr, &16u32.to_le_bytes())
}

/// The path in a `sockaddr_un`, made absolute and resolved (`follow`:
/// whether a link as its last component is followed).
fn unix_path(p: &Process, addr: u64, len: u64, follow: bool) -> KResult<alloc::string::String> {
    if !(3..=110).contains(&len) {
        return Err(Errno::Inval);
    }
    let b = copy_from_user(addr, len as usize)?;
    if u16::from_le_bytes([b[0], b[1]]) as u64 != AF_UNIX {
        return Err(Errno::AfNoSupport);
    }
    let raw = &b[2..];
    if raw[0] == 0 {
        return Err(Errno::Inval); // an abstract name: refused (see unix.rs)
    }
    let end = raw.iter().position(|&c| c == 0).unwrap_or(raw.len());
    let s = core::str::from_utf8(&raw[..end]).map_err(|_| Errno::Inval)?;
    let full = if s.starts_with('/') {
        alloc::string::String::from(s)
    } else {
        alloc::format!("{}/{}", p.cwd.lock().as_str(), s)
    };
    crate::fs::resolve(&full, follow)
}

pub fn bind(p: &Process, fd: u64, addr: u64, len: u64) -> KResult<u64> {
    let file = p.fd(fd)?;
    if let Some(u) = unix::of(&file) {
        let path = unix_path(p, addr, len, false)?;
        p.sandbox.lock().check_write(&path)?;
        perm::check_parent(super::fs_uid(p), &path)?;
        u.bind(&path)?;
        perm::created(&path, super::fs_uid(p), false);
        return Ok(0);
    }
    p.sandbox.lock().require(process::cap::NET)?;
    let (ip, port) = read_addr(addr, len)?;
    let ours = crate::net::config().ip;
    if ip != 0 && ip != ours && ip >> 24 != 127 {
        return Err(Errno::AddrNotAvail);
    }
    sock(p, fd, |s| {
        s.bind_any(port)?;
        if ip >> 24 == 127 {
            s.set_bound_ip(ip);
        }
        Ok(0)
    })
}

pub fn listen(p: &Process, fd: u64, backlog: u64) -> KResult<u64> {
    let file = p.fd(fd)?;
    if let Some(u) = unix::of(&file) {
        return u.listen(backlog, unix::Credentials::of(p)).map(|_| 0);
    }
    p.sandbox.lock().require(process::cap::NET)?;
    sock(p, fd, |s| {
        if !s.is_tcp() {
            return Err(Errno::OpNotSupp);
        }
        s.listen_bound().map(|_| 0)
    })
}

pub fn accept(p: &Process, fd: u64, addr: u64, len: u64, flags: u64) -> KResult<u64> {
    let file = p.fd(fd)?;
    if let Some(u) = unix::of(&file) {
        let conn = u.accept()?;
        write_unix_addr(addr, len)?;
        return install(p, conn, flags);
    }
    let (conn, ip, port) = sock(p, fd, |s| s.accept())?;
    write_addr(addr, len, ip, port)?;
    install(p, conn, flags)
}

pub fn connect(p: &Process, fd: u64, addr: u64, len: u64) -> KResult<u64> {
    let file = p.fd(fd)?;
    if let Some(u) = unix::of(&file) {
        let path = unix_path(p, addr, len, true)?;
        p.sandbox.lock().check_write(&path)?;
        perm::check(super::fs_uid(p), &path, perm::W)?;
        return u.connect(&path, unix::Credentials::of(p)).map(|_| 0);
    }
    let (ip, port) = read_addr(addr, len)?;
    crate::consent::check_dest(p, ip, port)?;
    sock(p, fd, |s| s.connect(ip, port).map(|_| 0))
}

pub fn getsockname(p: &Process, fd: u64, addr: u64, len: u64) -> KResult<u64> {
    if let Some(u) = unix::of(&p.fd(fd)?) {
        return match u.name() {
            Some(n) => write_unix_name(addr, len, &n).map(|_| 0),
            None => write_unix_addr(addr, len).map(|_| 0),
        };
    }
    let (ip, port) = sock(p, fd, |s| Ok(s.local_addr()))?;
    write_addr(addr, len, ip, port).map(|_| 0)
}

pub fn getpeername(p: &Process, fd: u64, addr: u64, len: u64) -> KResult<u64> {
    if unix::of(&p.fd(fd)?).is_some() {
        return write_unix_addr(addr, len).map(|_| 0);
    }
    let (ip, port) = sock(p, fd, |s| s.peer_addr())?;
    write_addr(addr, len, ip, port).map(|_| 0)
}

/// Run `f` with the socket non-blocking if `flags` has `MSG_DONTWAIT`.
fn dontwait<R>(s: &Socket, flags: u64, f: impl FnOnce() -> KResult<R>) -> KResult<R> {
    if flags & MSG_DONTWAIT == 0 || s.is_nonblock() {
        return f();
    }
    s.set_nonblock(true);
    let r = f();
    s.set_nonblock(false);
    r
}

pub fn sendto(
    p: &Process,
    fd: u64,
    buf: u64,
    len: u64,
    flags: u64,
    addr: u64,
    alen: u64,
) -> KResult<u64> {
    let data = copy_from_user(buf, (len as usize).min(super::MAX_IO))?;
    let file = p.fd(fd)?;
    if let Some(u) = unix::of(&file) {
        return u
            .send_flags(&data, Vec::new(), flags & MSG_DONTWAIT != 0)
            .map(|n| n as u64);
    }
    let s = file.socket().ok_or(Errno::NotSock)?;
    let r = dontwait(s, flags, || {
        if addr != 0 && !s.is_tcp() {
            let (ip, port) = read_addr(addr, alen)?;
            crate::consent::check_dest(p, ip, port)?;
            s.send_to(&data, ip, port)
        } else {
            file.write(&data)
        }
    });
    r.map(|n| n as u64)
}

pub fn recvfrom(
    p: &Process,
    fd: u64,
    buf: u64,
    len: u64,
    flags: u64,
    addr: u64,
    alen: u64,
) -> KResult<u64> {
    let file = p.fd(fd)?;
    if flags & MSG_PEEK != 0 && !file.socket().is_some_and(|s| s.is_tcp()) {
        return Err(Errno::OpNotSupp);
    }
    let mut tmp = alloc::vec![0u8; (len as usize).min(super::MAX_IO)];
    if let Some(u) = unix::of(&file) {
        let (n, _) = u.recv_flags(&mut tmp, flags & MSG_DONTWAIT != 0)?;
        copy_to_user(buf, &tmp[..n])?;
        if alen != 0 {
            write_unix_addr(addr, alen)?;
        }
        return Ok(n as u64);
    }
    let s = file.socket().ok_or(Errno::NotSock)?;
    let (n, from) = dontwait(s, flags, || {
        if s.is_tcp() {
            let n = s.receive(&mut tmp, flags & MSG_PEEK != 0)?;
            Ok((n, s.peer_addr().ok()))
        } else {
            let (n, ip, port) = s.recv_from(&mut tmp)?;
            Ok((n, Some((ip, port))))
        }
    })?;
    copy_to_user(buf, &tmp[..n])?;
    if let Some((ip, port)) = from {
        write_addr(addr, alen, ip, port)?;
    }
    Ok(n as u64)
}

/// (address, length) of one `struct iovec`.
type IoVec = (u64, u64);

/// The parts of a `struct msghdr` we use: (name, namelen, iovecs).
fn msghdr(msg: u64) -> KResult<(u64, u64, Vec<IoVec>)> {
    let m = copy_from_user(msg, 56)?;
    let w = |o: usize| u64::from_le_bytes(m[o..o + 8].try_into().unwrap());
    let (name, namelen, iov, iovlen) = (w(0), w(8) & 0xffff_ffff, w(16), w(24));
    if iovlen > 1024 {
        return Err(Errno::Inval);
    }
    let raw = copy_from_user(iov, iovlen as usize * 16)?;
    let v = (0..iovlen as usize)
        .map(|i| {
            let a = u64::from_le_bytes(raw[i * 16..i * 16 + 8].try_into().unwrap());
            let l = u64::from_le_bytes(raw[i * 16 + 8..i * 16 + 16].try_into().unwrap());
            (a, l)
        })
        .collect();
    Ok((name, namelen, v))
}

const SOL_SOCKET: u32 = 1;
const SCM_RIGHTS: u32 = 1;
const MSG_CTRUNC: u32 = 8;
const MSG_CMSG_CLOEXEC: u64 = 0x4000_0000;

/// The descriptors in a message's `SCM_RIGHTS` control data (other
/// control messages, such as credentials, are ignored).
fn rights(p: &Process, msg: u64) -> KResult<Vec<FileRef>> {
    let m = copy_from_user(msg + 32, 16)?;
    let control = u64::from_le_bytes(m[0..8].try_into().unwrap());
    let clen = (u64::from_le_bytes(m[8..16].try_into().unwrap()) as usize).min(4096);
    let mut fds = Vec::new();
    if control == 0 || clen < 16 {
        return Ok(fds);
    }
    let c = copy_from_user(control, clen)?;
    let mut off = 0;
    while off + 16 <= clen {
        let len = u64::from_le_bytes(c[off..off + 8].try_into().unwrap()) as usize;
        let level = u32::from_le_bytes(c[off + 8..off + 12].try_into().unwrap());
        let ty = u32::from_le_bytes(c[off + 12..off + 16].try_into().unwrap());
        if len < 16 || len > clen - off {
            return Err(Errno::Inval);
        }
        if level == SOL_SOCKET && ty == SCM_RIGHTS {
            for i in (off + 16..off + len - 3).step_by(4) {
                let fd = i32::from_le_bytes(c[i..i + 4].try_into().unwrap());
                if fd < 0 {
                    return Err(Errno::BadF);
                }
                fds.push(p.fd(fd as u64)?);
                if fds.len() > unix::MAX_FDS {
                    return Err(Errno::Inval);
                }
            }
        }
        off += (len + 7) & !7;
    }
    Ok(fds)
}

/// Give received descriptors to `p` and describe them in the message's
/// control buffer; those that do not fit are closed (`MSG_CTRUNC`).
fn deliver(p: &Process, msg: u64, fds: Vec<FileRef>, flags: u64) -> KResult<u32> {
    let m = copy_from_user(msg + 32, 16)?;
    let control = u64::from_le_bytes(m[0..8].try_into().unwrap());
    let cap = u64::from_le_bytes(m[8..16].try_into().unwrap()) as usize;
    if fds.is_empty() {
        copy_to_user(msg + 40, &0u64.to_le_bytes())?;
        return Ok(0);
    }
    let room = if control == 0 {
        0
    } else {
        cap.saturating_sub(16) / 4
    };
    let total = fds.len();
    let take = total.min(room);
    let mut nums = Vec::new();
    for f in fds.into_iter().take(take) {
        let n = p.add_fd(f)?;
        if flags & MSG_CMSG_CLOEXEC != 0 {
            p.set_cloexec(n, true);
        }
        nums.push(n as u32);
    }
    let trunc = if take < total { MSG_CTRUNC } else { 0 };
    if nums.is_empty() {
        copy_to_user(msg + 40, &0u64.to_le_bytes())?;
        return Ok(MSG_CTRUNC);
    }
    let len = 16 + nums.len() * 4;
    let mut c = alloc::vec![0u8; len];
    c[0..8].copy_from_slice(&(len as u64).to_le_bytes());
    c[8..12].copy_from_slice(&SOL_SOCKET.to_le_bytes());
    c[12..16].copy_from_slice(&SCM_RIGHTS.to_le_bytes());
    for (i, n) in nums.iter().enumerate() {
        c[16 + i * 4..20 + i * 4].copy_from_slice(&n.to_le_bytes());
    }
    copy_to_user(control, &c)?;
    let used = ((len + 7) & !7).min(cap);
    copy_to_user(msg + 40, &(used as u64).to_le_bytes())?;
    Ok(trunc)
}

pub fn sendmsg(p: &Process, fd: u64, msg: u64, flags: u64) -> KResult<u64> {
    let (name, namelen, iov) = msghdr(msg)?;
    let mut data = Vec::new();
    for (a, l) in iov {
        let take = (l as usize).min(super::MAX_IO - data.len());
        if take == 0 && l > 0 {
            break;
        }
        data.extend_from_slice(&copy_from_user(a, take)?);
    }
    let file = p.fd(fd)?;
    if let Some(u) = unix::of(&file) {
        let fds = rights(p, msg)?;
        return u
            .send_flags(&data, fds, flags & MSG_DONTWAIT != 0)
            .map(|n| n as u64);
    }
    let s = file.socket().ok_or(Errno::NotSock)?;
    dontwait(s, flags, || {
        if name != 0 && !s.is_tcp() {
            let (ip, port) = read_addr(name, namelen)?;
            crate::consent::check_dest(p, ip, port)?;
            s.send_to(&data, ip, port)
        } else {
            file.write(&data)
        }
    })
    .map(|n| n as u64)
}

pub fn recvmsg(p: &Process, fd: u64, msg: u64, flags: u64) -> KResult<u64> {
    let (name, _, iov) = msghdr(msg)?;
    let total: usize = iov
        .iter()
        .fold(0usize, |n, v| n.saturating_add(v.1 as usize))
        .min(super::MAX_IO);
    let file = p.fd(fd)?;
    if flags & MSG_PEEK != 0 && !file.socket().is_some_and(|s| s.is_tcp()) {
        return Err(Errno::OpNotSupp);
    }
    let mut tmp = alloc::vec![0u8; total];
    let mut got = Vec::new();
    let (n, from) = if let Some(u) = unix::of(&file) {
        let (n, fds) = u.recv_flags(&mut tmp, flags & MSG_DONTWAIT != 0)?;
        got = fds;
        (n, None)
    } else {
        let s = file.socket().ok_or(Errno::NotSock)?;
        dontwait(s, flags, || {
            if s.is_tcp() {
                Ok((s.receive(&mut tmp, flags & MSG_PEEK != 0)?, None))
            } else {
                let (n, ip, port) = s.recv_from(&mut tmp)?;
                Ok((n, Some((ip, port))))
            }
        })?
    };
    let mut off = 0;
    for (a, l) in iov {
        if off == n {
            break;
        }
        let k = (l as usize).min(n - off);
        copy_to_user(a, &tmp[off..off + k])?;
        off += k;
    }
    if let Some((ip, port)) = from
        && name != 0
    {
        let mut b = [0u8; 16];
        b[0..2].copy_from_slice(&(AF_INET as u16).to_le_bytes());
        b[2..4].copy_from_slice(&port.to_be_bytes());
        b[4..8].copy_from_slice(&ip.to_be_bytes());
        copy_to_user(name, &b)?;
        copy_to_user(msg + 8, &16u32.to_le_bytes())?;
    }
    let mflags = deliver(p, msg, got, flags)?;
    copy_to_user(msg + 48, &mflags.to_le_bytes())?; // msg_flags
    Ok(n as u64)
}

pub fn getsockopt(p: &Process, fd: u64, level: u64, name: u64, val: u64, len: u64) -> KResult<u64> {
    const SOL_SOCKET: u64 = 1;
    let file = p.fd(fd)?;
    if (level, name) == (SOL_SOCKET, 17) {
        // SO_PEERCRED: pid, effective uid, effective gid. Sefar has one group.
        let peer = unix::of(&file).ok_or(Errno::NotSock)?.peer_credentials()?;
        let cap = u32::from_le_bytes(copy_from_user(len, 4)?.try_into().unwrap());
        let mut bytes = [0u8; 12];
        bytes[..4].copy_from_slice(&peer.pid.to_le_bytes());
        bytes[4..8].copy_from_slice(&peer.uid.to_le_bytes());
        let n = cap.min(bytes.len() as u32);
        if n != 0 {
            copy_to_user(val, &bytes[..n as usize])?;
        }
        copy_to_user(len, &n.to_le_bytes())?;
        return Ok(0);
    }
    let v: i64 = if unix::of(&file).is_some() {
        match (level, name) {
            (SOL_SOCKET, 3) => 1,                       // SO_TYPE: stream
            (SOL_SOCKET, 39) => AF_UNIX as i64,         // SO_DOMAIN
            (SOL_SOCKET, 7) | (SOL_SOCKET, 8) => 65536, // buffer sizes
            _ => 0,
        }
    } else {
        sock(p, fd, |s| {
            Ok(match (level, name) {
                (SOL_SOCKET, 4) => s.so_error(), // SO_ERROR
                (SOL_SOCKET, 3) => {
                    if s.is_tcp() {
                        1
                    } else {
                        2
                    }
                } // SO_TYPE
                (SOL_SOCKET, 7) | (SOL_SOCKET, 8) => 65536, // SO_SNDBUF, SO_RCVBUF
                (SOL_SOCKET, 39) => 2,           // SO_DOMAIN
                _ => 0,
            })
        })?
    };
    if val != 0 {
        copy_to_user(val, &(v as i32).to_le_bytes())?;
    }
    if len != 0 {
        copy_to_user(len, &4u32.to_le_bytes())?;
    }
    Ok(0)
}

/// Options are accepted (reuse, keep-alive, no-delay, buffer sizes):
/// the stack has fixed behaviour for each.
pub fn setsockopt(p: &Process, fd: u64) -> KResult<u64> {
    if unix::of(&p.fd(fd)?).is_some() {
        return Ok(0);
    }
    sock(p, fd, |_| Ok(0))
}

/// An `AF_UNIX` address with the name `path`.
fn write_unix_name(addr: u64, len_ptr: u64, path: &str) -> KResult<()> {
    if addr == 0 || len_ptr == 0 {
        return Ok(());
    }
    let cap = u32::from_le_bytes(copy_from_user(len_ptr, 4)?.try_into().unwrap()) as usize;
    let mut b = Vec::with_capacity(path.len() + 3);
    b.extend_from_slice(&(AF_UNIX as u16).to_le_bytes());
    b.extend_from_slice(path.as_bytes());
    b.push(0);
    copy_to_user(addr, &b[..cap.min(b.len())])?;
    copy_to_user(len_ptr, &(b.len() as u32).to_le_bytes())
}

/// An `AF_UNIX` address without a name (socket pairs have none).
fn write_unix_addr(addr: u64, len_ptr: u64) -> KResult<()> {
    if addr != 0 {
        copy_to_user(addr, &(AF_UNIX as u16).to_le_bytes())?;
    }
    if len_ptr != 0 {
        copy_to_user(len_ptr, &2u32.to_le_bytes())?;
    }
    Ok(())
}

pub fn socketpair(p: &Process, domain: u64, ty: u64, out: u64) -> KResult<u64> {
    if domain != AF_UNIX {
        return Err(Errno::OpNotSupp);
    }
    if ty & 0xf != SOCK_STREAM {
        return Err(Errno::ProtoNoSupport);
    }
    let (one, two) = unix::pair(unix::Credentials::of(p));
    let f1 = install(p, one, ty)?;
    let f2 = install(p, two, ty)?;
    let mut b = [0u8; 8];
    b[0..4].copy_from_slice(&(f1 as u32).to_le_bytes());
    b[4..8].copy_from_slice(&(f2 as u32).to_le_bytes());
    copy_to_user(out, &b).map(|_| 0)
}
