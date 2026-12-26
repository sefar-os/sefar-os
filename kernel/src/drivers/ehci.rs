// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! USB 2 host controllers (EHCI), for what is wired to them inside older
//! laptops: the keyboard and the trackpad. Drives and everything else on
//! them are left alone; ports that can be moved to the xHCI controller are
//! (`xhci::switch_intel_ports`), and are used there.
//!
//! Polled: a kernel thread for each controller looks every tick at the
//! reports that came. Control transfers run one at a time in a list of one
//! queue head, on only meanwhile. Interrupt endpoints, those of hubs too,
//! are asked every 8 ms, spread over the frames. What is behind hubs is
//! found by crates/usb-host, which also has the words of the queue heads;
//! a slower device is reached by split transactions.
//!
//! Written from Intel's EHCI specification 1.0. QEMU's controller does no
//! split transactions: that part can be tried on real computers only.

use crate::drivers::usb_hid::{self, Hid};
use crate::errno::{Errno, KResult};
use crate::memory::{PAGE_SIZE, phys_to_virt, pmm, vmm::map_mmio};
use crate::pci;
use crate::sync::Mutex;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use usb_host::Endpoint;
use usb_host::ehci::{self, ACTIVE, END, HALTED, Pid, QUEUE, TOGGLE, Target};
use usb_host::tree::{Bus, Event, Fault, Tree};

// Operational registers.
const USBCMD: u64 = 0;
const USBSTS: u64 = 4;
const USBINTR: u64 = 8;
const CTRLDSSEGMENT: u64 = 0x10;
const PERIODICLISTBASE: u64 = 0x14;
const ASYNCLISTADDR: u64 = 0x18;
const CONFIGFLAG: u64 = 0x40;
const PORTSC: u64 = 0x44;

const RUN: u32 = 1;
const RESET: u32 = 1 << 1;
const PERIODIC: u32 = 1 << 4;
const ASYNC: u32 = 1 << 5;
const STS_HALTED: u32 = 1 << 12;
const STS_ASYNC: u32 = 1 << 15;

/// Bits of a port that are cleared by writing 1.
const PORT_CHANGES: u32 = 1 << 1 | 1 << 3 | 1 << 5;
const PORT_ENABLED: u32 = 1 << 2;
const PORT_RESET: u32 = 1 << 8;
const PORT_POWER: u32 = 1 << 12;

/// An endpoint is asked every so many frames (1 ms each).
const EVERY: usize = 8;
/// Descriptors of an endpoint, and their buffers.
const IN_FLIGHT: usize = 8;
const BUFFER: u64 = 512;
/// In a page: the queue head first, then descriptors.
const TDS: u64 = 0x80;
const TD: u64 = 0x40;
const LOOK_US: u64 = 250_000;
/// Failures in a row before an endpoint is given up.
const GIVE_UP: u32 = 100;

fn rd(a: u64) -> u32 {
    // SAFETY: inside the mapped controller window or our DMA pages.
    unsafe { (a as *const u32).read_volatile() }
}
fn wr(a: u64, v: u32) {
    // SAFETY: as above.
    unsafe { (a as *mut u32).write_volatile(v) }
}

/// A zeroed page the controller can reach: its lists are below 4 GiB.
fn low_page() -> KResult<u64> {
    let p = pmm::alloc_contiguous(1).ok_or(Errno::NoMem)?;
    if p >> 32 != 0 {
        pmm::free_frame(p);
        return Err(Errno::NoMem);
    }
    Ok(p)
}

/// Wait until `done`, at most `us`.
fn until(us: u64, mut done: impl FnMut() -> bool) -> bool {
    let end = crate::time::now_us() + us;
    loop {
        if done() {
            return true;
        }
        if crate::time::now_us() >= end {
            return false;
        }
        core::hint::spin_loop();
    }
}

/// Write descriptor `td`: `bytes` to or from `buffer` (0: none), then `next`.
fn describe(td: u64, next: u32, token: u32, buffer: u64) {
    let v = phys_to_virt(td);
    wr(v, next);
    wr(v + 4, END);
    wr(v + 12, buffer as u32);
    // The token last: with it, the controller may begin.
    wr(v + 8, token);
}

