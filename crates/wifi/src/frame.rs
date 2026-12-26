// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! 802.11 frames: reading beacons and replies, building management
//! frames, and turning Ethernet frames into protected data frames and back.
//!
//! Everything here reads bytes that anyone nearby can send, so no parser
//! indexes without checking the length first.

use crate::crypto::{ccm_open, ccm_seal};
use alloc::vec::Vec;

pub type Mac = [u8; 6];
pub const BROADCAST: Mac = [0xff; 6];

// Frame control, first byte: type and subtype.
pub const ASSOC_REQ: u8 = 0x00;
pub const ASSOC_RESP: u8 = 0x10;
pub const PROBE_RESP: u8 = 0x50;
pub const BEACON: u8 = 0x80;
pub const DISASSOC: u8 = 0xa0;
pub const AUTH: u8 = 0xb0;
pub const DEAUTH: u8 = 0xc0;
pub const DATA: u8 = 0x08;
pub const QOS_DATA: u8 = 0x88;

// Frame control, second byte.
pub const TO_DS: u8 = 0x01;
pub const FROM_DS: u8 = 0x02;
pub const PROTECTED: u8 = 0x40;

pub const ETH_EAPOL: u16 = 0x888e;

/// Suites (00-0F-AC:n).
pub const CIPHER_CCMP: u32 = 0x000f_ac04;
pub const CIPHER_TKIP: u32 = 0x000f_ac02;
pub const AKM_PSK: u32 = 0x000f_ac02;

pub fn mac_at(b: &[u8], o: usize) -> Option<Mac> {
    b.get(o..o + 6)?.try_into().ok()
}

fn le16(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
}

/// Information elements (id, body) after a fixed part.
pub fn elements(mut b: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    core::iter::from_fn(move || {
        let (&id, rest) = b.split_first()?;
        let (&len, rest) = rest.split_first()?;
        let body = rest.get(..len as usize)?;
        b = &rest[len as usize..];
        Some((id, body))
    })
}

/// What an access point announces about its security (the RSN element).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rsn {
    pub group: u32,
    pub pairwise: Vec<u32>,
    pub akm: Vec<u32>,
    pub caps: u16,
}

impl Rsn {
    pub fn parse(b: &[u8]) -> Option<Rsn> {
        if le16(b, 0)? != 1 {
            return None;
        }
        let suite = |o: usize| Some(u32::from_be_bytes(b.get(o..o + 4)?.try_into().ok()?));
        // Missing fields take their defaults (CCMP, PSK... per 9.4.2.24).
        let group = suite(2).unwrap_or(CIPHER_CCMP);
        let mut o = 6;
        let list = |o: &mut usize| -> Option<Vec<u32>> {
            let n = le16(b, *o)? as usize;
            *o += 2;
            let mut v = Vec::new();
            for _ in 0..n.min(16) {
                v.push(suite(*o)?);
                *o += 4;
            }
            Some(v)
        };
        let pairwise = if b.len() > o {
            list(&mut o)?
        } else {
            alloc::vec![CIPHER_CCMP]
        };
        let akm = if b.len() > o {
            list(&mut o)?
        } else {
            alloc::vec![0x000f_ac01]
        };
        let caps = le16(b, o).unwrap_or(0);
        Some(Rsn {
            group,
            pairwise,
            akm,
            caps,
        })
    }

    /// Why we cannot join, if we cannot.
    pub fn unsupported(&self) -> Option<&'static str> {
        if !self.akm.contains(&AKM_PSK) {
            return Some("not WPA2-Personal (needs 802.1X or WPA3)");
        }
        if !self.pairwise.contains(&CIPHER_CCMP) {
            return Some("no AES-CCMP (TKIP only)");
        }
        if self.group != CIPHER_CCMP {
            return Some("group cipher is TKIP (mixed WPA/WPA2 mode)");
        }
        if self.caps & 0x40 != 0 {
            return Some("requires management frame protection (802.11w)");
        }
        None
    }
}

/// Our own RSN element: WPA2-PSK, CCMP for both.
pub fn our_rsn_ie() -> Vec<u8> {
    let mut v = alloc::vec![48, 20, 1, 0];
    v.extend_from_slice(&CIPHER_CCMP.to_be_bytes());
    v.extend_from_slice(&[1, 0]);
    v.extend_from_slice(&CIPHER_CCMP.to_be_bytes());
    v.extend_from_slice(&[1, 0]);
    v.extend_from_slice(&AKM_PSK.to_be_bytes());
    v.extend_from_slice(&[0, 0]);
    v
}

