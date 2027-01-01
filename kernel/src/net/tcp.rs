// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! TCP (RFC 793 subset): active and passive open, in-order receive,
//! go-back-N retransmission with exponential backoff, FIN/RST handling,
//! flow control by the peer's window. Segments that arrive early are kept
//! until the gap before them fills; a segment that starts before what was
//! already received gives its new part (servers resend in other sizes).
//! Not implemented: SACK, window scaling, congestion control, urgent data.
//! TIME_WAIT is shortened to 1 s.

use super::{PROTO_TCP, Stack, be16, be32, checksum, config, counters, pseudo_sum};
use crate::errno::{Errno, KResult};
use alloc::collections::{BTreeMap, VecDeque};
use alloc::vec::Vec;

pub type ConnId = u32;

const FIN: u8 = 0x01;
const SYN: u8 = 0x02;
const RST: u8 = 0x04;
const PSH: u8 = 0x08;
const ACK: u8 = 0x10;

pub const MSS: usize = 1460;
// IPv4 default when the SYN has no valid MSS (RFC 9293, 3.7.1).
const DEFAULT_SEND_MSS: usize = 536;

fn peer_mss(mut options: &[u8]) -> usize {
    while let Some(&kind) = options.first() {
        match kind {
            0 => break,                   // end of options
            1 => options = &options[1..], // one-byte padding
            _ => {
                let Some(&size) = options.get(1) else { break };
                let size = size as usize;
                if size < 2 || size > options.len() {
                    break;
                }
                if kind == 2 && size == 4 {
                    let value = be16(options, 2) as usize;
                    if value != 0 {
                        return value.min(MSS);
                    }
                }
                options = &options[size..];
            }
        }
    }
    DEFAULT_SEND_MSS
}
const RX_CAP: usize = 65535;
const TX_CAP: usize = 256 * 1024;
const RTO_INITIAL: u64 = 50; // ticks (500 ms)
const RTO_MAX: u64 = 400;
const MAX_RETRIES: u32 = 15; // ~55 s of silence before giving up (Wi-Fi can drop bursts)
const TIME_WAIT: u64 = 100;
const MAX_BACKLOG: usize = 64;
const SYN_ACK_RETRIES: u32 = 3;
const MAX_HALF_OPEN: usize = 128;
/// Longest pause between two probes of a closed window (60 s).
const PERSIST_MAX: u64 = 6000;
/// Ticks a closed socket waits for the peer's FIN (60 s).
const FIN_WAIT: u64 = 6000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    SynSent,
    SynReceived,
    Established,
    FinWait1,
    FinWait2,
    CloseWait,
    Closing,
    LastAck,
    TimeWait,
    Closed,
}

/// Data of a segment at `seq` on an open connection: what follows the
/// received stream is taken; what is past a gap is kept; kept segments the
/// stream reaches are taken in turn.
fn receive(t: &mut Tcb, seq: u32, payload: &[u8]) {
    let ahead = seq.wrapping_sub(t.rcv_nxt) as i32;
    if ahead > 0 {
        counters::TCP_OUT_OF_ORDER.inc();
        let held: usize = t.early.iter().map(|(_, d)| d.len()).sum();
        if (ahead as usize) < RX_CAP
            && held + payload.len() <= RX_CAP
            && !t.early.iter().any(|(s, _)| *s == seq)
        {
            t.early.push((seq, payload.to_vec()));
        } else {
            counters::TCP_EARLY_DROPPED.inc();
        }
    } else {
        if t.rcv_nxt.wrapping_sub(seq) as usize >= payload.len() {
            counters::TCP_DUPLICATE.inc(); // all of it was received before
        }
        take_new(t, seq, payload);
    }
    while let Some(i) = t
        .early
        .iter()
        .position(|(s, _)| s.wrapping_sub(t.rcv_nxt) as i32 <= 0)
    {
        let (s, d) = t.early.swap_remove(i);
        take_new(t, s, &d);
    }
}

