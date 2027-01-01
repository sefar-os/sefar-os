// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Open file objects: what a file descriptor points at.

use super::{Device, Kind, Node};
use crate::drivers::keyboard::{Key, read_key};
use crate::errno::{Errno, KResult};
use crate::sync::SpinLock;
use alloc::collections::VecDeque;
use alloc::sync::Arc;

pub trait FileObj: Send + Sync {
    /// Resolved path captured when a directory or O_PATH handle was opened.
    fn opened_path(&self) -> Option<&str> {
        None
    }
    /// Read up to `buf.len()` bytes; 0 means end of file. May block.
    fn read(&self, buf: &mut [u8]) -> KResult<usize>;
    /// Write `data`; may block.
    fn write(&self, data: &[u8]) -> KResult<usize>;
    /// Would `read` return without blocking (data or end of file)?
    /// Every transition to ready wakes the common I/O wait queue.
    /// Drivers without this guarantee retain the one-tick safety poll.
    fn reports_ready(&self) -> bool {
        false
    }

    fn ready(&self) -> bool {
        true
    }
    /// Bytes waiting to be read (Linux `FIONREAD`), where that is known.
    fn unread(&self) -> Option<usize> {
        None
    }
    /// POSIX access bits for F_GETFL. Duplex endpoints default to O_RDWR.
    fn access_mode(&self) -> u64 {
        2
    }
    /// Would a write go through now (for `poll`'s POLLOUT)?
    fn writable(&self) -> bool {
        true
    }
    /// The socket behind this descriptor, if it is one.
    fn socket(&self) -> Option<&crate::net::socket::Socket> {
        None
    }
    /// The shared-memory region behind this descriptor, if it is one.
    fn shm(self: Arc<Self>) -> Option<Arc<crate::shm::Shm>> {
        None
    }
    /// Kind and size, for files and directories opened by path.
    fn stat(&self) -> Option<(Kind, u64)> {
        None
    }
    /// Move the read/write position: `whence` 0 = from the start, 1 = from
    /// the current position, 2 = from the end. Returns the new position.
    fn seek(&self, _off: i64, _whence: u32) -> KResult<u64> {
        Err(Errno::SPipe)
    }
    /// Set the file's size (cut, or extend with zeros).
    fn truncate(&self, _len: u64) -> KResult<()> {
        Err(Errno::Inval)
    }
    /// Wait until what was written to its drive will outlast the drive's
    /// being pulled out (`fsync`; ext2 volumes are written apart from this).
    fn sync(&self) -> KResult<()> {
        Ok(())
    }
    /// Entries of a directory opened for listing (Linux `getdents64`).
    fn dir_entries(&self) -> Option<alloc::vec::Vec<(alloc::string::String, Kind)>> {
        None
    }
    /// (device, inode) for `fstat`, as [`super::file_id`] gives by path.
    fn file_id(&self) -> Option<(u64, u64)> {
        None
    }
    /// Only the physical console can claim keyboard interrupts. A PTY is separate.
    fn is_console(&self) -> bool {
        false
    }
    /// Is this a terminal (the console)? Programs ask with `isatty`.
    fn is_tty(&self) -> bool {
        false
    }
    /// Non-blocking mode (`O_NONBLOCK`): reads and writes that would wait
    /// fail with `EAGAIN` instead. Kinds that support it override both.
    /// Its file system reports every change of its contents to the page
    /// cache (`memory::pagecache::invalidate`), so private mappings of it
    /// may share cached pages.
    fn page_cacheable(&self) -> bool {
        false
    }
    /// A stable, immutable boot image. The mapping path can borrow this
    /// without allocating a temporary file-sized Vec or moving the cursor.
    fn boot_bytes(&self) -> Option<&'static [u8]> {
        None
    }
    fn set_nonblock(&self, _on: bool) {}
    fn is_nonblock(&self) -> bool {
        false
    }
    /// The object itself, for kinds the system-call layer defines
    /// (an `epoll` instance).
    fn as_any(&self) -> Option<&dyn core::any::Any> {
        None
    }
}

