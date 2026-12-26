// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! I2C-HID touchpads (ADR 0029): found through ACPI, read by polling, and
//! delivered as mouse events. Most laptops since about 2016 have one.
//!
//! The firmware describes the touchpad as a device with `_CID` PNP0C50: its
//! `_CRS` gives its I2C address and controller, its `_DSM` the register of
//! its HID descriptor. Until it is told otherwise a Precision Touchpad
//! reports like a mouse (relative movement and buttons; tapping and
//! clicking handled by the touchpad itself), which is what is used here.
//! Multi-finger gestures (scrolling) need its multi-touch mode: later.

use crate::drivers::dwi2c::{self, Controller};
use crate::kprintln;
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

/// The `_DSM` of HID over I2C: 3cdff6f7-4267-4555-ad05-b30a3d8938de, in
/// the byte order ACPI's ToUUID gives.
const HID_DSM: [u8; 16] = [
    0xF7, 0xF6, 0xDF, 0x3C, 0x67, 0x42, 0x55, 0x45, 0xAD, 0x05, 0xB3, 0x0A, 0x3D, 0x89, 0x38, 0xDE,
];

/// Devices whose ACPI description was read up to their controller
/// (kernel tests: the test SSDT's touchpad gets this far).
pub static REACHED: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// A touchpad found in ACPI, not started yet.
pub struct Found {
    pub path: String,
    controller: Controller,
    addr: u16,
    desc_reg: u16,
}

/// "\_SB.PCI0.I2C1" as the namespace writes it: "\_SB_.PCI0.I2C1".
fn namespace_path(s: &str) -> Option<String> {
    let rest = s.strip_prefix('\\')?;
    let mut out = String::from("\\");
    for (i, seg) in rest.split('.').enumerate() {
        if seg.is_empty() || seg.len() > 4 {
            return None;
        }
        if i > 0 {
            out.push('.');
        }
        out.push_str(seg);
        for _ in seg.len()..4 {
            out.push('_');
        }
    }
    Some(out)
}

fn eval_int(ns: &mut aml::Namespace, path: &str, host: &mut dyn aml::Host) -> Option<u64> {
    ns.get(path)?;
    match ns.evaluate(path, Vec::new(), host) {
        Ok(aml::Value::Integer(v)) => Some(v),
        _ => None,
    }
}

fn eval_ints(ns: &mut aml::Namespace, path: &str, host: &mut dyn aml::Host) -> Option<Vec<u32>> {
    ns.get(path)?;
    match ns.evaluate(path, Vec::new(), host) {
        Ok(aml::Value::Package(p)) => Some(
            p.iter()
                .map(|v| match v {
                    aml::Value::Integer(x) => *x as u32,
                    _ => 0,
                })
                .collect(),
        ),
        _ => None,
    }
}

/// Run `_PS0` (power on) if the device has one.
fn power_on(ns: &mut aml::Namespace, dev: &str, host: &mut dyn aml::Host) {
    let ps0 = alloc::format!("{}._PS0", dev);
    if ns.get(&ps0).is_some()
        && let Err(e) = ns.evaluate(&ps0, Vec::new(), host)
    {
        kprintln!("[touchpad] {}: {:?}", ps0, e);
    }
}

/// The controller's registers: a PCI function (Intel LPSS: `_ADR`) or a
/// memory range in its `_CRS` (AMD and some Intel boards).
fn controller(ns: &mut aml::Namespace, path: &str, host: &mut dyn aml::Host) -> Option<Controller> {
    power_on(ns, path, host);
    crate::time::sleep_ms(10);
    let timing = dwi2c::Timing {
        standard: eval_ints(ns, &alloc::format!("{}.SSCN", path), host)
            .filter(|p| p.len() > 2)
            .map(|p| (p[0], p[1])),
        fast: eval_ints(ns, &alloc::format!("{}.FMCN", path), host)
            .filter(|p| p.len() > 2)
            .map(|p| (p[0], p[1], p[2])),
    };
    let crs = alloc::format!("{}._CRS", path);
    let has_crs = ns.get(&crs).is_some();
    let fixed = match has_crs.then(|| ns.evaluate(&crs, Vec::new(), host)) {
        Some(Ok(aml::Value::Buffer(b))) => aml::power::memory_ranges(&b).into_iter().next(),
        _ => None,
    };
    let (base, lpss) = if let Some((base, _)) = fixed {
        (base, false)
    } else {
        let adr = eval_int(ns, &alloc::format!("{}._ADR", path), host)?;
        let dev = crate::pci::function(0, (adr >> 16) as u8, (adr & 7) as u8)?;
        crate::pci::enable_mmio(&dev);
        (crate::pci::mem_bar(&dev, 0)?, true)
    };
    if base == 0 {
        return None;
    }
    let regs = crate::memory::vmm::map_mmio(base, 0x1000);
    match Controller::new(regs, lpss, timing) {
        Ok(c) => Some(c),
        Err(e) => {
            kprintln!("[touchpad] controller {} at {:#x}: {:?}", path, base, e);
            None
        }
    }
}

