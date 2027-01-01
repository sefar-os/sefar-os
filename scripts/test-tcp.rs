// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

// In-memory TCP compatibility tests. Simulated clock and peer, no sockets.
#![allow(dead_code, unexpected_cfgs)]
extern crate alloc;

#[path = "../kernel/src/errno.rs"]
pub mod errno;

pub mod time {
    use std::cell::Cell;
    std::thread_local!(pub static NOW: Cell<u64> = const { Cell::new(1) });
    pub fn ticks() -> u64 {
        NOW.get()
    }
}
pub mod random {
    pub fn u32() -> u32 {
        super::ISS
    }
}
/// Our first sequence number: it wraps early in each test.
const ISS: u32 = u32::MAX - 500;

#[path = "../kernel/src/net"]
pub mod net {
    use crate::errno::KResult;
    use std::collections::VecDeque;

    pub mod counters {
        pub struct Counter;
        impl Counter {
            pub fn inc(&self) {}
        }
        macro_rules! counters {
            ($($n:ident)*) => { $(pub static $n: Counter = Counter;)* };
        }
        counters!(TCP_CONNECTS TCP_SEG_IN TCP_SEG_OUT TCP_BAD_CHECKSUM TCP_OUT_OF_ORDER
            TCP_DUPLICATE TCP_EARLY_DROPPED TCP_WINDOW_FULL TCP_RESETS_IN TCP_RETRANSMITS
            TCP_TIMEOUTS);
    }
    pub mod firewall {
        pub fn tcp_in(_: u32, _: u16) -> bool {
            true
        }
    }
    pub mod tcp;

    pub const PROTO_TCP: u8 = 6;
    pub struct Ip(pub u32);
    impl core::fmt::Display for Ip {
        fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
            write!(f, "{:x}", self.0)
        }
    }
    pub struct Config {
        pub ip: u32,
    }
    pub fn config() -> Config {
        Config { ip: 0x0a00_020f }
    }
    pub fn be16(b: &[u8], o: usize) -> u16 {
        u16::from_be_bytes([b[o], b[o + 1]])
    }
    pub fn be32(b: &[u8], o: usize) -> u32 {
        u32::from_be_bytes(b[o..o + 4].try_into().unwrap())
    }
    pub fn checksum(d: &[u8], mut sum: u32) -> u16 {
        for c in d.chunks(2) {
            sum += (c[0] as u32) << 8 | *c.get(1).unwrap_or(&0) as u32;
        }
        while sum >> 16 != 0 {
            sum = (sum & 0xffff) + (sum >> 16);
        }
        !(sum as u16)
    }
    pub fn pseudo_sum(a: u32, b: u32, proto: u8, len: usize) -> u32 {
        (a >> 16) + (a & 0xffff) + (b >> 16) + (b & 0xffff) + proto as u32 + len as u32
    }
    #[derive(Default)]
    pub struct Stats {
        pub rx_dropped: u64,
    }
    pub struct Stack {
        pub tcp: tcp::Tcp,
        pub sent: VecDeque<Vec<u8>>,
        pub stats: Stats,
    }
    impl Stack {
        pub fn new() -> Stack {
            Stack {
                tcp: tcp::Tcp::new(),
                sent: VecDeque::new(),
                stats: Stats::default(),
            }
        }
        pub fn send_ip(&mut self, _: u32, _: u8, b: &[u8]) -> KResult<()> {
            self.sent.push_back(b.to_vec());
            Ok(())
        }
        pub fn ephemeral_port(&mut self) -> u16 {
            LPORT
        }
        pub fn udp_in_use(&self, _: u16) -> bool {
            false
        }
        pub fn receive(&mut self, b: &[u8]) {
            self.handle_tcp(PEER, b)
        }
        /// Let `n` ticks pass.
        pub fn pass(&mut self, n: u64) {
            for _ in 0..n {
                let now = crate::time::NOW.get() + 1;
                crate::time::NOW.set(now);
                self.tcp_timers(now);
            }
        }
    }
    pub const PEER: u32 = 0x0a00_0202;
    pub const LPORT: u16 = 50000;
}

use errno::Errno;
use net::tcp::State;
use net::{LPORT, PEER, PROTO_TCP, Stack, be16, be32, checksum, config, pseudo_sum};

const FIN: u8 = 1;
const SYN: u8 = 2;

const ACK: u8 = 16;
const MINUTE: u64 = 6000;

fn seg(from: u16, to: u16, seq: u32, ack: u32, flags: u8, win: u16, data: &[u8]) -> Vec<u8> {
    let mut s = Vec::new();
    s.extend(from.to_be_bytes());
    s.extend(to.to_be_bytes());
    s.extend(seq.to_be_bytes());
    s.extend(ack.to_be_bytes());
    s.extend([5 << 4, flags]);
    s.extend(win.to_be_bytes());
    s.extend([0; 4]);
    s.extend(data);
    let c = checksum(&s, pseudo_sum(PEER, config().ip, PROTO_TCP, s.len()));
    s[16..18].copy_from_slice(&c.to_be_bytes());
    s
}

fn held(s: &Stack) -> usize {
    (1..100_000).filter(|&i| s.tcp.get(i).is_some()).count()
}

