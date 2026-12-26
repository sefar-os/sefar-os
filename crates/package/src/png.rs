// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Reading an app's icon: PNG (8 bits a sample; grey, grey + alpha, RGB or
//! RGBA; not interlaced), with the DEFLATE decompressor it needs (RFC
//! 1951: stored, fixed and dynamic Huffman blocks; RFC 1950 zlib wrapper).
//! Written from the specifications. Checks every length and refuses what
//! it does not handle; never panics on any input.

use alloc::vec;
use alloc::vec::Vec;

/// The largest icon accepted, a side (larger ones are refused, not scaled).
pub const MAX_SIDE: u32 = 1024;

/// A decoded image: `w * h` pixels, RGBA, rows top to bottom.
pub struct Image {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

struct Bits<'a> {
    d: &'a [u8],
    at: usize,
    bit: u32,
}

impl Bits<'_> {
    fn get(&mut self, n: u32) -> Option<u32> {
        let mut v = 0;
        for i in 0..n {
            let byte = *self.d.get(self.at)?;
            v |= (((byte >> self.bit) & 1) as u32) << i;
            self.bit += 1;
            if self.bit == 8 {
                self.bit = 0;
                self.at += 1;
            }
        }
        Some(v)
    }
}

/// A canonical Huffman code: counts of codes per length, and symbols in
/// code order.
struct Huff {
    count: [u16; 16],
    sym: Vec<u16>,
}

impl Huff {
    fn new(lengths: &[u8]) -> Option<Huff> {
        let mut count = [0u16; 16];
        for &l in lengths {
            count[l as usize] += 1;
        }
        count[0] = 0;
        let mut left: i32 = 1;
        for &c in &count[1..] {
            left = left * 2 - c as i32;
            if left < 0 {
                return None; // over-subscribed
            }
        }
        let mut offs = [0u16; 16];
        for i in 1..15 {
            offs[i + 1] = offs[i] + count[i];
        }
        let mut sym = vec![0u16; lengths.len()];
        for (s, &l) in lengths.iter().enumerate() {
            if l != 0 {
                sym[offs[l as usize] as usize] = s as u16;
                offs[l as usize] += 1;
            }
        }
        Some(Huff { count, sym })
    }

    fn decode(&self, b: &mut Bits) -> Option<u16> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..16 {
            code |= b.get(1)? as i32;
            let c = self.count[len] as i32;
            if code - c < first {
                return self.sym.get((index + code - first) as usize).copied();
            }
            index += c;
            first = (first + c) << 1;
            code <<= 1;
        }
        None
    }
}

const LBASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEXT: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DBASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DEXT: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

/// Decompress zlib data, producing at most `limit` bytes.
pub fn inflate_zlib(d: &[u8], limit: usize) -> Option<Vec<u8>> {
    if d.len() < 2
        || d[0] & 15 != 8
        || ((d[0] as u16) << 8 | d[1] as u16) % 31 != 0
        || d[1] & 32 != 0
    {
        return None; // not deflate, bad check, or a preset dictionary
    }
    let mut b = Bits {
        d: &d[2..],
        at: 0,
        bit: 0,
    };
    let mut out = Vec::new();
    loop {
        let last = b.get(1)?;
        match b.get(2)? {
            0 => {
                if b.bit != 0 {
                    b.bit = 0;
                    b.at += 1;
                }
                let h = b.d.get(b.at..b.at + 4)?;
                let len = u16::from_le_bytes([h[0], h[1]]);
                if len != !u16::from_le_bytes([h[2], h[3]]) {
                    return None;
                }
                let data = b.d.get(b.at + 4..b.at + 4 + len as usize)?;
                if out.len() + data.len() > limit {
                    return None;
                }
                out.extend_from_slice(data);
                b.at += 4 + len as usize;
            }
            1 => {
                let mut l = [0u8; 288];
                l[..144].fill(8);
                l[144..256].fill(9);
                l[256..280].fill(7);
                l[280..].fill(8);
                let lit = Huff::new(&l)?;
                let dist = Huff::new(&[5u8; 30])?;
                block(&mut b, &lit, &dist, &mut out, limit)?;
            }
            2 => {
                let hlit = b.get(5)? as usize + 257;
                let hdist = b.get(5)? as usize + 1;
                let hclen = b.get(4)? as usize + 4;
                const ORDER: [usize; 19] = [
                    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
                ];
                let mut cl = [0u8; 19];
                for &o in &ORDER[..hclen] {
                    cl[o] = b.get(3)? as u8;
                }
                let clh = Huff::new(&cl)?;
                let mut lens = vec![0u8; hlit + hdist];
                let mut i = 0;
                while i < lens.len() {
                    let s = clh.decode(&mut b)?;
                    let (val, rep) = match s {
                        0..=15 => (s as u8, 1),
                        16 => (*lens.get(i.checked_sub(1)?)?, 3 + b.get(2)? as usize),
                        17 => (0, 3 + b.get(3)? as usize),
                        18 => (0, 11 + b.get(7)? as usize),
                        _ => return None,
                    };
                    if i + rep > lens.len() {
                        return None;
                    }
                    lens[i..i + rep].fill(val);
                    i += rep;
                }
                if lens[256] == 0 {
                    return None; // no end-of-block code
                }
                let lit = Huff::new(&lens[..hlit])?;
                let dist = Huff::new(&lens[hlit..])?;
                block(&mut b, &lit, &dist, &mut out, limit)?;
            }
            _ => return None,
        }
        if last == 1 {
            return Some(out);
        }
    }
}

