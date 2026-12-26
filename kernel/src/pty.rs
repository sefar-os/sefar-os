// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Pseudo-terminals: a pair of descriptors standing in for a terminal.
//! The desktop's Terminal holds the master (it writes the keys typed and
//! reads what programs print); the programs get the slave, which is a
//! terminal to them (`isatty`, `tcgetattr`, window size, job control).
//!
//! Between the two sits the line discipline, as on Linux: in line mode
//! (`ICANON`) the kernel keeps the line being typed, applies erase and
//! kill, echoes, and hands it over at Enter; `ISIG` turns Ctrl+C and Ctrl+\
//! into signals for the foreground process group; output gets `\r\n`
//! (`ONLCR`). Programs that edit lines themselves (bash's readline, Sefar OS
//! programs through libsefar) switch to raw mode while they read.

use crate::errno::{Errno, KResult};
use crate::fs::file::{FileObj, FileRef, Termios};
use crate::sync::SpinLock;
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;

const ICRNL: u32 = 0x100;
const OPOST: u32 = 1;
const ONLCR: u32 = 4;
const ISIG: u32 = 1;
const ICANON: u32 = 2;
const ECHO: u32 = 8;
const ECHOE: u32 = 0x10;
const ECHOCTL: u32 = 0x200;
const VINTR: usize = 0;
const VQUIT: usize = 1;
const VERASE: usize = 2;
const VKILL: usize = 3;
const VEOF: usize = 4;
const VMIN: usize = 6;

/// Most bytes waiting in either direction.
const CAPACITY: usize = 64 * 1024;

/// A terminal's settings as Linux starts them: line mode with echo.
pub const fn default_termios() -> Termios {
    Termios {
        iflag: 0x500,  // ICRNL | IXON
        oflag: 0x5,    // OPOST | ONLCR
        cflag: 0xbf,   // B38400 | CS8 | CREAD
        lflag: 0x8a3b, // ISIG | ICANON | ECHO | ECHOE | ECHOK | ECHOCTL | ECHOKE | IEXTEN
        cc: [
            3, 28, 127, 21, 4, 0, 1, 0, 17, 19, 26, 0, 18, 15, 23, 22, 0, 0, 0,
        ],
    }
}

struct Inner {
    termios: Termios,
    /// Input ready for the programs (whole lines in line mode).
    input: VecDeque<u8>,
    /// The line being typed (line mode).
    line: Vec<u8>,
    /// Ctrl+D on an empty line: the next read returns 0.
    eof: bool,
    /// Output for the master.
    output: VecDeque<u8>,
    cols: u16,
    rows: u16,
    /// The foreground process group (0: none set yet).
    fg: u64,
    /// The process started on the terminal: Ctrl+C ends its children when
    /// no foreground group is set (Sefar OS programs do not set one).
    leader: u64,
    master_open: bool,
    slaves: usize,
}

pub struct Pty(SpinLock<Inner>);

pub struct Master(Arc<Pty>);
pub struct Slave(Arc<Pty>);

/// A new terminal: (master, slave).
pub fn open(cols: u16, rows: u16) -> (FileRef, FileRef) {
    let p = Arc::new(Pty(SpinLock::new(Inner {
        termios: default_termios(),
        input: VecDeque::new(),
        line: Vec::new(),
        eof: false,
        output: VecDeque::new(),
        cols,
        rows,
        fg: 0,
        leader: 0,
        master_open: true,
        slaves: 1,
    })));
    (Arc::new(Master(p.clone())), Arc::new(Slave(p)))
}

/// The terminal behind `f`, if it is either end of one.
pub fn of(f: &FileRef) -> Option<&Arc<Pty>> {
    let any = f.as_any()?;
    any.downcast_ref::<Master>()
        .map(|m| &m.0)
        .or_else(|| any.downcast_ref::<Slave>().map(|s| &s.0))
}

/// Echo `b` as typed: control characters as ^X when `ECHOCTL`.
fn echo(i: &mut Inner, b: u8) {
    if i.termios.lflag & ECHO == 0 {
        return;
    }
    let ctl = b < 32 && b != b'\n' && b != b'\t';
    if ctl && i.termios.lflag & ECHOCTL != 0 {
        i.output.extend([b'^', b + 64]);
    } else {
        put_out(i, &[b]);
    }
}

