// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! audio.sr: the sound service (docs/audio-plan.md, audio 2).
//!
//! The kernel drives the sound card and does not mix. This program, signed
//! with the Sefar OS key and started by init through the kernel's check
//! (`driver_start`), takes every program's sound from /run/audio/0
//! (protocol in libsefar::audio), converts it to 48 kHz 16-bit stereo, mixes
//! it with each program's volume and the master volume, and writes 10 ms at
//! a time to the card's stream (`audio_write`, which paces this loop).
//!
//! It also hands what the microphone hears to the one program the person has
//! allowed (the kernel checks that: `mic_start`). The microphone is on only
//! while that program is connected.
//!
//! It runs as the driver user, with no network, writing only under
//! /run/audio. If it dies, the kernel stops the stream (silence) and init
//! starts it again.
#![no_std]
#![no_main]
extern crate alloc;
use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::vec::Vec;
use libsefar::audio::SOCKET;
use libsefar::sys::{self as os, EAGAIN, Errno};
use libsefar::{entry, eprintln};

entry!(main);

/// Output frames per period (10 ms at 48 kHz).
const FRAMES: usize = 480;
const OUT_RATE: u64 = 48_000;
/// Most of one stream kept here, in its own bytes: about 200 ms. Beyond
/// that its socket fills and the program waits (`Stream::write`).
const QUEUE_MS: u64 = 200;
/// Periods of silence written after the last stream ends, so nothing old
/// is left in the card's ring, before waiting idle.
const TAIL_PERIODS: u32 = 10;

enum Kind {
    /// Header line not complete yet.
    New,
    Play {
        rate: u32,
        channels: u16,
        bits: u16,
        name: String,
        /// Source position in frames, 32.32 fixed point.
        pos: u64,
    },
    Control,
    /// Listens to the microphone for the program `pid`.
    Record {
        pid: u64,
    },
}

/// Most of a recording kept for a program that is slow to read it: about
/// half a second. Beyond that it loses sound.
const RECORD_KEPT: usize = 48_000;

struct Client {
    fd: u64,
    id: u32,
    kind: Kind,
    data: VecDeque<u8>,
    volume: u8,
    closed: bool,
    /// Control: answers not sent yet.
    out: Vec<u8>,
}

struct Mixer {
    clients: Vec<Client>,
    next_id: u32,
    master: u8,
    muted: bool,
    /// The program the microphone is on for.
    recording: Option<u64>,
}

impl Client {
    fn frame_bytes(&self) -> usize {
        match self.kind {
            Kind::Play { channels, bits, .. } => channels as usize * bits as usize / 8,
            _ => 1,
        }
    }

    fn limit(&self) -> usize {
        match self.kind {
            Kind::Play { rate, .. } => {
                (rate as u64 * QUEUE_MS / 1000) as usize * self.frame_bytes()
            }
            Kind::New => 256,
            Kind::Control | Kind::Record { .. } => 4096,
        }
    }

    /// Sample `ch` (0 or 1) of source frame `f` as 16-bit.
    fn sample(&self, f: usize, ch: usize) -> i32 {
        let Kind::Play { channels, bits, .. } = self.kind else {
            return 0;
        };
        let ch = ch.min(channels as usize - 1);
        let at = f * self.frame_bytes() + ch * bits as usize / 8;
        if bits == 8 {
            (self.data[at] as i32 - 128) << 8
        } else {
            i16::from_le_bytes([self.data[at], self.data[at + 1]]) as i32
        }
    }
}

fn parse_header(line: &str) -> Option<Kind> {
    let mut w = line.splitn(6, ' ');
    if w.next()? != "SAU1" {
        return None;
    }
    match w.next()? {
        "control" => Some(Kind::Control),
        "record" => Some(Kind::Record { pid: 0 }),
        "play" => {
            let rate: u32 = w.next()?.parse().ok()?;
            let channels: u16 = w.next()?.parse().ok()?;
            let bits: u16 = w.next()?.parse().ok()?;
            let name: String = w.next().unwrap_or("").into();
            if !(8000..=192_000).contains(&rate)
                || !(1..=2).contains(&channels)
                || !(bits == 8 || bits == 16)
            {
                return None;
            }
            Some(Kind::Play {
                rate,
                channels,
                bits,
                name,
                pos: 0,
            })
        }
        _ => None,
    }
}

impl Mixer {
    fn accept(&mut self, listen: u64) {
        while let Ok(fd) = os::unix_accept(listen) {
            self.next_id += 1;
            self.clients.push(Client {
                fd,
                id: self.next_id,
                kind: Kind::New,
                data: VecDeque::new(),
                volume: 100,
                closed: false,
                out: Vec::new(),
            });
        }
    }

