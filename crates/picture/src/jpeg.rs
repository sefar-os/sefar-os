// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! JPEG (ITU-T T.81): baseline, extended and progressive Huffman pictures
//! of 8 bits, grey or three colours (JFIF's YCbCr, or RGB when Adobe's
//! marker says so), turned as the camera's EXIF orientation says.
//! Arithmetic coding, lossless and CMYK pictures are refused.

use crate::{Error, Picture, area, pixel};
use alloc::vec;
use alloc::vec::Vec;

/// The most scans read: a small file could ask for the whole picture to be
/// gone through again and again.
const SCANS: usize = 200;

/// Where the coefficients of a block go, in the order they are stored.
const ZIGZAG: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

const FAST: u32 = 9;

struct Huff {
    /// symbol << 8 | length, for codes up to `FAST` bits; 0: longer.
    fast: Vec<u16>,
    /// For each length: the first code, the number of codes, where their
    /// symbols start.
    first: [i32; 17],
    count: [i32; 17],
    start: [usize; 17],
    sym: Vec<u8>,
}

impl Huff {
    fn new(counts: &[u8], sym: &[u8]) -> Option<Huff> {
        let mut h = Huff {
            fast: vec![0; 1 << FAST],
            first: [0; 17],
            count: [0; 17],
            start: [0; 17],
            sym: Vec::from(sym),
        };
        let (mut code, mut index) = (0i32, 0usize);
        for (l, &n) in (1u32..).zip(counts) {
            let n = i32::from(n);
            if code + n > 1 << l {
                return None;
            }
            h.first[l as usize] = code;
            h.count[l as usize] = n;
            h.start[l as usize] = index;
            for c in code..code + n {
                if l <= FAST {
                    let low = (c as usize) << (FAST - l);
                    let s = u16::from(sym[index]) << 8 | l as u16;
                    h.fast[low..low + (1 << (FAST - l))].fill(s);
                }
                index += 1;
            }
            code = (code + n) << 1;
        }
        Some(h)
    }
}

/// The bits of a scan. After its end it gives zeros and says `over`.
struct Bits<'a> {
    d: &'a [u8],
    at: usize,
    hold: u32,
    n: u32,
    /// Bits that were asked for and not there.
    over: bool,
}

impl Bits<'_> {
    fn fill(&mut self) {
        while self.n <= 24 {
            let b = match (self.d.get(self.at), self.d.get(self.at + 1)) {
                (Some(0xff), Some(0)) => {
                    self.at += 2;
                    0xff
                }
                // A marker, or the end of the file: the scan stops here.
                (Some(0xff) | None, _) => return,
                (Some(&b), _) => {
                    self.at += 1;
                    b
                }
            };
            self.hold |= u32::from(b) << (24 - self.n);
            self.n += 8;
        }
    }

    fn skip(&mut self, n: u32) {
        if self.n < n {
            self.over = true;
            self.n = 0;
            self.hold = 0;
        } else {
            self.n -= n;
            self.hold <<= n;
        }
    }

    /// `n` bits (at most 16).
    fn take(&mut self, n: u32) -> i32 {
        if n == 0 {
            return 0;
        }
        if self.n < n {
            self.fill();
        }
        let v = self.hold >> (32 - n);
        self.skip(n);
        v as i32
    }

    /// A number of `n` bits as JPEG writes signed ones.
    fn signed(&mut self, n: u32) -> i32 {
        let v = self.take(n);
        if n > 0 && v < 1 << (n - 1) {
            v - (1 << n) + 1
        } else {
            v
        }
    }

    fn symbol(&mut self, h: &Huff) -> u8 {
        if self.n < 16 {
            self.fill();
        }
        let e = h.fast[(self.hold >> (32 - FAST)) as usize];
        if e != 0 {
            self.skip(u32::from(e & 255));
            return (e >> 8) as u8;
        }
        for l in FAST + 1..=16 {
            let i = l as usize;
            let c = (self.hold >> (32 - l)) as i32 - h.first[i];
            if (0..h.count[i]).contains(&c) {
                self.skip(l);
                return h.sym[h.start[i] + c as usize];
            }
        }
        self.over = true; // no such code
        0
    }

    /// Go past a restart marker, if that is what comes next.
    fn restart(&mut self) -> bool {
        (self.hold, self.n) = (0, 0);
        while self.d.get(self.at) == Some(&0xff) && self.d.get(self.at + 1) == Some(&0xff) {
            self.at += 1;
        }
        let there = self.d.get(self.at) == Some(&0xff)
            && matches!(self.d.get(self.at + 1), Some(0xd0..=0xd7));
        if there {
            self.at += 2;
        }
        there
    }
}

