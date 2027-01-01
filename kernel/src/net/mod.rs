// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! IPv4 network stack: Ethernet, ARP, IPv4, ICMP echo, UDP and TCP.
//!
//! Static configuration matching QEMU user networking (10.0.2.0/24).
//! A kernel thread polls the device every timer tick; syscalls take the
//! stack lock briefly and sleep while they wait. No IP fragmentation, no
//! IP options, no IPv6.

pub mod counters;
pub mod dhcp;
pub mod firewall;
pub mod socket;
pub mod tcp;
pub mod wifi;

use crate::drivers::virtio_net::NetDevice;
use crate::errno::{Errno, KResult};
use crate::sync::Mutex;
use alloc::collections::{BTreeMap, VecDeque};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};

pub const ETH_ARP: u16 = 0x0806;
pub const ETH_IPV4: u16 = 0x0800;
pub const PROTO_ICMP: u8 = 1;
pub const PROTO_TCP: u8 = 6;
pub const PROTO_UDP: u8 = 17;
pub(crate) const BROADCAST: [u8; 6] = [0xff; 6];
const UDP_QUEUE: usize = 64;

pub const fn ip(a: u8, b: u8, c: u8, d: u8) -> u32 {
    (a as u32) << 24 | (b as u32) << 16 | (c as u32) << 8 | d as u32
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    pub ip: u32,
    pub mask: u32,
    pub gateway: u32,
    pub dns: u32,
}

/// QEMU "user" networking defaults (used if system.cfg sets nothing).
const DEFAULT: Config = Config {
    ip: ip(10, 0, 2, 15),
    mask: ip(255, 255, 255, 0),
    gateway: ip(10, 0, 2, 2),
    dns: ip(10, 0, 2, 3),
};

/// Current interface configuration (set by DHCP or the static settings).
static CONF: crate::sync::SpinLock<Config> = crate::sync::SpinLock::new(DEFAULT);

pub fn config() -> Config {
    *CONF.lock()
}

pub(crate) fn set_config(c: Config) {
    *CONF.lock() = c;
}

fn cfg_ip(key: &str) -> Option<u32> {
    let v = crate::config::get(key)?;
    let mut n = 0u32;
    let mut parts = 0;
    for p in v.split('.') {
        n = n << 8 | p.trim().parse::<u8>().ok()? as u32;
        parts += 1;
    }
    (parts == 4).then_some(n)
}

/// Static settings from system.cfg (each falls back to the default).
pub fn static_config() -> Config {
    Config {
        ip: cfg_ip("net.address").unwrap_or(DEFAULT.ip),
        mask: cfg_ip("net.netmask").unwrap_or(DEFAULT.mask),
        gateway: cfg_ip("net.gateway").unwrap_or(DEFAULT.gateway),
        dns: cfg_ip("net.dns").unwrap_or(DEFAULT.dns),
    }
}

#[derive(Default, Clone, Copy)]
pub struct Stats {
    pub rx_frames: u64,
    pub tx_frames: u64,
    pub rx_dropped: u64,
}

const ARP_LIFETIME_US: u64 = 60_000_000;
/// How long a neighbour has to answer our question.
const ARP_WAIT_US: u64 = 2_000_000;
/// Packets kept while their neighbour is being asked for, of all neighbours
/// together (48 KiB at most): the oldest goes first.
const MAX_HELD: usize = 32;

/// A packet whose next hop has not answered yet (RFC 1122, 2.3.2.2).
struct Held {
    hop: u32,
    until: u64,
    packet: Vec<u8>,
}

#[derive(Clone, Copy)]
struct Neighbour {
    mac: [u8; 6],
    expires: u64,
}