/// Output processing (`ONLCR`).
fn put_out(i: &mut Inner, data: &[u8]) {
    let nl = i.termios.oflag & (OPOST | ONLCR) == OPOST | ONLCR;
    for &b in data {
        if i.output.len() >= CAPACITY {
            return;
        }
        if nl && b == b'\n' {
            i.output.push_back(b'\r');
        }
        i.output.push_back(b);
    }
}

impl Pty {
    pub fn termios(&self) -> Termios {
        self.0.lock().termios
    }

    pub fn set_termios(&self, t: Termios) {
        let mut i = self.0.lock();
        let was_canon = i.termios.lflag & ICANON != 0;
        i.termios = t;
        // Leaving line mode: what was typed so far becomes input.
        if was_canon && t.lflag & ICANON == 0 {
            let line = core::mem::take(&mut i.line);
            i.input.extend(line);
        }
    }

    pub fn size(&self) -> (u16, u16) {
        let i = self.0.lock();
        (i.cols, i.rows)
    }

    /// New window size: the foreground group gets SIGWINCH.
    pub fn set_size(&self, cols: u16, rows: u16) {
        let fg = {
            let mut i = self.0.lock();
            if (i.cols, i.rows) == (cols, rows) {
                return;
            }
            i.cols = cols;
            i.rows = rows;
            i.fg
        };
        signal_group(fg, crate::process::sig::SIGWINCH);
    }

    pub fn foreground(&self) -> u64 {
        self.0.lock().fg
    }

    pub fn set_foreground(&self, pgid: u64) {
        self.0.lock().fg = pgid;
    }

    pub fn set_leader(&self, pid: u64) {
        self.0.lock().leader = pid;
    }

    /// Raw mode on or off (Sefar OS programs); returns whether it was raw.
    pub fn set_raw(&self, raw: bool) -> bool {
        let mut t = self.termios();
        let was = t.lflag & ICANON == 0;
        if raw {
            t.lflag &= !(ICANON | ECHO | ISIG);
            t.iflag &= !ICRNL;
            t.cc[VMIN] = 1;
        } else {
            t = Termios {
                cc: t.cc,
                ..default_termios()
            };
        }
        self.set_termios(t);
        was
    }

    /// Keys typed (the master writes).
    fn typed(&self, data: &[u8]) {
        let mut sigs: Vec<(u64, u64)> = Vec::new();
        {
            let mut i = self.0.lock();
            for &b0 in data {
                let mut b = b0;
                if b == b'\r' && i.termios.iflag & ICRNL != 0 {
                    b = b'\n';
                }
                let cc = i.termios.cc;
                if i.termios.lflag & ISIG != 0 && (b == cc[VINTR] || b == cc[VQUIT]) {
                    let n = if b == cc[VINTR] {
                        crate::process::sig::SIGINT
                    } else {
                        crate::process::sig::SIGQUIT
                    };
                    echo(&mut i, b);
                    put_out(&mut i, b"\n");
                    i.line.clear();
                    sigs.push((if i.fg != 0 { i.fg } else { 0 }, n));
                    if i.fg == 0 && i.leader != 0 {
                        sigs.push((u64::MAX, i.leader));
                    }
                    continue;
                }
                if i.termios.lflag & ICANON == 0 {
                    if i.input.len() < CAPACITY {
                        i.input.push_back(b);
                    }
                    echo(&mut i, b);
                    continue;
                }
                match b {
                    _ if b == cc[VERASE] || b == 8 => {
                        if let Some(c) = i.line.pop() {
                            // A whole UTF-8 character.
                            if c >= 0x80 {
                                while i.line.last().is_some_and(|&x| x & 0xc0 == 0x80) {
                                    i.line.pop();
                                }
                                if i.line.last().is_some_and(|&x| x >= 0xc0) {
                                    i.line.pop();
                                }
                            }
                            if i.termios.lflag & (ECHO | ECHOE) == ECHO | ECHOE {
                                put_out(&mut i, b"\x08 \x08");
                            }
                        }
                    }
                    _ if b == cc[VKILL] => {
                        let n = i.line.len();
                        i.line.clear();
                        if i.termios.lflag & ECHO != 0 {
                            for _ in 0..n {
                                put_out(&mut i, b"\x08 \x08");
                            }
                        }
                    }
                    _ if b == cc[VEOF] => {
                        if i.line.is_empty() {
                            i.eof = true;
                        } else {
                            let line = core::mem::take(&mut i.line);
                            i.input.extend(line);
                        }
                    }
                    b'\n' => {
                        echo(&mut i, b'\n');
                        let mut line = core::mem::take(&mut i.line);
                        line.push(b'\n');
                        if i.input.len() + line.len() <= CAPACITY {
                            i.input.extend(line);
                        }
                    }
                    _ => {
                        if i.line.len() < 4096 {
                            i.line.push(b);
                            echo(&mut i, b);
                        }
                    }
                }
            }
        }
        for (target, n) in sigs {
            if target == u64::MAX {
                crate::process::kill_descendants(n);
            } else {
                signal_group(target, n);
            }
        }
    }
}

