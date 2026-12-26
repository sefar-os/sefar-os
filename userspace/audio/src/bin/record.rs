// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! record: write what the microphone hears to a WAV file.
//!
//! ```text
//! record SECONDS FILE.wav
//! ```
//!
//! The person is asked first, by the system's own sheet.
#![no_std]
#![no_main]
extern crate alloc;
use alloc::vec::Vec;
use libsefar::audio::Recording;
use libsefar::sys::{self as os, Errno, o};
use libsefar::{entry, eprintln, println};

entry!(main);

const RATE: u32 = 48_000;

fn main(args: &[&str]) -> i32 {
    let (Some(secs), Some(path)) = (
        args.get(1)
            .and_then(|s| s.parse::<u32>().ok())
            .filter(|s| (1..=600).contains(s)),
        args.get(2),
    ) else {
        eprintln!("usage: record SECONDS FILE.wav   (1 to 600 seconds)");
        return 2;
    };
    if !os::mic_exists() {
        eprintln!("record: this computer has no microphone the system drives");
        return 1;
    }
    let mic = match Recording::open("record: write a sound file") {
        Ok(m) => m,
        Err(Errno(13)) => {
            eprintln!("record: not allowed");
            return 1;
        }
        Err(e) => {
            eprintln!("record: the microphone does not start: {}", e);
            return 1;
        }
    };
    let bytes = secs * RATE * 2;
    let mut wav = Vec::with_capacity(bytes as usize + 44);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(bytes + 36).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&RATE.to_le_bytes());
    wav.extend_from_slice(&(RATE * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&bytes.to_le_bytes());
    let end = bytes as usize + 44;
    let mut buf = [0u8; 4096];
    while wav.len() < end {
        let room = (end - wav.len()).min(buf.len());
        match mic.read(&mut buf[..room]) {
            Ok(n) if n > 0 => wav.extend_from_slice(&buf[..n]),
            _ => {
                eprintln!("record: the recording was ended");
                return 1;
            }
        }
    }
    drop(mic);
    // How loud it was: the largest sample, and changes of sign per second
    // (twice the pitch of a pure tone).
    let samples: Vec<i32> = wav[44..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| i16::from_le_bytes(*b) as i32)
        .collect();
    let peak = samples.iter().map(|s| s.abs()).max().unwrap_or(0);
    let turns = samples
        .windows(2)
        .filter(|w| (w[0] < 0) != (w[1] < 0))
        .count();
    let Ok(fd) = os::open(path, o::WRITE | o::CREATE | o::TRUNCATE) else {
        eprintln!("record: cannot write {}", path);
        return 1;
    };
    let mut rest = &wav[..];
    while !rest.is_empty() {
        match os::write(fd, rest) {
            Ok(n) if n > 0 => rest = &rest[n..],
            _ => {
                eprintln!("record: cannot write {}", path);
                return 1;
            }
        }
    }
    let _ = os::close(fd);
    println!(
        "record: {} s in {}, loudest {} of 32767, about {} Hz",
        secs,
        path,
        peak,
        turns as u32 / 2 / secs
    );
    0
}
