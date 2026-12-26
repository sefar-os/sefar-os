// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Formats: how a program's numbers lie in memory, and how this device
//! keeps pictures.
//!
//! A picture's texels are always 32 bits here, whatever their format says:
//! red in the lowest byte, or blue for the formats that begin with it. A
//! program never sees that: it fills and reads pictures through copies.
use crate::vk::*;

/// Colours: how many bytes a texel has in a buffer, and whether blue comes
/// first here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    pub format: i32,
    pub bytes: usize,
    pub blue_first: bool,
}

/// How a picture of a format is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Color(Color),
    /// Numbers for the depth, then bytes for the stencil. Depths are kept
    /// as they are worked out; `depth` is how many bytes one has in a
    /// buffer, or 0.
    Depth {
        depth: usize,
        stencil: bool,
    },
}

pub fn kind(format: i32) -> Option<Kind> {
    let bytes = match format {
        FORMAT_R8_UNORM => 1,
        FORMAT_R8G8_UNORM
        | FORMAT_R4G4B4A4_UNORM_PACK16
        | FORMAT_B4G4R4A4_UNORM_PACK16
        | FORMAT_R5G6B5_UNORM_PACK16
        | FORMAT_B5G6R5_UNORM_PACK16
        | FORMAT_R5G5B5A1_UNORM_PACK16
        | FORMAT_B5G5R5A1_UNORM_PACK16
        | FORMAT_A1R5G5B5_UNORM_PACK16 => 2,
        FORMAT_R8G8B8A8_UNORM | FORMAT_B8G8R8A8_UNORM | FORMAT_A8B8G8R8_UNORM_PACK32 => 4,
        _ => {
            let (depth, stencil) = match format {
                FORMAT_D16_UNORM => (2, false),
                FORMAT_D32_SFLOAT => (4, false),
                FORMAT_S8_UINT => (0, true),
                FORMAT_D32_SFLOAT_S8_UINT => (4, true),
                _ => return None,
            };
            return Some(Kind::Depth { depth, stencil });
        }
    };
    let blue_first = format == FORMAT_B8G8R8A8_UNORM;
    Some(Kind::Color(Color {
        format,
        bytes,
        blue_first,
    }))
}

/// What a program may do with pictures of a format.
pub fn features(format: i32) -> u32 {
    let copies = FORMAT_FEATURE_TRANSFER_SRC_BIT | FORMAT_FEATURE_TRANSFER_DST_BIT;
    match kind(format) {
        Some(Kind::Color(_)) => {
            copies
                | FORMAT_FEATURE_SAMPLED_IMAGE_BIT
                | FORMAT_FEATURE_SAMPLED_IMAGE_FILTER_LINEAR_BIT
                | FORMAT_FEATURE_COLOR_ATTACHMENT_BIT
                | FORMAT_FEATURE_COLOR_ATTACHMENT_BLEND_BIT
                | FORMAT_FEATURE_BLIT_SRC_BIT
                | FORMAT_FEATURE_BLIT_DST_BIT
        }
        // Vulkan has a program look at depths too, and ANGLE offers no
        // stencil without it.
        Some(Kind::Depth { .. }) => {
            copies | FORMAT_FEATURE_DEPTH_STENCIL_ATTACHMENT_BIT | FORMAT_FEATURE_SAMPLED_IMAGE_BIT
        }
        None => 0,
    }
}

/// Where a packed format has red, green, blue and opacity: the lowest bit,
/// and how many.
fn packed(format: i32) -> Option<[(u32, u32); 4]> {
    Some(match format {
        FORMAT_R4G4B4A4_UNORM_PACK16 => [(12, 4), (8, 4), (4, 4), (0, 4)],
        FORMAT_B4G4R4A4_UNORM_PACK16 => [(4, 4), (8, 4), (12, 4), (0, 4)],
        FORMAT_R5G6B5_UNORM_PACK16 => [(11, 5), (5, 6), (0, 5), (0, 0)],
        FORMAT_B5G6R5_UNORM_PACK16 => [(0, 5), (5, 6), (11, 5), (0, 0)],
        FORMAT_R5G5B5A1_UNORM_PACK16 => [(11, 5), (6, 5), (1, 5), (0, 1)],
        FORMAT_B5G5R5A1_UNORM_PACK16 => [(1, 5), (6, 5), (11, 5), (0, 1)],
        FORMAT_A1R5G5B5_UNORM_PACK16 => [(10, 5), (5, 5), (0, 5), (15, 1)],
        _ => return None,
    })
}

impl Color {
    /// Are the bytes in a buffer those that are kept? Then whole lines are
    /// copied as they are.
    pub fn plain(&self) -> bool {
        self.bytes == 4 && cfg!(target_endian = "little")
    }

