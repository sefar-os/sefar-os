// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Screen backlight through ACPI, stage A of docs/acpi-backlight-plan.md:
//! look only. Finds display devices with `_BCM` (ACPI spec, appendix B),
//! reads `_BCL` and `_BQC`, and runs `_BCM` once on a copy of the
//! namespace with a host that records every write instead of doing it, to
//! learn where the firmware sends the request: the embedded controller,
//! an SMI port, the Intel graphics OpRegion (ASLE), or elsewhere. Nothing
//! on the machine is written. The result is in /proc/sefar-display.
//!
//! Stage B: the first such device is the screen's backlight. At boot the
//! display adapter is told the OS controls brightness (`_DOS(4)`), and
//! Settings > Display brightness calls `_BCM` with the nearest level, in
//! `powerd`, never in the caller. Only a `_BCM` whose dry run wrote to the
//! embedded controller, with no SMI, OpRegion or PCI write, is used; a failed or slow one is turned off.
use crate::acpi::KernelHost;
use crate::kprintln;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use aml::{Host, Namespace, Object, Value};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

static REPORT: crate::sync::Mutex<String> = crate::sync::Mutex::new(String::new());
/// The backlight device and its usable levels (from `_BCL`), once found.
static DEVICE: crate::sync::Mutex<Option<(String, Vec<u64>)>> = crate::sync::Mutex::new(None);

/// The `_BCL` levels a brightness can be set to: the list after its two
/// defaults, without 0 (never a black, unusable screen).
fn usable(levels: &[u64]) -> Vec<u64> {
    let list = if levels.len() > 2 {
        &levels[2..]
    } else {
        levels
    };
    let mut v: Vec<u64> = list.iter().copied().filter(|&l| l > 0).collect();
    v.sort_unstable();
    v.dedup();
    v
}

/// The level for `pct` percent: the usable one nearest to that share of
/// the range.
fn level_for(levels: &[u64], pct: u64) -> Option<u64> {
    let (lo, hi) = (*levels.first()?, *levels.last()?);
    let want = lo + (hi - lo) * pct.min(100) / 100;
    levels.iter().copied().min_by_key(|&l| l.abs_diff(want))
}

/// The lines for /proc/sefar-display (empty before the probe ran).
pub fn report() -> String {
    REPORT.lock().clone()
}

/// A brightness waiting for `powerd` (percent; 0: none).
static PENDING: AtomicU64 = AtomicU64::new(0);
/// Turned off for this boot after a `_BCM` that failed or was slow.
static OFF: AtomicBool = AtomicBool::new(false);
/// A `_BCM` slower than this turns the ACPI path off.
const SLOW_MS: u64 = 1000;

/// Queue `pct` percent for `powerd`, which runs all AML (kernel/src/power.rs):
/// the caller (the desktop) never waits for the firmware. False when there
/// is no usable ACPI backlight; the display driver is asked instead.
pub fn request(pct: u64) -> bool {
    if OFF.load(Ordering::SeqCst) || DEVICE.lock().is_none() {
        return false;
    }
    PENDING.store(pct.clamp(1, 100), Ordering::SeqCst);
    crate::power::signal_work();
    true
}

/// From `powerd`: run a queued brightness with `_BCM`.
pub fn run_pending() {
    let pct = PENDING.swap(0, Ordering::SeqCst);
    if pct == 0 || OFF.load(Ordering::SeqCst) {
        return;
    }
    let Some((dev, levels)) = DEVICE.lock().clone() else {
        return;
    };
    let Some(level) = level_for(&levels, pct) else {
        return;
    };
    let mut g = crate::acpi::NAMESPACE.lock();
    let Some(ns) = g.as_mut() else {
        return;
    };
    let t0 = crate::time::uptime_ms();
    let r = ns.evaluate(
        &format!("{}._BCM", dev),
        alloc::vec![Value::Integer(level)],
        &mut KernelHost,
    );
    drop(g);
    let ms = crate::time::uptime_ms() - t0;
    if r.is_err() || ms > SLOW_MS {
        OFF.store(true, Ordering::SeqCst);
        *REPORT.lock() += &format!(
            "acpi-backlight off: _BCM({}) {} in {} ms\n",
            level,
            if r.is_ok() { "slow" } else { "failed" },
            ms
        );
    }
    kprintln!(
        "[backlight] {}%: _BCM({}) {} in {} ms",
        pct,
        level,
        if r.is_ok() { "ok" } else { "failed" },
        ms
    );
}

/// Reads go to the machine; writes are recorded, never done.
struct DryRun {
    writes: Vec<String>,
    /// The Intel graphics OpRegion (PCI 00:02.0 config 0xFC), 8 KiB.
    opregion: u64,
}

impl DryRun {
    fn note(&mut self, w: String) {
        if self.writes.len() < 12 {
            self.writes.push(w);
        }
    }
}

