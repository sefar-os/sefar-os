// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Write pictures of the icon to look at: `cargo run --example frames --
//! DIR [SIZE]` writes DIR/still.ppm, DIR/figure.ppm (the figure alone, as
//! in the top bar) and the loading animation every 100 ms for 9 s
//! (DIR/frame-0000.ppm ...), on the boot screen's background.
use sefar_icon::{INTRO_MS, LOOP_MS, Pose, Surface, draw, figure_square, loading};
use std::fs;

const BG: u32 = 0x10_14_1C;

fn save(path: &str, px: &[u32], n: usize) {
    let mut out = format!("P6\n{n} {n}\n255\n").into_bytes();
    for &c in px {
        out.extend_from_slice(&[(c >> 16) as u8, (c >> 8) as u8, c as u8]);
    }
    fs::write(path, out).expect("write");
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = args.get(1).expect("usage: frames DIR [SIZE]");
    let size: i32 = args.get(2).map_or(200, |s| s.parse().expect("SIZE"));
    fs::create_dir_all(dir).expect("mkdir");
    let n = (size + size / 10) as usize;
    let m = size / 20;
    let mut px = vec![BG; n * n];
    let mut shot = |name: &str, pose: &Pose, tile: bool, place: (i32, i32, i32)| {
        px.fill(BG);
        let mut s = Surface {
            px: &mut px,
            stride: n,
            clip: (0, 0, n as i32, n as i32),
        };
        draw(&mut s, place.0, place.1, place.2, pose, tile);
        save(&format!("{dir}/{name}.ppm"), &px, n);
    };
    shot("still", &Pose::STILL, true, (m, m, size));
    shot("figure", &Pose::STILL, false, figure_square(m, m, size));
    let mut ms = 0;
    while ms <= INTRO_MS + LOOP_MS + 600 {
        shot(&format!("frame-{ms:04}"), &loading(ms), true, (m, m, size));
        ms += 100;
    }
}