/// The receive path against the ways real networks deliver (for ktest):
/// early segments, a resend that overlaps, duplicates, a wrapping sequence.
#[cfg(feature = "ktest")]
pub fn self_test() -> Result<(), &'static str> {
    assert_eq!(peer_mss(&[]), 536);
    assert_eq!(peer_mss(&[0, 2, 4, 5, 172]), 536);
    assert_eq!(peer_mss(&[1, 3, 3, 8, 2, 4, 5, 172]), 1452);
    assert_eq!(peer_mss(&[2, 4, 0xff, 0xff]), MSS);
    for invalid in [&[3, 0][..], &[2, 4, 1], &[2, 4, 0, 0], &[1, 2]] {
        assert_eq!(peer_mss(invalid), 536);
    }
    test_mss_flight();
    let mut t = new_tcb(State::Established, 1, 2, 3, 0);
    let start = u32::MAX - 5; // wraps inside the test
    t.rcv_nxt = start;
    let data: Vec<u8> = (0..40u8).collect();
    let at = |i: usize| start.wrapping_add(i as u32);
    receive(&mut t, at(10), &data[10..20]); // early
    receive(&mut t, at(30), &data[30..40]); // early, after another gap
    if !t.rx.is_empty() {
        return Err("early data taken before the gap filled");
    }
    receive(&mut t, at(0), &data[0..5]);
    receive(&mut t, at(3), &data[3..12]); // overlaps both sides
    receive(&mut t, at(0), &data[0..8]); // all old
    receive(&mut t, at(18), &data[18..32]); // fills the last gap
    let got: Vec<u8> = t.rx.iter().copied().collect();
    if got != data || t.rcv_nxt != at(40) || !t.early.is_empty() {
        return Err("stream not rebuilt in order");
    }
    Ok(())
}

#[cfg(feature = "ktest")]
pub fn test_listener() {
    let mut stack = super::new_stack(alloc::sync::Arc::new(super::NoDevice));
    stack.tcp_listen(443).unwrap();
    let keep = stack.tcp.add(new_tcb(State::SynReceived, 443, 1, 1, 0));
    stack.tcp.conns.get_mut(&keep).unwrap().state = State::Established;
    let unrelated = stack.tcp.add(new_tcb(State::SynReceived, 80, 2, 2, 0));
    let first = stack.tcp.add(new_tcb(State::SynReceived, 443, 3, 3, 0));
    for k in 2..MAX_BACKLOG {
        assert!(stack.tcp.admit_incoming(443));
        stack
            .tcp
            .add(new_tcb(State::SynReceived, 443, 4, k as u16 + 10, 0));
    }
    assert!(stack.tcp.admit_incoming(443));
    assert!(stack.tcp.get(first).is_none());
    assert!(stack.tcp.get(unrelated).is_some() && stack.tcp.get(keep).is_some());
    let last = stack.tcp.add(new_tcb(State::SynReceived, 443, 5, 9, 0));
    for t in stack.tcp.conns.values_mut().filter(|t| t.lport == 443) {
        t.state = State::Established;
    }
    assert!(!stack.tcp.admit_incoming(443));
    let t = stack.tcp.conns.get_mut(&last).unwrap();
    t.state = State::SynReceived;
    t.retries = SYN_ACK_RETRIES;
    t.deadline = 1;
    stack.tcp_timers(1);
    stack.tcp_timers(2);
    assert!(stack.tcp.get(last).is_none() && stack.tcp.get(keep).is_some());
    for k in 1..MAX_HALF_OPEN {
        let port = 9000 + k as u16;
        assert!(stack.tcp.admit_incoming(port));
        stack.tcp.add(new_tcb(State::SynReceived, port, 6, 10, 0));
    }
    assert!(stack.tcp.admit_incoming(9999));
    assert!(stack.tcp.get(unrelated).is_none() && stack.tcp.get(keep).is_some());
}

#[cfg(feature = "ktest")]
fn test_mss_flight() {
    // Private loopback: change the MSS on each leg of a real handshake.
    let mut stack = super::new_stack(alloc::sync::Arc::new(super::NoDevice));
    let ip = config().ip;
    stack.tcp_listen(443).unwrap();
    let id = stack.tcp_connect(ip, 443).unwrap();
    for limit in [1400u16, 1452] {
        let mut pkt = stack.loopback.pop_front().unwrap();
        let segment = &mut pkt[20..];
        assert_eq!(&segment[20..22], &[2, 4]);
        segment[22..24].copy_from_slice(&limit.to_be_bytes());
        segment[16..18].fill(0);
        let sum = checksum(segment, pseudo_sum(ip, ip, PROTO_TCP, segment.len()));
        segment[16..18].copy_from_slice(&sum.to_be_bytes());
        stack.handle_tcp(ip, segment);
    }
    let ack = stack.loopback.pop_front().unwrap();
    stack.handle_tcp(ip, &ack[20..]);
    let incoming = stack.tcp_accept(443).unwrap();
    assert_eq!(stack.tcp.conns[&incoming].snd_mss, 1400);
    assert_eq!(stack.tcp.conns[&id].snd_mss, 1452);
    assert_eq!(stack.tcp_send(id, &[0x55; 1805]).unwrap(), 1805);
    let sizes = |s: &Stack| s.loopback.iter().map(Vec::len).collect::<Vec<_>>();
    assert_eq!(sizes(&stack), [1492, 393]);
    stack.loopback.clear();
    stack.tcp_timers(stack.tcp.conns[&id].deadline);
    assert_eq!(sizes(&stack), [1492, 393]);
}

