// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! DHCP client (RFC 2131): DISCOVER -> OFFER -> REQUEST -> ACK, with
//! retransmission, renewal at half the lease, and fallback to the static
//! settings when nobody answers.

use super::{BROADCAST, Config, ETH_IPV4, Ip, PROTO_UDP, Stack, be32, checksum, set_config};
use alloc::vec::Vec;

const CLIENT: u16 = 68;
const SERVER: u16 = 67;
const RETRY_TICKS: u64 = 200; // 2 s
const MAX_TRIES: u32 = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Selecting,
    Requesting { offered: u32, server: u32 },
    Bound { renew_at: u64 },
    Gave,
}

pub struct Dhcp {
    pub state: State,
    xid: u32,
    next_send: u64,
    tries: u32,
    pub hostname: alloc::string::String,
}

impl Dhcp {
    pub fn new(hostname: alloc::string::String) -> Dhcp {
        Dhcp {
            state: State::Selecting,
            xid: crate::random::u32(),
            next_send: 0,
            tries: 0,
            hostname,
        }
    }
}

/// Options found in a DHCP message.
#[derive(Default, Debug)]
pub struct Reply {
    pub kind: u8,
    pub yiaddr: u32,
    pub mask: Option<u32>,
    pub router: Option<u32>,
    pub dns: Option<u32>,
    pub lease: Option<u32>,
    pub server: Option<u32>,
}

/// Parse a BOOTP/DHCP reply for transaction `xid` (exposed for tests).
pub fn parse(b: &[u8], xid: u32) -> Option<Reply> {
    if b.len() < 240 || b[0] != 2 || be32(b, 4) != xid || b[236..240] != [99, 130, 83, 99] {
        return None;
    }
    let mut r = Reply {
        yiaddr: be32(b, 16),
        ..Default::default()
    };
    let mut i = 240;
    while i < b.len() {
        let code = b[i];
        if code == 255 {
            break;
        }
        if code == 0 {
            i += 1;
            continue;
        }
        let len = *b.get(i + 1)? as usize;
        let v = b.get(i + 2..i + 2 + len)?;
        let ip = || (len >= 4).then(|| u32::from_be_bytes([v[0], v[1], v[2], v[3]]));
        match code {
            53 if len == 1 => r.kind = v[0],
            1 => r.mask = ip(),
            3 => r.router = ip(),
            6 => r.dns = ip(),
            51 => r.lease = ip(),
            54 => r.server = ip(),
            _ => {}
        }
        i += 2 + len;
    }
    Some(r)
}

impl Stack {
    fn dhcp_send(&mut self, kind: u8, requested: Option<(u32, u32)>) {
        let Some(d) = &self.dhcp else { return };
        let mut m = alloc::vec![0u8; 240];
        m[0] = 1; // BOOTREQUEST
        m[1] = 1; // Ethernet
        m[2] = 6;
        m[4..8].copy_from_slice(&d.xid.to_be_bytes());
        m[10] = 0x80; // broadcast flag: we have no address yet
        m[28..34].copy_from_slice(&self.mac);
        m[236..240].copy_from_slice(&[99, 130, 83, 99]);
        m.extend_from_slice(&[53, 1, kind]);
        if let Some((ip, server)) = requested {
            m.extend_from_slice(&[50, 4]);
            m.extend_from_slice(&ip.to_be_bytes());
            m.extend_from_slice(&[54, 4]);
            m.extend_from_slice(&server.to_be_bytes());
        }
        let host: Vec<u8> = d.hostname.bytes().take(32).collect();
        if !host.is_empty() {
            m.extend_from_slice(&[12, host.len() as u8]);
            m.extend_from_slice(&host);
        }
        m.extend_from_slice(&[55, 4, 1, 3, 6, 51, 255]);
        // UDP + IP built by hand: source 0.0.0.0, destination broadcast.
        let len = 8 + m.len();
        let mut u = Vec::with_capacity(len);
        u.extend_from_slice(&CLIENT.to_be_bytes());
        u.extend_from_slice(&SERVER.to_be_bytes());
        u.extend_from_slice(&(len as u16).to_be_bytes());
        u.extend_from_slice(&[0, 0]);
        u.extend_from_slice(&m);
        let c = checksum(&u, super::pseudo_sum(0, u32::MAX, PROTO_UDP, len));
        u[6..8].copy_from_slice(&(if c == 0 { 0xFFFF } else { c }).to_be_bytes());
        let mut h = [0u8; 20];
        h[0] = 0x45;
        h[2..4].copy_from_slice(&((20 + u.len()) as u16).to_be_bytes());
        h[8] = 64;
        h[9] = PROTO_UDP;
        h[16..20].copy_from_slice(&u32::MAX.to_be_bytes());
        let c = checksum(&h, 0);
        h[10..12].copy_from_slice(&c.to_be_bytes());
        let mut pkt = h.to_vec();
        pkt.extend_from_slice(&u);
        let _ = self.send_frame(BROADCAST, ETH_IPV4, &pkt);
    }