struct Part {
    id: u8,
    /// Blocks in a unit, across and down.
    h: usize,
    v: usize,
    quant: usize,
    /// Its size in samples, and in blocks (padded to whole units).
    w: usize,
    tall: usize,
    across: usize,
    down: usize,
    coef: Vec<i16>,
}

struct Frame {
    w: usize,
    h: usize,
    progressive: bool,
    /// The largest `h` and `v`; units across and down.
    hmax: usize,
    vmax: usize,
    units: (usize, usize),
    parts: Vec<Part>,
}

/// What a scan holds: coefficients `from..=to`, and which of their bits.
#[derive(Clone, Copy)]
struct Band {
    from: usize,
    to: usize,
    high: u32,
    low: u32,
}

fn be16(d: &[u8], at: usize) -> Result<usize, Error> {
    let b = d.get(at..at + 2).ok_or(Error::Broken)?;
    Ok(usize::from(u16::from_be_bytes([b[0], b[1]])))
}

#[derive(Default)]
struct Decoder {
    quant: [Option<[u16; 64]>; 4],
    dc: [Option<Huff>; 4],
    ac: [Option<Huff>; 4],
    restart: usize,
    frame: Option<Frame>,
    /// Adobe's marker says the colours are RGB.
    rgb: bool,
    turn: u16,
}

pub fn decode(d: &[u8], most: u32) -> Result<Picture, Error> {
    let mut j = Decoder::default();
    let mut at = 2;
    let mut scans = 0;
    let mut whole = true;
    loop {
        // To the next marker.
        while at < d.len() && (d[at] != 0xff || matches!(d.get(at + 1), Some(0 | 0xff))) {
            at += 1;
        }
        let Some(&kind) = d.get(at + 1) else {
            // The file ends without saying so: show what there is.
            whole = false;
            break;
        };
        at += 2;
        match kind {
            0xd9 => break,
            0xd0..=0xd8 | 0x01 => continue,
            _ => {}
        }
        let seg = be16(d, at)
            .ok()
            .and_then(|len| d.get(at + 2..at + len.max(2)));
        let Some(seg) = seg else {
            whole = false;
            break;
        };
        at += seg.len() + 2;
        match kind {
            0xdb => j.quant_tables(seg)?,
            0xc4 => j.huff_tables(seg)?,
            0xdd => j.restart = be16(seg, 0)?,
            0xc0..=0xc2 => j.start(seg, kind == 0xc2, most)?,
            0xc3 | 0xc5..=0xc7 | 0xc9..=0xcf => return Err(Error::Unsupported("JPEG coding")),
            0xe1 => j.turn = orientation(seg).unwrap_or(j.turn),
            0xee if seg.starts_with(b"Adobe") => j.rgb = seg.get(11) == Some(&0),
            0xda => {
                scans += 1;
                if scans > SCANS {
                    return Err(Error::Broken);
                }
                let (end, complete) = j.scan(seg, d, at)?;
                at = end;
                whole &= complete;
            }
            _ => {}
        }
    }
    if scans == 0 {
        return Err(Error::Broken);
    }
    let mut p = j.picture()?;
    p.whole = whole;
    Ok(turned(p, j.turn))
}

impl Decoder {
    fn quant_tables(&mut self, mut seg: &[u8]) -> Result<(), Error> {
        while let Some((&head, rest)) = seg.split_first() {
            let wide = head >> 4 != 0;
            let bytes = if wide { 128 } else { 64 };
            let table = rest.get(..bytes).ok_or(Error::Broken)?;
            let mut q = [0u16; 64];
            for (i, &z) in ZIGZAG.iter().enumerate() {
                q[usize::from(z)] = if wide {
                    u16::from_be_bytes([table[2 * i], table[2 * i + 1]])
                } else {
                    u16::from(table[i])
                };
            }
            *self
                .quant
                .get_mut(usize::from(head & 15))
                .ok_or(Error::Broken)? = Some(q);
            seg = &rest[bytes..];
        }
        Ok(())
    }

