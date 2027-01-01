// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Host tests: `cargo test` in crates/hid.

use super::i2c::{Bus, Device, HidDescriptor};
use super::*;
use alloc::collections::VecDeque;
use alloc::vec;

/// The boot mouse of the HID 1.11 specification (appendix E.10): three
/// buttons, five bits of padding, relative X and Y in one byte each.
const BOOT_MOUSE: &[u8] = &[
    0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0x09, 0x01, 0xA1, 0x00, 0x05, 0x09, 0x19, 0x01, 0x29, 0x03,
    0x15, 0x00, 0x25, 0x01, 0x95, 0x03, 0x75, 0x01, 0x81, 0x02, 0x95, 0x01, 0x75, 0x05, 0x81, 0x01,
    0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x15, 0x81, 0x25, 0x7F, 0x75, 0x08, 0x95, 0x02, 0x81, 0x06,
    0xC0, 0xC0,
];

/// Like a touchpad in mouse mode: report id 2 with two buttons, X, Y and a
/// wheel; and a configuration collection with the Input Mode feature
/// (report id 3), as Precision Touchpads have.
const PAD: &[u8] = &[
    0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0x85, 0x02, 0x09, 0x01, 0xA1, 0x00, 0x05, 0x09, 0x19, 0x01,
    0x29, 0x02, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x02, 0x81, 0x02, 0x95, 0x06, 0x81, 0x03,
    0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x09, 0x38, 0x15, 0x81, 0x25, 0x7F, 0x75, 0x08, 0x95, 0x03,
    0x81, 0x06, 0xC0, 0xC0, // mouse
    0x05, 0x0D, 0x09, 0x0E, 0xA1, 0x01, 0x85, 0x03, 0x09, 0x22, 0xA1, 0x02, 0x09, 0x52, 0x15, 0x00,
    0x25, 0x0A, 0x75, 0x08, 0x95, 0x01, 0xB1, 0x02, 0xC0, 0xC0, // configuration
];

#[test]
fn boot_mouse_fields() {
    let d = parse(BOOT_MOUSE).unwrap();
    assert!(!d.uses_ids);
    let m = Mouse::find(&d).unwrap();
    assert_eq!(m.buttons.len(), 3);
    assert_eq!((m.x.bit, m.x.size), (8, 8));
    assert_eq!((m.y.bit, m.y.size), (16, 8));
    assert_eq!(
        m.read(&[0x01, 0x05, 0xFB]),
        Some(MouseReport {
            buttons: 1,
            dx: 5,
            dy: -5,
            wheel: 0
        })
    );
    assert_eq!(m.read(&[0x06, 0x80, 0x7F]).unwrap().buttons, 0b110);
    assert_eq!(m.read(&[0x00, 0x80, 0x7F]).unwrap().dx, -128);
    // Too short: no answer rather than a wrong one.
    assert_eq!(m.read(&[0x01, 0x05]), None);
}

#[test]
fn report_ids_wheel_and_features() {
    let d = parse(PAD).unwrap();
    assert!(d.uses_ids);
    let m = Mouse::find(&d).unwrap();
    assert_eq!(m.report_id, 2);
    assert_eq!(m.buttons.len(), 2);
    assert_eq!(
        m.read(&[0x02, 0x10, 0xF0, 0xFF]),
        Some(MouseReport {
            buttons: 2,
            dx: 16,
            dy: -16,
            wheel: -1
        })
    );
    let mode = d
        .fields
        .iter()
        .find(|f| f.kind == Kind::Feature && f.usage == DIG_INPUT_MODE)
        .unwrap();
    assert_eq!((mode.report_id, mode.bit, mode.size), (3, 0, 8));
    assert_eq!(mode.application, usage(0x0D, 0x0E));
}

#[test]
fn bits_across_bytes() {
    // 12 bits from bit 4: 0xABC.
    assert_eq!(get_bits(&[0xC0, 0xAB, 0x00], 4, 12), Some(0xABC));
    assert_eq!(get_bits(&[0xFF], 0, 9), None);
    assert_eq!(get_bits(&[0xFF; 4], 0, 32), Some(u32::MAX));
}

