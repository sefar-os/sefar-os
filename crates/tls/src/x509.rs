// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! X.509 certificates (RFC 5280) and checking a server's chain against a
//! set of trusted roots: signatures, validity dates, CA constraints,
//! extended key usage and the server name.

use crate::client::Verifier;
use crate::der::{self, Der};
use crate::ecdsa::{self, Curve};
use crate::rsa::{HashAlg, PublicKey};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

const OID_RSA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 1, 1];
const OID_RSA_PSS: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 1, 10];
const OID_RSA_SHA256: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 1, 11];
const OID_RSA_SHA384: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 1, 12];
const OID_RSA_SHA512: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 1, 13];
const OID_MGF1: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 1, 8];
const OID_EC: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 2, 1];
const OID_P256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 3, 1, 7];
const OID_P384: &[u8] = &[0x2b, 0x81, 0x04, 0x00, 0x22];
const OID_ECDSA_SHA256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 4, 3, 2];
const OID_ECDSA_SHA384: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 4, 3, 3];
const OID_ECDSA_SHA512: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 4, 3, 4];
const OID_SHA256: &[u8] = &[0x60, 0x86, 0x48, 1, 0x65, 3, 4, 2, 1];
const OID_SHA384: &[u8] = &[0x60, 0x86, 0x48, 1, 0x65, 3, 4, 2, 2];
const OID_SHA512: &[u8] = &[0x60, 0x86, 0x48, 1, 0x65, 3, 4, 2, 3];
const EXT_KEY_USAGE: &[u8] = &[0x55, 0x1d, 0x0f];
const EXT_SAN: &[u8] = &[0x55, 0x1d, 0x11];
const EXT_BASIC: &[u8] = &[0x55, 0x1d, 0x13];
const EXT_EKU: &[u8] = &[0x55, 0x1d, 0x25];
const EXT_POLICIES: &[u8] = &[0x55, 0x1d, 0x20];
const EKU_SERVER: &[u8] = &[0x2b, 6, 1, 5, 5, 7, 3, 1];
const EKU_ANY: &[u8] = &[0x55, 0x1d, 0x25, 0];

/// How a certificate (or a handshake) is signed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SigAlg {
    RsaPkcs1(HashAlg),
    RsaPss(HashAlg, usize),
    Ecdsa(HashAlg),
    /// Anything else (SHA-1, MD5, ...): readable, but never verifies.
    Unsupported,
}

/// A public key, from a SubjectPublicKeyInfo.
pub enum Key<'a> {
    Rsa(PublicKey<'a>),
    Ec(Curve, &'a [u8]),
}

pub fn parse_spki(spki: &[u8]) -> Option<Key<'_>> {
    let mut d = Der::new(spki);
    let mut s = d.seq()?;
    d.end()?;
    let mut alg = s.seq()?;
    let bits = s.bits()?;
    s.end()?;
    let oid = alg.oid()?;
    if oid == OID_RSA {
        let mut k = Der::new(bits);
        let mut ks = k.seq()?;
        k.end()?;
        let n = ks.uint()?;
        let e = ks.uint()?;
        ks.end()?;
        Some(Key::Rsa(PublicKey { n, e }))
    } else if oid == OID_EC {
        let curve = match alg.oid()? {
            OID_P256 => Curve::P256,
            OID_P384 => Curve::P384,
            _ => return None,
        };
        alg.end()?;
        Some(Key::Ec(curve, bits))
    } else {
        None
    }
}

fn hash_oid(oid: &[u8]) -> Option<HashAlg> {
    match oid {
        OID_SHA256 => Some(HashAlg::Sha256),
        OID_SHA384 => Some(HashAlg::Sha384),
        OID_SHA512 => Some(HashAlg::Sha512),
        _ => None,
    }
}