    fn huff_tables(&mut self, mut seg: &[u8]) -> Result<(), Error> {
        while !seg.is_empty() {
            let counts = seg.get(1..17).ok_or(Error::Broken)?;
            let n: usize = counts.iter().map(|&c| usize::from(c)).sum();
            let sym = seg.get(17..17 + n).ok_or(Error::Broken)?;
            let table = match seg[0] >> 4 {
                0 => &mut self.dc,
                1 => &mut self.ac,
                _ => return Err(Error::Broken),
            };
            *table
                .get_mut(usize::from(seg[0] & 15))
                .ok_or(Error::Broken)? = Some(Huff::new(counts, sym).ok_or(Error::Broken)?);
            seg = &seg[17 + n..];
        }
        Ok(())
    }

    fn start(&mut self, seg: &[u8], progressive: bool, most: u32) -> Result<(), Error> {
        if self.frame.is_some() || seg.len() < 6 {
            return Err(Error::Broken);
        }
        if seg[0] != 8 {
            return Err(Error::Unsupported("12-bit JPEG"));
        }
        let (h, w) = (be16(seg, 1)?, be16(seg, 3)?);
        area(w as u32, h as u32, most)?;
        let n = usize::from(seg[5]);
        match n {
            1 | 3 => {}
            4 => return Err(Error::Unsupported("CMYK JPEG")),
            _ => return Err(Error::Broken),
        }
        let list = seg.get(6..6 + 3 * n).ok_or(Error::Broken)?;
        let mut sizes = Vec::new();
        for c in list.chunks_exact(3) {
            // One colour alone has one block in a unit, whatever it says.
            let (h, v) = if n == 1 {
                (1, 1)
            } else {
                (c[1] >> 4, c[1] & 15)
            };
            if !(1..=4).contains(&h) || !(1..=4).contains(&v) || c[2] > 3 {
                return Err(Error::Broken);
            }
            sizes.push((c[0], usize::from(h), usize::from(v), usize::from(c[2])));
        }
        let hmax = sizes.iter().map(|s| s.1).max().unwrap_or(1);
        let vmax = sizes.iter().map(|s| s.2).max().unwrap_or(1);
        let units = (w.div_ceil(8 * hmax), h.div_ceil(8 * vmax));
        let parts = sizes
            .into_iter()
            .map(|(id, ph, pv, quant)| {
                let (across, down) = (units.0 * ph, units.1 * pv);
                Part {
                    id,
                    h: ph,
                    v: pv,
                    quant,
                    w: (w * ph).div_ceil(hmax),
                    tall: (h * pv).div_ceil(vmax),
                    across,
                    down,
                    coef: vec![0; across * down * 64],
                }
            })
            .collect();
        self.frame = Some(Frame {
            w,
            h,
            progressive,
            hmax,
            vmax,
            units,
            parts,
        });
        Ok(())
    }

