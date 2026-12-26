// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! The Wayland wire protocol, client side: requests out, events in.
//!
//! A message is the object's id (u32), then its size << 16 | opcode
//! (u32), then the arguments, each a multiple of 4 bytes, little-endian.
//! A string is its length with the final NUL, the bytes, the NUL and
//! padding. Descriptors travel beside the bytes, not inside them.

use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::vec::Vec;
use libsefar as os;

/// One argument of a request.
pub enum Arg<'a> {
    U(u32),
    I(i32),
    S(&'a str),
}

/// The connection to the desktop's Wayland server.
pub struct Conn {
    fd: u64,
    out: Vec<u8>,
    /// Descriptors to send with the next bytes (a picture's memory).
    out_fds: Vec<u64>,
    inbuf: Vec<u8>,
    /// Descriptors that came, for the events that carry one, in order.
    in_fds: VecDeque<u64>,
    next_id: u32,
    /// The server closed the connection.
    pub closed: bool,
}

impl Conn {
    pub fn connect(path: &str) -> os::Result<Conn> {
        Ok(Conn::on(os::unix_connect(path)?))
    }

    /// A connection that is open already (given by the desktop).
    pub fn on(fd: u64) -> Conn {
        Conn {
            fd,
            out: Vec::new(),
            out_fds: Vec::new(),
            inbuf: Vec::new(),
            in_fds: VecDeque::new(),
            // 1 is wl_display; ids are never reused, so a late event for
            // a destroyed object can never be taken for a new one's.
            next_id: 2,
            closed: false,
        }
    }

    /// The descriptor of the event being handled, which carries one.
    pub fn take_fd(&mut self) -> Option<u64> {
        self.in_fds.pop_front()
    }

    pub fn fd(&self) -> u64 {
        self.fd
    }

    pub fn new_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// Queue request `op` to object `id`.
    pub fn request(&mut self, id: u32, op: u16, args: &[Arg]) {
        let start = self.out.len();
        self.out.extend_from_slice(&id.to_le_bytes());
        self.out.extend_from_slice(&[0; 4]);
        for a in args {
            match a {
                Arg::U(v) => self.out.extend_from_slice(&v.to_le_bytes()),
                Arg::I(v) => self.out.extend_from_slice(&v.to_le_bytes()),
                Arg::S(s) => {
                    self.out
                        .extend_from_slice(&(s.len() as u32 + 1).to_le_bytes());
                    self.out.extend_from_slice(s.as_bytes());
                    self.out.push(0);
                    while self.out.len() % 4 != 0 {
                        self.out.push(0);
                    }
                }
            }
        }
        let size = (self.out.len() - start) as u32;
        let w = size << 16 | op as u32;
        self.out[start + 4..start + 8].copy_from_slice(&w.to_le_bytes());
    }

    /// Send `fd` with the queued requests (for the one that takes a
    /// descriptor); it is closed here once sent.
    pub fn pass_fd(&mut self, fd: u64) {
        self.out_fds.push(fd);
    }

    /// Send everything queued. The socket does not block: when the
    /// server's side is full, wait a little and try again (it reads all
    /// the time, so this is rare and short).
    pub fn flush(&mut self) -> os::Result<()> {
        let mut tries = 0;
        while !self.out.is_empty() {
            match os::unix_send(self.fd, &self.out, &self.out_fds) {
                Ok(n) if n > 0 => {
                    self.out.drain(..n);
                    for fd in self.out_fds.drain(..) {
                        let _ = os::close(fd);
                    }
                    tries = 0;
                    continue;
                }
                Ok(_) => {}
                Err(e) if e.0 == os::EAGAIN => {}
                Err(e) => {
                    self.closed = true;
                    return Err(e);
                }
            }
            tries += 1;
            if tries > 2000 {
                self.closed = true;
                return Err(os::Errno(os::EAGAIN));
            }
            os::sleep_ms(1);
        }
        Ok(())
    }

    /// Read what the server sent, without waiting. The descriptors that
    /// come with it are taken by their events (`take_fd`).
    pub fn read(&mut self) -> os::Result<()> {
        let mut buf = [0u8; 4096];
        let mut fds = [0u64; 8];
        loop {
            match os::unix_recv(self.fd, &mut buf, &mut fds) {
                Ok((0, _)) => {
                    self.closed = true;
                    return Ok(());
                }
                Ok((n, k)) => {
                    self.in_fds.extend(&fds[..k]);
                    self.inbuf.extend_from_slice(&buf[..n]);
                }
                Err(e) if e.0 == os::EAGAIN => return Ok(()),
                Err(e) => {
                    self.closed = true;
                    return Err(e);
                }
            }
        }
    }

    /// The next whole event, if one has arrived.
    pub fn event(&mut self) -> Option<Msg> {
        if self.inbuf.len() < 8 {
            return None;
        }
        let id = u32::from_le_bytes(self.inbuf[0..4].try_into().unwrap());
        let w = u32::from_le_bytes(self.inbuf[4..8].try_into().unwrap());
        let (size, op) = ((w >> 16) as usize, (w & 0xffff) as u16);
        if size < 8 || size % 4 != 0 {
            // Not the protocol: nothing after it can be trusted.
            self.closed = true;
            self.inbuf.clear();
            return None;
        }
        if self.inbuf.len() < size {
            return None;
        }
        let body = self.inbuf[8..size].to_vec();
        self.inbuf.drain(..size);
        Some(Msg {
            id,
            op,
            body,
            at: 0,
        })
    }

    /// Is a whole event waiting to be taken?
    pub fn has_event(&self) -> bool {
        self.inbuf.len() >= 8
            && self.inbuf.len()
                >= (u32::from_le_bytes(self.inbuf[4..8].try_into().unwrap()) >> 16) as usize
    }
}

/// An event: its object, opcode and arguments, read in order. A missing
/// argument reads as 0 or empty.
pub struct Msg {
    pub id: u32,
    pub op: u16,
    body: Vec<u8>,
    at: usize,
}

impl Msg {
    pub fn u(&mut self) -> u32 {
        let Some(b) = self.body.get(self.at..self.at + 4) else {
            return 0;
        };
        self.at += 4;
        u32::from_le_bytes(b.try_into().unwrap())
    }

    pub fn i(&mut self) -> i32 {
        self.u() as i32
    }

    pub fn s(&mut self) -> String {
        let n = self.u() as usize;
        let padded = n.div_ceil(4) * 4;
        if n == 0 || self.at + padded > self.body.len() {
            return String::new();
        }
        let raw = &self.body[self.at..self.at + n - 1];
        self.at += padded;
        String::from_utf8_lossy(raw).into_owned()
    }
}