    /// Is a DHCP exchange in progress (accept packets not yet addressed to us)?
    pub(super) fn dhcp_listening(&self) -> bool {
        self.dhcp
            .as_ref()
            .is_some_and(|d| !matches!(d.state, State::Bound { .. } | State::Gave))
    }

    pub(super) fn dhcp_receive(&mut self, b: &[u8]) {
        let Some(d) = &self.dhcp else { return };
        let Some(r) = parse(b, d.xid) else { return };
        let now = crate::time::ticks();
        match (d.state, r.kind) {
            (State::Selecting, 2) => {
                let server = r.server.unwrap_or(0);
                let d = self.dhcp.as_mut().unwrap();
                d.state = State::Requesting {
                    offered: r.yiaddr,
                    server,
                };
                d.tries = 0;
                self.dhcp_send(3, Some((r.yiaddr, server)));
                self.dhcp.as_mut().unwrap().next_send = now + RETRY_TICKS;
            }
            (State::Requesting { offered, server }, 5) => {
                if r.yiaddr != offered || offered == 0 || (server != 0 && r.server != Some(server))
                {
                    return;
                }
                let old = super::config();
                let mask = r.mask.unwrap_or(0xFFFF_FF00);
                if mask == 0 || mask.leading_ones() != mask.count_ones() {
                    return;
                }
                // A renewal may name the same gateway IP on a new device.
                self.forget_neighbours();
                let c = Config {
                    ip: r.yiaddr,
                    mask,
                    gateway: r.router.unwrap_or(old.gateway),
                    dns: r.dns.unwrap_or(old.dns),
                };
                let lease = r.lease.unwrap_or(3600).max(60) as u64;
                let first = old.ip != offered;
                set_config(c);
                self.dhcp.as_mut().unwrap().state = State::Bound {
                    renew_at: now + lease * 100 / 2,
                };
                if first {
                    crate::kprintln!(
                        "[net] DHCP: {} / {} gateway {} dns {} (lease {} s)",
                        Ip(c.ip),
                        Ip(c.mask),
                        Ip(c.gateway),
                        Ip(c.dns),
                        lease
                    );
                }
            }
            (State::Requesting { .. }, 6) => {
                let d = self.dhcp.as_mut().unwrap();
                d.state = State::Selecting; // NAK: start over
                d.next_send = now;
            }
            _ => {}
        }
    }

    /// Retransmit, renew, or give up and use the static settings.
    pub(super) fn dhcp_timer(&mut self, now: u64) {
        // A cable plugged in (or out): say so; plugged in, ask for an
        // address again (the static fallback is not a real connection).
        // Another device (cable or Wi-Fi) or another Wi-Fi network: new
        // address, forget the neighbours, ask DHCP from the start.
        let (mac, network) = (self.dev.mac(), self.dev.network_id());
        if mac != self.mac || network != self.network {
            self.mac = mac;
            self.network = network;
            self.forget_neighbours();
            if let Some(d) = self.dhcp.as_mut() {
                d.state = State::Selecting;
                d.tries = 0;
                d.next_send = now;
                set_config(Config {
                    ip: 0,
                    ..super::static_config()
                });
            }
        }
        let link = self.dev.link();
        if link != self.link {
            self.forget_neighbours();
            if self.link.is_some() || link == Some(false) {
                crate::kprintln!(
                    "[net] link {}",
                    if link == Some(true) { "up" } else { "down" }
                );
            }
            if link == Some(true)
                && let Some(d) = self.dhcp.as_mut()
                && !matches!(d.state, State::Bound { .. })
            {
                d.state = State::Selecting;
                d.tries = 0;
                d.next_send = now;
            }
            self.link = link;
        }
        let Some(d) = &self.dhcp else { return };
        match d.state {
            State::Bound { renew_at } if now >= renew_at => {
                let c = super::config();
                let d = self.dhcp.as_mut().unwrap();
                d.xid = crate::random::u32();
                d.state = State::Requesting {
                    offered: c.ip,
                    server: 0,
                };
                d.tries = 0;
                d.next_send = now;
            }
            State::Selecting | State::Requesting { .. } if now >= d.next_send => {
                if d.tries >= MAX_TRIES {
                    if !matches!(d.state, State::Requesting { .. }) || super::config().ip == 0 {
                        let s = super::static_config();
                        set_config(s);
                        crate::kprintln!(
                            "[net] DHCP: no answer; static {} / {}",
                            Ip(s.ip),
                            Ip(s.mask)
                        );
                    }
                    self.dhcp.as_mut().unwrap().state = State::Gave;
                    return;
                }
                let req = match d.state {
                    State::Requesting { offered, server } => Some((offered, server)),
                    _ => None,
                };
                self.dhcp_send(if req.is_some() { 3 } else { 1 }, req);
                let d = self.dhcp.as_mut().unwrap();
                d.tries += 1;
                d.next_send = now + RETRY_TICKS;
            }
            _ => {}
        }
    }
}
