// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! ifconfig: show the network configuration and counters.
#![no_std]
#![no_main]
use libsefar::net::Ipv4;
use libsefar::{self as os, entry, println};

entry!(main);

fn main(_args: &[&str]) -> i32 {
    let n = os::netinfo();
    if n.up == 0 {
        println!("no network device");
        return 1;
    }
    let m = n.mac.to_be_bytes();
    println!(
        "eth0  virtio-net  MAC {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
        m[2], m[3], m[4], m[5], m[6], m[7]
    );
    println!(
        "      inet {}  netmask {}",
        Ipv4(n.ip as u32),
        Ipv4(n.mask as u32)
    );
    println!(
        "      gateway {}  dns {}",
        Ipv4(n.gateway as u32),
        Ipv4(n.dns as u32)
    );
    println!(
        "      rx {} frames  tx {} frames  dropped {}",
        n.rx_frames, n.tx_frames, n.rx_dropped
    );
    0
}