/// New position for `seek`, or `EINVAL` if it would be negative.
pub fn seek_to(pos: u64, size: u64, off: i64, whence: u32) -> KResult<u64> {
    let base = match whence {
        0 => 0,
        1 => pos as i64,
        2 => size as i64,
        _ => return Err(Errno::Inval),
    };
    let new = base.checked_add(off).ok_or(Errno::Inval)?;
    u64::try_from(new).map_err(|_| Errno::Inval)
}

pub type FileRef = Arc<dyn FileObj>;

pub mod flags {
    pub const READ: u64 = 1;
    pub const WRITE: u64 = 2;
    pub const CREATE: u64 = 4;
    pub const TRUNCATE: u64 = 8;
    pub const APPEND: u64 = 16;
    pub const ALL: u64 = 31;
}

/// A regular file or directory opened through a path.
pub struct OpenFile {
    program: Option<Arc<super::demand::Image>>,
    node: Arc<Node>,
    pos: SpinLock<usize>,
    readable: bool,
    writable: bool,
    append: bool,
}

/// Open `path` with `flags` (see [`flags`]).
pub fn open(path: &str, fl: u64) -> KResult<FileRef> {
    if fl & !flags::ALL != 0 || fl & (flags::READ | flags::WRITE) == 0 {
        return Err(Errno::Inval);
    }
    let comps = super::components(path)?;
    if let Some((fs, rest)) = super::mounted(&comps) {
        return fs.open(&rest, fl);
    }
    let node = if fl & flags::CREATE != 0 {
        super::create_file(path)?
    } else {
        super::lookup(path)?
    };
    open_node(node, fl)
}

/// Open a node of the memory tree (already found) with `flags`.
pub(crate) fn open_node(node: Arc<Node>, fl: u64) -> KResult<FileRef> {
    let write = fl & flags::WRITE != 0;
    match node.kind {
        Kind::Device(Device::Console) => return Ok(console()),
        Kind::Device(Device::Null) => return Ok(Arc::new(Null)),
        // Paths are resolved before they get here: a link means O_NOFOLLOW
        // or one that appeared since.
        Kind::Symlink => return Err(Errno::Loop),
        Kind::Socket => return Err(Errno::NxIo),
        Kind::Dir if write => return Err(Errno::IsDir),
        Kind::File if write && !node.writable => return Err(Errno::RoFs),
        _ => {}
    }
    if write && fl & flags::TRUNCATE != 0 {
        node.data.lock().clear();
    }
    Ok(Arc::new(OpenFile {
        program: node.load_program()?,
        node,
        pos: SpinLock::new(0),
        readable: fl & flags::READ != 0,
        writable: write,
        append: fl & flags::APPEND != 0,
    }))
}

impl FileObj for OpenFile {
    fn access_mode(&self) -> u64 {
        match (self.readable, self.writable) {
            (true, true) => 2,
            (false, true) => 1,
            _ => 0,
        }
    }

    fn read(&self, buf: &mut [u8]) -> KResult<usize> {
        if !self.readable {
            return Err(Errno::BadF);
        }
        if self.node.kind == Kind::Dir {
            return Err(Errno::IsDir);
        }
        let storage;
        if let Some(program) = &self.program {
            let mut pos = self.pos.lock();
            let n = program.read_at(*pos, buf)?;
            *pos += n;
            return Ok(n);
        }
        let data = if let Some(bytes) = self.node.resident {
            bytes
        } else {
            storage = self.node.data.lock();
            storage.as_slice()
        };
        let mut pos = self.pos.lock();
        let n = buf.len().min(data.len().saturating_sub(*pos));
        if n == 0 {
            return Ok(0); // at or past the end (seek may go beyond it)
        }
        buf[..n].copy_from_slice(&data[*pos..*pos + n]);
        *pos += n;
        Ok(n)
    }

    fn write(&self, src: &[u8]) -> KResult<usize> {
        if !self.writable {
            return Err(Errno::BadF);
        }
        if src.is_empty() {
            return Ok(0); // never extends the file, even past the end
        }
        let mut data = self.node.data.lock();
        let mut pos = self.pos.lock();
        if self.append {
            *pos = data.len();
        }
        let end = pos.checked_add(src.len()).ok_or(Errno::Inval)?;
        if end > data.len() {
            let extra = end - data.len();
            data.try_reserve(extra).map_err(|_| Errno::NoMem)?;
            data.resize(end, 0);
        }
        data[*pos..end].copy_from_slice(src);
        *pos = end;
        Ok(src.len())
    }

