// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The words of EHCI's queue heads and transfer descriptors (chapter 3 of
//! its specification). Everything a keyboard inside a laptop needs: it is
//! slower than the controller, which reaches it through the transaction
//! translator of the last high-speed hub before it.

/// How fast a device is, as the queue head wants it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Speed {
    Full = 0,
    Low = 1,
    High = 2,
}

/// Whom a transfer is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub address: u8,
    pub speed: Speed,
    /// Largest packet of its control endpoint.
    pub packet: u16,
    /// The high-speed hub whose translator it is behind, and the port there
    /// (0, 0: none, it is a high-speed device).
    pub translator: (u8, u8),
}

/// Ends a list, or: there is no such descriptor.
pub const END: u32 = 1;
/// The link leads to a queue head.
pub const QUEUE: u32 = 1 << 1;

pub const ACTIVE: u32 = 1 << 7;
pub const HALTED: u32 = 1 << 6;
/// What went wrong, besides HALTED: buffer, babble, transaction, missed
/// micro-frame.
pub const ERRORS: u32 = 0x3C;
pub const TOGGLE: u32 = 1 << 31;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pid {
    Out = 0,
    In = 1,
    Setup = 2,
}

/// A descriptor's token for `bytes`; errors are tried again three times.
pub fn token(pid: Pid, bytes: u16, toggle: bool) -> u32 {
    (toggle as u32) << 31 | (bytes as u32) << 16 | 3 << 10 | (pid as u32) << 8 | ACTIVE
}

/// What was left to transfer.
pub fn left(token: u32) -> usize {
    (token >> 16 & 0x7FFF) as usize
}

/// The two words that say whom a queue head is for (its second and third).
///
/// Control transfers, in a list of one (its own head): the toggle comes from
/// the descriptors, and a slower device's endpoint is marked as control.
pub fn control(t: &Target) -> [u32; 2] {
    const TOGGLE_FROM_DESCRIPTOR: u32 = 1 << 14;
    const HEAD: u32 = 1 << 15;
    let slow = t.speed != Speed::High;
    [
        whom(t, 0, t.packet) | TOGGLE_FROM_DESCRIPTOR | HEAD | (slow as u32) << 27,
        way(t),
    ]
}

/// Interrupt endpoint `number`, asked in the first micro-frame of a frame.
/// For a slower device that is the start of a split transaction; its end is
/// asked for in the third to the fifth.
pub fn interrupt(t: &Target, number: u8, packet: u16) -> [u32; 2] {
    let end = if t.speed == Speed::High { 0 } else { 0x1C };
    [whom(t, number, packet), way(t) | end << 8 | 1]
}

fn whom(t: &Target, endpoint: u8, packet: u16) -> u32 {
    (packet as u32 & 0x7FF) << 16
        | (t.speed as u32) << 12
        | (endpoint as u32 & 0xF) << 8
        | (t.address as u32 & 0x7F)
}

/// One transaction in a micro-frame, and through which hub's port.
fn way(t: &Target) -> u32 {
    let (hub, port) = match t.speed {
        Speed::High => (0, 0),
        _ => t.translator,
    };
    1 << 30 | (port as u32 & 0x7F) << 23 | (hub as u32 & 0x7F) << 16
}
