// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! play: play a WAV file, or a test tone, through the sound service.
//!
//! ```text
//! play FILE.wav
//! play --tone HZ MS [NAME]     a sine tone at a quarter of full scale
//! play --check                 mixer state, one tone, then the driver counters
//! play --selftest               scripts/test-audio.py (started by init)
//! ```
#![no_std]
#![no_main]
extern crate alloc;
use alloc::string::String;
use alloc::vec::Vec;
use libsefar::audio::Stream;
use libsefar::sys::{self as os, o};
use libsefar::{entry, eprintln};

entry!(main);

fn usage() -> i32 {
    eprintln!(
        "usage: play FILE.wav | play --tone HZ MS [NAME] | play --check | play --hdmi | play --hdmi-basic | play --hdmi-off"
    );
    2
}

/// sin(x) for x in [-pi, pi] (Taylor series to x^11).
fn sin(x: f32) -> f32 {
    let x2 = x * x;
    let (mut term, mut sum) = (x, x);
    for n in 1..6 {
        term = -term * x2 / ((2 * n) as f32 * (2 * n + 1) as f32);
        sum += term;
    }
    sum
}

fn tone(hz: u32, ms: u32, name: &str) -> i32 {
    const RATE: u32 = 48_000;
    let stream = match Stream::open(name, RATE, 1, 16) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("play: no sound service: {}", e);
            return 1;
        }
    };
    let frames = RATE as u64 * ms as u64 / 1000;
    let mut chunk = Vec::with_capacity(9600);
    for i in 0..frames {
        let ph = ((i * hz as u64) % RATE as u64) as f32 / RATE as f32;
        let x = (ph * 2.0 - 1.0) * core::f32::consts::PI;
        let s = (-sin(x) * 8192.0) as i16;
        chunk.extend_from_slice(&s.to_le_bytes());
        if chunk.len() >= 9600 {
            if stream.write(&chunk).is_err() {
                return 1;
            }
            chunk.clear();
        }
    }
    if stream.write(&chunk).is_err() {
        return 1;
    }
    0
}

fn read_all(path: &str) -> Option<Vec<u8>> {
    let fd = os::open(path, o::READ).ok()?;
    let mut out = Vec::new();
    let mut buf = [0u8; 8192];
    while let Ok(n) = os::read(fd, &mut buf) {
        if n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n]);
    }
    let _ = os::close(fd);
    Some(out)
}

fn u16_at(d: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([d[i], d[i + 1]])
}
fn u32_at(d: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]])
}

fn wav(path: &str) -> i32 {
    let Some(d) = read_all(path) else {
        eprintln!("play: cannot read {}", path);
        return 1;
    };
    if d.len() < 12 || &d[0..4] != b"RIFF" || &d[8..12] != b"WAVE" {
        eprintln!("play: {} is not a WAV file", path);
        return 1;
    }
    let (mut fmt, mut data) = (None, None);
    let mut i = 12;
    while i + 8 <= d.len() {
        let len = u32_at(&d, i + 4) as usize;
        let body = i + 8..(i + 8 + len).min(d.len());
        match &d[i..i + 4] {
            b"fmt " if len >= 16 => fmt = Some(body.start),
            b"data" => data = Some(body),
            _ => {}
        }
        i += 8 + len + (len & 1);
    }
    let (Some(f), Some(data)) = (fmt, data) else {
        eprintln!("play: {} has no sound in it", path);
        return 1;
    };
    let (format, channels, rate, bits) = (
        u16_at(&d, f),
        u16_at(&d, f + 2),
        u32_at(&d, f + 4),
        u16_at(&d, f + 14),
    );
    if format != 1 || !(1..=2).contains(&channels) || !(bits == 8 || bits == 16) {
        eprintln!("play: {}: only PCM, 8 or 16 bit, mono or stereo", path);
        return 1;
    }
    let name = path.rsplit('/').next().unwrap_or(path);
    let stream = match Stream::open(name, rate, channels, bits) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("play: no sound service: {}", e);
            return 1;
        }
    };
    for chunk in d[data].chunks(8192) {
        if stream.write(chunk).is_err() {
            return 1;
        }
    }
    0
}

fn say(text: &str) {
    libsefar::println!("[audio-test] {}", text);
}

/// The sound service's pid (its name is the package id).
fn service_pid() -> Option<u64> {
    for (_, n) in os::readdir("/proc").ok()? {
        let Ok(pid) = n.parse::<u64>() else { continue };
        if let Some(comm) = read_all(&alloc::format!("/proc/{pid}/comm"))
            && comm.starts_with(b"org.sefar.audio")
        {
            return Some(pid);
        }
    }
    None
}

/// Wait (up to 15 s) until the service takes a stream.
fn wait_service() -> bool {
    for _ in 0..150 {
        if Stream::open("probe", 48_000, 1, 16).is_ok() {
            return true;
        }
        os::sleep_ms(100);
    }
    false
}