fn signal_group(pgid: u64, n: u64) {
    if pgid == 0 {
        return;
    }
    for p in crate::process::group(pgid) {
        crate::process::send_signal(&p, n);
    }
}

impl Drop for Master {
    fn drop(&mut self) {
        let fg = {
            let mut i = self.0.0.lock();
            i.master_open = false;
            i.fg
        };
        // The window closed: hang up.
        signal_group(fg, crate::process::sig::SIGHUP);
    }
}

impl Drop for Slave {
    fn drop(&mut self) {
        self.0.0.lock().slaves -= 1;
    }
}

impl FileObj for Master {
    fn ready(&self) -> bool {
        let i = self.0.0.lock();
        !i.output.is_empty() || i.slaves == 0
    }

    /// What programs printed; 0 once no program holds the terminal.
    fn read(&self, buf: &mut [u8]) -> KResult<usize> {
        loop {
            {
                let mut i = self.0.0.lock();
                if !i.output.is_empty() || buf.is_empty() {
                    let n = buf.len().min(i.output.len());
                    for (d, s) in buf.iter_mut().zip(i.output.drain(..n)) {
                        *d = s;
                    }
                    return Ok(n);
                }
                if i.slaves == 0 {
                    return Ok(0);
                }
            }
            crate::process::check_interrupt()?;
            crate::sched::sleep_ticks(1);
        }
    }

    fn write(&self, data: &[u8]) -> KResult<usize> {
        self.0.typed(data);
        Ok(data.len())
    }

    fn as_any(&self) -> Option<&dyn core::any::Any> {
        Some(self)
    }
}

impl FileObj for Slave {
    fn ready(&self) -> bool {
        let i = self.0.0.lock();
        !i.input.is_empty() || i.eof || !i.master_open
    }

    fn read(&self, buf: &mut [u8]) -> KResult<usize> {
        loop {
            {
                let mut i = self.0.0.lock();
                if !i.input.is_empty() || buf.is_empty() {
                    let mut n = buf.len().min(i.input.len());
                    // Line mode: one line per read.
                    if i.termios.lflag & ICANON != 0
                        && let Some(nl) = i.input.iter().position(|&b| b == b'\n')
                    {
                        n = n.min(nl + 1);
                    }
                    for (d, s) in buf.iter_mut().zip(i.input.drain(..n)) {
                        *d = s;
                    }
                    return Ok(n);
                }
                if i.eof {
                    i.eof = false;
                    return Ok(0);
                }
                if !i.master_open {
                    return Ok(0);
                }
                // Raw mode with VMIN 0: do not wait.
                if i.termios.lflag & ICANON == 0 && i.termios.cc[VMIN] == 0 {
                    return Ok(0);
                }
            }
            crate::process::check_interrupt()?;
            crate::sched::sleep_ticks(1);
        }
    }

    fn write(&self, data: &[u8]) -> KResult<usize> {
        let mut i = self.0.0.lock();
        if !i.master_open {
            return Err(Errno::Io);
        }
        put_out(&mut i, data);
        Ok(data.len())
    }

    fn is_tty(&self) -> bool {
        true
    }

    fn as_any(&self) -> Option<&dyn core::any::Any> {
        Some(self)
    }
}

impl Slave {
    /// Another descriptor for the same terminal end (dup/fork share the
    /// object; this is for opening it again).
    #[allow(dead_code)]
    pub fn another(&self) -> FileRef {
        self.0.0.lock().slaves += 1;
        Arc::new(Slave(self.0.clone()))
    }
}
