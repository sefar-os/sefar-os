// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The station: finds the chosen network, authenticates, associates, runs
//! the WPA2 4-way handshake, then encrypts and decrypts data (CCMP in
//! software, for unicast and group frames alike).
//!
//! Sans-I/O: the driver feeds it received frames, scan results and the
//! time, and carries out the `Action`s it asks for. Keys never leave it
//! except as the CCMP it applies; log lines never contain them.

use crate::crypto::{hmac_sha1, key_unwrap, ptk};
use crate::frame::*;
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

pub enum Action {
    /// Scan all 2.4 GHz channels; report with `scan_result` and `scan_done`.
    Scan,
    /// Tune to this network (channel and BSSID filter) before authenticating.
    Join(Bss),
    /// Associated: set the association ID, timing and the AP's node.
    Associated {
        aid: u16,
        bss: Bss,
    },
    /// Send a management frame (unencrypted).
    SendMgmt(Vec<u8>),
    /// Send a data frame (already encrypted when it must be).
    SendData(Vec<u8>),
    /// An Ethernet frame for the network stack.
    Deliver(Vec<u8>),
    /// Link up (keys installed) or down.
    Link(bool),
    Log(String),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Idle,
    Scanning,
    /// Tuned to the AP; authenticate at the deadline (after a beacon or two).
    Joining,
    Authenticating,
    Associating,
    Handshake,
    Connected,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            State::Idle => "idle",
            State::Scanning => "scanning",
            State::Joining => "joining",
            State::Authenticating => "authenticating",
            State::Associating => "associating",
            State::Handshake => "WPA2 handshake",
            State::Connected => "connected",
        }
    }
}

struct Keys {
    kck: [u8; 16],
    kek: [u8; 16],
    tk: [u8; 16],
    tx_pn: u64,
    rx_pn: u64,
}

struct Group {
    id: u8,
    key: [u8; 16],
    rx_pn: u64,
}

pub struct Station {
    pub me: Mac,
    pub state: State,
    target: Option<(Vec<u8>, [u8; 32])>,
    pub results: Vec<Bss>,
    pub bss: Option<Bss>,
    seq: u16,
    deadline: u64,
    tries: u32,
    /// Networks that refused us, skipped until the next connect.
    refused: Vec<Mac>,
    keys: Option<Keys>,
    /// Keys being agreed in the handshake (before message 4 is sent).
    pending: Option<Keys>,
    anonce: [u8; 32],
    snonce: [u8; 32],
    replay: Option<u64>,
    eapol_version: u8,
    group: Option<Group>,
    actions: VecDeque<Action>,
    random: Random,
    /// Protected frames that did not decrypt (wrong key or corrupted).
    pub rx_decrypt_fail: u64,
    /// Frames dropped by the replay check (packet number not newer).
    pub rx_replay: u64,
}

const EAPOL_KEY_LEN: usize = 99;
// Key information bits.
const KI_VERSION_AES: u16 = 2;
const KI_PAIRWISE: u16 = 1 << 3;
const KI_INSTALL: u16 = 1 << 6;
const KI_ACK: u16 = 1 << 7;
const KI_MIC: u16 = 1 << 8;
const KI_SECURE: u16 = 1 << 9;
const KI_ENCRYPTED: u16 = 1 << 12;

/// The source of random bytes (nonces).
pub type Random = Box<dyn FnMut(&mut [u8]) + Send>;

impl Station {
    pub fn new(me: Mac, random: Random) -> Station {
        Station {
            me,
            state: State::Idle,
            target: None,
            results: Vec::new(),
            bss: None,
            seq: 0,
            deadline: 0,
            tries: 0,
            refused: Vec::new(),
            keys: None,
            pending: None,
            anonce: [0; 32],
            snonce: [0; 32],
            replay: None,
            eapol_version: 2,
            group: None,
            actions: VecDeque::new(),
            random,
            rx_decrypt_fail: 0,
            rx_replay: 0,
        }
    }

    pub fn next_action(&mut self) -> Option<Action> {
        self.actions.pop_front()
    }

    fn log(&mut self, s: String) {
        self.actions.push_back(Action::Log(s));
    }

    fn next_seq(&mut self) -> u16 {
        self.seq = (self.seq + 1) & 0xfff;
        self.seq
    }

