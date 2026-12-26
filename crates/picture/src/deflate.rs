// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! DEFLATE (RFC 1951) in its zlib wrapper (RFC 1950): read any stream, and
//! write one with the fixed codes.

use alloc::vec;
use alloc::vec::Vec;

struct Bits<'a> {
    d: &'a [u8],
    at: usize,
    hold: u64,
    n: u32,
}

impl Bits<'_> {
    /// At least 32 bits in `hold`, or all that is left.
    fn fill(&mut self) {
        while self.n <= 56 {
            let Some(&b) = self.d.get(self.at) else { break };
            self.hold |= u64::from(b) << self.n;
            self.at += 1;
            self.n += 8;
        }
    }

    fn take(&mut self, n: u32) -> Option<u32> {
        if self.n < n {
            self.fill();
            if self.n < n {
                return None;
            }
        }
        let v = (self.hold & ((1 << n) - 1)) as u32;
        self.hold >>= n;
        self.n -= n;
        Some(v)
    }

    /// Drop the rest of the byte; whole bytes held are given back.
    fn align(&mut self) {
        self.at -= (self.n / 8) as usize;
        self.hold = 0;
        self.n = 0;
    }
}

const FAST: u32 = 10;

/// A canonical Huffman code: codes up to `FAST` bits in one look, longer
/// ones by counting.
struct Huff {
    /// symbol << 4 | length; 0: longer, or no such code.
    fast: Vec<u16>,
    count: [u16; 16],
    sym: Vec<u16>,
}

impl Huff {
    fn new(lengths: &[u8]) -> Option<Huff> {
        let mut count = [0u16; 16];
        for &l in lengths {
            count[usize::from(l)] += 1;
        }
        count[0] = 0;
        let mut left = 1i32;
        let (mut first, mut start) = ([0u32; 16], [0usize; 16]);
        let (mut code, mut index) = (0u32, 0usize);
        for l in 1..16 {
            left = left * 2 - i32::from(count[l]);
            if left < 0 {
                return None; // more codes than there is room for
            }
            code = (code + u32::from(count[l - 1])) << 1;
            first[l] = code;
            start[l] = index;
            index += usize::from(count[l]);
        }
        let mut sym = vec![0u16; index];
        let mut fast = vec![0u16; 1 << FAST];
        let mut next = [0u32; 16];
        for (s, &l) in lengths.iter().enumerate() {
            let l = usize::from(l);
            if l == 0 {
                continue;
            }
            sym[start[l] + next[l] as usize] = s as u16;
            let code = first[l] + next[l];
            next[l] += 1;
            if l as u32 <= FAST {
                let low = (code.reverse_bits() >> (32 - l)) as usize;
                for i in (low..1 << FAST).step_by(1 << l) {
                    fast[i] = (s as u16) << 4 | l as u16;
                }
            }
        }
        Some(Huff { fast, count, sym })
    }