#[test]
fn bad_descriptors_do_not_panic() {
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for _ in 0..20_000 {
        let mut d = PAD.to_vec();
        for _ in 0..(1 + next() % 6) {
            let i = (next() as usize) % d.len();
            d[i] = next() as u8;
        }
        d.truncate((next() as usize) % (d.len() + 1));
        if let Ok(p) = parse(&d)
            && let Some(m) = Mouse::find(&p)
        {
            let _ = m.read(&[0xFF; 8]);
            let _ = m.read(&[]);
        }
    }
    // A pop without a push, a long item running off the end.
    assert_eq!(parse(&[0xB4]).unwrap_err(), Error::BadDescriptor);
    assert!(parse(&[0xFE, 0x10, 0x00]).is_ok());
}

// ---------------------------------------------------- the I2C-HID protocol

/// A pretend I2C-HID touchpad: descriptor at register 0x0001, report
/// descriptor at 0x0002, commands at 0x0005, data at 0x0006.
struct Pad {
    reset_pending: bool,
    powered: bool,
    inputs: VecDeque<Vec<u8>>,
    written: Vec<Vec<u8>>,
    slept: u64,
}

fn hid_descriptor() -> Vec<u8> {
    let mut d = vec![0u8; 30];
    let mut put = |i: usize, v: u16| d[i..i + 2].copy_from_slice(&v.to_le_bytes());
    put(0, 30);
    put(2, 0x0100);
    put(4, PAD.len() as u16);
    put(6, 0x0002);
    put(8, 0x0003);
    put(10, 16);
    put(12, 0x0004);
    put(16, 0x0005);
    put(18, 0x0006);
    put(20, 0x06CB);
    put(22, 0xCDE6);
    d
}

impl Bus for Pad {
    fn transfer(&mut self, w: &[u8], r: &mut [u8]) -> Result<()> {
        if !w.is_empty() {
            self.written.push(w.to_vec());
        }
        match w {
            [0x01, 0x00] => r.copy_from_slice(&hid_descriptor()[..r.len()]),
            [0x02, 0x00] => r.copy_from_slice(&PAD[..r.len()]),
            [0x05, 0x00, 0x00, 0x01] => self.reset_pending = true,
            [0x05, 0x00, p, 0x08] => self.powered = *p == 0,
            [0x05, 0x00, ..] => {}
            [] => {
                r.fill(0);
                if self.reset_pending {
                    self.reset_pending = false;
                } else if let Some(i) = self.inputs.pop_front() {
                    r[..2].copy_from_slice(&((i.len() + 2) as u16).to_le_bytes());
                    r[2..2 + i.len()].copy_from_slice(&i);
                }
            }
            _ => return Err(Error::Io),
        }
        Ok(())
    }
    fn sleep_ms(&mut self, ms: u64) {
        self.slept += ms;
    }
}

fn pad() -> Pad {
    Pad {
        reset_pending: false,
        powered: false,
        inputs: VecDeque::new(),
        written: Vec::new(),
        slept: 0,
    }
}

#[test]
fn i2c_descriptor_length_and_fields() {
    let d = hid_descriptor();
    for n in 0..d.len() {
        assert_eq!(HidDescriptor::parse(&d[..n]), Err(Error::BadDevice));
    }
    let parsed = HidDescriptor::parse(&d).unwrap();
    assert_eq!((parsed.command_reg, parsed.data_reg), (5, 6));
    assert_eq!((parsed.vendor, parsed.product), (0x06cb, 0xcde6));
}

#[test]
fn i2c_hid_init_and_reports() {
    let mut bus = pad();
    let dev = Device::init(&mut bus, 0x0001).unwrap();
    assert!(bus.powered);
    assert_eq!(dev.hid.vendor, 0x06CB);
    assert_eq!(dev.report_desc, PAD);
    // SET_POWER (on), then RESET, in that order.
    assert_eq!(bus.written[1], [0x05, 0x00, 0x00, 0x08]);
    assert_eq!(bus.written[2], [0x05, 0x00, 0x00, 0x01]);
    let d = parse(&dev.report_desc).unwrap();
    let m = Mouse::find(&d).unwrap();
    // Nothing yet, then a report with id 2.
    assert_eq!(dev.read_input(&mut bus, d.uses_ids), Ok(None));
    bus.inputs.push_back(vec![0x02, 0x01, 0x03, 0xFD, 0x00]);
    let (id, data) = dev.read_input(&mut bus, d.uses_ids).unwrap().unwrap();
    assert_eq!(id, 2);
    assert_eq!(
        m.read(&data).unwrap(),
        MouseReport {
            buttons: 1,
            dx: 3,
            dy: -3,
            wheel: 0
        }
    );
}

