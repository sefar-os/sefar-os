// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Damage in unscaled buffer coordinates. Invalid input falls back to a
//! complete frame rather than leaving stale pixels or overflowing a Rect.
#[derive(Default, Clone, Copy)]
pub(crate) enum Damage {
    #[default]
    Empty,
    Full,
    Bounds(i32, i32, i32, i32),
}

impl Damage {
    pub(crate) fn add(&mut self, x: i32, y: i32, w: i32, h: i32) {
        if x < 0 || y < 0 || w <= 0 || h <= 0 {
            *self = Self::Full;
            return;
        }
        let (r, b) = (x.saturating_add(w), y.saturating_add(h));
        *self = match *self {
            Self::Empty => Self::Bounds(x, y, r, b),
            Self::Bounds(l, t, right, bottom) => {
                Self::Bounds(x.min(l), y.min(t), r.max(right), b.max(bottom))
            }
            Self::Full => Self::Full,
        }
    }

    pub(crate) fn region(self, w: i32, h: i32) -> (i32, i32, i32, i32) {
        match self {
            Self::Bounds(x, y, r, b) if r <= w && b <= h => (x, y, r - x, b - y),
            _ => (0, 0, w, h),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn union_and_reset() {
        let mut d = Damage::default();
        d.add(8, 5, 5, 2);
        d.add(2, 7, 1, 6);
        assert_eq!(core::mem::take(&mut d).region(16, 16), (2, 5, 11, 8));
        assert_eq!(d.region(16, 16), (0, 0, 16, 16));
    }

    #[test]
    fn bad_region_forces_full() {
        for (x, y, w, h) in [
            (-1, 0, 2, 2),
            (10, 0, i32::MAX, 1),
            (1, 4, 0, 7),
            (0, 15, 1, 2),
        ] {
            let mut d = Damage::default();
            d.add(x, y, w, h);
            d.add(1, 2, 3, 4);
            assert_eq!(d.region(16, 16), (0, 0, 16, 16));
        }
    }
}
