// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! USB from the host's side, without the hardware: reading configuration
//! descriptors ([`Config`]), finding what is behind hubs ([`tree`]), and the
//! words an EHCI controller reads from memory ([`ehci`]). The kernel's
//! drivers do the transfers; the tests do them with devices made up here.
//!
//! Written from the USB 2.0 specification (chapters 9 and 11) and Intel's
//! EHCI specification 1.0.

#![cfg_attr(not(test), no_std)]

extern crate alloc;

pub mod ehci;
#[cfg(test)]
mod tests;
pub mod tree;

use alloc::vec::Vec;

/// An interrupt or bulk endpoint: number, largest packet, interval.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Endpoint {
    pub number: u8,
    pub packet: u16,
    pub interval: u8,
}

/// A keyboard, a mouse, ...: one interface of class 3.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HidInterface {
    pub number: u8,
    /// 1: it speaks the boot protocol too.
    pub subclass: u8,
    /// Then: 1 keyboard, 2 mouse.
    pub protocol: u8,
    /// Bytes of its report descriptor.
    pub report_len: u16,
    /// Where its reports come from.
    pub input: Endpoint,
}

/// What a device said about itself (configuration descriptor).
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct Config {
    pub value: u8,
    pub hub: bool,
    /// Where a hub says which of its ports changed.
    pub hub_input: Option<Endpoint>,
    pub storage: bool,
    pub bulk_in: Option<Endpoint>,
    pub bulk_out: Option<Endpoint>,
    /// All of them: a receiver for a wireless pair has a keyboard and a
    /// mouse, and so have laptops inside.
    pub hids: Vec<HidInterface>,
}

impl Config {
    /// Read `desc`: the configuration descriptor and what follows it.
    pub fn parse(desc: &[u8]) -> Config {
        let mut c = Config::default();
        if desc.len() < 9 {
            return c;
        }
        c.value = desc[5];
        enum In {
            None,
            Hid(u8, u8, u8, u16),
            Storage,
            Hub,
        }
        let total = (u16::from_le_bytes([desc[2], desc[3]]) as usize).min(desc.len());
        let mut cur = In::None;
        let mut i = 0;
        while i + 2 <= total && desc[i] >= 2 && i + desc[i] as usize <= total {
            let d = &desc[i..i + desc[i] as usize];
            match d[1] {
                4 if d.len() >= 9 => {
                    // One kind only, the first; alternate settings are not used.
                    cur = match (d[5], d[6], d[7]) {
                        _ if d[3] != 0 => In::None,
                        (9, ..) if !c.storage && c.hids.is_empty() => {
                            c.hub = true;
                            In::Hub
                        }
                        (8, 6, 0x50) if !c.storage && c.hids.is_empty() => {
                            c.storage = true;
                            In::Storage
                        }
                        (3, sub, proto) if !c.storage => In::Hid(d[2], sub, proto, 0),
                        _ => In::None,
                    };
                }
                0x21 if d.len() >= 9 => {
                    if let In::Hid(.., len) = &mut cur {
                        *len = u16::from_le_bytes([d[7], d[8]]);
                    }
                }
                5 if d.len() >= 7 => {
                    let e = Endpoint {
                        number: d[2] & 0xF,
                        packet: u16::from_le_bytes([d[4], d[5]]) & 0x7FF,
                        interval: d[6],
                    };
                    match (&cur, d[3] & 3, d[2] & 0x80 != 0) {
                        (In::Storage, 2, true) => {
                            c.bulk_in.get_or_insert(e);
                        }
                        (In::Storage, 2, false) => {
                            c.bulk_out.get_or_insert(e);
                        }
                        (In::Hub, 3, true) => {
                            c.hub_input.get_or_insert(e);
                        }
                        (&In::Hid(number, subclass, protocol, report_len), 3, true) => {
                            c.hids.push(HidInterface {
                                number,
                                subclass,
                                protocol,
                                report_len,
                                input: e,
                            });
                            cur = In::None; // its first one only
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
            i += desc[i] as usize;
        }
        c
    }
}