    pub fn target_ssid(&self) -> Option<&[u8]> {
        self.target.as_ref().map(|t| &t.0[..])
    }

    /// Join the network named `ssid` with this pre-shared key.
    pub fn connect(&mut self, ssid: &[u8], pmk: [u8; 32], now: u64) {
        if self.state == State::Connected
            && self
                .target
                .as_ref()
                .is_some_and(|t| t.0 == ssid && t.1 == pmk)
        {
            self.log("already connected".into());
            return;
        }
        // Leaving a network for another: tell the AP.
        self.drop_link(now, true);
        self.target = Some((ssid.to_vec(), pmk));
        self.refused.clear();
        self.start_scan(now);
    }

    /// Leave the network and forget the target.
    pub fn disconnect(&mut self, now: u64) {
        self.drop_link(now, true);
        self.target = None;
        self.state = State::Idle;
    }

    /// A scan for the list only (not to connect).
    pub fn scan(&mut self, now: u64) {
        if matches!(self.state, State::Idle | State::Scanning) {
            self.start_scan(now);
        }
    }

    fn start_scan(&mut self, now: u64) {
        self.state = State::Scanning;
        self.results.clear();
        self.deadline = now + 15_000; // in case the scan never ends
        self.actions.push_back(Action::Scan);
    }

    fn drop_link(&mut self, now: u64, send_deauth: bool) {
        let was_up = self.keys.is_some();
        if send_deauth
            && let Some(b) = &self.bss
            && matches!(
                self.state,
                State::Associating | State::Handshake | State::Connected
            )
        {
            let (bssid, me) = (b.bssid, self.me);
            let seq = self.next_seq();
            let mut f = alloc::vec![DEAUTH, 0, 0, 0];
            f.extend_from_slice(&bssid);
            f.extend_from_slice(&me);
            f.extend_from_slice(&bssid);
            f.extend_from_slice(&(seq << 4).to_le_bytes());
            f.extend_from_slice(&3u16.to_le_bytes()); // leaving
            self.actions.push_back(Action::SendMgmt(f));
        }
        self.keys = None;
        self.pending = None;
        self.group = None;
        self.replay = None;
        self.bss = None;
        if was_up {
            self.actions.push_back(Action::Link(false));
        }
        let _ = now;
    }

    pub fn scan_result(&mut self, bss: Bss) {
        if bss.ssid.iter().all(|&c| c == 0) {
            return; // hidden network
        }
        if let Some(i) = self.results.iter().position(|b| b.bssid == bss.bssid) {
            self.results[i] = bss;
        } else if self.results.len() < 64 {
            self.results.push(bss);
        }
    }

    pub fn scan_done(&mut self, now: u64) {
        if self.state != State::Scanning {
            return;
        }
        self.log(format!("scan: {} network(s) found", self.results.len()));
        let Some((ssid, _)) = &self.target else {
            self.state = State::Idle;
            return;
        };
        let best = self
            .results
            .iter()
            .filter(|b| &b.ssid == ssid && !self.refused.contains(&b.bssid))
            .max_by_key(|b| b.rssi)
            .cloned();
        let name = String::from_utf8_lossy(ssid).into_owned();
        match best {
            None => {
                self.log(format!("\"{name}\" not in range; scanning again in 10 s"));
                self.state = State::Idle;
                self.deadline = now + 10_000;
            }
            Some(b) => match b.rsn.as_ref().map(|r| r.unsupported()) {
                Some(Some(why)) => {
                    self.log(format!("\"{name}\": cannot join: {why}"));
                    self.target = None;
                    self.state = State::Idle;
                }
                None => {
                    self.log(format!(
                        "\"{name}\": not WPA2 (open or WEP networks are not joined)"
                    ));
                    self.target = None;
                    self.state = State::Idle;
                }
                Some(None) => {
                    self.log(format!(
                        "joining \"{name}\" ({}) on channel {}, signal {} dBm",
                        mac_str(&b.bssid),
                        b.channel,
                        b.rssi
                    ));
                    self.bss = Some(b.clone());
                    self.state = State::Joining;
                    self.tries = 0;
                    self.deadline = now + 300;
                    self.actions.push_back(Action::Join(b));
                }
            },
        }
    }