fn block(b: &mut Bits, lit: &Huff, dist: &Huff, out: &mut Vec<u8>, limit: usize) -> Option<()> {
    loop {
        let s = lit.decode(b)? as usize;
        if s < 256 {
            if out.len() >= limit {
                return None;
            }
            out.push(s as u8);
        } else if s == 256 {
            return Some(());
        } else {
            let i = s - 257;
            let len = *LBASE.get(i)? as usize + b.get(*LEXT.get(i)? as u32)? as usize;
            let ds = dist.decode(b)? as usize;
            let d = *DBASE.get(ds)? as usize + b.get(*DEXT.get(ds)? as u32)? as usize;
            if d > out.len() || out.len() + len > limit {
                return None;
            }
            let from = out.len() - d;
            for k in 0..len {
                let c = out[from + k];
                out.push(c);
            }
        }
    }
}

/// Decode a PNG file.
pub fn decode(d: &[u8]) -> Option<Image> {
    if d.get(..8)? != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let mut at = 8;
    let (mut w, mut h, mut chans) = (0u32, 0u32, 0usize);
    let mut z = Vec::new();
    loop {
        let n = u32::from_be_bytes(d.get(at..at + 4)?.try_into().ok()?) as usize;
        let kind = d.get(at + 4..at + 8)?;
        let body = d.get(at + 8..at.checked_add(8 + n)?)?;
        match kind {
            b"IHDR" => {
                if body.len() != 13 {
                    return None;
                }
                w = u32::from_be_bytes(body[0..4].try_into().ok()?);
                h = u32::from_be_bytes(body[4..8].try_into().ok()?);
                chans = match body[9] {
                    0 => 1,
                    2 => 3,
                    4 => 2,
                    6 => 4,
                    _ => return None, // palette or unknown
                };
                if body[8] != 8 || body[12] != 0 || w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE
                {
                    return None;
                }
            }
            b"IDAT" => z.extend_from_slice(body),
            b"IEND" => break,
            _ => {}
        }
        at += 12 + n;
    }
    if chans == 0 {
        return None;
    }
    let stride = w as usize * chans;
    let raw = inflate_zlib(&z, (stride + 1) * h as usize)?;
    if raw.len() != (stride + 1) * h as usize {
        return None;
    }
    let mut prev = vec![0u8; stride];
    let mut rgba = Vec::with_capacity(w as usize * h as usize * 4);
    for y in 0..h as usize {
        let f = raw[y * (stride + 1)];
        let mut line = raw[y * (stride + 1) + 1..(y + 1) * (stride + 1)].to_vec();
        for i in 0..stride {
            let a = if i >= chans {
                line[i - chans] as i32
            } else {
                0
            };
            let b = prev[i] as i32;
            let c = if i >= chans {
                prev[i - chans] as i32
            } else {
                0
            };
            let add = match f {
                0 => 0,
                1 => a,
                2 => b,
                3 => (a + b) / 2,
                4 => {
                    let p = a + b - c;
                    let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
                    if pa <= pb && pa <= pc {
                        a
                    } else if pb <= pc {
                        b
                    } else {
                        c
                    }
                }
                _ => return None,
            };
            line[i] = line[i].wrapping_add(add as u8);
        }
        for px in line.chunks(chans) {
            let (r, g, bl, al) = match chans {
                1 => (px[0], px[0], px[0], 255),
                2 => (px[0], px[0], px[0], px[1]),
                3 => (px[0], px[1], px[2], 255),
                _ => (px[0], px[1], px[2], px[3]),
            };
            rgba.extend_from_slice(&[r, g, bl, al]);
        }
        prev = line;
    }
    Some(Image { w, h, rgba })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tls::sha2::{Hash, Sha256};

    #[test]
    fn the_calculator_icon() {
        // Reference from Python's zlib and the PNG filters.
        let img = decode(include_bytes!("../../../examples/calculator/icon.png")).unwrap();
        assert_eq!((img.w, img.h), (128, 128));
        let at = (64 * 128 + 64) * 4;
        assert_eq!(&img.rgba[at..at + 4], &[0xff, 0xff, 0xff, 0xff]);
        let mut h = Sha256::new();
        h.update(&img.rgba);
        let hex: std::string::String = h.finish().iter().map(|b| std::format!("{b:02x}")).collect();
        assert_eq!(
            hex,
            "1ebf418f538ada3d25514d6fa2d797b396a399b58eb0030e99373f580a3472d7"
        );
    }

    #[test]
    fn junk_never_panics() {
        let good = include_bytes!("../../../examples/calculator/icon.png");
        assert!(decode(b"").is_none());
        for n in 0..good.len() {
            let _ = decode(&good[..n]);
        }
        let mut x = good.to_vec();
        for i in (0..x.len()).step_by(7) {
            x[i] ^= 0x55;
            let _ = decode(&x);
        }
    }
}