    fn stat(&self) -> Option<(Kind, u64)> {
        Some((self.node.kind, self.node.data_len()))
    }

    fn file_id(&self) -> Option<(u64, u64)> {
        Some((super::DEV_MEMORY, super::node_id(&self.node)))
    }

    fn boot_bytes(&self) -> Option<&'static [u8]> {
        self.node
            .resident
            .filter(|_| self.readable && !self.node.writable)
    }

    fn page_cacheable(&self) -> bool {
        self.boot_bytes().is_some()
    }

    fn seek(&self, off: i64, whence: u32) -> KResult<u64> {
        let size = self.node.data_len();
        let mut pos = self.pos.lock();
        let new = seek_to(*pos as u64, size, off, whence)?;
        *pos = usize::try_from(new).map_err(|_| Errno::Inval)?;
        Ok(new)
    }

    fn truncate(&self, len: u64) -> KResult<()> {
        if !self.writable || self.node.kind != Kind::File {
            return Err(Errno::Inval);
        }
        let len = usize::try_from(len).map_err(|_| Errno::NoSpc)?;
        let mut data = self.node.data.lock();
        let have = data.len();
        if len > have {
            data.try_reserve(len - have).map_err(|_| Errno::NoMem)?;
        }
        data.resize(len, 0);
        Ok(())
    }
}

/// Keyboard in, screen + serial out.
pub struct Console;

pub fn console() -> FileRef {
    Arc::new(Console)
}

/// What an installed app writes: on the console and in the kernel's log, as
/// every program's messages. It reads nothing there.
pub struct Messages;

impl FileObj for Messages {
    fn read(&self, _: &mut [u8]) -> KResult<usize> {
        Err(Errno::BadF)
    }
    fn write(&self, data: &[u8]) -> KResult<usize> {
        Console.write(data)
    }
    fn access_mode(&self) -> u64 {
        1
    }
}

/// Terminal settings of the console as Linux programs see them (`struct
/// termios` from `TCGETS`): input, output, control and local flags, and
/// the control characters. Sefar OS programs read raw keys and ignore it.
#[derive(Clone, Copy)]
pub struct Termios {
    pub iflag: u32,
    pub oflag: u32,
    pub cflag: u32,
    pub lflag: u32,
    pub cc: [u8; 19],
}

pub const ICANON: u32 = 2;
pub const ECHO: u32 = 8;
const VTIME: usize = 5;
const VMIN: usize = 6;

/// Line mode with echo: what a terminal starts with on Linux.
pub static TERMIOS: SpinLock<Termios> = SpinLock::new(Termios {
    iflag: 0x500,  // ICRNL | IXON
    oflag: 0x5,    // OPOST | ONLCR
    cflag: 0xbf,   // B38400 | CS8 | CREAD
    lflag: 0x8a3b, // ISIG | ICANON | ECHO | ECHOE | ECHOK | ECHOCTL | ECHOKE | IEXTEN
    cc: [
        3, 28, 127, 21, 4, 0, 1, 0, 17, 19, 26, 0, 18, 15, 23, 22, 0, 0, 0,
    ],
});

/// Bytes ready for Linux programs that did not fit the last read (an
/// arrow key's escape sequence, the rest of a line).
static PENDING: SpinLock<VecDeque<u8>> = SpinLock::new(VecDeque::new());

fn echo(b: &[u8]) {
    if let Ok(s) = core::str::from_utf8(b) {
        crate::kprint!("{}", s);
    }
}

/// Bytes for programs reading the console, ahead of what is typed (the
/// console's answers to terminal queries such as the cursor position).
pub fn push_input(bytes: &[u8]) {
    PENDING.lock().extend(bytes);
}

