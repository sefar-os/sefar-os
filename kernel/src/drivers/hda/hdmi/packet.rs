// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

// HDMI Audio InfoFrame. Stereo, coding, frequency and width follow the stream.
pub(super) fn frame() -> [u8; 14] {
    let mut bytes = [0x84, 1, 10, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    bytes[3] = 0u8.wrapping_sub(bytes.iter().copied().fold(0u8, u8::wrapping_add));
    bytes
}

// Baseline ELD, HDMI only. Require an explicit LPCM short audio descriptor.
pub(super) fn supports(eld: &[u8]) -> bool {
    if eld.len() < 20 || eld[0] >> 3 != 2 || eld[5] & 0x0c != 0 {
        return false;
    }
    let name = (eld[4] & 31) as usize;
    let start = 20 + name;
    let end = start + 3 * (eld[5] >> 4) as usize;
    name <= 16
        && end <= 4 + eld[2] as usize * 4
        && eld.get(start..end).is_some_and(|sads| {
            sads.as_chunks::<3>()
                .0
                .iter()
                .any(|s| s[0] >> 3 == 1 && s[0] & 7 >= 1 && s[1] & 4 != 0 && s[2] & 1 != 0)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stereo_checksum() {
        assert_eq!(&frame()[..5], &[0x84, 1, 10, 0x70, 1]);
    }
    #[test]
    fn descriptors() {
        let mut e = [0u8; 32];
        e[0] = 16;
        e[2] = 7;
        e[4] = 3;
        e[5] = 0x20;
        e[23..29].copy_from_slice(&[17, 4, 1, 9, 4, 1]);
        assert!(supports(&e));
        for i in 0..29 {
            assert!(!supports(&e[..i]));
        }
        for (i, v) in [
            (0, 0),
            (2, 4),
            (4, 31),
            (5, 0x24),
            (26, 8),
            (27, 2),
            (28, 2),
        ] {
            let mut bad = e;
            bad[i] = v;
            assert!(!supports(&bad));
        }
    }
}