/// A hash AlgorithmIdentifier: SEQUENCE { oid, NULL or nothing }.
fn hash_alg(d: &mut Der) -> Option<HashAlg> {
    let mut s = d.seq()?;
    let h = hash_oid(s.oid()?)?;
    s.optional(der::NULL)?;
    s.end()?;
    Some(h)
}

fn parse_sig_alg(d: &mut Der) -> Option<SigAlg> {
    let mut s = d.seq()?;
    let oid = s.oid()?;
    let alg = match oid {
        OID_RSA_SHA256 | OID_RSA_SHA384 | OID_RSA_SHA512 => {
            if let Some(n) = s.optional(der::NULL)?
                && !n.is_empty()
            {
                return None;
            }
            SigAlg::RsaPkcs1(match oid {
                OID_RSA_SHA256 => HashAlg::Sha256,
                OID_RSA_SHA384 => HashAlg::Sha384,
                _ => HashAlg::Sha512,
            })
        }
        OID_ECDSA_SHA256 => SigAlg::Ecdsa(HashAlg::Sha256),
        OID_ECDSA_SHA384 => SigAlg::Ecdsa(HashAlg::Sha384),
        OID_ECDSA_SHA512 => SigAlg::Ecdsa(HashAlg::Sha512),
        OID_RSA_PSS => {
            // Parameters must name the hash (the SHA-1 default is refused).
            let mut p = s.seq()?;
            let h = hash_alg(&mut Der::new(p.expect(0xa0)?))?;
            let mut mgf_outer = Der::new(p.expect(0xa1)?);
            let mut mgf = mgf_outer.seq()?;
            mgf_outer.end()?;
            if mgf.oid()? != OID_MGF1 || hash_alg(&mut mgf)? != h {
                return None;
            }
            mgf.end()?;
            let salt = match p.optional(0xa2)? {
                Some(c) => {
                    let v = Der::new(c).uint()?;
                    if v.len() > 2 {
                        return None;
                    }
                    v.iter().fold(0usize, |a, &b| a << 8 | b as usize)
                }
                None => 20,
            };
            if let Some(t) = p.optional(0xa3)?
                && Der::new(t).uint()? != [1]
            {
                return None;
            }
            p.end()?;
            SigAlg::RsaPss(h, salt)
        }
        _ => {
            s.any(); // parameters, if any
            SigAlg::Unsupported
        }
    };
    s.end()?;
    Some(alg)
}

/// Check `sig` over `msg` with the key in `spki`.
pub fn verify(spki: &[u8], alg: SigAlg, msg: &[u8], sig: &[u8]) -> bool {
    match (parse_spki(spki), alg) {
        (Some(Key::Rsa(k)), SigAlg::RsaPkcs1(h)) => k.verify_pkcs1(h, msg, sig),
        (Some(Key::Rsa(k)), SigAlg::RsaPss(h, salt)) => k.verify_pss(h, msg, sig, Some(salt)),
        (Some(Key::Ec(c, point)), SigAlg::Ecdsa(h)) => ecdsa::verify(c, point, &h.digest(msg), sig),
        _ => false,
    }
}

/// The parts of a certificate the checks need.
pub struct Cert<'a> {
    pub tbs: &'a [u8],
    pub sig_alg: SigAlg,
    pub sig: &'a [u8],
    pub issuer: &'a [u8],
    pub subject: &'a [u8],
    pub not_before: u64,
    pub not_after: u64,
    pub spki: &'a [u8],
    /// basicConstraints: (cA, pathLenConstraint).
    pub ca: Option<(bool, Option<usize>)>,
    pub key_usage: Option<u16>,
    /// extendedKeyUsage allows TLS servers (true if absent).
    pub server_auth: bool,
    pub dns_names: Vec<&'a [u8]>,
    pub ip_addrs: Vec<&'a [u8]>,
    /// A critical extension this code does not understand.
    pub unknown_critical: bool,
}