    /// Time passes (milliseconds, any monotonic origin).
    pub fn tick(&mut self, now: u64) {
        if now < self.deadline {
            return;
        }
        match self.state {
            State::Idle if self.target.is_some() && self.deadline != 0 => {
                self.deadline = 0;
                self.start_scan(now);
            }
            State::Scanning => {
                self.log("scan did not finish; trying again".into());
                self.start_scan(now);
            }
            State::Joining | State::Authenticating => self.retry(now, true),
            State::Associating => self.retry(now, false),
            State::Handshake => self.fail(now, "no WPA2 handshake from the AP (wrong password?)"),
            _ => {}
        }
    }

    fn retry(&mut self, now: u64, auth: bool) {
        self.tries += 1;
        if self.tries > 3 {
            let what = if auth {
                "authentication"
            } else {
                "association"
            };
            return self.fail(now, &format!("no answer to {what}"));
        }
        let Some(b) = self.bss.clone() else { return };
        let seq = self.next_seq();
        let f = if auth {
            self.state = State::Authenticating;
            auth_request(&b.bssid, &self.me, seq)
        } else {
            assoc_request(&b, &self.me, seq)
        };
        self.actions.push_back(Action::SendMgmt(f));
        self.deadline = now + 500;
    }

    /// Give up on this AP: try another (or the same later).
    fn fail(&mut self, now: u64, why: &str) {
        self.log(format!("connection failed: {why}"));
        if let Some(b) = &self.bss {
            let id = b.bssid;
            self.refused.push(id);
        }
        self.drop_link(now, true);
        self.state = State::Idle;
        self.deadline = now + 3_000;
        if self.refused.len() > 4 {
            self.refused.clear();
            self.deadline = now + 30_000;
        }
    }

    /// The driver noticed the AP went silent (missed beacons).
    pub fn beacon_lost(&mut self, now: u64) {
        if self.state == State::Connected {
            self.log("the access point stopped answering; reconnecting".into());
            self.drop_link(now, false);
            self.state = State::Idle;
            self.deadline = now + 1_000;
        }
    }

    /// A received frame (management or data), as the hardware gave it.
    pub fn rx(&mut self, f: &[u8], now: u64) {
        let Some(&fc0) = f.first() else { return };
        match fc0 & 0x0c {
            0x00 => self.rx_mgmt(f, now),
            0x08 => self.rx_data(f, now),
            _ => {}
        }
    }

    fn is_from_ap(&self, f: &[u8]) -> bool {
        self.bss
            .as_ref()
            .is_some_and(|b| mac_at(f, 10) == Some(b.bssid))
            && mac_at(f, 4) == Some(self.me)
    }

    fn rx_mgmt(&mut self, f: &[u8], now: u64) {
        let ty = f[0];
        if !self.is_from_ap(f) {
            return;
        }
        let body = f.get(24..).unwrap_or(&[]);
        let u16_at = |o: usize| body.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
        match ty {
            AUTH if self.state == State::Authenticating => {
                let (alg, seq, status) = (u16_at(0), u16_at(2), u16_at(4));
                if alg != Some(0) || seq != Some(2) {
                    return;
                }
                if status != Some(0) {
                    return self.fail(
                        now,
                        &format!("authentication refused (status {})", status.unwrap_or(0)),
                    );
                }
                self.log("authenticated".into());
                self.state = State::Associating;
                self.tries = 0;
                self.retry(now, false);
                self.tries = 0;
            }
            ASSOC_RESP if self.state == State::Associating => {
                let (status, aid) = (u16_at(2), u16_at(4));
                if status != Some(0) {
                    return self.fail(
                        now,
                        &format!("association refused (status {})", status.unwrap_or(0)),
                    );
                }
                let aid = aid.unwrap_or(0) & 0x3fff;
                self.log(format!(
                    "associated (AID {aid}); waiting for the WPA2 handshake"
                ));
                let bss = self.bss.clone().unwrap();
                self.actions.push_back(Action::Associated { aid, bss });
                self.state = State::Handshake;
                self.deadline = now + 5_000;
            }
            DEAUTH | DISASSOC if self.state != State::Idle && self.state != State::Scanning => {
                let reason = u16_at(0).unwrap_or(0);
                let what = if ty == DEAUTH {
                    "deauthenticated"
                } else {
                    "disassociated"
                };
                if self.state == State::Handshake && (reason == 15 || reason == 2) {
                    // 15: 4-way handshake timeout: the AP did not accept
                    // our MIC, which is what a wrong password looks like.
                    self.log(format!(
                        "{what} by the AP during the handshake (reason {reason}): wrong password?"
                    ));
                } else {
                    self.log(format!("{what} by the AP (reason {reason})"));
                }
                let connected = self.state == State::Connected;
                self.drop_link(now, false);
                self.state = State::Idle;
                self.deadline = now + if connected { 1_000 } else { 5_000 };
            }
            _ => {}
        }
    }

