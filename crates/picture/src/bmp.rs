// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! BMP: 1, 4, 8, 16, 24 and 32 bits a pixel, not compressed.

use crate::{Error, Picture, area, pixel};
use alloc::vec::Vec;

fn le16(d: &[u8], at: usize) -> Result<u32, Error> {
    let b = d.get(at..at + 2).ok_or(Error::Broken)?;
    Ok(u32::from(u16::from_le_bytes([b[0], b[1]])))
}

fn le32(d: &[u8], at: usize) -> Result<u32, Error> {
    let b = d.get(at..at + 4).ok_or(Error::Broken)?;
    Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// The bits of `mask` in `v`, stretched to 0..=255.
fn part(v: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let most = u64::from(mask >> shift);
    (u64::from((v & mask) >> shift) * 255 / most) as u8
}

pub fn decode(d: &[u8], most: u32) -> Result<Picture, Error> {
    let data = le32(d, 10)? as usize;
    let head = le32(d, 14)? as usize;
    if head < 40 {
        return Err(Error::Unsupported("OS/2 BMP"));
    }
    let (w, h) = (le32(d, 18)? as i32, le32(d, 22)? as i32);
    if w <= 0 || h == 0 || h == i32::MIN {
        return Err(Error::Broken);
    }
    let down = h < 0;
    let (w, h) = (w as u32, h.unsigned_abs());
    let n = area(w, h, most)?;
    let (bits, packing) = (le16(d, 28)?, le32(d, 30)?);
    let masks = match (packing, bits) {
        (0, 16) => [0x7c00, 0x03e0, 0x001f, 0],
        (0, 24 | 32) => [0xff_0000, 0xff00, 0xff, 0],
        (0, 1 | 4 | 8) => [0; 4],
        // Masks after a 40-byte head, or inside a longer one.
        (3 | 6, 16 | 32) => {
            let alpha = if head >= 56 || packing == 6 {
                le32(d, 66)?
            } else {
                0
            };
            [le32(d, 54)?, le32(d, 58)?, le32(d, 62)?, alpha]
        }
        (1 | 2, _) => return Err(Error::Unsupported("compressed BMP")),
        _ => return Err(Error::Broken),
    };
    let used = match le32(d, 46)? as usize {
        0 => 1 << bits.min(8),
        used => used.min(256),
    };
    let palette = d.get(14 + head..).unwrap_or(&[]);
    let palette = &palette[..palette.len().min(4 * used)];
    let stride = (w as usize * bits as usize).div_ceil(32) * 4;
    let rows = d.get(data..).ok_or(Error::Broken)?;
    if rows.len() / stride < h as usize {
        return Err(Error::Broken);
    }
    let mut px = Vec::with_capacity(n);
    for y in 0..h as usize {
        let y = if down { y } else { h as usize - 1 - y };
        let row = &rows[y * stride..][..stride];
        for x in 0..w as usize {
            let v = match bits {
                32 => {
                    u32::from_le_bytes([row[4 * x], row[4 * x + 1], row[4 * x + 2], row[4 * x + 3]])
                }
                24 => u32::from_le_bytes([row[3 * x], row[3 * x + 1], row[3 * x + 2], 0]),
                16 => u32::from(u16::from_le_bytes([row[2 * x], row[2 * x + 1]])),
                _ => {
                    let bit = x * bits as usize;
                    let v = u32::from(row[bit / 8]) >> (8 - bits as usize - bit % 8);
                    let i = (v & ((1 << bits) - 1)) as usize;
                    px.push(match palette.get(4 * i..4 * i + 3) {
                        Some(c) => pixel(c[2], c[1], c[0], 255),
                        None => pixel(0, 0, 0, 255),
                    });
                    continue;
                }
            };
            let a = if masks[3] == 0 {
                255
            } else {
                part(v, masks[3])
            };
            px.push(pixel(
                part(v, masks[0]),
                part(v, masks[1]),
                part(v, masks[2]),
                a,
            ));
        }
    }
    Ok(Picture {
        w,
        h,
        px,
        whole: true,
    })
}
