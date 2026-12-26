// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Talking to the sound service, audio.sr (docs/audio-plan.md, audio 2).
//!
//! A program connects to [`SOCKET`] and sends one header line, then its
//! sound:
//!
//! ```text
//! SAU1 play RATE CHANNELS BITS NAME\n   then raw little-endian PCM
//! SAU1 record\n                           then the service answers
//! SAU1 control\n                          then commands, one per line
//! ```
//!
//! After `SAU1 record` the service answers `ok\n` and then sends what the
//! microphone hears, 48 kHz 16-bit mono, until the program closes the
//! connection; or it answers `error ...\n`. Only a program the person has
//! allowed is recorded for ([`crate::sys::mic_ask`]), one at a time.
//!
//! RATE 8000..=192000, CHANNELS 1 or 2, BITS 8 (unsigned) or 16 (signed).
//! The service converts it to the card's 48 kHz 16-bit stereo and mixes it
//! with every other program's sound.
//!
//! Commands on a control connection (each answered with lines, the last
//! one `ok` or `error ...`):
//! - `list`: `master VOLUME MUTED`, then `stream ID VOLUME NAME` for each.
//! - `master VOLUME` (0..=100), `mute 0|1`, `volume ID VOLUME`.
use crate::sys::{self as os, EAGAIN, Errno, Result};
use alloc::string::String;
use alloc::vec::Vec;

/// Where the service listens.
pub const SOCKET: &str = "/run/audio/0";

fn send_all(fd: u64, mut data: &[u8]) -> Result<()> {
    while !data.is_empty() {
        match os::unix_send(fd, data, &[]) {
            Ok(n) => data = &data[n..],
            Err(Errno(EAGAIN)) => os::sleep_ms(5),
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// One program's sound going to the service.
pub struct Stream {
    fd: u64,
}

impl Stream {
    /// Open a stream named `name` (shown beside its volume slider).
    pub fn open(name: &str, rate: u32, channels: u16, bits: u16) -> Result<Stream> {
        let fd = os::unix_connect(SOCKET)?;
        let name: String = name.chars().filter(|c| !c.is_control()).take(40).collect();
        let head = alloc::format!("SAU1 play {rate} {channels} {bits} {name}\n");
        if let Err(e) = send_all(fd, head.as_bytes()) {
            let _ = os::close(fd);
            return Err(e);
        }
        Ok(Stream { fd })
    }

    /// Send sound; waits while the service's queue for this stream is full
    /// (about a fifth of a second ahead).
    pub fn write(&self, pcm: &[u8]) -> Result<()> {
        send_all(self.fd, pcm)
    }
}

impl Drop for Stream {
    /// What was sent still plays to the end.
    fn drop(&mut self) {
        let _ = os::close(self.fd);
    }
}

/// What the microphone hears, 48 kHz 16-bit mono.
pub struct Recording {
    fd: u64,
}

impl Recording {
    /// Ask the person if they have not said yes before, then start.
    /// `why` is shown to them as this program's own words.
    pub fn open(why: &str) -> Result<Recording> {
        if !os::mic_ask(why)? {
            return Err(Errno(13)); // EACCES: the person said no
        }
        let r = Recording {
            fd: os::unix_connect(SOCKET)?,
        };
        send_all(r.fd, b"SAU1 record\n")?;
        let mut line = Vec::new();
        while line.last() != Some(&b'\n') {
            let mut b = [0u8];
            if r.read(&mut b)? == 0 || line.len() > 100 {
                return Err(Errno(104));
            }
            line.push(b[0]);
        }
        if line == b"ok\n" {
            Ok(r)
        } else {
            Err(Errno(16)) // EBUSY: no input, or another program records
        }
    }

    /// Wait for sound and take it; 0: the service ended the recording.
    pub fn read(&self, buf: &mut [u8]) -> Result<usize> {
        loop {
            match os::unix_recv(self.fd, buf, &mut []) {
                Ok((n, _)) => return Ok(n),
                Err(Errno(EAGAIN)) => {
                    let _ = os::poll(&[self.fd], 100);
                }
                Err(e) => return Err(e),
            }
        }
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        let _ = os::close(self.fd);
    }
}

/// A control connection (the desktop's volume controls).
pub struct Control {
    fd: u64,
    pending: Vec<u8>,
}

impl Control {
    pub fn open() -> Result<Control> {
        let fd = os::unix_connect(SOCKET)?;
        send_all(fd, b"SAU1 control\n")?;
        Ok(Control {
            fd,
            pending: Vec::new(),
        })
    }

    /// Send one command; the answer's lines (the last `ok` or `error ...`).
    pub fn ask(&mut self, cmd: &str) -> Result<Vec<String>> {
        send_all(self.fd, alloc::format!("{cmd}\n").as_bytes())?;
        let mut lines = Vec::new();
        let mut waited = 0;
        loop {
            while let Some(i) = self.pending.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = self.pending.drain(..=i).collect();
                let line = String::from_utf8_lossy(&line[..i]).into_owned();
                let last = line == "ok" || line.starts_with("error");
                lines.push(line);
                if last {
                    return Ok(lines);
                }
            }
            let mut buf = [0u8; 1024];
            match os::unix_recv(self.fd, &mut buf, &mut []) {
                Ok((0, _)) => return Err(Errno(104)),
                Ok((n, _)) => self.pending.extend_from_slice(&buf[..n]),
                Err(Errno(EAGAIN)) => {
                    if waited > 1000 {
                        return Err(Errno(110));
                    }
                    let _ = os::poll(&[self.fd], 50);
                    waited += 50;
                }
                Err(e) => return Err(e),
            }
        }
    }
}

impl Drop for Control {
    fn drop(&mut self) {
        let _ = os::close(self.fd);
    }
}

/// What `list` says.
pub struct Mixer {
    pub master: u8,
    pub muted: bool,
    /// (id, volume, name)
    pub streams: Vec<(u32, u8, String)>,
}

impl Control {
    pub fn list(&mut self) -> Result<Mixer> {
        let mut m = Mixer {
            master: 0,
            muted: false,
            streams: Vec::new(),
        };
        for l in self.ask("list")? {
            let mut w = l.splitn(4, ' ');
            match w.next() {
                Some("master") => {
                    m.master = w.next().and_then(|v| v.parse().ok()).unwrap_or(0);
                    m.muted = w.next() == Some("1");
                }
                Some("stream") => {
                    let id = w.next().and_then(|v| v.parse().ok()).unwrap_or(0);
                    let vol = w.next().and_then(|v| v.parse().ok()).unwrap_or(0);
                    m.streams.push((id, vol, w.next().unwrap_or("").into()));
                }
                _ => {}
            }
        }
        Ok(m)
    }
}