    fn rx_data(&mut self, f: &[u8], now: u64) {
        if !matches!(self.state, State::Handshake | State::Connected) {
            return;
        }
        // From our AP only (address 2), to us or to everyone.
        let Some(b) = &self.bss else { return };
        if mac_at(f, 10) != Some(b.bssid) {
            return;
        }
        let Some(a1) = mac_at(f, 4) else { return };
        let group = a1[0] & 1 != 0;
        if !group && a1 != self.me {
            return;
        }
        let plain;
        let protected = f.get(1).is_some_and(|&c| c & PROTECTED != 0);
        let f = if protected {
            let r = if group {
                let g = &self.group;
                ccmp_decrypt(f, |kid| g.as_ref().filter(|g| g.id == kid).map(|g| g.key))
            } else {
                let k = &self.keys;
                ccmp_decrypt(f, |_| k.as_ref().map(|k| k.tk))
            };
            let Some((_, pn, p)) = r else {
                self.rx_decrypt_fail += 1;
                return;
            };
            // Replays (and reordered old frames) are dropped.
            let last = if group {
                &mut self.group.as_mut().unwrap().rx_pn
            } else {
                &mut self.keys.as_mut().unwrap().rx_pn
            };
            if pn <= *last {
                self.rx_replay += 1;
                return;
            }
            *last = pn;
            plain = p;
            &plain[..]
        } else {
            f
        };
        let Some(eth) = eth_from_data(f) else { return };
        if eth.len() < 14 {
            return;
        }
        if u16::from_be_bytes([eth[12], eth[13]]) == ETH_EAPOL {
            // Only the initial exchange precedes link protection.
            if !group && (protected || (self.state == State::Handshake && self.keys.is_none())) {
                self.eapol(&eth[14..], now);
            }
        } else if self.state == State::Connected && !protected {
            // Unprotected data after the keys are set: refused.
        } else if self.state == State::Connected {
            self.actions.push_back(Action::Deliver(eth));
        }
    }

    /// An Ethernet frame from the network stack, to send.
    pub fn send_eth(&mut self, eth: &[u8]) {
        if self.state != State::Connected {
            return;
        }
        self.send_data(eth);
    }

    fn send_data(&mut self, eth: &[u8]) {
        let Some(b) = &self.bss else { return };
        let bssid = b.bssid;
        let seq = self.next_seq();
        let Some(f) = data_from_eth(eth, &self.me, &bssid, seq) else {
            return;
        };
        let out = match self.keys.as_mut() {
            Some(k) => {
                k.tx_pn += 1;
                match ccmp_encrypt(&f, &k.tk, k.tx_pn, 0) {
                    Some(c) => c,
                    None => return,
                }
            }
            None if self.state == State::Handshake
                && eth.get(12..14) == Some(&ETH_EAPOL.to_be_bytes()[..]) =>
            {
                f
            }
            None => return,
        };
        self.actions.push_back(Action::SendData(out));
    }

    fn send_eapol(&mut self, eapol: Vec<u8>) {
        let Some(b) = &self.bss else { return };
        let mut eth = Vec::with_capacity(14 + eapol.len());
        eth.extend_from_slice(&b.bssid);
        eth.extend_from_slice(&self.me);
        eth.extend_from_slice(&ETH_EAPOL.to_be_bytes());
        eth.extend_from_slice(&eapol);
        self.send_data(&eth);
    }

