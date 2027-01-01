// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! HID report descriptors and the I2C-HID protocol, for Sefar OS (ADR 0029).
//! Written from scratch from the HID 1.11 and HID-over-I2C 1.0
//! specifications, with OpenBSD's hid(4) and ihidev(4) read for the facts.
//!
//! The descriptor parser turns the items into fields with their bit
//! positions; [`Mouse`] picks out a mouse's buttons, X, Y and wheel. Like
//! the AML interpreter, it never panics on bad input and is tested on the
//! host (`cargo test`).
#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod i2c;
#[cfg(test)]
mod tests;

use alloc::vec::Vec;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The descriptor ended inside an item, or nests too deeply.
    BadDescriptor,
    /// Too many fields, usages or pushes.
    TooBig,
    /// The bus or device did not answer as expected.
    Io,
    /// A device descriptor with values this code does not accept.
    BadDevice,
    Timeout,
}

pub type Result<T> = core::result::Result<T, Error>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Input,
    Output,
    Feature,
}

/// A usage: page in the high 16 bits, id in the low 16.
pub const fn usage(page: u16, id: u16) -> u32 {
    (page as u32) << 16 | id as u32
}

pub const GD_MOUSE: u32 = usage(0x01, 0x02);
pub const GD_POINTER: u32 = usage(0x01, 0x01);
pub const GD_X: u32 = usage(0x01, 0x30);
pub const GD_Y: u32 = usage(0x01, 0x31);
pub const GD_WHEEL: u32 = usage(0x01, 0x38);
pub const BUTTON_PAGE: u16 = 0x09;
pub const DIG_TOUCHPAD: u32 = usage(0x0D, 0x05);
pub const DIG_INPUT_MODE: u32 = usage(0x0D, 0x52);

/// Item flags of Input/Output/Feature.
pub const CONSTANT: u32 = 0x01;
pub const VARIABLE: u32 = 0x02;
pub const RELATIVE: u32 = 0x04;

/// One value in a report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub kind: Kind,
    /// 0: the device has no report ids.
    pub report_id: u8,
    /// Bit position in the report, after the report id byte.
    pub bit: u32,
    pub size: u32,
    /// Variable item: its usage. Array item: the first usage of its range.
    pub usage: u32,
    /// Array item: how many slots, and the last usage of the range.
    pub array: Option<(u32, u32)>,
    pub flags: u32,
    pub logical_min: i32,
    pub logical_max: i32,
    /// The usage of the enclosing application collection (0: none).
    pub application: u32,
}

#[derive(Debug, Clone, Default)]
pub struct Descriptor {
    pub fields: Vec<Field>,
    /// Does the device put a report id byte before each report?
    pub uses_ids: bool,
}

#[derive(Clone, Copy, Default)]
struct Globals {
    page: u16,
    logical_min: i32,
    logical_max: i32,
    size: u32,
    count: u32,
    report_id: u8,
}

const MAX_FIELDS: usize = 4096;
const MAX_USAGES: usize = 256;
const MAX_DEPTH: usize = 16;