    /// Read the scan whose data start at `at`; where it ends, and whether
    /// all of it was there.
    fn scan(&mut self, seg: &[u8], d: &[u8], at: usize) -> Result<(usize, bool), Error> {
        let frame = self.frame.as_mut().ok_or(Error::Broken)?;
        let n = usize::from(*seg.first().ok_or(Error::Broken)?);
        let list = seg.get(1..1 + 2 * n).ok_or(Error::Broken)?;
        let tail = seg.get(1 + 2 * n..4 + 2 * n).ok_or(Error::Broken)?;
        let mut which: Vec<(usize, usize, usize)> = Vec::new();
        for c in list.chunks_exact(2) {
            let i = frame.parts.iter().position(|p| p.id == c[0]);
            let i = i.ok_or(Error::Broken)?;
            let (dc, ac) = (usize::from(c[1] >> 4), usize::from(c[1] & 15));
            if which.iter().any(|w| w.0 == i) || dc > 3 || ac > 3 {
                return Err(Error::Broken);
            }
            which.push((i, dc, ac));
        }
        let band = if frame.progressive {
            Band {
                from: usize::from(tail[0]),
                to: usize::from(tail[1]),
                high: u32::from(tail[2] >> 4),
                low: u32::from(tail[2] & 15),
            }
        } else {
            Band {
                from: 0,
                to: 63,
                high: 0,
                low: 0,
            }
        };
        if which.is_empty()
            || band.to > 63
            || band.from > band.to
            || band.low > 13
            // Later scans of a progressive picture hold one colour, and the
            // mean values never share a scan with the rest.
            || frame.progressive && band.from == 0 && band.to != 0
            || band.from > 0 && which.len() > 1
        {
            return Err(Error::Broken);
        }
        for &(_, dc, ac) in &which {
            let needs_dc = band.from == 0 && band.high == 0;
            if needs_dc && self.dc[dc].is_none() || band.to > 0 && self.ac[ac].is_none() {
                return Err(Error::Broken);
            }
        }

        let mut b = Bits {
            d,
            at,
            hold: 0,
            n: 0,
            over: false,
        };
        let mut mean = [0i32; 4];
        let mut run = 0u32;
        // One colour alone: its own blocks, without the units' padding.
        let alone = which.len() == 1;
        let (cols, rows) = if alone {
            let p = &frame.parts[which[0].0];
            (p.w.div_ceil(8), p.tall.div_ceil(8))
        } else {
            frame.units
        };
        let total = cols * rows;
        for unit in 0..total {
            if self.restart > 0 && unit > 0 && unit % self.restart == 0 {
                if !b.restart() {
                    return Ok((b.at, false));
                }
                b.over = false;
                mean = [0; 4];
                run = 0;
            }
            if b.over {
                // Nothing more until a restart; without one, the end.
                if self.restart == 0 {
                    return Ok((b.at, false));
                }
                continue;
            }
            let (ux, uy) = (unit % cols, unit / cols);
            for &(i, dc, ac) in &which {
                let p = &mut frame.parts[i];
                let (bw, bh) = if alone { (1, 1) } else { (p.h, p.v) };
                for k in 0..bw * bh {
                    let (x, y) = (ux * bw + k % bw, uy * bh + k / bw);
                    let start = (y * p.across + x) * 64;
                    let block = &mut p.coef[start..start + 64];
                    let (dc, ac) = (self.dc[dc].as_ref(), self.ac[ac].as_ref());
                    if frame.progressive {
                        progressive(&mut b, block, band, dc, ac, &mut mean[i], &mut run);
                    } else if let (Some(dc), Some(ac)) = (dc, ac) {
                        sequential(&mut b, block, dc, ac, &mut mean[i]);
                    }
                }
            }
        }
        Ok((b.at, !b.over))
    }

    fn picture(&self) -> Result<Picture, Error> {
        let f = self.frame.as_ref().ok_or(Error::Broken)?;
        let mut planes = Vec::new();
        for p in &f.parts {
            let q = self.quant[p.quant].as_ref().ok_or(Error::Broken)?;
            planes.push(plane(p, q));
        }
        let mut px = Vec::with_capacity(f.w * f.h);
        if let [grey] = &planes[..] {
            for y in 0..f.h {
                let row = &grey[y * f.parts[0].across * 8..][..f.w];
                px.extend(row.iter().map(|&v| pixel(v, v, v, 255)));
            }
        } else {
            let mut rows = [vec![0u8; f.w], vec![0u8; f.w], vec![0u8; f.w]];
            for y in 0..f.h {
                for ((row, plane), p) in rows.iter_mut().zip(&planes).zip(&f.parts) {
                    stretch(row, plane, p, f, y);
                }
                for x in 0..f.w {
                    let (a, b, c) = (rows[0][x], rows[1][x], rows[2][x]);
                    px.push(if self.rgb {
                        pixel(a, b, c, 255)
                    } else {
                        from_ycc(a, b, c)
                    });
                }
            }
        }
        Ok(Picture {
            w: f.w as u32,
            h: f.h as u32,
            px,
            whole: true,
        })
    }
}

fn sequential(b: &mut Bits, block: &mut [i16], dc: &Huff, ac: &Huff, mean: &mut i32) {
    let n = u32::from(b.symbol(dc)).min(16);
    *mean = mean.wrapping_add(b.signed(n));
    block[0] = *mean as i16;
    let mut k = 1;
    while k < 64 {
        let s = b.symbol(ac);
        let (skip, n) = (usize::from(s >> 4), u32::from(s & 15));
        if n == 0 {
            if skip < 15 {
                return;
            }
            k += 16;
            continue;
        }
        k += skip;
        let v = b.signed(n);
        if k < 64 {
            block[usize::from(ZIGZAG[k])] = v as i16;
        }
        k += 1;
    }
}

