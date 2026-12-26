// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! PNG (W3C, third edition): every colour type and depth, interlaced or
//! not. Colour profiles and gamma are not applied.

use crate::{Error, Picture, area, deflate, pixel};
use alloc::vec;
use alloc::vec::Vec;

pub const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

/// Adam7: first column and row of each pass, and their steps.
const PASSES: [(usize, usize, usize, usize); 7] = [
    (0, 0, 8, 8),
    (4, 0, 8, 8),
    (0, 4, 4, 8),
    (2, 0, 4, 4),
    (0, 2, 2, 4),
    (1, 0, 2, 2),
    (0, 1, 1, 2),
];

fn be32(d: &[u8], at: usize) -> Result<u32, Error> {
    let b = d.get(at..at + 4).ok_or(Error::Broken)?;
    Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

struct Head {
    w: usize,
    h: usize,
    depth: usize,
    colour: u8,
    /// Samples in a pixel.
    samples: usize,
}

impl Head {
    fn row(&self, w: usize) -> usize {
        (w * self.samples * self.depth).div_ceil(8)
    }
}

pub fn decode(d: &[u8], most: u32) -> Result<Picture, Error> {
    let mut at = SIGNATURE.len();
    let mut head = None;
    let mut interlaced = false;
    let (mut palette, mut clear): (&[u8], &[u8]) = (&[], &[]);
    let mut z = Vec::new();
    let mut n = 0;
    loop {
        let len = be32(d, at)? as usize;
        let kind = d.get(at + 4..at + 8).ok_or(Error::Broken)?;
        let body = at
            .checked_add(8)
            .and_then(|a| d.get(a..a.checked_add(len)?))
            .ok_or(Error::Broken)?;
        match kind {
            b"IHDR" => {
                if len != 13 || head.is_some() {
                    return Err(Error::Broken);
                }
                let (w, h) = (be32(body, 0)?, be32(body, 4)?);
                n = area(w, h, most)?;
                let (depth, colour) = (body[8], body[9]);
                let (samples, depths): (usize, &[u8]) = match colour {
                    0 => (1, &[1, 2, 4, 8, 16]),
                    2 => (3, &[8, 16]),
                    3 => (1, &[1, 2, 4, 8]),
                    4 => (2, &[8, 16]),
                    6 => (4, &[8, 16]),
                    _ => return Err(Error::Broken),
                };
                if !depths.contains(&depth) || body[10] != 0 || body[11] != 0 || body[12] > 1 {
                    return Err(Error::Broken);
                }
                interlaced = body[12] == 1;
                head = Some(Head {
                    w: w as usize,
                    h: h as usize,
                    depth: usize::from(depth),
                    colour,
                    samples,
                });
            }
            b"PLTE" => palette = body,
            b"tRNS" => clear = body,
            b"IDAT" => z.extend_from_slice(body),
            b"IEND" => break,
            // A chunk that must be understood, and is not.
            k if k[0] & 0x20 == 0 => return Err(Error::Unsupported("PNG chunk")),
            _ => {}
        }
        at += 12 + len;
    }
    let head = head.ok_or(Error::Broken)?;
    let passes: &[_] = if interlaced { &PASSES } else { &[(0, 0, 1, 1)] };
    // The size of a pass; one with nothing in it has no rows at all.
    let sizes = passes.iter().map(|&(x, y, dx, dy)| {
        let w = head.w.saturating_sub(x).div_ceil(dx);
        let h = head.h.saturating_sub(y).div_ceil(dy);
        if w == 0 { (0, 0) } else { (w, h) }
    });
    let bytes = sizes
        .clone()
        .map(|(w, h)| if h == 0 { 0 } else { (head.row(w) + 1) * h })
        .sum();
    let mut raw = deflate::inflate(&z, bytes).ok_or(Error::Broken)?;
    let mut px = vec![0u32; n];
    let step = (head.samples * head.depth).div_ceil(8);
    let mut rest = &mut raw[..];
    for (&(x0, y0, dx, dy), (w, h)) in passes.iter().zip(sizes) {
        if h == 0 {
            continue;
        }
        let len = head.row(w);
        let (rows, after) = rest.split_at_mut((len + 1) * h);
        rest = after;
        unfilter(rows, len, step)?;
        for (y, row) in rows.chunks_exact(len + 1).enumerate() {
            let line = &mut px[(y0 + y * dy) * head.w..][..head.w];
            let to = line.iter_mut().skip(x0).step_by(dx);
            colours(&head, &row[1..], palette, clear, to);
        }
    }
    Ok(Picture {
        w: head.w as u32,
        h: head.h as u32,
        px,
        whole: true,
    })
}

/// Undo each row's filter, in place.
fn unfilter(rows: &mut [u8], len: usize, step: usize) -> Result<(), Error> {
    let mut above = vec![0u8; len];
    for row in rows.chunks_exact_mut(len + 1) {
        let (kind, line) = row.split_first_mut().ok_or(Error::Broken)?;
        match *kind {
            0 => {}
            1 => {
                for i in step..len {
                    line[i] = line[i].wrapping_add(line[i - step]);
                }
            }
            2 => {
                for (v, b) in line.iter_mut().zip(&above) {
                    *v = v.wrapping_add(*b);
                }
            }
            3 => {
                for i in 0..len {
                    let a = if i >= step { line[i - step] } else { 0 };
                    let mean = (u16::from(a) + u16::from(above[i])) / 2;
                    line[i] = line[i].wrapping_add(mean as u8);
                }
            }
            4 => {
                for i in 0..len {
                    let (a, c) = if i >= step {
                        (line[i - step], above[i - step])
                    } else {
                        (0, 0)
                    };
                    line[i] = line[i].wrapping_add(paeth(a, above[i], c));
                }
            }
            _ => return Err(Error::Broken),
        }
        above.copy_from_slice(line);
    }
    Ok(())
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let (x, y, z) = (i32::from(a), i32::from(b), i32::from(c));
    let p = x + y - z;
    let (pa, pb, pc) = ((p - x).abs(), (p - y).abs(), (p - z).abs());
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

/// One row's samples to pixels.
fn colours<'a>(
    head: &Head,
    row: &[u8],
    palette: &[u8],
    clear: &[u8],
    to: impl Iterator<Item = &'a mut u32>,
) {
    let depth = head.depth;
    // A sample as it is in the file; of 16 bits, both bytes.
    let whole = |i: usize| match depth {
        16 => u16::from_be_bytes([row[2 * i], row[2 * i + 1]]),
        8 => u16::from(row[i]),
        _ => {
            let bit = i * depth;
            let v = row[bit / 8] >> (8 - depth - bit % 8);
            u16::from(v) & ((1 << depth) - 1)
        }
    };
    let eight = |v: u16| match depth {
        16 => (v >> 8) as u8,
        8 => v as u8,
        _ => (u32::from(v) * 255 / ((1 << depth) - 1)) as u8,
    };
    // The one colour that is clear, for grey and RGB.
    let clear_at = |i: usize| {
        clear
            .get(2 * i..2 * i + 2)
            .map(|b| u16::from_be_bytes([b[0], b[1]]))
    };
    for (x, p) in to.enumerate() {
        let i = x * head.samples;
        *p = match head.colour {
            0 => {
                let v = whole(i);
                let a = if clear_at(0) == Some(v) { 0 } else { 255 };
                pixel(eight(v), eight(v), eight(v), a)
            }
            2 => {
                let c = [whole(i), whole(i + 1), whole(i + 2)];
                let gone = (0..3).all(|k| clear_at(k) == Some(c[k]));
                let a = if gone { 0 } else { 255 };
                pixel(eight(c[0]), eight(c[1]), eight(c[2]), a)
            }
            3 => {
                let v = usize::from(whole(i));
                let a = clear.get(v).copied().unwrap_or(255);
                match palette.get(3 * v..3 * v + 3) {
                    Some(c) => pixel(c[0], c[1], c[2], a),
                    None => pixel(0, 0, 0, 255),
                }
            }
            4 => {
                let v = eight(whole(i));
                pixel(v, v, v, eight(whole(i + 1)))
            }
            _ => pixel(
                eight(whole(i)),
                eight(whole(i + 1)),
                eight(whole(i + 2)),
                eight(whole(i + 3)),
            ),
        };
    }
}

fn crc(parts: [&[u8]; 2]) -> u32 {
    let mut table = [0u32; 256];
    for (i, t) in table.iter_mut().enumerate() {
        *t = (0..8).fold(i as u32, |c, _| {
            if c & 1 == 1 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            }
        });
    }
    !parts.iter().flat_map(|p| p.iter()).fold(!0u32, |c, &b| {
        table[((c ^ u32::from(b)) & 255) as usize] ^ (c >> 8)
    })
}

