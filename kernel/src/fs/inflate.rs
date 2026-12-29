// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! gzip (RFC 1952) and DEFLATE (RFC 1951) decompression, streaming: the
//! output is handed to a sink in pieces, keeping only the 32 KiB history
//! DEFLATE refers back to. Used for the compressed initrd.
//!
//! Untrusted input: every read is bounds-checked, back references must
//! stay inside the history, Huffman tables must be well formed, and the
//! gzip trailer (CRC-32 and length) must match.

use alloc::vec::Vec;

pub type Error = &'static str;

/// Window kept for back references (DEFLATE's maximum distance).
const HISTORY: usize = 32 * 1024;
/// Output is passed on once this much has piled up.
const FLUSH_AT: usize = 3 * HISTORY;

struct Bits<'a> {
    d: &'a [u8],
    pos: usize,
    buf: u64,
    n: u32,
}

impl<'a> Bits<'a> {
    fn refill(&mut self) {
        // Decode a whole number of bytes. Do not count the overlapping
        // high bits: byte_pos() must still locate the gzip trailer exactly.
        if self.n <= 56 && self.d.len() - self.pos >= 8 {
            let count = (64 - self.n) / 8;
            let word = u64::from_le_bytes(self.d[self.pos..self.pos + 8].try_into().unwrap());
            self.buf |= word << self.n;
            self.pos += count as usize;
            self.n += count * 8;
            return;
        }
        while self.n <= 56 && self.pos < self.d.len() {
            self.buf |= (self.d[self.pos] as u64) << self.n;
            self.pos += 1;
            self.n += 8;
        }
    }

    fn bits(&mut self, k: u32) -> Result<u32, Error> {
        if self.n < k {
            self.refill();
            if self.n < k {
                return Err("truncated data");
            }
        }
        let v = (self.buf & ((1u64 << k) - 1)) as u32;
        self.buf >>= k;
        self.n -= k;
        Ok(v)
    }

    /// Drop bits up to the next byte boundary.
    fn align(&mut self) {
        let r = self.n % 8;
        self.buf >>= r;
        self.n -= r;
    }

    /// Byte position of the next unread whole byte (after `align`).
    fn byte_pos(&self) -> usize {
        self.pos - (self.n / 8) as usize
    }
}

/// Codes up to this many bits are found with one table lookup.
const FAST: u32 = 10;

