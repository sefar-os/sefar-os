// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The `.sefar` app file (docs/sdk-plan.md step 3): one file holding an
//! app's description (`sefar.toml`), its program and its icon, signed by
//! its developer with Ed25519.
//!
//! Layout, all numbers little-endian:
//!
//! ```text
//! "SEFARAPP1"                      8 bytes
//! 3 parts, in this order: sefar.toml, program, icon.png
//!   length (u32), then the bytes
//! developer's public key          32 bytes
//! signature                       64 bytes, of everything before it
//! ```
//!
//! A simple fixed layout rather than tar: nothing to name, nothing to
//! skip, and every byte but the signature is signed (the key too, so it
//! cannot be swapped). An unsigned file cannot exist in this format, and
//! any change to a signed one is refused. Never panics on any input.
#![no_std]
extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod png;

use alloc::string::String;
use alloc::vec::Vec;
use tls::ed25519;
use tls::sha2::{Hash, Sha256};

const MAGIC: &[u8; 8] = b"SEFARAP1";
/// The magic of app files made before 0.80 (old name): still opened.
const OLD_MAGIC: &[u8; 8] = b"MIUXAPP1";
/// Largest part accepted (64 MiB): a damaged length is refused early.
const MAX_PART: usize = 64 << 20;

/// An opened, checked `.sefar` file.
pub struct Package<'a> {
    pub manifest: &'a str,
    pub program: &'a [u8],
    pub icon: &'a [u8],
    pub key: [u8; 32],
}

#[derive(Debug, PartialEq)]
pub enum Error {
    /// Not a .sefar file (or one from a newer format).
    NotPackage,
    /// Cut short or with a length that does not fit.
    Damaged,
    /// The signature does not match: the file was changed after signing.
    BadSignature,
    /// sefar.toml is not UTF-8.
    BadManifest,
}

/// Pack and sign. `seed` is the developer's 32-byte secret key.
pub fn pack(manifest: &str, program: &[u8], icon: &[u8], seed: &[u8; 32]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(MAGIC);
    for part in [manifest.as_bytes(), program, icon] {
        out.extend_from_slice(&(part.len() as u32).to_le_bytes());
        out.extend_from_slice(part);
    }
    out.extend_from_slice(&ed25519::public_key(seed));
    let sig = ed25519::sign(seed, &out);
    out.extend_from_slice(&sig);
    out
}

/// Open a .sefar file and check its signature.
pub fn open(data: &[u8]) -> Result<Package<'_>, Error> {
    if data.len() < 8 || (&data[..8] != MAGIC && &data[..8] != OLD_MAGIC) {
        return Err(Error::NotPackage);
    }
    if data.len() < 8 + 12 + 96 {
        return Err(Error::Damaged);
    }
    let (body, sig) = data.split_at(data.len() - 64);
    let sig: [u8; 64] = sig.try_into().map_err(|_| Error::Damaged)?;
    let (parts_area, key) = body.split_at(body.len() - 32);
    let key: [u8; 32] = key.try_into().map_err(|_| Error::Damaged)?;
    if !ed25519::verify(&key, body, &sig) {
        return Err(Error::BadSignature);
    }
    let mut at = 8;
    let mut parts: [&[u8]; 3] = [&[]; 3];
    for p in parts.iter_mut() {
        let len = parts_area
            .get(at..at + 4)
            .ok_or(Error::Damaged)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()) as usize)?;
        if len > MAX_PART {
            return Err(Error::Damaged);
        }
        *p = parts_area.get(at + 4..at + 4 + len).ok_or(Error::Damaged)?;
        at += 4 + len;
    }
    if at != parts_area.len() {
        return Err(Error::Damaged);
    }
    let manifest = core::str::from_utf8(parts[0]).map_err(|_| Error::BadManifest)?;
    Ok(Package {
        manifest,
        program: parts[1],
        icon: parts[2],
        key,
    })
}

/// A short, readable fingerprint of a developer key, shown to the user
/// ("AB12 CD34 EF56 7890"): the first 8 bytes of its SHA-256.
pub fn fingerprint(key: &[u8; 32]) -> String {
    let mut h = Sha256::new();
    h.update(key);
    let d = h.finish();
    let mut s = String::new();
    for (i, b) in d[..8].iter().enumerate() {
        if i > 0 && i % 2 == 0 {
            s.push(' ');
        }
        for n in [b >> 4, b & 15] {
            s.push(char::from_digit(n as u32, 16).unwrap().to_ascii_uppercase());
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    const TOML: &str = "[app]\nid = \"org.example.calc\"\n";

    #[test]
    fn round_trip() {
        let f = pack(TOML, b"\x7fELF program", b"\x89PNG icon", &[3; 32]);
        let p = open(&f).unwrap();
        assert_eq!(p.manifest, TOML);
        assert_eq!(p.program, b"\x7fELF program");
        assert_eq!(p.icon, b"\x89PNG icon");
        assert_eq!(p.key, ed25519::public_key(&[3; 32]));
        assert_eq!(fingerprint(&p.key).len(), 19);
    }

    #[test]
    fn every_changed_byte_is_refused() {
        let f = pack(TOML, b"program", b"icon", &[3; 32]);
        for i in 8..f.len() {
            let mut bad = f.clone();
            bad[i] ^= 0x10;
            assert!(open(&bad).is_err(), "byte {i} changed, still accepted");
        }
    }

    #[test]
    fn another_key_cannot_take_over() {
        // Swapping in another developer's key (and re-signing the rest
        // with it) makes a valid file of *that* developer: the key is what
        // the system compares on update, so it is never the original's.
        let a = pack(TOML, b"p", b"i", &[1; 32]);
        let b = pack(TOML, b"p", b"i", &[2; 32]);
        assert_ne!(open(&a).unwrap().key, open(&b).unwrap().key);
    }

    #[test]
    fn junk_never_panics() {
        assert_eq!(open(b"").err(), Some(Error::NotPackage));
        assert_eq!(open(b"SEFARAP1").err(), Some(Error::Damaged));
        let mut x = std::vec![0u8; 200];
        x[..8].copy_from_slice(MAGIC);
        assert!(open(&x).is_err());
        let f = pack(TOML, b"p", b"i", &[3; 32]);
        for n in 0..f.len() {
            assert!(open(&f[..n]).is_err());
        }
    }
}