impl Host for DryRun {
    fn read_io(&mut self, port: u16, bytes: u8) -> u64 {
        KernelHost.read_io(port, bytes)
    }
    fn write_io(&mut self, port: u16, _bytes: u8, v: u64) {
        let what = match port {
            0xB2 => "smi",
            0x62 | 0x66 => "ec-port",
            _ => "io",
        };
        self.note(format!("{} {:#x}={:#x}", what, port, v));
    }
    fn read_mem(&mut self, addr: u64, bytes: u8) -> u64 {
        KernelHost.read_mem(addr, bytes)
    }
    fn write_mem(&mut self, addr: u64, _bytes: u8, v: u64) {
        let what = if self.opregion != 0 && (self.opregion..self.opregion + 0x2000).contains(&addr)
        {
            format!("opregion+{:#x}", addr - self.opregion)
        } else {
            format!("mem {:#x}", addr)
        };
        self.note(format!("{}={:#x}", what, v));
    }
    fn read_pci(&mut self, seg: u16, bus: u8, dev: u8, func: u8, off: u16, bytes: u8) -> u64 {
        KernelHost.read_pci(seg, bus, dev, func, off, bytes)
    }
    fn write_pci(&mut self, _s: u16, bus: u8, dev: u8, func: u8, off: u16, _b: u8, v: u64) {
        self.note(format!(
            "pci {:02x}:{:02x}.{} {:#x}={:#x}",
            bus, dev, func, off, v
        ));
    }
    fn read_ec(&mut self, off: u8) -> Option<u8> {
        KernelHost.read_ec(off)
    }
    fn write_ec(&mut self, off: u8, v: u8) -> Option<()> {
        self.note(format!("ec {:#x}={:#x}", off, v));
        Some(())
    }
    fn sleep_ms(&mut self, _ms: u64) {}
    fn stall_us(&mut self, _us: u64) {}
    fn now_ns(&mut self) -> u64 {
        KernelHost.now_ns()
    }
    fn log(&mut self, _msg: &str) {}
    fn notify(&mut self, path: &str, value: u64) {
        self.note(format!("notify {} {:#x}", path, value));
    }
}

fn ints(v: &Value) -> Vec<u64> {
    match v {
        Value::Package(p) => p
            .iter()
            .filter_map(|x| match x {
                Value::Integer(i) => Some(*i),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Stage A: look at every display device with `_BCM`; write nothing.
pub fn probe(ns: &mut Namespace) {
    let devices: Vec<String> = ns
        .objects
        .iter()
        .filter(|(_, o)| matches!(o, Object::Method { .. }))
        .filter_map(|(k, _)| k.strip_suffix("._BCM").map(String::from))
        .collect();
    let opregion = KernelHost.read_pci(0, 0, 2, 0, 0xFC, 4) & 0xFFFF_FFFF;
    let mut out = String::new();
    let mut safe: Vec<String> = Vec::new();
    if devices.is_empty() {
        out.push_str("acpi-backlight none\n");
    }
    for dev in devices.iter().take(4) {
        let mut copy = ns.clone();
        let mut dry = DryRun {
            writes: Vec::new(),
            opregion,
        };
        let levels = copy
            .evaluate(&format!("{}._BCL", dev), Vec::new(), &mut dry)
            .map(|v| ints(&v))
            .unwrap_or_default();
        let now = copy
            .evaluate(&format!("{}._BQC", dev), Vec::new(), &mut dry)
            .ok()
            .and_then(|v| match v {
                Value::Integer(i) => Some(i),
                _ => None,
            });
        // Ask for the level it is at (or the highest): even if a write
        // escaped, the screen would not change.
        let test = now.or(levels.iter().copied().max()).unwrap_or(100);
        dry.writes.clear();
        let r = copy.evaluate(
            &format!("{}._BCM", dev),
            alloc::vec![Value::Integer(test)],
            &mut dry,
        );
        // Stage B only for a _BCM that sets the level in the embedded
        // controller: the Samsung's writes `ec 0x86`, the firmware's own
        // variables in memory and the POST port 0x80. One that raises an
        // SMI, writes the graphics OpRegion (it waits for a graphics
        // driver's answer) or PCI configuration is not used.
        let risky =
            |w: &String| w.starts_with("smi") || w.starts_with("opregion") || w.starts_with("pci");
        if r.is_ok()
            && dry
                .writes
                .iter()
                .any(|w| w.starts_with("ec ") || w.starts_with("ec-port"))
            && !dry.writes.iter().any(risky)
        {
            safe.push(dev.clone());
        }
        out += &format!(
            "acpi-backlight {} levels {:?} now {} opregion {:#x}\n",
            dev,
            levels,
            now.map_or(String::from("?"), |n| format!("{}", n)),
            opregion
        );
        out += &format!(
            "acpi-bcm({}) {} writes: {}\n",
            test,
            if r.is_ok() { "ok" } else { "error" },
            if dry.writes.is_empty() {
                String::from("none")
            } else {
                dry.writes.join(", ")
            }
        );
    }
    // Stage B: the first safe device with usable levels is the screen's.
    if safe.is_empty() && !devices.is_empty() {
        out.push_str("acpi-backlight-use none: _BCM does not set the level in the EC alone\n");
    }
    for dev in &safe {
        let Ok(v) = ns.evaluate(&format!("{}._BCL", dev), Vec::new(), &mut KernelHost) else {
            continue;
        };
        let levels = usable(&ints(&v));
        if levels.is_empty() {
            continue;
        }
        if let Some((adapter, _)) = dev.rsplit_once('.') {
            let dos = format!("{}._DOS", adapter);
            if ns.objects.contains_key(&dos) {
                let r = ns.evaluate(&dos, alloc::vec![Value::Integer(4)], &mut KernelHost);
                out += &format!(
                    "acpi-dos {} {}\n",
                    adapter,
                    if r.is_ok() { "ok" } else { "error" }
                );
            }
        }
        out += &format!("acpi-backlight-use {} levels {:?}\n", dev, levels);
        *DEVICE.lock() = Some((dev.clone(), levels));
        break;
    }
    kprintln!("[backlight] {}", out.trim_end().replace('\n', " | "));
    *REPORT.lock() = out;
}
