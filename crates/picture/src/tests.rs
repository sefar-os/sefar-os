// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

use super::*;
use alloc::vec;

const MOST: u32 = 1 << 20;

macro_rules! sample {
    ($name:literal) => {
        include_bytes!(concat!("../samples/", $name))
    };
}

/// Every sample is one photo, saved by macOS (ImageIO).
const SAMPLES: [(&str, &[u8]); 10] = [
    ("rgb.png", sample!("rgb.png")),
    ("interlaced.png", sample!("interlaced.png")),
    ("deep.png", sample!("deep.png")),
    ("grey.png", sample!("grey.png")),
    ("plain.bmp", sample!("plain.bmp")),
    ("fine.jpg", sample!("fine.jpg")),
    ("baseline.jpg", sample!("baseline.jpg")),
    ("progressive.jpg", sample!("progressive.jpg")),
    ("grey.jpg", sample!("grey.jpg")),
    ("turned.jpg", sample!("turned.jpg")),
];

fn read(name: &str) -> Picture {
    let d = SAMPLES.iter().find(|s| s.0 == name).unwrap().1;
    let p = decode(d, MOST).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    assert_eq!(p.px.len(), (p.w * p.h) as usize);
    assert!(p.whole && p.px.iter().all(|v| v >> 24 == 255), "{name}");
    p
}

/// The mean difference of the samples, in hundredths, and the largest.
fn apart(a: &Picture, b: &Picture) -> (u32, u32) {
    assert_eq!((a.w, a.h), (b.w, b.h));
    let (mut sum, mut most) = (0u64, 0);
    for (x, y) in a.px.iter().zip(&b.px) {
        for s in [0, 8, 16] {
            let d = (x >> s & 255).abs_diff(y >> s & 255);
            sum += u64::from(d);
            most = most.max(d);
        }
    }
    ((sum * 100 / (3 * a.px.len() as u64)) as u32, most)
}

#[test]
fn what_is_exact_is_exact() {
    let p = read("rgb.png");
    assert_eq!((p.w, p.h), (157, 84));
    assert_eq!(read("interlaced.png"), p);
    assert_eq!(read("plain.bmp"), p);
    assert!(apart(&read("deep.png"), &p).1 <= 1);
}

#[test]
fn jpeg_is_close_to_the_photo() {
    let p = read("rgb.png");
    // Saved at quality 0.6 the file itself is this far from the photo:
    // macOS reads baseline.jpg to 4.78, this reader to 4.68.
    for (name, mean) in [
        ("fine.jpg", 100),
        ("baseline.jpg", 480),
        ("progressive.jpg", 480),
    ] {
        let (d, most) = apart(&read(name), &p);
        assert!(d <= mean, "{name}: {d} hundredths, at most {most}");
    }
    assert!(apart(&read("grey.jpg"), &read("grey.png")).0 <= 300);
    // The same coefficients, sent in another order.
    assert!(apart(&read("baseline.jpg"), &read("progressive.jpg")).0 <= 5);
}

#[test]
fn a_photo_is_turned_as_the_camera_was() {
    let (t, p) = (read("turned.jpg"), read("baseline.jpg"));
    assert_eq!((t.w, t.h), (p.h, p.w));
    // Orientation 6: the photo's left edge is at the top, seen from the right.
    let last = (p.h - 1) as usize;
    for x in 0..t.w as usize {
        assert_eq!(t.px[x], p.px[(last - x) * p.w as usize]);
    }
}

#[test]
fn the_limit_holds_before_memory_is_taken() {
    let too = |d: &[u8]| decode(d, 157 * 84 - 1) == Err(Error::TooLarge { w: 157, h: 84 });
    assert!(SAMPLES.iter().all(|s| too(s.1)));
    let mut huge = sample!("baseline.jpg").to_vec();
    let sof = huge.windows(2).position(|w| w == [0xff, 0xc0]).unwrap();
    huge[sof + 5..sof + 9].fill(0xff);
    assert!(matches!(decode(&huge, MOST), Err(Error::TooLarge { .. })));
}

