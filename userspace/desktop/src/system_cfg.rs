// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! What Settings changes in `system.cfg`: the time zone, the name of the
//! computer, its address, the firewall. An administrator's password opens
//! these pages, as it does Users; the kernel then reads the file again.

use super::pages::typed;
use super::*;
use crate::Ui;
use crate::machine::{self, CITIES};

const FILE: &str = "/disk/system.cfg";
/// The file as it was: the kernel takes it if the power goes before the new
/// one is in its place (config.rs).
const OLD: &str = "/disk/system.cfg.old";

pub(super) const ZONE: u32 = 7700;
pub(super) const SYNC: u32 = 7701;
pub(super) const SAVE_NAME: u32 = 7702;
pub(super) const DHCP: u32 = 7703;
pub(super) const HAND: u32 = 7704;
pub(super) const APPLY: u32 = 7705;
pub(super) const KEEP: u32 = 7706;
pub(super) const UNDO: u32 = 7707;
pub(super) const FIREWALL: u32 = 7708;
pub(super) const PING: u32 = 7709;
pub(super) const ADD_PORT: u32 = 7710;
/// The lock at the top of a page.
pub(super) const ASK: u32 = 7711;
/// The fields: their places in `System::typed`.
pub(super) const FIELD: u32 = 7720;
pub(super) const FIELDS: usize = 6;
pub(super) const CLOSE_PORT: u32 = 7740;
pub(super) const EJECT: u32 = 7790;
const ZONE_AT: u32 = 7800;

/// The pages that the lock is on.
pub(super) const LOCKED: [u32; 3] = [2, 8, 14];

/// How long a new address waits for an answer.
const TRIAL: u64 = 15_000;

#[derive(Default)]
pub(super) struct System {
    /// The file, as it was read last.
    pub text: String,
    /// The password is being asked for, for this click.
    pub asking: Option<u32>,
    pub typed: [String; FIELDS],
    /// The address is typed by hand.
    pub hand: bool,
    /// The field that is not right, or `FIELDS`: the file was not written.
    pub wrong: Option<usize>,
    /// The file before the address on trial, and until when it waits.
    pub trial: Option<(String, u64)>,
    /// What came of letting go of a drive: its name, and whether it can be
    /// pulled out (or a file on it is open, or it did not answer).
    pub ejected: Option<(String, Result<(), i32>)>,
    /// What the time zone was looked at for: a minute.
    minute: u64,
}

// A short read must never turn a one-line edit into a truncated system file.
fn complete(path: &str) -> Option<String> {
    let size = os::stat(path).ok()?.size;
    os::users::read_file(path).filter(|t| t.len() as u64 == size && !t.contains('\u{fffd}'))
}

impl System {
    pub fn read(&mut self) {
        self.text = os::users::read_file(FILE)
            .or_else(|| os::users::read_file("/etc/system.cfg"))
            .unwrap_or_default();
    }
    pub fn get(&self, key: &str) -> Option<String> {
        machine::get(&self.text, key)
    }
    /// Its place in `CITIES`.
    pub fn city(&self) -> Option<usize> {
        let name = self.get("timezone.city")?;
        CITIES.iter().position(|c| c.en == name)
    }
    pub fn ports(&self) -> Vec<u16> {
        // Two are open when none are named (firewall.rs).
        let all = self.get("firewall.tcp_in");
        let all = all.as_deref().unwrap_or("7 80");
        all.split([' ', ','])
            .filter_map(|p| p.parse().ok())
            .collect()
    }
    /// Is `key` not said to be `off`?
    pub fn on(&self, key: &str, off: &str) -> bool {
        self.get(key).is_none_or(|v| v != off)
    }
    /// Write `text` and have the kernel take it.
    fn save(&mut self, text: String) -> bool {
        let done = (|| {
            if os::stat(FILE).is_ok() {
                let Some(now) = complete(FILE) else {
                    return Err(os::Errno(5));
                };
                if now != self.text {
                    return Err(os::Errno(5));
                }
                let mode = os::perm(FILE)?.1;
                let _ = os::unlink(OLD);
                crate::documents::write_over(OLD, now.as_bytes())?;
                os::chmod(OLD, mode)?;
            }
            crate::documents::write_over(FILE, text.as_bytes())?;
            os::config_load()?;
            let _ = os::unlink(OLD);
            Ok(())
        })();
        if let Err(e) = done {
            os::println!("[settings] system.cfg: {}", e);
            self.wrong = Some(FIELDS);
            return false;
        }
        self.text = text;
        true
    }
    fn change(&mut self, all: &[(&str, &str)]) -> bool {
        let src = match os::stat(FILE) {
            Ok(_) => complete(FILE),
            Err(e) if e.0 == 2 && os::stat(OLD).is_err() => complete("/etc/system.cfg"),
            _ => None,
        };
        let Some(mut text) = src else {
            self.wrong = Some(FIELDS);
            return false;
        };
        self.text.clone_from(&text);
        for (key, value) in all {
            text = machine::set(&text, key, value);
        }
        self.save(text)
    }
}