/// Append the part of the segment at `seq` that comes after what `t` has
/// received (none if it is all old; cut to the receive buffer's room).
fn take_new(t: &mut Tcb, seq: u32, data: &[u8]) {
    let old = t.rcv_nxt.wrapping_sub(seq) as usize;
    if old >= data.len() {
        return;
    }
    let new = &data[old..];
    let n = new.len().min(RX_CAP - t.rx.len());
    if n < new.len() {
        counters::TCP_WINDOW_FULL.inc(); // more than the buffer holds
    }
    t.rx.extend(&new[..n]);
    t.rcv_nxt = t.rcv_nxt.wrapping_add(n as u32);
}

pub struct Tcb {
    pub state: State,
    lport: u16,
    rip: u32,
    rport: u16,
    iss: u32,
    snd_una: u32,
    snd_nxt: u32,
    /// The end of all that was ever sent: after a resend started over,
    /// `snd_nxt` is behind it, and the peer may acknowledge up to here.
    snd_max: u32,
    snd_wnd: u32,
    snd_mss: usize,
    rcv_nxt: u32,
    /// Unacknowledged + unsent data, starting at the first unacked data byte.
    send_buf: VecDeque<u8>,
    pub rx: VecDeque<u8>,
    /// Segments past a gap: (sequence number, bytes), at most `RX_CAP`
    /// bytes in all.
    early: Vec<(u32, Vec<u8>)>,
    syn_pending: bool,
    fin_queued: bool,
    fin_sent: bool,
    fin_acked: bool,
    pub fin_received: bool,
    pub error: Option<Errno>,
    rto: u64,
    deadline: u64,
    retries: u32,
    time_wait_until: u64,
    user_closed: bool,
    /// Opened by the peer and not given to a program yet: nobody closes
    /// it, so it goes by itself.
    awaiting_accept: bool,
    /// When to probe the peer's closed window (0: no need), the pause
    /// after that, and probes without an answer.
    persist_at: u64,
    persist: u64,
    probes: u32,
    /// Closed here: when to stop waiting for the peer's FIN (0: not yet).
    orphan_until: u64,
    advertised: u32,
}

pub struct Tcp {
    conns: BTreeMap<ConnId, Tcb>,
    next_id: ConnId,
    listeners: BTreeMap<u16, VecDeque<ConnId>>,
}

impl Tcb {
    /// `snd_nxt` moved on.
    fn sent(&mut self) {
        if lt(self.snd_max, self.snd_nxt) {
            self.snd_max = self.snd_nxt;
        }
    }
}

/// a < b in sequence space.
fn lt(a: u32, b: u32) -> bool {
    (a.wrapping_sub(b) as i32) < 0
}
fn le(a: u32, b: u32) -> bool {
    a == b || lt(a, b)
}

impl Tcp {
    /// One line per open connection, for `/proc/sefar-net`: where it
    /// goes, its state, what waits to be read or was received early, and
    /// its retransmission timer.
    pub fn summary(&self) -> alloc::string::String {
        let mut s = alloc::string::String::new();
        for t in self.conns.values().filter(|t| t.state != State::Closed) {
            s += &alloc::format!(
                "  {}:{} <- :{}  {:?}  unread {}  early {}  unacked {}  peer window {}  mss {}  rto {} ms  retries {}\n",
                super::Ip(t.rip),
                t.rport,
                t.lport,
                t.state,
                t.rx.len(),
                t.early.len(),
                t.send_buf.len(),
                t.snd_wnd,
                t.snd_mss,
                t.rto * 10,
                t.retries
            );
        }
        s
    }

    pub fn new() -> Self {
        Self {
            conns: BTreeMap::new(),
            next_id: 1,
            listeners: BTreeMap::new(),
        }
    }

    /// Any connection (in any state) on local port `p`? (tests)
    #[cfg_attr(not(feature = "ktest"), allow(dead_code))]
    pub fn has_conn_on(&self, p: u16) -> bool {
        self.conns
            .values()
            .any(|c| c.lport == p && c.state != State::Closed)
    }

    pub fn port_in_use(&self, p: u16) -> bool {
        self.listeners.contains_key(&p)
            || self
                .conns
                .values()
                .any(|c| c.lport == p && c.state != State::Closed)
    }

    pub fn get(&self, id: ConnId) -> Option<&Tcb> {
        self.conns.get(&id)
    }