#[test]
fn a_cut_jpeg_shows_what_there_is() {
    for name in ["baseline.jpg", "progressive.jpg"] {
        let d = SAMPLES.iter().find(|s| s.0 == name).unwrap().1;
        let p = decode(&d[..d.len() * 3 / 4], MOST).unwrap();
        assert!(!p.whole, "{name}");
        let (cut, all) = (&p.px[..157 * 8], read(name));
        let same = cut.iter().zip(&all.px).filter(|(a, b)| a == b).count();
        assert!(
            name != "baseline.jpg" || same > cut.len() * 9 / 10,
            "{same}"
        );
    }
}

/// Cut anywhere, and with bytes changed: an answer, never a panic.
#[test]
fn junk_never_panics() {
    let mut r = 0x2545_F491u32;
    let mut random = || {
        r ^= r << 13;
        r ^= r >> 17;
        r ^= r << 5;
        r as usize
    };
    for (_, d) in SAMPLES {
        for n in (0..d.len()).step_by(d.len() / 60 + 1) {
            let _ = decode(&d[..n], MOST);
        }
        for _ in 0..150 {
            let mut x = d.to_vec();
            for _ in 0..1 + random() % 6 {
                // Half of the changes in the head, where they matter most.
                let most = if random() % 2 == 0 {
                    x.len()
                } else {
                    700.min(x.len())
                };
                let i = random() % most;
                x[i] = random() as u8;
            }
            let _ = decode(&x, MOST);
        }
    }
    assert_eq!(decode(b"", MOST), Err(Error::NotAPicture));
}

#[test]
fn what_is_written_reads_back() {
    let p = read("rgb.png");
    let d = encode_png(p.w, p.h, &p.px).unwrap();
    assert_eq!(decode(&d, MOST).unwrap(), p);
    assert!(d.len() < 34_000, "{} bytes", d.len());
    // A screen's flat areas and repeated rows take little room.
    let px: vec::Vec<u32> = (0..640 * 400)
        .map(|i| {
            if i % 640 < 200 {
                0xff14_1c27
            } else {
                0xfff5_f7fa
            }
        })
        .collect();
    let d = encode_png(640, 400, &px).unwrap();
    assert!(d.len() < 10_000, "{} bytes", d.len());
    assert_eq!(decode(&d, MOST).unwrap().px, px);
    assert_eq!(encode_png(2, 2, &px[..3]), None);
    assert_eq!(encode_png(0, 0, &[]), None);
}

#[test]
fn a_copied_picture_keeps_its_transparency() {
    let px: Vec<u32> = (0..50 * 30u32)
        .map(|i| (i * 7 % 256) << 24 | ((i * 0x01_0307) & 0xff_ffff))
        .collect();
    let d = crate::encode_png_alpha(50, 30, &px).unwrap();
    assert_eq!(decode(&d, 1 << 20).unwrap().px, px);
    // A solid one is written without it, as a picture of the screen.
    let solid: Vec<u32> = px.iter().map(|p| p | 0xff00_0000).collect();
    let d = crate::encode_png_alpha(50, 30, &solid).unwrap();
    assert_eq!(Some(&d), encode_png(50, 30, &solid).as_ref());
    assert_eq!(decode(&d, 1 << 20).unwrap().px, solid);
}

#[test]
fn zlib_both_ways() {
    let mut d = vec::Vec::new();
    for i in 0..100_000u32 {
        d.push((i.wrapping_mul(i) >> 7) as u8 & if i % 5000 < 2500 { 0xff } else { 3 });
    }
    for n in [0, 1, 3, 4, 5, 257, 258, 259, 70_000, 100_000] {
        let z = deflate::deflate(&d[..n]);
        assert_eq!(deflate::inflate(&z, n).as_deref(), Some(&d[..n]), "{n}");
        assert_eq!(deflate::inflate(&z, n + 1), None);
    }
}