/// Find the touchpads (and any other I2C-HID device) in the namespace.
pub fn find(ns: &mut aml::Namespace, host: &mut dyn aml::Host) -> Vec<Found> {
    let mut devs = ns.devices_with_id("PNP0C50", host);
    devs.extend(ns.devices_with_id("ACPI0C50", host));
    devs.dedup();
    let mut out = Vec::new();
    for d in devs {
        let crs = alloc::format!("{}._CRS", d);
        let Ok(aml::Value::Buffer(b)) = ns.evaluate(&crs, Vec::new(), host) else {
            kprintln!("[touchpad] {}: no _CRS", d);
            continue;
        };
        let Some(conn) = aml::power::i2c_connection(&b) else {
            kprintln!("[touchpad] {}: no I2C connection in _CRS", d);
            continue;
        };
        let args = vec![
            aml::Value::Buffer(HID_DSM.to_vec()),
            aml::Value::Integer(1),
            aml::Value::Integer(1),
            aml::Value::Package(Vec::new()),
        ];
        let reg = match ns.evaluate(&alloc::format!("{}._DSM", d), args, host) {
            Ok(aml::Value::Integer(r)) => r as u16,
            other => {
                kprintln!("[touchpad] {}: _DSM gave {:?}", d, other);
                continue;
            }
        };
        let Some(cpath) = namespace_path(&conn.controller) else {
            kprintln!(
                "[touchpad] {}: controller {:?} not understood",
                d,
                conn.controller
            );
            continue;
        };
        REACHED.fetch_add(1, core::sync::atomic::Ordering::SeqCst);
        let Some(controller) = controller(ns, &cpath, host) else {
            continue;
        };
        power_on(ns, &d, host);
        kprintln!(
            "[touchpad] {} at {:#x} on {} (descriptor register {:#x})",
            d,
            conn.address,
            cpath,
            reg
        );
        out.push(Found {
            path: d,
            controller,
            addr: conn.address,
            desc_reg: reg,
        });
    }
    out
}

/// Start one thread reading the touchpads found.
pub fn start(found: Vec<Found>) {
    if found.is_empty() {
        return;
    }
    let found: &'static [Found] = Box::leak(found.into_boxed_slice());
    *PADS.lock() = Some(found);
    crate::sched::spawn("touchpad", run);
}

static PADS: crate::sync::SpinLock<Option<&'static [Found]>> = crate::sync::SpinLock::new(None);

struct Live {
    bus: dwi2c::Device<'static>,
    dev: hid::i2c::Device,
    uses_ids: bool,
    mouse: hid::Mouse,
}

fn open(f: &'static Found) -> Option<Live> {
    let mut bus = dwi2c::Device {
        controller: &f.controller,
        addr: f.addr,
    };
    let dev = match hid::i2c::Device::init(&mut bus, f.desc_reg) {
        Ok(d) => d,
        Err(e) => {
            kprintln!("[touchpad] {}: {:?}", f.path, e);
            return None;
        }
    };
    let desc = hid::parse(&dev.report_desc).ok()?;
    let Some(mouse) = hid::Mouse::find(&desc).filter(|m| !m.absolute) else {
        kprintln!("[touchpad] {}: no mouse collection; not used", f.path);
        return None;
    };
    kprintln!(
        "[touchpad] {}: {:04x}:{:04x}, {} buttons, ready",
        f.path,
        dev.hid.vendor,
        dev.hid.product,
        mouse.buttons.len()
    );
    Some(Live {
        bus,
        uses_ids: desc.uses_ids,
        dev,
        mouse,
    })
}

fn run() {
    let Some(found) = *PADS.lock() else {
        return;
    };
    let mut live: Vec<Live> = found.iter().filter_map(open).collect();
    if live.is_empty() {
        return;
    }
    loop {
        crate::time::sleep_ms(10);
        for l in live.iter_mut() {
            // Everything waiting, not just one report.
            for _ in 0..8 {
                match l.dev.read_input(&mut l.bus, l.uses_ids) {
                    Ok(Some((id, data))) if id == l.mouse.report_id => {
                        if let Some(r) = l.mouse.read(&data)
                            && crate::input::grabbed()
                        {
                            crate::input::push(crate::input::Event {
                                kind: crate::input::KIND_MOUSE,
                                a: r.buttons as u32 & 7 | crate::input::MOUSE_TOUCHPAD,
                                b: r.dx,
                                c: r.dy,
                            });
                        }
                    }
                    Ok(Some(_)) => {}
                    Ok(None) | Err(_) => break,
                }
            }
        }
    }
}

/// Was a touchpad started?
#[cfg(feature = "ktest")]
pub fn started() -> bool {
    PADS.lock().is_some()
}

#[cfg(feature = "ktest")]
pub fn test_namespace_path() {
    assert_eq!(
        namespace_path("\\_SB.PCI0.I2C1").as_deref(),
        Some("\\_SB_.PCI0.I2C1")
    );
    assert_eq!(namespace_path("I2C1"), None);
    assert_eq!(namespace_path("\\_SB.TOOLONG"), None);
}
