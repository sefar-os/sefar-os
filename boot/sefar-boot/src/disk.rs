// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! What identifies a whole disk, and its screen's preferred size.

use crate::bytes;

/// Reads bytes of a disk at any offset.
pub trait Disk {
    fn read(&mut self, offset: u64, buf: &mut [u8]) -> Result<(), &'static str>;
}

/// The MBR signature and GPT disk GUID in a disk's first 1024 bytes
/// (sectors of 512 bytes); zero when there is none.
pub fn identity(start: &[u8]) -> (u32, [u8; 16]) {
    let mbr = match bytes::<2>(start, 510) {
        Some([0x55, 0xAA]) => bytes(start, 440).map_or(0, u32::from_le_bytes),
        _ => 0,
    };
    let gpt = match bytes::<8>(start, 512) {
        Some(m) if &m == b"EFI PART" => bytes(start, 512 + 56).unwrap_or_default(),
        _ => [0; 16],
    };
    (mbr, gpt)
}

/// The resolution an EDID prefers: its first detailed timing.
pub fn edid_size(e: &[u8]) -> Option<(u32, u32)> {
    if bytes::<8>(e, 0)? != [0, 255, 255, 255, 255, 255, 255, 0] {
        return None;
    }
    let t: [u8; 18] = bytes(e, 54)?;
    let size = |low: u8, high: u8| low as u32 | (high as u32 & 0xF0) << 4;
    let (w, h) = (size(t[2], t[4]), size(t[5], t[7]));
    ((t[0], t[1]) != (0, 0) && w > 0 && h > 0).then_some((w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disk_identity() {
        let mut d = [0u8; 1024];
        assert_eq!(identity(&d), (0, [0; 16]));
        d[440..444].copy_from_slice(&7u32.to_le_bytes());
        assert_eq!(identity(&d).0, 0, "no boot signature, no MBR");
        d[510..512].copy_from_slice(&[0x55, 0xAA]);
        d[512..520].copy_from_slice(b"EFI PART");
        d[568..584].copy_from_slice(&[9; 16]);
        assert_eq!(identity(&d), (7, [9; 16]));
        assert_eq!(identity(&d[..100]), (0, [0; 16]));
    }

    #[test]
    fn edid() {
        let mut e = [0u8; 128];
        e[1..7].fill(255);
        assert_eq!(edid_size(&e), None);
        // 1366x768
        e[54..62].copy_from_slice(&[0x12, 0x1B, 0x56, 0x5A, 0x50, 0x00, 0x19, 0x30]);
        assert_eq!(edid_size(&e), Some((1366, 768)));
        assert_eq!(edid_size(&e[..60]), None);
    }
}