pub struct Stack {
    dev: Arc<dyn NetDevice>,
    pub mac: [u8; 6],
    arp: BTreeMap<u32, Neighbour>,
    arp_pending: BTreeMap<u32, u64>,
    held: VecDeque<Held>,
    ip_id: u16,
    /// (id, seq) -> time (us) when the echo reply arrived.
    pings: BTreeMap<(u16, u16), Option<u64>>,
    udp: BTreeMap<u16, VecDeque<(u32, u16, Vec<u8>)>>,
    pub tcp: tcp::Tcp,
    pub dhcp: Option<dhcp::Dhcp>,
    /// The cable, as the driver last saw it (None: the driver cannot tell).
    pub link: Option<bool>,
    /// The device's network (Wi-Fi: which connection) when last seen.
    pub network: u64,
    /// Packets addressed to ourselves, handled on the next poll.
    loopback: VecDeque<Vec<u8>>,
    next_port: u16,
    pub stats: Stats,
}

static STACK: Mutex<Option<Stack>> = Mutex::new(None);

/// What `NETINFO` tells, as `poll` last left it: the desktop asks each
/// second and must not wait for the stack.
#[derive(Clone, Copy)]
pub struct Info {
    pub mac: [u8; 6],
    pub stats: Stats,
    pub link: Option<bool>,
    /// The address came from a DHCP server.
    pub bound: bool,
}
static INFO: crate::sync::SpinLock<Option<Info>> = crate::sync::SpinLock::new(None);

/// None: there is no network.
pub fn info() -> Option<Info> {
    *INFO.lock()
}
/// netd sleeps here; the device interrupt (or a local packet) wakes it.
static NETD: crate::sched::WaitQueue = crate::sched::WaitQueue::new();
/// Threads waiting for socket progress; woken after every poll that did work.
static EVENTS: crate::sched::WaitQueue = crate::sched::WaitQueue::new();

/// Number of device interrupts received (diagnostics).
pub static IRQS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// Device interrupt: wake netd (runs in interrupt context, takes no Mutex).
pub fn on_interrupt() {
    IRQS.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
    NETD.wake_all();
}

/// Wait for network activity (or at most `max_ticks`). Used by blocking
/// socket calls instead of a fixed sleep.
pub fn wait_event(max_ticks: u64) {
    EVENTS.wait(max_ticks);
}

/// Run `f` with the stack locked; `ENETUNREACH` if there is no network.
pub fn with<R>(f: impl FnOnce(&mut Stack) -> KResult<R>) -> KResult<R> {
    let mut g = STACK.lock();
    f(g.as_mut().ok_or(Errno::NetUnreach)?)
}

pub fn available() -> bool {
    STACK.lock().is_some()
}

/// No network card: the stack runs for loopback only (127.0.0.1), and
/// anything else is unreachable.
struct NoDevice;

impl NetDevice for NoDevice {
    fn mac(&self) -> [u8; 6] {
        [0x02, 0, 0, 0, 0, 1]
    }
    fn send(&self, _frame: &[u8]) -> KResult<()> {
        Err(Errno::NetUnreach)
    }
    fn recv(&self) -> Option<Vec<u8>> {
        None
    }
}

/// Start the stack without a network card, so programs can still talk to
/// each other over 127.0.0.1 (as on Linux, where `lo` always exists).
pub fn init_loopback_only() {
    start(Arc::new(NoDevice), false);
    set_config(Config {
        ip: ip(127, 0, 0, 1),
        mask: ip(255, 0, 0, 0),
        gateway: 0,
        dns: 0,
    });
    crate::kprintln!("[net] no network card: loopback only");
}

pub fn init(dev: Arc<dyn NetDevice>) {
    start(dev, true);
}

fn new_stack(dev: Arc<dyn NetDevice>) -> Stack {
    let mac = dev.mac();
    let network = dev.network_id();
    Stack {
        dev,
        mac,
        arp: BTreeMap::new(),
        arp_pending: BTreeMap::new(),
        held: VecDeque::new(),
        ip_id: 1,
        pings: BTreeMap::new(),
        udp: BTreeMap::new(),
        tcp: tcp::Tcp::new(),
        dhcp: None,
        link: None,
        network,
        loopback: VecDeque::new(),
        next_port: 49152 + (crate::random::u32() % 16384) as u16, // random start
        stats: Stats::default(),
    }
}