/// Write a queue head that starts with descriptor `first`.
fn head(at: u64, link: u32, whom: [u32; 2], first: u32) {
    let v = phys_to_virt(at);
    for (i, w) in [link, whom[0], whom[1], 0, first, END, 0]
        .into_iter()
        .enumerate()
    {
        wr(v + 4 * i as u64, w);
    }
}

/// The controller itself, and one control transfer at a time.
struct Hw {
    op: u64,
    ports: u8,
    /// The 1024 frames, each the start of a chain of queue heads.
    frames: u64,
    /// The control queue head, its three descriptors and the setup packet.
    ctl: u64,
    data: u64,
}

impl Hw {
    fn set(&self, on: u32, off: u32) {
        wr(self.op + USBCMD, rd(self.op + USBCMD) & !off | on);
    }

    fn port(&self, port: u8) -> u64 {
        self.op + PORTSC + 4 * (port as u64 - 1)
    }

    /// Change a port without clearing what it has to say.
    fn set_port(&self, port: u8, on: u32, off: u32) {
        let p = self.port(port);
        wr(p, rd(p) & !(PORT_CHANGES | off) | on);
    }
}

impl Bus for Hw {
    fn control(&mut self, to: &Target, setup: [u8; 8], len: u16) -> Result<Vec<u8>, Fault> {
        let len = len.min(PAGE_SIZE as u16);
        let td = |n: u64| self.ctl + TDS + n * TD;
        let packet = self.ctl + TDS + 3 * TD;
        let v = phys_to_virt(packet);
        wr(
            v,
            u32::from_le_bytes([setup[0], setup[1], setup[2], setup[3]]),
        );
        wr(
            v + 4,
            u32::from_le_bytes([setup[4], setup[5], setup[6], setup[7]]),
        );
        let after = if len == 0 { td(2) } else { td(1) };
        let start = ehci::token(Pid::Setup, 8, false);
        describe(td(0), after as u32, start, packet);
        if len > 0 {
            let t = ehci::token(Pid::In, len, true);
            describe(td(1), td(2) as u32, t, self.data);
        }
        // The answer to the whole goes the other way than the data.
        let other = if len > 0 { Pid::Out } else { Pid::In };
        describe(td(2), END, ehci::token(other, 0, true), 0);
        head(
            self.ctl,
            self.ctl as u32 | QUEUE,
            ehci::control(to),
            td(0) as u32,
        );

        wr(self.op + ASYNCLISTADDR, self.ctl as u32);
        self.set(ASYNC, 0);
        let overlay = phys_to_virt(self.ctl) + 24;
        let last = phys_to_virt(td(2)) + 8;
        let ended = until(1_000_000, || {
            rd(last) & ACTIVE == 0 || rd(overlay) & HALTED != 0
        });
        let done = rd(last) & (ACTIVE | HALTED) == 0;
        self.set(0, ASYNC);
        // Only then are the lists ours again.
        let off = until(100_000, || rd(self.op + USBSTS) & STS_ASYNC == 0);
        if !ended || !off {
            return Err(Fault::Silent);
        }
        if !done {
            return Err(Fault::Refused);
        }
        if len == 0 {
            return Ok(Vec::new());
        }
        let n = len as usize - ehci::left(rd(phys_to_virt(td(1)) + 8)).min(len as usize);
        // SAFETY: our page, which the controller no longer writes.
        let got = unsafe { core::slice::from_raw_parts(phys_to_virt(self.data) as *const u8, n) };
        Ok(got.to_vec())
    }

    fn delay_ms(&mut self, ms: u64) {
        crate::time::sleep_ms(ms + 10); // the first tick may be at once
    }

    fn roots(&self) -> u8 {
        self.ports
    }

    fn root(&mut self, port: u8) -> (bool, bool) {
        let s = rd(self.port(port));
        if s & PORT_CHANGES != 0 {
            self.set_port(port, s & PORT_CHANGES, 0);
        }
        (s & 1 != 0, s & 1 << 1 != 0)
    }

    fn reset_root(&mut self, port: u8) -> bool {
        self.set_port(port, PORT_RESET, PORT_ENABLED);
        self.delay_ms(50);
        self.set_port(port, 0, PORT_RESET);
        let p = self.port(port);
        let over = until(10_000, || rd(p) & PORT_RESET == 0);
        self.delay_ms(10);
        // Not enabled: slower than this controller speaks.
        over && rd(p) & PORT_ENABLED != 0
    }
}

enum From {
    Hub,
    Hid(Hid),
}

