// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The small pictures of one file, for the desktop (desktop/src/thumbs.rs).

use alloc::vec::Vec;
use sefar_picture::decode;
use sefar_picture::scale::{FULL, Pixels, Shown, draw, sized};
use sefar_sdk::libsefar as os;

const FILE: u64 = 3;
const OUT: u64 = 1;
/// As thumbs.rs: in the grid, and in the panel beside it.
const SIZES: [(i32, i32); 2] = [(118, 74), (186, 112)];
const MOST_BYTES: usize = 32 << 20;
const MOST_PIXELS: u32 = 24 << 20;
/// Under what is see-through, and around a picture smaller than its place.
const PAPER: u32 = 0xE9EDF4;

pub fn run() -> i32 {
    let mut data = Vec::new();
    let mut buf = alloc::vec![0u8; 64 << 10];
    while let Ok(n @ 1..) = os::read(FILE, &mut buf) {
        data.extend_from_slice(&buf[..n]);
        if data.len() > MOST_BYTES {
            return 1;
        }
    }
    let Ok(p) = decode(&data, MOST_PIXELS) else {
        return 1;
    };
    drop(data);
    let mut out = Vec::new();
    out.extend_from_slice(&p.w.to_le_bytes());
    out.extend_from_slice(&p.h.to_le_bytes());
    let p = Pixels {
        w: p.w as i32,
        h: p.h as i32,
        px: p.px,
    };
    for (w, h) in SIZES {
        // Cut to fill its place, but never larger than it is.
        let fill = |n: i32, room: i32| room * FULL / n.max(1) + 1;
        let zoom = fill(p.w, w).max(fill(p.h, h)).min(FULL);
        let s = Shown {
            zoom,
            x: (sized(p.w, zoom) - w) / 2,
            y: (sized(p.h, zoom) - h) / 2,
            w,
            h,
        };
        for c in draw(&p, s, PAPER) {
            out.extend_from_slice(&c.to_le_bytes());
        }
    }
    let mut rest = &out[..];
    while !rest.is_empty() {
        match os::write(OUT, rest) {
            Ok(n @ 1..) => rest = &rest[n..],
            _ => return 1,
        }
    }
    0
}
