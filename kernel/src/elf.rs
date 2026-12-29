// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! ELF64 loader for x86-64 programs: fixed-address executables (ET_EXEC),
//! and position-independent programs and shared objects (ET_DYN), which
//! the caller places with [`Image::relocate`]. A program may name an
//! interpreter (`PT_INTERP`, the dynamic loader).
//!
//! Untrusted input: every field is bounds-checked, segments must lie in
//! the user half below the stack, must not overlap, and may not be both
//! writable and executable.

use crate::errno::{Errno, KResult};
use crate::memory::PAGE_SIZE;
use alloc::vec::Vec;

const PT_LOAD: u32 = 1;
const PT_INTERP: u32 = 3;
const PT_NOTE: u32 = 4;
const ET_EXEC: u16 = 2;
const ET_DYN: u16 = 3;
const PF_X: u32 = 1;
const PF_W: u32 = 2;

/// Lowest address a segment may use (keeps page 0 and low memory unmapped).
pub const MIN_VADDR: u64 = 0x1_0000;
/// Segments must end below this (the stack region starts above).
pub const MAX_VADDR: u64 = 0x7000_0000_0000;
const MAX_IMAGE: u64 = 64 * 1024 * 1024;
const MAX_STATIC_NATIVE_IMAGE: u64 = 320 << 20;

#[derive(Debug, Clone)]
pub struct Segment {
    pub vaddr: u64,
    pub memsz: u64,
    pub file_off: usize,
    pub file_len: usize,
    pub writable: bool,
    pub executable: bool,
}

#[derive(Debug)]
pub struct Image {
    pub entry: u64,
    pub segments: Vec<Segment>,
    /// No "Sefar" note: a Linux program (Linux system calls, auxv).
    pub linux: bool,
    /// Where the program headers are in memory (0 if not loaded), for
    /// the Linux `AT_PHDR` auxiliary vector entry.
    pub phdr: u64,
    pub phnum: u16,
    /// Position independent (ET_DYN): addresses are relative until
    /// [`Image::relocate`] adds the load address.
    pub relocatable: bool,
    /// The interpreter (dynamic loader) the program asks for.
    pub interp: Option<alloc::string::String>,
}

impl Image {
    /// Place the image at `bias` (0 for ET_EXEC) and check that every
    /// segment lies in the allowed range.
    pub fn relocate(&mut self, bias: u64) -> KResult<()> {
        if !self.relocatable && bias != 0 {
            return Err(Errno::Inval);
        }
        for s in &mut self.segments {
            s.vaddr = s.vaddr.checked_add(bias).ok_or(Errno::NoExec)?;
            let end = s.vaddr.checked_add(s.memsz).ok_or(Errno::NoExec)?;
            if s.vaddr < MIN_VADDR || end > MAX_VADDR {
                return Err(Errno::NoExec);
            }
        }
        self.entry += bias;
        if self.phdr != 0 {
            self.phdr += bias;
        }
        Ok(())
    }

    /// End of the highest segment.
    pub fn end(&self) -> u64 {
        self.segments
            .iter()
            .map(|s| s.vaddr + s.memsz)
            .max()
            .unwrap_or(0)
    }
}

/// Does the note area `n` hold the note "Sefar" (type 1)?
fn has_sefar_note(mut n: &[u8]) -> KResult<bool> {
    while n.len() >= 12 {
        let (namesz, descsz, ty) = (u32_at(n, 0) as usize, u32_at(n, 4) as usize, u32_at(n, 8));
        let name_end = 12 + namesz;
        let next = 12 + namesz.next_multiple_of(4) + descsz.next_multiple_of(4);
        if name_end > n.len() {
            return Ok(false);
        }
        // "OpenOS" is the note programs built before 0.80 carry (old name).
        if ty == 1 && matches!(&n[12..name_end], b"Sefar\0" | b"OpenOS\0") {
            // Never fall back to the Linux decoder for an unknown native ABI.
            if descsz != 4 || next > n.len() || u32_at(n, next - 4) != 1 {
                return Err(Errno::NoExec);
            }
            return Ok(true);
        }
        if next > n.len() {
            return Ok(false);
        }
        n = &n[next..];
    }
    Ok(false)
}

fn u16_at(d: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([d[o], d[o + 1]])
}
fn u32_at(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(d[o..o + 4].try_into().unwrap())
}
fn u64_at(d: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(d[o..o + 8].try_into().unwrap())
}

pub fn parse(d: &[u8]) -> KResult<Image> {
    parse_prefix(d, d.len())
}

