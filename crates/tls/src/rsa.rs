// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! RSA signature verification: PKCS#1 v1.5 and PSS (RFC 8017).

use crate::bignum::{Mont, to_be};
use crate::hmac::ct_eq;
use crate::sha2::{Hash, Sha256, Sha384, Sha512};
use alloc::vec::Vec;

/// The hashes RSA signatures here may use.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HashAlg {
    Sha256,
    Sha384,
    Sha512,
}

impl HashAlg {
    pub fn digest(self, m: &[u8]) -> Vec<u8> {
        match self {
            HashAlg::Sha256 => Sha256::digest(m),
            HashAlg::Sha384 => Sha384::digest(m),
            HashAlg::Sha512 => Sha512::digest(m),
        }
    }
    pub fn output_len(self) -> usize {
        match self {
            HashAlg::Sha256 => 32,
            HashAlg::Sha384 => 48,
            HashAlg::Sha512 => 64,
        }
    }
    fn digest_info(self) -> &'static [u8] {
        match self {
            HashAlg::Sha256 => &[
                0x30, 0x31, 0x30, 0x0d, 6, 9, 0x60, 0x86, 0x48, 1, 0x65, 3, 4, 2, 1, 5, 0, 4, 0x20,
            ],
            HashAlg::Sha384 => &[
                0x30, 0x41, 0x30, 0x0d, 6, 9, 0x60, 0x86, 0x48, 1, 0x65, 3, 4, 2, 2, 5, 0, 4, 0x30,
            ],
            HashAlg::Sha512 => &[
                0x30, 0x51, 0x30, 0x0d, 6, 9, 0x60, 0x86, 0x48, 1, 0x65, 3, 4, 2, 3, 5, 0, 4, 0x40,
            ],
        }
    }
}

/// A public key: modulus and exponent, big-endian.
pub struct PublicKey<'a> {
    pub n: &'a [u8],
    pub e: &'a [u8],
}

/// Keys smaller than this are refused.
const MIN_BITS: usize = 2048;
const MAX_BITS: usize = 8192;

impl PublicKey<'_> {
    /// s^e mod n as `len(n)` bytes: the encoded message.
    fn recover(&self, sig: &[u8]) -> Option<Vec<u8>> {
        let n = &self.n[self.n.iter().position(|&b| b != 0)?..];
        let bits = n.len() * 8 - n[0].leading_zeros() as usize;
        if !(MIN_BITS..=MAX_BITS).contains(&bits) || sig.len() != n.len() {
            return None;
        }
        let e = &self.e[self.e.iter().position(|&b| b != 0)?..];
        if e.len() > 4 || e[e.len() - 1] & 1 == 0 || e == [1] {
            return None;
        }
        let m = Mont::new(n)?;
        let s = m.parse(sig)?;
        let r = m.from(&m.pow(&m.to(&s), e));
        Some(to_be(&r, n.len()))
    }

    /// PKCS#1 v1.5 (RSASSA-PKCS1-v1_5): rebuild the encoding and compare.
    pub fn verify_pkcs1(&self, hash: HashAlg, msg: &[u8], sig: &[u8]) -> bool {
        let Some(em) = self.recover(sig) else {
            return false;
        };
        let t: Vec<u8> = [hash.digest_info(), &hash.digest(msg)].concat();
        if em.len() < t.len() + 11 {
            return false;
        }
        let mut want = alloc::vec![0xffu8; em.len()];
        want[0] = 0;
        want[1] = 1;
        let ps_end = em.len() - t.len();
        want[ps_end - 1] = 0;
        want[ps_end..].copy_from_slice(&t);
        ct_eq(&em, &want)
    }

    /// PSS with MGF1 over the same hash. `salt_len` None accepts any.
    pub fn verify_pss(
        &self,
        hash: HashAlg,
        msg: &[u8],
        sig: &[u8],
        salt_len: Option<usize>,
    ) -> bool {
        let Some(em_full) = self.recover(sig) else {
            return false;
        };
        let n = &self.n[self.n.iter().position(|&b| b != 0).unwrap()..];
        let mod_bits = n.len() * 8 - n[0].leading_zeros() as usize;
        let em_bits = mod_bits - 1;
        let em_len = em_bits.div_ceil(8);
        // em_full has len(n) bytes; when emLen is shorter the top is 0.
        let (lead, em) = em_full.split_at(em_full.len() - em_len);
        if lead.iter().any(|&b| b != 0) {
            return false;
        }
        let h_len = hash.output_len();
        if em_len < h_len + 2 || em[em_len - 1] != 0xbc {
            return false;
        }
        let (masked, rest) = em.split_at(em_len - h_len - 1);
        let h = &rest[..h_len];
        let unused = 8 * em_len - em_bits;
        if unused > 0 && masked[0] >> (8 - unused) != 0 {
            return false;
        }
        let mut db = mgf1(hash, h, masked.len());
        for (d, m) in db.iter_mut().zip(masked) {
            *d ^= m;
        }
        db[0] &= 0xff >> unused;
        let Some(one) = db.iter().position(|&b| b != 0) else {
            return false;
        };
        if db[one] != 1 {
            return false;
        }
        let salt = &db[one + 1..];
        if let Some(s) = salt_len
            && salt.len() != s
        {
            return false;
        }
        let m_hash = hash.digest(msg);
        let m2: Vec<u8> = [&[0u8; 8][..], &m_hash, salt].concat();
        ct_eq(&hash.digest(&m2), h)
    }
}

fn mgf1(hash: HashAlg, seed: &[u8], len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(len + 64);
    let mut c = 0u32;
    while out.len() < len {
        out.extend(hash.digest(&[seed, &c.to_be_bytes()].concat()));
        c += 1;
    }
    out.truncate(len);
    out
}
