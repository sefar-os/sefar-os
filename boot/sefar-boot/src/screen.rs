// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The screen: choosing its mode, the Sefar icon and lines of text.

use crate::uefi::{self, Edid, Graphics, GraphicsInfo};
use alloc::vec;
use boot_info::Framebuffer;
use sefar_boot::disk::edid_size;
use sefar_icon::{Pose, Surface};

/// The kernel's console font and splash colours, so that the kernel's
/// splash follows without a visible change.
static FONT: &[u8; 256 * 16] = include_bytes!("../../../kernel/src/drivers/font8x16.bin");
/// "Sefar Boot" as the kernel writes "Sefar OS" (build.rs).
static NAME: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/wordmark.bin"));
pub const BACK: u32 = 0x10_14_1C;
pub const TEXT: u32 = 0xD0_D0_D0;
pub const DIM: u32 = 0x80_88_94;
pub const COPPER: u32 = 0xD9_82_4F;

pub struct Screen {
    base: u64,
    pub width: i32,
    pub height: i32,
    /// Pixels from one line to the next.
    stride: usize,
    /// (bits, shift) of red, green, blue.
    channels: [(u8, u8); 3],
    /// Text size: twice as large on very large screens.
    scale: i32,
}

/// The first screen with a framebuffer, in the mode its monitor prefers if
/// the firmware offers it, otherwise in the mode it is in.
pub fn open() -> Option<Screen> {
    for h in uefi::handles(&uefi::GRAPHICS) {
        let Some(g) = uefi::protocol::<Graphics>(h, &uefi::GRAPHICS) else {
            continue;
        };
        // SAFETY: the firmware's protocol; `mode` stays valid and follows
        // the mode set.
        unsafe {
            let mode = (*g).mode;
            if mode.is_null() {
                continue;
            }
            let preferred = [uefi::EDID_ACTIVE, uefi::EDID_DISCOVERED]
                .iter()
                .find_map(|guid| preferred(h, guid));
            let now = (*mode).info.as_ref().copied();
            if let Some(size) = preferred
                && now.is_none_or(|i| (i.width, i.height) != size || channels(&i).is_none())
                && let Some(n) = (0..(*mode).count).find(|n| fits(g, *n, size))
            {
                ((*g).set)(g, n);
            }
            let Some(info) = (*mode).info.as_ref().copied() else {
                continue;
            };
            let Some(channels) = channels(&info) else {
                continue;
            };
            if (*mode).base == 0 || info.width < 320 || info.height < 200 {
                continue;
            }
            return Some(Screen {
                base: (*mode).base,
                width: info.width as i32,
                height: info.height as i32,
                stride: info.pixels_per_line as usize,
                channels,
                scale: if info.height >= 1600 { 2 } else { 1 },
            });
        }
    }
    None
}

unsafe fn preferred(h: uefi::Handle, guid: &uefi::Guid) -> Option<(u32, u32)> {
    let e = uefi::protocol::<Edid>(h, guid)?;
    // SAFETY: the firmware's EDID protocol: `size` bytes at `data`.
    unsafe {
        let e = &*e;
        if e.data.is_null() || e.size < 128 {
            return None;
        }
        edid_size(core::slice::from_raw_parts(e.data, 128))
    }
}

unsafe fn fits(g: *mut Graphics, n: u32, size: (u32, u32)) -> bool {
    let (mut bytes, mut info) = (0, core::ptr::null::<GraphicsInfo>());
    // SAFETY: `n` is below the mode count; the firmware fills in `info`.
    unsafe {
        ((*g).query)(g, n, &mut bytes, &mut info) == 0
            && info
                .as_ref()
                .is_some_and(|i| (i.width, i.height) == size && channels(i).is_some())
    }
}

