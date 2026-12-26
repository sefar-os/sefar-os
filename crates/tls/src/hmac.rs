// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! HMAC (RFC 2104) and HKDF (RFC 5869), and TLS 1.3's HKDF-Expand-Label
//! (RFC 8446 section 7.1).

use crate::sha2::Hash;
use alloc::vec::Vec;

#[derive(Clone)]
pub struct Hmac<H: Hash> {
    inner: H,
    outer: H,
}

impl<H: Hash> Hmac<H> {
    pub fn new(key: &[u8]) -> Self {
        let mut k = if key.len() > H::BLOCK {
            H::digest(key)
        } else {
            key.to_vec()
        };
        k.resize(H::BLOCK, 0);
        let mut inner = H::new();
        let mut outer = H::new();
        let ipad: Vec<u8> = k.iter().map(|b| b ^ 0x36).collect();
        let opad: Vec<u8> = k.iter().map(|b| b ^ 0x5c).collect();
        inner.update(&ipad);
        outer.update(&opad);
        Hmac { inner, outer }
    }
    pub fn update(&mut self, data: &[u8]) {
        self.inner.update(data);
    }
    pub fn finish(self) -> Vec<u8> {
        let mut o = self.outer;
        o.update(&self.inner.finish());
        o.finish()
    }
}

pub fn hmac<H: Hash>(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut m = Hmac::<H>::new(key);
    m.update(data);
    m.finish()
}

/// HKDF-Extract: a pseudorandom key from `salt` and input keying material.
pub fn extract<H: Hash>(salt: &[u8], ikm: &[u8]) -> Vec<u8> {
    let zero = alloc::vec![0u8; H::OUT];
    hmac::<H>(if salt.is_empty() { &zero } else { salt }, ikm)
}

/// HKDF-Expand: `len` bytes (at most 255 hash lengths) from `prk`.
pub fn expand<H: Hash>(prk: &[u8], info: &[u8], len: usize) -> Vec<u8> {
    assert!(len <= 255 * H::OUT);
    let mut out = Vec::with_capacity(len);
    let mut t: Vec<u8> = Vec::new();
    let mut i = 1u8;
    while out.len() < len {
        let mut m = Hmac::<H>::new(prk);
        m.update(&t);
        m.update(info);
        m.update(&[i]);
        t = m.finish();
        out.extend_from_slice(&t);
        i = i.wrapping_add(1);
    }
    out.truncate(len);
    out
}

/// HKDF-Expand-Label(secret, "tls13 " + label, context, len).
pub fn expand_label<H: Hash>(secret: &[u8], label: &str, context: &[u8], len: usize) -> Vec<u8> {
    let full = 6 + label.len();
    let mut info = Vec::with_capacity(4 + full + context.len());
    info.extend_from_slice(&(len as u16).to_be_bytes());
    info.push(full as u8);
    info.extend_from_slice(b"tls13 ");
    info.extend_from_slice(label.as_bytes());
    info.push(context.len() as u8);
    info.extend_from_slice(context);
    expand::<H>(secret, &info, len)
}

/// Compare in constant time (for tags and Finished values).
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}