impl Ui {
    fn settings_locked(&self) -> bool {
        self.installed && self.users_pg.unlocked.is_none()
    }
    /// A page of Settings was opened.
    pub(super) fn system_open(&mut self) {
        let a = &mut self.preferences.system;
        a.read();
        a.asking = None;
        a.wrong = None;
        a.ejected = None;
        let n = os::netinfo();
        a.typed = Default::default();
        a.typed[0] = a.get("hostname").unwrap_or_else(|| "sefar".into());
        for (k, v) in [n.ip, n.gateway, n.dns, n.mask].into_iter().enumerate() {
            if v != 0 {
                a.typed[k + 1] = format!("{}", os::net::Ipv4(v as u32));
            }
        }
        a.hand = a.get("net.mode").is_some_and(|m| m == "static");
    }
    /// The password was right: what it was asked for is done.
    pub(crate) fn settings_unlocked(&mut self) {
        let Some(code) = self.preferences.system.asking.take() else {
            return;
        };
        // A menu opens beside its button, which stands elsewhere now.
        if let Some(i) = self.focused()
            && !matches!(code, ASK | ZONE)
        {
            self.system_click(i, code);
        }
    }
    /// The fields of the lock are on the page that is open.
    pub(crate) fn settings_asking(&self) -> bool {
        self.preferences.system.asking.is_some() && self.settings_locked()
    }