    /// Initial sequence number: unpredictable (RFC 6528 asks for at least
    /// this), from the kernel CSPRNG.
    fn iss(&mut self) -> u32 {
        crate::random::u32()
    }

    // IDs are assigned in arrival order. Preserve established connections,
    // including those still waiting for accept(), even when the global limit is reached.
    fn admit_incoming(&mut self, port: u16) -> bool {
        let (mut pending, mut half_open) = (0, 0);
        let (mut local, mut global) = (None, None);
        for (&id, t) in &self.conns {
            if !t.awaiting_accept {
                continue;
            }
            let here = t.lport == port;
            pending += usize::from(here);
            if t.state == State::SynReceived {
                half_open += 1;
                global.get_or_insert(id);
                if here {
                    local.get_or_insert(id);
                }
            }
        }
        let victim = if pending >= MAX_BACKLOG {
            local
        } else if half_open >= MAX_HALF_OPEN {
            global
        } else {
            return true;
        };
        victim.is_some_and(|id| self.conns.remove(&id).is_some())
    }

    fn add(&mut self, t: Tcb) -> ConnId {
        let id = self.next_id;
        self.next_id += 1;
        self.conns.insert(id, t);
        id
    }
}

fn new_tcb(state: State, lport: u16, rip: u32, rport: u16, iss: u32) -> Tcb {
    Tcb {
        state,
        lport,
        rip,
        rport,
        iss,
        snd_una: iss,
        snd_nxt: iss.wrapping_add(1),
        snd_max: iss.wrapping_add(1),
        snd_wnd: MSS as u32,
        snd_mss: DEFAULT_SEND_MSS,
        rcv_nxt: 0,
        send_buf: VecDeque::new(),
        rx: VecDeque::new(),
        early: Vec::new(),
        syn_pending: true,
        fin_queued: false,
        fin_sent: false,
        fin_acked: false,
        fin_received: false,
        error: None,
        rto: RTO_INITIAL,
        deadline: crate::time::ticks() + RTO_INITIAL,
        retries: 0,
        time_wait_until: 0,
        user_closed: false,
        awaiting_accept: state == State::SynReceived,
        persist_at: 0,
        persist: RTO_INITIAL,
        probes: 0,
        orphan_until: 0,
        advertised: RX_CAP as u32,
    }
}

impl Stack {
    /// Build and send one segment for connection `id`.
    fn tcp_segment(&mut self, id: ConnId, flags: u8, seq: u32, data_off: usize, len: usize) {
        let Some(t) = self.tcp.conns.get_mut(&id) else {
            return;
        };
        let window = (RX_CAP - t.rx.len()).min(65535) as u16;
        t.advertised = window as u32;
        counters::TCP_SEG_OUT.inc();
        if (window as usize) < MSS {
            counters::TCP_WINDOW_FULL.inc(); // the program reads too slowly
        }
        let opt: &[u8] = if flags & SYN != 0 {
            &[2, 4, (MSS >> 8) as u8, MSS as u8]
        } else {
            &[]
        };
        let hlen = 20 + opt.len();
        let mut s = Vec::with_capacity(hlen + len);
        s.extend_from_slice(&t.lport.to_be_bytes());
        s.extend_from_slice(&t.rport.to_be_bytes());
        s.extend_from_slice(&seq.to_be_bytes());
        s.extend_from_slice(&(if flags & ACK != 0 { t.rcv_nxt } else { 0 }).to_be_bytes());
        s.push(((hlen / 4) as u8) << 4);
        s.push(flags);
        s.extend_from_slice(&window.to_be_bytes());
        s.extend_from_slice(&[0, 0, 0, 0]);
        s.extend_from_slice(opt);
        s.extend(t.send_buf.range(data_off..data_off + len));
        let rip = t.rip;
        let c = checksum(&s, pseudo_sum(config().ip, rip, PROTO_TCP, s.len()));
        s[16..18].copy_from_slice(&c.to_be_bytes());
        let _ = self.send_ip(rip, PROTO_TCP, &s);
    }

