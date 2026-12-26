// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Sockets as file descriptors (TCP streams/listeners, UDP).
//!
//! A socket may be non-blocking (Linux `O_NONBLOCK`): then reads, accepts
//! and sends that would wait return `EAGAIN`, and `connect` returns
//! `EINPROGRESS` while the handshake goes on (its result is `so_error`).

use super::tcp::{ConnId, State};
use super::wait_event;
use super::{resolve, with};
use crate::errno::{Errno, KResult};
use crate::fs::file::{FileObj, FileRef};
use crate::sync::SpinLock;
use alloc::sync::Arc;
use core::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, Ordering};

pub const KIND_TCP: u64 = 1;
pub const KIND_UDP: u64 = 2;
const CONNECT_TIMEOUT_TICKS: u64 = 6000; // 60 s, like Linux gives SYNs ~2 min

#[derive(Clone, Copy)]
enum St {
    TcpNew,
    TcpConn(ConnId),
    TcpListen(u16),
    Udp(Option<u16>),
}

pub struct Socket {
    st: SpinLock<St>,
    nonblock: AtomicBool,
    /// TCP: port given to `bind` before `listen` (0 = none).
    bound: AtomicU16,
    /// Address given to `bind` when it was a loopback one (0 = any).
    bound_ip: AtomicU32,
    /// UDP: the default destination set by `connect` (glibc's resolver
    /// connects its DNS socket, then uses send/recv).
    peer: SpinLock<Option<(u32, u16)>>,
}

impl Socket {
    pub fn receive(&self, buf: &mut [u8], peek: bool) -> KResult<usize> {
        match self.state() {
            St::TcpConn(id) => loop {
                if let Some(n) = with(|s| s.tcp_recv(id, buf, peek))? {
                    return Ok(n);
                }
                if self.is_nonblock() {
                    return Err(Errno::Again);
                }
                crate::process::check_interrupt()?;
                wait_event(1);
            },
            St::Udp(_) if peek => Err(Errno::OpNotSupp),
            St::Udp(Some(_)) => self.recv_from(buf).map(|r| r.0),
            _ => Err(Errno::NotConn),
        }
    }

    pub fn create(kind: u64) -> KResult<FileRef> {
        if !super::available() {
            return Err(Errno::NetUnreach);
        }
        let st = match kind {
            KIND_TCP => St::TcpNew,
            KIND_UDP => St::Udp(None),
            _ => return Err(Errno::Inval),
        };
        Ok(Arc::new(Socket::with_state(st)))
    }

    fn with_state(st: St) -> Socket {
        Socket {
            st: SpinLock::new(st),
            nonblock: AtomicBool::new(false),
            bound: AtomicU16::new(0),
            bound_ip: AtomicU32::new(0),
            peer: SpinLock::new(None),
        }
    }

    pub fn set_nonblock(&self, on: bool) {
        self.nonblock.store(on, Ordering::SeqCst);
    }

    pub fn is_nonblock(&self) -> bool {
        self.nonblock.load(Ordering::SeqCst)
    }

    pub fn is_tcp(&self) -> bool {
        !matches!(self.state(), St::Udp(_))
    }

    /// Linux `bind`: UDP takes the port now; TCP remembers it for
    /// `listen`. Port 0 picks a free one. Returns the port.
    pub fn bind_any(&self, port: u16) -> KResult<u16> {
        match self.state() {
            St::TcpNew => {
                if self.bound.load(Ordering::SeqCst) != 0 {
                    return Err(Errno::Inval);
                }
                let p = if port == 0 {
                    with(|s| Ok(s.ephemeral_port()))?
                } else if with(|s| Ok(s.port_in_use_tcp(port)))? {
                    return Err(Errno::AddrInUse);
                } else {
                    port
                };
                self.bound.store(p, Ordering::SeqCst);
                Ok(p)
            }
            _ => self.bind(port),
        }
    }

    /// Linux `listen` on the port given to `bind` (or a free one).
    pub fn listen_bound(&self) -> KResult<u16> {
        // Listening again (to change the backlog) is allowed, as on Linux.
        if let St::TcpListen(p) = self.state() {
            return Ok(p);
        }
        let mut port = self.bound.load(Ordering::SeqCst);
        if port == 0 {
            port = with(|s| Ok(s.ephemeral_port()))?;
        }
        self.listen(port)?;
        Ok(port)
    }