/// The bytes a key sends to a program: Linux programs in raw mode, and
/// every native program (which edit their own lines). The same encoding as
/// the desktop's Terminal: VT100 cursor keys, `ESC [ n ~` for the others,
/// Ctrl+letter as 1-26, UTF-8 for other characters.
fn key_bytes(k: Key, out: &mut VecDeque<u8>) {
    match k {
        Key::Char(c) if c.is_ascii() => out.push_back(c as u8),
        Key::Char(c) => {
            let mut b = [0u8; 4];
            out.extend(c.encode_utf8(&mut b).as_bytes());
        }
        Key::Enter => out.push_back(b'\n'),
        Key::Backspace => out.push_back(0x7f),
        Key::Tab => out.push_back(b'\t'),
        Key::Escape => out.push_back(0x1b),
        Key::Ctrl(c) => out.push_back(c as u8 - b'a' + 1),
        Key::Up => out.extend(b"\x1b[A"),
        Key::Down => out.extend(b"\x1b[B"),
        Key::Right => out.extend(b"\x1b[C"),
        Key::Left => out.extend(b"\x1b[D"),
        Key::Home => out.extend(b"\x1b[H"),
        Key::End => out.extend(b"\x1b[F"),
        Key::Delete => out.extend(b"\x1b[3~"),
        Key::PageUp => out.extend(b"\x1b[5~"),
        Key::PageDown => out.extend(b"\x1b[6~"),
        _ => {}
    }
}

impl Console {
    /// Read for a Linux program: line mode (with editing and echo) or raw
    /// keys, as its termios settings say.
    fn read_linux(&self, buf: &mut [u8]) -> KResult<usize> {
        let t = *TERMIOS.lock();
        let canon = t.lflag & ICANON != 0;
        let echoing = t.lflag & ECHO != 0;
        let start = crate::time::uptime_ms();
        let mut line: alloc::vec::Vec<u8> = alloc::vec::Vec::new();
        loop {
            {
                let mut p = PENDING.lock();
                if !p.is_empty() {
                    let n = buf.len().min(p.len());
                    for b in buf.iter_mut().take(n) {
                        *b = p.pop_front().unwrap();
                    }
                    return Ok(n);
                }
            }
            while let Some(k) = read_key() {
                if !canon {
                    let mut p = PENDING.lock();
                    key_bytes(k, &mut p);
                    let shown: alloc::vec::Vec<u8> = p.iter().copied().collect();
                    // Echo without the lock: the console may answer a query
                    // in the echoed text by queueing input itself.
                    drop(p);
                    if echoing {
                        echo(&shown);
                    }
                    continue;
                }
                match k {
                    Key::Ctrl('d') if line.is_empty() => return Ok(0),
                    Key::Ctrl('u') => {
                        if echoing {
                            for _ in 0..line.len() {
                                echo(b"\x08 \x08");
                            }
                        }
                        line.clear();
                    }
                    Key::Backspace => {
                        if line.pop().is_some() && echoing {
                            echo(b"\x08 \x08");
                        }
                    }
                    Key::Enter => {
                        line.push(b'\n');
                        if echoing {
                            echo(b"\n");
                        }
                        PENDING.lock().extend(line.drain(..));
                        break;
                    }
                    Key::Char(c) if c.is_ascii() => {
                        line.push(c as u8);
                        if echoing {
                            echo(&[c as u8]);
                        }
                    }
                    Key::Tab => {
                        line.push(b'\t');
                        if echoing {
                            echo(b"\t");
                        }
                    }
                    _ => {}
                }
            }
            if !PENDING.lock().is_empty() {
                continue;
            }
            // Raw mode with VMIN = 0: return what there is after VTIME
            // tenths of a second (or at once).
            if !canon
                && t.cc[VMIN] == 0
                && crate::time::uptime_ms() >= start + t.cc[VTIME] as u64 * 100
            {
                return Ok(0);
            }
            crate::process::check_interrupt()?;
            crate::sched::sleep_ticks(1);
        }
    }
}

impl FileObj for Console {
    fn is_console(&self) -> bool {
        true
    }
    fn is_tty(&self) -> bool {
        true
    }
    fn ready(&self) -> bool {
        crate::drivers::keyboard::has_key() || !PENDING.lock().is_empty()
    }

