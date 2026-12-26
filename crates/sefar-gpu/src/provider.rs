// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Optional GPU v2 service exported by a signed display package. Request
//! words have the same encoding as the corresponding client operations.
//! The two address spaces never exchange pointers or arbitrary GPU packets.
use super::v2::*;
use crate as gpu;

pub const REGISTER: u64 = 11;
/// Memory the card itself may use, for the driver of a card behind a
/// remapping unit. OPEN (before the first picture) with a buffer and 0
/// writes the number of ranges the firmware keeps for the card and their
/// (base, end), and changes nothing; with (0, 1) it turns the unit on. ALLOC
/// takes a size and writes the driver's address and the card's; FREE takes
/// the card's; BANK takes a generation and a bank's number and writes the
/// card's address of it.
pub const DMA_OPEN: u64 = 12;
pub const DMA_ALLOC: u64 = 13;
pub const DMA_FREE: u64 = 14;
pub const DMA_BANK: u64 = 15;
pub const DMA_OPEN_WORDS: usize = 17;
/// Requests every display driver gets (`GFX_NEXT`): a mode, the backlight.
pub const SET_MODE: u64 = 1;
pub const SET_BRIGHTNESS: u64 = 2;
/// From the kernel itself: the owner of the banks is gone, so publish the
/// same picture again and offer the services anew. Its answer is not used.
pub const RENEW: u64 = 0x300;
/// Also from the kernel itself: put the card's own pointer at (a, b). Only
/// the newest position is kept, and nobody waits for it. An answer other
/// than 0 withdraws the pointer, and the desktop draws its own.
pub const MOVE_POINTER: u64 = 0x301;
pub const PRESENT: u64 = 0x200 + gpu::PRESENT_SCENE;
pub const COMPOSE: u64 = 0x200 + gpu::COMPOSE_LAYER;
pub const BLEND: u64 = 0x200 + gpu::TINT_SCENE;
pub const FILL: u64 = 0x200 + gpu::PAGE_FILL;
pub const TILE_PITCH: u64 = 1024;
pub const TILE_BYTES: u64 = TILE_PITCH * 256;
pub const MAX_BYTES: u64 = 64 << 20;
pub const ALL: u64 = SCENE | LAYER | TINT | PAGE;

/// Only these private request kinds can use the compositor service.
pub fn feature(op: u64) -> Option<u64> {
    match op {
        PRESENT => Some(SCENE),
        COMPOSE => Some(LAYER),
        BLEND => Some(TINT),
        FILL => Some(PAGE),
        _ => None,
    }
}

/// Report capabilities independently from the subset implemented in hardware.
/// A pointer (CURSOR) is the card's own or none.
pub fn offer(available: u64, hardware: u64) -> Option<u64> {
    if available & !(ALL | CURSOR) != 0
        || available & SCENE == 0
        || hardware & !available != 0
        || (available & !hardware) & CURSOR != 0
        || (available & PAGE != 0 && available & TINT == 0)
    {
        return None;
    }
    Some(available | (hardware << 32))
}

/// Retire a failed service together with its dependants.
pub fn remaining(available: u64, failed: u64) -> u64 {
    match failed {
        // The pointer needs no engine.
        SCENE => available & CURSOR,
        TINT => available & !(TINT | PAGE),
        PAGE | LAYER | CURSOR => available & !failed,
        _ => 0,
    }
}

/// Sizes of the scene, window layer and driver-only page scratch bank.
/// Limit includes page rounding. Screens have a separate hardware pitch.
pub fn banks(w: u64, h: u64, mask: u64) -> Option<[u64; 3]> {
    offer(mask & !CURSOR, 0)?;
    if !(1..=16384).contains(&w) || !(1..=16384).contains(&h) {
        return None;
    }
    let size = (w * h * 4).next_multiple_of(4096);
    let sizes = [
        size,
        if mask & LAYER != 0 { size } else { 0 },
        if mask & PAGE != 0 { TILE_BYTES } else { 0 },
    ];
    (sizes.iter().sum::<u64>() <= MAX_BYTES).then_some(sizes)
}

