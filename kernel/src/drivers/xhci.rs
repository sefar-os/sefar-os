// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! USB 3 host controller (xHCI): hubs, devices plugged in and out while
//! running, keyboards, mice, other pointers and USB drives (ADR 0030).
//!
//! Polled: a `usbd` kernel thread drains the event ring every tick. Root
//! ports report changes with Port Status Change events; hubs (USB 2 and
//! USB 3) are asked for their ports' status every 250 ms. A device found
//! is enumerated (Enable Slot, Address Device, descriptors, Set
//! Configuration); one that goes away is forgotten (Disable Slot), with
//! everything behind it if it was a hub. Ports are named by their path:
//! "1" is root port 1, "1.3" port 3 of the hub on it.
//!
//! Keyboards, mice and other pointers: see `usb_hid`. The older controllers
//! (EHCI), which have what is inside many laptops: see `ehci`.
//!
//! USB mass-storage devices (class 8, SCSI transparent, bulk-only
//! transport) get their bulk endpoints configured and are registered as
//! block devices (`usb0`, ...); see `usb_storage`. One pulled out stays
//! registered but fails every request.

use crate::drivers::usb_hid;
use crate::errno::{Errno, KResult};
use crate::memory::{PAGE_SIZE, phys_to_virt, pmm, vmm::map_mmio};
use crate::pci;
use crate::sync::Mutex;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use usb_host::Config;

const RING_TRBS: usize = 256;
const REPORTS_IN_FLIGHT: usize = 8;
/// Bytes per report buffer (eight to a page).
const REPORT_BUF: u64 = 512;
/// How often hubs are asked about their ports.
const HUB_POLL_US: u64 = 250_000;

// TRB types.
const TRB_NORMAL: u32 = 1;
const TRB_SETUP: u32 = 2;
const TRB_DATA: u32 = 3;
const TRB_STATUS: u32 = 4;
const TRB_LINK: u32 = 6;
const TRB_ENABLE_SLOT: u32 = 9;
const TRB_DISABLE_SLOT: u32 = 10;
const TRB_ADDRESS_DEVICE: u32 = 11;
const TRB_CONFIGURE_EP: u32 = 12;
const EV_TRANSFER: u32 = 32;
const EV_COMMAND: u32 = 33;
const EV_PORT_STATUS: u32 = 34;

const CC_SUCCESS: u32 = 1;
const CC_SHORT_PACKET: u32 = 13;

// Hub class requests and features (USB 2.0 chapter 11, USB 3 chapter 10).
const HUB_PORT_RESET: u8 = 4;
const HUB_PORT_POWER: u8 = 8;
const HUB_C_CONNECTION: u8 = 16;
const HUB_C_ENABLE: u8 = 17;
const HUB_C_RESET: u8 = 20;
const HUB_C_BH_RESET: u8 = 29;
const HUB_SET_DEPTH: u8 = 12;

fn page() -> KResult<u64> {
    pmm::alloc_zeroed().ok_or(Errno::NoMem)
}

fn rd(a: u64) -> u32 {
    // SAFETY: inside the mapped controller window or our DMA pages.
    unsafe { (a as *const u32).read_volatile() }
}
fn wr(a: u64, v: u32) {
    // SAFETY: as above.
    unsafe { (a as *mut u32).write_volatile(v) }
}
fn wr64(a: u64, v: u64) {
    wr(a, v as u32);
    wr(a + 4, (v >> 32) as u32);
}

/// Wait without the scheduler (enumeration also runs at boot).
fn delay_ms(ms: u64) {
    let end = crate::time::now_us() + ms * 1000;
    while crate::time::now_us() < end {
        core::hint::spin_loop();
    }
}

/// A producer TRB ring (command or transfer) with a link TRB at the end.
pub(super) struct Ring {
    phys: u64,
    index: usize,
    cycle: bool,
}

impl Ring {
    fn new() -> KResult<Ring> {
        Ok(Ring {
            phys: page()?,
            index: 0,
            cycle: true,
        })
    }

    /// Append a TRB (the cycle bit is added here); returns its address.
    pub fn push(&mut self, p: u64, status: u32, control: u32) -> u64 {
        let at = self.phys + self.index as u64 * 16;
        let v = phys_to_virt(at);
        wr64(v, p);
        wr(v + 8, status);
        wr(v + 12, control | self.cycle as u32);
        self.index += 1;
        if self.index == RING_TRBS - 1 {
            let l = phys_to_virt(self.phys + self.index as u64 * 16);
            wr64(l, self.phys);
            wr(l + 8, 0);
            // Toggle cycle; in the middle of a transfer the chain goes on
            // through the link (xHCI 4.11.7).
            let chain = control & 1 << 4;
            wr(l + 12, TRB_LINK << 10 | chain | 1 << 1 | self.cycle as u32);
            self.index = 0;
            self.cycle = !self.cycle;
        }
        at
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Hid,
    Storage,
    Hub,
}

/// So long most answers may take, in microseconds.
pub(super) const SHORT_US: u64 = 2_000_000;

/// Bulk endpoints of one mass-storage device.
pub(super) struct Storage {
    pub slot: u8,
    /// The root port it is on, itself or its hub.
    root: u8,
    pub in_dci: u8,
    pub out_dci: u8,
    pub in_ring: Ring,
    pub out_ring: Ring,
    /// Pulled out, or it stopped answering: every transfer fails at once.
    pub gone: bool,
}

/// Where a device is plugged in.
#[derive(Clone, Debug)]
struct Place {
    root: u8,
    /// Hub ports below the root port, one per 4 bits (xHCI route string).
    route: u32,
    /// Hubs between the root port and the device.
    depth: u8,
    speed: u32,
    /// The high-speed hub and port whose transaction translator a low- or
    /// full-speed device behind it uses (0: none).
    tt: (u8, u8),
    name: String,
}

impl Place {
    fn root(port: u8, speed: u32) -> Place {
        Place {
            root: port,
            route: 0,
            depth: 0,
            speed,
            tt: (0, 0),
            name: alloc::format!("{}", port),
        }
    }