    /// Send whatever the window allows, then a FIN if one is queued.
    fn tcp_output(&mut self, id: ConnId) {
        loop {
            let Some(t) = self.tcp.conns.get(&id) else {
                return;
            };
            if !matches!(
                t.state,
                State::Established
                    | State::CloseWait
                    | State::FinWait1
                    | State::LastAck
                    | State::Closing
            ) {
                return;
            }
            let outstanding = t.snd_nxt.wrapping_sub(t.snd_una) as usize;
            let in_flight = outstanding - (t.fin_sent && !t.fin_acked) as usize;
            let unsent = t.send_buf.len().saturating_sub(in_flight);
            // Bound the work per flight even for a very small advertised MSS.
            let window = (t.snd_wnd as usize)
                .min(64 * t.snd_mss)
                .saturating_sub(outstanding);
            let n = unsent.min(t.snd_mss).min(window);
            if n > 0 && !t.fin_sent {
                let seq = t.snd_nxt;
                self.tcp_segment(id, ACK | PSH, seq, in_flight, n);
                let t = self.tcp.conns.get_mut(&id).unwrap();
                t.snd_nxt = t.snd_nxt.wrapping_add(n as u32);
                t.sent();
                if t.deadline == 0 {
                    t.deadline = crate::time::ticks() + t.rto;
                }
                continue;
            }
            if t.fin_queued && !t.fin_sent && unsent == 0 {
                let seq = t.snd_nxt;
                self.tcp_segment(id, FIN | ACK, seq, 0, 0);
                let t = self.tcp.conns.get_mut(&id).unwrap();
                t.snd_nxt = t.snd_nxt.wrapping_add(1);
                t.sent();
                t.fin_sent = true;
                t.state = match t.state {
                    State::Established => State::FinWait1,
                    State::CloseWait => State::LastAck,
                    s => s,
                };
                if t.deadline == 0 {
                    t.deadline = crate::time::ticks() + t.rto;
                }
            }
            // Data waits, nothing is under way and the window is closed:
            // only a probe can tell when it opens (RFC 9293, 3.8.6.1), for
            // the peer's own word of it may be lost.
            let t = self.tcp.conns.get_mut(&id).unwrap();
            if unsent > 0 && outstanding == 0 && t.snd_wnd == 0 {
                t.deadline = 0;
                t.retries = 0;
                if t.persist_at == 0 {
                    t.persist = RTO_INITIAL;
                    t.persist_at = crate::time::ticks() + t.persist;
                }
            } else {
                t.persist_at = 0;
                t.probes = 0;
            }
            return;
        }
    }

    /// Answer a segment that matches no connection with RST (RFC 793).
    fn tcp_reset_reply(&mut self, src: u32, b: &[u8]) {
        let (sport, dport, seq, ack, flags) =
            (be16(b, 0), be16(b, 2), be32(b, 4), be32(b, 8), b[13]);
        let len = b.len() - ((b[12] >> 4) as usize * 4).min(b.len());
        if flags & RST != 0 {
            return;
        }
        let (rseq, rack, rflags) = if flags & ACK != 0 {
            (ack, 0, RST)
        } else {
            (
                0,
                seq.wrapping_add(
                    len as u32 + (flags & SYN != 0) as u32 + (flags & FIN != 0) as u32,
                ),
                RST | ACK,
            )
        };
        let mut s = Vec::with_capacity(20);
        s.extend_from_slice(&dport.to_be_bytes());
        s.extend_from_slice(&sport.to_be_bytes());
        s.extend_from_slice(&rseq.to_be_bytes());
        s.extend_from_slice(&rack.to_be_bytes());
        s.extend_from_slice(&[5 << 4, rflags, 0, 0, 0, 0, 0, 0]);
        let c = checksum(&s, pseudo_sum(config().ip, src, PROTO_TCP, s.len()));
        s[16..18].copy_from_slice(&c.to_be_bytes());
        let _ = self.send_ip(src, PROTO_TCP, &s);
    }