fn start(dev: Arc<dyn NetDevice>, configure: bool) {
    *STACK.lock() = Some(new_stack(dev));
    firewall::load();
    CARD.store(configure, Ordering::Relaxed);
    reconfigure(); // loopback only: the caller sets the address
    crate::sched::spawn("netd", || {
        loop {
            if poll() {
                EVENTS.wake_all();
                // Sockets in epoll and poll sets may be ready now.
                crate::sched::io_event();
            }
            // Woken at once by the device interrupt or a local packet; the
            // 1-tick timeout drives TCP timers (and polling without MSI-X).
            NETD.wait(1);
        }
    });
}

/// There is a network card to give an address to.
static CARD: AtomicBool = AtomicBool::new(false);

fn hostname() -> alloc::string::String {
    crate::config::get("hostname").unwrap_or_else(|| "sefar".into())
}

/// Another name for this computer: told to the DHCP server when the
/// address is asked for next.
pub fn rename() {
    let _ = with(|s| {
        if let Some(d) = s.dhcp.as_mut() {
            d.hostname = hostname();
        }
        Ok(())
    });
}

/// Take the address as system.cfg says: net.mode dhcp (default) or static.
pub fn reconfigure() {
    if !CARD.load(Ordering::Relaxed) {
        return;
    }
    let dhcp = crate::config::get("net.mode").is_none_or(|m| m != "static");
    if dhcp {
        set_config(Config {
            ip: 0,
            ..static_config()
        }); // no address until leased
        with(|s| {
            s.arp.clear();
            s.arp_pending.clear();
            s.dhcp = Some(dhcp::Dhcp::new(hostname()));
            Ok(())
        })
        .ok();
        crate::kprintln!("[net] DHCP: asking for an address");
    } else {
        let c = static_config();
        // Under the stack's lock: an answer to DHCP that comes now is late.
        with(|s| {
            s.arp.clear();
            s.arp_pending.clear();
            s.dhcp = None;
            set_config(c);
            Ok(())
        })
        .ok();
        crate::kprintln!(
            "[net] static {} / {} via gateway {}, DNS {}",
            Ip(c.ip),
            Ip(c.mask),
            Ip(c.gateway),
            Ip(c.dns)
        );
    }
}

/// Process received frames and protocol timers. Returns whether any packet
/// was handled.
pub fn poll() -> bool {
    let mut g = STACK.lock();
    let Some(s) = g.as_mut() else { return false };
    let mut work = false;
    for _ in 0..256 {
        let Some(frame) = s.dev.recv() else { break };
        s.stats.rx_frames += 1;
        s.handle_frame(&frame);
        work = true;
    }
    for _ in 0..256 {
        let Some(pkt) = s.loopback.pop_front() else {
            break;
        };
        s.handle_ip([0; 6], &pkt);
        work = true;
    }
    let now = crate::time::ticks();
    s.tcp_timers(now);
    s.dhcp_timer(now);
    let bound = |d: &dhcp::Dhcp| matches!(d.state, dhcp::State::Bound { .. });
    *INFO.lock() = Some(Info {
        mac: s.mac,
        stats: s.stats,
        link: s.link,
        bound: s.dhcp.as_ref().is_some_and(bound),
    });
    work
}

pub struct Ip(pub u32);

impl core::fmt::Display for Ip {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        let b = self.0.to_be_bytes();
        write!(f, "{}.{}.{}.{}", b[0], b[1], b[2], b[3])
    }
}

pub fn be16(b: &[u8], o: usize) -> u16 {
    u16::from_be_bytes([b[o], b[o + 1]])
}
pub fn be32(b: &[u8], o: usize) -> u32 {
    u32::from_be_bytes(b[o..o + 4].try_into().unwrap())
}