    /// Build an EAPOL-Key frame; the MIC is added with `kck`.
    fn eapol_key(
        &self,
        info: u16,
        replay: u64,
        nonce: &[u8; 32],
        data: &[u8],
        kck: &[u8; 16],
    ) -> Vec<u8> {
        let mut k = Vec::with_capacity(EAPOL_KEY_LEN + data.len());
        k.push(self.eapol_version);
        k.push(3);
        k.extend_from_slice(&((95 + data.len()) as u16).to_be_bytes());
        k.push(2); // RSN key descriptor
        k.extend_from_slice(&info.to_be_bytes());
        k.extend_from_slice(&0u16.to_be_bytes());
        k.extend_from_slice(&replay.to_be_bytes());
        k.extend_from_slice(nonce);
        k.extend_from_slice(&[0; 16 + 8 + 8 + 16]); // IV, RSC, reserved, MIC
        k.extend_from_slice(&(data.len() as u16).to_be_bytes());
        k.extend_from_slice(data);
        let mic = hmac_sha1(kck, &k);
        k[81..97].copy_from_slice(&mic[..16]);
        k
    }

    fn mic_ok(frame: &[u8], kck: &[u8; 16]) -> bool {
        let mut z = frame.to_vec();
        let got: [u8; 16] = frame[81..97].try_into().unwrap();
        z[81..97].fill(0);
        let want = hmac_sha1(kck, &z);
        got.iter()
            .zip(&want[..16])
            .fold(0u8, |a, (x, y)| a | (x ^ y))
            == 0
    }

    fn install_group(&mut self, mut next: Group) {
        if let Some(previous) = &self.group
            && previous.key == next.key
        {
            next.rx_pn = previous.rx_pn;
        }
        self.group = Some(next);
    }