    /// Is `other` this place or behind it?
    fn contains(&self, other: &Place) -> bool {
        let mask = (1u32 << (4 * self.depth as u32)) - 1;
        other.root == self.root && other.depth >= self.depth && other.route & mask == self.route
    }
}

struct HubInfo {
    ports: u8,
    usb3: bool,
}

struct Device {
    slot: u8,
    place: Place,
    hub: Option<HubInfo>,
    /// The interfaces of a HID device, each with its interrupt-IN endpoint.
    inputs: Vec<Input>,
}

struct Input {
    dci: u8,
    ring: Ring,
    packet: u16,
    hid: usb_hid::Hid,
}

pub(super) struct Hc {
    op: u64,
    pub db: u64,
    ir0: u64,
    ctx: u64, // context size (32 or 64)
    dcbaa: u64,
    cmd: Ring,
    ev: u64,
    ev_index: usize,
    ev_cycle: bool,
    /// Control endpoint rings by slot.
    ep0: BTreeMap<u8, Ring>,
    devices: Vec<Device>,
    pub storage: Vec<Storage>,
    /// Storage configured since the last look (registered outside the lock).
    new_storage: Vec<usize>,
    /// Root ports that reported a change.
    changed: Vec<u8>,
    /// A page for small control-transfer answers.
    scratch: u64,
    next_hub_poll: u64,
}

/// A sleeping mutex: storage transfers hold it while they wait.
pub(super) static HC: Mutex<Option<Hc>> = Mutex::new(None);

impl Hc {
    /// Next event TRB, if any: (param, status, control).
    fn next_event(&mut self) -> Option<(u64, u32, u32)> {
        let e = phys_to_virt(self.ev + self.ev_index as u64 * 16);
        let control = rd(e + 12);
        if (control & 1 == 1) != self.ev_cycle {
            return None;
        }
        let ev = (rd(e) as u64 | (rd(e + 4) as u64) << 32, rd(e + 8), control);
        self.ev_index += 1;
        if self.ev_index == RING_TRBS {
            self.ev_index = 0;
            self.ev_cycle = !self.ev_cycle;
        }
        wr64(
            self.ir0 + 0x18,
            (self.ev + self.ev_index as u64 * 16) | 1 << 3,
        ); // ERDP, clear EHB
        Some(ev)
    }

    /// Wait for the event of type `ty` whose TRB pointer is `trb`.
    fn wait_for(&mut self, ty: u32, trb: u64) -> KResult<(u32, u32)> {
        self.wait_match(|p, _, control| (control >> 10) & 0x3F == ty && p == trb)
    }

    /// Wait for the first event `want` accepts; other events (reports,
    /// port changes) are handled on the way, not lost.
    pub fn wait_match(&mut self, want: impl Fn(u64, u32, u32) -> bool) -> KResult<(u32, u32)> {
        // A device pulled out mid-transfer may never answer.
        self.wait_long(want, SHORT_US, None)
    }

    /// The same for at most `limit` microseconds, or until nothing is on
    /// `root` any more.
    fn wait_long(
        &mut self,
        want: impl Fn(u64, u32, u32) -> bool,
        limit: u64,
        root: Option<u8>,
    ) -> KResult<(u32, u32)> {
        let were = crate::arch::interrupts_disable_save();
        if were {
            crate::arch::interrupts_enable();
        }
        let end = crate::time::now_us() + limit;
        let mut i = 0u32;
        loop {
            if let Some((p, status, control)) = self.next_event() {
                if want(p, status, control) {
                    let cc = status >> 24;
                    if cc != CC_SUCCESS && cc != CC_SHORT_PACKET {
                        return Err(Errno::Io);
                    }
                    return Ok((status, control));
                }
                self.event(p, status, control);
                continue;
            }
            i = i.wrapping_add(1);
            if i % 4096 == 0 {
                let off = |port: u8| rd(self.op + 0x400 + 0x10 * (u64::from(port) - 1)) & 1 == 0;
                if crate::time::now_us() > end || root.is_some_and(off) {
                    return Err(Errno::Io);
                }
            }
            if were && i % 4096 == 4095 {
                crate::sched::yield_now(); // no scheduler yet if interrupts are off
            }
        }
    }

