// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! HID over I2C (Microsoft's specification, version 1.0): the device's
//! 30-byte HID descriptor, its commands, and input reports. The bus is
//! reached through [`Bus`], so the protocol is tested on the host with a
//! pretend device.

use crate::{Error, Result};
use alloc::vec;
use alloc::vec::Vec;

/// An I2C bus with the device's address already chosen.
pub trait Bus {
    /// Write `w` (if not empty), then read `r.len()` bytes (if not empty)
    /// with a repeated start, then stop.
    fn transfer(&mut self, w: &[u8], r: &mut [u8]) -> Result<()>;
    fn sleep_ms(&mut self, ms: u64);
}

/// The HID descriptor (all fields little-endian 16-bit).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HidDescriptor {
    pub report_desc_len: u16,
    pub report_desc_reg: u16,
    pub input_reg: u16,
    pub max_input_len: u16,
    pub output_reg: u16,
    pub command_reg: u16,
    pub data_reg: u16,
    pub vendor: u16,
    pub product: u16,
}

impl HidDescriptor {
    pub fn parse(b: &[u8]) -> Result<HidDescriptor> {
        let bytes = b.first_chunk::<30>().ok_or(Error::BadDevice)?;
        let mut words = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(u16::from_le_bytes);
        let mut next = || words.next().ok_or(Error::BadDevice);
        let length = next()?;
        let version = next()?;
        let report_desc_len = next()?;
        if length != 30 || version != 0x0100 || report_desc_len == 0 {
            return Err(Error::BadDevice);
        }
        let report_desc_reg = next()?;
        let input_reg = next()?;
        let max_input_len = next()?;
        let output_reg = next()?;
        let _max_output_len = next()?;
        let d = HidDescriptor {
            report_desc_len,
            report_desc_reg,
            input_reg,
            max_input_len,
            output_reg,
            command_reg: next()?,
            data_reg: next()?,
            vendor: next()?,
            product: next()?,
        };
        if d.max_input_len < 2 || d.max_input_len > 4096 || d.report_desc_len > 8192 {
            return Err(Error::BadDevice);
        }
        Ok(d)
    }
}

const OP_RESET: u8 = 0x01;
const OP_SET_REPORT: u8 = 0x03;
const OP_SET_POWER: u8 = 0x08;
pub const REPORT_FEATURE: u8 = 0x03;

pub struct Device {
    pub hid: HidDescriptor,
    pub report_desc: Vec<u8>,
}

impl Device {
    /// Read the HID descriptor at register `reg` (from ACPI's `_DSM`),
    /// power the device on, reset it, read its report descriptor.
    pub fn init(bus: &mut dyn Bus, reg: u16) -> Result<Device> {
        let mut b = [0u8; 30];
        bus.transfer(&reg.to_le_bytes(), &mut b)?;
        let hid = HidDescriptor::parse(&b)?;
        let dev = Device {
            hid,
            report_desc: Vec::new(),
        };
        dev.set_power(bus, true)?;
        bus.sleep_ms(100);
        dev.command(bus, 0, OP_RESET, &[])?;
        // The device says the reset is done with an empty report (two zero
        // bytes) within 5 s.
        let mut done = false;
        for _ in 0..50 {
            bus.sleep_ms(100);
            let mut r = [0xFFu8; 2];
            if bus.transfer(&[], &mut r).is_ok() && r == [0, 0] {
                done = true;
                break;
            }
        }
        if !done {
            return Err(Error::Timeout);
        }
        let mut rd = vec![0u8; hid.report_desc_len as usize];
        bus.transfer(&hid.report_desc_reg.to_le_bytes(), &mut rd)?;
        Ok(Device {
            report_desc: rd,
            ..dev
        })
    }

    /// A command: the command register, then (report id | type << 4),
    /// the opcode, and `extra`. Report ids from 15 up use the escape byte.
    fn command(&self, bus: &mut dyn Bus, id_type: u8, op: u8, extra: &[u8]) -> Result<()> {
        let mut w = Vec::with_capacity(8 + extra.len());
        w.extend_from_slice(&self.hid.command_reg.to_le_bytes());
        w.push(id_type);
        w.push(op);
        w.extend_from_slice(extra);
        bus.transfer(&w, &mut [])
    }

    pub fn set_power(&self, bus: &mut dyn Bus, on: bool) -> Result<()> {
        self.command(bus, if on { 0 } else { 1 }, OP_SET_POWER, &[])
    }

    /// SET_REPORT of a feature report: `data` is the report without its id.
    pub fn set_feature(&self, bus: &mut dyn Bus, id: u8, data: &[u8]) -> Result<()> {
        let mut extra = Vec::new();
        let first = if id >= 15 {
            extra.push(id);
            REPORT_FEATURE << 4 | 0x0F
        } else {
            REPORT_FEATURE << 4 | id
        };
        extra.extend_from_slice(&self.hid.data_reg.to_le_bytes());
        let len = 2 + 1 + data.len();
        extra.extend_from_slice(&(len as u16).to_le_bytes());
        extra.push(id);
        extra.extend_from_slice(data);
        self.command(bus, first, OP_SET_REPORT, &extra)
    }

    /// Read one input report: `(report id, data)` (id 0 when the device
    /// has no ids). None: nothing new.
    pub fn read_input(&self, bus: &mut dyn Bus, uses_ids: bool) -> Result<Option<(u8, Vec<u8>)>> {
        let mut b = vec![0u8; self.hid.max_input_len as usize];
        bus.transfer(&[], &mut b)?;
        let len = u16::from_le_bytes([b[0], b[1]]) as usize;
        if len <= 2 || len > b.len() {
            return Ok(None);
        }
        let body = &b[2..len];
        Ok(Some(if uses_ids {
            let (&id, rest) = body.split_first().ok_or(Error::Io)?;
            (id, rest.to_vec())
        } else {
            (0, body.to_vec())
        }))
    }
}
