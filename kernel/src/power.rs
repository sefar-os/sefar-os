// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The firmware's power devices through the AML interpreter (ADR 0027,
//! part 3): the embedded controller, general-purpose events, the
//! control-method power button, batteries and AC adapters.
//!
//! Everything AML runs in the `powerd` thread (or `aml-load`), never in an
//! interrupt: the SCI only masks a fired event and marks it pending.

use crate::arch::port::{inb, outb};
use crate::kprintln;
use crate::sync::{Mutex, SpinLock};
use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

/// Embedded controller ports: (data, command/status).
static EC: SpinLock<Option<(u16, u16)>> = SpinLock::new(None);
/// The EC's general-purpose event (`_GPE`), u32::MAX: none.
static EC_GPE: AtomicU32 = AtomicU32::new(u32::MAX);
static EC_PATH: Mutex<String> = Mutex::new(String::new());
/// Control-method power buttons (`PNP0C0C`) and batteries (`PNP0C0A`).
static BUTTONS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static BATTERIES: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// Lids (`PNP0C0D`).
static LIDS: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// A battery or a lid told us it changed: read it again soon.
static DIRTY: AtomicBool = AtomicBool::new(false);
/// GPE handler runs (tests).
pub static GPE_RUNS: AtomicU64 = AtomicU64::new(0);

/// What the top bar shows; 0: nothing known. See [`pack`].
pub static STATE: AtomicU64 = AtomicU64::new(0);

pub const PRESENT: u64 = 1 << 63;
pub const CHARGING: u64 = 1 << 8;
pub const DISCHARGING: u64 = 1 << 9;
pub const CRITICAL: u64 = 1 << 10;
pub const AC_KNOWN: u64 = 1 << 16;
pub const AC_ONLINE: u64 = 1 << 17;
pub const LID_KNOWN: u64 = 1 << 18;
pub const LID_CLOSED: u64 = 1 << 19;

/// Battery, adapter and lid in one word (syscall 62, BATTERY): bits 0-7
/// percent, then the flags above.
pub fn pack(b: Option<aml::power::Battery>, ac: Option<bool>) -> u64 {
    let mut v = 0;
    if let Some(b) = b {
        v |= PRESENT | b.percent.min(100) as u64;
        if b.charging {
            v |= CHARGING;
        }
        if b.discharging {
            v |= DISCHARGING;
        }
        if b.critical {
            v |= CRITICAL;
        }
    }
    if let Some(on) = ac {
        v |= AC_KNOWN;
        if on {
            v |= AC_ONLINE;
        }
    }
    v
}

// ---------------------------------------------------------- embedded controller

const OBF: u8 = 1;
const IBF: u8 = 2;

/// Wait (at most 10 ms) for the EC status to have `bit` equal to `set`.
fn ec_wait(cmd: u16, bit: u8, set: bool) -> bool {
    let end = crate::time::now_us() + 10_000;
    loop {
        // SAFETY: the EC's status port, from its _CRS.
        if (unsafe { inb(cmd) } & bit != 0) == set {
            return true;
        }
        if crate::time::now_us() > end {
            return false;
        }
        core::hint::spin_loop();
    }
}

fn ec_ports() -> Option<(u16, u16)> {
    *EC.lock()
}

pub fn ec_read(off: u8) -> Option<u8> {
    let (data, cmd) = ec_ports()?;
    // SAFETY: the EC's ports; the protocol of ACPI 12.3 (read: 0x80).
    unsafe {
        if !ec_wait(cmd, IBF, false) {
            return None;
        }
        outb(cmd, 0x80);
        if !ec_wait(cmd, IBF, false) {
            return None;
        }
        outb(data, off);
        if !ec_wait(cmd, OBF, true) {
            return None;
        }
        Some(inb(data))
    }
}

pub fn ec_write(off: u8, v: u8) -> Option<()> {
    let (data, cmd) = ec_ports()?;
    // SAFETY: as for ec_read (write: 0x81).
    unsafe {
        for (port, b) in [(cmd, 0x81), (data, off), (data, v)] {
            if !ec_wait(cmd, IBF, false) {
                return None;
            }
            outb(port, b);
        }
        ec_wait(cmd, IBF, false).then_some(())
    }
}