fn selftest() -> i32 {
    if !wait_service() {
        say("FAIL: no sound service");
        return 1;
    }
    let me = "/bin/play";
    let a = os::spawn(
        me,
        &["play", "--tone", "440", "1000", "left"],
        os::INHERIT,
        os::INHERIT,
    );
    let b = os::spawn(
        me,
        &["play", "--tone", "660", "1000", "right"],
        os::INHERIT,
        os::INHERIT,
    );
    let (Ok(a), Ok(b)) = (a, b) else {
        say("FAIL: cannot start two players");
        return 1;
    };
    let _ = (os::wait(a), os::wait(b));
    // A player is done once its sound is sent; the service may still hold
    // up to a second of it (its queue and the socket's buffer).
    os::sleep_ms(2000);
    say("two programs played together");
    let Some(pid) = service_pid() else {
        say("FAIL: service not found");
        return 1;
    };
    let _ = os::kill(pid);
    say("service stopped");
    os::sleep_ms(1500);
    // Silence while it is gone, then sound again once init restarted it.
    if !wait_service() {
        say("FAIL: the service did not come back");
        return 1;
    }
    let _ = tone(440, 500, "after restart");
    os::sleep_ms(2000);
    say("played after restart");
    if let Some(d) = read_all("/proc/sefar-audio") {
        for l in String::from_utf8_lossy(&d).lines() {
            say(l);
        }
    }
    say("done");
    0
}

fn playback_counts(report: &str) -> Option<(u64, u64)> {
    if report.contains("stream: stopped") {
        return Some((0, 0));
    }
    let frames = report
        .split_once("PCM: ")?
        .1
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    let played = report
        .split_once(" ms played")?
        .0
        .split_whitespace()
        .next_back()?
        .parse()
        .ok()?;
    Some((frames, played))
}

// A non-destructive check for real machines. Keep the user's mixer
// settings and the service intact. Successful submission cannot prove
// that a physical speaker produced sound.
fn check_output() -> i32 {
    let before = read_all("/proc/sefar-audio")
        .and_then(|data| playback_counts(&String::from_utf8_lossy(&data)));
    let mixer = libsefar::audio::Control::open().and_then(|mut c| c.list());
    let result = match mixer {
        Ok(m) => {
            libsefar::println!("Mixer: {}%, muted: {}", m.master, m.muted);
            if m.master == 0 || m.muted {
                libsefar::println!("Sound is muted or at zero. Volume unchanged.");
                1
            } else {
                libsefar::println!("Playing 440 Hz for one second");
                let result = tone(440, 1000, "Output check");
                os::sleep_ms(1200);
                result
            }
        }
        Err(e) => {
            eprintln!("play: mixer unavailable: {}", e);
            1
        }
    };
    let Some(data) = read_all("/proc/sefar-audio") else {
        eprintln!("play: cannot read /proc/sefar-audio");
        return 1;
    };
    let report = String::from_utf8_lossy(&data);
    libsefar::println!("{}", report.trim_end());
    if !report.contains("stream: running") {
        return 1;
    }
    if result == 0
        && let Some(((f0, t0), (f1, t1))) = before.zip(playback_counts(&report))
    {
        let frames = f1.saturating_sub(f0);
        let ms = t1.saturating_sub(t0);
        libsefar::println!(
            "During check: {} non-silent frames, {} ms advanced",
            frames,
            ms
        );
        if frames == 0 || ms == 0 {
            return 1;
        }
    }
    result
}

fn main(args: &[&str]) -> i32 {
    match args {
        [_, flag @ ("--hdmi" | "--hdmi-basic" | "--hdmi-off")] => {
            let enable = *flag != "--hdmi-off";
            let result = if *flag == "--hdmi-basic" {
                os::audio_hdmi_basic()
            } else {
                os::audio_hdmi(enable)
            };
            match result {
                Ok(pin) if enable => {
                    libsefar::println!(
                        "HDMI mirror configured on pin {pin}. Listen for the tone on the display."
                    );
                    check_output()
                }
                Ok(_) => {
                    libsefar::println!("HDMI mirror off");
                    0
                }
                Err(e) => {
                    eprintln!("play: HDMI request failed: {:?}", e);
                    if let Some(data) = read_all("/proc/sefar-audio") {
                        libsefar::println!("{}", String::from_utf8_lossy(&data));
                    }
                    1
                }
            }
        }
        [_, "--check"] => check_output(),
        [_, "--selftest"] => selftest(),
        [_, "--tone", hz, ms, rest @ ..] => {
            let (Ok(hz), Ok(ms)) = (hz.parse(), ms.parse()) else {
                return usage();
            };
            tone(hz, ms, rest.first().copied().unwrap_or("tone"))
        }
        [_, file] if !file.starts_with('-') => wav(file),
        _ => usage(),
    }
}