/// Days since 1970-01-01 for a civil date (Howard Hinnant's algorithm).
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn parse_time(d: &mut Der) -> Option<u64> {
    let (tag, c, _) = d.any()?;
    let (year, rest) = match tag {
        der::UTC_TIME if c.len() == 13 => {
            let y = num(&c[..2])?;
            (if y < 50 { 2000 + y } else { 1900 + y }, &c[2..])
        }
        der::GENERALIZED_TIME if c.len() == 15 => (num(&c[..4])?, &c[4..]),
        _ => return None,
    };
    if rest[10] != b'Z' {
        return None;
    }
    let (mo, da, h, mi, s) = (
        num(&rest[0..2])?,
        num(&rest[2..4])?,
        num(&rest[4..6])?,
        num(&rest[6..8])?,
        num(&rest[8..10])?,
    );
    if !(1..=12).contains(&mo) || !(1..=31).contains(&da) || h > 23 || mi > 59 || s > 59 {
        return None;
    }
    let t = days(year as i64, mo as i64, da as i64) * 86400 + (h * 3600 + mi * 60 + s) as i64;
    u64::try_from(t).ok()
}

fn num(b: &[u8]) -> Option<u64> {
    b.iter().try_fold(0u64, |a, &c| {
        if c.is_ascii_digit() {
            Some(a * 10 + (c - b'0') as u64)
        } else {
            None
        }
    })
}

