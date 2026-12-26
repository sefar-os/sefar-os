// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Batteries, AC adapters and the embedded controller, as the firmware
//! describes them (part 3 of ADR 0027). Only reading: the kernel decides
//! what to do with the answers.

use crate::{Host, Namespace, Object, Value};
use alloc::string::String;
use alloc::vec::Vec;

/// A compressed EISA id (`EisaId ("PNP0C0A")`) as its text.
pub fn eisa_text(v: u64) -> String {
    let b = (v as u32).to_le_bytes();
    let hi = u16::from_be_bytes([b[0], b[1]]);
    let c = |s: u16| (((hi >> s) & 0x1f) as u8 + 0x40) as char;
    let mut s = String::new();
    s.push(c(10));
    s.push(c(5));
    s.push(c(0));
    s.push_str(&alloc::format!("{:02X}{:02X}", b[2], b[3]));
    s
}

impl Namespace {
    /// Devices whose `_HID` or `_CID` is `id` (like "PNP0C0A"), present
    /// by `_STA` (bit 0; bit 4 too for a battery, which is "battery
    /// present").
    pub fn devices_with_id(&mut self, id: &str, host: &mut dyn Host) -> Vec<String> {
        let devices: Vec<String> = self
            .objects
            .iter()
            .filter(|(_, o)| matches!(o, Object::Device))
            .map(|(p, _)| p.clone())
            .collect();
        let mut out = Vec::new();
        for d in devices {
            let mut ids = Vec::new();
            for n in ["_HID", "_CID"] {
                let p = alloc::format!("{}.{}", d, n);
                if !self.objects.contains_key(&p) {
                    continue;
                }
                match self.evaluate(&p, Vec::new(), host) {
                    Ok(Value::Integer(v)) => ids.push(eisa_text(v)),
                    Ok(Value::String(s)) => ids.push(s),
                    Ok(Value::Package(p)) => {
                        for v in p {
                            match v {
                                Value::Integer(v) => ids.push(eisa_text(v)),
                                Value::String(s) => ids.push(s),
                                _ => {}
                            }
                        }
                    }
                    _ => {}
                }
            }
            if ids.iter().any(|x| x == id) && self.status(&d, host) & 1 != 0 {
                out.push(d);
            }
        }
        out
    }

    /// `_STA`, or "present and working" (0x0f) without one.
    pub fn status(&mut self, dev: &str, host: &mut dyn Host) -> u64 {
        let p = alloc::format!("{}._STA", dev);
        if !self.objects.contains_key(&p) {
            return 0x0f;
        }
        match self.evaluate(&p, Vec::new(), host) {
            Ok(Value::Integer(v)) => v,
            _ => 0,
        }
    }

    /// Read one battery: `_BIX` (or `_BIF`) for its size, `_BST` for its
    /// state. None if absent or unreadable.
    pub fn battery(&mut self, dev: &str, host: &mut dyn Host) -> Option<Battery> {
        if self.status(dev, host) & 0x10 == 0 {
            return None;
        }
        let int = |v: Option<&Value>| match v {
            Some(Value::Integer(x)) => Some(*x),
            _ => None,
        };
        let (design, full) = {
            let bix = alloc::format!("{}._BIX", dev);
            let bif = alloc::format!("{}._BIF", dev);
            if let Some(Value::Package(p)) = self
                .objects
                .contains_key(&bix)
                .then(|| self.evaluate(&bix, Vec::new(), host).ok())
                .flatten()
            {
                (int(p.get(2)), int(p.get(3)))
            } else if let Ok(Value::Package(p)) = self.evaluate(&bif, Vec::new(), host) {
                (int(p.get(1)), int(p.get(2)))
            } else {
                return None;
            }
        };
        let Ok(Value::Package(st)) =
            self.evaluate(&alloc::format!("{}._BST", dev), Vec::new(), host)
        else {
            return None;
        };
        let state = int(st.first())?;
        let remaining = int(st.get(2))?;
        let known = |v: Option<u64>| v.filter(|&x| x != 0 && x < 0x8000_0000);
        let cap = known(full).or(known(design))?;
        if remaining >= 0x8000_0000 {
            return None;
        }
        Some(Battery {
            percent: (remaining.min(cap) * 100 / cap) as u8,
            charging: state & 2 != 0,
            discharging: state & 1 != 0,
            critical: state & 4 != 0,
        })
    }