fn progressive(
    b: &mut Bits,
    block: &mut [i16],
    band: Band,
    dc: Option<&Huff>,
    ac: Option<&Huff>,
    mean: &mut i32,
    run: &mut u32,
) {
    let bit = 1i16 << band.low;
    if band.from == 0 {
        if band.high > 0 {
            if b.take(1) == 1 {
                block[0] |= bit;
            }
        } else if let Some(dc) = dc {
            let n = u32::from(b.symbol(dc)).min(16);
            *mean = mean.wrapping_add(b.signed(n));
            block[0] = (*mean << band.low) as i16;
        }
        return;
    }
    let Some(ac) = ac else { return };
    let mut k = band.from;
    if band.high == 0 {
        if *run > 0 {
            *run -= 1;
            return;
        }
        while k <= band.to {
            let s = b.symbol(ac);
            let (skip, n) = (usize::from(s >> 4), u32::from(s & 15));
            if n == 0 {
                if skip < 15 {
                    // This block and `run` more have nothing left.
                    *run = (1 << skip) - 1 + b.take(skip as u32) as u32;
                    return;
                }
                k += 16;
                continue;
            }
            k += skip;
            let v = b.signed(n);
            if k <= band.to {
                block[usize::from(ZIGZAG[k])] = (v << band.low) as i16;
            }
            k += 1;
        }
        return;
    }
    // One more bit of what is there already, and values that are new.
    let refine = |b: &mut Bits, c: &mut i16| {
        if b.take(1) == 1 && *c & bit == 0 {
            *c = c.wrapping_add(if *c > 0 { bit } else { -bit });
        }
    };
    if *run == 0 {
        while k <= band.to {
            let s = b.symbol(ac);
            let (mut skip, n) = (s >> 4, s & 15);
            let mut new = 0;
            if n == 0 {
                if skip < 15 {
                    *run = (1 << skip) + b.take(u32::from(skip)) as u32;
                    break;
                }
            } else {
                new = if b.take(1) == 1 { bit } else { -bit };
            }
            while k <= band.to {
                let c = &mut block[usize::from(ZIGZAG[k])];
                k += 1;
                if *c != 0 {
                    refine(b, c);
                } else if skip == 0 {
                    *c = new;
                    break;
                } else {
                    skip -= 1;
                }
            }
        }
    }
    if *run > 0 {
        for &z in &ZIGZAG[k..=band.to.max(k - 1)] {
            let c = &mut block[usize::from(z)];
            if *c != 0 {
                refine(b, c);
            }
        }
        *run -= 1;
    }
}

/// All the blocks of a colour, back from frequencies to samples.
fn plane(p: &Part, q: &[u16; 64]) -> Vec<u8> {
    let stride = p.across * 8;
    let mut out = vec![0u8; stride * p.down * 8];
    for (i, block) in p.coef.chunks_exact(64).enumerate() {
        let at = i / p.across * 8 * stride + i % p.across * 8;
        let samples = inverse(block, q);
        for (y, row) in samples.chunks_exact(8).enumerate() {
            out[at + y * stride..][..8].copy_from_slice(row);
        }
    }
    out
}

/// The inverse cosine transform of one block (T.81, A.3.3), rows then
/// columns, in fixed point.
fn inverse(block: &[i16], q: &[u16; 64]) -> [u8; 64] {
    let value = |i: usize| (i32::from(block[i]) * i32::from(q[i])).clamp(-32767, 32767);
    if block[1..].iter().all(|&c| c == 0) {
        return [(((value(0) + 4) >> 3) + 128).clamp(0, 255) as u8; 64];
    }
    let mut mid = [0i32; 64];
    for y in 0..8 {
        let row = core::array::from_fn(|x| value(y * 8 + x));
        let line = eight(row, 10);
        for x in 0..8 {
            mid[y * 8 + x] = line[x].clamp(-32767, 32767);
        }
    }
    let mut out = [0u8; 64];
    for x in 0..8 {
        let line = eight(core::array::from_fn(|y| mid[y * 8 + x]), 16);
        for y in 0..8 {
            out[y * 8 + x] = (line[y] + 128).clamp(0, 255) as u8;
        }
    }
    out
}

/// Eight values through the transform; the result is shifted down by
/// `shift`. The factors are cos(k pi / 16) / 2 in 1/8192.
fn eight(v: [i32; 8], shift: u32) -> [i32; 8] {
    const C: [i64; 8] = [0, 4017, 3784, 3406, 2896, 2276, 1567, 799];
    let v = v.map(i64::from);
    let (a, b) = ((v[0] + v[4]) * C[4], (v[0] - v[4]) * C[4]);
    let (c, d) = (v[2] * C[2] + v[6] * C[6], v[2] * C[6] - v[6] * C[2]);
    let even = [a + c, b + d, b - d, a - c];
    let odd = [
        v[1] * C[1] + v[3] * C[3] + v[5] * C[5] + v[7] * C[7],
        v[1] * C[3] - v[3] * C[7] - v[5] * C[1] - v[7] * C[5],
        v[1] * C[5] - v[3] * C[1] + v[5] * C[7] + v[7] * C[3],
        v[1] * C[7] - v[3] * C[5] + v[5] * C[3] - v[7] * C[1],
    ];
    let half = 1i64 << (shift - 1);
    core::array::from_fn(|i| {
        let s = if i < 4 {
            even[i] + odd[i]
        } else {
            even[7 - i] - odd[7 - i]
        };
        ((s + half) >> shift) as i32
    })
}