    pub(super) fn handle_tcp(&mut self, src: u32, b: &[u8]) {
        if b.len() < 20 || checksum(b, pseudo_sum(src, config().ip, PROTO_TCP, b.len())) != 0 {
            self.stats.rx_dropped += 1;
            counters::TCP_BAD_CHECKSUM.inc();
            return;
        }
        counters::TCP_SEG_IN.inc();
        let (sport, dport) = (be16(b, 0), be16(b, 2));
        let (seq, ack) = (be32(b, 4), be32(b, 8));
        let off = (b[12] >> 4) as usize * 4;
        let flags = b[13];
        let win = be16(b, 14) as u32;
        if off < 20 || off > b.len() {
            return;
        }
        let payload = &b[off..];
        let now = crate::time::ticks();

        let found = self
            .tcp
            .conns
            .iter()
            .find(|(_, c)| {
                c.lport == dport && c.rip == src && c.rport == sport && c.state != State::Closed
            })
            .map(|(id, _)| *id);
        let Some(id) = found else {
            if flags & SYN != 0 && flags & ACK == 0 && !super::firewall::tcp_in(src, dport) {
                return; // filtered: drop silently
            }
            if flags & SYN != 0 && flags & ACK == 0 && self.tcp.listeners.contains_key(&dport) {
                if !self.tcp.admit_incoming(dport) {
                    return;
                }
                let iss = self.tcp.iss();
                let mut t = new_tcb(State::SynReceived, dport, src, sport, iss);
                t.snd_mss = peer_mss(&b[20..off]);
                t.rcv_nxt = seq.wrapping_add(1);
                t.snd_wnd = win;
                let id = self.tcp.add(t);
                self.tcp_segment(id, SYN | ACK, iss, 0, 0);
            } else {
                self.tcp_reset_reply(src, b);
            }
            return;
        };

        let state = self.tcp.conns[&id].state;
        if state == State::SynSent {
            let t = self.tcp.conns.get_mut(&id).unwrap();
            if flags & ACK != 0 && ack != t.iss.wrapping_add(1) {
                self.tcp_reset_reply(src, b);
                return;
            }
            if flags & RST != 0 {
                if flags & ACK != 0 {
                    t.error = Some(Errno::ConnRefused);
                    t.state = State::Closed;
                }
                return;
            }
            if flags & SYN != 0 && flags & ACK != 0 {
                t.snd_mss = peer_mss(&b[20..off]);
                t.rcv_nxt = seq.wrapping_add(1);
                t.snd_una = ack;
                t.syn_pending = false;
                t.snd_wnd = win;
                t.state = State::Established;
                t.deadline = 0;
                t.retries = 0;
                t.rto = RTO_INITIAL;
                let s = t.snd_nxt;
                self.tcp_segment(id, ACK, s, 0, 0);
                self.tcp_output(id);
            }
            return;
        }

        let mut need_ack = false;
        {
            let t = self.tcp.conns.get_mut(&id).unwrap();
            if flags & RST != 0 {
                // Only the exact next number ends the connection; one
                // elsewhere in the window is asked about, and the rest is
                // a guess of somebody else's (RFC 5961, 3.2).
                let ahead = seq.wrapping_sub(t.rcv_nxt) as usize;
                if ahead == 0 {
                    counters::TCP_RESETS_IN.inc();
                    t.error = Some(Errno::ConnReset);
                    t.state = State::Closed;
                } else if ahead < RX_CAP - t.rx.len() {
                    let s = t.snd_nxt;
                    self.tcp_segment(id, ACK, s, 0, 0);
                }
                return;
            }
            if flags & SYN != 0 && state != State::SynReceived {
                need_ack = true; // duplicate SYN: re-ACK
            }
            if flags & ACK != 0 {
                if lt(t.snd_una, ack) && le(ack, t.snd_max) {
                    if lt(t.snd_nxt, ack) {
                        // More arrived than was sent again (or a probe).
                        t.snd_nxt = ack;
                    }
                    let mut adv = ack.wrapping_sub(t.snd_una) as usize;
                    if t.syn_pending {
                        t.syn_pending = false;
                        adv -= 1;
                    }
                    let data = adv.min(t.send_buf.len());
                    t.send_buf.drain(..data);
                    adv -= data;
                    if adv > 0 && t.fin_queued {
                        // Perhaps the FIN from before a resend.
                        if !t.fin_sent {
                            t.fin_sent = true;
                            t.state = match t.state {
                                State::Established => State::FinWait1,
                                State::CloseWait => State::LastAck,
                                s => s,
                            };
                        }
                        t.fin_acked = true;
                    }
                    t.snd_una = ack;
                    t.retries = 0;
                    t.rto = RTO_INITIAL;
                    t.deadline = if t.snd_una != t.snd_nxt {
                        now + t.rto
                    } else {
                        0
                    };
                }
                if le(t.snd_una, ack) && le(ack, t.snd_max) {
                    t.snd_wnd = win;
                    if !t.user_closed {
                        t.probes = 0; // the peer is there
                    }
                }
                if t.state == State::SynReceived && !t.syn_pending {
                    t.state = State::Established;
                    let lport = t.lport;
                    if let Some(q) = self.tcp.listeners.get_mut(&lport) {
                        q.push_back(id);
                    } else {
                        // Nobody listens any more.
                        let t = self.tcp.conns.get_mut(&id).unwrap();
                        t.state = State::Closed;
                        self.tcp_reset_reply(src, b);
                        return;
                    }
                }
                let t = self.tcp.conns.get_mut(&id).unwrap();
                if t.fin_acked {
                    t.state = match t.state {
                        State::FinWait1 if t.fin_received => State::TimeWait,
                        State::FinWait1 => State::FinWait2,
                        State::Closing => State::TimeWait,
                        State::LastAck => State::Closed,
                        s => s,
                    };
                }
            }
            let t = self.tcp.conns.get_mut(&id).unwrap();
            let mut accepted_all = true;
            if !payload.is_empty() {
                need_ack = true;
                if matches!(
                    t.state,
                    State::Established | State::FinWait1 | State::FinWait2
                ) {
                    receive(t, seq, payload);
                }
                accepted_all = seq.wrapping_add(payload.len() as u32) == t.rcv_nxt;
            }
            if flags & FIN != 0
                && accepted_all
                && seq.wrapping_add(payload.len() as u32) == t.rcv_nxt
                && !t.fin_received
            {
                t.rcv_nxt = t.rcv_nxt.wrapping_add(1);
                t.fin_received = true;
                need_ack = true;
                t.state = match t.state {
                    State::Established | State::SynReceived => State::CloseWait,
                    State::FinWait1 if t.fin_acked => State::TimeWait,
                    State::FinWait1 => State::Closing,
                    State::FinWait2 => State::TimeWait,
                    s => s,
                };
            }
            if t.state == State::TimeWait && t.time_wait_until == 0 {
                t.time_wait_until = now + TIME_WAIT;
            }
        }
        if need_ack {
            let s = self.tcp.conns[&id].snd_nxt;
            self.tcp_segment(id, ACK, s, 0, 0);
        }
        self.tcp_output(id);
    }