    /// (local IP, local port).
    /// Remember a loopback address given to `bind`, so `getsockname`
    /// reports it (programs look up its name).
    pub fn set_bound_ip(&self, ip: u32) {
        self.bound_ip.store(ip, Ordering::SeqCst);
    }

    /// (local IP, local port). Sockets bound to, or connected over,
    /// loopback report 127.0.0.1-style addresses, as on Linux.
    pub fn local_addr(&self) -> (u32, u16) {
        let mut ip = super::config().ip;
        let bound = self.bound_ip.load(Ordering::SeqCst);
        if bound != 0 {
            ip = bound;
        } else if let Ok((peer, _)) = self.peer_addr()
            && peer >> 24 == 127
        {
            ip = peer;
        }
        let port = match self.state() {
            St::TcpNew => self.bound.load(Ordering::SeqCst),
            St::TcpConn(id) => with(|s| Ok(s.tcp_local(id))).ok().flatten().unwrap_or(0),
            St::TcpListen(p) => p,
            St::Udp(p) => p.unwrap_or(0),
        };
        (ip, port)
    }

    /// (peer IP, peer port) of a connected TCP socket.
    pub fn peer_addr(&self) -> KResult<(u32, u16)> {
        match self.state() {
            St::TcpConn(id) => with(|s| Ok(s.tcp_peer(id)))?.ok_or(Errno::NotConn),
            St::Udp(_) => self.peer.lock().ok_or(Errno::NotConn),
            _ => Err(Errno::NotConn),
        }
    }

    /// Pending error of a connection (`SO_ERROR`), or 0.
    pub fn so_error(&self) -> i64 {
        match self.state() {
            St::TcpConn(id) => match with(|s| Ok(s.tcp_state(id))) {
                Ok(Some((_, Some(e)))) => e as i64,
                Ok(Some((State::Closed, None))) | Ok(None) => Errno::ConnRefused as i64,
                _ => 0,
            },
            _ => 0,
        }
    }

    fn state(&self) -> St {
        *self.st.lock()
    }

    pub fn connect(&self, ip: u32, port: u16) -> KResult<()> {
        if matches!(self.state(), St::Udp(_)) {
            // A datagram socket: remember the destination (binding a local
            // port if it has none); nothing is sent.
            resolve(ip)?;
            if matches!(self.state(), St::Udp(None)) {
                self.bind(0)?;
            }
            *self.peer.lock() = Some((ip, port));
            return Ok(());
        }
        if !matches!(self.state(), St::TcpNew) {
            return Err(if matches!(self.state(), St::Udp(_)) {
                Errno::Inval
            } else {
                Errno::IsConn
            });
        }
        resolve(ip)?;
        let id = with(|s| s.tcp_connect(ip, port))?;
        *self.st.lock() = St::TcpConn(id);
        if self.is_nonblock() {
            return Err(Errno::InProgress);
        }
        let start = crate::time::ticks();
        loop {
            match with(|s| Ok(s.tcp_state(id)))? {
                Some((State::SynSent, _)) => {}
                Some((_, Some(e))) => return Err(e),
                Some((State::Closed, None)) | None => return Err(Errno::ConnRefused),
                Some(_) => return Ok(()),
            }
            if crate::time::ticks() - start > CONNECT_TIMEOUT_TICKS {
                return Err(Errno::TimedOut);
            }
            crate::process::check_interrupt()?;
            wait_event(1);
        }
    }

    pub fn bind(&self, port: u16) -> KResult<u16> {
        match self.state() {
            St::Udp(None) => {
                let p = with(|s| s.udp_bind(port))?;
                *self.st.lock() = St::Udp(Some(p));
                Ok(p)
            }
            St::Udp(Some(_)) => Err(Errno::Inval),
            _ => Err(Errno::Inval),
        }
    }

    pub fn listen(&self, port: u16) -> KResult<()> {
        if !matches!(self.state(), St::TcpNew) {
            return Err(Errno::Inval);
        }
        with(|s| s.tcp_listen(port))?;
        *self.st.lock() = St::TcpListen(port);
        Ok(())
    }

