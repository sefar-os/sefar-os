// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The container of `.xlsx` files: many files in one.

use crate::deflate;
use alloc::string::String;
use alloc::vec::Vec;

/// The most a file may hold once unpacked, and how many files.
pub const MOST: usize = 256 << 20;
const PARTS: usize = 4096;

/// Why a file cannot be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Broken {
    /// Not a file of this kind, or damaged.
    Damaged,
    /// The kind of before 2007 (`.xls`), or one closed with a password.
    OldOrLocked,
    /// It holds more than this program takes.
    TooLarge,
}

struct Entry {
    name: String,
    packed: bool,
    crc: u32,
    /// Unpacked.
    size: usize,
    from: usize,
    to: usize,
}

pub struct Zip<'a> {
    d: &'a [u8],
    all: Vec<Entry>,
}

fn u16_at(d: &[u8], i: usize) -> Option<usize> {
    let b = d.get(i..i + 2)?;
    Some(usize::from(u16::from_le_bytes([b[0], b[1]])))
}

fn u32_at(d: &[u8], i: usize) -> Option<u32> {
    let b = d.get(i..i + 4)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

impl<'a> Zip<'a> {
    pub fn open(d: &'a [u8]) -> Result<Zip<'a>, Broken> {
        if d.starts_with(&[0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1]) {
            return Err(Broken::OldOrLocked);
        }
        let all = entries(d).ok_or(Broken::Damaged)?;
        if all.len() > PARTS || all.iter().map(|e| e.size).sum::<usize>() > MOST {
            return Err(Broken::TooLarge);
        }
        Ok(Zip { d, all })
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.all.iter().map(|e| e.name.as_str())
    }

    /// The file called `name`, to be put in another pack.
    pub fn raw(&self, name: &str) -> Option<Raw> {
        let e = self.all.iter().find(|e| e.name == name)?;
        Some(Raw {
            packed: e.packed,
            crc: e.crc,
            size: e.size,
            d: self.d[e.from..e.to].to_vec(),
        })
    }

    /// The file called `name`, unpacked and checked; none if it is not there.
    pub fn read(&self, name: &str) -> Result<Option<Vec<u8>>, Broken> {
        let name = name.trim_start_matches('/');
        let Some(e) = self.all.iter().find(|e| e.name.eq_ignore_ascii_case(name)) else {
            return Ok(None);
        };
        let d = &self.d[e.from..e.to];
        let out = if e.packed {
            deflate::inflate(d, e.size).ok_or(Broken::Damaged)?
        } else {
            d.to_vec()
        };
        if out.len() != e.size || crc(&out) != e.crc {
            return Err(Broken::Damaged);
        }
        Ok(Some(out))
    }
}

/// A file in the pack as it is packed there.
pub struct Raw {
    packed: bool,
    crc: u32,
    size: usize,
    d: Vec<u8>,
}

impl Raw {
    /// Unpacked and checked.
    pub fn open(&self) -> Option<Vec<u8>> {
        let out = if self.packed {
            deflate::inflate(&self.d, self.size)?
        } else {
            self.d.clone()
        };
        (out.len() == self.size && crc(&out) == self.crc).then_some(out)
    }
}

fn entries(d: &[u8]) -> Option<Vec<Entry>> {
    // The end record, after which stands at most a remark.
    let from = d.len().checked_sub(22)?;
    let end = (from.saturating_sub(0xffff)..=from)
        .rev()
        .find(|&i| d[i..].starts_with(b"PK\x05\x06"))?;
    let count = u16_at(d, end + 10)?;
    let mut at = u32_at(d, end + 16)? as usize;
    let mut all: Vec<Entry> = Vec::new();
    for _ in 0..count {
        if u32_at(d, at)? != 0x0201_4b50 {
            return None;
        }
        let (flags, method) = (u16_at(d, at + 8)?, u16_at(d, at + 10)?);
        let (crc, packed, size) = (
            u32_at(d, at + 16)?,
            u32_at(d, at + 20)?,
            u32_at(d, at + 24)?,
        );
        let (name, extra, remark) = (
            u16_at(d, at + 28)?,
            u16_at(d, at + 30)?,
            u16_at(d, at + 32)?,
        );
        let local = u32_at(d, at + 42)? as usize;
        let text = d.get(at + 46..at + 46 + name)?;
        at += 46 + name + extra + remark;
        if text.ends_with(b"/") {
            continue; // a folder
        }
        // Closed with a password, or packed in some other way.
        if flags & 1 != 0 || !matches!(method, 0 | 8) || u32_at(d, local)? != 0x0403_4b50 {
            return None;
        }
        let from = local + 30 + u16_at(d, local + 26)? + u16_at(d, local + 28)?;
        let to = from.checked_add(packed as usize)?;
        d.get(from..to)?;
        let name = String::from_utf8_lossy(text).replace('\\', "/");
        if all.iter().any(|e| e.name.eq_ignore_ascii_case(&name)) {
            return None;
        }
        all.push(Entry {
            name,
            packed: method == 8,
            crc,
            size: size as usize,
            from,
            to,
        });
    }
    Some(all)
}

/// Files put together in one.
#[derive(Default)]
pub struct Pack {
    d: Vec<u8>,
    list: Vec<u8>,
    count: u16,
}

impl Pack {
    pub fn add(&mut self, name: &str, data: &[u8]) {
        self.put(name, true, crc(data), data.len(), &deflate::deflate(data));
    }

    /// A file of another pack, as it is.
    pub fn add_raw(&mut self, name: &str, r: &Raw) {
        self.put(name, r.packed, r.crc, r.size, &r.d);
    }

    fn put(&mut self, name: &str, packed: bool, crc: u32, size: usize, d: &[u8]) {
        let from = self.d.len() as u32;
        // Version 2.0, names in UTF-8, the 1st of January 1980.
        let mut head = Vec::new();
        for v in [20u16, 0x800, if packed { 8 } else { 0 }, 0, 0x21] {
            head.extend_from_slice(&v.to_le_bytes());
        }
        for v in [crc, d.len() as u32, size as u32] {
            head.extend_from_slice(&v.to_le_bytes());
        }
        head.extend_from_slice(&(name.len() as u16).to_le_bytes());
        head.extend_from_slice(&[0, 0]);
        self.d.extend_from_slice(b"PK\x03\x04");
        self.d.extend_from_slice(&head);
        self.d.extend_from_slice(name.as_bytes());
        self.d.extend_from_slice(d);
        self.list.extend_from_slice(b"PK\x01\x02\x14\0");
        self.list.extend_from_slice(&head);
        self.list.extend_from_slice(&[0; 10]);
        self.list.extend_from_slice(&from.to_le_bytes());
        self.list.extend_from_slice(name.as_bytes());
        self.count += 1;
    }

    pub fn finish(mut self) -> Vec<u8> {
        let from = self.d.len() as u32;
        self.d.extend_from_slice(&self.list);
        self.d.extend_from_slice(b"PK\x05\x06\0\0\0\0");
        for _ in 0..2 {
            self.d.extend_from_slice(&self.count.to_le_bytes());
        }
        self.d
            .extend_from_slice(&(self.list.len() as u32).to_le_bytes());
        self.d.extend_from_slice(&from.to_le_bytes());
        self.d.extend_from_slice(&[0, 0]);
        self.d
    }
}

const TABLE: [u32; 256] = {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut v = i as u32;
        let mut k = 0;
        while k < 8 {
            v = if v & 1 != 0 {
                v >> 1 ^ 0xedb8_8320
            } else {
                v >> 1
            };
            k += 1;
        }
        t[i] = v;
        i += 1;
    }
    t
};

fn crc(d: &[u8]) -> u32 {
    !d.iter()
        .fold(!0, |c, b| TABLE[(c as u8 ^ b) as usize] ^ c >> 8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_packed_comes_out_again() {
        assert_eq!(crc(b"123456789"), 0xcbf4_3926);
        let mut p = Pack::default();
        let long: Vec<u8> = (0..300_000u32)
            .map(|i| (i.wrapping_mul(i) >> 7) as u8 & 31)
            .collect();
        p.add("a/b.xml", b"hello");
        p.add("مجلد/c", &long);
        p.add("empty", b"");
        let d = p.finish();
        let z = Zip::open(&d).unwrap();
        assert_eq!(
            z.names().collect::<Vec<_>>(),
            ["a/b.xml", "مجلد/c", "empty"]
        );
        assert_eq!(z.read("/A/B.xml").unwrap().unwrap(), b"hello");
        assert_eq!(z.read("مجلد/c").unwrap().unwrap(), long);
        assert_eq!(z.read("empty").unwrap().unwrap(), b"");
        assert_eq!(z.read("none"), Ok(None));
        // Broken in any way, it is told and nothing worse.
        for i in 0..d.len() {
            let mut bad = d.clone();
            bad[i] ^= 0x55;
            if let Ok(z) = Zip::open(&bad) {
                for n in ["a/b.xml", "مجلد/c", "empty"] {
                    if let Ok(Some(v)) = z.read(n) {
                        assert!(v == b"hello" || v == long || v.is_empty());
                    }
                }
            }
            if i % 97 == 0 {
                let _ = Zip::open(&d[..i]).map(|z| z.read("a/b.xml"));
            }
        }
        assert_eq!(Zip::open(b"").err(), Some(Broken::Damaged));
        let old = [0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1, 0, 0];
        assert_eq!(Zip::open(&old).err(), Some(Broken::OldOrLocked));
    }
}