/// Parse a report descriptor.
pub fn parse(d: &[u8]) -> Result<Descriptor> {
    let mut out = Descriptor::default();
    let mut g = Globals::default();
    let mut stack: Vec<Globals> = Vec::new();
    let mut usages: Vec<u32> = Vec::new();
    let mut usage_min: Option<u32> = None;
    let mut usage_max: Option<u32> = None;
    let mut collections: Vec<(u8, u32)> = Vec::new();
    let mut positions: alloc::collections::BTreeMap<(Kind, u8), u32> = Default::default();
    let mut i = 0;
    while i < d.len() {
        let prefix = d[i];
        if prefix == 0xFE {
            // Long item: size, tag, data. Not used by any known device.
            let n = *d.get(i + 1).ok_or(Error::BadDescriptor)? as usize;
            i += 3 + n;
            continue;
        }
        let size = match prefix & 3 {
            3 => 4,
            n => n as usize,
        };
        let data = d.get(i + 1..i + 1 + size).ok_or(Error::BadDescriptor)?;
        i += 1 + size;
        let unsigned = data.iter().rev().fold(0u32, |a, &b| (a << 8) | b as u32);
        let signed = match size {
            1 => data[0] as i8 as i32,
            2 => i16::from_le_bytes([data[0], data[1]]) as i32,
            4 => unsigned as i32,
            _ => 0,
        };
        let tag = prefix >> 4;
        match (prefix >> 2) & 3 {
            // Main items.
            0 => {
                match tag {
                    0x8 | 0x9 | 0xB => {
                        let kind = match tag {
                            0x8 => Kind::Input,
                            0x9 => Kind::Output,
                            _ => Kind::Feature,
                        };
                        if g.report_id != 0 {
                            out.uses_ids = true;
                        }
                        let pos = positions.entry((kind, g.report_id)).or_insert(0);
                        let application = collections
                            .iter()
                            .rev()
                            .find(|c| c.0 == 1)
                            .map_or(0, |c| c.1);
                        let field = |bit, usage, array| Field {
                            kind,
                            report_id: g.report_id,
                            bit,
                            size: g.size,
                            usage,
                            array,
                            flags: unsigned,
                            logical_min: g.logical_min,
                            logical_max: g.logical_max,
                            application,
                        };
                        if unsigned & CONSTANT != 0 {
                            // Padding.
                        } else if unsigned & VARIABLE != 0 {
                            // One field per value, each with the next usage
                            // (the last one repeats).
                            let mut list = usages.clone();
                            if let (Some(a), Some(b)) = (usage_min, usage_max)
                                && b >= a
                            {
                                for u in a..=b.min(a.saturating_add(MAX_USAGES as u32)) {
                                    list.push(u);
                                }
                            }
                            for n in 0..g.count {
                                let u = list.get(n as usize).or(list.last()).copied().unwrap_or(0);
                                if out.fields.len() >= MAX_FIELDS {
                                    return Err(Error::TooBig);
                                }
                                out.fields.push(field(*pos + n * g.size, u, None));
                            }
                        } else {
                            let (a, b) = match (usage_min, usage_max) {
                                (Some(a), Some(b)) => (a, b),
                                _ => (
                                    usages.first().copied().unwrap_or(0),
                                    usages.last().copied().unwrap_or(0),
                                ),
                            };
                            if out.fields.len() >= MAX_FIELDS {
                                return Err(Error::TooBig);
                            }
                            out.fields.push(field(*pos, a, Some((g.count, b))));
                        }
                        *pos = pos.saturating_add(g.size.saturating_mul(g.count));
                    }
                    0xA => {
                        if collections.len() >= MAX_DEPTH {
                            return Err(Error::BadDescriptor);
                        }
                        let u = usages.first().copied().or(usage_min).unwrap_or(0);
                        collections.push((unsigned as u8, u));
                    }
                    0xC => {
                        collections.pop();
                    }
                    _ => {}
                }
                usages.clear();
                usage_min = None;
                usage_max = None;
            }
            // Global items.
            1 => match tag {
                0x0 => g.page = unsigned as u16,
                0x1 => g.logical_min = signed,
                0x2 => {
                    g.logical_max = signed;
                    // A maximum that only fits unsigned (0xFF in one byte).
                    if g.logical_min >= 0 && signed < 0 {
                        g.logical_max = unsigned as i32;
                    }
                }
                0x7 => g.size = unsigned.min(32),
                0x8 => g.report_id = unsigned as u8,
                0x9 => g.count = unsigned.min(MAX_FIELDS as u32),
                0xA => {
                    if stack.len() >= MAX_DEPTH {
                        return Err(Error::TooBig);
                    }
                    stack.push(g);
                }
                0xB => g = stack.pop().ok_or(Error::BadDescriptor)?,
                _ => {}
            },
            // Local items: a 4-byte usage carries its own page.
            2 => {
                let full = if size == 4 {
                    unsigned
                } else {
                    usage(g.page, unsigned as u16)
                };
                match tag {
                    0x0 => {
                        if usages.len() >= MAX_USAGES {
                            return Err(Error::TooBig);
                        }
                        usages.push(full);
                    }
                    0x1 => usage_min = Some(full),
                    0x2 => usage_max = Some(full),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

/// The bits of `f` in `report` (after the id byte), as an unsigned value.
pub fn get_bits(report: &[u8], bit: u32, size: u32) -> Option<u32> {
    if size == 0 || size > 32 {
        return None;
    }
    let mut v: u64 = 0;
    let first = (bit / 8) as usize;
    let last = ((bit + size - 1) / 8) as usize;
    for (n, i) in (first..=last).enumerate() {
        v |= (*report.get(i)? as u64) << (8 * n);
    }
    Some(((v >> (bit % 8)) & ((1u64 << size) - 1)) as u32)
}

impl Field {
    /// This field's value in `report`, sign-extended when it can be
    /// negative.
    pub fn value(&self, report: &[u8]) -> Option<i32> {
        let v = get_bits(report, self.bit, self.size)?;
        if self.logical_min < 0 && self.size < 32 && v & (1 << (self.size - 1)) != 0 {
            Some((v | !((1u32 << self.size) - 1)) as i32)
        } else {
            Some(v as i32)
        }
    }
}

/// A mouse (or a touchpad in mouse mode): where its values are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mouse {
    pub report_id: u8,
    pub buttons: Vec<Field>,
    pub x: Field,
    pub y: Field,
    pub wheel: Option<Field>,
    /// X and Y are positions (a tablet, a touchscreen, QEMU's usb-tablet),
    /// not movements; see [`Mouse::scale`].
    pub absolute: bool,
}

/// What one mouse report says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MouseReport {
    /// Bit 0: left, bit 1: right, bit 2: middle.
    pub buttons: u8,
    /// Movement; for an absolute pointer, the position (logical units).
    pub dx: i32,
    pub dy: i32,
    pub wheel: i32,
}

impl Mouse {
    /// The first mouse collection with relative X and Y; failing that, the
    /// first mouse or pointer collection with absolute ones.
    pub fn find(d: &Descriptor) -> Option<Mouse> {
        Self::find_as(d, false).or_else(|| Self::find_as(d, true))
    }

    fn find_as(d: &Descriptor, absolute: bool) -> Option<Mouse> {
        let is_mouse = |f: &Field| {
            f.kind == Kind::Input
                && (f.application == GD_MOUSE || absolute && f.application == GD_POINTER)
        };
        let axis = |f: &&Field, u: u32| {
            is_mouse(f)
                && f.usage == u
                && f.array.is_none()
                && (f.flags & RELATIVE == 0) == absolute
        };
        let x = d.fields.iter().find(|f| axis(f, GD_X))?.clone();
        let y = d
            .fields
            .iter()
            .find(|f| axis(f, GD_Y) && f.report_id == x.report_id)?
            .clone();
        if absolute && (x.logical_max <= x.logical_min || y.logical_max <= y.logical_min) {
            return None;
        }
        let same = |f: &&Field| is_mouse(f) && f.report_id == x.report_id;
        let buttons = d
            .fields
            .iter()
            .filter(same)
            .filter(|f| f.usage >> 16 == BUTTON_PAGE as u32 && f.array.is_none())
            .cloned()
            .collect();
        let wheel = d
            .fields
            .iter()
            .filter(same)
            .find(|f| f.usage == GD_WHEEL)
            .cloned();
        Some(Mouse {
            report_id: x.report_id,
            buttons,
            x,
            y,
            wheel,
            absolute,
        })
    }

    /// An absolute report's position on a `w` x `h` screen.
    pub fn scale(&self, r: &MouseReport, w: u32, h: u32) -> (i32, i32) {
        let f = |v: i32, a: &Field, n: u32| {
            let min = i64::from(a.logical_min);
            let span = i64::from(a.logical_max) - min;
            if span <= 0 {
                return 0;
            }
            let v = i64::from(v.clamp(a.logical_min, a.logical_max)) - min;
            let edge = n.saturating_sub(1).min(i32::MAX as u32);
            (v * i64::from(edge) / span) as i32
        };
        (f(r.dx, &self.x, w), f(r.dy, &self.y, h))
    }

    /// Read a report (without its id byte).
    pub fn read(&self, report: &[u8]) -> Option<MouseReport> {
        let mut r = MouseReport::default();
        for b in &self.buttons {
            let n = (b.usage & 0xFFFF) as u8;
            if (1..=3).contains(&n) && b.value(report)? != 0 {
                r.buttons |= 1 << (n - 1);
            }
        }
        r.dx = self.x.value(report)?;
        r.dy = self.y.value(report)?;
        if let Some(w) = &self.wheel {
            r.wheel = w.value(report)?;
        }
        Some(r)
    }
}