/// A connection we opened to port 443; the peer's next number is 1001.
fn connected() -> (Stack, u32) {
    let mut s = Stack::new();
    let id = s.tcp_connect(PEER, 443).unwrap();
    s.receive(&seg(
        443,
        LPORT,
        1000,
        ISS.wrapping_add(1),
        SYN | ACK,
        5000,
        &[],
    ));
    assert_eq!(s.tcp_state(id), Some((State::Established, None)));
    s.sent.clear();
    (s, id)
}
/// Our number `n` bytes into the stream.
fn at(n: u32) -> u32 {
    ISS.wrapping_add(1 + n)
}
fn from_peer(s: &mut Stack, seq: u32, ack: u32, flags: u8, win: u16) {
    s.receive(&seg(443, LPORT, seq, ack, flags, win, &[]));
}

#[test]
fn a_closed_window_is_probed() {
    // The peer takes the probe's byte, or does not.
    for takes in [0, 1] {
        let (mut s, id) = connected();
        s.tcp_send(id, &[1; 1000]).unwrap();
        from_peer(&mut s, 1001, at(1000), ACK, 0);
        s.sent.clear();
        s.tcp_send(id, &[2; 1000]).unwrap();
        assert!(s.sent.is_empty(), "the window is closed");
        // An hour: the peer answers each time that it is still full.
        let mut probes = 0;
        for _ in 0..60 {
            s.pass(MINUTE);
            while let Some(p) = s.sent.pop_front() {
                assert_eq!((be32(&p, 4), p.len()), (at(1000), 21));
                probes += 1;
            }
            from_peer(&mut s, 1001, at(1000), ACK, 0);
        }
        assert!((50..80).contains(&probes), "{probes} probes");
        // It opens; what is sent goes on from what the peer has.
        from_peer(&mut s, 1001, at(1000 + takes), ACK, 5000);
        let sent: usize = s.sent.iter().map(|p| p.len() - 20).sum();
        assert_eq!(sent, 1000 - takes as usize);
        assert_eq!(be32(&s.sent[0], 4), at(1000 + takes));
        from_peer(&mut s, 1001, at(2000), ACK, 5000);
        s.sent.clear();
        s.pass(MINUTE);
        assert!(s.sent.is_empty(), "nothing left to say");
    }
}

#[test]
fn a_peer_that_vanishes_behind_a_closed_window_is_given_up() {
    let (mut s, id) = connected();
    from_peer(&mut s, 1001, at(0), ACK, 0);
    s.tcp_send(id, &[2; 10]).unwrap();
    s.pass(20 * MINUTE);
    assert_eq!(
        s.tcp_state(id),
        Some((State::Closed, Some(Errno::TimedOut)))
    );
}

#[test]
fn closed_sockets_do_not_wait_for_ever() {
    // The peer acknowledges our FIN and never sends its own.
    let (mut s, id) = connected();
    s.tcp_close(id);
    from_peer(&mut s, 1001, at(1), ACK, 5000);
    assert_eq!(s.tcp_state(id).unwrap().0, State::FinWait2);
    s.pass(2 * MINUTE);
    assert_eq!(held(&s), 0);
    // Or it keeps its window closed and says so each time.
    let (mut s, id) = connected();
    from_peer(&mut s, 1001, at(0), ACK, 0);
    s.tcp_send(id, &[2; 10]).unwrap();
    s.tcp_close(id);
    for _ in 0..30 {
        s.pass(MINUTE);
        from_peer(&mut s, 1001, at(0), ACK, 0);
    }
    s.pass(1);
    assert_eq!(held(&s), 0);
}

#[test]
fn a_late_answer_counts_after_a_resend() {
    // 3000 bytes and the FIN arrive, their acknowledgements only after we
    // started over with a smaller window.
    let (mut s, id) = connected();
    s.tcp_send(id, &[1; 3000]).unwrap();
    s.tcp_close(id);
    assert!(s.sent.back().unwrap()[13] & FIN != 0);
    from_peer(&mut s, 1001, at(0), ACK, 600);
    s.pass(60); // the timer: resends what fits now
    from_peer(&mut s, 1001, at(3001), ACK, 5000);
    assert_eq!(s.tcp_state(id).unwrap().0, State::FinWait2);
    from_peer(&mut s, 1001, at(3001), FIN | ACK, 5000);
    assert_eq!(s.tcp_state(id).unwrap().0, State::TimeWait);
    s.pass(200);
    assert_eq!(held(&s), 0);
}

#[test]
fn data_and_the_ordinary_end_still_work() {
    let (mut s, id) = connected();
    s.receive(&seg(443, LPORT, 1001, at(0), ACK, 5000, b"hello"));
    let mut buf = [0; 16];
    assert_eq!(s.tcp_recv(id, &mut buf, false), Ok(Some(5)));
    assert_eq!(&buf[..5], b"hello");
    from_peer(&mut s, 1006, at(0), FIN | ACK, 5000);
    assert_eq!(s.tcp_recv(id, &mut buf, false), Ok(Some(0)));
    s.tcp_close(id);
    from_peer(&mut s, 1007, at(1), ACK, 5000);
    s.pass(1);
    assert_eq!(held(&s), 0);
    assert_eq!(be16(&s.sent[0], 0), LPORT);
}