    pub(super) fn system_click(&mut self, i: usize, code: u32) -> bool {
        if !(ZONE..ZONE_AT).contains(&code) {
            return false;
        }
        let free = matches!(code, KEEP | UNDO) || code >= EJECT;
        if !free && self.settings_locked() {
            let a = &mut self.preferences.system;
            // The lock again, while it asks: it does not.
            a.asking = if code == ASK && a.asking.is_some() {
                None
            } else {
                Some(code)
            };
            self.users_pg.fields = Default::default();
            self.users_pg.error = false;
            self.users_pg.name_chosen = false;
            // An administrator's name is there already.
            self.users_pg.focus = u8::from(os::users::is_admin(&self.user));
            self.wins[i].scroll = 0;
            return true;
        }
        let a = &mut self.preferences.system;
        a.wrong = None;
        if a.trial.is_some() && matches!(code, DHCP | HAND | APPLY) {
            return true;
        }
        match code {
            ZONE => {
                let now = a.city();
                let l = self.lang;
                let all = CITIES
                    .iter()
                    .enumerate()
                    .map(|(n, c)| (tr(l, c.en, c.ar).into(), ZONE_AT + n as u32, now == Some(n)))
                    .collect();
                self.open_choices(code, all);
            }
            SYNC => {
                let on = a.on("time.sync", "no");
                a.change(&[("time.sync", if on { "no" } else { "yes" })]);
            }
            SAVE_NAME => {
                let name = a.typed[0].clone();
                if !machine::name_ok(&name) {
                    a.wrong = Some(0);
                } else if a.change(&[("hostname", &name)]) {
                    self.preferences.focus = 0;
                }
            }
            DHCP => {
                a.hand = false;
                if a.get("net.mode").is_some_and(|m| m == "static") {
                    a.change(&[("net.mode", "dhcp")]);
                }
            }
            HAND => a.hand = true,
            APPLY => {
                let all = a.typed.clone();
                a.wrong = machine::wrong([&all[1], &all[2], &all[3], &all[4]]).map(|n| n + 1);
                a.read();
                let old = a.text.clone();
                if a.wrong.is_none()
                    && a.change(&[
                        ("net.mode", "static"),
                        ("net.address", &all[1]),
                        ("net.gateway", &all[2]),
                        ("net.dns", &all[3]),
                        ("net.netmask", &all[4]),
                    ])
                {
                    a.trial = Some((old, os::uptime_ms() + TRIAL));
                    self.preferences.focus = 0;
                    self.wins[i].scroll = 0;
                }
            }
            KEEP => a.trial = None,
            UNDO => self.address_back(),
            FIREWALL => {
                let on = a.on("firewall", "off");
                a.change(&[("firewall", if on { "off" } else { "on" })]);
            }
            PING => {
                let on = a.on("firewall.ping", "no");
                a.change(&[("firewall.ping", if on { "no" } else { "yes" })]);
            }
            ADD_PORT => {
                let mut all = a.ports();
                match a.typed[5].parse::<u16>() {
                    Ok(p) if p > 0 && all.len() < 40 => {
                        if !all.contains(&p) {
                            all.push(p);
                            all.sort();
                        }
                        if a.change(&[("firewall.tcp_in", &numbers(&all))]) {
                            a.typed[5].clear();
                            self.preferences.focus = 0;
                        }
                    }
                    _ => a.wrong = Some(5),
                }
            }
            n if (FIELD..FIELD + FIELDS as u32).contains(&n) => self.preferences.focus = n,
            n if (CLOSE_PORT..EJECT).contains(&n) => {
                let mut all = a.ports();
                if ((n - CLOSE_PORT) as usize) < all.len() {
                    all.remove((n - CLOSE_PORT) as usize);
                    a.change(&[("firewall.tcp_in", &numbers(&all))]);
                }
            }
            n if n >= EJECT => {
                let all = crate::files::mounted_media();
                if let Some(name) = all.get((n - EJECT) as usize) {
                    let r = os::eject(&format!("/media/{name}")).map_err(|e| e.0 as i32);
                    a.ejected = Some((name.clone(), r));
                }
            }
            _ => {}
        }
        true
    }
    pub(super) fn system_choice(&mut self, code: u32) -> bool {
        let Some(city) = code
            .checked_sub(ZONE_AT)
            .and_then(|n| CITIES.get(n as usize))
        else {
            return false;
        };
        if !self.settings_locked() {
            let zone = machine::zone(city.minutes(os::clock().0));
            let a = &mut self.preferences.system;
            a.wrong = None;
            a.change(&[("timezone", &zone), ("timezone.city", city.en)]);
        }
        true
    }
    /// The keys of the fields. The one typed in is `focus`.
    pub(super) fn system_key(&mut self, i: usize, key: i32, ch: Option<char>) -> bool {
        let a = &mut self.preferences;
        let n = (a.focus - FIELD) as usize;
        a.system.wrong = None;
        match key {
            os::key::ENTER => {
                let code = match n {
                    0 => SAVE_NAME,
                    5 => ADD_PORT,
                    _ => APPLY,
                };
                self.system_click(i, code);
            }
            os::key::TAB if (1..5).contains(&n) => a.focus = FIELD + 1 + n as u32 % 4,
            os::key::BACKSPACE => {
                a.system.typed[n].pop();
            }
            _ => {
                let text = &mut a.system.typed[n];
                match ch.and_then(|c| typed(c, n > 0)) {
                    Some(c) if text.len() < [32, 15, 15, 15, 15, 5][n] => text.push(c),
                    _ => return false,
                }
            }
        }
        true
    }
    /// The address before the one on trial.
    fn address_back(&mut self) {
        let a = &mut self.preferences.system;
        if let Some((old, _)) = a.trial.take() {
            // Only its lines: something else may have changed meanwhile.
            let was = |k| machine::get(&old, k).unwrap_or_default();
            let keys = [
                "net.mode",
                "net.address",
                "net.gateway",
                "net.dns",
                "net.netmask",
            ];
            let mut all: Vec<(&str, String)> = keys.iter().map(|k| (*k, was(k))).collect();
            if all[0].1.is_empty() {
                all[0].1 = "dhcp".into();
            }
            let all: Vec<(&str, &str)> = all.iter().map(|a| (a.0, &*a.1)).collect();
            if !a.change(&all) {
                // Keep the original address available for another attempt.
                a.trial = Some((old, os::uptime_ms() + TRIAL));
                os::println!("[settings] restoring the previous address failed; will retry");
                return;
            }
            a.wrong = None;
            a.hand = a.get("net.mode").is_some_and(|m| m == "static");
            os::println!("[settings] the address before is back");
        }
    }
    /// Once a second: an address nobody answered for goes back, and the
    /// clock follows its city into summer and out of it.
    pub(super) fn system_tick(&mut self) -> bool {
        let now = os::uptime_ms();
        let trial = self.preferences.system.trial.as_ref().map(|t| t.1);
        if trial.is_some_and(|end| now >= end) {
            self.address_back();
        }
        let a = &mut self.preferences.system;
        if now / 60_000 + 1 != a.minute {
            a.minute = now / 60_000 + 1;
            if a.text.is_empty() {
                a.read();
            }
            let (unix, _, zone) = os::clock();
            if let Some(n) = a.city()
                && i64::from(CITIES[n].minutes(unix)) * 60 != zone
            {
                let zone = machine::zone(CITIES[n].minutes(unix));
                a.change(&[("timezone", &zone)]);
                os::println!("[settings] {}: the clock is at {}", CITIES[n].en, zone);
                return true;
            }
        }
        trial.is_some()
    }
}

/// The ports as the file has them. A word for no port: with nothing there
/// the kernel takes its own two.
fn numbers(all: &[u16]) -> String {
    if all.is_empty() {
        return "none".into();
    }
    let all: Vec<String> = all.iter().map(|p| format!("{p}")).collect();
    all.join(" ")
}