impl<'a> Cert<'a> {
    pub fn parse(der_bytes: &'a [u8]) -> Option<Cert<'a>> {
        let mut d = Der::new(der_bytes);
        let mut c = d.seq()?;
        d.end()?;
        let (tag, tbs_body, tbs) = c.any()?;
        if tag != der::SEQUENCE {
            return None;
        }
        let sig_alg = parse_sig_alg(&mut c)?;
        let sig = c.bits()?;
        c.end()?;

        let mut t = Der::new(tbs_body);
        let version = match t.optional(0xa0)? {
            Some(v) => *Der::new(v).uint()?.first()?,
            None => 0,
        };
        t.uint()?; // serial
        if parse_sig_alg(&mut t)? != sig_alg {
            return None; // the two algorithm fields must agree
        }
        let (_, _, issuer) = t.any()?;
        let mut validity = t.seq()?;
        let not_before = parse_time(&mut validity)?;
        let not_after = parse_time(&mut validity)?;
        validity.end()?;
        let (_, _, subject) = t.any()?;
        let (tag, _, spki) = t.any()?;
        if tag != der::SEQUENCE {
            return None;
        }
        let mut cert = Cert {
            tbs,
            sig_alg,
            sig,
            issuer,
            subject,
            not_before,
            not_after,
            spki,
            ca: None,
            key_usage: None,
            server_auth: true,
            dns_names: Vec::new(),
            ip_addrs: Vec::new(),
            unknown_critical: false,
        };
        // issuerUniqueID, subjectUniqueID: skipped.
        t.optional(0x81)?;
        t.optional(0x82)?;
        if let Some(ext) = t.optional(0xa3)? {
            if version != 2 {
                return None;
            }
            let mut outer = Der::new(ext);
            let mut list = outer.seq()?;
            outer.end()?;
            while !list.is_empty() {
                let mut e = list.seq()?;
                let oid = e.oid()?;
                let critical = if e.peek_tag() == Some(der::BOOLEAN) {
                    e.boolean()?
                } else {
                    false
                };
                let value = e.expect(der::OCTET_STRING)?;
                e.end()?;
                cert.extension(oid, critical, value)?;
            }
        }
        t.end()?;
        Some(cert)
    }

    fn extension(&mut self, oid: &[u8], critical: bool, value: &'a [u8]) -> Option<()> {
        let mut v = Der::new(value);
        match oid {
            EXT_BASIC => {
                let mut s = v.seq()?;
                let ca = if s.peek_tag() == Some(der::BOOLEAN) {
                    s.boolean()?
                } else {
                    false
                };
                let len = if s.peek_tag() == Some(der::INTEGER) {
                    let n = s.uint()?;
                    if n.len() > 2 {
                        return None;
                    }
                    Some(n.iter().fold(0usize, |a, &b| a << 8 | b as usize))
                } else {
                    None
                };
                s.end()?;
                self.ca = Some((ca, len));
            }
            EXT_KEY_USAGE => {
                let c = v.expect(der::BIT_STRING)?;
                let (&unused, bits) = c.split_first()?;
                if unused > 7 {
                    return None;
                }
                // Bit 0 is the top bit of the first byte.
                let a = *bits.first().unwrap_or(&0) as u16;
                let b = *bits.get(1).unwrap_or(&0) as u16;
                self.key_usage = Some(a << 8 | b);
            }
            EXT_EKU => {
                let mut s = v.seq()?;
                let mut ok = false;
                while !s.is_empty() {
                    let o = s.oid()?;
                    ok |= o == EKU_SERVER || o == EKU_ANY;
                }
                self.server_auth = ok;
            }
            EXT_SAN => {
                let mut s = v.seq()?;
                while !s.is_empty() {
                    let (tag, c, _) = s.any()?;
                    match tag {
                        0x82 => self.dns_names.push(c),
                        0x87 => self.ip_addrs.push(c),
                        _ => {}
                    }
                }
            }
            // Policies are not enforced; others matter only if critical.
            EXT_POLICIES => return Some(()),
            _ => {
                self.unknown_critical |= critical;
                return Some(());
            }
        }
        v.end()
    }

    fn can_sign_certs(&self) -> bool {
        // keyCertSign is bit 5.
        matches!(self.ca, Some((true, _))) && self.key_usage.is_none_or(|k| k & (0x8000 >> 5) != 0)
    }
}

fn ipv4(name: &str) -> Option<[u8; 4]> {
    let mut out = [0u8; 4];
    let mut parts = name.split('.');
    for o in out.iter_mut() {
        let p = parts.next()?;
        if p.is_empty() || p.len() > 3 || !p.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        *o = p.parse().ok()?;
    }
    if parts.next().is_some() {
        None
    } else {
        Some(out)
    }
}

/// Does the certificate name `host`? (DNS names, one leading wildcard
/// label at most; IPv4 addresses against iPAddress entries.)
pub fn name_matches(cert: &Cert, host: &str) -> bool {
    if let Some(ip) = ipv4(host) {
        return cert.ip_addrs.iter().any(|a| *a == ip);
    }
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        return false;
    }
    cert.dns_names.iter().any(|n| {
        let Ok(n) = core::str::from_utf8(n) else {
            return false;
        };
        let n = n.to_ascii_lowercase();
        if let Some(rest) = n.strip_prefix("*.") {
            // The wildcard covers exactly one label, and at least two
            // labels must follow it (no "*.com").
            if !rest.contains('.') || rest.contains('*') {
                return false;
            }
            match host.split_once('.') {
                Some((first, tail)) => !first.is_empty() && tail == rest,
                None => false,
            }
        } else {
            !n.contains('*') && n == host
        }
    })
}

/// A trusted root: its name and key.
pub struct Root {
    pub subject: Vec<u8>,
    pub spki: Vec<u8>,
}

/// The trusted roots, and the checks a server's chain must pass.
#[derive(Default)]
pub struct Roots {
    pub roots: Vec<Root>,
}

/// The longest chain followed (leaf + intermediates).
const MAX_DEPTH: usize = 6;

impl Roots {
    /// Add a root certificate (DER). Its own signature is not checked: it
    /// is trusted because it is here.
    pub fn add_der(&mut self, cert: &[u8]) -> Result<(), String> {
        let c = Cert::parse(cert).ok_or("unreadable root certificate")?;
        self.roots.push(Root {
            subject: c.subject.to_vec(),
            spki: c.spki.to_vec(),
        });
        Ok(())
    }

