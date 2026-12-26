// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Wi-Fi: the `wifid` thread runs the card (drivers/iwn.rs) and the
//! station (crates/wifi: joining, WPA2, CCMP), and offers the network stack
//! an Ethernet-like device. `Switch` puts it beside the wired card: the
//! cable wins when it has a link, Wi-Fi otherwise.
//!
//! Programs reach it through the WIFI system call (`wifi` command):
//! status and the list of networks for unsandboxed programs; connecting
//! and disconnecting for the administrator, recorded in the audit log.
//! Keys never appear in the log.

use super::counters;
use crate::drivers::iwn::{self, Event, Found};
use crate::drivers::virtio_net::NetDevice;
use crate::errno::{Errno, KResult};
use crate::sync::{Mutex, SpinLock};
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use wifi::frame::{BEACON, PROBE_RESP, parse_beacon};
use wifi::station::{Action, Station, mac_str};

/// The Wi-Fi card as a network device: Ethernet frames in and out.
pub struct WifiDev {
    mac: [u8; 6],
    rx: SpinLock<VecDeque<Vec<u8>>>,
    tx: SpinLock<VecDeque<Vec<u8>>>,
    up: AtomicBool,
    /// Counts connections, so the stack asks DHCP again on a new network.
    generation: AtomicU64,
}

impl NetDevice for WifiDev {
    fn mac(&self) -> [u8; 6] {
        self.mac
    }
    fn send(&self, frame: &[u8]) -> KResult<()> {
        if !self.up.load(Ordering::Relaxed) {
            return Err(Errno::NetUnreach);
        }
        let mut q = self.tx.lock();
        if q.len() >= 256 {
            counters::WIFI_TXQ_FULL.inc();
            return Err(Errno::Again);
        }
        q.push_back(frame.to_vec());
        Ok(())
    }
    fn recv(&self) -> Option<Vec<u8>> {
        self.rx.lock().pop_front()
    }
    fn link(&self) -> Option<bool> {
        Some(self.up.load(Ordering::Relaxed))
    }
    fn network_id(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }
}

/// The wired card (if any) and Wi-Fi as one device.
pub struct Switch {
    wired: Option<Arc<dyn NetDevice>>,
    wifi: Arc<WifiDev>,
}

impl Switch {
    fn active(&self) -> &dyn NetDevice {
        match &self.wired {
            Some(w)
                if w.link() != Some(false)
                    && (w.link() == Some(true) || !self.wifi.up.load(Ordering::Relaxed)) =>
            {
                &**w
            }
            _ => &*self.wifi,
        }
    }
}

impl NetDevice for Switch {
    fn mac(&self) -> [u8; 6] {
        self.active().mac()
    }
    fn has_interrupts(&self) -> bool {
        false
    }
    fn send(&self, frame: &[u8]) -> KResult<()> {
        self.active().send(frame)
    }
    fn recv(&self) -> Option<Vec<u8>> {
        // Frames from the inactive side are drained and dropped.
        let wired = self.wired.as_ref().and_then(|w| w.recv());
        let wifi = self.wifi.recv();
        let a = self.active().mac();
        match (wired, wifi) {
            (Some(f), _) if a != self.wifi.mac => Some(f),
            (_, Some(f)) if a == self.wifi.mac => Some(f),
            _ => None,
        }
    }
    fn link(&self) -> Option<bool> {
        Some(self.active().link() == Some(true))
    }
    fn network_id(&self) -> u64 {
        if self.active().mac() == self.wifi.mac {
            self.wifi.network_id() | 1 << 63
        } else {
            0
        }
    }
}

enum Request {
    Scan,
    Connect(Vec<u8>, [u8; 32]),
    Disconnect,
}

