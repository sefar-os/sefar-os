// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! A read-only ISO 9660 file system with Rock Ridge names: how the kernel
//! and the initrd lie on the CD image and on a USB drive written from it.
//! The firmware itself only reads the small FAT partition beside it.

use crate::bytes;
use crate::disk::Disk;
use alloc::string::String;
use alloc::vec::Vec;

const SECTOR: u64 = 2048;
/// No directory of ours comes near this.
const LARGEST_DIR: u32 = 1 << 20;

/// A file's (or directory's) place on the disk, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Extent {
    pub offset: u64,
    pub size: u32,
}

struct Record {
    name: String,
    extent: Extent,
    is_dir: bool,
    /// Continued in another record (files of 4 GiB and more).
    more: bool,
}

pub struct Iso {
    root: Extent,
}

impl Iso {
    pub fn open(disk: &mut dyn Disk) -> Result<Self, &'static str> {
        let mut s = [0u8; SECTOR as usize];
        for n in 16..32 {
            disk.read(n * SECTOR, &mut s)?;
            if &s[1..6] != b"CD001" || s[0] == 255 {
                break;
            }
            if s[0] == 1 {
                if bytes(&s, 128).map(u16::from_le_bytes) != Some(SECTOR as u16) {
                    return Err("ISO 9660: unknown block size");
                }
                let root = record(&s[156..190]).ok_or("ISO 9660: no root directory")?;
                return Ok(Self { root: root.extent });
            }
        }
        Err("no ISO 9660 file system")
    }

    /// Find the file at `path`; upper and lower case are the same.
    pub fn find(&self, disk: &mut dyn Disk, path: &str) -> Result<Option<Extent>, &'static str> {
        let mut at = self.root;
        let mut is_dir = true;
        for part in path.split('/').filter(|p| !p.is_empty()) {
            if !is_dir {
                return Ok(None);
            }
            let list = read_dir(disk, at)?;
            let Some(r) = list.into_iter().find(|r| r.name.eq_ignore_ascii_case(part)) else {
                return Ok(None);
            };
            if r.more {
                return Err("ISO 9660: the file is too large");
            }
            (at, is_dir) = (r.extent, r.is_dir);
        }
        Ok((!is_dir).then_some(at))
    }
}

fn read_dir(disk: &mut dyn Disk, dir: Extent) -> Result<Vec<Record>, &'static str> {
    if dir.size > LARGEST_DIR {
        return Err("ISO 9660: damaged directory");
    }
    let mut data = alloc::vec![0u8; dir.size as usize];
    disk.read(dir.offset, &mut data)?;
    let mut out = Vec::new();
    // Records do not cross sectors; a zero length ends a sector.
    for sector in data.chunks(SECTOR as usize) {
        let mut at = 0;
        while let Some(&len) = sector.get(at).filter(|l| **l != 0) {
            let r = sector
                .get(at..at + len as usize)
                .and_then(record)
                .ok_or("ISO 9660: damaged directory")?;
            out.push(r);
            at += len as usize;
        }
    }
    Ok(out)
}