/// A network heard in a beacon or probe response.
#[derive(Clone, Debug)]
pub struct Bss {
    pub bssid: Mac,
    pub ssid: Vec<u8>,
    pub channel: u8,
    pub rssi: i8,
    pub privacy: bool,
    pub rsn: Option<Rsn>,
    /// The RSN element as sent (compared in message 3 of the handshake).
    pub rsn_ie: Vec<u8>,
    pub interval: u16,
    pub tsf: u64,
    pub rates: Vec<u8>,
    pub short_slot: bool,
    pub short_preamble: bool,
}

impl Bss {
    pub fn security(&self) -> &'static str {
        match (&self.rsn, self.privacy) {
            (Some(r), _) if r.unsupported().is_none() => "WPA2",
            (Some(_), _) => "WPA2 (unsupported mode)",
            (None, true) => "WEP/WPA1 (unsupported)",
            (None, false) => "open",
        }
    }
}

/// Read a beacon or probe response.
pub fn parse_beacon(f: &[u8], rssi: i8, rx_chan: u8) -> Option<Bss> {
    let ty = *f.first()?;
    if ty != BEACON && ty != PROBE_RESP {
        return None;
    }
    let bssid = mac_at(f, 16)?;
    let tsf = u64::from_le_bytes(f.get(24..32)?.try_into().ok()?);
    let interval = le16(f, 32)?;
    let cap = le16(f, 34)?;
    let mut bss = Bss {
        bssid,
        ssid: Vec::new(),
        channel: rx_chan,
        rssi,
        privacy: cap & 0x10 != 0,
        rsn: None,
        rsn_ie: Vec::new(),
        interval,
        tsf,
        rates: Vec::new(),
        short_slot: cap & 0x400 != 0,
        short_preamble: cap & 0x20 != 0,
    };
    for (id, body) in elements(f.get(36..)?) {
        match id {
            0 if body.len() <= 32 => bss.ssid = body.to_vec(),
            1 | 50 => bss.rates.extend_from_slice(body),
            3 if body.len() == 1 => bss.channel = body[0],
            48 => {
                bss.rsn = Rsn::parse(body);
                bss.rsn_ie = [&[48, body.len() as u8][..], body].concat();
            }
            _ => {}
        }
    }
    Some(bss)
}

/// The fixed management header.
fn mgmt(ty: u8, da: &Mac, sa: &Mac, bssid: &Mac, seq: u16) -> Vec<u8> {
    let mut f = Vec::with_capacity(64);
    f.extend_from_slice(&[ty, 0, 0, 0]);
    f.extend_from_slice(da);
    f.extend_from_slice(sa);
    f.extend_from_slice(bssid);
    f.extend_from_slice(&(seq << 4).to_le_bytes());
    f
}

/// Open System authentication, first frame.
pub fn auth_request(ap: &Mac, me: &Mac, seq: u16) -> Vec<u8> {
    let mut f = mgmt(AUTH, ap, me, ap, seq);
    f.extend_from_slice(&[0, 0, 1, 0, 0, 0]); // algorithm 0, seq 1, status 0
    f
}

/// The rates we offer: 802.11b and g (no 11n yet).
pub const OUR_RATES: [u8; 8] = [0x82, 0x84, 0x8b, 0x96, 0x0c, 0x12, 0x18, 0x24];
pub const OUR_XRATES: [u8; 4] = [0x30, 0x48, 0x60, 0x6c];

pub fn assoc_request(bss: &Bss, me: &Mac, seq: u16) -> Vec<u8> {
    let mut f = mgmt(ASSOC_REQ, &bss.bssid, me, &bss.bssid, seq);
    // Capability: ESS, privacy, short preamble and slot if the AP has them.
    let mut cap: u16 = 0x0001 | 0x0010;
    if bss.short_preamble {
        cap |= 0x20;
    }
    if bss.short_slot {
        cap |= 0x400;
    }
    f.extend_from_slice(&cap.to_le_bytes());
    f.extend_from_slice(&10u16.to_le_bytes()); // listen interval
    f.push(0);
    f.push(bss.ssid.len() as u8);
    f.extend_from_slice(&bss.ssid);
    f.extend_from_slice(&[1, OUR_RATES.len() as u8]);
    f.extend_from_slice(&OUR_RATES);
    f.extend_from_slice(&[50, OUR_XRATES.len() as u8]);
    f.extend_from_slice(&OUR_XRATES);
    f.extend_from_slice(&our_rsn_ie());
    f
}

/// Header length of a data frame (with QoS control, without address 4).
pub fn data_hdr_len(f: &[u8]) -> Option<usize> {
    let fc0 = *f.first()?;
    let fc1 = *f.get(1)?;
    let mut n = 24;
    if fc1 & (TO_DS | FROM_DS) == TO_DS | FROM_DS {
        n += 6;
    }
    if fc0 & 0x80 != 0 {
        n += 2;
    }
    (f.len() >= n).then_some(n)
}