    /// Wait for an incoming connection: (socket, peer ip, peer port).
    pub fn accept(&self) -> KResult<(FileRef, u32, u16)> {
        let St::TcpListen(port) = self.state() else {
            return Err(Errno::Inval);
        };
        loop {
            if let Some(id) = with(|s| Ok(s.tcp_accept(port)))? {
                let (ip, p) = with(|s| Ok(s.tcp_peer(id)))?.ok_or(Errno::ConnReset)?;
                let sock: FileRef = Arc::new(Socket::with_state(St::TcpConn(id)));
                return Ok((sock, ip, p));
            }
            if self.is_nonblock() {
                return Err(Errno::Again);
            }
            crate::process::check_interrupt()?;
            wait_event(1);
        }
    }

    pub fn send_to(&self, data: &[u8], ip: u32, port: u16) -> KResult<usize> {
        if data.len() > crate::drivers::virtio_net::MTU - 28 {
            return Err(Errno::Inval);
        }
        let sport = match self.state() {
            St::Udp(Some(p)) => p,
            St::Udp(None) => self.bind(0)?,
            _ => return Err(Errno::Inval),
        };
        resolve(ip)?;
        with(|s| s.udp_send(sport, ip, port, data))?;
        Ok(data.len())
    }

    /// Block until a datagram arrives: (length, source ip, source port).
    pub fn recv_from(&self, buf: &mut [u8]) -> KResult<(usize, u32, u16)> {
        let St::Udp(Some(port)) = self.state() else {
            return Err(Errno::Inval);
        };
        loop {
            if let Some((ip, p, data)) = with(|s| Ok(s.udp_recv(port)))? {
                let n = data.len().min(buf.len());
                buf[..n].copy_from_slice(&data[..n]);
                return Ok((n, ip, p));
            }
            if self.is_nonblock() {
                return Err(Errno::Again);
            }
            crate::process::check_interrupt()?;
            wait_event(1);
        }
    }
}

impl FileObj for Socket {
    fn set_nonblock(&self, on: bool) {
        Socket::set_nonblock(self, on);
    }
    fn is_nonblock(&self) -> bool {
        Socket::is_nonblock(self)
    }
    fn read(&self, buf: &mut [u8]) -> KResult<usize> {
        self.receive(buf, false)
    }

    fn write(&self, data: &[u8]) -> KResult<usize> {
        if matches!(self.state(), St::Udp(_)) {
            let (ip, port) = self.peer.lock().ok_or(Errno::DestAddrReq)?;
            return self.send_to(data, ip, port);
        }
        let St::TcpConn(id) = self.state() else {
            return Err(Errno::NotConn);
        };
        let mut done = 0;
        while done < data.len() {
            let n = with(|s| s.tcp_send(id, &data[done..]))?;
            done += n;
            if n == 0 && self.is_nonblock() {
                return if done > 0 {
                    Ok(done)
                } else {
                    Err(Errno::Again)
                };
            }
            if n == 0 {
                crate::process::check_interrupt()?;
                wait_event(1);
            }
        }
        Ok(done)
    }

    fn ready(&self) -> bool {
        match self.state() {
            St::TcpConn(id) => with(|s| Ok(s.tcp_readable(id))).unwrap_or(true),
            St::TcpListen(p) => with(|s| Ok(s.tcp_pending_accept(p))).unwrap_or(true),
            St::Udp(Some(p)) => with(|s| Ok(s.udp_pending(p))).unwrap_or(true),
            _ => true,
        }
    }

    fn writable(&self) -> bool {
        match self.state() {
            St::TcpConn(id) => {
                !matches!(with(|s| Ok(s.tcp_state(id))), Ok(Some((State::SynSent, _))))
            }
            _ => true,
        }
    }

    fn socket(&self) -> Option<&Socket> {
        Some(self)
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        let st = self.state();
        let _ = with(|s| {
            match st {
                St::TcpConn(id) => s.tcp_close(id),
                St::TcpListen(p) => s.tcp_unlisten(p),
                St::Udp(Some(p)) => s.udp_unbind(p),
                _ => {}
            }
            Ok(())
        });
    }
}
