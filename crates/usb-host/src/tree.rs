// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! What is plugged in, behind hubs too, for a controller that leaves
//! addresses to its driver (EHCI does; xHCI hands them out itself).

use crate::ehci::{Speed, Target};
use crate::{Config, Endpoint};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// How fast a device is, and whose translator reaches it (`Target`).
type Way = (Speed, (u8, u8));

/// Why a transfer did not happen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The device refused, or the line failed.
    Refused,
    Silent,
    /// An answer too short, or no address left.
    Bad,
}

/// What the driver of a controller does for the tree.
pub trait Bus {
    /// A control transfer; `len` bytes come back at most (0: nothing does).
    fn control(&mut self, to: &Target, setup: [u8; 8], len: u16) -> Result<Vec<u8>, Fault>;
    fn delay_ms(&mut self, ms: u64);
    fn roots(&self) -> u8;
    /// (something is plugged in, that changed since the last question)
    fn root(&mut self, port: u8) -> (bool, bool);
    /// Reset what is there. True: a high-speed device, ready for address 0.
    fn reset_root(&mut self, port: u8) -> bool;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// Its input tells of changed ports: give them to [`Tree::hub_changed`].
    Hub {
        target: Target,
        input: Option<Endpoint>,
        ports: u8,
        name: String,
    },
    /// With its address, but not configured yet.
    Device {
        target: Target,
        config: Config,
        name: String,
    },
    Failed {
        name: String,
        why: Fault,
    },
    Gone {
        address: u8,
        name: String,
    },
}

struct Node {
    target: Target,
    /// The hub's address (0: the controller itself) and the port there.
    at: (u8, u8),
    depth: u8,
    /// The ports of a hub, else 0.
    ports: u8,
    name: String,
}

#[derive(Default)]
pub struct Tree {
    nodes: Vec<Node>,
    /// Where something is that could not be used: left alone until it is
    /// pulled out.
    failed: Vec<(u8, u8)>,
}

// Requests to a hub's port, and what it says (USB 2.0, 11.24.2).
const RESET: u8 = 4;
const POWER: u8 = 8;
const C_CONNECTION: u8 = 16;
const C_RESET: u8 = 20;
const CONNECTED: u16 = 1;
const ENABLED: u16 = 1 << 1;
const LOW: u16 = 1 << 9;
const HIGH: u16 = 1 << 10;
/// Hubs one behind the other (USB 2.0 allows five).
const DEEPEST: u8 = 5;
const TRIES: u32 = 3;

impl Tree {
    /// Look at the controller's own ports.
    pub fn look(&mut self, bus: &mut dyn Bus) -> Vec<Event> {
        let mut out = Vec::new();
        for port in 1..=bus.roots() {
            let (there, changed) = bus.root(port);
            let at = (0, port);
            if changed || !there {
                self.remove(at, &mut out);
            }
            if !there || self.known(at) {
                continue;
            }
            let name = format!("{port}");
            let mut reset = |bus: &mut dyn Bus| {
                if bus.reset_root(port) {
                    Ok((Speed::High, (0, 0)))
                } else {
                    Err(Fault::Refused)
                }
            };
            self.attach(bus, at, 0, name, &mut reset, &mut out);
        }
        out
    }

    /// Hub `address` said that a port of its changed.
    pub fn hub_changed(&mut self, bus: &mut dyn Bus, address: u8) -> Vec<Event> {
        let mut out = Vec::new();
        self.look_at_hub(bus, address, &mut out);
        out
    }

    fn known(&self, at: (u8, u8)) -> bool {
        self.failed.contains(&at) || self.nodes.iter().any(|n| n.at == at)
    }

    fn look_at_hub(&mut self, bus: &mut dyn Bus, address: u8, out: &mut Vec<Event>) {
        let hub = |t: &Tree| {
            let n = t.nodes.iter().find(|n| n.target.address == address)?;
            Some((n.target, n.ports, n.depth, n.name.clone()))
        };
        let Some((target, ports, depth, name)) = hub(self) else {
            return;
        };
        for port in 1..=ports {
            let at = (address, port);
            let Ok((status, change)) = port_status(bus, &target, port) else {
                continue; // pulled out itself, most likely: the one before says so
            };
            // Said once, all of it: a hub repeats what is not cleared.
            for bit in (0..5).filter(|b| change & 1 << b != 0) {
                let _ = clear(bus, &target, port, C_CONNECTION + bit);
            }
            let there = status & CONNECTED != 0;
            if change & 1 != 0 || !there {
                self.remove(at, out);
            }
            if !there || self.known(at) {
                continue;
            }
            bus.delay_ms(100); // until the contacts are at rest
            let mut reset = |bus: &mut dyn Bus| reset_port(bus, &target, port);
            let name = format!("{name}.{port}");
            self.attach(bus, at, depth + 1, name, &mut reset, out);
        }
    }

    /// Forget what is at `at`, and behind it.
    fn remove(&mut self, at: (u8, u8), out: &mut Vec<Event>) {
        self.failed.retain(|f| *f != at);
        let Some(i) = self.nodes.iter().position(|n| n.at == at) else {
            return;
        };
        let n = self.nodes.remove(i);
        let address = n.target.address;
        for port in 1..=n.ports {
            self.remove((address, port), out);
        }
        out.push(Event::Gone {
            address,
            name: n.name,
        });
    }