fn channels(i: &GraphicsInfo) -> Option<[(u8, u8); 3]> {
    let mask = |m: u32| (m.count_ones() as u8, m.trailing_zeros() as u8);
    match i.format {
        0 => Some([(8, 0), (8, 8), (8, 16)]),
        1 => Some([(8, 16), (8, 8), (8, 0)]),
        // Only 32-bit pixels with a byte per colour.
        2 if i.masks.iter().fold(0, |a, m| a | m) > 0xFF_FFFF
            && i.masks[..3].iter().all(|m| m.count_ones() == 8) =>
        {
            Some([mask(i.masks[0]), mask(i.masks[1]), mask(i.masks[2])])
        }
        _ => None,
    }
}

impl Screen {
    pub fn bytes(&self) -> u64 {
        self.stride as u64 * 4 * self.height as u64
    }

    pub fn phys(&self) -> u64 {
        self.base
    }

    pub fn for_kernel(&self) -> Framebuffer {
        let [r, g, b] = self.channels;
        Framebuffer {
            address: (self.base + boot_info::HHDM) as *mut u8,
            width: self.width as u64,
            height: self.height as u64,
            pitch: self.stride as u64 * 4,
            bpp: 32,
            memory_model: 1,
            red_mask_size: r.0,
            red_mask_shift: r.1,
            green_mask_size: g.0,
            green_mask_shift: g.1,
            blue_mask_size: b.0,
            blue_mask_shift: b.1,
        }
    }

    fn put(&self, x: i32, y: i32, rgb: u32) {
        if x < 0 || y < 0 || x >= self.width || y >= self.height {
            return;
        }
        let [r, g, b] = self.channels;
        let v = (rgb >> 16 & 0xFF) << r.1 | (rgb >> 8 & 0xFF) << g.1 | (rgb & 0xFF) << b.1;
        let at = self.base + (y as u64 * self.stride as u64 + x as u64) * 4;
        // SAFETY: inside the framebuffer of the current mode.
        unsafe { (at as *mut u32).write_volatile(v) };
    }

    pub fn fill(&self, x: i32, y: i32, w: i32, h: i32, rgb: u32) {
        for row in y..y + h {
            for col in x..x + w {
                self.put(col, row, rgb);
            }
        }
    }

    /// Clear the screen and draw the icon, still, where the kernel's splash
    /// draws it, and our name under it. Returns the first line below them.
    pub fn start(&self) -> i32 {
        self.fill(0, 0, self.width, self.height, BACK);
        let (x, y, size, below) = sefar_icon::boot_place(self.width, self.height);
        let mut px = vec![BACK; (size * size) as usize];
        let mut s = Surface {
            px: &mut px,
            stride: size as usize,
            clip: (0, 0, size, size),
        };
        sefar_icon::draw(&mut s, 0, 0, size, &Pose::STILL, true);
        for (i, c) in px.iter().enumerate() {
            self.put(x + i as i32 % size, y + i as i32 / size, *c);
        }
        let (w, h) = (NAME[0] as i32, NAME[1] as i32);
        let (x, y) = ((self.width - w) / 2, (y + size + below - h) / 2);
        for (i, a) in NAME[2..].iter().enumerate() {
            let mix = |shift: u32| {
                (((BACK >> shift & 0xFF) * (255 - *a as u32) + 245 * *a as u32) / 255) << shift
            };
            self.put(
                x + i as i32 % w,
                y + i as i32 / w,
                mix(16) | mix(8) | mix(0),
            );
        }
        below
    }

    pub fn line_height(&self) -> i32 {
        26 * self.scale
    }

    /// One centred line of text, on a band of `back`.
    pub fn line(&self, y: i32, text: &str, colour: u32, back: u32) {
        let s = self.scale;
        let band = (self.width * 9 / 10).min(640 * s);
        self.fill((self.width - band) / 2, y, band, self.line_height(), back);
        let n = text.chars().count() as i32;
        let mut x = (self.width - n * 8 * s) / 2;
        for c in text.chars() {
            let c = if c.is_ascii() {
                c as usize
            } else {
                b'?' as usize
            };
            for row in 0..16 {
                for col in 0..8 {
                    if FONT[c * 16 + row as usize] & (0x80 >> col) != 0 {
                        self.fill(x + col * s, y + (5 + row) * s, s, s, colour);
                    }
                }
            }
            x += 8 * s;
        }
    }
}