/// Internet checksum (RFC 1071) over `data`, starting from `sum`.
pub fn checksum(data: &[u8], mut sum: u32) -> u16 {
    let (pairs, rest) = data.as_chunks::<2>();
    for c in pairs {
        sum += u16::from_be_bytes(*c) as u32;
    }
    if let [last] = rest {
        sum += (*last as u32) << 8;
    }
    while sum >> 16 != 0 {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    !(sum as u16)
}

/// Partial sum of the TCP/UDP pseudo-header.
pub fn pseudo_sum(src: u32, dst: u32, proto: u8, len: usize) -> u32 {
    (src >> 16) + (src & 0xFFFF) + (dst >> 16) + (dst & 0xFFFF) + proto as u32 + len as u32
}

impl Stack {
    pub(crate) fn send_frame(
        &mut self,
        dst: [u8; 6],
        ethertype: u16,
        payload: &[u8],
    ) -> KResult<()> {
        let mut f = Vec::with_capacity(14 + payload.len());
        f.extend_from_slice(&dst);
        f.extend_from_slice(&self.mac);
        f.extend_from_slice(&ethertype.to_be_bytes());
        f.extend_from_slice(payload);
        while f.len() < 60 {
            f.push(0); // Ethernet minimum frame size
        }
        self.stats.tx_frames += 1;
        self.dev.send(&f)
    }

    fn next_hop(&self, dst: u32) -> u32 {
        if dst & config().mask == config().ip & config().mask {
            dst
        } else {
            config().gateway
        }
    }

    fn neighbour(&self, ip: u32, now: u64) -> Option<[u8; 6]> {
        self.arp.get(&ip).filter(|n| now < n.expires).map(|n| n.mac)
    }

    fn send_arp(&mut self, op: u16, target_mac: [u8; 6], target_ip: u32) -> KResult<()> {
        let mut p = Vec::with_capacity(28);
        p.extend_from_slice(&[0, 1, 8, 0, 6, 4]); // Ethernet / IPv4
        p.extend_from_slice(&op.to_be_bytes());
        p.extend_from_slice(&self.mac);
        p.extend_from_slice(&config().ip.to_be_bytes());
        p.extend_from_slice(&target_mac);
        p.extend_from_slice(&target_ip.to_be_bytes());
        let dst = if op == 1 { BROADCAST } else { target_mac };
        self.send_frame(dst, ETH_ARP, &p)?;
        if op == 1 {
            let now = crate::time::now_us();
            self.arp_pending.retain(|_, until| *until >= now);
            if self.arp_pending.len() >= 128
                && !self.arp_pending.contains_key(&target_ip)
                && let Some((&oldest, _)) = self.arp_pending.iter().min_by_key(|(_, until)| **until)
            {
                self.arp_pending.remove(&oldest);
            }
            self.arp_pending
                .insert(target_ip, now.saturating_add(ARP_WAIT_US));
        }
        Ok(())
    }

    /// Forget who the neighbours are, and what waits for them.
    fn forget_neighbours(&mut self) {
        self.arp.clear();
        self.arp_pending.clear();
        self.held.clear();
    }

    /// Send an IPv4 packet. If the next hop's MAC is unknown, it is asked for
    /// and the packet goes out when the answer comes (`handle_arp`).
    pub fn send_ip(&mut self, dst: u32, proto: u8, payload: &[u8]) -> KResult<()> {
        if payload.len() > crate::drivers::virtio_net::MTU - 20 {
            return Err(Errno::Inval);
        }
        counters::IP_TX.inc();
        let loopback = dst == config().ip || dst >> 24 == 127;
        let hop = self.next_hop(dst);
        let mac = if loopback {
            Some(self.mac)
        } else {
            let now = crate::time::now_us();
            let cached = self.arp.get(&hop).copied().filter(|n| now < n.expires);
            // Refresh a busy route before it expires. Never extend its life
            // just because it was used, and never probe on every packet.
            if cached.is_some_and(|n| n.expires - now < 10_000_000)
                && self.arp_pending.get(&hop).is_none_or(|until| *until < now)
            {
                let _ = self.send_arp(1, [0; 6], hop);
            }
            cached.map(|n| n.mac)
        };
        let mut h = [0u8; 20];
        h[0] = 0x45;
        h[2..4].copy_from_slice(&((20 + payload.len()) as u16).to_be_bytes());
        h[4..6].copy_from_slice(&self.ip_id.to_be_bytes());
        self.ip_id = self.ip_id.wrapping_add(1);
        h[6] = 0x40; // don't fragment
        h[8] = 64; // TTL
        h[9] = proto;
        h[12..16].copy_from_slice(&config().ip.to_be_bytes());
        // 127.x.x.x is delivered to our own address.
        let dst = if dst >> 24 == 127 { config().ip } else { dst };
        h[16..20].copy_from_slice(&dst.to_be_bytes());
        let c = checksum(&h, 0);
        h[10..12].copy_from_slice(&c.to_be_bytes());
        let mut pkt = Vec::with_capacity(20 + payload.len());
        pkt.extend_from_slice(&h);
        pkt.extend_from_slice(payload);
        if loopback {
            self.loopback.push_back(pkt);
            NETD.wake_all();
            return Ok(());
        }
        let Some(mac) = mac else {
            self.send_arp(1, [0; 6], hop)?;
            if self.held.len() >= MAX_HELD {
                self.held.pop_front();
            }
            self.held.push_back(Held {
                hop,
                until: crate::time::now_us().saturating_add(ARP_WAIT_US),
                packet: pkt,
            });
            return Ok(());
        };
        self.send_frame(mac, ETH_IPV4, &pkt)
    }

    pub(crate) fn handle_frame(&mut self, f: &[u8]) {
        if f.len() < 14 {
            self.stats.rx_dropped += 1;
            return;
        }
        let dst: [u8; 6] = f[0..6].try_into().unwrap();
        if dst != self.mac && dst != BROADCAST {
            return;
        }
        let src_mac: [u8; 6] = f[6..12].try_into().unwrap();
        match be16(f, 12) {
            ETH_ARP => self.handle_arp(src_mac, &f[14..]),
            ETH_IPV4 => self.handle_ip(src_mac, &f[14..]),
            _ => {}
        }
    }

    fn handle_arp(&mut self, src_mac: [u8; 6], p: &[u8]) {
        if p.len() < 28 || be16(p, 0) != 1 || be16(p, 2) != ETH_IPV4 || p[4] != 6 || p[5] != 4 {
            return;
        }
        let op = be16(p, 6);
        let sha: [u8; 6] = p[8..14].try_into().unwrap();
        let spa = be32(p, 14);
        let tpa = be32(p, 24);
        let cfg = config();
        if tpa != cfg.ip || sha != src_mac || sha[0] & 1 != 0 || sha == [0; 6] {
            return;
        }
        let now = crate::time::now_us();
        let local = cfg.ip != 0
            && spa != 0
            && spa != cfg.ip
            && spa & cfg.mask == cfg.ip & cfg.mask
            && spa | cfg.mask != u32::MAX;
        if op == 2
            && p[18..24] == self.mac
            && local
            && self
                .arp_pending
                .remove(&spa)
                .is_some_and(|until| until >= crate::time::now_us())
        {
            if self.arp.len() >= 256
                && !self.arp.contains_key(&spa)
                && let Some(victim) = self
                    .arp
                    .iter()
                    .filter(|(ip, _)| **ip != cfg.gateway)
                    .min_by_key(|(_, n)| n.expires)
                    .map(|(&ip, _)| ip)
            {
                self.arp.remove(&victim);
            }
            self.arp.insert(
                spa,
                Neighbour {
                    mac: sha,
                    expires: now.saturating_add(ARP_LIFETIME_US),
                },
            );
            for h in core::mem::take(&mut self.held) {
                if h.hop != spa {
                    self.held.push_back(h);
                } else if now < h.until && h.packet[12..16] == cfg.ip.to_be_bytes() {
                    let _ = self.send_frame(sha, ETH_IPV4, &h.packet);
                }
            }
        }
        if op == 1 {
            let _ = self.send_arp(2, sha, spa);
            // Resolve in parallel with the peer, before the first data packet.
            // A request alone cannot install or replace a neighbour.
            if local
                && self.neighbour(spa, now).is_none()
                && self.arp_pending.get(&spa).is_none_or(|until| *until < now)
            {
                let _ = self.send_arp(1, [0; 6], spa);
            }
        }
    }

    fn handle_ip(&mut self, _src_mac: [u8; 6], p: &[u8]) {
        if p.len() < 20 || p[0] >> 4 != 4 {
            return;
        }
        let ihl = (p[0] & 0xF) as usize * 4;
        let total = be16(p, 2) as usize;
        if ihl < 20 || total < ihl || total > p.len() || checksum(&p[..ihl], 0) != 0 {
            self.stats.rx_dropped += 1;
            counters::IP_BAD.inc();
            return;
        }
        let frag = be16(p, 6);
        if frag & 0x3FFF != 0 {
            self.stats.rx_dropped += 1; // fragments are not supported
            counters::IP_FRAGMENTS.inc();
            return;
        }
        let dst = be32(p, 16);
        let mine = dst == config().ip && dst != 0;
        let dhcp_reply = p[9] == PROTO_UDP
            && self.dhcp_listening()
            && total >= ihl + 4
            && be16(p, ihl + 2) == 68;
        if !mine && !dhcp_reply {
            return;
        }
        if dhcp_reply && !mine {
            let body = &p[ihl..total];
            if body.len() > 8 {
                self.dhcp_receive(&body[8..]);
            }
            return;
        }
        let src = be32(p, 12);
        let body = &p[ihl..total];
        counters::IP_RX.inc();
        match p[9] {
            PROTO_ICMP => self.handle_icmp(src, body),
            PROTO_UDP => self.handle_udp(src, body),
            PROTO_TCP => self.handle_tcp(src, body),
            _ => {}
        }
    }

    fn handle_icmp(&mut self, src: u32, b: &[u8]) {
        if b.len() < 8 || checksum(b, 0) != 0 {
            return;
        }
        match b[0] {
            8 if !firewall::ping_in(src) => {}
            8 => {
                // Echo request: reply with the same id, seq and data.
                let mut r = b.to_vec();
                r[0] = 0;
                r[2..4].fill(0);
                let c = checksum(&r, 0);
                r[2..4].copy_from_slice(&c.to_be_bytes());
                let _ = self.send_ip(src, PROTO_ICMP, &r);
            }
            0 => {
                let key = (be16(b, 4), be16(b, 6));
                if let Some(slot) = self.pings.get_mut(&key) {
                    *slot = Some(crate::time::now_us());
                }
            }
            _ => {}
        }
    }

    fn handle_udp(&mut self, src: u32, b: &[u8]) {
        if b.len() < 8 {
            return;
        }
        let len = be16(b, 4) as usize;
        if len < 8 || len > b.len() {
            return;
        }
        let csum = be16(b, 6);
        if csum != 0 && checksum(&b[..len], pseudo_sum(src, config().ip, PROTO_UDP, len)) != 0 {
            self.stats.rx_dropped += 1;
            return;
        }
        let (sport, dport) = (be16(b, 0), be16(b, 2));
        if sport == 53 {
            counters::DNS_REPLIES.inc();
        }
        if dport == 68 && self.dhcp.is_some() {
            self.dhcp_receive(&b[8..len]);
            return;
        }
        if !firewall::udp_in(src, dport) {
            return;
        }
        if let Some(q) = self.udp.get_mut(&dport) {
            if q.len() >= UDP_QUEUE {
                q.pop_front();
                counters::UDP_QUEUE_DROP.inc();
            }
            q.push_back((src, sport, b[8..len].to_vec()));
        }
    }

    /// Is TCP port `p` listened on or used by a connection?
    pub fn port_in_use_tcp(&self, p: u16) -> bool {
        self.tcp.port_in_use(p)
    }

    pub fn ephemeral_port(&mut self) -> u16 {
        loop {
            let p = self.next_port;
            self.next_port = if p == 65535 { 49152 } else { p + 1 };
            if !self.udp.contains_key(&p) && !self.tcp.port_in_use(p) {
                return p;
            }
        }
    }

    pub fn udp_bind(&mut self, port: u16) -> KResult<u16> {
        let port = if port == 0 {
            self.ephemeral_port()
        } else {
            port
        };
        if self.udp.contains_key(&port) {
            return Err(Errno::AddrInUse);
        }
        self.udp.insert(port, VecDeque::new());
        Ok(port)
    }

    pub fn udp_in_use(&self, port: u16) -> bool {
        self.udp.contains_key(&port)
    }

    pub fn udp_unbind(&mut self, port: u16) {
        self.udp.remove(&port);
    }

    pub fn udp_send(&mut self, sport: u16, dst: u32, dport: u16, data: &[u8]) -> KResult<()> {
        if dport == 53 {
            counters::DNS_QUERIES.inc();
        }
        let len = 8 + data.len();
        let mut u = Vec::with_capacity(len);
        u.extend_from_slice(&sport.to_be_bytes());
        u.extend_from_slice(&dport.to_be_bytes());
        u.extend_from_slice(&(len as u16).to_be_bytes());
        u.extend_from_slice(&[0, 0]);
        u.extend_from_slice(data);
        // 127.x.x.x goes out addressed to ourselves (see `send_ip`): the
        // checksum must cover the address the receiver sees.
        let wire_dst = if dst >> 24 == 127 { config().ip } else { dst };
        let c = checksum(&u, pseudo_sum(config().ip, wire_dst, PROTO_UDP, len));
        u[6..8].copy_from_slice(&(if c == 0 { 0xFFFF } else { c }).to_be_bytes());
        self.send_ip(dst, PROTO_UDP, &u)
    }

    /// Has a datagram arrived for `port`?
    pub fn udp_pending(&self, port: u16) -> bool {
        self.udp.get(&port).is_some_and(|q| !q.is_empty())
    }

    pub fn udp_recv(&mut self, port: u16) -> Option<(u32, u16, Vec<u8>)> {
        self.udp.get_mut(&port)?.pop_front()
    }

    pub fn arp_known(&self, ip: u32) -> bool {
        ip == config().ip
            || ip >> 24 == 127
            || self
                .neighbour(self.next_hop(ip), crate::time::now_us())
                .is_some()
    }

    pub fn arp_request(&mut self, ip: u32) {
        let hop = self.next_hop(ip);
        let _ = self.send_arp(1, [0; 6], hop);
    }
}

/// Make sure the next hop for `dst` is in the ARP cache (waits up to 1 s).
pub fn resolve(dst: u32) -> KResult<()> {
    for attempt in 0..100 {
        let known = with(|s| {
            if s.arp_known(dst) {
                return Ok(true);
            }
            if attempt % 25 == 0 {
                s.arp_request(dst);
            }
            Ok(false)
        })?;
        if known {
            return Ok(());
        }
        crate::process::check_interrupt()?;
        wait_event(1);
    }
    Err(Errno::HostUnreach)
}

/// Send an ICMP echo request and wait for the reply; returns the round-trip
/// time in microseconds.
pub fn ping(dst: u32, id: u16, seq: u16, timeout_ms: u64) -> KResult<u64> {
    resolve(dst)?;
    let start = crate::time::ticks();
    let start_us = crate::time::now_us();
    with(|s| {
        let mut m = Vec::with_capacity(40);
        m.extend_from_slice(&[8, 0, 0, 0]);
        m.extend_from_slice(&id.to_be_bytes());
        m.extend_from_slice(&seq.to_be_bytes());
        m.extend_from_slice(b"Sefar OS ping payload 0123456789ab");
        let c = checksum(&m, 0);
        m[2..4].copy_from_slice(&c.to_be_bytes());
        s.pings.insert((id, seq), None);
        s.send_ip(dst, PROTO_ICMP, &m)
    })?;
    let deadline = start + timeout_ms.div_ceil(10);
    loop {
        let got = with(|s| Ok(s.pings.get(&(id, seq)).copied().flatten()))?;
        if let Some(t) = got {
            with(|s| Ok(s.pings.remove(&(id, seq))))?;
            return Ok(t.saturating_sub(start_us));
        }
        if crate::time::ticks() >= deadline {
            with(|s| Ok(s.pings.remove(&(id, seq))))?;
            return Err(Errno::TimedOut);
        }
        crate::process::check_interrupt()?;
        wait_event(1);
    }
}

/// Feed a raw Ethernet frame to the stack as if it had been received
/// (tests: packets "from the network" without an external peer).
#[cfg(feature = "ktest")]
pub fn test_neighbours() {
    static SENT: crate::sync::SpinLock<Vec<Vec<u8>>> = crate::sync::SpinLock::new(Vec::new());
    struct TestNic;
    impl NetDevice for TestNic {
        fn mac(&self) -> [u8; 6] {
            [2, 0, 0, 0, 0, 1]
        }
        fn send(&self, f: &[u8]) -> KResult<()> {
            SENT.lock().push(f.to_vec());
            Ok(())
        }
        fn recv(&self) -> Option<Vec<u8>> {
            None
        }
        fn link(&self) -> Option<bool> {
            Some(true)
        }
    }
    let mut s = new_stack(Arc::new(TestNic));
    let ours = config().ip;
    let peer = ours ^ 2;
    let mac = [2, 0, 0, 0, 0, 2];
    let mut a = [0u8; 28];
    a[..8].copy_from_slice(&[0, 1, 8, 0, 6, 4, 0, 1]);
    a[8..14].copy_from_slice(&mac);
    a[14..18].copy_from_slice(&peer.to_be_bytes());
    a[24..].copy_from_slice(&ours.to_be_bytes());
    s.handle_arp(mac, &a);
    assert_eq!(s.stats.tx_frames, 2);
    assert!(s.arp_pending.contains_key(&peer) && !s.arp.contains_key(&peer));
    a[7] = 2;
    a[18..24].copy_from_slice(&s.mac);
    s.handle_arp(mac, &a);
    let expiry = s.arp[&peer].expires;
    assert_eq!(s.neighbour(peer, expiry - 1), Some(mac));
    assert_eq!(s.neighbour(peer, expiry), None);

    // What is said to a neighbour not known (any more) waits for the answer
    // and goes out once, to the address that answered.
    let say = |s: &mut Stack, to: u32, text: &[u8]| s.send_ip(to, PROTO_UDP, text);
    s.arp.clear();
    let other = ours ^ 3;
    SENT.lock().clear();
    say(&mut s, peer, b"first").unwrap();
    say(&mut s, other, b"not theirs").unwrap();
    say(&mut s, peer, b"second").unwrap();
    assert!(SENT.lock().iter().all(|f| be16(f, 12) == ETH_ARP));
    SENT.lock().clear();
    s.handle_arp(mac, &a);
    s.handle_arp(mac, &a); // an answer nobody asked for
    let sent = core::mem::take(&mut *SENT.lock());
    assert_eq!(sent.len(), 2);
    for (f, text) in sent.iter().zip([&b"first"[..], b"second"]) {
        assert!(f[..6] == mac && be16(f, 12) == ETH_IPV4 && f[34..].starts_with(text));
        assert_eq!(be32(f, 30), peer);
    }
    assert_eq!(s.held.len(), 1);
    // Too late, or our own address is another by now: it does not go out.
    for spoil in [0, 1] {
        s.arp.clear();
        say(&mut s, peer, b"late").unwrap();
        let h = s.held.back_mut().unwrap();
        if spoil == 0 {
            h.until = 0;
        } else {
            h.packet[15] ^= 1;
        }
        SENT.lock().clear();
        s.handle_arp(mac, &a);
        assert!(SENT.lock().is_empty() && s.held.len() == 1);
    }
    // However many are spoken to, no more than so many packets wait.
    for i in 0..200u32 {
        let _ = say(&mut s, ours ^ (4 + i % 100), &[0; 1400]);
    }
    assert_eq!(s.held.len(), MAX_HELD);

    s.link = Some(false);
    s.dhcp_timer(0);
    assert!(s.arp.is_empty() && s.arp_pending.is_empty() && s.held.is_empty());
    SENT.lock().clear();
}

#[cfg(feature = "ktest")]
pub fn inject_frame(f: &[u8]) {
    let _ = with(|s| {
        s.handle_frame(f);
        Ok(())
    });
}