/// Write `w * h` pixels 0x..RRGGBB as a PNG without transparency. None: the
/// size and the pixels do not match.
pub fn encode(w: u32, h: u32, px: &[u32]) -> Option<Vec<u8>> {
    encode_as(w, h, px, 3)
}

/// The same for pixels 0xAARRGGBB, keeping how transparent they are.
pub fn encode_alpha(w: u32, h: u32, px: &[u32]) -> Option<Vec<u8>> {
    let solid = px.iter().all(|p| p >> 24 == 255);
    encode_as(w, h, px, if solid { 3 } else { 4 })
}

/// `each`: the bytes of a pixel, 3 or 4 (with transparency).
fn encode_as(w: u32, h: u32, px: &[u32], each: usize) -> Option<Vec<u8>> {
    let n = w.checked_mul(h)? as usize;
    if n == 0 || px.len() != n {
        return None;
    }
    let len = w as usize * each;
    let mut raw = Vec::with_capacity((len + 1) * h as usize);
    let mut above = vec![0u8; len];
    for row in px.chunks_exact(w as usize) {
        let line: Vec<u8> = row
            .iter()
            .flat_map(|p| {
                let rgba = [(p >> 16) as u8, (p >> 8) as u8, *p as u8, (p >> 24) as u8];
                rgba.into_iter().take(each)
            })
            .collect();
        // "Up" where the row looks like the one above, "Sub" elsewhere.
        let cost = |v: u8| u64::from((v as i8).unsigned_abs());
        let up: u64 = (0..len).map(|i| cost(line[i].wrapping_sub(above[i]))).sum();
        let left = |i: usize| if i >= each { line[i - each] } else { 0 };
        let sub: u64 = (0..len).map(|i| cost(line[i].wrapping_sub(left(i)))).sum();
        if up <= sub {
            raw.push(2);
            raw.extend((0..len).map(|i| line[i].wrapping_sub(above[i])));
        } else {
            raw.push(1);
            raw.extend((0..len).map(|i| line[i].wrapping_sub(left(i))));
        }
        above = line;
    }
    let mut out = Vec::from(SIGNATURE);
    let mut chunk = |kind: &[u8; 4], body: &[u8]| {
        out.extend_from_slice(&(body.len() as u32).to_be_bytes());
        out.extend_from_slice(kind);
        out.extend_from_slice(body);
        out.extend_from_slice(&crc([kind, body]).to_be_bytes());
    };
    let mut head = Vec::with_capacity(13);
    head.extend_from_slice(&w.to_be_bytes());
    head.extend_from_slice(&h.to_be_bytes());
    head.extend_from_slice(&[8, if each == 4 { 6 } else { 2 }, 0, 0, 0]);
    chunk(b"IHDR", &head);
    chunk(b"IDAT", &deflate::deflate(&raw));
    chunk(b"IEND", &[]);
    Some(out)
}
