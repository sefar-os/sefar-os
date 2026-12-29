// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! How cells look: each look and each number format is kept once.

use crate::format::Format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

/// Where a cell's text stands. Left and right are those of the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Side {
    /// Text where its line starts, numbers at the end.
    #[default]
    Usual,
    Left,
    Middle,
    Right,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Height {
    /// At the bottom.
    #[default]
    Usual,
    Top,
    Middle,
}

/// A line at a cell's edge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Line {
    #[default]
    None,
    Thin,
    Medium,
    Thick,
    Dashed,
    Double,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Edge {
    pub line: Line,
    /// None: the colour of text.
    pub color: Option<u32>,
}

/// The four sizes text is drawn in, in tenths of a point as files have it.
pub const SIZES: [u16; 4] = [90, 110, 140, 180];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Look {
    /// Its number in the book's formats; 0: none.
    pub format: u16,
    /// The letters a file asks for, by number; 0: the usual.
    pub font: u16,
    /// In tenths of a point; 0: the usual 11 points.
    pub size: u16,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// None: the colour of text, which follows the theme.
    pub color: Option<u32>,
    pub fill: Option<u32>,
    pub side: Side,
    pub height: Height,
    pub wrap: bool,
    pub indent: u8,
    /// Left, right, top, bottom.
    pub edges: [Edge; 4],
    /// The look of the file it comes from, counted from 1: what this program
    /// does not know of it is there. 0: none.
    pub kin: u16,
}

impl Default for Look {
    fn default() -> Look {
        Look {
            format: 0,
            font: 0,
            size: 0,
            bold: false,
            italic: false,
            underline: false,
            strike: false,
            color: None,
            fill: None,
            side: Side::Usual,
            height: Height::Usual,
            wrap: false,
            indent: 0,
            edges: [Edge::default(); 4],
            kin: 0,
        }
    }
}

impl Look {
    /// Which of the four sizes is nearest: 0 the smallest.
    pub fn step(&self) -> usize {
        match self.size {
            0 | 100..=125 => 1,
            1..=99 => 0,
            126..=159 => 2,
            _ => 3,
        }
    }
}

/// The looks and number formats of a book. Number 0 is the plain one.
pub struct Looks {
    looks: Vec<Look>,
    formats: Vec<(String, Format)>,
    fonts: Vec<String>,
}

/// The letters a file has when it says nothing else.
pub const FONT: &str = "Calibri";

impl Default for Looks {
    fn default() -> Looks {
        Looks {
            looks: vec![Look::default()],
            formats: vec![("General".into(), Format::new("General"))],
            fonts: vec![FONT.into()],
        }
    }
}

impl Looks {
    pub fn get(&self, id: u16) -> &Look {
        self.looks.get(usize::from(id)).unwrap_or(&self.looks[0])
    }

    /// The number of a look; the plain one if there are too many.
    pub fn add(&mut self, l: &Look) -> u16 {
        if let Some(i) = self.looks.iter().position(|o| o == l) {
            return i as u16;
        }
        if self.looks.len() >= 60_000 {
            return 0;
        }
        self.looks.push(l.clone());
        self.looks.len() as u16 - 1
    }

    /// The number of a look no other is the same as.
    pub fn add_new(&mut self, l: Look) -> u16 {
        if self.looks.len() >= u16::MAX as usize {
            return 0;
        }
        self.looks.push(l);
        self.looks.len() as u16 - 1
    }

    pub fn all(&self) -> &[Look] {
        &self.looks
    }

    pub fn format(&self, id: u16) -> &Format {
        let all = &self.formats;
        &all.get(usize::from(id)).unwrap_or(&all[0]).1
    }

    pub fn code(&self, id: u16) -> &str {
        let all = &self.formats;
        &all.get(usize::from(id)).unwrap_or(&all[0]).0
    }

    pub fn add_format(&mut self, code: &str) -> u16 {
        if let Some(i) = self.formats.iter().position(|f| f.0 == code) {
            return i as u16;
        }
        if code.len() > 255 || self.formats.len() >= 60_000 {
            return 0;
        }
        self.formats.push((code.into(), Format::new(code)));
        self.formats.len() as u16 - 1
    }

    pub fn font(&self, id: u16) -> &str {
        self.fonts.get(usize::from(id)).map_or(FONT, |f| f)
    }

    pub fn add_font(&mut self, name: &str) -> u16 {
        if let Some(i) = self.fonts.iter().position(|f| f == name) {
            return i as u16;
        }
        if name.is_empty() || name.len() > 128 || self.fonts.len() >= 4096 {
            return 0;
        }
        self.fonts.push(name.into());
        self.fonts.len() as u16 - 1
    }

    pub fn formats(&self) -> impl Iterator<Item = &str> {
        self.formats.iter().map(|f| f.0.as_str())
    }
}