/// CCMP's additional data and nonce for a frame header.
fn ccmp_aad_nonce(h: &[u8], pn: u64) -> (Vec<u8>, [u8; 13]) {
    let mut aad = Vec::with_capacity(30);
    aad.push(h[0] & 0x8f);
    aad.push((h[1] & !0x38) | PROTECTED);
    aad.extend_from_slice(&h[4..22]);
    aad.push(h[22] & 0x0f);
    aad.push(0);
    let mut prio = 0;
    let qos = h[0] & 0x80 != 0;
    let a4 = h[1] & 3 == 3;
    if a4 {
        aad.extend_from_slice(&h[24..30]);
    }
    if qos {
        let q = if a4 { 30 } else { 24 };
        prio = h[q] & 0x0f;
        aad.push(prio);
        aad.push(0);
    }
    let mut nonce = [0u8; 13];
    nonce[0] = prio;
    nonce[1..7].copy_from_slice(&h[10..16]);
    nonce[7..].copy_from_slice(&pn.to_be_bytes()[2..]);
    (aad, nonce)
}

/// Encrypt a data frame's body with CCMP. `f` is the header followed by
/// the plaintext; the result has the CCMP header and the MIC added.
pub fn ccmp_encrypt(f: &[u8], tk: &[u8; 16], pn: u64, key_id: u8) -> Option<Vec<u8>> {
    let hl = data_hdr_len(f)?;
    let mut out = f[..hl].to_vec();
    out[1] |= PROTECTED;
    let p = pn.to_le_bytes();
    out.extend_from_slice(&[p[0], p[1], 0, 0x20 | (key_id << 6), p[2], p[3], p[4], p[5]]);
    let (aad, nonce) = ccmp_aad_nonce(&out[..hl], pn);
    let mut body = f[hl..].to_vec();
    let tag = ccm_seal(tk, &nonce, &aad, &mut body);
    out.extend_from_slice(&body);
    out.extend_from_slice(&tag);
    Some(out)
}

/// Decrypt a CCMP-protected data frame. Returns (key id, packet number,
/// header + plaintext with the Protected bit cleared).
pub fn ccmp_decrypt(f: &[u8], key: impl Fn(u8) -> Option<[u8; 16]>) -> Option<(u8, u64, Vec<u8>)> {
    let hl = data_hdr_len(f)?;
    let iv = f.get(hl..hl + 8)?;
    if iv[3] & 0x20 == 0 || f.len() < hl + 16 {
        return None; // not CCMP (no extended IV) or too short
    }
    let kid = iv[3] >> 6;
    let pn = u64::from_le_bytes([iv[0], iv[1], iv[4], iv[5], iv[6], iv[7], 0, 0]);
    let tk = key(kid)?;
    let (aad, nonce) = ccmp_aad_nonce(&f[..hl], pn);
    let end = f.len() - 8;
    let mut body = f[hl + 8..end].to_vec();
    if !ccm_open(&tk, &nonce, &aad, &mut body, &f[end..]) {
        return None;
    }
    let mut out = f[..hl].to_vec();
    out[1] &= !PROTECTED;
    out.extend_from_slice(&body);
    Some((kid, pn, out))
}

const SNAP: [u8; 6] = [0xaa, 0xaa, 0x03, 0, 0, 0];

/// An Ethernet frame (dst, src, type, payload) as a plain data frame to
/// the access point (the caller encrypts it).
pub fn data_from_eth(eth: &[u8], me: &Mac, bssid: &Mac, seq: u16) -> Option<Vec<u8>> {
    let dst = mac_at(eth, 0)?;
    let ty = eth.get(12..14)?;
    let mut f = Vec::with_capacity(eth.len() + 24 + 8);
    f.extend_from_slice(&[DATA, TO_DS, 0, 0]);
    f.extend_from_slice(bssid);
    f.extend_from_slice(me);
    f.extend_from_slice(&dst);
    f.extend_from_slice(&(seq << 4).to_le_bytes());
    f.extend_from_slice(&SNAP);
    f.extend_from_slice(ty);
    f.extend_from_slice(&eth[14..]);
    Some(f)
}

/// A received (decrypted) data frame from the access point as an
/// Ethernet frame.
pub fn eth_from_data(f: &[u8]) -> Option<Vec<u8>> {
    let hl = data_hdr_len(f)?;
    if f[1] & (TO_DS | FROM_DS) != FROM_DS {
        return None; // stations only take frames from the AP
    }
    let body = f.get(hl..)?;
    if body.get(..6)? != SNAP {
        return None;
    }
    let mut e = Vec::with_capacity(body.len() + 8);
    e.extend_from_slice(&f[4..10]); // destination: address 1
    e.extend_from_slice(&f[16..22]); // source: address 3
    e.extend_from_slice(&body[6..]);
    Some(e)
}