fn record(r: &[u8]) -> Option<Record> {
    let flags = *r.get(25)?;
    let n = *r.get(32)? as usize;
    let plain = r.get(33..33 + n)?;
    // System use entries (Rock Ridge) follow the name, at an even offset.
    let mut name = Vec::new();
    let mut at = (33 + n).next_multiple_of(2);
    while let Some(&len) = r.get(at + 2) {
        let Some(e) = r.get(at..at + len as usize).filter(|e| e.len() >= 4) else {
            break;
        };
        if e.starts_with(b"NM") && e.len() > 5 {
            name.extend_from_slice(&e[5..]);
        }
        at += len as usize;
    }
    if name.is_empty() {
        // "KERNEL.;1"
        let end = plain.iter().position(|b| *b == b';').unwrap_or(n);
        name.extend_from_slice(plain[..end].strip_suffix(b".").unwrap_or(&plain[..end]));
    }
    Some(Record {
        name: String::from_utf8_lossy(&name).into_owned(),
        extent: Extent {
            offset: u32::from_le_bytes(bytes(r, 2)?) as u64 * SECTOR,
            size: u32::from_le_bytes(bytes(r, 10)?),
        },
        is_dir: flags & 2 != 0,
        more: flags & 0x80 != 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec;

    struct Mem(Vec<u8>);
    impl Disk for Mem {
        fn read(&mut self, offset: u64, buf: &mut [u8]) -> Result<(), &'static str> {
            let at = offset as usize;
            let src = self.0.get(at..at + buf.len()).ok_or("past the end")?;
            buf.copy_from_slice(src);
            Ok(())
        }
    }

    fn rec(name: &[u8], rock: Option<&[u8]>, sector: u32, size: u32, flags: u8) -> Vec<u8> {
        let mut r = vec![0u8; 33];
        r[2..6].copy_from_slice(&sector.to_le_bytes());
        r[10..14].copy_from_slice(&size.to_le_bytes());
        r[25] = flags;
        r[32] = name.len() as u8;
        r.extend_from_slice(name);
        if r.len() % 2 == 1 {
            r.push(0);
        }
        if let Some(n) = rock {
            r.extend_from_slice(b"RR\x05\x01\x00");
            r.extend_from_slice(&[b'N', b'M', n.len() as u8 + 5, 1, 0]);
            r.extend_from_slice(n);
        }
        if r.len() % 2 == 1 {
            r.push(0);
        }
        r[0] = r.len() as u8;
        r
    }

    fn image() -> Vec<u8> {
        let mut d = vec![0u8; 22 * 2048];
        let mut put = |sector: usize, at: usize, b: &[u8]| {
            d[sector * 2048 + at..sector * 2048 + at + b.len()].copy_from_slice(b)
        };
        put(16, 0, b"\x01CD001\x01");
        put(16, 128, &2048u16.to_le_bytes());
        put(16, 156, &rec(&[0], None, 18, 2048, 2));
        put(17, 0, b"\xffCD001\x01");
        put(18, 0, &rec(&[0], None, 18, 2048, 2));
        put(18, 34, &rec(b"BOOT", Some(b"boot"), 19, 4096, 2));
        put(19, 0, &rec(b"KERNEL.;1", None, 21, 5, 0));
        // The next record is in the directory's second sector.
        put(
            20,
            0,
            &rec(b"INITRD_T.GZ;1", Some(b"initrd.tar.gz"), 21, 3, 0),
        );
        put(20, 100, b"");
        put(21, 0, b"hello");
        d
    }

    #[test]
    fn finds_files() {
        let mut d = Mem(image());
        let iso = Iso::open(&mut d).unwrap();
        let at = |size| {
            Some(Extent {
                offset: 21 * 2048,
                size,
            })
        };
        assert_eq!(iso.find(&mut d, "/boot/kernel").unwrap(), at(5));
        assert_eq!(iso.find(&mut d, "/boot/initrd.tar.gz").unwrap(), at(3));
        assert_eq!(iso.find(&mut d, "/BOOT/Initrd.tar.gz").unwrap(), at(3));
        assert_eq!(iso.find(&mut d, "/boot/other").unwrap(), None);
        assert_eq!(iso.find(&mut d, "/boot").unwrap(), None, "a directory");
        assert_eq!(iso.find(&mut d, "/boot/kernel/x").unwrap(), None);
    }

    #[test]
    fn damaged_images() {
        let good = image();
        for n in (0..good.len()).step_by(97) {
            let mut d = Mem(good[..n].to_vec());
            if let Ok(iso) = Iso::open(&mut d) {
                let _ = iso.find(&mut d, "/boot/initrd.tar.gz");
            }
        }
        for at in (16 * 2048..16 * 2048 + 190).chain(18 * 2048..18 * 2048 + 90) {
            for v in [0, 1, 0x7F, 0xFF] {
                let mut d = Mem(good.clone());
                d.0[at] = v;
                if let Ok(iso) = Iso::open(&mut d) {
                    let _ = iso.find(&mut d, "/boot/initrd.tar.gz");
                }
            }
        }
    }

    /// The reader against a real image: SEFAR_ISO=FILE cargo test --lib
    #[test]
    fn a_real_image() {
        use std::io::{Read, Seek, SeekFrom};
        struct F(std::fs::File);
        impl Disk for F {
            fn read(&mut self, offset: u64, buf: &mut [u8]) -> Result<(), &'static str> {
                self.0.seek(SeekFrom::Start(offset)).map_err(|_| "seek")?;
                self.0.read_exact(buf).map_err(|_| "read")
            }
        }
        let Ok(path) = std::env::var("SEFAR_ISO") else {
            return;
        };
        let mut d = F(std::fs::File::open(path).unwrap());
        let iso = Iso::open(&mut d).unwrap();
        let k = iso.find(&mut d, "/boot/kernel").unwrap().unwrap();
        let mut file = vec![0u8; k.size as usize];
        d.read(k.offset, &mut file).unwrap();
        crate::elf::parse(&file).unwrap();
        assert!(iso.find(&mut d, "/boot/initrd.tar.gz").unwrap().is_some());
    }
}