    pub(super) fn tcp_timers(&mut self, now: u64) {
        let ids: Vec<ConnId> = self.tcp.conns.keys().copied().collect();
        for id in ids {
            let t = self.tcp.conns.get_mut(&id).unwrap();
            if t.state == State::TimeWait && now >= t.time_wait_until {
                t.state = State::Closed;
            }
            if t.state == State::Closed {
                if t.awaiting_accept
                    && let Some(queue) = self.tcp.listeners.get_mut(&t.lport)
                {
                    queue.retain(|&pending| pending != id);
                }
                if t.user_closed || t.awaiting_accept {
                    self.tcp.conns.remove(&id);
                }
                continue;
            }
            // The program is done and the peer never says it is: enough.
            if t.user_closed && t.state == State::FinWait2 {
                if t.orphan_until == 0 {
                    t.orphan_until = now + FIN_WAIT;
                } else if now >= t.orphan_until {
                    t.state = State::Closed;
                }
                continue;
            }
            if t.persist_at != 0 && now >= t.persist_at {
                t.probes += 1;
                if t.probes > MAX_RETRIES {
                    counters::TCP_TIMEOUTS.inc();
                    t.error = Some(Errno::TimedOut);
                    t.state = State::Closed;
                    continue;
                }
                t.persist = (t.persist * 2).min(PERSIST_MAX);
                t.persist_at = now + t.persist;
                // One byte past the window. `snd_nxt` stays: the peer need
                // not take it.
                let seq = t.snd_nxt;
                if lt(t.snd_max, seq.wrapping_add(1)) {
                    t.snd_max = seq.wrapping_add(1);
                }
                self.tcp_segment(id, ACK | PSH, seq, 0, 1);
                continue;
            }
            if t.deadline == 0 || now < t.deadline {
                continue;
            }
            t.retries += 1;
            counters::TCP_RETRANSMITS.inc();
            let limit = if t.state == State::SynReceived {
                SYN_ACK_RETRIES
            } else {
                MAX_RETRIES
            };
            if t.retries > limit {
                counters::TCP_TIMEOUTS.inc();
                t.error = Some(Errno::TimedOut);
                t.state = State::Closed;
                continue;
            }
            t.rto = (t.rto * 2).min(RTO_MAX);
            t.deadline = now + t.rto;
            // Go back N: resend everything from the oldest unacked byte.
            t.snd_nxt = t.snd_una;
            if !t.fin_acked {
                t.fin_sent = false;
                if t.state == State::FinWait1 {
                    t.state = State::Established;
                } else if t.state == State::LastAck {
                    t.state = State::CloseWait;
                }
            }
            if t.syn_pending {
                t.snd_nxt = t.iss.wrapping_add(1);
                let (iss, synack) = (t.iss, t.state == State::SynReceived);
                self.tcp_segment(id, if synack { SYN | ACK } else { SYN }, iss, 0, 0);
            } else {
                self.tcp_output(id);
            }
        }
    }

    // ---- interface for sockets ----

    pub fn tcp_connect(&mut self, dst: u32, dport: u16) -> KResult<ConnId> {
        counters::TCP_CONNECTS.inc();
        let dst = if dst >> 24 == 127 { config().ip } else { dst };
        let lport = self.ephemeral_port();
        let iss = self.tcp.iss();
        let id = self
            .tcp
            .add(new_tcb(State::SynSent, lport, dst, dport, iss));
        self.tcp_segment(id, SYN, iss, 0, 0);
        Ok(id)
    }