/// Headers and interpreter notes must fit in the validated first member.
/// PT_LOAD ranges are bounded by the size of the entire indexed file.
pub(crate) fn parse_prefix(d: &[u8], file_len: usize) -> KResult<Image> {
    let bad = Errno::NoExec;
    if d.len() < 64 || &d[0..4] != b"\x7fELF" {
        return Err(bad);
    }
    // 64-bit, little endian, version 1, executable, x86-64.
    let ty = u16_at(d, 16);
    if d[4] != 2
        || d[5] != 1
        || d[6] != 1
        || (ty != ET_EXEC && ty != ET_DYN)
        || u16_at(d, 18) != 0x3E
    {
        return Err(bad);
    }
    let entry = u64_at(d, 24);
    let phoff = u64_at(d, 32) as usize;
    let phentsize = u16_at(d, 54) as usize;
    let phnum = u16_at(d, 56) as usize;
    if phentsize != 56 || phnum == 0 || phnum > 64 {
        return Err(bad);
    }
    let ph_end = phoff.checked_add(phnum * 56).ok_or(bad)?;
    if ph_end > d.len() {
        return Err(bad);
    }

    let mut segments: Vec<Segment> = Vec::new();
    let mut total = 0u64;
    let mut sefar = false;
    let mut interp = None;
    for i in 0..phnum {
        let p = phoff + i * 56;
        if u32_at(d, p) == PT_INTERP {
            let (off, len) = (u64_at(d, p + 8) as usize, u64_at(d, p + 32) as usize);
            let s = off
                .checked_add(len)
                .and_then(|end| d.get(off..end))
                .ok_or(bad)?;
            let s = s.strip_suffix(&[0]).unwrap_or(s);
            if s.is_empty() || s.len() > 255 || s[0] != b'/' {
                return Err(bad);
            }
            interp = Some(core::str::from_utf8(s).map_err(|_| bad)?.into());
            continue;
        }
        if u32_at(d, p) == PT_NOTE {
            let (off, len) = (u64_at(d, p + 8) as usize, u64_at(d, p + 32) as usize);
            if let Some(n) = off.checked_add(len).and_then(|end| d.get(off..end)) {
                sefar |= has_sefar_note(n)?;
            }
            continue;
        }
        if u32_at(d, p) != PT_LOAD {
            continue;
        }
        let fl = u32_at(d, p + 4);
        let (off, vaddr, filesz, memsz) = (
            u64_at(d, p + 8),
            u64_at(d, p + 16),
            u64_at(d, p + 32),
            u64_at(d, p + 40),
        );
        let end = vaddr.checked_add(memsz).ok_or(bad)?;
        let file_end = off.checked_add(filesz).ok_or(bad)?;
        if memsz == 0 {
            continue;
        }
        // Fixed addresses are checked here; relocatable ones by `relocate`.
        let range_ok = ty == ET_DYN || (vaddr >= MIN_VADDR && end <= MAX_VADDR);
        if filesz > memsz || file_end > file_len as u64 || !range_ok || end > MAX_VADDR {
            return Err(bad);
        }
        if fl & PF_W != 0 && fl & PF_X != 0 {
            return Err(bad); // W^X
        }
        total = total.checked_add(memsz).ok_or(Errno::NoMem)?;
        if total > MAX_STATIC_NATIVE_IMAGE {
            return Err(Errno::NoMem);
        }
        // Page ranges of LOAD segments must not overlap.
        let (pstart, pend) = (vaddr / PAGE_SIZE, end.div_ceil(PAGE_SIZE));
        if segments
            .iter()
            .any(|s| pstart < (s.vaddr + s.memsz).div_ceil(PAGE_SIZE) && s.vaddr / PAGE_SIZE < pend)
        {
            return Err(bad);
        }
        segments.push(Segment {
            vaddr,
            memsz,
            file_off: off as usize,
            file_len: filesz as usize,
            writable: fl & PF_W != 0,
            executable: fl & PF_X != 0,
        });
    }
    // PT_NOTE may follow the last LOAD. Allow large static native binaries
    // while retaining the previous bound on expansion beyond the file size.
    if total > MAX_IMAGE
        && (!sefar || interp.is_some() || total.saturating_sub(file_len as u64) > MAX_IMAGE)
    {
        return Err(Errno::NoMem);
    }
    let in_exec = segments
        .iter()
        .any(|s| s.executable && (s.vaddr..s.vaddr + s.memsz).contains(&entry));
    if segments.is_empty() || !in_exec {
        return Err(bad);
    }
    // The program headers are in memory if a segment loads that part.
    let phdr = segments
        .iter()
        .find(|s| s.file_off <= phoff && ph_end <= s.file_off + s.file_len)
        .map_or(0, |s| s.vaddr + (phoff - s.file_off) as u64);
    Ok(Image {
        entry,
        segments,
        linux: !sefar,
        phdr,
        phnum: phnum as u16,
        relocatable: ty == ET_DYN,
        interp,
    })
}