/// An interrupt endpoint that is asked all the time.
struct Input {
    target: Target,
    endpoint: u8,
    /// Its queue head and descriptors, and their buffers.
    queue: u64,
    data: u64,
    packet: u16,
    next: usize,
    /// Which of the chains it is in.
    chain: usize,
    failures: u32,
    name: String,
    from: From,
}

impl Input {
    fn td(&self, n: usize) -> u64 {
        self.queue + TDS + n as u64 * TD
    }

    /// Give descriptor `n` to the controller.
    fn ask(&self, n: usize) {
        describe(
            self.td(n),
            self.td((n + 1) % IN_FLIGHT) as u32,
            ehci::token(Pid::In, self.packet, false),
            self.data + n as u64 * BUFFER,
        );
    }

    /// The next report, if one came.
    fn report(&mut self, buf: &mut [u8; BUFFER as usize]) -> Option<usize> {
        let token = rd(phys_to_virt(self.td(self.next)) + 8);
        if token & (ACTIVE | HALTED) != 0 {
            return None;
        }
        let len = (self.packet as usize).saturating_sub(ehci::left(token));
        let from = phys_to_virt(self.data + self.next as u64 * BUFFER) as *const u8;
        for (i, b) in buf.iter_mut().enumerate().take(len) {
            // SAFETY: this descriptor's buffer, which is ours until `ask`.
            *b = unsafe { from.add(i).read_volatile() };
        }
        self.ask(self.next);
        self.next = (self.next + 1) % IN_FLIGHT;
        self.failures = 0;
        Some(len)
    }

    /// The controller stops at an error it could not mend by trying again.
    /// Go on from the same descriptor. False: no more.
    fn mend(&mut self, hw: &mut Hw) -> bool {
        let v = phys_to_virt(self.queue);
        let token = rd(v + 24);
        if token & HALTED == 0 {
            return true;
        }
        self.failures += 1;
        if self.failures == 1 || self.failures == GIVE_UP {
            crate::kprintln!(
                "[usb] port {}: reports stopped ({token:#010x}){}",
                self.name,
                if self.failures == 1 { "" } else { ", given up" }
            );
        }
        if self.failures >= GIVE_UP {
            return false;
        }
        let mut toggle = token & TOGGLE;
        if token & ehci::ERRORS == 0 {
            // It refused: its endpoint starts anew, and so does the toggle.
            let halt = [2, 1, 0, 0, self.endpoint | 0x80, 0, 0, 0];
            let _ = hw.control(&self.target, halt, 0);
            toggle = 0;
        }
        self.ask(self.next);
        wr(v + 16, self.td(self.next) as u32);
        wr(v + 20, END);
        wr(v + 24, toggle);
        true
    }
}

struct Ehci {
    name: String,
    hw: Hw,
    tree: Tree,
    inputs: Vec<Input>,
}

impl Ehci {
    /// Ask endpoint `e` of `target` for reports from now on.
    fn listen(&mut self, target: Target, e: Endpoint, name: &str, from: From) -> KResult<()> {
        let (queue, data) = (low_page()?, low_page()?);
        let used = |c: &usize| self.inputs.iter().filter(|i| i.chain == *c).count();
        let chain = (0..EVERY).min_by_key(used).unwrap_or(0);
        let input = Input {
            target,
            endpoint: e.number,
            queue,
            data,
            packet: e.packet.min(BUFFER as u16),
            next: 0,
            chain,
            failures: 0,
            name: name.into(),
            from,
        };
        (0..IN_FLIGHT).for_each(|n| input.ask(n));
        let old = rd(phys_to_virt(self.hw.frames) + 4 * chain as u64);
        let whom = ehci::interrupt(&target, e.number, e.packet);
        head(queue, old, whom, input.td(0) as u32);
        self.start_chain(chain, queue as u32 | QUEUE);
        self.hw.set(PERIODIC, 0);
        self.inputs.push(input);
        Ok(())
    }

    fn start_chain(&self, chain: usize, first: u32) {
        let v = phys_to_virt(self.hw.frames);
        for f in (chain..1024).step_by(EVERY) {
            wr(v + 4 * f as u64, first);
        }
    }

