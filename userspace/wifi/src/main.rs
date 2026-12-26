// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! wifi: Wi-Fi status, nearby networks, and joining a WPA2 network.
//!
//!   wifi                    state, network, signal, and the recent log
//!   wifi scan               scan, then list the networks in range
//!   wifi list               the networks from the last scan
//!   wifi connect NAME       ask for the password, join, and remember it
//!   wifi disconnect         leave, and stop joining at boot
//!   wifi --auto             (init) join the remembered network at boot
//!
//! The password itself is never stored: only the 256-bit key derived from
//! it and the network name (PBKDF2, as WPA2 defines), in /disk/secrets,
//! which the kernel hides from sandboxed programs.
#![no_std]
#![no_main]
extern crate alloc;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use libsefar::{self as os, entry, print, println};

entry!(main);

const SAVED: &str = "/disk/secrets/wifi";

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect()
}

/// The remembered network: (name, key).
fn saved() -> Option<(Vec<u8>, [u8; 32])> {
    let t = os::users::read_file(SAVED)?;
    let mut w = t.split_whitespace();
    let ssid = unhex(w.next()?)?;
    let pmk = unhex(w.next()?)?.try_into().ok()?;
    Some((ssid, pmk))
}

fn list() {
    let t = os::wifi_networks().unwrap_or_default();
    if t.is_empty() {
        println!("no networks heard (yet)");
        return;
    }
    println!(
        "{:<32} {:>4} {:>8}  {}",
        "NETWORK", "CH", "SIGNAL", "SECURITY"
    );
    for l in t.lines() {
        let f: Vec<&str> = l.split('\t').collect();
        if let [ssid, _bssid, ch, rssi, sec] = f[..] {
            println!("{:<32} {:>4} {:>4} dBm  {}", ssid, ch, rssi, sec);
        }
    }
}

fn main(args: &[&str]) -> i32 {
    let status = os::wifi_status().unwrap_or_default();
    let no_card = status.starts_with("card: none");
    match args.get(1).copied() {
        None | Some("status") => {
            print!("{}", status);
            0
        }
        Some("list") => {
            list();
            0
        }
        Some("scan") => {
            if no_card {
                println!("wifi: no Wi-Fi card");
                return 1;
            }
            if let Err(e) = os::wifi_scan() {
                println!("wifi: {e}");
                return 1;
            }
            os::sleep_ms(4000);
            list();
            0
        }
        Some("connect") => {
            let Some(name) = args.get(2) else {
                println!("usage: wifi connect NAME");
                return 2;
            };
            if name.is_empty() || name.len() > 32 {
                println!("wifi: a network name has 1 to 32 bytes");
                return 2;
            }
            print!("password for \"{name}\": ");
            let Some(mut pw) = os::users::read_line(false) else {
                return 1;
            };
            println!();
            if !(8..=63).contains(&pw.len()) {
                println!("wifi: a WPA2 password has 8 to 63 characters");
                return 2;
            }
            println!("deriving the key (a few seconds)...");
            let pmk = wifi_station::crypto::pmk(pw.as_bytes(), name.as_bytes());
            // SAFETY: overwriting the password's bytes with zeros keeps it UTF-8.
            unsafe { pw.as_bytes_mut().fill(0) };
            drop(pw);
            if let Err(e) = os::wifi_connect(name.as_bytes(), &pmk) {
                println!("wifi: cannot connect: {e}");
                return 1;
            }
            let _ = os::mkdir("/disk/secrets");
            let _ = os::chmod("/disk/secrets", 0o700);
            let line = format!("{} {}\n", hex(name.as_bytes()), hex(&pmk));
            if os::users::write_file(SAVED, &line).is_ok() && os::chmod(SAVED, 0o600).is_ok() {
                println!("remembered: joined again at every start");
            } else {
                println!("wifi: could not remember it (no /disk?)");
            }
            // Report how it goes for up to 20 seconds.
            for _ in 0..40 {
                os::sleep_ms(500);
                let s = os::wifi_status().unwrap_or_default();
                let state = s
                    .lines()
                    .find_map(|l| l.strip_prefix("state: "))
                    .unwrap_or("");
                if state == "connected" {
                    println!("connected to \"{name}\"");
                    return 0;
                }
            }
            println!("not connected yet; `wifi` shows the log");
            1
        }
        Some("disconnect") => {
            let _ = os::unlink(SAVED);
            match os::wifi_disconnect() {
                Ok(_) => {
                    println!("disconnected; the network is forgotten");
                    0
                }
                Err(e) => {
                    println!("wifi: {e}");
                    1
                }
            }
        }
        Some("--auto") => {
            // The service: join the remembered network once the card is
            // ready, then stay (init restarts services that exit).
            if !no_card {
                for _ in 0..60 {
                    let s = os::wifi_status().unwrap_or_default();
                    if s.contains("card: ready") || s.contains("card: stopped") {
                        break;
                    }
                    os::sleep_ms(1000);
                }
                if let Some((ssid, pmk)) = saved() {
                    let _ = os::wifi_connect(&ssid, &pmk);
                }
            }
            loop {
                os::sleep_ms(24 * 3600 * 1000);
            }
        }
        Some(_) => {
            println!("usage: wifi [status | scan | list | connect NAME | disconnect]");
            2
        }
    }
}