    /// Is any AC adapter (`ACPI0003`) online? None: no adapter described.
    pub fn ac_online(&mut self, host: &mut dyn Host) -> Option<bool> {
        let mut seen = None;
        for a in self.devices_with_id("ACPI0003", host) {
            if let Ok(Value::Integer(v)) =
                self.evaluate(&alloc::format!("{}._PSR", a), Vec::new(), host)
            {
                if v != 0 {
                    return Some(true);
                }
                seen = Some(false);
            }
        }
        seen
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Battery {
    pub percent: u8,
    pub charging: bool,
    pub discharging: bool,
    pub critical: bool,
}

/// The descriptors of a resource template (`_CRS`): (tag, body). Small
/// descriptors have tag = bits 6-3 of the first byte; large ones the full
/// first byte (0x80 and up). Stops at the end tag or at damage.
pub fn resources(crs: &[u8]) -> Vec<(u8, &[u8])> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(&b) = crs.get(i) {
        let (tag, start, len) = if b & 0x80 != 0 {
            let Some(l) = crs.get(i + 1..i + 3) else {
                break;
            };
            (b, i + 3, u16::from_le_bytes([l[0], l[1]]) as usize)
        } else {
            (b >> 3 & 0x0f, i + 1, (b & 7) as usize)
        };
        if tag == 0x0f {
            break; // end tag
        }
        let Some(body) = crs.get(start..start + len) else {
            break;
        };
        out.push((tag, body));
        i = start + len;
    }
    out
}

/// The I/O ports in a resource template (`_CRS`), in order: I/O (0x47)
/// and fixed I/O (0x4b) descriptors. For an embedded controller the first
/// is the data port and the second the command/status port.
pub fn io_ports(crs: &[u8]) -> Vec<u16> {
    resources(crs)
        .into_iter()
        .filter_map(|(tag, b)| match tag {
            0x08 if b.len() >= 7 => Some(u16::from_le_bytes([b[1], b[2]])),
            0x09 if b.len() >= 3 => Some(u16::from_le_bytes([b[0], b[1]]) & 0x3ff),
            _ => None,
        })
        .collect()
}

/// Fixed 32-bit memory ranges (Memory32Fixed, 0x86): (base, length).
pub fn memory_ranges(crs: &[u8]) -> Vec<(u64, u64)> {
    let u32_at = |b: &[u8], i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    resources(crs)
        .into_iter()
        .filter(|(tag, b)| *tag == 0x86 && b.len() >= 9)
        .map(|(_, b)| (u32_at(b, 1) as u64, u32_at(b, 5) as u64))
        .collect()
}

/// An I2C device's connection (I2cSerialBusV2): its address, speed and the
/// controller it is on (an ACPI path, as written in the table).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct I2cConnection {
    pub address: u16,
    pub ten_bit: bool,
    pub speed: u32,
    pub controller: String,
}

/// The first I2C connection in a resource template (serial bus 0x8E,
/// type 1). Body layout (after tag and length): revision, source index,
/// bus type, general flags, type flags (2; bit 0 ten-bit), type revision,
/// type data length (2), speed (4), address (2), vendor data, then the
/// controller's name, nul-terminated.
pub fn i2c_connection(crs: &[u8]) -> Option<I2cConnection> {
    let (_, b) = resources(crs)
        .into_iter()
        .find(|(tag, b)| *tag == 0x8e && b.len() >= 15 && b[2] == 1)?;
    let type_len = u16::from_le_bytes([b[7], b[8]]) as usize;
    let name = b.get(9 + type_len..)?;
    let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    let controller: String = core::str::from_utf8(&name[..end]).ok()?.into();
    if controller.is_empty() {
        return None;
    }
    Some(I2cConnection {
        address: u16::from_le_bytes([b[13], b[14]]),
        ten_bit: b[4] & 1 != 0,
        speed: u32::from_le_bytes([b[9], b[10], b[11], b[12]]),
        controller,
    })
}