    fn command(&mut self, p: u64, control: u32) -> KResult<u32> {
        let trb = self.cmd.push(p, 0, control);
        wr(self.db, 0);
        self.wait_for(EV_COMMAND, trb).map(|(_, c)| c)
    }

    /// Control transfer on a device's EP0. `data` is a physical buffer (IN
    /// only).
    fn control(&mut self, slot: u8, setup: [u8; 8], data: Option<(u64, u16)>) -> KResult<()> {
        let ep0 = self.ep0.get_mut(&slot).ok_or(Errno::Io)?;
        let trt = if data.is_some() { 3 } else { 0 }; // IN data stage / none
        ep0.push(
            u64::from_le_bytes(setup),
            8,
            TRB_SETUP << 10 | 1 << 6 | trt << 16,
        );
        if let Some((buf, len)) = data {
            ep0.push(buf, len as u32, TRB_DATA << 10 | 1 << 16);
        }
        let status_in = data.is_none() as u32; // status stage goes the other way
        let trb = ep0.push(0, 0, TRB_STATUS << 10 | 1 << 5 | status_in << 16);
        wr(self.db + 4 * slot as u64, 1);
        self.wait_for(EV_TRANSFER, trb).map(|_| ())
    }

    /// A control request answered with a few bytes (into the scratch page).
    fn control_in(&mut self, slot: u8, setup: [u8; 8], len: u16) -> KResult<Vec<u8>> {
        let buf = self.scratch;
        // SAFETY: the scratch page is ours; cleared so short answers read 0.
        unsafe { core::ptr::write_bytes(phys_to_virt(buf) as *mut u8, 0, len as usize) };
        self.control(slot, setup, Some((buf, len)))?;
        let mut out = alloc::vec![0u8; len as usize];
        // SAFETY: the controller wrote at most `len` bytes there.
        unsafe {
            core::ptr::copy_nonoverlapping(
                phys_to_virt(buf) as *const u8,
                out.as_mut_ptr(),
                len as usize,
            )
        };
        Ok(out)
    }

    /// The slot context for a device at `p`.
    fn slot_ctx(&self, at: u64, p: &Place, entries: u32, hub: Option<&HubInfo>) {
        let is_hub = hub.is_some() as u32;
        wr(
            at,
            p.route & 0xF_FFFF | p.speed << 20 | is_hub << 26 | entries << 27,
        );
        wr(
            at + 4,
            (p.root as u32) << 16 | hub.map_or(0, |h| h.ports as u32) << 24,
        );
        wr(at + 8, p.tt.0 as u32 | (p.tt.1 as u32) << 8);
    }

    /// Enumerate the device at `p`; its slot is given back if that fails.
    fn enumerate(&mut self, p: &Place) -> KResult<Option<Kind>> {
        let slot = (self.command(0, TRB_ENABLE_SLOT << 10)? >> 24) as u8;
        let r = self.set_up(slot, p);
        if !matches!(r, Ok(Some(_))) {
            self.ep0.remove(&slot);
            let _ = self.command(0, TRB_DISABLE_SLOT << 10 | (slot as u32) << 24);
            wr64(phys_to_virt(self.dcbaa) + 8 * slot as u64, 0);
        }
        r
    }