    /// Add every certificate in a PEM file; returns how many.
    pub fn add_pem(&mut self, pem: &str) -> Result<usize, String> {
        let mut n = 0;
        let mut rest = pem;
        while let Some(start) = rest.find("-----BEGIN CERTIFICATE-----") {
            let body = &rest[start + 27..];
            let end = body
                .find("-----END CERTIFICATE-----")
                .ok_or("PEM without END")?;
            let der = base64(&body[..end]).ok_or("bad base64 in PEM")?;
            self.add_der(&der)?;
            n += 1;
            rest = &body[end..];
        }
        Ok(n)
    }

    pub fn len(&self) -> usize {
        self.roots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.roots.is_empty()
    }
}

fn base64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\r' | b'\n' | b' ' | b'\t' => continue,
            _ => return None,
        };
        acc = acc << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

fn in_time(c: &Cert, now: u64) -> bool {
    c.not_before <= now && now <= c.not_after
}

impl Verifier for Roots {
    fn verify_chain(
        &self,
        certs: &[Vec<u8>],
        server_name: &str,
        now: u64,
    ) -> Result<Vec<u8>, String> {
        let leaf = Cert::parse(certs.first().ok_or("no certificate")?)
            .ok_or("unreadable server certificate")?;
        if !in_time(&leaf, now) {
            return Err("the server certificate has expired or is not yet valid".into());
        }
        if !name_matches(&leaf, server_name) {
            return Err(format!("the certificate is not for {server_name}"));
        }
        if !leaf.server_auth {
            return Err("the certificate is not for TLS servers".into());
        }
        if matches!(leaf.ca, Some((true, _))) {
            return Err("the server certificate is a CA certificate".into());
        }
        if leaf.unknown_critical {
            return Err("the server certificate has an unknown critical extension".into());
        }
        let chain: Vec<Option<Cert>> = certs[1..].iter().map(|c| Cert::parse(c)).collect();
        let mut used = alloc::vec![false; chain.len()];
        let mut cur = &leaf;
        for depth in 0..MAX_DEPTH {
            if self
                .roots
                .iter()
                .any(|r| r.subject == cur.issuer && verify(&r.spki, cur.sig_alg, cur.tbs, cur.sig))
            {
                return Ok(leaf.spki.to_vec());
            }
            // Next: an intermediate the server sent that issued `cur`.
            let next = chain.iter().enumerate().find(|(i, c)| {
                let Some(c) = c else { return false };
                !used[*i]
                    && c.subject == cur.issuer
                    && c.can_sign_certs()
                    && c.ca.unwrap().1.is_none_or(|max| depth <= max)
                    && c.server_auth
                    && !c.unknown_critical
                    && in_time(c, now)
                    && verify(c.spki, cur.sig_alg, cur.tbs, cur.sig)
            });
            match next {
                Some((i, Some(c))) => {
                    used[i] = true;
                    cur = c;
                }
                _ => break,
            }
        }
        Err("the certificate does not lead to a trusted root".into())
    }

    fn verify_signature(&self, spki: &[u8], scheme: u16, msg: &[u8], sig: &[u8]) -> bool {
        let alg = match scheme {
            0x0403 => SigAlg::Ecdsa(HashAlg::Sha256),
            0x0503 => SigAlg::Ecdsa(HashAlg::Sha384),
            0x0804 => SigAlg::RsaPss(HashAlg::Sha256, 32),
            0x0805 => SigAlg::RsaPss(HashAlg::Sha384, 48),
            _ => return false,
        };
        // The scheme fixes the curve too.
        match (parse_spki(spki), scheme) {
            (Some(Key::Ec(Curve::P256, _)), 0x0403) | (Some(Key::Ec(Curve::P384, _)), 0x0503) => {}
            (Some(Key::Rsa(_)), 0x0804 | 0x0805) => {}
            _ => return false,
        }
        verify(spki, alg, msg, sig)
    }
}