    /// Stop asking everything at `address`.
    fn forget(&mut self, address: u8) {
        while let Some(i) = self.inputs.iter().position(|i| i.target.address == address) {
            let gone = self.inputs.remove(i);
            if let From::Hid(h) = &gone.from {
                h.gone();
            }
            // Out of its chain: whoever leads to it leads past it.
            let after = rd(phys_to_virt(gone.queue));
            let me = gone.queue as u32 | QUEUE;
            if rd(phys_to_virt(self.hw.frames) + 4 * gone.chain as u64) == me {
                self.start_chain(gone.chain, after);
            }
            for q in self.inputs.iter().map(|i| phys_to_virt(i.queue)) {
                if rd(q) == me {
                    wr(q, after);
                }
            }
            // The controller may be in it until the frame is over.
            self.hw.delay_ms(10);
            pmm::free_frame(gone.queue);
            pmm::free_frame(gone.data);
        }
    }

    fn handle(&mut self, events: Vec<Event>) {
        for e in events {
            match e {
                Event::Gone { address, name } => {
                    crate::kprintln!("[usb] port {}{}: disconnected", self.name, name);
                    self.forget(address);
                }
                Event::Failed { name, why } => {
                    crate::kprintln!("[usb] port {}{}: not usable ({:?})", self.name, name, why)
                }
                Event::Hub {
                    target,
                    input,
                    ports,
                    name,
                } => {
                    let name = format!("{}{}", self.name, name);
                    crate::kprintln!("[usb] port {}: hub, {} ports", name, ports);
                    if let Some(e) = input {
                        let _ = self.listen(target, e, &name, From::Hub);
                    }
                }
                Event::Device {
                    target,
                    config,
                    name,
                } => {
                    let name = format!("{}{}", self.name, name);
                    if let Err(e) = self.open(target, &config, &name) {
                        crate::kprintln!("[usb] port {}: not usable ({:?})", name, e);
                    }
                }
            }
        }
    }

    fn open(&mut self, t: Target, c: &usb_host::Config, name: &str) -> KResult<()> {
        let mut heard = false;
        if !c.hids.is_empty() {
            self.ask(&t, [0, 9, c.value, 0, 0, 0, 0, 0], 0)?;
        }
        for h in &c.hids {
            match usb_hid::open(h, &mut |setup, len| self.ask(&t, setup, len)) {
                Ok(Some(hid)) => {
                    crate::kprintln!("[usb] port {}: {}", name, hid.name());
                    self.listen(t, h.input, name, From::Hid(hid))?;
                    heard = true;
                }
                Ok(None) => {}
                Err(e) => crate::kprintln!("[usb] port {}: input {}: {:?}", name, h.number, e),
            }
        }
        if !heard {
            crate::kprintln!("[usb] port {}: unsupported device", name);
        }
        Ok(())
    }

    fn ask(&mut self, t: &Target, setup: [u8; 8], len: u16) -> KResult<Vec<u8>> {
        self.hw.control(t, setup, len).map_err(|_| Errno::Io)
    }

    /// What came since the last look.
    fn poll(&mut self) {
        let mut buf = [0u8; BUFFER as usize];
        let mut hubs = Vec::new();
        for i in &mut self.inputs {
            if i.failures >= GIVE_UP {
                continue;
            }
            while let Some(len) = i.report(&mut buf) {
                match &mut i.from {
                    From::Hid(h) => h.report(&buf[..len], &i.name),
                    From::Hub => hubs.push(i.target.address),
                }
            }
            i.mend(&mut self.hw);
        }
        hubs.dedup();
        for address in hubs {
            let e = self.tree.hub_changed(&mut self.hw, address);
            self.handle(e);
        }
    }

    fn run(mut self) {
        let mut look = 0;
        loop {
            let now = crate::time::now_us();
            if now >= look {
                look = now + LOOK_US;
                let e = self.tree.look(&mut self.hw);
                self.handle(e);
            }
            self.poll();
            crate::time::sleep_ms(10);
        }
    }
}

static FOUND: Mutex<Vec<Ehci>> = Mutex::new(Vec::new());

/// Take every EHCI controller (PCI class 0C:03:20) from the firmware; one it
/// left running writes to memory that is the system's now. Then make it
/// ready; what is plugged in is looked for by [`start`].
pub fn probe(devs: &[pci::Device]) {
    for d in devs
        .iter()
        .filter(|d| d.class == 0x0C && d.subclass == 0x03 && pci::read32(d, 8) >> 8 & 0xFF == 0x20)
    {
        let Some((base, op)) = take(d) else { continue };
        match init(d, base, op) {
            Ok(e) => FOUND.lock().push(e),
            Err(e) => crate::kprintln!("[usb] EHCI init failed {:?}", e),
        }
    }
}

