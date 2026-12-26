// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Sefar GPU v1 wire contract. No pointers, register addresses or vendor packets.
#![no_std]
pub mod apps;
pub mod gen7_blt;
pub mod provider;
pub mod v2;
pub const VERSION: u64 = 1;
pub const INFO: u64 = 0;
pub const REGISTER: u64 = 1;
pub const COPY: u64 = 2;
pub const MAP_SCENE: u64 = 3;
pub const PRESENT_SCENE: u64 = 4;
pub const MAP_LAYER: u64 = 5;
pub const COMPOSE_LAYER: u64 = 6;
pub const START_TINT: u64 = 7;
pub const TINT_SCENE: u64 = 8;
pub const END_TINT: u64 = 9;

/// Fixed source-over XRGB operation. No pointers or user-defined GPU commands.
pub fn tint_rect(bits: u64, argb: u64, width: u64, height: u64) -> Option<gen7_blt::Rect> {
    let [x, y, w, h] = [0, 16, 32, 48].map(|shift| ((bits >> shift) & 65535u64) as u32);
    if argb > u32::MAX as u64
        || argb >> 24 == 0
        || w == 0
        || h == 0
        || u64::from(x + w) > width
        || u64::from(y + h) > height
    {
        return None;
    }
    Some(gen7_blt::Rect { x, y, w, h })
}

#[cfg(test)]
#[test]
fn tint_wire_bounds() {
    let full = (1366u64 << 32) | (768u64 << 48);
    assert!(tint_rect(full, 0x80ffffff, 1366, 768).is_some());
    for bits in [0, full + 1, full + (1 << 16), u64::MAX] {
        assert!(tint_rect(bits, 0x80ffffff, 1366, 768).is_none());
    }
    for c in [0xffffff, 1 << 32] {
        assert!(tint_rect(full, c, 1366, 768).is_none());
    }
}
/// Private MKGI request dispatched to the owner of the registered scanout.
pub const DRIVER_COPY: u64 = 0x100;
pub const COPY_RECT: u64 = 1;
pub const HARDWARE_COPY: u64 = 2;
pub const INFO_WORDS: usize = 7;

pub fn valid_caps(caps: u64) -> bool {
    caps & !(COPY_RECT | HARDWARE_COPY) == 0 && (caps & HARDWARE_COPY == 0 || caps & COPY_RECT != 0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CopyRect {
    pub src: (u16, u16),
    pub dst: (u16, u16),
    pub width: u16,
    pub height: u16,
}

impl CopyRect {
    pub fn encode(self) -> (u64, u64) {
        let pair = |(x, y): (u16, u16)| u64::from(x) | (u64::from(y) << 16);
        (
            pair(self.src) | pair(self.dst) << 32,
            pair((self.width, self.height)),
        )
    }

    pub fn decode(points: u64, extent: u64, width: u64, height: u64) -> Option<Self> {
        let rect = Self::decode_layer(points, extent, width, height)?;
        let Self {
            src,
            dst,
            width: w,
            height: h,
        } = rect;
        if src.0.abs_diff(dst.0) < w && src.1.abs_diff(dst.1) < h {
            return None;
        }
        Some(rect)
    }

    /// Distinct buffers may overlap in screen coordinates.
    pub fn decode_layer(points: u64, extent: u64, width: u64, height: u64) -> Option<Self> {
        let pair = |n: u64| (n as u16, (n >> 16) as u16);
        let (w, h) = pair(extent);
        let src = pair(points);
        let dst = pair(points >> 32);
        if extent >> 32 != 0 || w == 0 || h == 0 {
            return None;
        }
        for (x, y) in [src, dst] {
            if u64::from(x) + u64::from(w) > width || u64::from(y) + u64::from(h) > height {
                return None;
            }
        }
        Some(Self {
            src,
            dst,
            width: w,
            height: h,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wire_roundtrip_and_limits() {
        let r = CopyRect {
            src: (0, 0),
            dst: (32, 0),
            width: 32,
            height: 8,
        };
        let (p, e) = r.encode();
        assert_eq!(CopyRect::decode(p, e, 64, 8), Some(r));
        for (pts, size) in [
            (p, 0),
            (p, e | 1 << 32),
            (p - (1 << 32), e),
            (p | 65535, e),
            (p, e + 1),
        ] {
            assert_eq!(CopyRect::decode(pts, size, 64, 8), None);
        }
        assert_eq!(CopyRect::decode(p, e, 63, 8), None);
        assert_eq!(CopyRect::decode(p, e, 64, 7), None);
    }
    #[test]
    fn capabilities_are_explicit() {
        assert!(valid_caps(0) && valid_caps(COPY_RECT) && valid_caps(COPY_RECT | HARDWARE_COPY));
        assert!(!valid_caps(HARDWARE_COPY) && !valid_caps(4));
    }

    #[test]
    fn independent_banks_allow_coincident_coordinates_only_in_bounds() {
        let r = CopyRect {
            src: (1, 2),
            dst: (1, 2),
            width: 1365,
            height: 766,
        };
        let (a, b) = r.encode();
        assert_eq!(CopyRect::decode_layer(a, b, 1366, 768), Some(r));
        assert_eq!(CopyRect::decode(a, b, 1366, 768), None);
        assert_eq!(CopyRect::decode_layer(a, b + 1, 1366, 768), None);
        assert_eq!(CopyRect::decode_layer(a, b | (1 << 32), 1366, 768), None);
    }
}

/// Native PAGE_FILL is separate from screen ownership. Destination is a
/// checked CPU copy-out pointer in the caller, never a device address.
pub const PAGE_FILL: u64 = 10;
pub fn page_layout(layout: u64, color: u64) -> Option<(u32, u32, u64)> {
    let (w, h, stride) = (
        (layout & 65535) as u32,
        ((layout >> 16) & 65535) as u32,
        layout >> 32,
    );
    if color >> 24 != 255
        || !(1..=256).contains(&w)
        || !(1..=256).contains(&h)
        || stride % 4 != 0
        || !(u64::from(w) * 4..=65536).contains(&stride)
    {
        return None;
    }
    Some((w, h, stride))
}

#[cfg(test)]
#[test]
fn page_fill_rejects_bad_rows_and_nonopaque_words() {
    let full = (1024u64 << 32) | (256 << 16) | 256;
    assert_eq!(page_layout(full, 0xff112233), Some((256, 256, 1024)));
    for bits in [0, full + 1, full + (1 << 16), full - (1 << 32), u64::MAX] {
        assert!(page_layout(bits, 0xff112233).is_none());
    }
    for color in [0xfe112233, 0x1ff112233] {
        assert!(page_layout(full, color).is_none());
    }
}
