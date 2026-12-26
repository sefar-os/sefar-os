// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Inbound firewall: an allow-list for new connections from the network.
//!
//! - TCP: a SYN that would open a connection is accepted only if the port
//!   is listed in `firewall.tcp_in` (packets of existing connections are
//!   matched by the connection table and always pass; outgoing connections
//!   are never blocked).
//! - UDP: datagrams to ports in `firewall.udp_in`, plus the ephemeral range
//!   (49152-65535) used for replies to our own clients (DNS, ...).
//! - ICMP echo requests: answered if `firewall.ping` is `yes`.
//! - Traffic from our own address / 127.0.0.0/8 is never filtered.
//!
//! Dropped packets are silent (no RST), so closed and filtered ports look
//! the same to a scanner. Configure in system.cfg; `firewall off` disables.

use crate::sync::SpinLock;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};

pub struct Rules {
    pub enabled: bool,
    pub tcp_in: Vec<u16>,
    pub udp_in: Vec<u16>,
    pub ping: bool,
}

static RULES: SpinLock<Rules> = SpinLock::new(Rules {
    enabled: false,
    tcp_in: Vec::new(),
    udp_in: Vec::new(),
    ping: true,
});
pub static DROPPED: AtomicU64 = AtomicU64::new(0);

fn ports(v: Option<alloc::string::String>) -> Vec<u16> {
    v.map(|s| {
        s.split([' ', ','])
            .filter_map(|p| p.trim().parse().ok())
            .collect()
    })
    .unwrap_or_default()
}

/// Read the rules from system.cfg (defaults: on, TCP 7 and 80, ping yes).
pub fn load() {
    use crate::config::get;
    let rules = Rules {
        enabled: get("firewall").is_none_or(|v| v != "off"),
        tcp_in: get("firewall.tcp_in").map_or(alloc::vec![7, 80], |v| ports(Some(v))),
        udp_in: ports(get("firewall.udp_in")),
        ping: get("firewall.ping").is_none_or(|v| v != "no"),
    };
    crate::kprintln!(
        "[net] firewall {}: tcp in {:?}, udp in {:?}, ping {}",
        if rules.enabled { "on" } else { "off" },
        rules.tcp_in,
        rules.udp_in,
        if rules.ping { "yes" } else { "no" }
    );
    set(rules);
}

pub fn set(r: Rules) {
    *RULES.lock() = r;
}

fn local(src: u32) -> bool {
    src == super::config().ip || src >> 24 == 127
}

fn verdict(ok: bool) -> bool {
    if !ok {
        DROPPED.fetch_add(1, Ordering::Relaxed);
    }
    ok
}

/// May `src` open a TCP connection to our `port`?
pub fn tcp_in(src: u32, port: u16) -> bool {
    let r = RULES.lock();
    verdict(!r.enabled || local(src) || r.tcp_in.contains(&port))
}

/// May `src` send a UDP datagram to our `port`?
pub fn udp_in(src: u32, port: u16) -> bool {
    let r = RULES.lock();
    verdict(!r.enabled || local(src) || port >= 49152 || r.udp_in.contains(&port))
}

/// Answer ICMP echo requests from `src`?
pub fn ping_in(src: u32) -> bool {
    let r = RULES.lock();
    verdict(!r.enabled || local(src) || r.ping)
}