    /// Blocks until at least one byte is available. Ctrl+D on an empty
    /// read means end of input. Linux programs get termios behaviour.
    fn read(&self, buf: &mut [u8]) -> KResult<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if crate::sched::current_process().is_some_and(|p| p.is_linux()) {
            return self.read_linux(buf);
        }
        // Native programs read raw key bytes (no echo) and edit lines
        // themselves (libsefar's line editor). Ctrl+D with nothing pending
        // is the end of input.
        loop {
            {
                let mut p = PENDING.lock();
                if !p.is_empty() {
                    let n = buf.len().min(p.len());
                    for b in buf.iter_mut().take(n) {
                        *b = p.pop_front().unwrap();
                    }
                    return Ok(n);
                }
            }
            while let Some(k) = read_key() {
                let mut p = PENDING.lock();
                if k == Key::Ctrl('d') && p.is_empty() {
                    return Ok(0);
                }
                key_bytes(k, &mut p);
            }
            if !PENDING.lock().is_empty() {
                continue;
            }
            crate::process::check_interrupt()?;
            crate::sched::sleep_ticks(1);
        }
    }

    fn write(&self, data: &[u8]) -> KResult<usize> {
        match core::str::from_utf8(data) {
            Ok(s) => crate::kprint!("{}", s),
            Err(_) => data
                .iter()
                .for_each(|&b| crate::kprint!("{}", if b.is_ascii() { b as char } else { '?' })),
        }
        Ok(data.len())
    }
}

pub struct Null;

impl FileObj for Null {
    fn read(&self, _: &mut [u8]) -> KResult<usize> {
        Ok(0)
    }
    fn write(&self, d: &[u8]) -> KResult<usize> {
        Ok(d.len())
    }
}

// ---- pipes ----

const PIPE_CAPACITY: usize = 64 * 1024;

struct PipeBuf {
    data: VecDeque<u8>,
    readers: usize,
    writers: usize,
}

pub struct PipeReader(Arc<SpinLock<PipeBuf>>);
pub struct PipeWriter(Arc<SpinLock<PipeBuf>>);

/// A new pipe as (read end, write end).
/// A read-only file holding `data` (a snapshot, as `/proc` files are).
pub fn snapshot(data: alloc::vec::Vec<u8>) -> FileRef {
    Arc::new(OpenFile {
        program: None,
        node: super::Node::new(Kind::File, false, data),
        pos: SpinLock::new(0),
        readable: true,
        writable: false,
        append: false,
    })
}

pub fn pipe() -> (FileRef, FileRef) {
    let b = Arc::new(SpinLock::new(PipeBuf {
        data: VecDeque::new(),
        readers: 1,
        writers: 1,
    }));
    (Arc::new(PipeReader(b.clone())), Arc::new(PipeWriter(b)))
}

impl Drop for PipeReader {
    fn drop(&mut self) {
        self.0.lock().readers -= 1;
        crate::sched::io_event_quiet(); // writers now get EPIPE
    }
}

impl Drop for PipeWriter {
    fn drop(&mut self) {
        self.0.lock().writers -= 1;
        crate::sched::io_event_quiet(); // readers now see the end
    }
}

// Data and space changes signal IO_WAITERS. The last close is
// delivered by the next tick. Retain a bounded safety poll for signals.
const PIPE_RECHECK: u64 = 5;

impl FileObj for PipeReader {
    fn reports_ready(&self) -> bool {
        true
    }
    fn unread(&self) -> Option<usize> {
        Some(self.0.lock().data.len())
    }
    fn ready(&self) -> bool {
        let p = self.0.lock();
        !p.data.is_empty() || p.writers == 0
    }

    /// Blocks until data arrives; 0 once every write end is closed.
    fn read(&self, buf: &mut [u8]) -> KResult<usize> {
        loop {
            let seq = crate::sched::io_seq();
            {
                let mut p = self.0.lock();
                if !p.data.is_empty() || buf.is_empty() {
                    let n = buf.len().min(p.data.len());
                    for (dst, src) in buf.iter_mut().zip(p.data.drain(..n)) {
                        *dst = src;
                    }
                    drop(p);
                    if n > 0 {
                        crate::sched::io_event(); // room for a waiting writer
                    }
                    return Ok(n);
                }
                if p.writers == 0 {
                    return Ok(0);
                }
            }
            crate::process::check_interrupt()?;
            crate::sched::stats::NAP_PIPE_READ.inc();
            crate::sched::io_wait(seq, PIPE_RECHECK);
        }
    }

