// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Where Ivy Bridge keeps depths and stencils in memory (PRM volume 1 part
//! 2, 4.5.3): in tiles of 4096 bytes. A card's driver and whoever draws on
//! the same picture by the CPU have to agree about it to the byte.

/// Bytes of a line of depths, 32 bits each, and lines, in whole tiles of
/// 128 bytes by 32 lines.
pub fn depths(width: u32, height: u32) -> (u32, u32) {
    (
        (width * 4).next_multiple_of(128),
        height.next_multiple_of(32),
    )
}
/// The same for stencils, a byte each: tiles of 64 by 64. Two of them side
/// by side at least, as the card's lines are never shorter than 128 bytes.
pub fn stencils(width: u32, height: u32) -> (u32, u32) {
    (width.next_multiple_of(128), height.next_multiple_of(64))
}

// ---- Four samples a pixel ----
//
// Colors are four pictures one after the other, each as [`depths`] lies.
// Depths and stencils of all samples are one picture, twice as wide and
// twice as high. The lines told to a card are whole tiles', so that each of
// the four begins with a page.

/// As [`depths`], for depths of four samples.
pub fn four_depths(width: u32, height: u32) -> (u32, u32) {
    let (w, h) = four_told(width, height);
    depths(w * 2, h * 2)
}
/// As [`stencils`], for those of four samples.
pub fn four_stencils(width: u32, height: u32) -> (u32, u32) {
    let (w, h) = four_told(width, height);
    stencils(w * 2, h * 2)
}
/// The size that is told to a card.
pub fn four_told(width: u32, height: u32) -> (u32, u32) {
    (width.next_multiple_of(2), height.next_multiple_of(32))
}
/// Which orders [`sample_at`] knows.
pub const ORDERS: u8 = 4;
/// Where in the large picture a sample's depth is, column and line. The
/// manual leaves open in what order; a card's driver finds out.
pub fn sample_at(x: u32, y: u32, sample: u32, order: u8) -> (u32, u32) {
    let (mut a, mut b) = (sample & 1, sample >> 1);
    if order & 1 != 0 {
        core::mem::swap(&mut a, &mut b);
    }
    match order & 2 {
        // Two by two pixels of a sample beside those of the next.
        0 => {
            let one = |v: u32, n: u32| (v & !1) << 1 | n << 1 | v & 1;
            (one(x, a), one(y, b))
        }
        // All samples of a pixel together.
        _ => (x * 2 + a, y * 2 + b),
    }
}

/// `turned`: bit 6 of an address is changed by bit 9, which the firmware
/// may have chosen for the memory of this machine.
fn turn(at: usize, turned: bool) -> usize {
    at ^ if turned { (at >> 9 & 1) << 6 } else { 0 }
}

/// The word of a depth, for lines of `pitch` bytes.
pub fn depth_at(x: u32, y: u32, pitch: u32, turned: bool) -> usize {
    let (x, y, pitch) = (x as usize * 4, y as usize, pitch as usize);
    let tile = y / 32 * pitch * 32 + x / 128 * 4096;
    let inside = x % 128 / 16 * 512 + y % 32 * 16 + x % 16;
    turn(tile + inside, turned) / 4
}

/// The byte of a stencil, for lines of `pitch` bytes.
pub fn stencil_at(x: u32, y: u32, pitch: u32, turned: bool) -> usize {
    let (x, y, pitch) = (x as usize, y as usize, pitch as usize);
    let tile = y / 64 * pitch * 64 + x / 64 * 4096;
    let (u, v) = (x % 64, y % 64);
    let one = |v: usize, n: usize| v >> n & 1;
    let small = one(v, 2) << 5
        | one(u, 2) << 4
        | one(v, 1) << 3
        | one(u, 1) << 2
        | one(v, 0) << 1
        | one(u, 0);
    turn(tile + u / 8 * 512 + v / 8 * 64 + small, turned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec;

    #[test]
    fn every_sample_has_its_own() {
        for order in 0..ORDERS {
            let (pitch, lines) = four_depths(21, 9);
            assert_eq!((pitch, lines), (256, 64));
            let mut seen = vec![false; (pitch * lines / 4) as usize];
            for (x, y) in (0..9).flat_map(|y| (0..21).map(move |x| (x, y))) {
                for n in 0..4 {
                    let (x, y) = sample_at(x, y, n, order);
                    assert!(x < 44 && y < 20, "{order}: {x}, {y}");
                    let at = &mut seen[depth_at(x, y, pitch, false)];
                    assert!(!core::mem::replace(at, true));
                }
            }
        }
        assert_eq!(four_stencils(21, 9), (128, 64));
    }

    #[test]
    fn every_place_has_its_own() {
        for turned in [false, true] {
            let (pitch, lines) = depths(70, 40);
            assert_eq!((pitch, lines), (384, 64));
            let mut seen = vec![false; (pitch * lines / 4) as usize];
            for (x, y) in (0..lines).flat_map(|y| (0..pitch / 4).map(move |x| (x, y))) {
                assert!(!core::mem::replace(
                    &mut seen[depth_at(x, y, pitch, turned)],
                    true
                ));
            }
            assert!(seen.iter().all(|s| *s));
            let (pitch, lines) = stencils(70, 70);
            assert_eq!((pitch, lines), (128, 128));
            let mut seen = vec![false; (pitch * lines) as usize];
            for (x, y) in (0..lines).flat_map(|y| (0..pitch).map(move |x| (x, y))) {
                assert!(!core::mem::replace(
                    &mut seen[stencil_at(x, y, pitch, turned)],
                    true
                ));
            }
            assert!(seen.iter().all(|s| *s));
        }
    }
}
