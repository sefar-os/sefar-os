// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Networking helpers: IPv4 text form, DNS lookups, a TCP stream type.

use crate::sys::{self, Errno, Result};
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

pub struct Ipv4(pub u32);

impl fmt::Display for Ipv4 {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let b = self.0.to_be_bytes();
        write!(f, "{}.{}.{}.{}", b[0], b[1], b[2], b[3])
    }
}

/// Parse dotted-quad text.
pub fn parse_ip(s: &str) -> Option<u32> {
    let mut v = 0u32;
    let mut n = 0;
    for part in s.split('.') {
        v = v << 8 | part.parse::<u8>().ok()? as u32;
        n += 1;
    }
    (n == 4).then_some(v)
}

/// Resolve a host name (or dotted quad) using the system DNS server.
pub fn resolve(name: &str) -> Result<u32> {
    if let Some(ip) = parse_ip(name) {
        return Ok(ip);
    }
    if name == "localhost" {
        return Ok(0x7f00_0001);
    }
    dns_query(name, sys::netinfo().dns as u32, 53)
}

/// Ask `server:port` for the A record of `name`.
pub fn dns_query(name: &str, server: u32, port: u16) -> Result<u32> {
    if name.is_empty() || name.len() > 253 {
        return Err(Errno(22));
    }
    // Random query id (guessable ids allow DNS spoofing).
    let mut rnd = [0u8; 2];
    sys::getrandom(&mut rnd);
    let id = u16::from_le_bytes(rnd);
    let mut q = Vec::with_capacity(32 + name.len());
    q.extend_from_slice(&id.to_be_bytes());
    q.extend_from_slice(&[0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0]); // RD, 1 question
    for label in name.trim_end_matches('.').split('.') {
        if label.is_empty() || label.len() > 63 {
            return Err(Errno(22));
        }
        q.push(label.len() as u8);
        q.extend_from_slice(label.as_bytes());
    }
    q.extend_from_slice(&[0, 0, 1, 0, 1]); // root, type A, class IN
    let fd = sys::socket(sys::SOCK_UDP)?;
    let r = (|| {
        sys::bind(fd, 0)?;
        sys::send_to(fd, &q, server, port)?;
        let mut buf = [0u8; 512];
        let (n, _, _) = sys::recv_from(fd, &mut buf)?;
        parse_answer(&buf[..n], id)
    })();
    let _ = sys::close(fd);
    r
}

fn parse_answer(b: &[u8], id: u16) -> Result<u32> {
    let bad = Errno(5);
    if b.len() < 12 || u16::from_be_bytes([b[0], b[1]]) != id {
        return Err(bad);
    }
    if b[3] & 0x0F == 3 {
        return Err(Errno(2)); // NXDOMAIN
    }
    let qd = u16::from_be_bytes([b[4], b[5]]);
    let an = u16::from_be_bytes([b[6], b[7]]);
    let mut i = 12;
    let skip_name = |mut i: usize| -> Option<usize> {
        loop {
            let l = *b.get(i)? as usize;
            if l == 0 {
                return Some(i + 1);
            }
            if l & 0xC0 == 0xC0 {
                return Some(i + 2);
            }
            i += 1 + l;
        }
    };
    for _ in 0..qd {
        i = skip_name(i).ok_or(bad)? + 4;
    }
    for _ in 0..an {
        i = skip_name(i).ok_or(bad)?;
        let h = b.get(i..i + 10).ok_or(bad)?;
        let (ty, len) = (
            u16::from_be_bytes([h[0], h[1]]),
            u16::from_be_bytes([h[8], h[9]]) as usize,
        );
        i += 10;
        if ty == 1 && len == 4 {
            let d = b.get(i..i + 4).ok_or(bad)?;
            return Ok(u32::from_be_bytes([d[0], d[1], d[2], d[3]]));
        }
        i += len;
    }
    Err(Errno(2))
}

/// A connected TCP socket.
pub struct TcpStream(pub u64);

impl TcpStream {
    pub fn connect(ip: u32, port: u16) -> Result<Self> {
        let fd = sys::socket(sys::SOCK_TCP)?;
        match sys::connect(fd, ip, port) {
            Ok(()) => Ok(TcpStream(fd)),
            Err(e) => {
                let _ = sys::close(fd);
                Err(e)
            }
        }
    }

    pub fn write_all(&self, mut d: &[u8]) -> Result<()> {
        while !d.is_empty() {
            let n = sys::write(self.0, d)?;
            d = &d[n..];
        }
        Ok(())
    }

    /// Read until the peer closes the connection.
    pub fn read_to_end(&self, out: &mut Vec<u8>) -> Result<()> {
        let mut buf = [0u8; 2048];
        loop {
            let n = sys::read(self.0, &mut buf)?;
            if n == 0 {
                return Ok(());
            }
            out.extend_from_slice(&buf[..n]);
        }
    }
}

impl Drop for TcpStream {
    fn drop(&mut self) {
        let _ = sys::close(self.0);
    }
}

/// Split "host[:port]" with a default port.
pub fn host_port(s: &str, default: u16) -> Option<(String, u16)> {
    match s.rsplit_once(':') {
        Some((h, p)) => Some((h.into(), p.parse().ok()?)),
        None => Some((s.into(), default)),
    }
}