    fn write(&self, _: &[u8]) -> KResult<usize> {
        Err(Errno::BadF)
    }
}

impl FileObj for PipeWriter {
    fn read(&self, _: &mut [u8]) -> KResult<usize> {
        Err(Errno::BadF)
    }

    /// Blocks while the pipe is full; EPIPE if nobody can read any more.
    fn write(&self, data: &[u8]) -> KResult<usize> {
        let mut done = 0;
        while done < data.len() {
            let seq = crate::sched::io_seq();
            let n = {
                let mut p = self.0.lock();
                if p.readers == 0 {
                    return if done > 0 { Ok(done) } else { Err(Errno::Pipe) };
                }
                let n = (PIPE_CAPACITY - p.data.len()).min(data.len() - done);
                p.data.extend(&data[done..done + n]);
                n
            };
            done += n;
            if n > 0 {
                crate::sched::io_event(); // data for a waiting reader
            }
            if done < data.len() {
                crate::process::check_interrupt()?;
                crate::sched::stats::NAP_PIPE_WRITE.inc();
                crate::sched::io_wait(seq, PIPE_RECHECK);
            }
        }
        Ok(done)
    }
}

// ---- eventfd ----

/// A Linux `eventfd`: a 64-bit counter. A write of 8 bytes adds to it; a
/// read takes it all (or 1 with `EFD_SEMAPHORE`), blocking while it is 0.
pub struct EventFd {
    count: SpinLock<u64>,
    semaphore: bool,
    nonblock: core::sync::atomic::AtomicBool,
}

impl EventFd {
    pub fn new(initial: u64, semaphore: bool, nonblock: bool) -> EventFd {
        EventFd {
            count: SpinLock::new(initial),
            semaphore,
            nonblock: core::sync::atomic::AtomicBool::new(nonblock),
        }
    }
}

impl FileObj for EventFd {
    fn reports_ready(&self) -> bool {
        true
    }
    fn read(&self, buf: &mut [u8]) -> KResult<usize> {
        if buf.len() < 8 {
            return Err(Errno::Inval);
        }
        loop {
            let seq = crate::sched::io_seq();
            {
                let mut c = self.count.lock();
                if *c > 0 {
                    let v = if self.semaphore { 1 } else { *c };
                    *c -= v;
                    buf[..8].copy_from_slice(&v.to_le_bytes());
                    drop(c);
                    crate::sched::io_event(); // room for a waiting writer
                    return Ok(8);
                }
            }
            if self.is_nonblock() {
                return Err(Errno::Again);
            }
            crate::process::check_interrupt()?;
            crate::sched::stats::NAP_EVENTFD.inc();
            crate::sched::io_wait(seq, 1);
        }
    }

    fn write(&self, data: &[u8]) -> KResult<usize> {
        let Some(b) = data.get(..8) else {
            return Err(Errno::Inval);
        };
        let v = u64::from_le_bytes(b.try_into().unwrap());
        if v == u64::MAX {
            return Err(Errno::Inval);
        }
        loop {
            let seq = crate::sched::io_seq();
            {
                let mut c = self.count.lock();
                if let Some(n) = c.checked_add(v).filter(|n| *n < u64::MAX) {
                    *c = n;
                    drop(c);
                    crate::sched::io_event(); // a waiting reader can go on
                    return Ok(8);
                }
            }
            if self.is_nonblock() {
                return Err(Errno::Again);
            }
            crate::process::check_interrupt()?;
            crate::sched::stats::NAP_EVENTFD.inc();
            crate::sched::io_wait(seq, 1);
        }
    }

    fn ready(&self) -> bool {
        *self.count.lock() > 0
    }
    fn unread(&self) -> Option<usize> {
        Some(if self.ready() { 8 } else { 0 })
    }
    fn writable(&self) -> bool {
        *self.count.lock() < u64::MAX - 1
    }
    fn set_nonblock(&self, on: bool) {
        self.nonblock
            .store(on, core::sync::atomic::Ordering::SeqCst);
    }
    fn is_nonblock(&self) -> bool {
        self.nonblock.load(core::sync::atomic::Ordering::SeqCst)
    }
}
