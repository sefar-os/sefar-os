// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

// For the build scripts of the kernel and of Sefar Boot (`include!`): a name
// in the desktop's Readex Pro title, as a small alpha mask (width, height,
// then a byte per pixel). Only the mask is linked in, not the font.

fn wordmark(root: &str, text: &str) {
    let font = &format!("{root}/userspace/gui/fonts/ui.font");
    println!("cargo:rerun-if-changed={root}/crates/sefar-icon/wordmark.rs");
    println!("cargo:rerun-if-changed={font}");
    let data = std::fs::read(font).unwrap();
    let word = |p: usize| u32::from_le_bytes(data[p..p + 4].try_into().unwrap()) as usize;
    let mut p = 5;
    for _ in 0..2 {
        p += 8 + 14 * word(p + 4);
    }
    let height = data[p + 3] as usize;
    let mut pen = 0;
    let mut mask = vec![0u8; 192 * height];
    for ch in text.as_bytes() {
        let e = (0..word(p + 4))
            .map(|i| p + 8 + 14 * i)
            .find(|&e| word(e) == *ch as usize)
            .unwrap();
        let left = pen / 4 + data[e + 5] as i8 as i32;
        let top = data[p + 1] as i32 - data[e + 6] as i8 as i32;
        let w = data[e + 7] as usize;
        for row in 0..data[e + 8] as usize {
            let src = word(e + 10) + w * row;
            let dst = (top + row as i32) as usize * 192 + left as usize;
            mask[dst..dst + w].copy_from_slice(&data[src..src + w]);
        }
        pen += data[e + 4] as i32;
    }
    let width = ((pen + 3) / 4) as usize;
    let mut packed = vec![width as u8, height as u8];
    for line in mask.as_chunks::<192>().0 {
        packed.extend_from_slice(&line[..width]);
    }
    std::fs::write(
        std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("wordmark.bin"),
        packed,
    )
    .unwrap();
}