/// A canonical Huffman code.
struct Huffman {
    /// Indexed by the next FAST input bits: symbol << 4 | length (0: the
    /// code is longer, decode bit by bit).
    fast: Vec<u16>,
    /// Number of codes of each length, and symbols ordered by code.
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl Huffman {
    fn new(lengths: &[u8]) -> Result<Self, Error> {
        let mut counts = [0u16; 16];
        for &l in lengths {
            counts[l as usize] += 1;
        }
        counts[0] = 0;
        // Over-subscribed codes are invalid (incomplete ones are allowed,
        // as zlib does for the single-code distance case).
        let mut left: i32 = 1;
        for &c in &counts[1..] {
            left = left * 2 - c as i32;
            if left < 0 {
                return Err("bad Huffman code");
            }
        }
        let mut offs = [0u16; 16];
        for l in 1..15 {
            offs[l + 1] = offs[l] + counts[l];
        }
        let mut symbols = alloc::vec![0u16; lengths.len()];
        for (sym, &l) in lengths.iter().enumerate() {
            if l != 0 {
                symbols[offs[l as usize] as usize] = sym as u16;
                offs[l as usize] += 1;
            }
        }
        // Fast table: assign canonical codes and store them bit-reversed
        // (DEFLATE sends Huffman codes most significant bit first).
        let mut fast = alloc::vec![0u16; 1 << FAST];
        let mut code = 0u32;
        let mut next = [0u32; 16];
        for l in 1..16 {
            code = (code + counts[l - 1] as u32) << 1;
            next[l] = code;
        }
        for (sym, &l) in lengths.iter().enumerate() {
            let l = l as u32;
            if l == 0 {
                continue;
            }
            let c = next[l as usize];
            next[l as usize] += 1;
            if l <= FAST {
                let rev = c.reverse_bits() >> (32 - l);
                let mut i = rev;
                while i < 1 << FAST {
                    fast[i as usize] = (sym as u16) << 4 | l as u16;
                    i += 1 << l;
                }
            }
        }
        Ok(Self {
            fast,
            counts,
            symbols,
        })
    }

    fn decode(&self, b: &mut Bits) -> Result<u16, Error> {
        if b.n < 15 {
            b.refill();
        }
        let e = self.fast[(b.buf & ((1 << FAST) - 1)) as usize];
        let len = (e & 15) as u32;
        if len != 0 && len <= b.n {
            b.buf >>= len;
            b.n -= len;
            return Ok(e >> 4);
        }
        // Longer code: one bit at a time.
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for l in 1..16 {
            code |= b.bits(1)? as i32;
            let count = self.counts[l] as i32;
            if code - first < count {
                return Ok(self.symbols[(index + code - first) as usize]);
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err("bad Huffman code")
    }
}

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

/// Output with the history window; full pieces go to the sink.
struct Out<'s> {
    win: Vec<u8>,
    /// Bytes already passed on (so the history may be shorter than the
    /// distance only at the very start).
    total: u64,
    crc: u32,
    sink: &'s mut dyn FnMut(&[u8]) -> Result<(), Error>,
}

impl Out<'_> {
    fn flush(&mut self, keep: usize) -> Result<(), Error> {
        let n = self.win.len().saturating_sub(keep);
        if n == 0 {
            return Ok(());
        }
        self.crc = crc32(self.crc, &self.win[..n]);
        self.total += n as u64;
        (self.sink)(&self.win[..n])?;
        self.win.copy_within(n.., 0);
        self.win.truncate(self.win.len() - n);
        Ok(())
    }

    fn push(&mut self, b: u8) -> Result<(), Error> {
        self.win.push(b);
        if self.win.len() >= FLUSH_AT {
            self.flush(HISTORY)?;
        }
        Ok(())
    }

    fn copy(&mut self, dist: usize, len: usize) -> Result<(), Error> {
        if dist == 0 || dist > self.win.len() {
            return Err("back reference before the start");
        }
        let start = self.win.len() - dist;
        if dist >= len {
            self.win.extend_from_within(start..start + len);
        } else {
            // Overlapping matches repeat the prefix, doubling the available run.
            if dist == 1 {
                self.win.resize(start + 1 + len, self.win[start]);
            } else {
                let mut left = len;
                while left != 0 {
                    let take = left.min(self.win.len() - start);
                    self.win.extend_from_within(start..start + take);
                    left -= take;
                }
            }
        }
        if self.win.len() >= FLUSH_AT {
            self.flush(HISTORY)?;
        }
        Ok(())
    }
}

fn block(b: &mut Bits, out: &mut Out, lit: &Huffman, dist: &Huffman) -> Result<(), Error> {
    loop {
        let sym = lit.decode(b)? as usize;
        match sym {
            0..=255 => out.push(sym as u8)?,
            256 => return Ok(()),
            257..=285 => {
                let i = sym - 257;
                let len = LEN_BASE[i] as usize + b.bits(LEN_EXTRA[i] as u32)? as usize;
                let d = dist.decode(b)? as usize;
                if d >= 30 {
                    return Err("bad distance code");
                }
                let dist = DIST_BASE[d] as usize + b.bits(DIST_EXTRA[d] as u32)? as usize;
                out.copy(dist, len)?;
            }
            _ => return Err("bad length code"),
        }
    }
}

fn fixed() -> Result<(Huffman, Huffman), Error> {
    let mut l = [0u8; 288];
    l[..144].fill(8);
    l[144..256].fill(9);
    l[256..280].fill(7);
    l[280..].fill(8);
    Ok((Huffman::new(&l)?, Huffman::new(&[5u8; 30])?))
}

fn dynamic(b: &mut Bits) -> Result<(Huffman, Huffman), Error> {
    const ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    let nlit = b.bits(5)? as usize + 257;
    let ndist = b.bits(5)? as usize + 1;
    let ncode = b.bits(4)? as usize + 4;
    if nlit > 286 || ndist > 30 {
        return Err("bad code counts");
    }
    let mut cl = [0u8; 19];
    for &i in &ORDER[..ncode] {
        cl[i] = b.bits(3)? as u8;
    }
    let clh = Huffman::new(&cl)?;
    let mut lengths = alloc::vec![0u8; nlit + ndist];
    let mut i = 0;
    while i < lengths.len() {
        let sym = clh.decode(b)?;
        let (val, rep) = match sym {
            0..=15 => (sym as u8, 1),
            16 if i > 0 => (lengths[i - 1], 3 + b.bits(2)? as usize),
            17 => (0, 3 + b.bits(3)? as usize),
            18 => (0, 11 + b.bits(7)? as usize),
            _ => return Err("bad code length"),
        };
        if i + rep > lengths.len() {
            return Err("code lengths overflow");
        }
        lengths[i..i + rep].fill(val);
        i += rep;
    }
    if lengths[256] == 0 {
        return Err("no end-of-block code");
    }
    Ok((
        Huffman::new(&lengths[..nlit])?,
        Huffman::new(&lengths[nlit..])?,
    ))
}

/// Decompress the gzip file `src`, passing the output to `sink` in pieces.
/// Returns the number of bytes produced.
#[cfg(feature = "ktest")]
pub fn gunzip(src: &[u8], sink: &mut dyn FnMut(&[u8]) -> Result<(), Error>) -> Result<u64, Error> {
    member(src, sink).map(|(size, _)| size)
}

/// Also return the input offset following this member's checked trailer.
pub fn member(
    src: &[u8],
    sink: &mut dyn FnMut(&[u8]) -> Result<(), Error>,
) -> Result<(u64, usize), Error> {
    const FEXTRA: u8 = 4;
    const FNAME: u8 = 8;
    const FCOMMENT: u8 = 16;
    const FHCRC: u8 = 2;
    if src.len() < 18 || src[0] != 0x1f || src[1] != 0x8b || src[2] != 8 {
        return Err("not a gzip file");
    }
    let flags = src[3];
    let mut p = 10;
    let skip_cstr = |p: &mut usize| -> Result<(), Error> {
        let end = src[*p..].iter().position(|&c| c == 0).ok_or("bad header")?;
        *p += end + 1;
        Ok(())
    };
    if flags & FEXTRA != 0 {
        let x = u16::from_le_bytes([src[p], src[p + 1]]) as usize;
        p += 2 + x;
    }
    if flags & FNAME != 0 {
        skip_cstr(&mut p)?;
    }
    if flags & FCOMMENT != 0 {
        skip_cstr(&mut p)?;
    }
    if flags & FHCRC != 0 {
        p += 2;
    }
    if p >= src.len() {
        return Err("bad header");
    }
    let mut b = Bits {
        d: src,
        pos: p,
        buf: 0,
        n: 0,
    };
    let mut out = Out {
        win: Vec::with_capacity(FLUSH_AT + 300),
        total: 0,
        crc: 0,
        sink,
    };
    loop {
        let last = b.bits(1)? == 1;
        match b.bits(2)? {
            0 => {
                b.align();
                let len = b.bits(16)?;
                let nlen = b.bits(16)?;
                if len != !nlen & 0xffff {
                    return Err("bad stored block");
                }
                for _ in 0..len {
                    out.push(b.bits(8)? as u8)?;
                }
            }
            1 => {
                let (l, d) = fixed()?;
                block(&mut b, &mut out, &l, &d)?;
            }
            2 => {
                let (l, d) = dynamic(&mut b)?;
                block(&mut b, &mut out, &l, &d)?;
            }
            _ => return Err("bad block type"),
        }
        if last {
            break;
        }
    }
    out.flush(0)?;
    b.align();
    let t = b.byte_pos();
    let trailer = src.get(t..t + 8).ok_or("truncated trailer")?;
    let crc = u32::from_le_bytes(trailer[0..4].try_into().unwrap());
    let size = u32::from_le_bytes(trailer[4..8].try_into().unwrap());
    if crc != out.crc {
        return Err("CRC mismatch");
    }
    if size != out.total as u32 {
        return Err("length mismatch");
    }
    Ok((out.total, t + 8))
}

/// Sefar gzip extra field from scripts/pack-demand.py. Only a single
/// basename is allowed, and no bytes are inflated to answer a stat.
pub fn program_header(src: &[u8]) -> Result<(&str, usize, usize), Error> {
    let bad = "invalid deferred program";
    if src.len() < 25 || !src.starts_with(&[31, 139, 8, 6]) || &src[12..14] != b"SF" {
        return Err(bad);
    }
    let extra = u16::from_le_bytes([src[10], src[11]]) as usize;
    let end = 12 + extra;
    if !(13..=76).contains(&extra)
        || end + 2 > src.len()
        || u16::from_le_bytes([src[14], src[15]]) as usize + 4 != extra
        || crc32(0, &src[..end]) as u16 != u16::from_le_bytes([src[end], src[end + 1]])
    {
        return Err(bad);
    }
    let body = u32::from_le_bytes(src[16..20].try_into().unwrap()) as usize;
    let size = u32::from_le_bytes(src[20..24].try_into().unwrap()) as usize;
    let len = body.checked_add(end + 2).ok_or(bad)?;
    if !(1..=512 << 20).contains(&size)
        || body < 10
        || len > src.len()
        || src[len - 4..len] != (size as u32).to_le_bytes()
    {
        return Err(bad);
    }
    let name = &src[24..end];
    if !name
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || matches!(*b, b'-' | b'_'))
    {
        return Err(bad);
    }
    Ok((core::str::from_utf8(name).map_err(|_| bad)?, size, len))
}

