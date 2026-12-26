// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! host NAME [SERVER[:PORT]]: DNS A-record lookup.
#![no_std]
#![no_main]
use libsefar::net::{Ipv4, dns_query, host_port, parse_ip};
use libsefar::{self as os, entry, println};

entry!(main);

fn main(args: &[&str]) -> i32 {
    let Some(name) = args.get(1) else {
        os::eprintln!("usage: host NAME [SERVER[:PORT]]");
        return 2;
    };
    let (server, port) = match args.get(2).and_then(|s| host_port(s, 53)) {
        Some((h, p)) => match parse_ip(&h) {
            Some(ip) => (ip, p),
            None => {
                os::eprintln!("host: server must be an IP address");
                return 2;
            }
        },
        None => (os::netinfo().dns as u32, 53),
    };
    match dns_query(name, server, port) {
        Ok(ip) => {
            println!("{} has address {}", name, Ipv4(ip));
            0
        }
        Err(e) => {
            println!("host: {}: {}", name, e);
            1
        }
    }
}
