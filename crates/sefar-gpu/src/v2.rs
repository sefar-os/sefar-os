// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! INFO extends the v1 prefix. Capabilities in the last two words describe
//! the compositor backend, independently of the signed driver's COPY.
pub const VERSION: u64 = 2;
pub const INFO_WORDS: usize = 9;
pub const SCENE: u64 = 1;
pub const LAYER: u64 = 2;
pub const TINT: u64 = 4;
pub const PAGE: u64 = 8;
pub const CURSOR: u64 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub generation: u64,
    pub width: i32,
    pub height: i32,
    pub pitch_bytes: u64,
    pub available: u64,
    pub active: u64,
}
impl Layout {
    pub fn decode(words: [u64; INFO_WORDS]) -> Option<Self> {
        let [
            version,
            generation,
            caps,
            _,
            w,
            h,
            pitch_bytes,
            available,
            active,
        ] = words;
        if version != VERSION
            || generation == 0
            || !super::valid_caps(caps)
            || !(1..=16384).contains(&w)
            || !(1..=16384).contains(&h)
            || pitch_bytes < w * 4
            || pitch_bytes % 4 != 0
            || pitch_bytes.checked_mul(h).is_none()
            || active & !available != 0
            || (available & (LAYER | TINT | PAGE) != 0 && available & SCENE == 0)
            || (available & PAGE != 0 && available & TINT == 0)
        {
            return None;
        }
        Some(Self {
            generation,
            width: w as i32,
            height: h as i32,
            pitch_bytes,
            available,
            active,
        })
    }
    /// XRGB staging banks are tightly packed, unlike the scanout.
    pub fn pixels(self) -> usize {
        self.width as usize * self.height as usize
    }
    pub fn fits(self, w: i32, h: i32) -> bool {
        w > 0 && h > 0 && w <= self.width && h <= self.height
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn padded_scanout_packed_banks() {
        for (w, h) in [(1280, 800), (1920, 1080), (1366, 768), (3840, 2160)] {
            let l = Layout::decode([2, 1, 1, 0, w, h, w * 4 + 40, 3, 1]).unwrap();
            assert_eq!(l.pixels(), (w * h) as usize);
            assert!(l.fits(l.width, l.height));
            assert!(!l.fits(l.width + 1, 1));
            assert!(!l.fits(0, 1));
        }
    }
    #[test]
    fn fallback_and_invalid_reports() {
        let cpu = [2, 4, 1, 0, 1280, 800, 5120, 0, 0];
        assert_eq!(Layout::decode(cpu).unwrap().available, 0);
        for (i, v) in [
            (0, 1),
            (1, 0),
            (2, 2),
            (4, 0),
            (5, 16385),
            (6, 5116),
            (6, u64::MAX - 3),
            (7, LAYER),
            (7, PAGE | SCENE),
            (8, 1),
        ] {
            let mut bad = cpu;
            bad[i] = v;
            assert!(Layout::decode(bad).is_none());
        }
    }
}