    fn set_up(&mut self, slot: u8, p: &Place) -> KResult<Option<Kind>> {
        let input = page()?;
        let output = page()?;
        let ep0 = Ring::new()?;
        let packet0: u32 = match p.speed {
            2 => 8,   // low speed
            4 => 512, // super speed
            _ => 64,  // full / high speed
        };
        let iv = phys_to_virt(input);
        let zero_input = || {
            for b in 0..PAGE_SIZE as usize / 4 {
                // SAFETY: zero the input context page (ours) before reuse.
                unsafe { (iv as *mut u32).add(b).write_volatile(0) };
            }
        };
        wr(iv + 4, 0b11); // add slot + EP0 contexts
        let slot_ctx = iv + self.ctx;
        self.slot_ctx(slot_ctx, p, 1, None);
        let ep0_ctx = iv + 2 * self.ctx;
        wr(ep0_ctx + 4, 3 << 1 | 4 << 3 | packet0 << 16); // CErr 3, control EP
        wr64(ep0_ctx + 8, ep0.phys | 1);
        wr(ep0_ctx + 16, 8);
        self.ep0.insert(slot, ep0);
        wr64(phys_to_virt(self.dcbaa) + 8 * slot as u64, output);
        self.command(input, TRB_ADDRESS_DEVICE << 10 | (slot as u32) << 24)?;

        // The configuration descriptor (up to 512 bytes).
        let desc = self.control_in(slot, [0x80, 6, 0, 2, 0, 0, 0x00, 0x02], 512)?;
        let c = Config::parse(&desc);

        if c.hub {
            self.control(slot, [0, 9, c.value, 0, 0, 0, 0, 0], None)?;
            let usb3 = p.speed >= 4;
            let ty = if usb3 { 0x2A } else { 0x29 };
            let h = self.control_in(slot, [0xA0, 6, 0, ty, 0, 0, 16, 0], 16)?;
            let info = HubInfo {
                ports: h[2].min(15),
                usb3,
            };
            if usb3 {
                self.control(slot, [0x20, HUB_SET_DEPTH, p.depth, 0, 0, 0, 0, 0], None)?;
            }
            // Tell the controller it is a hub (slot context only).
            zero_input();
            wr(iv + 4, 1);
            self.slot_ctx(slot_ctx, p, 1, Some(&info));
            self.command(input, TRB_CONFIGURE_EP << 10 | (slot as u32) << 24)?;
            for port in 1..=info.ports {
                self.control(slot, [0x23, 3, HUB_PORT_POWER, 0, port, 0, 0, 0], None)?;
            }
            delay_ms((h[5] as u64 * 2).max(100)); // power on to power good
            self.devices.push(Device {
                slot,
                place: p.clone(),
                hub: Some(info),
                inputs: Vec::new(),
            });
            return Ok(Some(Kind::Hub));
        }

        if c.storage {
            let (Some(bin), Some(bout)) = (c.bulk_in, c.bulk_out) else {
                return Ok(None);
            };
            self.control(slot, [0, 9, c.value, 0, 0, 0, 0, 0], None)?;
            zero_input();
            let (in_dci, out_dci) = (bin.number * 2 + 1, bout.number * 2);
            let (in_ring, out_ring) = (Ring::new()?, Ring::new()?);
            wr(iv + 4, 1 | 1 << in_dci | 1 << out_dci);
            self.slot_ctx(slot_ctx, p, in_dci.max(out_dci) as u32, None);
            // Endpoint type 6 = bulk IN, 2 = bulk OUT; CErr 3.
            for (dci, ty, packet, ring) in [
                (in_dci, 6, bin.packet, &in_ring),
                (out_dci, 2, bout.packet, &out_ring),
            ] {
                let ep_ctx = iv + (dci as u64 + 1) * self.ctx;
                wr(ep_ctx + 4, 3 << 1 | ty << 3 | (packet as u32) << 16);
                wr64(ep_ctx + 8, ring.phys | 1);
                wr(ep_ctx + 16, 4096); // average TRB length
            }
            self.command(input, TRB_CONFIGURE_EP << 10 | (slot as u32) << 24)?;
            self.storage.push(Storage {
                slot,
                root: p.root,
                in_dci,
                out_dci,
                in_ring,
                out_ring,
                gone: false,
            });
            self.new_storage.push(self.storage.len() - 1);
            self.devices.push(Device {
                slot,
                place: p.clone(),
                hub: None,
                inputs: Vec::new(),
            });
            return Ok(Some(Kind::Storage));
        }

        if c.hids.is_empty() {
            return Ok(None);
        }
        self.control(slot, [0, 9, c.value, 0, 0, 0, 0, 0], None)?; // SET_CONFIGURATION
        let mut inputs = Vec::new();
        for h in &c.hids {
            let mut ask = |setup, len| match len {
                0 => self.control(slot, setup, None).map(|_| Vec::new()),
                _ => self.control_in(slot, setup, len),
            };
            match usb_hid::open(h, &mut ask) {
                Ok(Some(hid)) => inputs.push((
                    h.input,
                    Input {
                        dci: h.input.number * 2 + 1,
                        ring: Ring::new()?,
                        packet: h.input.packet.min(REPORT_BUF as u16),
                        hid,
                    },
                )),
                Ok(None) => {}
                // Another interface of it may do.
                Err(e) if c.hids.len() > 1 => {
                    crate::kprintln!("[usb] port {}: input {}: {:?}", p.name, h.number, e)
                }
                Err(e) => return Err(e),
            }
        }
        let Some(last) = inputs.iter().map(|(_, i)| i.dci).max() else {
            return Ok(None);
        };

        // Configure the interrupt-IN endpoints.
        zero_input();
        let all = inputs.iter().fold(1, |all, (_, i)| all | 1u32 << i.dci);
        wr(iv + 4, all);
        self.slot_ctx(slot_ctx, p, last as u32, None);
        for (e, i) in &inputs {
            let exp = if p.speed >= 3 {
                (e.interval.clamp(1, 16) - 1) as u32
            } else {
                (31 - ((e.interval.max(1) as u32) * 8).leading_zeros()).clamp(3, 10)
            };
            let packet = e.packet as u32;
            let ep_ctx = iv + (i.dci as u64 + 1) * self.ctx;
            wr(ep_ctx, exp << 16);
            wr(ep_ctx + 4, 3 << 1 | 7 << 3 | packet << 16); // interrupt IN
            wr64(ep_ctx + 8, i.ring.phys | 1);
            wr(ep_ctx + 16, packet | packet << 16);
        }
        self.command(input, TRB_CONFIGURE_EP << 10 | (slot as u32) << 24)?;

        let mut ready = Vec::new();
        for (_, mut i) in inputs {
            let reports = page()?;
            for n in 0..REPORTS_IN_FLIGHT {
                let at = reports + n as u64 * REPORT_BUF;
                i.ring
                    .push(at, i.packet as u32, TRB_NORMAL << 10 | 1 << 5 | 1 << 2);
            }
            wr(self.db + 4 * slot as u64, i.dci as u32);
            ready.push(i);
        }
        self.devices.push(Device {
            slot,
            place: p.clone(),
            hub: None,
            inputs: ready,
        });
        Ok(Some(Kind::Hid))
    }

