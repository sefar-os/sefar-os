// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

use crate::ehci::{self, Pid, Speed, Target};
use crate::tree::{Bus, Event, Fault, Tree};
use crate::{Config, Endpoint};

/// A made-up device: what it says, and for a hub what is on its ports.
#[derive(Clone)]
struct Dev {
    speed: Speed,
    packet0: u8,
    config: Vec<u8>,
    ports: Vec<Option<Dev>>,
    address: u8,
    configured: bool,
    /// Per port: power, enabled, connection changed, reset changed.
    state: Vec<(bool, bool, bool, bool)>,
    /// Control transfers it still answers with an error.
    faults: u32,
}

fn dev(speed: Speed, packet0: u8, config: Vec<u8>, ports: Vec<Option<Dev>>) -> Dev {
    let state = ports
        .iter()
        .map(|p| (false, false, p.is_some(), false))
        .collect();
    Dev {
        speed,
        packet0,
        config,
        ports,
        address: 0xFF, // hears nothing before a reset
        configured: false,
        state,
        faults: 0,
    }
}

fn config(parts: &[&[u8]]) -> Vec<u8> {
    let mut d = vec![9, 2, 0, 0, 1, 1, 0, 0xA0, 50];
    parts.iter().for_each(|p| d.extend_from_slice(p));
    let n = d.len() as u16;
    d[2..4].copy_from_slice(&n.to_le_bytes());
    d
}

fn hub(speed: Speed, ports: Vec<Option<Dev>>) -> Dev {
    let c = config(&[&[9, 4, 0, 0, 1, 9, 0, 0, 0], &[7, 5, 0x81, 3, 1, 0, 12]]);
    dev(speed, 64, c, ports)
}

/// Like the keyboard and trackpad inside a laptop: a boot keyboard, the
/// trackpad's own way of speaking, a boot mouse.
fn laptop() -> Vec<u8> {
    let hid = |len: u8| [9, 0x21, 0x11, 1, 0, 1, 0x22, len, 0];
    config(&[
        &[9, 4, 0, 0, 1, 3, 1, 1, 0],
        &hid(156),
        &[7, 5, 0x83, 3, 10, 0, 8],
        &[9, 4, 1, 0, 1, 3, 0, 0, 0],
        &hid(27),
        &[7, 5, 0x81, 3, 64, 0, 2],
        &[9, 4, 2, 0, 1, 3, 1, 2, 0],
        &hid(52),
        &[7, 5, 0x84, 3, 8, 0, 8],
    ])
}

struct Fake {
    roots: Vec<Option<Dev>>,
    changed: Vec<bool>,
    ms: u64,
}

impl Fake {
    fn new(roots: Vec<Option<Dev>>) -> Fake {
        let changed = roots.iter().map(Option::is_some).collect();
        Fake {
            roots,
            changed,
            ms: 0,
        }
    }
}

/// The device that hears `t`, if the way to it is the right one.
fn find<'a>(d: &'a mut Dev, t: &Target, tt: (u8, u8)) -> Option<&'a mut Dev> {
    if d.address == t.address {
        assert_eq!(
            (t.speed, t.translator),
            (d.speed, tt),
            "wrong way to {}",
            t.address
        );
        return Some(d);
    }
    let (me, fast) = (d.address, d.speed == Speed::High);
    for (i, p) in d.ports.iter_mut().enumerate() {
        let (_, true, ..) = d.state[i] else { continue };
        let Some(p) = p else { continue };
        let tt = match p.speed {
            Speed::High => (0, 0),
            _ if fast => (me, i as u8 + 1),
            _ => tt,
        };
        if let Some(f) = find(p, t, tt) {
            return Some(f);
        }
    }
    None
}

fn listens_at_0(d: &Dev) -> usize {
    (d.address == 0) as usize + d.ports.iter().flatten().map(listens_at_0).sum::<usize>()
}