/// Row `y` of the picture from a colour that may have fewer samples: each
/// pixel is mixed from the samples around its middle.
fn stretch(row: &mut [u8], plane: &[u8], p: &Part, f: &Frame, y: usize) {
    let stride = p.across * 8;
    if (p.h, p.v) == (f.hmax, f.vmax) {
        row.copy_from_slice(&plane[y * stride..][..f.w]);
        return;
    }
    // The sample before the middle of pixel `i`, and how far past its own
    // middle that is, in 1/256.
    let near = |i: usize, n: usize, max: usize, len: usize| {
        let at = ((2 * i + 1) * n * 128 / max).saturating_sub(128);
        let low = (at / 256).min(len - 1);
        (low, (low + 1).min(len - 1), (at % 256) as u32)
    };
    let (y0, y1, fy) = near(y, p.v, f.vmax, p.tall);
    let (up, down) = (&plane[y0 * stride..][..p.w], &plane[y1 * stride..][..p.w]);
    for (x, out) in row.iter_mut().enumerate() {
        let (x0, x1, fx) = near(x, p.h, f.hmax, p.w);
        let mix = |r: &[u8]| u32::from(r[x0]) * (256 - fx) + u32::from(r[x1]) * fx;
        *out = ((mix(up) * (256 - fy) + mix(down) * fy + (1 << 15)) >> 16) as u8;
    }
}

/// JFIF's colours to RGB (in 1/65536).
fn from_ycc(y: u8, cb: u8, cr: u8) -> u32 {
    let y = i32::from(y) << 16;
    let (cb, cr) = (i32::from(cb) - 128, i32::from(cr) - 128);
    let to = |v: i32| ((v + (1 << 15)) >> 16).clamp(0, 255) as u8;
    pixel(
        to(y + 91881 * cr),
        to(y - 22554 * cb - 46802 * cr),
        to(y + 116130 * cb),
        255,
    )
}

/// EXIF's orientation (tag 0x112), 1 to 8.
fn orientation(seg: &[u8]) -> Option<u16> {
    let t = seg.strip_prefix(b"Exif\0\0")?;
    let little = match t.get(..4)? {
        b"II*\0" => true,
        b"MM\0*" => false,
        _ => return None,
    };
    let u16_at = |at: usize| {
        let b = [*t.get(at)?, *t.get(at + 1)?];
        Some(if little {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        })
    };
    let (a, b) = (u32::from(u16_at(4)?), u32::from(u16_at(6)?));
    let dir = if little { b << 16 | a } else { a << 16 | b } as usize;
    let dir = (dir < t.len()).then_some(dir)?;
    (0..usize::from(u16_at(dir)?))
        .map(|i| dir + 2 + 12 * i)
        .take_while(|&e| e + 12 <= t.len())
        .find(|&e| u16_at(e) == Some(0x112))
        .and_then(|e| u16_at(e + 8))
        .filter(|v| (1..=8).contains(v))
}

/// The picture the way up the camera was held.
fn turned(p: Picture, how: u16) -> Picture {
    if !(2..=8).contains(&how) {
        return p;
    }
    let (w, h) = (p.w as usize, p.h as usize);
    let swap = how >= 5;
    let (nw, nh) = if swap { (h, w) } else { (w, h) };
    let mut px = Vec::with_capacity(p.px.len());
    for y in 0..nh {
        for x in 0..nw {
            let (sx, sy) = match how {
                2 => (w - 1 - x, y),
                3 => (w - 1 - x, h - 1 - y),
                4 => (x, h - 1 - y),
                5 => (y, x),
                6 => (y, h - 1 - x),
                7 => (w - 1 - y, h - 1 - x),
                _ => (w - 1 - y, x),
            };
            px.push(p.px[sy * w + sx]);
        }
    }
    Picture {
        w: nw as u32,
        h: nh as u32,
        px,
        whole: p.whole,
    }
}