    /// Enumerate the device at `p` and say what it is.
    fn attach(&mut self, p: &Place) {
        match self.enumerate(p) {
            Ok(Some(Kind::Storage)) => {
                crate::kprintln!("[usb] port {}: mass storage (bulk-only)", p.name)
            }
            Ok(Some(Kind::Hub)) => {
                let d = self.devices.last().and_then(|d| d.hub.as_ref());
                crate::kprintln!(
                    "[usb] port {}: hub, {} ports{}",
                    p.name,
                    d.map_or(0, |h| h.ports),
                    if d.is_some_and(|h| h.usb3) {
                        " (USB 3)"
                    } else {
                        ""
                    }
                );
            }
            Ok(Some(Kind::Hid)) => {
                for i in self.devices.last().iter().flat_map(|d| &d.inputs) {
                    crate::kprintln!("[usb] port {}: {}", p.name, i.hid.name());
                }
            }
            Ok(None) => crate::kprintln!("[usb] port {}: unsupported device", p.name),
            Err(e) => crate::kprintln!("[usb] port {}: enumeration failed {:?}", p.name, e),
        }
    }

    /// Forget the device at `p` and everything behind it (deepest first).
    fn detach(&mut self, p: &Place) {
        let mut gone: Vec<Device> = Vec::new();
        let mut i = 0;
        while i < self.devices.len() {
            if p.contains(&self.devices[i].place) {
                gone.push(self.devices.remove(i));
            } else {
                i += 1;
            }
        }
        gone.sort_by_key(|d| core::cmp::Reverse(d.place.depth));
        for d in gone {
            crate::kprintln!("[usb] port {}: disconnected", d.place.name);
            d.inputs.iter().for_each(|i| i.hid.gone());
            for s in self
                .storage
                .iter_mut()
                .filter(|s| s.slot == d.slot && !s.gone)
            {
                s.gone = true;
            }
            let _ = self.command(0, TRB_DISABLE_SLOT << 10 | (d.slot as u32) << 24);
            wr64(phys_to_virt(self.dcbaa) + 8 * d.slot as u64, 0);
            self.ep0.remove(&d.slot);
            // Its pages (contexts, rings, report buffers) are not given
            // back: the controller may still write to them until the slot
            // is disabled, and unplugging is rare. A known small leak.
        }
    }

    fn present(&self, p: &Place) -> bool {
        self.devices
            .iter()
            .any(|d| d.place.root == p.root && d.place.depth == p.depth && d.place.route == p.route)
    }

    /// Reset root port `port` and enumerate what is on it.
    fn attach_root(&mut self, port: u8) {
        let sc = self.op + 0x400 + 0x10 * (port as u64 - 1);
        // Reset the port (preserve RW bits, don't write 1 to RW1C/PED).
        wr(sc, (rd(sc) & !0x00FE_0002) | 1 << 4);
        let end = crate::time::now_us() + 500_000;
        while rd(sc) & 1 << 21 == 0 && crate::time::now_us() < end {
            core::hint::spin_loop();
        }
        wr(sc, (rd(sc) & !0x00FE_0002) | 1 << 21 | 1 << 17); // clear PRC, CSC
        if rd(sc) & 2 == 0 {
            return; // not enabled
        }
        let speed = (rd(sc) >> 10) & 0xF;
        self.attach(&Place::root(port, speed));
    }

    /// A root port reported a change: something plugged in or pulled out.
    fn root_changed(&mut self, port: u8) {
        let sc = self.op + 0x400 + 0x10 * (port as u64 - 1);
        let v = rd(sc);
        // Clear the change bits seen (RW1C), keeping the RW ones.
        wr(sc, (v & !0x00FE_0002) | (v & 0x00FE_0000));
        let p = Place::root(port, 0);
        let connected = v & 1 != 0;
        let had = self.present(&p);
        if had && (!connected || v & 1 << 17 != 0) {
            self.detach(&p);
        }
        if connected && (!had || v & 1 << 17 != 0) {
            delay_ms(100); // let the connection settle
            self.attach_root(port);
        }
    }

    /// Ask every hub about its ports; enumerate or forget what changed.
    fn poll_hubs(&mut self) {
        let mut i = 0;
        // Hubs found on the way are polled too (they come later in the list).
        while i < self.devices.len() {
            let d = &self.devices[i];
            i += 1;
            let Some(h) = &d.hub else {
                continue;
            };
            let (slot, place, ports, usb3) = (d.slot, d.place.clone(), h.ports, h.usb3);
            for port in 1..=ports {
                if let Err(e) = self.hub_port(slot, &place, usb3, port) {
                    if !self.devices.iter().any(|d| d.slot == slot) {
                        break; // the hub itself went away
                    }
                    let _ = e;
                }
            }
        }
    }

