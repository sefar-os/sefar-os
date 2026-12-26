// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! ping HOST [COUNT]: ICMP echo with round-trip times.
#![no_std]
#![no_main]
use libsefar::net::{Ipv4, resolve};
use libsefar::{self as os, entry, println};

entry!(main);

fn main(args: &[&str]) -> i32 {
    let Some(host) = args.get(1) else {
        os::eprintln!("usage: ping HOST [COUNT]");
        return 2;
    };
    let count: u16 = args.get(2).and_then(|c| c.parse().ok()).unwrap_or(4);
    let ip = match resolve(host) {
        Ok(ip) => ip,
        Err(e) => {
            os::eprintln!("ping: {}: {}", host, e);
            return 2;
        }
    };
    println!("PING {} ({})", host, Ipv4(ip));
    let mut ok = 0;
    for seq in 1..=count {
        match os::ping(ip, seq, 2000) {
            Ok(us) => {
                ok += 1;
                println!(
                    "reply from {}: seq={} time={}.{:03} ms",
                    Ipv4(ip),
                    seq,
                    us / 1000,
                    us % 1000
                );
            }
            Err(e) => println!("seq={}: {}", seq, e),
        }
        if seq < count {
            os::sleep_ms(500);
        }
    }
    println!("{} sent, {} received", count, ok);
    if ok > 0 { 0 } else { 1 }
}