impl Bus for Fake {
    fn control(&mut self, to: &Target, s: [u8; 8], len: u16) -> Result<Vec<u8>, Fault> {
        assert_eq!(u16::from_le_bytes([s[6], s[7]]), len);
        assert!(self.roots.iter().flatten().map(listens_at_0).sum::<usize>() <= 1);
        let d = self
            .roots
            .iter_mut()
            .flatten()
            .find_map(|d| find(d, to, (0, 0)))
            .ok_or(Fault::Silent)?;
        if d.faults > 0 {
            d.faults -= 1;
            return Err(Fault::Refused);
        }
        if to.address != 0 {
            assert_eq!(to.packet, d.packet0 as u16);
        }
        let port = (s[4] as usize).wrapping_sub(1);
        let mut out = match (s[0], s[1], s[3]) {
            (0x80, 6, 1) => vec![18, 1, 0, 2, 0, 0, 0, d.packet0, 0xAC, 5],
            (0x80, 6, 2) => d.config.clone(),
            (0, 5, _) => {
                d.address = s[2];
                vec![]
            }
            (0, 9, _) => {
                assert_eq!(s[2], d.config[5]);
                d.configured = true;
                vec![]
            }
            (0xA0, 6, 0x29) => vec![9, 0x29, d.ports.len() as u8, 0, 0, 50, 0, 0, 0xFF],
            (0x23, 3, _) if d.configured => {
                match s[2] {
                    8 => d.state[port].0 = true,
                    4 => {
                        assert!(d.state[port].0, "reset without power");
                        d.state[port].1 = d.ports[port].is_some();
                        d.state[port].3 = true;
                        if let Some(p) = &mut d.ports[port] {
                            p.address = 0;
                        }
                    }
                    n => panic!("feature {n}"),
                }
                vec![]
            }
            (0x23, 1, _) => {
                match s[2] {
                    16 => d.state[port].2 = false,
                    20 => d.state[port].3 = false,
                    17 => {}
                    n => panic!("feature {n}"),
                }
                vec![]
            }
            (0xA3, 0, _) if d.configured => {
                let (power, on, moved, reset) = d.state[port];
                let mut st = (on as u16) << 1;
                if let Some(p) = d.ports[port].as_ref().filter(|_| power) {
                    st |= 1;
                    st |= match p.speed {
                        Speed::Low => 1 << 9,
                        Speed::High => 1 << 10,
                        Speed::Full => 0,
                    };
                }
                let ch = moved as u16 | (reset as u16) << 4;
                [st.to_le_bytes(), ch.to_le_bytes()].concat()
            }
            r => panic!("request {r:?}"),
        };
        out.truncate(len as usize);
        Ok(out)
    }
    fn delay_ms(&mut self, ms: u64) {
        self.ms += ms;
    }
    fn roots(&self) -> u8 {
        self.roots.len() as u8
    }
    fn root(&mut self, port: u8) -> (bool, bool) {
        let i = port as usize - 1;
        (
            self.roots[i].is_some(),
            std::mem::take(&mut self.changed[i]),
        )
    }
    fn reset_root(&mut self, port: u8) -> bool {
        let Some(d) = &mut self.roots[port as usize - 1] else {
            return false;
        };
        d.address = 0;
        d.speed == Speed::High
    }
}

fn names(e: &[Event]) -> Vec<String> {
    e.iter()
        .map(|e| match e {
            Event::Hub { name, ports, .. } => format!("hub {name} ({ports})"),
            Event::Device { name, .. } => format!("device {name}"),
            Event::Failed { name, .. } => format!("failed {name}"),
            Event::Gone { name, .. } => format!("gone {name}"),
        })
        .collect()
}

/// As in laptops with such a chipset: a high-speed hub at port 1 of the
/// controller; on it the keyboard, and a full-speed hub with more behind.
fn inside() -> Fake {
    let small = dev(Speed::Low, 8, laptop(), vec![]);
    let slow_hub = hub(Speed::Full, vec![None, Some(small)]);
    let keyboard = dev(Speed::Full, 8, laptop(), vec![]);
    let first = hub(
        Speed::High,
        vec![None, Some(slow_hub), None, Some(keyboard)],
    );
    Fake::new(vec![Some(first), None])
}

#[test]
fn every_interface_is_found() {
    let c = Config::parse(&laptop());
    let of = |i: usize| {
        let h = &c.hids[i];
        (
            h.number,
            h.subclass,
            h.protocol,
            h.report_len,
            h.input.number,
        )
    };
    assert_eq!(c.hids.len(), 3);
    assert_eq!(
        [of(0), of(1), of(2)],
        [(0, 1, 1, 156, 3), (1, 0, 0, 27, 1), (2, 1, 2, 52, 4)]
    );
    assert!(!c.hub && !c.storage);
    // A drive: its two ways, and no other kind besides.
    let c = Config::parse(&config(&[
        &[9, 4, 0, 0, 2, 8, 6, 0x50, 0],
        &[7, 5, 0x81, 2, 0, 2, 0],
        &[7, 5, 0x02, 2, 0, 2, 0],
        &[9, 4, 1, 0, 1, 3, 1, 1, 0],
        &[7, 5, 0x83, 3, 8, 0, 8],
    ]));
    let bulk = |number| {
        Some(Endpoint {
            number,
            packet: 512,
            interval: 0,
        })
    };
    assert_eq!(
        (c.storage, c.bulk_in, c.bulk_out, c.hids.len()),
        (true, bulk(1), bulk(2), 0)
    );
    // Nothing a device says can lead out of what it said.
    let whole = laptop();
    for n in 0..whole.len() {
        Config::parse(&whole[..n]);
        for v in [0, 1, 2, 0xFF] {
            let mut bad = whole.clone();
            bad[n] = v;
            Config::parse(&bad);
        }
    }
}