    fn port_status(&mut self, hub: u8, port: u8) -> KResult<(u16, u16)> {
        let s = self.control_in(hub, [0xA3, 0, 0, 0, port, 0, 4, 0], 4)?;
        Ok((
            u16::from_le_bytes([s[0], s[1]]),
            u16::from_le_bytes([s[2], s[3]]),
        ))
    }

    fn clear_port_feature(&mut self, hub: u8, port: u8, f: u8) -> KResult<()> {
        self.control(hub, [0x23, 1, f, 0, port, 0, 0, 0], None)
    }

    fn hub_port(&mut self, hub: u8, at: &Place, usb3: bool, port: u8) -> KResult<()> {
        let (status, change) = self.port_status(hub, port)?;
        if change & 1 == 0 {
            return Ok(());
        }
        self.clear_port_feature(hub, port, HUB_C_CONNECTION)?;
        let child = Place {
            root: at.root,
            route: at.route | (port.min(15) as u32) << (4 * at.depth as u32),
            depth: at.depth + 1,
            speed: 0,
            tt: at.tt,
            name: alloc::format!("{}.{}", at.name, port),
        };
        if self.present(&child) {
            self.detach(&child);
        }
        if status & 1 == 0 {
            return Ok(());
        }
        delay_ms(100); // let the connection settle
        self.control(hub, [0x23, 3, HUB_PORT_RESET, 0, port, 0, 0, 0], None)?;
        let end = crate::time::now_us() + 500_000;
        let (status, _) = loop {
            let (s, c) = self.port_status(hub, port)?;
            if c & 0x10 != 0 || crate::time::now_us() > end {
                break (s, c);
            }
            delay_ms(10);
        };
        self.clear_port_feature(hub, port, HUB_C_RESET)?;
        if usb3 {
            let _ = self.clear_port_feature(hub, port, HUB_C_BH_RESET);
        } else {
            let _ = self.clear_port_feature(hub, port, HUB_C_ENABLE);
        }
        if status & 2 == 0 {
            crate::kprintln!("[usb] port {}: not enabled after reset", child.name);
            return Ok(());
        }
        delay_ms(10); // reset recovery
        let speed = match (usb3, status & 0x200 != 0, status & 0x400 != 0) {
            (true, _, _) => 4,
            (false, true, _) => 2,
            (false, _, true) => 3,
            _ => 1,
        };
        let hub_speed = at.speed;
        let tt = if hub_speed == 3 && speed < 3 {
            (hub, port)
        } else {
            at.tt
        };
        self.attach(&Place { speed, tt, ..child });
        Ok(())
    }

    /// Everything `usbd` does each round besides reports: changed root
    /// ports, and hubs every [`HUB_POLL_US`].
    fn service(&mut self) {
        while let Some(port) = self.changed.pop() {
            self.root_changed(port);
        }
        let now = crate::time::now_us();
        if now >= self.next_hub_poll {
            self.next_hub_poll = now + HUB_POLL_US;
            self.poll_hubs();
        }
    }

    /// One bulk transfer of `len` bytes at physical `buf` (contiguous) on
    /// storage device `idx`; `input` = device to host. One TRB per page,
    /// chained, so no TRB crosses a 64 KiB boundary. It may take `limit`
    /// microseconds.
    pub fn bulk(
        &mut self,
        idx: usize,
        input: bool,
        buf: u64,
        len: usize,
        limit: u64,
    ) -> KResult<usize> {
        let st = self.storage.get_mut(idx).ok_or(Errno::Io)?;
        if st.gone {
            return Err(Errno::Io);
        }
        let (slot, dci) = (st.slot, if input { st.in_dci } else { st.out_dci });
        let root = Some(st.root);
        let ring = if input {
            &mut st.in_ring
        } else {
            &mut st.out_ring
        };
        let mut off = 0;
        let mut last_trb = 0;
        while off < len {
            let n = (PAGE_SIZE as usize - (buf as usize + off) % PAGE_SIZE as usize).min(len - off);
            let last = off + n == len;
            let flags = if last { 1 << 5 } else { 1 << 4 }; // IOC / chain
            last_trb = ring.push(buf + off as u64, n as u32, TRB_NORMAL << 10 | flags);
            off += n;
        }
        wr(self.db + 4 * slot as u64, dci as u32);
        // The event for *this* transfer's last TRB (as Linux matches it):
        // an older event for the same endpoint (a short packet, a transfer
        // that timed out) must not end the wait before the data is there.
        let mine = |p: u64, _: u32, c: u32| {
            (c >> 10) & 0x3F == EV_TRANSFER
                && (c >> 24) as u8 == slot
                && ((c >> 16) & 0x1F) as u8 == dci
                && p == last_trb
        };
        let (status, _) = self.wait_long(mine, limit, root)?;
        // Bytes not transferred (short packet): the caller must not read
        // stale buffer contents as data.
        let left = (status & 0xFF_FFFF) as usize;
        if left != 0 && left <= len {
            return Ok(len - left);
        }
        Ok(len)
    }

    /// Handle all pending events.
    fn poll(&mut self) {
        while let Some((p, status, control)) = self.next_event() {
            self.event(p, status, control);
        }
    }

