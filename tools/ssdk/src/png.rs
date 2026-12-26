// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! The icon of a new app, written as a PNG file (RGBA, stored without
//! compression: small enough, and no compression code to carry).

/// The icon `ssdk new` writes: a rounded square in the desktop's accent
/// blue, lighter at the top, with a white window in it. The developer
/// replaces it with their own (`icon.png`, 128 x 128 or larger, square).
pub fn default_icon() -> Vec<u8> {
    const S: usize = 128;
    let mut px = vec![0u8; S * S * 4];
    for y in 0..S {
        for x in 0..S {
            // 4 x 4 samples a pixel, for smooth edges.
            let (mut tile, mut white) = (0u32, 0u32);
            for sy in 0..4 {
                for sx in 0..4 {
                    let (fx, fy) = (
                        x as f32 + (sx as f32 + 0.5) / 4.0,
                        y as f32 + (sy as f32 + 0.5) / 4.0,
                    );
                    if in_round_rect(fx, fy, (4.0, 4.0, 124.0, 124.0), 28.0) {
                        tile += 1;
                        let frame = in_round_rect(fx, fy, (28.0, 34.0, 100.0, 94.0), 9.0)
                            && !in_round_rect(fx, fy, (34.0, 52.0, 94.0, 88.0), 4.0);
                        if frame {
                            white += 1;
                        }
                    }
                }
            }
            let t = y as f32 / S as f32;
            let blue = [mix(0x7a, 0x3f, t), mix(0xa6, 0x6c, t), mix(0xf5, 0xd9, t)];
            let i = (y * S + x) * 4;
            for (c, b) in blue.iter().enumerate() {
                let w = if tile > 0 {
                    white as f32 / tile as f32
                } else {
                    0.0
                };
                px[i + c] = (*b as f32 * (1.0 - w) + 255.0 * w).round() as u8;
            }
            px[i + 3] = (tile * 255 / 16) as u8;
        }
    }
    encode(S as u32, S as u32, &px)
}

fn mix(a: u8, b: u8, t: f32) -> u8 {
    (a as f32 + (b as f32 - a as f32) * t).round() as u8
}

/// Is (x, y) inside the rectangle `r` = (x0, y0, x1, y1) with corners of radius `rad`?
fn in_round_rect(x: f32, y: f32, r: (f32, f32, f32, f32), rad: f32) -> bool {
    let (x0, y0, x1, y1) = r;
    if x < x0 || x >= x1 || y < y0 || y >= y1 {
        return false;
    }
    let cx = x.clamp(x0 + rad, x1 - rad);
    let cy = y.clamp(y0 + rad, y1 - rad);
    (x - cx).powi(2) + (y - cy).powi(2) <= rad * rad
}

/// A PNG file of `w` x `h` RGBA pixels (straight alpha), row by row.
pub fn encode(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    let row = w as usize * 4;
    let mut raw = Vec::with_capacity((row + 1) * h as usize);
    for line in rgba.chunks(row).take(h as usize) {
        raw.push(0); // no filter
        raw.extend_from_slice(line);
    }
    // A zlib stream of stored deflate blocks (at most 65535 bytes each).
    let mut z = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65535).collect();
    for (i, b) in blocks.iter().enumerate() {
        z.push(u8::from(i + 1 == blocks.len()));
        let len = b.len() as u16;
        z.extend(len.to_le_bytes());
        z.extend((!len).to_le_bytes());
        z.extend_from_slice(b);
    }
    z.extend(adler32(&raw).to_be_bytes());
    let mut ihdr = Vec::new();
    ihdr.extend(w.to_be_bytes());
    ihdr.extend(h.to_be_bytes());
    ihdr.extend([8, 6, 0, 0, 0]); // 8 bits, RGBA, deflate, no filter set, not interlaced
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut png, b"IHDR", &ihdr);
    chunk(&mut png, b"IDAT", &z);
    chunk(&mut png, b"IEND", &[]);
    png
}

fn chunk(out: &mut Vec<u8>, ty: &[u8; 4], data: &[u8]) {
    out.extend((data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend(ty);
    out.extend(data);
    let crc = crc32(&out[start..]);
    out.extend(crc.to_be_bytes());
}

fn crc32(d: &[u8]) -> u32 {
    let mut c = !0u32;
    for &b in d {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    !c
}

fn adler32(d: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in d {
        a = (a + u32::from(x)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksums() {
        // Known values: CRC-32 and Adler-32 of "123456789", and of "IEND".
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(adler32(b"123456789"), 0x091E_01DE);
        assert_eq!(crc32(b"IEND"), 0xAE42_6082);
    }

    #[test]
    fn the_icon_is_a_png_of_128_pixels() {
        let p = default_icon();
        assert_eq!(&p[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&p[12..16], b"IHDR");
        assert_eq!(u32::from_be_bytes(p[16..20].try_into().unwrap()), 128);
        assert_eq!(u32::from_be_bytes(p[20..24].try_into().unwrap()), 128);
        assert!(p.ends_with(&[0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82]));
    }
}