    fn read(&self, b: &mut Bits) -> Option<usize> {
        if b.n < 15 {
            b.fill();
        }
        let e = self.fast[(b.hold & ((1 << FAST) - 1)) as usize];
        if e != 0 {
            b.take(u32::from(e & 15))?;
            return Some(usize::from(e >> 4));
        }
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for l in 1..16 {
            code |= b.take(1)? as i32;
            let c = i32::from(self.count[l]);
            if code - c < first {
                return self
                    .sym
                    .get((index + code - first) as usize)
                    .map(|&s| usize::from(s));
            }
            index += c;
            first = (first + c) << 1;
            code <<= 1;
        }
        None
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

fn fixed_lengths() -> [u8; 288] {
    let mut l = [8u8; 288];
    l[144..256].fill(9);
    l[256..280].fill(7);
    l
}

/// Decompress a zlib stream of exactly `size` bytes; None if it is broken
/// or holds another number of bytes.
pub fn inflate(d: &[u8], size: usize) -> Option<Vec<u8>> {
    let head = u16::from_be_bytes([*d.first()?, *d.get(1)?]);
    if d[0] & 15 != 8 || head % 31 != 0 || d[1] & 32 != 0 {
        return None;
    }
    let mut b = Bits {
        d: &d[2..],
        at: 0,
        hold: 0,
        n: 0,
    };
    // Grown as it fills: a small file cannot take much memory by its word.
    let mut out = Vec::new();
    loop {
        let last = b.take(1)? == 1;
        match b.take(2)? {
            0 => {
                b.align();
                let h = b.d.get(b.at..b.at + 4)?;
                let len = u16::from_le_bytes([h[0], h[1]]);
                if len != !u16::from_le_bytes([h[2], h[3]]) {
                    return None;
                }
                let from = b.at + 4;
                let data = b.d.get(from..from + usize::from(len))?;
                if out.len() + data.len() > size {
                    return None;
                }
                out.extend_from_slice(data);
                b.at = from + usize::from(len);
            }
            1 => block(
                &mut b,
                &Huff::new(&fixed_lengths())?,
                &Huff::new(&[5; 30])?,
                &mut out,
                size,
            )?,
            2 => {
                let (lit, dist) = codes(&mut b)?;
                block(&mut b, &lit, &dist, &mut out, size)?;
            }
            _ => return None,
        }
        if last {
            break;
        }
    }
    b.align();
    let sum = b.d.get(b.at..b.at + 4)?;
    (out.len() == size && adler(&out).to_be_bytes() == sum).then_some(out)
}

/// The two codes of a dynamic block.
fn codes(b: &mut Bits) -> Option<(Huff, Huff)> {
    const ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    let lits = b.take(5)? as usize + 257;
    let dists = b.take(5)? as usize + 1;
    let n = b.take(4)? as usize + 4;
    let mut l = [0u8; 19];
    for &o in &ORDER[..n] {
        l[o] = b.take(3)? as u8;
    }
    let meta = Huff::new(&l)?;
    let mut lens = vec![0u8; lits + dists];
    let mut i = 0;
    while i < lens.len() {
        let s = meta.read(b)?;
        let (v, times) = match s {
            0..=15 => (s as u8, 1),
            16 => (*lens.get(i.checked_sub(1)?)?, 3 + b.take(2)? as usize),
            17 => (0, 3 + b.take(3)? as usize),
            _ => (0, 11 + b.take(7)? as usize),
        };
        lens.get_mut(i..i + times)?.fill(v);
        i += times;
    }
    if lens[256] == 0 {
        return None; // the block could never end
    }
    Some((Huff::new(&lens[..lits])?, Huff::new(&lens[lits..])?))
}

fn block(b: &mut Bits, lit: &Huff, dist: &Huff, out: &mut Vec<u8>, size: usize) -> Option<()> {
    loop {
        let s = lit.read(b)?;
        if s < 256 {
            if out.len() >= size {
                return None;
            }
            out.push(s as u8);
            continue;
        }
        if s == 256 {
            return Some(());
        }
        let i = s - 257;
        let len = usize::from(*LEN_BASE.get(i)?) + b.take(u32::from(*LEN_EXTRA.get(i)?))? as usize;
        let i = dist.read(b)?;
        let back =
            usize::from(*DIST_BASE.get(i)?) + b.take(u32::from(*DIST_EXTRA.get(i)?))? as usize;
        let from = out.len().checked_sub(back)?;
        if out.len() + len > size {
            return None;
        }
        if back >= len {
            out.extend_from_within(from..from + len);
        } else {
            for k in from..from + len {
                out.push(out[k]);
            }
        }
    }
}

fn adler(d: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for part in d.chunks(5552) {
        for &v in part {
            a += u32::from(v);
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    b << 16 | a
}

struct Out {
    d: Vec<u8>,
    hold: u32,
    n: u32,
}

impl Out {
    fn put(&mut self, v: u32, n: u32) {
        self.hold |= v << self.n;
        self.n += n;
        while self.n >= 8 {
            self.d.push(self.hold as u8);
            self.hold >>= 8;
            self.n -= 8;
        }
    }

    /// A code of the fixed literal table.
    fn literal(&mut self, s: u32) {
        let (code, n) = match s {
            0..=143 => (0x30 + s, 8),
            144..=255 => (0x190 + s - 144, 9),
            256..=279 => (s - 256, 7),
            _ => (0xc0 + s - 280, 8),
        };
        self.put(code.reverse_bits() >> (32 - n), n);
    }
}

/// Compress into a zlib stream: the last place each 4 bytes were seen, and
/// the fixed codes. Quick, and good enough for a screen's flat areas.
pub fn deflate(d: &[u8]) -> Vec<u8> {
    const BITS: u32 = 15;
    let mut o = Out {
        d: vec![0x78, 0x01],
        hold: 0,
        n: 0,
    };
    o.put(0b011, 3); // the last block, fixed codes
    let mut seen = vec![0u32; 1 << BITS];
    let mut i = 0;
    while i < d.len() {
        let mut len = 0;
        let mut back = 0;
        if let Some(four) = d.get(i..i + 4) {
            let v = u32::from_le_bytes([four[0], four[1], four[2], four[3]]);
            let slot = &mut seen[(v.wrapping_mul(0x9E37_79B1) >> (32 - BITS)) as usize];
            let last = core::mem::replace(slot, i as u32 + 1) as usize;
            if last > 0 && i + 1 - last <= 32768 {
                back = i + 1 - last;
                let most = (d.len() - i).min(258);
                len = (0..most)
                    .take_while(|&k| d[i + k] == d[last - 1 + k])
                    .count();
            }
        }
        if len < 4 {
            o.literal(u32::from(d[i]));
            i += 1;
            continue;
        }
        let l = LEN_BASE.partition_point(|&b| usize::from(b) <= len) - 1;
        o.literal(257 + l as u32);
        o.put(
            (len - usize::from(LEN_BASE[l])) as u32,
            u32::from(LEN_EXTRA[l]),
        );
        let s = DIST_BASE.partition_point(|&b| usize::from(b) <= back) - 1;
        o.put((s as u32).reverse_bits() >> 27, 5);
        o.put(
            (back - usize::from(DIST_BASE[s])) as u32,
            u32::from(DIST_EXTRA[s]),
        );
        i += len;
    }
    o.literal(256);
    o.put(0, 7); // fill the last byte
    let mut out = o.d;
    out.extend_from_slice(&adler(d).to_be_bytes());
    out
}