    /// A texel as it is kept, from its bytes in a buffer.
    pub fn load(&self, b: &[u8]) -> u32 {
        match (self.bytes, b) {
            (1, [r, ..]) => 0xff00_0000 | u32::from(*r),
            (4, [r, g, b, a, ..]) => u32::from_le_bytes([*r, *g, *b, *a]),
            (2, [r, g, ..]) => {
                let Some(places) = packed(self.format) else {
                    return 0xff00_0000 | u32::from(*g) << 8 | u32::from(*r);
                };
                let v = u32::from(u16::from_le_bytes([*r, *g]));
                let part = |(low, bits): (u32, u32)| {
                    let most = (1 << bits) - 1;
                    match most {
                        0 => 255,
                        _ => ((v >> low & most) * 255 + most / 2) / most,
                    }
                };
                let [r, g, b, a] = places.map(part);
                a << 24 | b << 16 | g << 8 | r
            }
            _ => 0,
        }
    }

    /// The other way round.
    pub fn store(&self, v: u32, to: &mut [u8]) {
        let all = v.to_le_bytes();
        let short;
        let from = match packed(self.format) {
            Some(places) => {
                let mut sum = 0u32;
                for (n, (low, bits)) in places.into_iter().enumerate() {
                    let most = (1 << bits) - 1;
                    sum |= ((u32::from(all[n]) * most + 127) / 255) << low;
                }
                short = (sum as u16).to_le_bytes();
                &short[..]
            }
            None => &all[..self.bytes],
        };
        if let Some(to) = to.get_mut(..self.bytes) {
            to.copy_from_slice(from);
        }
    }

    /// Red, green, blue and opacity, 0 to 1, as they are kept.
    pub fn pack(&self, c: [f32; 4]) -> u32 {
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
        let [r, g, b, a] = c.map(byte);
        self.shown(a << 24 | b << 16 | g << 8 | r)
    }

    /// Which of red, green, blue and opacity the format has.
    pub fn has(&self) -> [bool; 4] {
        match self.format {
            FORMAT_R8_UNORM => [true, false, false, false],
            FORMAT_R8G8_UNORM => [true, true, false, false],
            FORMAT_R5G6B5_UNORM_PACK16 | FORMAT_B5G6R5_UNORM_PACK16 => [true, true, true, false],
            _ => [true; 4],
        }
    }

    /// A texel of the plain order (red lowest) in this one's, or back; and
    /// without what the format has no place for.
    pub fn shown(&self, v: u32) -> u32 {
        if self.blue_first {
            return v & 0xff00_ff00 | v >> 16 & 255 | (v & 255) << 16;
        }
        match self.format {
            FORMAT_R8_UNORM => 0xff00_0000 | v & 255,
            FORMAT_R8G8_UNORM => 0xff00_0000 | v & 0xffff,
            FORMAT_R5G6B5_UNORM_PACK16 | FORMAT_B5G6R5_UNORM_PACK16 => 0xff00_0000 | v,
            _ => v,
        }
    }
}

/// How the numbers of a vertex lie in memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Numbers {
    /// Of 0 to 1, or -1 to 1.
    Norm {
        signed: bool,
    },
    /// Whole numbers, given as such.
    Scaled {
        signed: bool,
    },
    Whole {
        signed: bool,
    },
    Float,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vertex {
    pub count: usize,
    /// Bytes of one number.
    pub each: usize,
    pub numbers: Numbers,
    pub blue_first: bool,
}

impl Vertex {
    pub fn new(format: i32) -> Option<Self> {
        use Numbers::*;
        let of = |n: i32| {
            Some(match n {
                0 => Norm { signed: false },
                1 => Norm { signed: true },
                2 => Scaled { signed: false },
                3 => Scaled { signed: true },
                4 => Whole { signed: false },
                5 => Whole { signed: true },
                6 => Float,
                _ => return None,
            })
        };
        // Vulkan counts its formats in this order: 7 kinds of number for
        // each group, and the 32-bit ones without the first four.
        let (count, each, n, blue_first) = match format {
            9..=14 => (1, 1, format - 9, false),
            16..=21 => (2, 1, format - 16, false),
            23..=28 => (3, 1, format - 23, false),
            30..=35 => (3, 1, format - 30, true),
            37..=42 => (4, 1, format - 37, false),
            44..=49 => (4, 1, format - 44, true),
            51..=56 => (4, 1, format - 51, false),
            70..=76 => (1, 2, format - 70, false),
            77..=83 => (2, 2, format - 77, false),
            84..=90 => (3, 2, format - 84, false),
            91..=97 => (4, 2, format - 91, false),
            98..=109 => ((format - 98) / 3 + 1, 4, (format - 98) % 3 + 4, false),
            _ => return None,
        };
        Some(Self {
            count: count as usize,
            each,
            numbers: of(n)?,
            blue_first,
        })
    }

    pub fn bytes(&self) -> usize {
        self.count * self.each
    }