    pub fn tcp_listen(&mut self, port: u16) -> KResult<()> {
        if port == 0 || self.tcp.port_in_use(port) || self.udp_in_use(port) {
            return Err(Errno::AddrInUse);
        }
        self.tcp.listeners.insert(port, VecDeque::new());
        Ok(())
    }

    pub fn tcp_unlisten(&mut self, port: u16) {
        if self.tcp.listeners.remove(&port).is_some() {
            self.tcp
                .conns
                .retain(|_, t| t.lport != port || !t.awaiting_accept);
        }
    }

    pub fn tcp_accept(&mut self, port: u16) -> Option<ConnId> {
        let q = self.tcp.listeners.get_mut(&port)?;
        while let Some(id) = q.pop_front() {
            if let Some(t) = self.tcp.conns.get_mut(&id)
                && t.state != State::Closed
            {
                t.awaiting_accept = false;
                return Some(id);
            }
        }
        None
    }

    /// Queue data; returns how much was accepted (0 = buffer full, retry).
    pub fn tcp_send(&mut self, id: ConnId, data: &[u8]) -> KResult<usize> {
        let t = self.tcp.conns.get_mut(&id).ok_or(Errno::NotConn)?;
        if let Some(e) = t.error {
            return Err(e);
        }
        if !matches!(t.state, State::Established | State::CloseWait) || t.fin_queued {
            return Err(if t.state == State::SynSent {
                Errno::Again
            } else {
                Errno::Pipe
            });
        }
        let n = data.len().min(TX_CAP - t.send_buf.len());
        t.send_buf.extend(&data[..n]);
        self.tcp_output(id);
        Ok(n)
    }

    /// `Ok(None)` means "nothing yet, wait".
    pub fn tcp_recv(&mut self, id: ConnId, buf: &mut [u8], peek: bool) -> KResult<Option<usize>> {
        let t = self.tcp.conns.get_mut(&id).ok_or(Errno::NotConn)?;
        if buf.is_empty() {
            return Ok(Some(0));
        }
        if !t.rx.is_empty() {
            let n = buf.len().min(t.rx.len());
            if peek {
                // Inspect the queue without consuming data or changing the window.
                for (dst, src) in buf.iter_mut().zip(t.rx.iter()) {
                    *dst = *src;
                }
                return Ok(Some(n));
            }
            for (d, s) in buf.iter_mut().zip(t.rx.drain(..n)) {
                *d = s;
            }
            // Window update once a good part of the buffer has been freed.
            let free = (RX_CAP - t.rx.len()) as u32;
            if free >= t.advertised + (RX_CAP / 2) as u32
                || (t.advertised < MSS as u32 && free >= MSS as u32)
            {
                let s = t.snd_nxt;
                self.tcp_segment(id, ACK, s, 0, 0);
            }
            return Ok(Some(n));
        }
        if t.fin_received || (t.state == State::Closed && t.error.is_none()) {
            return Ok(Some(0));
        }
        if let Some(e) = t.error {
            return Err(e);
        }
        Ok(None)
    }

    pub fn tcp_close(&mut self, id: ConnId) {
        let Some(t) = self.tcp.conns.get_mut(&id) else {
            return;
        };
        t.user_closed = true;
        match t.state {
            State::SynSent => t.state = State::Closed,
            State::SynReceived | State::Established | State::CloseWait => {
                t.fin_queued = true;
                self.tcp_output(id);
            }
            _ => {}
        }
    }

    pub fn tcp_state(&self, id: ConnId) -> Option<(State, Option<Errno>)> {
        self.tcp.get(id).map(|t| (t.state, t.error))
    }

    /// Local port of connection `id`.
    pub fn tcp_local(&self, id: ConnId) -> Option<u16> {
        self.tcp.get(id).map(|t| t.lport)
    }

    pub fn tcp_peer(&self, id: ConnId) -> Option<(u32, u16)> {
        self.tcp.get(id).map(|t| (t.rip, t.rport))
    }

    /// Is there anything for `read` (data, EOF or an error)?
    pub fn tcp_readable(&self, id: ConnId) -> bool {
        self.tcp.get(id).is_none_or(|t| {
            !t.rx.is_empty() || t.fin_received || t.error.is_some() || t.state == State::Closed
        })
    }

    pub fn tcp_pending_accept(&self, port: u16) -> bool {
        self.tcp.listeners.get(&port).is_some_and(|q| !q.is_empty())
    }
}
