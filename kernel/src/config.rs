// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! System configuration file: `/disk/system.cfg` if present (persistent,
//! editable), otherwise `/etc/system.cfg` from the read-only image.
//!
//! Format: one `key value` per line; `#` starts a comment.
//!
//! Settings writes a changed file beside the old one and swaps them: no
//! rename here replaces a file, so for a moment there is only
//! `system.cfg.old`. A power cut then is put right by the next `load`.

use alloc::string::String;
use alloc::vec::Vec;

static TEXT: crate::sync::SpinLock<Option<String>> = crate::sync::SpinLock::new(None);

const FILE: &str = "/disk/system.cfg";
/// The file as it was, while Settings puts a new one in its place.
const OLD: &str = "/disk/system.cfg.old";

/// Read the configuration (call after file systems are mounted).
pub fn load() {
    if crate::fs::stat(FILE) == Err(crate::errno::Errno::NoEnt) && crate::fs::stat(OLD).is_ok() {
        let r = crate::fs::rename(OLD, FILE);
        crate::kprintln!("[config] {} put back from {}: {:?}", FILE, OLD, r);
    }
    let mut chosen = None;
    for path in [FILE, "/etc/system.cfg"] {
        if let Ok(data) = crate::fs::read_file(path) {
            chosen = Some((path, String::from_utf8_lossy(&data).into_owned()));
            break;
        }
    }
    match chosen {
        Some((path, text)) => {
            crate::kprintln!("[config] {}", path);
            *TEXT.lock() = Some(text);
        }
        None => crate::kprintln!("[config] no system.cfg; using defaults"),
    }
}

/// The file changed: read it again and apply what is new. A value that did
/// not change is left alone, so the network goes on when only the time
/// zone is another.
pub fn reload() {
    let old = TEXT.lock().clone().unwrap_or_default();
    load();
    apply(&old);
}

/// Apply what is not as in `old` (exposed for tests).
pub fn apply(old: &str) {
    let changed = |keys: &[&str]| keys.iter().any(|k| parse(old, k) != get(k));
    if changed(&["timezone"]) {
        crate::time::load_zone();
    }
    if changed(&[
        "firewall",
        "firewall.tcp_in",
        "firewall.udp_in",
        "firewall.ping",
    ]) {
        crate::net::firewall::load();
    }
    if changed(&["hostname"]) {
        crate::net::rename();
    }
    if changed(&[
        "net.mode",
        "net.address",
        "net.netmask",
        "net.gateway",
        "net.dns",
    ]) {
        crate::net::reconfigure();
    }
}

/// Use `text` as the configuration, whatever the files say.
#[cfg(feature = "ktest")]
pub fn put(text: &str) -> String {
    TEXT.lock().replace(text.into()).unwrap_or_default()
}

/// Value of `key` (first word after it), if set.
pub fn get(key: &str) -> Option<String> {
    let t = TEXT.lock();
    parse(t.as_deref()?, key)
}

/// Parse `key value` lines (exposed for tests).
pub fn parse(text: &str, key: &str) -> Option<String> {
    text.lines()
        .map(|l| l.split('#').next().unwrap_or(""))
        .find_map(|l| {
            let mut w = l.split_whitespace();
            (w.next()? == key).then(|| w.collect::<Vec<_>>().join(" "))
        })
        .filter(|v| !v.is_empty())
}