    fn eapol(&mut self, p: &[u8], now: u64) {
        // EAPOL header, then the key descriptor.
        if p.len() < EAPOL_KEY_LEN || p[1] != 3 || p[4] != 2 {
            return;
        }
        let body_len = u16::from_be_bytes([p[2], p[3]]) as usize;
        let Some(p) = p.get(..4 + body_len) else {
            return;
        };
        if p.len() < EAPOL_KEY_LEN {
            return;
        }
        let info = u16::from_be_bytes([p[5], p[6]]);
        if info & 7 != KI_VERSION_AES {
            return self.log(format!("EAPOL-Key version {} not supported", info & 7));
        }
        let replay = u64::from_be_bytes(p[9..17].try_into().unwrap());
        let nonce: [u8; 32] = p[17..49].try_into().unwrap();
        let dlen = u16::from_be_bytes([p[97], p[98]]) as usize;
        let Some(data) = p.get(99..99 + dlen) else {
            return;
        };
        // Only authenticated messages advance the committed counter.
        if self.replay.is_some_and(|r| replay <= r) {
            return;
        }
        self.eapol_version = p[0].clamp(1, 2);
        let pairwise = info & KI_PAIRWISE != 0;
        if pairwise && info & KI_ACK != 0 && info & KI_MIC == 0 {
            // Message 1: the AP's nonce. Derive the PTK; answer with ours.
            let Some((_, pmk)) = &self.target else { return };
            let Some(b) = &self.bss else { return };
            let pmk = *pmk;
            let bssid = b.bssid;
            if self.snonce == [0; 32] || self.anonce != nonce {
                let mut s = [0u8; 32];
                (self.random)(&mut s);
                self.snonce = s;
            }
            self.anonce = nonce;
            let t = ptk(&pmk, &bssid, &self.me, &self.anonce, &self.snonce);
            let k = Keys {
                kck: t[..16].try_into().unwrap(),
                kek: t[16..32].try_into().unwrap(),
                tk: t[32..].try_into().unwrap(),
                tx_pn: 0,
                rx_pn: 0,
            };
            let m2 = self.eapol_key(
                KI_VERSION_AES | KI_PAIRWISE | KI_MIC,
                replay,
                &self.snonce.clone(),
                &our_rsn_ie(),
                &k.kck,
            );
            self.pending = Some(k);
            self.log("WPA2: message 1 received, message 2 sent".into());
            self.send_eapol(m2);
        } else if pairwise && info & (KI_ACK | KI_MIC | KI_INSTALL) == KI_ACK | KI_MIC | KI_INSTALL
        {
            // Message 3: keys confirmed; carries the group key.
            let Some(k) = self.pending.as_ref().or(self.keys.as_ref()) else {
                return;
            };
            if nonce != self.anonce || !Self::mic_ok(p, &k.kck) {
                return self.log("WPA2: message 3 refused (MIC or nonce wrong)".into());
            }
            let Some(kd) = (if info & KI_ENCRYPTED != 0 {
                key_unwrap(&k.kek, data)
            } else {
                None
            }) else {
                return self.log("WPA2: message 3 key data could not be decrypted".into());
            };
            // The AP's RSN element must be the one it advertised
            // (a downgrade check).
            let rsn = elements(&kd).find(|(id, _)| *id == 48);
            let advertised = self
                .bss
                .as_ref()
                .map(|b| b.rsn_ie.clone())
                .unwrap_or_default();
            if let Some((_, body)) = rsn
                && [&[48, body.len() as u8][..], body].concat() != advertised
            {
                return self.fail(
                    now,
                    "WPA2: the AP's security settings differ from its beacon",
                );
            }
            let Some(g) = gtk_kde(&kd) else {
                return self.fail(now, "WPA2: no group key in message 3");
            };
            self.replay = Some(replay);
            let m4 = self.eapol_key(
                KI_VERSION_AES | KI_PAIRWISE | KI_MIC | KI_SECURE,
                replay,
                &[0; 32],
                &[],
                &k.kck,
            );
            // Message 4 goes out before the key is used.
            self.send_eapol(m4);
            if let Some(next) = self.pending.take()
                && !self
                    .keys
                    .as_ref()
                    .is_some_and(|active| active.tk == next.tk)
            {
                self.keys = Some(next);
            }
            self.install_group(g);
            self.snonce = [0; 32];
            if self.state != State::Connected {
                self.state = State::Connected;
                let name = self
                    .target
                    .as_ref()
                    .map(|t| String::from_utf8_lossy(&t.0).into_owned());
                self.log(format!(
                    "connected to \"{}\" (WPA2, CCMP)",
                    name.unwrap_or_default()
                ));
                self.actions.push_back(Action::Link(true));
            }
        } else if !pairwise && info & (KI_ACK | KI_MIC) == KI_ACK | KI_MIC {
            // Group key update.
            let Some(k) = &self.keys else { return };
            if !Self::mic_ok(p, &k.kck) {
                return;
            }
            let Some(kd) = key_unwrap(&k.kek, data) else {
                return;
            };
            let Some(g) = gtk_kde(&kd).or_else(|| {
                // Some APs send the bare key, the index in key info.
                (kd.len() >= 16).then(|| Group {
                    id: ((info >> 4) & 3) as u8,
                    key: kd[..16].try_into().unwrap(),
                    rx_pn: 0,
                })
            }) else {
                return;
            };
            let kck = k.kck;
            self.replay = Some(replay);
            self.install_group(g);
            let reply = self.eapol_key(
                KI_VERSION_AES | KI_MIC | KI_SECURE,
                replay,
                &[0; 32],
                &[],
                &kck,
            );
            self.send_eapol(reply);
            self.log("WPA2: group key renewed".into());
        }
    }
}

/// The group key KDE (dd, len, 00-0F-AC, 1, key id, 0, key) in key data.
fn gtk_kde(kd: &[u8]) -> Option<Group> {
    elements(kd).find_map(|(id, b)| {
        if id != 0xdd || b.len() < 6 + 16 || b[..4] != [0x00, 0x0f, 0xac, 0x01] {
            return None;
        }
        Some(Group {
            id: b[4] & 3,
            key: b[6..22].try_into().ok()?,
            rx_pn: 0,
        })
    })
}

pub fn mac_str(m: &Mac) -> String {
    format!(
        "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
        m[0], m[1], m[2], m[3], m[4], m[5]
    )
}

#[cfg(test)]
mod key_lifecycle {
    use super::*;

    #[test]
    fn unchanged_group_preserves_packet_number() {
        let mut station = Station::new([0; 6], Box::new(|bytes| bytes.fill(1)));
        let group = |byte, rx_pn| Group {
            id: 1,
            key: [byte; 16],
            rx_pn,
        };
        station.install_group(group(1, 47));
        station.install_group(group(1, 0));
        assert_eq!(station.group.as_ref().unwrap().rx_pn, 47);
        station.install_group(group(2, 0));
        assert_eq!(station.group.as_ref().unwrap().rx_pn, 0);
    }
}