/// `color` (its top byte is the opacity) over the opaque pixel `under`.
pub fn blend(under: u32, color: u32) -> u32 {
    let alpha = color >> 24;
    let mix = |shift: u32| {
        ((((color >> shift) & 255) * alpha + ((under >> shift) & 255) * (255 - alpha) + 127) / 255)
            << shift
    };
    0xff00_0000 | mix(16) | mix(8) | mix(0)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Job {
    Present { x: u32, y: u32, w: u32, h: u32 },
    Compose(gpu::CopyRect),
    Blend { rect: [u32; 4], color: u32 },
    Fill { w: u32, h: u32, color: u32 },
}

impl Job {
    pub fn decode(op: u64, a: u64, b: u64, width: u64, height: u64) -> Option<Self> {
        match op {
            PRESENT => {
                let (x, y, w, h) = ((a >> 32) as u32, a as u32, (b >> 32) as u32, b as u32);
                if w == 0
                    || h == 0
                    || u64::from(x) + u64::from(w) > width
                    || u64::from(y) + u64::from(h) > height
                {
                    return None;
                }
                Some(Self::Present { x, y, w, h })
            }
            COMPOSE => gpu::CopyRect::decode_layer(a, b, width, height).map(Self::Compose),
            BLEND => {
                let r = gpu::tint_rect(a, b, width, height)?;
                Some(Self::Blend {
                    rect: [r.x, r.y, r.w, r.h],
                    color: b as u32,
                })
            }
            FILL => {
                let (w, h, pitch) = gpu::page_layout(a, b)?;
                (pitch == TILE_PITCH).then_some(Self::Fill {
                    w,
                    h,
                    color: b as u32,
                })
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independent_hardware_and_failure_masks() {
        assert_eq!(offer(ALL, 0), Some(ALL));
        assert_eq!(offer(ALL, PAGE), Some(ALL | PAGE << 32));
        for (a, b) in [
            (0, 0),
            (LAYER, LAYER),
            (PAGE | SCENE, 0),
            (SCENE, LAYER),
            (ALL | CURSOR, 0),
            (ALL | CURSOR, ALL),
            (CURSOR, CURSOR),
            (1 << 32, 0),
        ] {
            assert!(offer(a, b).is_none());
        }
        for mask in 0..=ALL {
            if offer(mask, 0).is_none() {
                continue;
            }
            for fault in [SCENE, LAYER, TINT, PAGE] {
                let left = remaining(mask, fault);
                assert_eq!(left & fault, 0);
                assert!(left == 0 || offer(left, 0).is_some());
            }
        }
        assert_eq!(
            offer(ALL | CURSOR, CURSOR),
            Some(ALL | CURSOR | CURSOR << 32)
        );
        assert_eq!(remaining(ALL | CURSOR, SCENE), CURSOR);
        assert_eq!(remaining(ALL | CURSOR, CURSOR), ALL);
        assert_eq!(remaining(ALL, TINT), SCENE | LAYER);
        assert_eq!(remaining(ALL, PAGE), SCENE | LAYER | TINT);
    }
    #[test]
    fn checked_bank_sizes_and_damage() {
        assert_eq!(banks(1, 1, SCENE), Some([4096, 0, 0]));
        assert!(banks(3840, 2160, ALL).is_some());
        assert_eq!(banks(1, 1, SCENE | CURSOR), Some([4096, 0, 0]));
        assert!(banks(4096, 2160, ALL).is_none());
        assert!(banks(u64::MAX, 1, ALL).is_none());
        let rect = (1920 << 32) | 1080;
        let valid = |p, e| Job::decode(PRESENT, p, e, 1920, 1080).is_some();
        assert!(valid(0, rect));
        for p in [1, 1 << 32, u64::MAX] {
            assert!(!valid(p, rect));
        }
        assert!(!valid(0, 0));
        assert!(Job::decode(gpu::DRIVER_COPY, 0, rect, 1920, 1080).is_none());
        assert!(Job::decode(COMPOSE, 0, 1 | (2 << 16), 1, 1).is_none());
        assert!(Job::decode(BLEND, 0, 0xff112233, 1, 1).is_none());
        let a = (1 << 16) | 1;
        assert!(Job::decode(FILL, a | 4 << 32, 0xffffffff, 1, 1).is_none());
        assert!(Job::decode(FILL, a | TILE_PITCH << 32, 0xffffffff, 1, 1).is_some());
    }

    #[test]
    fn blend_ends_and_middle() {
        assert_eq!(blend(0x00123456, 0xffabcdef), 0xffabcdef);
        assert_eq!(blend(0xff000000, 0x80ffffff), 0xff808080);
        assert_eq!(blend(0xffffffff, 0x01000000), 0xfffefefe);
    }

    #[test]
    fn renew_is_no_job() {
        assert!(feature(RENEW).is_none());
        assert!(Job::decode(RENEW, 0, 0, 1280, 800).is_none());
        assert!(feature(MOVE_POINTER).is_none());
    }
}