    /// Handle one event that nobody is waiting for: a report, or a root
    /// port's change (dealt with later, in [`Hc::service`]).
    fn event(&mut self, p: u64, status: u32, control: u32) {
        match (control >> 10) & 0x3F {
            EV_PORT_STATUS => {
                let port = (p >> 24) as u8;
                if !self.changed.contains(&port) {
                    self.changed.push(port);
                }
                return;
            }
            EV_TRANSFER => {}
            _ => return,
        }
        let (slot, dci) = ((control >> 24) as u8, ((control >> 16) & 0x1F) as u8);
        let cc = status >> 24;
        let db = self.db;
        let Some(dev) = self.devices.iter_mut().find(|d| d.slot == slot) else {
            return;
        };
        let Some(input) = dev.inputs.iter_mut().find(|i| i.dci == dci) else {
            return;
        };
        let packet = input.packet;
        if cc != CC_SUCCESS && cc != CC_SHORT_PACKET {
            // Pulled out, most likely; the port change follows. Asking
            // again would only fail again.
            crate::kprintln!(
                "[usb] port {}: reports stopped (error {})",
                dev.place.name,
                cc
            );
            return;
        }
        // The report lives in the buffer this TRB pointed at.
        let trb = phys_to_virt(p);
        let buf = rd(trb) as u64 | (rd(trb + 4) as u64) << 32;
        let len = (packet as u32).saturating_sub(status & 0xFF_FFFF) as usize;
        let mut r = [0u8; REPORT_BUF as usize];
        for (i, b) in r.iter_mut().enumerate().take(len) {
            // SAFETY: report buffer inside our page.
            *b = unsafe { (phys_to_virt(buf) as *const u8).add(i).read_volatile() };
        }
        // Re-queue the same buffer for the next report.
        input
            .ring
            .push(buf, packet as u32, TRB_NORMAL << 10 | 1 << 5 | 1 << 2);
        wr(db + 4 * slot as u64, dci as u32);
        input.hid.report(&r[..len], &dev.place.name);
    }
}

fn init(dev: &pci::Device) -> KResult<()> {
    pci::enable_mmio(dev);
    let bar = pci::mem_bar(dev, 0).ok_or(Errno::Inval)?;
    let base = map_mmio(bar, 0x20000);
    let caplen = rd(base) & 0xFF;
    let (hcs1, hcs2, hcc1) = (rd(base + 4), rd(base + 8), rd(base + 0x10));
    let (dboff, rtsoff) = (
        (rd(base + 0x14) & !3) as u64,
        (rd(base + 0x18) & !0x1F) as u64,
    );
    let op = base + caplen as u64;

    // Take the controller from the firmware (legacy support capability).
    let mut x = ((hcc1 >> 16) << 2) as u64;
    while x != 0 {
        let c = rd(base + x);
        if c & 0xFF == 1 {
            wr(base + x, c | 1 << 24);
            for _ in 0..1_000_000 {
                if rd(base + x) & 1 << 16 == 0 {
                    break;
                }
            }
            wr(base + x + 4, 0); // no SMIs
        }
        let next = (c >> 8) & 0xFF;
        x = if next == 0 { 0 } else { x + (next << 2) as u64 };
    }

    // Stop and reset.
    wr(op, rd(op) & !1);
    for _ in 0..1_000_000 {
        if rd(op + 4) & 1 != 0 {
            break;
        }
    }
    wr(op, 1 << 1);
    for _ in 0..10_000_000 {
        if rd(op) & 1 << 1 == 0 && rd(op + 4) & 1 << 11 == 0 {
            break;
        }
    }
    let slots = (hcs1 & 0xFF).min(32);
    wr(op + 0x38, slots);
    let dcbaa = page()?;
    let scratch = ((hcs2 >> 21) & 0x1F) << 5 | (hcs2 >> 27);
    if scratch > 0 {
        let arr = page()?;
        for i in 0..scratch as u64 {
            wr64(phys_to_virt(arr) + 8 * i, page()?);
        }
        wr64(phys_to_virt(dcbaa), arr);
    }
    wr64(op + 0x30, dcbaa);
    let cmd = Ring::new()?;
    wr64(op + 0x18, cmd.phys | 1);
    let ev = page()?;
    let erst = page()?;
    wr64(phys_to_virt(erst), ev);
    wr(phys_to_virt(erst) + 8, RING_TRBS as u32);
    let ir0 = base + rtsoff + 0x20;
    wr(ir0 + 8, 1); // ERSTSZ
    wr64(ir0 + 0x18, ev);
    wr64(ir0 + 0x10, erst);
    wr(op, rd(op) | 1); // run
    let mut hc = Hc {
        op,
        db: base + dboff,
        ir0,
        ctx: if hcc1 & 1 << 2 != 0 { 64 } else { 32 },
        dcbaa,
        cmd,
        ev,
        ev_index: 0,
        ev_cycle: true,
        ep0: BTreeMap::new(),
        devices: Vec::new(),
        storage: Vec::new(),
        new_storage: Vec::new(),
        changed: Vec::new(),
        scratch: page()?,
        next_hub_poll: 0,
    };

    // Power the ports where software must (Port Power Control), then give
    // devices time to show up again after the controller's reset: real
    // ones take up to a few hundred milliseconds (QEMU none). Up to one
    // second; a little more once one port shows a device, for the others.
    let ports = (hcs1 >> 24).min(255) as u8;
    let portsc = |port: u8| hc.op + 0x400 + 0x10 * (port as u64 - 1);
    if hcc1 & 1 << 3 != 0 {
        for port in 1..=ports {
            let sc = portsc(port);
            if rd(sc) & 1 << 9 == 0 {
                wr(sc, (rd(sc) & !0x00FE_0002) | 1 << 9);
            }
        }
        delay_ms(20);
    }
    let end = crate::time::now_us() + 1_000_000;
    while crate::time::now_us() < end {
        if (1..=ports).any(|p| rd(portsc(p)) & 1 != 0) {
            delay_ms(200);
            break;
        }
        delay_ms(10);
    }

    crate::kprintln!(
        "[usb] xHCI {:04x}:{:04x}: {} ports, {} with a device",
        dev.vendor,
        dev.device,
        ports,
        (1..=ports).filter(|&p| rd(portsc(p)) & 1 != 0).count()
    );

    // What is plugged in now, behind hubs too (so `/disk` can be on a USB
    // drive behind one). Port changes seen meanwhile are about these.
    for port in 1..=ports {
        let sc = hc.op + 0x400 + 0x10 * (port as u64 - 1);
        if rd(sc) & 1 != 0 {
            hc.attach_root(port);
        }
    }
    hc.poll_hubs();
    hc.poll();
    hc.changed.clear();
    hc.next_hub_poll = crate::time::now_us() + HUB_POLL_US;
    if hc.devices.is_empty() {
        crate::kprintln!("[usb] xHCI ready, no supported devices");
    }
    *HC.lock() = Some(hc);
    Ok(())
}

/// Bring up the first xHCI controller (PCI class 0C:03:30): enumerate
/// devices and register USB disks. Runs before the scheduler, so `/disk`
/// can be on a USB drive; [`start`] begins polling afterwards.
pub fn probe(devs: &[pci::Device]) {
    let Some(d) = devs
        .iter()
        .find(|d| d.class == 0x0C && d.subclass == 0x03 && pci::read32(d, 8) >> 8 & 0xFF == 0x30)
    else {
        return;
    };
    switch_intel_ports(d);
    match init(d) {
        Ok(()) => register_new_storage(),
        Err(e) => crate::kprintln!("[usb] xHCI init failed {:?}", e),
    }
}

/// Intel 7, 8 and 9 Series chipsets (Panther Point, Lynx Point, Wildcat
/// Point) start with their USB ports wired to the older EHCI controllers,
/// where Sefar OS does not read drives; the system moves those it can to
/// xHCI, as Linux does: turn on SuperSpeed on every port that can have it
/// (USB3_PSSEN from USB3PRM), then hand the USB 2.0 side over (XUSB2PR
/// from XUSB2PRM). Without this the test laptop's USB sticks were unseen.
fn switch_intel_ports(d: &pci::Device) {
    const SWITCHABLE: [u16; 6] = [0x1e31, 0x8c31, 0x9c31, 0x9cb1, 0x8cb1, 0x8d31];
    if d.vendor != 0x8086 || !SWITCHABLE.contains(&d.device) {
        return;
    }
    let ss = pci::read32(d, 0xDC) & 0xF; // USB3PRM: ports that may switch
    pci::write32(d, 0xD8, ss); // USB3_PSSEN
    let hs = pci::read32(d, 0xD4) & 0x7FFF; // XUSB2PRM
    pci::write32(d, 0xD0, hs); // XUSB2PR
    crate::kprintln!(
        "[usb] Intel chipset: ports moved to xHCI (SuperSpeed {:#x}, USB 2.0 {:#x})",
        pci::read32(d, 0xD8) & 0xF,
        pci::read32(d, 0xD0) & 0x7FFF
    );
}

/// Whether storage device `idx` is still plugged in.
pub fn storage_present(idx: usize) -> bool {
    HC.lock()
        .as_ref()
        .and_then(|hc| hc.storage.get(idx))
        .is_some_and(|s| !s.gone)
}

/// Register the drives configured since the last call. Their set-up talks
/// to the drive through `HC`, so it is not held here.
fn register_new_storage() {
    let new = HC
        .lock()
        .as_mut()
        .map(|hc| core::mem::take(&mut hc.new_storage))
        .unwrap_or_default();
    for idx in new {
        super::usb_storage::register(idx);
    }
}

/// Start `usbd` (needs the scheduler): reports, plugging and unplugging.
pub fn start() {
    if HC.lock().is_none() {
        return;
    }
    crate::sched::spawn("usbd", || {
        loop {
            if let Some(hc) = HC.lock().as_mut() {
                hc.poll();
                hc.service();
            }
            register_new_storage();
            super::block::save_idle();
            crate::fs::sweep_removed();
            crate::sched::sleep_ticks(1);
        }
    });
}