#[derive(Default)]
struct Status {
    /// None: no card; Some("…"): the card's state.
    card: Option<String>,
    /// The card's address (the desktop compares it with the address in use
    /// to tell Wi-Fi from the cable).
    mac: [u8; 6],
    state: &'static str,
    ssid: String,
    bssid: String,
    channel: u8,
    signal: i8,
    networks: Vec<(String, String, u8, i8, &'static str)>,
    log: VecDeque<String>,
}

static STATUS: Mutex<Option<Status>> = Mutex::new(None);
static REQUESTS: SpinLock<VecDeque<Request>> = SpinLock::new(VecDeque::new());

/// Log a line: on the console, and in the list `wifi log` shows.
fn wlog(s: &str) {
    crate::kprintln!("{}", s);
    if let Some(st) = STATUS.lock().as_mut() {
        if st.log.len() >= 200 {
            st.log.pop_front();
        }
        let t = crate::time::uptime_ms();
        st.log
            .push_back(format!("{:>5}.{:01} {}", t / 1000, t % 1000 / 100, s));
    }
}

fn set_card(s: &str) {
    if let Some(st) = STATUS.lock().as_mut() {
        st.card = Some(s.into());
    }
}

/// At boot, after the scheduler: wrap the wired device and start wifid.
pub fn setup(
    found: Option<Found>,
    wired: Option<Arc<dyn NetDevice>>,
) -> Option<Arc<dyn NetDevice>> {
    let Some(found) = found else { return wired };
    let dev = Arc::new(WifiDev {
        mac: found.mac,
        rx: SpinLock::new(VecDeque::new()),
        tx: SpinLock::new(VecDeque::new()),
        up: AtomicBool::new(false),
        generation: AtomicU64::new(0),
    });
    *STATUS.lock() = Some(Status {
        card: Some("starting".into()),
        mac: found.mac,
        state: "idle",
        ..Status::default()
    });
    let d = dev.clone();
    crate::sched::spawn_large("wifid", move || run(found, d));
    Some(Arc::new(Switch { wired, wifi: dev }))
}

fn run(found: Found, dev: Arc<WifiDev>) {
    let mut hw = match iwn::bring_up(found, wlog) {
        Ok(h) => h,
        Err(e) => {
            wlog(&format!("[wifi] stopped: {e}"));
            set_card(&format!("stopped: {e}"));
            return;
        }
    };
    wlog("[wifi] ready");
    set_card("ready");
    let mut st = Station::new(hw.mac, Box::new(crate::random::fill));
    st.scan(crate::time::uptime_ms());
    let mut first_scan = true;
    loop {
        let now = crate::time::uptime_ms();
        let mut work = false;
        while let Some(r) = REQUESTS.lock().pop_front() {
            work = true;
            match r {
                Request::Scan => st.scan(now),
                Request::Connect(ssid, pmk) => st.connect(&ssid, pmk, now),
                Request::Disconnect => st.disconnect(now),
            }
        }
        hw.poll();
        while let Some(ev) = hw.events.pop_front() {
            work = true;
            match ev {
                Event::Frame(f, rssi, chan) => {
                    if f[0] == BEACON || f[0] == PROBE_RESP {
                        if let Some(b) = parse_beacon(&f, rssi, chan) {
                            st.scan_result(b);
                        }
                    } else {
                        st.rx(&f, now);
                    }
                }
                Event::ScanDone => {
                    st.scan_done(now);
                    if first_scan {
                        first_scan = false;
                        wlog(&format!(
                            "[wifi] first scan: {} network(s) in range",
                            st.results.len()
                        ));
                    }
                }
                Event::BeaconMissed(n) if n > 20 => st.beacon_lost(now),
                Event::BeaconMissed(_) => {}
                Event::Dead(why) => {
                    wlog(&format!("[wifi] stopped: {why}"));
                    set_card(&format!("stopped: {why}"));
                    dev.up.store(false, Ordering::Relaxed);
                    return;
                }
            }
        }
        st.tick(now);
        counters::WIFI_DECRYPT_FAIL.set(st.rx_decrypt_fail);
        counters::WIFI_REPLAY.set(st.rx_replay);
        for _ in 0..64 {
            let Some(e) = dev.tx.lock().pop_front() else {
                break;
            };
            st.send_eth(&e);
            work = true;
        }
        while let Some(a) = st.next_action() {
            let r = match a {
                Action::Scan => hw.scan(),
                Action::Join(b) => hw.join(&b),
                Action::Associated { aid, bss } => hw.associated(aid, &bss),
                Action::SendMgmt(f) => hw.tx(&f, 1).map_err(String::from),
                Action::SendData(f) => {
                    let kind = if f.get(1).is_some_and(|&c| c & 0x40 == 0) {
                        2
                    } else {
                        3
                    };
                    hw.tx(&f, kind).map_err(String::from)
                }
                Action::Deliver(e) => {
                    let mut q = dev.rx.lock();
                    if q.len() < 256 {
                        q.push_back(e);
                        counters::WIFI_DELIVERED.inc();
                    } else {
                        counters::WIFI_RXQ_DROP.inc();
                    }
                    Ok(())
                }
                Action::Link(up) => {
                    if up {
                        dev.generation.fetch_add(1, Ordering::Relaxed);
                    }
                    dev.up.store(up, Ordering::Relaxed);
                    Ok(())
                }
                Action::Log(s) => {
                    wlog(&format!("[wifi] {s}"));
                    Ok(())
                }
            };
            if let Err(e) = r {
                wlog(&format!("[wifi] card command failed: {e}"));
            }
        }
        if let Some(s) = STATUS.lock().as_mut() {
            s.state = st.state.name();
            match &st.bss {
                Some(b) => {
                    s.ssid = String::from_utf8_lossy(&b.ssid).into_owned();
                    s.bssid = mac_str(&b.bssid);
                    s.channel = b.channel;
                    s.signal = st
                        .results
                        .iter()
                        .find(|r| r.bssid == b.bssid)
                        .map_or(b.rssi, |r| r.rssi);
                }
                None => {
                    s.ssid = st
                        .target_ssid()
                        .map(|t| String::from_utf8_lossy(t).into_owned())
                        .unwrap_or_default();
                    s.bssid.clear();
                }
            }
            s.networks = st
                .results
                .iter()
                .map(|b| {
                    (
                        String::from_utf8_lossy(&b.ssid).into_owned(),
                        mac_str(&b.bssid),
                        b.channel,
                        b.rssi,
                        b.security(),
                    )
                })
                .collect();
        }
        if !work {
            crate::sched::sleep_ticks(1);
        }
    }
}

/// The WIFI system call. `op`: 0 status and log, 1 networks, 2 scan,
/// 3 connect (SSID, 32-byte PMK), 4 disconnect.
pub fn syscall(p: &crate::process::Process, op: u64, a: u64, b: u64, c: u64) -> KResult<u64> {
    use crate::syscall::user::{copy_from_user, copy_to_user};
    // Nearby networks reveal where the machine is: not for sandboxes.
    if p.sandbox.lock().is_sandboxed() {
        return Err(Errno::Acces);
    }
    let out = |text: String, buf: u64, len: u64| {
        let n = text.len().min(len as usize);
        copy_to_user(buf, &text.as_bytes()[..n]).map(|_| n as u64)
    };
    let admin = || {
        if p.sandbox.lock().is_admin() {
            Ok(())
        } else {
            Err(Errno::Acces)
        }
    };
    let have_card = STATUS.lock().as_ref().is_some_and(|s| s.card.is_some());
    match op {
        0 => {
            let g = STATUS.lock();
            let Some(s) = g.as_ref() else {
                return out("card: none\n".into(), a, b);
            };
            let mut t = format!(
                "card: {}\nstate: {}\nmac: {}\n",
                s.card.as_deref().unwrap_or("none"),
                s.state,
                mac_str(&s.mac)
            );
            if !s.ssid.is_empty() {
                t += &format!("network: {}\n", s.ssid);
            }
            if !s.bssid.is_empty() {
                t += &format!(
                    "access point: {} channel {} signal {} dBm\n",
                    s.bssid, s.channel, s.signal
                );
            }
            t += "log:\n";
            for l in &s.log {
                t += l;
                t.push('\n');
            }
            out(t, a, b)
        }
        1 => {
            let g = STATUS.lock();
            let mut t = String::new();
            if let Some(s) = g.as_ref() {
                let mut n: Vec<_> = s.networks.iter().collect();
                n.sort_by_key(|x| -(x.3 as i32));
                for (ssid, bssid, ch, rssi, sec) in n {
                    t += &format!("{ssid}\t{bssid}\t{ch}\t{rssi}\t{sec}\n");
                }
            }
            out(t, a, b)
        }
        2 if have_card => {
            REQUESTS.lock().push_back(Request::Scan);
            Ok(0)
        }
        3 if have_card => {
            admin()?;
            if b == 0 || b > 32 {
                return Err(Errno::Inval);
            }
            let ssid = copy_from_user(a, b as usize)?;
            let pmk: [u8; 32] = copy_from_user(c, 32)?
                .try_into()
                .map_err(|_| Errno::Inval)?;
            crate::audit::record(
                p,
                &format!("wifi: connect to \"{}\"", String::from_utf8_lossy(&ssid)),
            );
            REQUESTS.lock().push_back(Request::Connect(ssid, pmk));
            Ok(0)
        }
        4 if have_card => {
            admin()?;
            crate::audit::record(p, "wifi: disconnect");
            REQUESTS.lock().push_back(Request::Disconnect);
            Ok(0)
        }
        2..=4 => Err(Errno::NoDev),
        _ => Err(Errno::Inval),
    }
}