/// Ask the EC which event it raised (query: 0x84); 0: none.
fn ec_query() -> Option<u8> {
    let (data, cmd) = ec_ports()?;
    // SAFETY: as for ec_read.
    unsafe {
        if !ec_wait(cmd, IBF, false) {
            return None;
        }
        outb(cmd, 0x84);
        if !ec_wait(cmd, OBF, true) {
            return None;
        }
        Some(inb(data))
    }
}

// ---------------------------------------------------------- setup

/// Before devices are initialized: find the EC, so its fields work in
/// `_INI` methods, and tell the firmware with `_REG (EmbeddedControl, 1)`.
pub fn before_init(ns: &mut aml::Namespace, host: &mut dyn aml::Host) {
    let Some(ec) = ns.devices_with_id("PNP0C09", host).into_iter().next() else {
        return;
    };
    let crs = alloc::format!("{}._CRS", ec);
    let ports = match ns.evaluate(&crs, Vec::new(), host) {
        Ok(aml::Value::Buffer(b)) => aml::power::io_ports(&b),
        _ => Vec::new(),
    };
    if ports.len() < 2 {
        kprintln!("[acpi] embedded controller {} without ports; not used", ec);
        return;
    }
    *EC.lock() = Some((ports[0], ports[1]));
    if let Ok(aml::Value::Integer(g)) =
        ns.evaluate(&alloc::format!("{}._GPE", ec), Vec::new(), host)
    {
        EC_GPE.store(g as u32, Ordering::SeqCst);
    }
    let reg = alloc::format!("{}._REG", ec);
    if ns.get(&reg).is_some() {
        let args = alloc::vec![aml::Value::Integer(3), aml::Value::Integer(1)];
        if let Err(e) = ns.evaluate(&reg, args, host) {
            kprintln!("[acpi] {}: {:?}", reg, e);
        }
    }
    kprintln!(
        "[acpi] embedded controller {} (data {:#x}, command {:#x}, GPE {})",
        ec,
        ports[0],
        ports[1],
        EC_GPE.load(Ordering::SeqCst) as i32
    );
    *EC_PATH.lock() = ec;
}

/// After initialization: find buttons and batteries, enable the GPEs that
/// have handlers, read the battery once.
pub fn after_init(ns: &mut aml::Namespace, host: &mut dyn aml::Host) {
    let buttons = ns.devices_with_id("PNP0C0C", host);
    let bats = ns.devices_with_id("PNP0C0A", host);
    let lids = ns.devices_with_id("PNP0C0D", host);
    let mut gpes: Vec<u16> = ns
        .objects
        .keys()
        .filter_map(|k| {
            let n = k.strip_prefix("\\_GPE._")?;
            let (kind, hex) = n.split_at_checked(1)?;
            if kind != "L" && kind != "E" {
                return None;
            }
            u16::from_str_radix(hex, 16).ok()
        })
        .collect();
    if let Ok(g) = u16::try_from(EC_GPE.load(Ordering::SeqCst)) {
        gpes.push(g);
    }
    let mut on = 0;
    for g in &gpes {
        if crate::acpi::gpe_enable(*g, true) {
            on += 1;
        }
    }
    kprintln!(
        "[acpi] {} control-method power buttons, {} batteries, {} lids, {} of {} GPEs on",
        buttons.len(),
        bats.len(),
        lids.len(),
        on,
        gpes.len()
    );
    *BUTTONS.lock() = buttons;
    *BATTERIES.lock() = bats;
    *LIDS.lock() = lids;
    STATE.store(read_battery(ns, host), Ordering::SeqCst);
}

/// `Notify` from AML: a button press, or a battery that changed.
pub fn notify(path: &str, value: u64) {
    if value == 0x80 && BUTTONS.lock().iter().any(|b| b == path) {
        crate::acpi::press();
        return;
    }
    let has = |all: &Mutex<Vec<String>>| all.lock().iter().any(|b| b == path);
    if has(&BATTERIES) || has(&LIDS) {
        DIRTY.store(true, Ordering::SeqCst);
        signal_work();
    }
}