#[test]
fn a_keyboard_behind_hubs() {
    let (mut bus, mut t) = (inside(), Tree::default());
    let e = t.look(&mut bus);
    assert_eq!(
        names(&e),
        ["hub 1 (4)", "hub 1.2 (2)", "device 1.2.2", "device 1.4"]
    );
    let Event::Device { target, config, .. } = &e[3] else {
        panic!()
    };
    assert_eq!(target.translator, (1, 4));
    assert_eq!((target.speed, config.hids.len()), (Speed::Full, 3));
    // Behind the slower hub: still through the fast one's port.
    let Event::Device { target, .. } = &e[2] else {
        panic!()
    };
    assert_eq!((target.speed, target.translator), (Speed::Low, (1, 2)));
    // Nothing new: nothing is asked twice, and nothing said.
    assert!(t.look(&mut bus).is_empty());
    assert!(t.hub_changed(&mut bus, 1).is_empty());
    assert!(bus.ms < 2000, "{} ms", bus.ms);
}

#[test]
fn pulled_out_and_plugged_in() {
    let (mut bus, mut t) = (inside(), Tree::default());
    t.look(&mut bus);
    // The hub at 1.2 goes, with what is behind it.
    let first = bus.roots[0].as_mut().unwrap();
    let was = first.ports[1].take();
    first.state[1] = (true, false, true, false);
    assert_eq!(
        names(&t.hub_changed(&mut bus, 1)),
        ["gone 1.2.2", "gone 1.2"]
    );
    // It comes back.
    let first = bus.roots[0].as_mut().unwrap();
    first.ports[1] = was;
    first.state[1].2 = true;
    assert_eq!(
        names(&t.hub_changed(&mut bus, 1)),
        ["hub 1.2 (2)", "device 1.2.2"]
    );
    // Out and in again between two looks: another device, perhaps.
    let first = bus.roots[0].as_mut().unwrap();
    first.state[3] = (true, false, true, false);
    assert_eq!(
        names(&t.hub_changed(&mut bus, 1)),
        ["gone 1.4", "device 1.4"]
    );
    // And all of it.
    bus.roots[0] = None;
    bus.changed[0] = true;
    let e = names(&t.look(&mut bus));
    assert_eq!(e.len(), 4);
    assert_eq!(e[3], "gone 1");
}

#[test]
fn a_device_that_fails() {
    // Twice, then it answers: real ones do so after a reset now and then.
    let (mut bus, mut t) = (inside(), Tree::default());
    let kbd = |b: &mut Fake, n| {
        b.roots[0].as_mut().unwrap().ports[3]
            .as_mut()
            .unwrap()
            .faults = n
    };
    kbd(&mut bus, 2);
    assert_eq!(names(&t.look(&mut bus))[3], "device 1.4");
    // Always: said once, then left alone until it is pulled out.
    let (mut bus, mut t) = (inside(), Tree::default());
    kbd(&mut bus, u32::MAX);
    assert_eq!(names(&t.look(&mut bus))[3], "failed 1.4");
    assert!(t.hub_changed(&mut bus, 1).is_empty());
    kbd(&mut bus, 0);
    bus.roots[0].as_mut().unwrap().state[3].2 = true;
    assert_eq!(names(&t.hub_changed(&mut bus, 1)), ["device 1.4"]);
    // A slower device at the controller itself is out of its reach.
    let mut bus = Fake::new(vec![Some(dev(Speed::Full, 8, laptop(), vec![]))]);
    assert_eq!(names(&Tree::default().look(&mut bus)), ["failed 1"]);
}

/// Bit by bit from the tables of the specification (3.5 and 3.6).
#[test]
fn words_for_the_controller() {
    let slow = Target {
        address: 5,
        speed: Speed::Full,
        packet: 8,
        translator: (2, 6),
    };
    // Address 5, endpoint 0, full speed, toggle from the descriptor, head,
    // packets of 8, control endpoint; one transaction, port 6, hub 2.
    assert_eq!(
        ehci::control(&slow),
        [
            5 | 1 << 14 | 1 << 15 | 8 << 16 | 1 << 27,
            1 << 30 | 6 << 23 | 2 << 16
        ]
    );
    // Endpoint 3, packets of 10; start in micro-frame 0, end in 2, 3, 4.
    assert_eq!(
        ehci::interrupt(&slow, 3, 10),
        [
            5 | 3 << 8 | 10 << 16,
            1 << 30 | 6 << 23 | 2 << 16 | 0b11100 << 8 | 1
        ]
    );
    let low = Target {
        speed: Speed::Low,
        ..slow
    };
    assert_eq!(ehci::interrupt(&low, 1, 8)[0] >> 12 & 3, 1);
    let fast = Target {
        address: 1,
        speed: Speed::High,
        packet: 64,
        translator: (0, 0),
    };
    assert_eq!(
        ehci::control(&fast),
        [1 | 2 << 12 | 1 << 14 | 1 << 15 | 64 << 16, 1 << 30]
    );
    assert_eq!(
        ehci::interrupt(&fast, 1, 1),
        [1 | 2 << 12 | 1 << 8 | 1 << 16, 1 << 30 | 1]
    );
    let t = ehci::token(Pid::Setup, 8, false);
    assert_eq!(t, 8 << 16 | 3 << 10 | 2 << 8 | 0x80);
    assert_eq!(
        ehci::token(Pid::In, 18, true),
        1 << 31 | 18 << 16 | 3 << 10 | 1 << 8 | 0x80
    );
    assert_eq!(ehci::left(ehci::token(Pid::In, 18, true)), 18);
}