/// Needs the scheduler.
pub fn start() {
    for e in core::mem::take(&mut *FOUND.lock()) {
        crate::sched::spawn("ehcid", move || e.run());
    }
}

/// Take a controller from the firmware and halt it: its registers, and the
/// operational ones. One the firmware left running (it started the system from a USB drive through
/// it) keeps reading its schedules and writing transfer data into memory
/// that is now the system's: on the test laptop, sectors read from the USB
/// drive came back with bytes that changed on every start.
fn take(d: &pci::Device) -> Option<(u64, u64)> {
    let bar = pci::mem_bar(d, 0)?;
    pci::enable_mmio(d);
    let base = map_mmio(bar, 0x1000);
    let op = base + (rd(base) & 0xFF) as u64;
    // Extended capabilities in PCI config space: legacy support (id 1).
    let mut off = (rd(base + 8) >> 8 & 0xFF) as u8;
    let mut count = 64;
    while off >= 0x40 && count > 0 {
        count -= 1;
        let cap = pci::read32(d, off);
        if cap & 0xFF == 1 {
            const BIOS_OWNED: u32 = 1 << 16;
            const OS_OWNED: u32 = 1 << 24;
            if cap & BIOS_OWNED != 0 {
                pci::write32(d, off, cap | OS_OWNED);
                if !until(1_000_000, || pci::read32(d, off) & BIOS_OWNED == 0) {
                    crate::kprintln!(
                        "[usb] EHCI {:02x}:{:02x}.{}: firmware kept it; forcing",
                        d.bus,
                        d.dev,
                        d.func
                    );
                    pci::write32(d, off, pci::read32(d, off) & !BIOS_OWNED);
                }
            }
            pci::write32(d, off + 4, 0); // no SMIs from it
        }
        off = (cap >> 8 & 0xFF) as u8;
    }
    // Halt it and turn its interrupts off, whatever the handoff did.
    let was_running = rd(op + USBSTS) & STS_HALTED == 0;
    if was_running {
        wr(op + USBCMD, rd(op + USBCMD) & !RUN);
        until(20_000, || {
            wr(op + USBSTS, 0x3F);
            rd(op + USBSTS) & STS_HALTED != 0
        });
    }
    wr(op + USBINTR, 0);
    wr(op + USBSTS, 0x3F);
    crate::kprintln!(
        "[usb] EHCI {:02x}:{:02x}.{}: {}",
        d.bus,
        d.dev,
        d.func,
        if was_running {
            "was running (left by the firmware); halted"
        } else {
            "halted"
        }
    );
    Some((base, op))
}

/// Reset the controller and give it empty lists.
fn init(d: &pci::Device, base: u64, op: u64) -> KResult<Ehci> {
    let hcs = rd(base + 4);
    wr(op + USBCMD, RESET);
    if !until(250_000, || rd(op + USBCMD) & RESET == 0) {
        return Err(Errno::Io);
    }
    let hw = Hw {
        op,
        ports: (hcs & 0xF) as u8,
        frames: low_page()?,
        ctl: low_page()?,
        data: low_page()?,
    };
    for f in 0..1024 {
        wr(phys_to_virt(hw.frames) + 4 * f, END);
    }
    if rd(base + 8) & 1 != 0 {
        wr(op + CTRLDSSEGMENT, 0);
    }
    wr(op + USBINTR, 0);
    wr(op + PERIODICLISTBASE, hw.frames as u32);
    wr(op + ASYNCLISTADDR, hw.ctl as u32);
    hw.set(RUN, 0);
    wr(op + CONFIGFLAG, 1); // its ports are its own, not an older one's
    if hcs & 1 << 4 != 0 {
        (1..=hw.ports).for_each(|p| hw.set_port(p, PORT_POWER, 0));
    }
    let name = format!("{:02x}.{}-", d.dev, d.func);
    crate::kprintln!(
        "[usb] EHCI {:04x}:{:04x}: {} ports, named {}1 and up",
        d.vendor,
        d.device,
        hw.ports,
        name
    );
    Ok(Ehci {
        name,
        hw,
        tree: Tree::default(),
        inputs: Vec::new(),
    })
}