fn read_battery(ns: &mut aml::Namespace, host: &mut dyn aml::Host) -> u64 {
    let bats = BATTERIES.lock().clone();
    let b = bats.iter().find_map(|d| ns.battery(d, host));
    let ac = ns.ac_online(host);
    // Several (a tablet's cover): closed when any is. `_LID`: 0 closed.
    let lids = LIDS.lock().clone();
    let lid = lids.iter().filter_map(|d| {
        match ns.evaluate(&alloc::format!("{}._LID", d), Vec::new(), host) {
            Ok(aml::Value::Integer(open)) => Some(open == 0),
            _ => None,
        }
    });
    let lid = lid
        .reduce(|a, b| a || b)
        .map_or(0, |closed| LID_KNOWN | if closed { LID_CLOSED } else { 0 });
    pack(b, ac) | lid
}

// ---------------------------------------------------------- the powerd thread

/// Run the handlers of the GPEs that fired (from `powerd`).
pub fn handle_gpes() {
    let fired = crate::acpi::take_gpes();
    if fired.is_empty() {
        return;
    }
    let mut g = crate::acpi::NAMESPACE.lock();
    let Some(ns) = g.as_mut() else {
        return; // no AML: they stay off
    };
    let host = &mut crate::acpi::KernelHost;
    for n in fired {
        GPE_RUNS.fetch_add(1, Ordering::Relaxed);
        let ok = if EC_GPE.load(Ordering::SeqCst) == n as u32 {
            crate::acpi::gpe_clear(n);
            let ec = EC_PATH.lock().clone();
            for _ in 0..16 {
                match ec_query() {
                    Some(0) | None => break,
                    Some(q) => {
                        let m = alloc::format!("{}._Q{:02X}", ec, q);
                        if ns.get(&m).is_some()
                            && let Err(e) = ns.evaluate(&m, Vec::new(), host)
                        {
                            kprintln!("[acpi] {}: {:?}", m, e);
                        }
                    }
                }
            }
            true
        } else {
            let edge = alloc::format!("\\_GPE._E{:02X}", n);
            let level = alloc::format!("\\_GPE._L{:02X}", n);
            let r = if ns.get(&edge).is_some() {
                crate::acpi::gpe_clear(n);
                ns.evaluate(&edge, Vec::new(), host)
            } else {
                let r = ns.evaluate(&level, Vec::new(), host);
                crate::acpi::gpe_clear(n);
                r
            };
            match r {
                Ok(_) => true,
                Err(e) => {
                    kprintln!("[acpi] GPE {:#x}: {:?}; left off", n, e);
                    false
                }
            }
        };
        if ok {
            crate::acpi::gpe_enable(n, true);
        }
    }
}

static POWER_EVENTS: crate::sched::WaitQueue = crate::sched::WaitQueue::new();
static PENDING: AtomicBool = AtomicBool::new(false);
pub static PASSES: AtomicU64 = AtomicU64::new(0);
pub static EVENTS: AtomicU64 = AtomicU64::new(0);

pub fn signal_work() {
    if !PENDING.swap(true, Ordering::AcqRel) {
        EVENTS.fetch_add(1, Ordering::Relaxed);
        POWER_EVENTS.wake_all();
    }
}

pub fn wait_for_work(next: u64) {
    // The pending bit also covers events arriving before registration.
    // Only atomics in the predicate, which runs under the scheduler lock.
    let now = crate::time::uptime_us();
    if now < next {
        POWER_EVENTS.wait_until(next.min(now.saturating_add(500_000)), || {
            PENDING.load(Ordering::Acquire)
        });
    }
    PENDING.swap(false, Ordering::AcqRel);
    PASSES.fetch_add(1, Ordering::Relaxed);
}

pub fn poll_battery(due: bool) {
    if !DIRTY.swap(false, Ordering::SeqCst) && !due {
        return;
    }
    if BATTERIES.lock().is_empty() && LIDS.lock().is_empty() {
        return;
    }
    let mut g = crate::acpi::NAMESPACE.lock();
    if let Some(ns) = g.as_mut() {
        let now = read_battery(ns, &mut crate::acpi::KernelHost);
        let before = STATE.swap(now, Ordering::SeqCst);
        // Only a change: some firmware says at the start that it is closed.
        if before & now & LID_KNOWN != 0 && (before ^ now) & LID_CLOSED != 0 {
            let closed = now & LID_CLOSED != 0;
            kprintln!("[acpi] lid {}", if closed { "closed" } else { "opened" });
            crate::input::push_lid(closed);
        }
    }
}

/// Control-method power buttons found (kernel tests).
#[cfg(feature = "ktest")]
pub fn buttons() -> Vec<String> {
    BUTTONS.lock().clone()
}