    /// Read what each program sent, up to its queue limit.
    fn receive(&mut self) {
        let mut buf = [0u8; 8192];
        for c in self.clients.iter_mut() {
            while !c.closed && c.data.len() < c.limit() {
                let room = (c.limit() - c.data.len()).min(buf.len());
                match os::unix_recv(c.fd, &mut buf[..room], &mut []) {
                    Ok((0, _)) => c.closed = true,
                    Ok((n, _)) => c.data.extend(&buf[..n]),
                    Err(Errno(EAGAIN)) => break,
                    Err(_) => c.closed = true,
                }
            }
            if matches!(c.kind, Kind::Record { .. }) {
                c.data.clear(); // it has nothing to say; only its end counts
            }
            if matches!(c.kind, Kind::New)
                && let Some(i) = c.data.iter().position(|&b| b == b'\n')
            {
                let line: Vec<u8> = c.data.drain(..=i).collect();
                match parse_header(&String::from_utf8_lossy(&line[..i])) {
                    Some(Kind::Record { .. }) => {
                        let pid = os::unix_peer(c.fd).unwrap_or(0);
                        let r = match self.recording {
                            // Two pages of one browser: the same sound.
                            Some(p) if p == pid => Ok(()),
                            Some(_) => Err("another program is recording"),
                            None => os::mic_start(pid).map_err(|e| match e {
                                Errno(1) => "the person has not allowed this program",
                                _ => "no microphone",
                            }),
                        };
                        match r {
                            Ok(()) => {
                                self.recording = Some(pid);
                                c.kind = Kind::Record { pid };
                                c.out.extend_from_slice(b"ok\n");
                            }
                            Err(why) => {
                                let answer = alloc::format!("error {why}\n");
                                let _ = os::unix_send(c.fd, answer.as_bytes(), &[]);
                                c.closed = true;
                                c.data.clear();
                            }
                        }
                    }
                    Some(k) => c.kind = k,
                    None => {
                        let _ = os::unix_send(c.fd, b"error bad header\n", &[]);
                        c.closed = true;
                        c.data.clear();
                    }
                }
            } else if matches!(c.kind, Kind::New) && c.data.len() >= 256 {
                c.closed = true;
                c.data.clear();
            }
        }
        self.control();
    }

    /// Hand the microphone's sound to the program it is on for; turn it off
    /// when nobody listens any more.
    fn record(&mut self) {
        let Some(on) = self.recording else { return };
        let listens = |c: &Client| !c.closed && matches!(c.kind, Kind::Record { pid } if pid == on);
        if !self.clients.iter().any(listens) {
            os::mic_stop();
            self.recording = None;
            return;
        }
        let mut buf = [0u8; 8192];
        let n = match os::mic_read(&mut buf) {
            Ok(n) => n,
            Err(_) => {
                // The kernel turned it off.
                self.recording = None;
                for c in self.clients.iter_mut() {
                    c.closed |= matches!(c.kind, Kind::Record { .. });
                }
                return;
            }
        };
        // The left channel: a single microphone is always on it, and some
        // laptops give the right one upside down, so a sum would cancel.
        for c in self.clients.iter_mut().filter(|c| listens(c)) {
            if c.out.len() < RECORD_KEPT {
                let frames = buf[..n].as_chunks::<4>().0;
                c.out.extend(frames.iter().flat_map(|f| [f[0], f[1]]));
            }
        }
    }

