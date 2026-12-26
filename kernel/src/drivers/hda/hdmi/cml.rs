// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Comet Lake desktop: borrow the firmware's active HDMI display path.
//! Only change AUDIO_OUTPUT_ENABLE. No mode sets, ELD injection or PLL writes.
use super::*;

const AUDIO: u64 = 0x650c0;
const DDI: u64 = 0x60400;
const STRIDE: u64 = 0x1000;

pub(super) struct Link {
    base: u64,
    pub pin: u32,
    owned: u32,
}

fn route(ddis: [u32; 3]) -> Option<(u32, u32)> {
    let mut selected = None;
    for (pipe, ctl) in ddis.into_iter().enumerate() {
        if ctl == u32::MAX {
            return None;
        }
        if ctl >> 31 == 0 {
            continue;
        }
        let port = (ctl >> 28) & 7;
        // Gen9 ports B/C/D correspond to HDA nodes 5/6/7. Do not
        // repurpose DVI or DP, or guess between multiple active pipes.
        if selected.is_some() || (ctl >> 24) & 7 != 0 || !(1..=3).contains(&port) {
            return None;
        }
        selected = Some((port + 4, 4u32 << (pipe * 4)));
    }
    selected
}

#[cfg(not(test))]
fn registers(report: &mut String) -> Option<u64> {
    let d = pci::function(0, 2, 0)?;
    report.push_str(&alloc::format!(" GPU {:04x}:{:04x}", d.vendor, d.device));
    if d.vendor != 0x8086
        || !matches!(d.device, 0x9bc5 | 0x9bc8)
        || d.class != 3
        || d.subclass != 0
        || pci::read32(&d, 4) & 2 == 0
    {
        return None;
    }
    let phys = pci::mem_bar(&d, 0)?;
    if phys == 0 || phys & 0xff_ffff != 0 || phys >= 1 << 39 {
        return None;
    }
    // Map the display, audio and read-only hotplug status pages.
    for offset in [0x60000, 0x61000, 0x62000, 0xc4000] {
        map_mmio(phys + offset, 4096);
    }
    Some(map_mmio(phys + 0x65000, 4096) - 0x65000)
}
#[cfg(test)]
fn registers(_: &mut String) -> Option<u64> {
    Some(0)
}

impl Link {
    pub(super) fn acquire(report: &mut String) -> Option<Self> {
        let base = registers(report)?;
        let ddis = core::array::from_fn(|i| rd32(base, DDI + STRIDE * i as u64));
        report.push_str(&alloc::format!(
            " DDI {:08x}/{:08x}/{:08x}",
            ddis[0],
            ddis[1],
            ddis[2]
        ));
        let (pin, mask) = route(ddis)?;
        let before = rd32(base, AUDIO);
        if before == u32::MAX {
            return None;
        }
        let link = Self {
            base,
            pin,
            owned: mask & !before,
        };
        if link.owned != 0 {
            wr32(base, AUDIO, before | mask);
        }
        let after = rd32(base, AUDIO);
        report.push_str(&alloc::format!(" AUD {before:#x}->{after:#x} target {pin}"));
        if after == u32::MAX || after & mask == 0 {
            return None;
        }
        #[cfg(not(test))]
        if link.owned != 0 {
            delay_us(2000);
        }
        Some(link)
    }
}
impl Drop for Link {
    fn drop(&mut self) {
        if self.owned != 0 {
            let value = rd32(self.base, AUDIO);
            if value != u32::MAX {
                wr32(self.base, AUDIO, value & !self.owned);
            }
        }
    }
}

#[cfg(test)]
#[test]
fn decode() {
    assert_eq!(route([0x90000000, 0, 0]), Some((5, 4)));
    assert_eq!(route([0, 0xa0000000, 0]), Some((6, 64)));
    assert_eq!(route([0, 0, 0xb0000000]), Some((7, 1024)));
    for v in [0, 0x91000000, 0x92000000, 0x80000000, u32::MAX] {
        assert_eq!(route([v, 0, 0]), None);
    }
    assert_eq!(route([0x90000000, 0xa0000000, 0]), None);
}

// On Comet Lake HDA presence can reflect our own AUDIO_OUTPUT_ENABLE
// write. Use the PCH live level instead, never acknowledge interrupt bits.
#[derive(Default)]
pub(super) struct Monitor {
    base: Option<u64>,
    pub(super) raw: u32,
}
impl Monitor {
    pub(super) fn connected(&mut self) -> Option<u32> {
        let base = match self.base {
            Some(b) => b,
            None => {
                let b = registers(&mut String::new())?;
                self.base = Some(b);
                b
            }
        };
        let (pin, _) = route(core::array::from_fn(|i| {
            rd32(base, DDI + STRIDE * i as u64)
        }))?;
        self.raw = rd32(base, 0xc4000);
        if self.raw == u32::MAX || self.raw & (1 << (21 + pin - 5)) == 0 {
            return None;
        }
        Some(pin)
    }
}
