// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Network counters, to find where packets are lost on real hardware
//! (`cat /proc/sefar-net`). Each layer counts what it receives, sends and
//! drops, as Linux does in `/proc/net/snmp`, `/proc/net/netstat` and the
//! drivers' statistics. Atomics: drivers count from any context.

use alloc::format;
use alloc::string::String;
use core::sync::atomic::{AtomicU64, Ordering};

pub struct Counter(AtomicU64);

impl Counter {
    pub const fn new() -> Self {
        Self(AtomicU64::new(0))
    }
    pub fn inc(&self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
    pub fn add(&self, n: u64) {
        self.0.fetch_add(n, Ordering::Relaxed);
    }
    pub fn set(&self, n: u64) {
        self.0.store(n, Ordering::Relaxed);
    }
    /// Keep the largest value seen (high-water marks).
    pub fn max(&self, n: u64) {
        self.0.fetch_max(n, Ordering::Relaxed);
    }
    pub fn get(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

// Wi-Fi card (iwn): its receive ring and transmit status.
pub static WIFI_RX_FRAMES: Counter = Counter::new();
pub static WIFI_RX_BAD: Counter = Counter::new();
pub static WIFI_RX_NO_PHY: Counter = Counter::new();
pub static WIFI_RING_MAX: Counter = Counter::new();
pub static WIFI_RING_FULL: Counter = Counter::new();
pub static WIFI_TX_DONE: Counter = Counter::new();
pub static WIFI_TX_FAIL: Counter = Counter::new();
pub static WIFI_TX_RETRIES: Counter = Counter::new();
pub static WIFI_BEACON_MISSED: Counter = Counter::new();
// Wi-Fi station (crates/wifi): decryption and replay checks.
pub static WIFI_DECRYPT_FAIL: Counter = Counter::new();
pub static WIFI_REPLAY: Counter = Counter::new();
pub static WIFI_DELIVERED: Counter = Counter::new();
// Queues between the Wi-Fi thread and the network stack.
pub static WIFI_RXQ_DROP: Counter = Counter::new();
pub static WIFI_TXQ_FULL: Counter = Counter::new();
// IP.
pub static IP_RX: Counter = Counter::new();
pub static IP_TX: Counter = Counter::new();
pub static IP_BAD: Counter = Counter::new();
pub static IP_FRAGMENTS: Counter = Counter::new();
// UDP and DNS (queries to port 53, answers from it).
pub static UDP_QUEUE_DROP: Counter = Counter::new();
pub static DNS_QUERIES: Counter = Counter::new();
pub static DNS_REPLIES: Counter = Counter::new();
// TCP.
pub static TCP_CONNECTS: Counter = Counter::new();
pub static TCP_SEG_IN: Counter = Counter::new();
pub static TCP_SEG_OUT: Counter = Counter::new();
pub static TCP_BAD_CHECKSUM: Counter = Counter::new();
pub static TCP_OUT_OF_ORDER: Counter = Counter::new();
pub static TCP_DUPLICATE: Counter = Counter::new();
pub static TCP_EARLY_DROPPED: Counter = Counter::new();
pub static TCP_RETRANSMITS: Counter = Counter::new();
pub static TCP_TIMEOUTS: Counter = Counter::new();
pub static TCP_RESETS_IN: Counter = Counter::new();
pub static TCP_WINDOW_FULL: Counter = Counter::new();

/// The text of `/proc/sefar-net`.
pub fn report() -> String {
    let c = |x: &Counter| x.get();
    let mut s = String::new();
    s += &format!(
        "wifi card: rx {}  bad (CRC) {}  no-phy {}  ring max {}/64  ring full {}\n",
        c(&WIFI_RX_FRAMES),
        c(&WIFI_RX_BAD),
        c(&WIFI_RX_NO_PHY),
        c(&WIFI_RING_MAX),
        c(&WIFI_RING_FULL)
    );
    s += &format!(
        "wifi card: tx {}  tx failed {}  tx retries {}  beacons missed {}\n",
        c(&WIFI_TX_DONE),
        c(&WIFI_TX_FAIL),
        c(&WIFI_TX_RETRIES),
        c(&WIFI_BEACON_MISSED)
    );
    s += &format!(
        "wifi link: delivered {}  decrypt failed {}  replay dropped {}  rx queue dropped {}  tx queue full {}\n",
        c(&WIFI_DELIVERED),
        c(&WIFI_DECRYPT_FAIL),
        c(&WIFI_REPLAY),
        c(&WIFI_RXQ_DROP),
        c(&WIFI_TXQ_FULL)
    );
    s += &format!(
        "ip: rx {}  tx {}  bad {}  fragments {}\n",
        c(&IP_RX),
        c(&IP_TX),
        c(&IP_BAD),
        c(&IP_FRAGMENTS)
    );
    s += &format!(
        "udp: queue dropped {}   dns: queries {}  replies {}\n",
        c(&UDP_QUEUE_DROP),
        c(&DNS_QUERIES),
        c(&DNS_REPLIES)
    );
    s += &format!(
        "tcp: connects {}  in {}  out {}  bad checksum {}  resets in {}\n",
        c(&TCP_CONNECTS),
        c(&TCP_SEG_IN),
        c(&TCP_SEG_OUT),
        c(&TCP_BAD_CHECKSUM),
        c(&TCP_RESETS_IN)
    );
    s += &format!(
        "tcp: out of order {}  duplicate {}  early dropped {}  retransmits {}  timeouts {}  window full {}\n",
        c(&TCP_OUT_OF_ORDER),
        c(&TCP_DUPLICATE),
        c(&TCP_EARLY_DROPPED),
        c(&TCP_RETRANSMITS),
        c(&TCP_TIMEOUTS),
        c(&TCP_WINDOW_FULL)
    );
    let conns = super::with(|st| Ok(st.tcp.summary())).unwrap_or_default();
    if !conns.is_empty() {
        s += "tcp connections:\n";
        s += &conns;
    }
    s
}
