// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Updates of Sefar OS (docs/system-update-plan.md): the signed `.update`
//! file, and the boot menu of a disk that keeps two versions.
//!
//! The file, all numbers little-endian:
//!
//! ```text
//! "SEFARUP1"                      8 bytes
//! length of the description       u32
//! the description                 text, see `Manifest`
//! signature                      64 bytes: Ed25519, of everything before it
//! the files, one after the other, in the description's order
//! ```
//!
//! The description names each file's size and SHA-256, so the files are
//! checked while they are copied, in pieces. The key is the system's, which
//! also signs display drivers: the first eight bytes keep the two apart.
//! Never panics on any input.
#![no_std]
extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod menu;

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::{self, Write};
use tls::ed25519;
pub use tls::sha2::{Hash, Sha256};

const MAGIC: &[u8; 8] = b"SEFARUP1";
/// Longest description accepted.
const MAX_TEXT: usize = 4096;
/// Bytes at the start of the file that hold everything but the files.
pub const HEAD: usize = 12 + MAX_TEXT + 64;
/// Largest file accepted: FAT holds no larger one.
const MAX_FILE: u64 = u32::MAX as u64;

/// The files of a version, in this order: the menu, the kernel and the
/// system's files.
pub const NAMES: [&str; 3] = ["boot.conf", "kernel", "initrd.tar.gz"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub [u16; 3]);

impl Version {
    /// `1.2.3`, nothing else.
    pub fn parse(s: &str) -> Option<Version> {
        let mut v = [0; 3];
        let mut parts = s.split('.');
        for n in v.iter_mut() {
            let p = parts.next()?;
            if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            *n = p.parse().ok()?;
        }
        parts.next().is_none().then_some(Version(v))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0[0], self.0[1], self.0[2])
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub name: &'static str,
    pub size: u64,
    pub sha256: [u8; 32],
}

/// The description:
///
/// ```text
/// version 0.62.0
/// loader 1
/// file boot.conf 214 0123…
/// file kernel 13685296 4567…
/// file initrd.tar.gz 141300000 89ab…
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub version: Version,
    /// What the kernel expects of the boot loader (`boot_info::VERSION`).
    pub loader: u32,
    /// One for each of `NAMES`.
    pub files: Vec<File>,
    /// Where the first file starts.
    pub start: u64,
}

impl Manifest {
    /// Bytes of the whole `.update` file.
    pub fn total(&self) -> u64 {
        self.start + self.files.iter().map(|f| f.size).sum::<u64>()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// Not an `.update` file (or one of a newer format).
    NotUpdate,
    /// Cut short, or a description that makes no sense.
    Damaged,
    /// Not signed by the key asked for, or changed after signing.
    BadSignature,
}

pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(data);
    digest(h)
}

pub fn digest(h: Sha256) -> [u8; 32] {
    let mut out = [0; 32];
    out.copy_from_slice(&h.finish());
    out
}

pub fn public_key(seed: &[u8; 32]) -> [u8; 32] {
    ed25519::public_key(seed)
}

/// The head of an `.update` file; the files follow it. `seed` is the
/// system's secret key.
pub fn pack(
    version: Version,
    loader: u32,
    files: [(u64, [u8; 32]); 3],
    seed: &[u8; 32],
) -> Vec<u8> {
    let mut text = alloc::format!("version {version}\nloader {loader}\n");
    for (name, (size, sum)) in NAMES.iter().zip(files) {
        let _ = write!(text, "file {name} {size} ");
        for b in sum {
            let _ = write!(text, "{b:02x}");
        }
        text.push('\n');
    }
    let mut out = MAGIC.to_vec();
    out.extend_from_slice(&(text.len() as u32).to_le_bytes());
    out.extend_from_slice(text.as_bytes());
    let sig = ed25519::sign(seed, &out);
    out.extend_from_slice(&sig);
    out
}

/// Read the head of an `.update` file (`head`: its first `HEAD` bytes, or
/// all of a shorter one) and check that `key` signed it.
pub fn open(head: &[u8], key: &[u8; 32]) -> Result<Manifest, Error> {
    if head.get(..8) != Some(MAGIC) {
        return Err(Error::NotUpdate);
    }
    let len = head.get(8..12).ok_or(Error::Damaged)?;
    let len = u32::from_le_bytes([len[0], len[1], len[2], len[3]]) as usize;
    if len > MAX_TEXT {
        return Err(Error::Damaged);
    }
    let end = 12 + len;
    let sig = head.get(end..end + 64).ok_or(Error::Damaged)?;
    let sig: [u8; 64] = sig.try_into().map_err(|_| Error::Damaged)?;
    if !ed25519::verify(key, &head[..end], &sig) {
        return Err(Error::BadSignature);
    }
    let text = core::str::from_utf8(&head[12..end]).map_err(|_| Error::Damaged)?;
    parse(text, end as u64 + 64).ok_or(Error::Damaged)
}

