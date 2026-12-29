// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! `AF_UNIX` stream sockets: pairs (`socketpair`), named sockets
//! (`bind` to a path, `listen`, `connect`, `accept`) and passing open
//! descriptors along with the bytes (`SCM_RIGHTS`), which Wayland is built
//! on: a program hands the compositor the shared memory its window is
//! drawn in.
//!
//! A name is a file of kind `Socket` (memory tree or ext2), so the usual
//! rules decide who may create it (write access to the directory) and
//! connect to it (write access to the name), with links resolved first as
//! for every path. Linux's abstract names (outside the file system) are
//! refused: nothing would stop a sandboxed program from reaching them.
//! A received descriptor is the sender's to give, as on Linux.

use crate::errno::{Errno, KResult};
use crate::fs::Node;
use crate::fs::file::{FileObj, FileRef};
use crate::sync::SpinLock;
use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// Most descriptors in one message (Linux's `SCM_MAX_FD`) and in flight
/// in one direction of a connection.
pub const MAX_FDS: usize = 253;
const MAX_IN_FLIGHT: usize = 1024;
/// Most connections waiting to be accepted.
const MAX_BACKLOG: usize = 128;

/// Descriptors sent along one direction, each batch attached to the
/// position in the byte stream where its message began.
#[derive(Default)]
struct FdQueue {
    // Stream bytes and their descriptor positions share ONE lock. A
    // concurrent writer cannot publish handles before its bytes arrive.
    bytes: VecDeque<u8>,
    closed: bool,
    sent: u64,
    read: u64,
    batches: VecDeque<(u64, Vec<FileRef>)>,
    count: usize,
}

/// Credentials are captured before descriptor transfer, never supplied by userspace.
#[derive(Clone, Copy)]
pub struct Credentials {
    pub pid: u32,
    pub uid: u32,
}

impl Credentials {
    pub fn of(p: &crate::process::Process) -> Self {
        Self {
            pid: p.pid as u32,
            uid: super::uid(p),
        }
    }
}

/// One end of a connection: bytes in through `rx`, out through `tx`.
struct End {
    peer: Credentials,
    inq: Arc<SpinLock<FdQueue>>,
    outq: Arc<SpinLock<FdQueue>>,
}

const CAPACITY: usize = 64 * 1024;

impl Drop for End {
    fn drop(&mut self) {
        self.inq.lock().closed = true;
        self.outq.lock().closed = true;
        crate::sched::io_event_quiet();
    }
}

/// A bound name; accepting connections once `listening`.
struct Listen {
    path: String,
    listening: SpinLock<Option<Credentials>>,
    backlog: AtomicUsize,
    queue: SpinLock<VecDeque<FileRef>>,
}

enum State {
    New,
    Named(Arc<Listen>),
    Conn(Arc<End>),
}

pub struct Unix {
    state: SpinLock<State>,
    nonblock: AtomicBool,
}

/// What a bound name is: a node of the memory tree (held weakly, so a
/// removed one never matches), or (device, inode) on a mounted volume.
enum Key {
    Mem(Weak<Node>),
    Id((u64, u64)),
}

/// Names bound now and their sockets (newest last).
static NAMES: SpinLock<Vec<(Key, Weak<Listen>)>> = SpinLock::new(Vec::new());

fn ends(client: Credentials, server: Credentials) -> (End, End) {
    let q1 = Arc::new(SpinLock::new(FdQueue::default()));
    let q2 = Arc::new(SpinLock::new(FdQueue::default()));
    (
        End {
            peer: server,
            inq: q1.clone(),
            outq: q2.clone(),
        },
        End {
            peer: client,
            inq: q2,
            outq: q1,
        },
    )
}

fn wrap(st: State) -> Arc<Unix> {
    Arc::new(Unix {
        state: SpinLock::new(st),
        nonblock: AtomicBool::new(false),
    })
}

/// A new, unconnected socket.
pub fn socket() -> FileRef {
    wrap(State::New)
}

/// A connected pair (`socketpair`).
pub fn pair(owner: Credentials) -> (FileRef, FileRef) {
    let (a, b) = ends(owner, owner);
    (
        wrap(State::Conn(Arc::new(a))),
        wrap(State::Conn(Arc::new(b))),
    )
}

/// The Unix socket behind `f`, if it is one.
pub fn of(f: &FileRef) -> Option<&Unix> {
    f.as_any().and_then(|a| a.downcast_ref::<Unix>())
}

impl Unix {
    pub fn peer_credentials(&self) -> KResult<Credentials> {
        Ok(self.end()?.peer)
    }

