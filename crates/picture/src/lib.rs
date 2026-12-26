// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Pictures for Sefar OS: PNG, JPEG (baseline and progressive) and BMP,
//! read into memory, written from the public specifications.
//!
//! A picture comes from anywhere, so nothing in it is believed: every
//! length is checked, the number of pixels is held against the caller's
//! limit before memory is taken, and no input makes it panic.
#![no_std]
#![forbid(unsafe_code)]
#![allow(clippy::chunks_exact_to_as_chunks)]

extern crate alloc;

mod bmp;
mod deflate;
mod jpeg;
mod png;
pub mod scale;

use alloc::vec::Vec;

/// A picture in memory: `w * h` pixels 0xAARRGGBB, rows top to bottom, the
/// way up it is meant to be seen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u32>,
    /// False: the file ends too early, and what was missing is grey.
    pub whole: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// None of the formats read here.
    NotAPicture,
    /// A kind of the format that is not read, and which.
    Unsupported(&'static str),
    /// More pixels than the caller allows.
    TooLarge { w: u32, h: u32 },
    /// The file does not follow its format.
    Broken,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpeg,
    Bmp,
}

/// The format of a file, by its first bytes (never by its name).
pub fn format(d: &[u8]) -> Option<Format> {
    if d.starts_with(png::SIGNATURE) {
        Some(Format::Png)
    } else if d.starts_with(&[0xff, 0xd8, 0xff]) {
        Some(Format::Jpeg)
    } else if d.starts_with(b"BM") {
        Some(Format::Bmp)
    } else {
        None
    }
}

/// Read a picture of at most `most` pixels.
pub fn decode(d: &[u8], most: u32) -> Result<Picture, Error> {
    match format(d).ok_or(Error::NotAPicture)? {
        Format::Png => png::decode(d, most),
        Format::Jpeg => jpeg::decode(d, most),
        Format::Bmp => bmp::decode(d, most),
    }
}

pub use png::{encode as encode_png, encode_alpha as encode_png_alpha};

/// The number of pixels, if it is allowed.
fn area(w: u32, h: u32, most: u32) -> Result<usize, Error> {
    if w == 0 || h == 0 {
        return Err(Error::Broken);
    }
    match w.checked_mul(h) {
        Some(n) if n <= most => Ok(n as usize),
        _ => Err(Error::TooLarge { w, h }),
    }
}

fn pixel(r: u8, g: u8, b: u8, a: u8) -> u32 {
    u32::from_be_bytes([a, r, g, b])
}

#[cfg(test)]
mod tests;