pub const UNIT: usize = 128 * 1024;

/// A packed program: its name, its size when unpacked, its members in order,
/// and how many bytes of the source they take.
pub type ProgramParts<'a> = (&'a str, usize, Vec<&'a [u8]>, usize);

/// Consume one ordinary SF member or a complete ordered browser group.
/// Never trust a member's length until both header and ISIZE agree.
pub fn program_parts(src: &[u8]) -> Result<ProgramParts<'_>, Error> {
    let (name, size, len) = program_header(src)?;
    let bad = "invalid program group";
    let Some(tag) = name.strip_prefix("sefar-browser__pg_") else {
        if size < 4 {
            return Err(bad);
        }
        return Ok((name, size, alloc::vec![&src[..len]], len));
    };
    let (_, total) = tag.split_once('_').ok_or(bad)?;
    let total = usize::from_str_radix(total, 16).map_err(|_| bad)?;
    if !(UNIT + 1..=512 << 20).contains(&total) {
        return Err(bad);
    }
    let mut parts = Vec::new();
    let mut used = 0;
    for i in 0..total.div_ceil(UNIT) {
        let (label, n, span) = program_header(&src[used..])?;
        if label != alloc::format!("sefar-browser__pg_{i:08x}_{total:08x}")
            || n != UNIT.min(total - i * UNIT)
        {
            return Err(bad);
        }
        parts.push(&src[used..used + span]);
        used += span;
    }
    Ok(("sefar-browser", total, parts, used))
}