    fn end(&self) -> KResult<Arc<End>> {
        match &*self.state.lock() {
            State::Conn(e) => Ok(e.clone()),
            _ => Err(Errno::NotConn),
        }
    }

    /// The name it is bound to.
    pub fn name(&self) -> Option<String> {
        match &*self.state.lock() {
            State::Named(l) => Some(l.path.clone()),
            _ => None,
        }
    }

    /// Bind to the (resolved, checked) `path`, creating its name.
    pub fn bind(&self, path: &str) -> KResult<()> {
        let mut st = self.state.lock();
        if !matches!(*st, State::New) {
            return Err(Errno::Inval);
        }
        let key = match crate::fs::mksock(path).map_err(|e| match e {
            Errno::Exist => Errno::AddrInUse,
            e => e,
        })? {
            Some(node) => Key::Mem(Arc::downgrade(&node)),
            None => Key::Id(crate::fs::file_id(path)?),
        };
        let l = Arc::new(Listen {
            path: String::from(path),
            listening: SpinLock::new(None),
            backlog: AtomicUsize::new(1),
            queue: SpinLock::new(VecDeque::new()),
        });
        let mut names = NAMES.lock();
        names.retain(|(k, l)| {
            l.strong_count() > 0 && !matches!(k, Key::Mem(n) if n.strong_count() == 0)
        });
        names.push((key, Arc::downgrade(&l)));
        *st = State::Named(l);
        Ok(())
    }

    pub fn listen(&self, backlog: u64, owner: Credentials) -> KResult<()> {
        match &*self.state.lock() {
            State::Named(l) => {
                l.backlog
                    .store((backlog as usize).clamp(1, MAX_BACKLOG), Ordering::SeqCst);
                *l.listening.lock() = Some(owner);
                Ok(())
            }
            State::New => Err(Errno::Inval), // Linux would pick a name
            State::Conn(_) => Err(Errno::Inval),
        }
    }

    /// Connect to the socket named by the (resolved, checked) `path`.
    pub fn connect(&self, path: &str, client: Credentials) -> KResult<()> {
        let mut st = self.state.lock();
        match *st {
            State::New => {}
            State::Conn(_) => return Err(Errno::IsConn),
            State::Named(_) => return Err(Errno::Inval),
        }
        if crate::fs::stat(path)?.0 != crate::fs::Kind::Socket {
            return Err(Errno::ConnRefused);
        }
        let node = crate::fs::lookup(path).ok();
        let id = crate::fs::file_id(path)?;
        let l = NAMES
            .lock()
            .iter()
            .rev()
            .find(|(k, _)| match k {
                Key::Mem(n) => node
                    .as_ref()
                    .is_some_and(|node| n.upgrade().is_some_and(|n| Arc::ptr_eq(&n, node))),
                Key::Id(i) => node.is_none() && *i == id,
            })
            .and_then(|(_, l)| l.upgrade())
            .ok_or(Errno::ConnRefused)?;
        let server = (*l.listening.lock()).ok_or(Errno::ConnRefused)?;
        let mut q = l.queue.lock();
        if q.len() >= l.backlog.load(Ordering::SeqCst) {
            return Err(Errno::Again);
        }
        let (mine, theirs) = ends(client, server);
        q.push_back(wrap(State::Conn(Arc::new(theirs))));
        drop(q);
        *st = State::Conn(Arc::new(mine));
        crate::sched::io_event(); // for a thread waiting in accept or poll
        Ok(())
    }

    /// The next connection; waits unless non-blocking.
    pub fn accept(&self) -> KResult<FileRef> {
        let l = match &*self.state.lock() {
            State::Named(l) if l.listening.lock().is_some() => l.clone(),
            _ => return Err(Errno::Inval),
        };
        loop {
            let seq = crate::sched::io_seq();
            if let Some(c) = l.queue.lock().pop_front() {
                return Ok(c);
            }
            if self.is_nonblock() {
                return Err(Errno::Again);
            }
            crate::process::check_interrupt()?;
            crate::sched::stats::NAP_ACCEPT.inc();
            crate::sched::io_wait(seq, 1);
        }
    }

    /// Send `data`, with `fds` attached to its first byte.
    pub fn send(&self, data: &[u8], fds: Vec<FileRef>) -> KResult<usize> {
        self.send_flags(data, fds, false)
    }