    /// Bring up what is at `at`; `reset` makes it listen to address 0.
    fn attach(
        &mut self,
        bus: &mut dyn Bus,
        at: (u8, u8),
        depth: u8,
        name: String,
        reset: &mut dyn FnMut(&mut dyn Bus) -> Result<Way, Fault>,
        out: &mut Vec<Event>,
    ) {
        let mut r = Err(Fault::Bad);
        let free = |a: &u8| self.nodes.iter().all(|n| n.target.address != *a);
        if let Some(address) = (1..=127).find(free) {
            for _ in 0..TRIES {
                r = reset(bus).and_then(|(speed, tt)| introduce(bus, address, speed, tt));
                if r.is_ok() {
                    break;
                }
                bus.delay_ms(50);
            }
        }
        let (target, config) = match r {
            Ok(d) => d,
            Err(why) => {
                self.failed.push(at);
                return out.push(Event::Failed { name, why });
            }
        };
        let mut ports = 0;
        if config.hub {
            match power_hub(bus, &target, config.value) {
                Ok(n) if depth < DEEPEST => ports = n,
                Ok(_) => {}
                Err(why) => {
                    self.failed.push(at);
                    return out.push(Event::Failed { name, why });
                }
            }
        }
        self.nodes.push(Node {
            target,
            at,
            depth,
            ports,
            name: name.clone(),
        });
        if !config.hub {
            return out.push(Event::Device {
                target,
                config,
                name,
            });
        }
        out.push(Event::Hub {
            target,
            input: config.hub_input,
            ports,
            name,
        });
        self.look_at_hub(bus, target.address, out);
    }
}

/// Give the device at address 0 its address, and hear what it is.
fn introduce(
    bus: &mut dyn Bus,
    address: u8,
    speed: Speed,
    translator: (u8, u8),
) -> Result<(Target, Config), Fault> {
    let mut t = Target {
        address: 0,
        speed,
        packet: if speed == Speed::High { 64 } else { 8 },
        translator,
    };
    // The first 8 bytes are one packet whatever its size, and say it.
    let d = bus.control(&t, [0x80, 6, 0, 1, 0, 0, 8, 0], 8)?;
    if d.len() < 8 || d[1] != 1 {
        return Err(Fault::Bad);
    }
    t.packet = match d[7] {
        n @ (8 | 16 | 32 | 64) => n as u16,
        _ => return Err(Fault::Bad),
    };
    bus.control(&t, [0, 5, address, 0, 0, 0, 0, 0], 0)?;
    t.address = address;
    bus.delay_ms(10);
    let head = bus.control(&t, [0x80, 6, 0, 2, 0, 0, 9, 0], 9)?;
    if head.len() < 9 || head[1] != 2 {
        return Err(Fault::Bad);
    }
    let total = u16::from_le_bytes([head[2], head[3]]).clamp(9, 1024);
    let [l0, l1] = total.to_le_bytes();
    let all = bus.control(&t, [0x80, 6, 0, 2, 0, 0, l0, l1], total)?;
    Ok((t, Config::parse(&all)))
}

/// Configure a hub and give its ports power; how many there are.
fn power_hub(bus: &mut dyn Bus, t: &Target, value: u8) -> Result<u8, Fault> {
    bus.control(t, [0, 9, value, 0, 0, 0, 0, 0], 0)?;
    let h = bus.control(t, [0xA0, 6, 0, 0x29, 0, 0, 16, 0], 16)?;
    if h.len() < 7 {
        return Err(Fault::Bad);
    }
    let ports = h[2].min(15);
    for port in 1..=ports {
        bus.control(t, [0x23, 3, POWER, 0, port, 0, 0, 0], 0)?;
    }
    bus.delay_ms((h[5] as u64 * 2).max(100)); // power on to power good
    Ok(ports)
}

fn port_status(bus: &mut dyn Bus, hub: &Target, port: u8) -> Result<(u16, u16), Fault> {
    let s = bus.control(hub, [0xA3, 0, 0, 0, port, 0, 4, 0], 4)?;
    let [a, b, c, d] = s[..] else {
        return Err(Fault::Bad);
    };
    Ok((u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d])))
}

fn clear(bus: &mut dyn Bus, hub: &Target, port: u8, what: u8) -> Result<(), Fault> {
    bus.control(hub, [0x23, 1, what, 0, port, 0, 0, 0], 0)?;
    Ok(())
}

/// Reset the device on a hub's port: how fast it is, and whose translator
/// reaches it.
fn reset_port(bus: &mut dyn Bus, hub: &Target, port: u8) -> Result<Way, Fault> {
    bus.control(hub, [0x23, 3, RESET, 0, port, 0, 0, 0], 0)?;
    let mut status = 0;
    for _ in 0..50 {
        bus.delay_ms(10);
        let (now, change) = port_status(bus, hub, port)?;
        status = now;
        if change & 1 << 4 != 0 {
            break;
        }
    }
    clear(bus, hub, port, C_RESET)?;
    if status & CONNECTED == 0 || status & ENABLED == 0 {
        return Err(Fault::Refused);
    }
    bus.delay_ms(10); // it may take so long to recover
    let speed = match status {
        s if s & HIGH != 0 => Speed::High,
        s if s & LOW != 0 => Speed::Low,
        _ => Speed::Full,
    };
    Ok((
        speed,
        match speed {
            Speed::High => (0, 0),
            _ if hub.speed == Speed::High => (hub.address, port),
            _ => hub.translator,
        },
    ))
}