fn parse(text: &str, start: u64) -> Option<Manifest> {
    let mut lines = text.lines();
    let version = Version::parse(lines.next()?.strip_prefix("version ")?)?;
    let loader = lines.next()?.strip_prefix("loader ")?.parse().ok()?;
    let mut files = Vec::new();
    for name in NAMES {
        let mut w = lines.next()?.split(' ');
        if w.next() != Some("file") || w.next() != Some(name) {
            return None;
        }
        let size = w
            .next()?
            .parse()
            .ok()
            .filter(|s| (1..=MAX_FILE).contains(s))?;
        let sha256 = hex(w.next()?)?;
        if w.next().is_some() {
            return None;
        }
        files.push(File { name, size, sha256 });
    }
    lines.next().is_none().then_some(Manifest {
        version,
        loader,
        files,
        start,
    })
}

fn hex(s: &str) -> Option<[u8; 32]> {
    let mut out = [0; 32];
    if s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

/// The version written in a file of one line.
pub fn version_of(text: &[u8]) -> Option<Version> {
    Version::parse(core::str::from_utf8(text).ok()?.trim())
}

/// How a version is called in the menu.
pub fn title(v: Option<Version>) -> String {
    match v {
        Some(v) => alloc::format!("Sefar OS {v}"),
        None => "Sefar OS".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const V: Version = Version([0, 62, 0]);

    fn file() -> (Vec<u8>, [u8; 32]) {
        let sums = [b"a", b"b", b"c"].map(|d| (1, sha256(d)));
        let mut f = pack(V, 1, sums, &[7; 32]);
        f.extend_from_slice(b"abc");
        (f, ed25519::public_key(&[7; 32]))
    }

    #[test]
    fn round_trip() {
        let (f, key) = file();
        let m = open(&f, &key).unwrap();
        assert_eq!((m.version, m.loader, m.files.len()), (V, 1, 3));
        assert_eq!(m.total(), f.len() as u64);
        assert_eq!(m.files[2].name, "initrd.tar.gz");
        assert_eq!(m.files[2].sha256, sha256(b"c"));
    }

    #[test]
    fn changed_cut_or_signed_by_another() {
        let (f, key) = file();
        for i in 0..f.len() - 3 {
            let mut bad = f.clone();
            bad[i] ^= 1;
            assert!(open(&bad, &key).is_err(), "byte {i}");
            assert!(open(&f[..i], &key).is_err(), "cut at {i}");
        }
        let other = ed25519::public_key(&[8; 32]);
        assert_eq!(open(&f, &other), Err(Error::BadSignature));
        assert_eq!(open(b"SEFARAP1 a driver", &key), Err(Error::NotUpdate));
        let mut long = f.clone();
        long[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(open(&long, &key), Err(Error::Damaged));
    }

    #[test]
    fn a_signed_description_that_makes_no_sense() {
        let ok = "version 1.2.3\nloader 1\nfile boot.conf 1 S\nfile kernel 1 S\nfile initrd.tar.gz 1 S\n"
            .replace('S', &"ab".repeat(32));
        assert!(parse(&ok, 0).is_some());
        for (from, to) in [
            ("1.2.3", "1.2"),
            ("kernel 1", "kernel 0"),
            ("kernel 1", "kernel 4294967296"),
            ("kernel", "../kernel"),
            ("loader 1", "loader x"),
            ("boot.conf 1 ab", "boot.conf 1 zz"),
        ] {
            assert!(parse(&ok.replace(from, to), 0).is_none(), "{to}");
        }
        assert!(parse(&(ok + "file more 1 x\n"), 0).is_none());
    }

    #[test]
    fn versions() {
        let v = |s| Version::parse(s);
        assert!(v("0.62.0") > v("0.61.9") && v("0.100.0") > v("0.99.0"));
        for bad in ["", "1", "1.2.3.4", "1..3", "+1.2.3", "1.2.99999", "v1.2.3"] {
            assert_eq!(v(bad), None, "{bad}");
        }
        assert_eq!(version_of(b"0.62.0\n"), v("0.62.0"));
        assert_eq!(title(v("0.62.0")), "Sefar OS 0.62.0");
    }
}