    pub fn send_flags(&self, data: &[u8], fds: Vec<FileRef>, dontwait: bool) -> KResult<usize> {
        let e = self.end()?;
        if data.is_empty() {
            return if fds.is_empty() {
                Ok(0)
            } else {
                Err(Errno::Inval)
            };
        }
        loop {
            let seq = crate::sched::io_seq();
            {
                let mut q = e.outq.lock();
                if q.closed {
                    return Err(Errno::Pipe);
                }
                let n = data.len().min(CAPACITY - q.bytes.len());
                if n != 0 {
                    if !fds.is_empty() {
                        if q.count + fds.len() > MAX_IN_FLIGHT {
                            return Err(Errno::NoMem);
                        }
                        q.count += fds.len();
                        let at = q.sent;
                        q.batches.push_back((at, fds));
                    }
                    let was_empty = q.bytes.is_empty();
                    q.bytes.extend(&data[..n]);
                    q.sent += n as u64;
                    drop(q);
                    // Only an empty queue can have blocked readers.
                    if was_empty {
                        crate::sched::io_event();
                    }
                    return Ok(n);
                }
            }
            if dontwait || self.is_nonblock() {
                return Err(Errno::Again);
            }
            crate::process::check_interrupt()?;
            crate::sched::io_wait(seq, 1);
        }
    }

    pub fn recv(&self, buf: &mut [u8]) -> KResult<(usize, Vec<FileRef>)> {
        self.recv_flags(buf, false)
    }

    pub fn recv_flags(&self, buf: &mut [u8], dontwait: bool) -> KResult<(usize, Vec<FileRef>)> {
        let e = self.end()?;
        loop {
            let seq = crate::sched::io_seq();
            {
                let mut q = e.inq.lock();
                if !q.bytes.is_empty() && !buf.is_empty() {
                    let mut n = buf.len().min(q.bytes.len());
                    // Never coalesce two SCM_RIGHTS batches in one recvmsg.
                    if let Some((next, _)) = q.batches.get(1) {
                        n = n.min((*next - q.read) as usize);
                    }
                    let (a, b) = q.bytes.as_slices();
                    let first = n.min(a.len());
                    buf[..first].copy_from_slice(&a[..first]);
                    buf[first..n].copy_from_slice(&b[..n - first]);
                    let was_full = q.bytes.len() == CAPACITY;
                    q.bytes.drain(..n);
                    q.read += n as u64;
                    let mut fds = Vec::new();
                    let read = q.read;
                    if let Some(batch) = q.batches.pop_front_if(|b| b.0 < read) {
                        fds = batch.1;
                        q.count -= fds.len();
                    }
                    drop(q);
                    // A writer blocks only on a full queue. Avoid waking
                    // unrelated epoll waiters after every small IPC read.
                    if was_full {
                        crate::sched::io_event();
                    }
                    return Ok((n, fds));
                }
                if q.closed || buf.is_empty() {
                    return Ok((0, Vec::new()));
                }
            }
            if dontwait || self.is_nonblock() {
                return Err(Errno::Again);
            }
            crate::process::check_interrupt()?;
            crate::sched::io_wait(seq, 1);
        }
    }
}

impl FileObj for Unix {
    fn reports_ready(&self) -> bool {
        !matches!(&*self.state.lock(), State::New)
    }
    /// Plain reads drop any descriptors sent with the bytes (as Linux).
    fn read(&self, buf: &mut [u8]) -> KResult<usize> {
        self.recv(buf).map(|(n, _)| n)
    }
    fn write(&self, data: &[u8]) -> KResult<usize> {
        self.send(data, Vec::new())
    }
    fn unread(&self) -> Option<usize> {
        match &*self.state.lock() {
            State::Conn(e) => Some(e.inq.lock().bytes.len()),
            _ => Some(0),
        }
    }
    fn ready(&self) -> bool {
        match &*self.state.lock() {
            State::Conn(e) => {
                let q = e.inq.lock();
                !q.bytes.is_empty() || q.closed
            }
            State::Named(l) => !l.queue.lock().is_empty(),
            State::New => false,
        }
    }
    fn writable(&self) -> bool {
        match &*self.state.lock() {
            State::Conn(e) => {
                let q = e.outq.lock();
                q.bytes.len() < CAPACITY || q.closed
            }
            _ => false,
        }
    }
    fn set_nonblock(&self, on: bool) {
        self.nonblock.store(on, Ordering::SeqCst);
    }
    fn is_nonblock(&self) -> bool {
        self.nonblock.load(Ordering::SeqCst)
    }
    fn as_any(&self) -> Option<&dyn core::any::Any> {
        Some(self)
    }
}