/// CRC-32 (IEEE, as gzip uses) lookup table, computed at compile time.
const CRC_TABLE: [u32; 256] = {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 {
                0xedb8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
};

/// CRC-32 (IEEE, as gzip uses), continuing from `crc`.
pub fn crc32(crc: u32, data: &[u8]) -> u32 {
    let mut c = !crc;
    // Consume eight bytes per iteration, avoiding a serial lookup per byte.
    static SLICES: [[u32; 256]; 8] = {
        let mut tables = [CRC_TABLE; 8];
        let mut n = 1;
        while n < 8 {
            let mut i = 0;
            while i < 256 {
                let v = tables[n - 1][i];
                tables[n][i] = CRC_TABLE[(v & 255) as usize] ^ (v >> 8);
                i += 1;
            }
            n += 1;
        }
        tables
    };
    let (blocks, rest) = data.as_chunks::<8>();
    for b in blocks {
        let x = (u32::from_le_bytes([b[0], b[1], b[2], b[3]]) ^ c).to_le_bytes();
        c = SLICES[7][x[0] as usize]
            ^ SLICES[6][x[1] as usize]
            ^ SLICES[5][x[2] as usize]
            ^ SLICES[4][x[3] as usize]
            ^ SLICES[3][b[4] as usize]
            ^ SLICES[2][b[5] as usize]
            ^ SLICES[1][b[6] as usize]
            ^ SLICES[0][b[7] as usize];
    }
    for &b in rest {
        c = CRC_TABLE[((c ^ b as u32) & 0xff) as usize] ^ (c >> 8);
    }
    !c
}
