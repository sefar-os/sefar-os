// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! timesync: set the clock from the network (SNTP, RFC 4330).
//!
//! Started by init. Waits for the network, asks several NTP servers, and
//! sets the clock only when at least two of them agree (one server alone
//! could lie; NTP is not authenticated). Then checks again every 6 hours.
//! Certificates (https) are checked against this clock, so a laptop whose
//! firmware clock is wrong still connects.
//!
//!   timesync                       the service (init starts it)
//!   timesync --once                one try, then exit (0 if set)
//!   timesync --once --server H[:P] trust one named server (tests)
//!
//! `time.sync no` in system.cfg turns it off; `time.servers A B C` picks
//! the servers. The service looks at the file again every ten seconds, so
//! what Settings changes there counts at once.
#![no_std]
#![no_main]
extern crate alloc;
use alloc::string::String;
use alloc::vec::Vec;
use libsefar::net::{host_port, resolve};
use libsefar::{self as os, entry, println};

entry!(main);

const DEFAULT_SERVERS: &str = "0.pool.ntp.org 1.pool.ntp.org 2.pool.ntp.org time.cloudflare.com";
/// Seconds between 1900 (NTP) and 1970 (Unix).
const NTP_UNIX: u64 = 2_208_988_800;
/// Answers within this many milliseconds of each other agree.
const AGREE_MS: i64 = 2000;

fn now_ms() -> i64 {
    let (s, us, _) = os::clock();
    s * 1000 + (us / 1000) as i64
}

/// Ask one server: how far its clock is ahead of ours (ms), counting the
/// answer as sent half a round trip before it arrived.
fn ask(host: &str) -> Option<(u32, i64)> {
    let (name, port) = host_port(host, 123)?;
    let ip = resolve(&name).ok()?;
    let fd = os::socket(os::SOCK_UDP).ok()?;
    let r = (|| {
        os::bind(fd, 0).ok()?;
        // Client request; a random transmit time, which the server must
        // echo back (so blind spoofed replies are refused).
        let mut q = [0u8; 48];
        q[0] = 0x23; // version 4, client
        let mut nonce = [0u8; 8];
        os::getrandom(&mut nonce);
        q[40..48].copy_from_slice(&nonce);
        let start = os::sysinfo().uptime_ms;
        os::send_to(fd, &q, ip, port).ok()?;
        if os::poll(&[fd], 3000).ok()? == 0 {
            return None;
        }
        let mut b = [0u8; 128];
        let (n, from, source_port) = os::recv_from(fd, &mut b).ok()?;
        let local = now_ms();
        let rtt = os::sysinfo().uptime_ms.saturating_sub(start) as i64;
        if n < 48
            || from != ip
            || source_port != port
            || b[0] & 7 != 4
            || !(1..16).contains(&b[1])
            || b[24..32] != nonce
        {
            return None;
        }
        // LI 3 = the server's clock is not synchronised.
        if b[0] >> 6 == 3 {
            return None;
        }
        let secs = u32::from_be_bytes([b[40], b[41], b[42], b[43]]) as u64;
        let frac = u32::from_be_bytes([b[44], b[45], b[46], b[47]]) as u64;
        // NTP era 0 ends in 2036; later times wrap (era 1).
        let secs = if secs < NTP_UNIX {
            secs + (1 << 32)
        } else {
            secs
        };
        let ms = ((secs - NTP_UNIX) * 1000 + ((frac * 1000) >> 32)) as i64;
        let floor = env!("SEFAR_BUILD_DAY").parse::<i64>().ok()?;
        if ms < floor {
            return None;
        }
        Some((ip, ms + rtt / 2 - local))
    })();
    let _ = os::close(fd);
    r
}

/// The agreed time (Unix ms) from `servers`, needing `need` in agreement.
fn agreed(servers: &[&str], need: usize) -> Option<i64> {
    let mut seen = alloc::collections::BTreeSet::new();
    let mut offs: Vec<i64> = servers
        .iter()
        .filter_map(|s| ask(s))
        .filter_map(|(ip, off)| seen.insert(ip).then_some(off))
        .collect();
    offs.sort();
    // The largest group within AGREE_MS of each other; its middle value.
    let mut best: Option<&[i64]> = None;
    for i in 0..offs.len() {
        let j = offs[i..]
            .iter()
            .take_while(|&&o| o - offs[i] <= AGREE_MS)
            .count();
        if best.is_none_or(|b| j > b.len()) {
            best = Some(&offs[i..i + j]);
        }
    }
    let g = best?;
    if g.len() < need {
        return None;
    }
    Some(now_ms() + g[g.len() / 2])
}

fn sync(servers: &[&str], need: usize) -> bool {
    let Some(t) = agreed(servers, need) else {
        return false;
    };
    let drift = t - now_ms();
    if drift.abs() < 1000 {
        return true; // already right
    }
    match os::set_clock(t.div_euclid(1000), (t.rem_euclid(1000) * 1000) as u32) {
        Ok(_) => {
            println!("timesync: clock corrected by {} s", drift / 1000);
            true
        }
        Err(e) => {
            println!("timesync: cannot set the clock: {}", e);
            false
        }
    }
}

// Count configured names before DNS or polling. A failed second server
// must never reduce the quorum of a multi-server configuration.
fn quorum(configured: &[&str]) -> usize {
    if configured.len() == 1 { 1 } else { 2 }
}

/// The servers system.cfg names; None: it says not to ask any.
fn servers() -> Option<String> {
    let cfg = os::users::read_file("/disk/system.cfg")
        .or_else(|| os::users::read_file("/etc/system.cfg"))
        .unwrap_or_default();
    let mut servers = String::from(DEFAULT_SERVERS);
    for line in cfg.lines() {
        let mut w = line.split('#').next().unwrap_or("").split_whitespace();
        match w.next() {
            Some("time.sync") if w.next() == Some("no") => return None,
            Some("time.servers") => servers = w.collect::<Vec<_>>().join(" "),
            _ => {}
        }
    }
    Some(servers)
}

/// Wait `ms`, or until system.cfg says something else about the time.
fn wait(ms: u64, now: &Option<String>) {
    let end = os::uptime_ms() + ms;
    while os::uptime_ms() < end && servers() == *now {
        os::sleep_ms(10_000);
    }
}

fn main(args: &[&str]) -> i32 {
    let once = args.contains(&"--once");
    let one = args
        .iter()
        .position(|a| *a == "--server")
        .and_then(|i| args.get(i + 1));
    if once {
        let Some(all) = servers() else { return 0 };
        let list: Vec<&str> = match one {
            Some(s) => alloc::vec![*s],
            None => all.split_whitespace().collect(),
        };
        let need = quorum(&list);
        return if sync(&list, need) { 0 } else { 1 };
    }
    // The service: wait for an address from DHCP (up to 2 minutes), then
    // keep the clock right.
    for _ in 0..120 {
        if os::netinfo().dhcp == 1 {
            break;
        }
        os::sleep_ms(1000);
    }
    let mut fails = 0;
    loop {
        let now = servers();
        let list: Vec<&str> = match (&now, one) {
            (None, _) => {
                wait(3600 * 1000, &now);
                fails = 0;
                continue;
            }
            (_, Some(s)) => alloc::vec![*s],
            (Some(all), _) => all.split_whitespace().collect(),
        };
        let need = quorum(&list);
        if sync(&list, need) {
            fails = 0;
            wait(6 * 3600 * 1000, &now);
        } else {
            fails += 1;
            wait(if fails < 5 { 60_000 } else { 3600 * 1000 }, &now);
        }
    }
}