#[test]
fn set_feature_encoding() {
    let mut bus = pad();
    let dev = Device::init(&mut bus, 0x0001).unwrap();
    bus.written.clear();
    // Input Mode 3 (touchpad) in feature report 3.
    dev.set_feature(&mut bus, 3, &[0x03, 0x00]).unwrap();
    assert_eq!(
        bus.written[0],
        [
            0x05, 0x00, 0x33, 0x03, 0x06, 0x00, 0x05, 0x00, 0x03, 0x03, 0x00
        ]
    );
    // An id of 15 or more goes in an extra byte after the escape value.
    bus.written.clear();
    dev.set_feature(&mut bus, 20, &[0x01]).unwrap();
    assert_eq!(
        bus.written[0],
        [0x05, 0x00, 0x3F, 0x03, 20, 0x06, 0x00, 0x04, 0x00, 20, 0x01]
    );
}

#[test]
fn a_device_that_never_finishes_reset_times_out() {
    struct Stuck;
    impl Bus for Stuck {
        fn transfer(&mut self, w: &[u8], r: &mut [u8]) -> Result<()> {
            if w == [0x01, 0x00] {
                r.copy_from_slice(&hid_descriptor()[..r.len()]);
            } else {
                r.fill(0xAA);
            }
            Ok(())
        }
        fn sleep_ms(&mut self, _: u64) {}
    }
    assert!(matches!(Device::init(&mut Stuck, 1), Err(Error::Timeout)));
    // A descriptor with the wrong version is refused.
    let mut d = hid_descriptor();
    d[2] = 0x02;
    assert_eq!(HidDescriptor::parse(&d), Err(Error::BadDevice));
}

/// An absolute pointer like QEMU's usb-tablet: three buttons, 16-bit X and
/// Y from 0 to 0x7FFF (with physical extents, which are ignored), a wheel.
const TABLET: &[u8] = &[
    0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0x09, 0x01, 0xA1, 0x00, 0x05, 0x09, 0x19, 0x01, 0x29, 0x03,
    0x15, 0x00, 0x25, 0x01, 0x95, 0x03, 0x75, 0x01, 0x81, 0x02, 0x95, 0x01, 0x75, 0x05, 0x81, 0x01,
    0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x15, 0x00, 0x26, 0xFF, 0x7F, 0x35, 0x00, 0x46, 0xFF, 0x7F,
    0x75, 0x10, 0x95, 0x02, 0x81, 0x02, 0x05, 0x01, 0x09, 0x38, 0x15, 0x81, 0x25, 0x7F, 0x35, 0x00,
    0x45, 0x00, 0x75, 0x08, 0x95, 0x01, 0x81, 0x06, 0xC0, 0xC0,
];

#[test]
fn absolute_pointer() {
    let d = parse(TABLET).unwrap();
    let m = Mouse::find(&d).unwrap();
    assert!(m.absolute);
    assert!(m.wheel.is_some());
    let r = m.read(&[0x02, 0xFF, 0x3F, 0xFF, 0x7F, 0x00]).unwrap();
    assert_eq!((r.buttons, r.dx, r.dy), (2, 0x3FFF, 0x7FFF));
    assert_eq!(m.scale(&r, 1025, 769), (511, 768));
    // A relative mouse is not taken for an absolute one.
    assert!(!Mouse::find(&parse(BOOT_MOUSE).unwrap()).unwrap().absolute);
}

#[test]
fn absolute_pointer_signed_coordinates() {
    let mut m = Mouse::find(&parse(TABLET).unwrap()).unwrap();
    m.x.logical_min = i32::MIN;
    m.x.logical_max = i32::MAX;
    let mut point = MouseReport::default();
    assert_eq!(m.scale(&point, 1025, 769).0, 512);
    point.dx = i32::MAX;
    assert_eq!(m.scale(&point, 1025, 769).0, 1024);
    point.dx = i32::MIN;
    assert_eq!(m.scale(&point, 1025, 769).0, 0);
}