    /// The four numbers of an attribute as a program sees them; those that
    /// are missing are 0, 0, 0, 1.
    pub fn read(&self, b: &[u8]) -> Option<[u32; 4]> {
        let b = b.get(..self.bytes())?;
        let whole = matches!(self.numbers, Numbers::Whole { .. });
        let one = if whole { 1 } else { 1f32.to_bits() };
        let mut all = [0, 0, 0, one];
        for (n, b) in b.chunks_exact(self.each).enumerate() {
            let (v, s) = match *b {
                [a] => (u32::from(a), i32::from(a as i8)),
                [a, b] => {
                    let v = u16::from_le_bytes([a, b]);
                    (u32::from(v), i32::from(v as i16))
                }
                [a, b, c, d] => {
                    let v = u32::from_le_bytes([a, b, c, d]);
                    (v, v as i32)
                }
                _ => return None,
            };
            let most = ((1u64 << (self.each * 8)) - 1) as f32;
            all[n] = match self.numbers {
                Numbers::Norm { signed: false } => (v as f32 / most).to_bits(),
                Numbers::Norm { signed: true } => {
                    let half = ((1u64 << (self.each * 8 - 1)) - 1) as f32;
                    (s as f32 / half).max(-1.0).to_bits()
                }
                Numbers::Scaled { signed: false } => (v as f32).to_bits(),
                Numbers::Scaled { signed: true } => (s as f32).to_bits(),
                Numbers::Whole { signed: false } => v,
                Numbers::Whole { signed: true } => s as u32,
                Numbers::Float if self.each == 2 => half(v as u16).to_bits(),
                Numbers::Float => v,
            };
        }
        if self.blue_first {
            all.swap(0, 2);
        }
        Some(all)
    }
}

/// A number of 16 bits.
fn half(v: u16) -> f32 {
    let sign = if v >> 15 == 1 { -1.0 } else { 1.0 };
    let (e, m) = (i32::from(v >> 10 & 31), f32::from(v & 1023));
    sign * match e {
        0 => m * 2f32.powi(-24),
        31 if m == 0.0 => f32::INFINITY,
        31 => f32::NAN,
        _ => (1.0 + m / 1024.0) * 2f32.powi(e - 15),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texels_come_back_as_they_were() {
        for f in 1..=130 {
            let Some(Kind::Color(c)) = kind(f) else {
                continue;
            };
            for n in 0..=0xffffu32 {
                let bytes = [
                    n as u8,
                    (n >> 8) as u8,
                    n as u8 ^ 0x5a,
                    (n >> 8) as u8 ^ 0xa5,
                ];
                let mut to = [0; 4];
                c.store(c.load(&bytes), &mut to);
                assert_eq!(to[..c.bytes], bytes[..c.bytes], "format {f}");
                if c.plain() {
                    assert_eq!(c.load(&bytes).to_ne_bytes(), bytes, "format {f}");
                }
            }
        }
    }

    #[test]
    fn colours_are_where_the_format_says() {
        let get = |f| match kind(f) {
            Some(Kind::Color(c)) => c,
            _ => panic!("{f}"),
        };
        let red = [1.0, 0.0, 0.0, 1.0];
        assert_eq!(get(FORMAT_R8G8B8A8_UNORM).pack(red), 0xff00_00ff);
        assert_eq!(get(FORMAT_B8G8R8A8_UNORM).pack(red), 0xffff_0000);
        let mut two = [0; 2];
        let c = get(FORMAT_R5G6B5_UNORM_PACK16);
        c.store(c.pack(red), &mut two);
        assert_eq!(u16::from_le_bytes(two), 0xf800);
        let c = get(FORMAT_A1R5G5B5_UNORM_PACK16);
        c.store(c.pack([0.0, 0.0, 1.0, 1.0]), &mut two);
        assert_eq!(u16::from_le_bytes(two), 0x801f);
    }

    #[test]
    fn vertices_of_every_shape() {
        let f = |v: f32| v.to_bits();
        let read = |format, b: &[u8]| Vertex::new(format).and_then(|v| v.read(b));
        assert_eq!(
            read(FORMAT_R8G8B8_UNORM, &[255, 0, 51]),
            Some([f(1.0), 0, f(0.2), f(1.0)])
        );
        assert_eq!(read(FORMAT_R8_SINT, &[254]), Some([-2i32 as u32, 0, 0, 1]));
        // R16G16_SNORM and R16_SFLOAT.
        assert_eq!(
            read(78, &[0, 128, 255, 127]),
            Some([f(-1.0), f(1.0), 0, f(1.0)])
        );
        assert_eq!(
            read(FORMAT_R16_SFLOAT, &[0, 0xc0]),
            Some([f(-2.0), 0, 0, f(1.0)])
        );
        let bytes: Vec<u8> = [1f32, 2.0, 3.0, 4.0]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        for (format, n) in [(100, 1), (103, 2), (106, 3), (109, 4)] {
            let mut want = [f(1.0), f(2.0), f(3.0), f(4.0)];
            (n..3).for_each(|i| want[i] = 0);
            want[3] = if n == 4 { f(4.0) } else { f(1.0) };
            assert_eq!(read(format, &bytes), Some(want));
        }
        assert_eq!(read(FORMAT_R32_SFLOAT, &[0; 3]), None);
    }
}
