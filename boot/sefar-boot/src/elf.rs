// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The kernel's file: a static x86-64 ELF linked in the top 2 GiB.

use crate::bytes;
use alloc::vec::Vec;

pub const PAGE: u64 = 4096;
/// Where the kernel may be linked.
const LOWEST: u64 = 0xFFFF_FFFF_8000_0000;
/// Far more than any kernel; keeps a damaged file from asking for all RAM.
const LARGEST: u64 = 256 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Segment {
    pub virt: u64,
    pub offset: usize,
    pub file_size: usize,
    pub mem_size: u64,
    pub write: bool,
    pub execute: bool,
}

#[derive(Debug)]
pub struct Kernel {
    pub entry: u64,
    /// In address order, each starting on a page of its own.
    pub segments: Vec<Segment>,
    /// The image: from `base`, `size` bytes (whole pages).
    pub base: u64,
    pub size: u64,
}

pub fn parse(file: &[u8]) -> Result<Kernel, &'static str> {
    const SHORT: &str = "the kernel file ends early";
    let u16_at = |at| bytes(file, at).map(u16::from_le_bytes).ok_or(SHORT);
    let u32_at = |at| bytes(file, at).map(u32::from_le_bytes).ok_or(SHORT);
    let u64_at = |at| bytes(file, at).map(u64::from_le_bytes).ok_or(SHORT);
    // 64-bit, little endian, version 1.
    if bytes(file, 0) != Some(*b"\x7fELF\x02\x01\x01") {
        return Err("the kernel is not a 64-bit ELF file");
    }
    if u16_at(16)? != 2 || u16_at(18)? != 62 {
        return Err("the kernel is not a static x86-64 program");
    }
    let entry = u64_at(24)?;
    let table = usize::try_from(u64_at(32)?).map_err(|_| SHORT)?;
    if u16_at(54)? != 56 {
        return Err("the kernel has unknown program headers");
    }
    let mut segments: Vec<Segment> = Vec::new();
    for i in 0..u16_at(56)? as usize {
        let h = table.checked_add(i * 56).ok_or(SHORT)?;
        if u32_at(h)? != 1 {
            continue; // not PT_LOAD
        }
        let flags = u32_at(h + 4)?;
        let s = Segment {
            virt: u64_at(h + 16)?,
            offset: u64_at(h + 8)? as usize,
            file_size: u64_at(h + 32)? as usize,
            mem_size: u64_at(h + 40)?,
            write: flags & 2 != 0,
            execute: flags & 1 != 0,
        };
        if s.mem_size == 0 {
            continue;
        }
        if s.offset
            .checked_add(s.file_size)
            .is_none_or(|e| e > file.len())
        {
            return Err(SHORT);
        }
        let end = s.virt.checked_add(s.mem_size);
        if s.virt < LOWEST || end.is_none_or(|e| e > u64::MAX - PAGE) {
            return Err("the kernel is linked at a wrong address");
        }
        if !s.virt.is_multiple_of(PAGE) || s.file_size as u64 > s.mem_size {
            return Err("the kernel has a bad segment");
        }
        let after = segments
            .last()
            .map_or(LOWEST, |p| (p.virt + p.mem_size).next_multiple_of(PAGE));
        if s.virt < after {
            return Err("the kernel's segments overlap");
        }
        segments.push(s);
    }
    let (Some(first), Some(last)) = (segments.first(), segments.last()) else {
        return Err("the kernel has nothing to load");
    };
    let base = first.virt;
    let size = (last.virt + last.mem_size).next_multiple_of(PAGE) - base;
    if size > LARGEST {
        return Err("the kernel is too large");
    }
    let inside = |s: &Segment| s.execute && (s.virt..s.virt + s.mem_size).contains(&entry);
    if !segments.iter().any(inside) {
        return Err("the kernel's entry point is outside its code");
    }
    Ok(Kernel {
        entry,
        segments,
        base,
        size,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec;

    /// (virt, offset, file size, memory size, flags) per segment.
    fn file(entry: u64, segs: &[(u64, u64, u64, u64, u32)]) -> Vec<u8> {
        let mut f = vec![0u8; 0x3000];
        f[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
        f[16..18].copy_from_slice(&2u16.to_le_bytes());
        f[18..20].copy_from_slice(&62u16.to_le_bytes());
        f[24..32].copy_from_slice(&entry.to_le_bytes());
        f[32..40].copy_from_slice(&64u64.to_le_bytes());
        f[54..56].copy_from_slice(&56u16.to_le_bytes());
        f[56..58].copy_from_slice(&(segs.len() as u16).to_le_bytes());
        for (i, s) in segs.iter().enumerate() {
            let h = 64 + i * 56;
            f[h..h + 4].copy_from_slice(&1u32.to_le_bytes());
            f[h + 4..h + 8].copy_from_slice(&s.4.to_le_bytes());
            for (at, v) in [(8, s.1), (16, s.0), (32, s.2), (40, s.3)] {
                f[h + at..h + at + 8].copy_from_slice(&v.to_le_bytes());
            }
        }
        f
    }
    const TEXT: (u64, u64, u64, u64, u32) = (LOWEST, 0x1000, 0x800, 0x800, 5);
    const DATA: (u64, u64, u64, u64, u32) = (LOWEST + 0x1000, 0x2000, 0x100, 0x5001, 6);

    #[test]
    fn a_kernel() {
        let k = parse(&file(LOWEST + 4, &[TEXT, DATA])).unwrap();
        assert_eq!((k.base, k.size, k.segments.len()), (LOWEST, 0x7000, 2));
        assert!(k.segments[0].execute && !k.segments[0].write);
        assert!(!k.segments[1].execute && k.segments[1].write);
    }

    #[test]
    fn damaged_files() {
        let good = file(LOWEST + 4, &[TEXT, DATA]);
        for n in 0..0x2100 {
            assert!(parse(&good[..n]).is_err(), "cut at {n}");
        }
        // Any single damaged header byte is an error or a kernel that still
        // fits its file.
        for at in 0..64 + 2 * 56 {
            for v in [0, 1, 0x7F, 0x80, 0xFF] {
                let mut f = good.clone();
                f[at] = v;
                if let Ok(k) = parse(&f) {
                    assert!(k.size <= LARGEST);
                    for s in &k.segments {
                        assert!(s.offset + s.file_size <= f.len());
                        assert!(s.virt >= k.base);
                        assert!(s.virt + s.mem_size <= k.base + k.size);
                    }
                }
            }
        }
        assert!(
            parse(&file(LOWEST + 0x1000, &[TEXT, DATA])).is_err(),
            "entry in data"
        );
        assert!(parse(&file(LOWEST, &[TEXT, TEXT])).is_err(), "overlap");
        assert!(
            parse(&file(0x1000, &[(0x1000, 0, 1, 1, 5)])).is_err(),
            "low address"
        );
        assert!(
            parse(&file(LOWEST, &[(LOWEST, 0, 1, 1 << 30, 5)])).is_err(),
            "huge"
        );
    }
}