    /// Answer the control connections' commands.
    fn control(&mut self) {
        let mut cmds = Vec::new();
        for (i, c) in self.clients.iter_mut().enumerate() {
            if !matches!(c.kind, Kind::Control) {
                continue;
            }
            while let Some(n) = c.data.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = c.data.drain(..=n).collect();
                cmds.push((i, String::from_utf8_lossy(&line[..n]).into_owned()));
            }
        }
        for (i, cmd) in cmds {
            let answer = self.command(&cmd);
            self.clients[i].out.extend_from_slice(answer.as_bytes());
        }
        for c in self.clients.iter_mut() {
            if !c.out.is_empty() {
                match os::unix_send(c.fd, &c.out, &[]) {
                    Ok(n) => {
                        c.out.drain(..n);
                    }
                    Err(Errno(EAGAIN)) => {}
                    Err(_) => c.closed = true,
                }
            }
        }
    }

    fn command(&mut self, cmd: &str) -> String {
        let mut w = cmd.split_whitespace();
        let num = |v: Option<&str>| v.and_then(|v| v.parse::<u32>().ok());
        match w.next() {
            Some("list") => {
                let mut s = alloc::format!("master {} {}\n", self.master, self.muted as u8);
                for c in &self.clients {
                    if let Kind::Play { name, .. } = &c.kind {
                        s += &alloc::format!("stream {} {} {}\n", c.id, c.volume, name);
                    }
                }
                s + "ok\n"
            }
            Some("master") => match num(w.next()) {
                Some(v) if v <= 100 => {
                    self.master = v as u8;
                    "ok\n".into()
                }
                _ => "error master takes 0..100\n".into(),
            },
            Some("mute") => match w.next() {
                Some("0") | Some("1") => {
                    self.muted = cmd.ends_with('1');
                    "ok\n".into()
                }
                _ => "error mute takes 0 or 1\n".into(),
            },
            Some("volume") => match (num(w.next()), num(w.next())) {
                (Some(id), Some(v)) if v <= 100 => {
                    match self.clients.iter_mut().find(|c| c.id == id) {
                        Some(c) => {
                            c.volume = v as u8;
                            "ok\n".into()
                        }
                        None => "error no such stream\n".into(),
                    }
                }
                _ => "error volume takes ID 0..100\n".into(),
            },
            _ => "error unknown command\n".into(),
        }
    }

    /// Mix one period. Returns false when no program is playing.
    fn mix(&mut self, out: &mut [i16; FRAMES * 2]) -> bool {
        let mut acc = [0i32; FRAMES * 2];
        let mut any = false;
        for c in self.clients.iter_mut() {
            let Kind::Play { rate, pos, .. } = c.kind else {
                continue;
            };
            any = true;
            let fb = c.frame_bytes();
            let have = c.data.len() / fb;
            let step = ((rate as u64) << 32) / OUT_RATE;
            let mut p = pos;
            for i in 0..FRAMES {
                let f = (p >> 32) as usize;
                if f + 1 >= have {
                    break; // this program is late: silence for the rest
                }
                // Linear interpolation between source frames f and f+1.
                let t = ((p >> 16) & 0xFFFF) as i32;
                for ch in 0..2 {
                    let a = c.sample(f, ch);
                    let b = c.sample(f + 1, ch);
                    let s = a + (((b - a) * t) >> 16);
                    acc[i * 2 + ch] += s * c.volume as i32 / 100;
                }
                p += step;
            }
            let used = ((p >> 32) as usize).min(have.saturating_sub(1));
            c.data.drain(..used * fb);
            if let Kind::Play { pos, .. } = &mut c.kind {
                *pos = p - ((used as u64) << 32);
            }
            // A program that closed and whose sound is used up is done.
            if c.closed && c.data.len() / fb <= 1 {
                c.data.clear();
            }
        }
        let gain = if self.muted { 0 } else { self.master as i32 };
        for (o, a) in out.iter_mut().zip(acc.iter()) {
            *o = (a * gain / 100).clamp(-32768, 32767) as i16;
        }
        any
    }

    /// Forget programs that closed, once their sound has played.
    fn reap(&mut self) {
        self.clients.retain(|c| {
            let done = c.closed && (c.data.is_empty() || !matches!(c.kind, Kind::Play { .. }));
            if done {
                let _ = os::close(c.fd);
            }
            !done
        });
    }
}

fn write_period(pcm: &[i16; FRAMES * 2]) -> bool {
    // SAFETY: i16s are plain bytes; the slice covers the whole array.
    let mut bytes: &[u8] =
        unsafe { core::slice::from_raw_parts(pcm.as_ptr() as *const u8, FRAMES * 4) };
    while !bytes.is_empty() {
        match os::audio_write(bytes) {
            Ok(n) => bytes = &bytes[n..],
            Err(e) => {
                eprintln!("audio: the sound card does not take sound: {}", e);
                return false;
            }
        }
    }
    true
}

fn main(_args: &[&str]) -> i32 {
    // A socket left by an earlier run of this service.
    let _ = os::unlink(SOCKET);
    let listen = match os::unix_listen(SOCKET) {
        Ok(fd) => fd,
        Err(e) => {
            eprintln!("audio: cannot listen on {}: {}", SOCKET, e);
            return 1;
        }
    };
    // Every program may connect; the kernel's write rules still decide who
    // reaches it (a sandboxed agent does not).
    if let Err(e) = os::chmod(SOCKET, 0o666) {
        eprintln!("audio: chmod {}: {}", SOCKET, e);
    }
    eprintln!("audio: listening on {}", SOCKET);
    let mut m = Mixer {
        clients: Vec::new(),
        next_id: 0,
        master: 50,
        muted: false,
        recording: None,
    };
    let mut pcm = [0i16; FRAMES * 2];
    let mut quiet = TAIL_PERIODS;
    loop {
        if quiet >= TAIL_PERIODS && m.recording.is_some() {
            // Nothing plays, so the card does not pace the loop.
            os::sleep_ms(10);
        } else if quiet >= TAIL_PERIODS {
            // Idle: wait for a program (or a control command).
            let mut fds: Vec<u64> = alloc::vec![listen];
            fds.extend(m.clients.iter().map(|c| c.fd));
            let _ = os::poll(&fds, u64::MAX);
        }
        m.accept(listen);
        m.record();
        m.receive();
        let playing = m.mix(&mut pcm);
        m.reap();
        if playing {
            quiet = 0;
        } else if quiet < TAIL_PERIODS {
            quiet += 1;
        } else {
            continue;
        }
        if !write_period(&pcm) {
            os::sleep_ms(100);
        }
    }
}
