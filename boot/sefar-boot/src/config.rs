// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The boot menu, `/boot/sefar/boot.conf`:
//!
//! ```text
//! timeout: 3
//! default_entry: 1
//!
//! /Name of the entry
//!     path: /boot/kernel
//!     module_path: /boot/initrd.tar.gz
//!     cmdline: mode=desktop
//!     space_cmdline: mode=desktop display=firmware
//! ```
//!
//! Entries are numbered from 1. Lines starting with `#` are comments and
//! unknown keys are ignored. A path may start with `boot():`.
//!
//! The way back on a system without a menu: the space bar, pressed while
//! the files are read, shows what else can be started (`Config::choices`).
//! That is the same entry with its `space_cmdline`, and the version of the
//! system before the last update, an entry with `previous: yes`
//! (crates/system-update writes it). That one is also started when the
//! files of the default entry cannot be.

use alloc::string::String;
use alloc::vec::Vec;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub kernel: String,
    pub modules: Vec<String>,
    pub cmdline: String,
    pub space_cmdline: Option<String>,
    pub previous: bool,
}

/// What the space bar offers.
#[derive(Debug, PartialEq, Eq)]
pub struct Choice {
    pub name: String,
    /// The entry it starts, and whether with its `space_cmdline`.
    pub entry: usize,
    pub space: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Config {
    /// Seconds the menu waits; 0 starts the default entry at once.
    pub timeout: u32,
    /// Index of the entry started by default (always a valid one).
    pub default: usize,
    pub entries: Vec<Entry>,
}

impl Config {
    /// The ways to start entry `i`, then the previous version. Empty if
    /// there is only one.
    pub fn choices(&self, i: usize) -> Vec<Choice> {
        let e = &self.entries[i];
        let choice = |name: &str, entry, space| Choice {
            name: name.into(),
            entry,
            space,
        };
        let mut all = alloc::vec![choice(&e.name, i, false)];
        if e.space_cmdline.is_some() {
            let name = alloc::format!("{} (no display driver)", e.name);
            all.push(choice(&name, i, true));
        }
        if let Some(p) = self.previous(i) {
            all.push(choice(&self.entries[p].name, p, false));
        }
        if all.len() == 1 {
            all.clear();
        }
        all
    }

    /// The previous version, for when entry `i` cannot be started.
    pub fn previous(&self, i: usize) -> Option<usize> {
        let p = self.entries.iter().position(|e| e.previous)?;
        (p != i).then_some(p)
    }
}

pub fn parse(text: &str) -> Result<Config, &'static str> {
    let (mut timeout, mut default) = (3, 1);
    let mut entries: Vec<Entry> = Vec::new();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('/') {
            entries.push(Entry {
                name: name.trim().into(),
                ..Entry::default()
            });
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        let path = || String::from(value.strip_prefix("boot():").unwrap_or(value));
        match (key.trim(), entries.last_mut()) {
            ("timeout", None) => timeout = value.parse().map_err(|_| "bad timeout")?,
            ("default_entry", None) => {
                default = value.parse().map_err(|_| "bad default_entry")?;
            }
            ("path", Some(e)) => e.kernel = path(),
            ("module_path", Some(e)) => e.modules.push(path()),
            ("cmdline", Some(e)) => e.cmdline = value.into(),
            ("space_cmdline", Some(e)) => e.space_cmdline = Some(value.into()),
            ("previous", Some(e)) => e.previous = value == "yes",
            _ => {}
        }
    }
    if entries.is_empty() {
        return Err("the boot menu has no entries");
    }
    if entries.iter().any(|e| e.kernel.is_empty()) {
        return Err("a boot menu entry has no path");
    }
    Ok(Config {
        timeout,
        default: usize::saturating_sub(default, 1).min(entries.len() - 1),
        entries,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_real_menu() {
        let text = include_str!("../../limine.conf")
            .replace("@TIMEOUT@", "0")
            .replace("@DEFAULT@", "3");
        let c = parse(&text).unwrap();
        assert_eq!((c.timeout, c.default, c.entries.len()), (0, 2, 4));
        assert_eq!(c.entries[0].name, "Sefar OS Desktop");
        assert_eq!(c.entries[0].kernel, "/boot/kernel");
        assert_eq!(c.entries[2].modules, ["/boot/initrd.tar.gz"]);
        assert_eq!(c.entries[3].cmdline, "mode=desktop gpu=auto verbose");
    }

    #[test]
    fn the_way_back() {
        let c = parse("timeout: 0\n/A\npath: /k\ncmdline: a\nspace_cmdline: a b\n").unwrap();
        assert_eq!(c.entries[0].cmdline, "a");
        assert_eq!(c.entries[0].space_cmdline.as_deref(), Some("a b"));
        let c = parse("/A\npath: /k\ncmdline: a").unwrap();
        assert_eq!(c.entries[0].space_cmdline, None);
        assert!(c.choices(0).is_empty() && c.previous(0).is_none());
    }

    #[test]
    fn what_the_space_bar_offers() {
        let text = "timeout: 0\n/New\npath: /boot/b/kernel\nspace_cmdline: x\n\n/Old\nprevious: yes\npath: /boot/a/kernel\n";
        let c = parse(text).unwrap();
        let all = c.choices(0);
        let names: Vec<_> = all.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["New", "New (no display driver)", "Old"]);
        assert_eq!((all[1].entry, all[1].space), (0, true));
        assert_eq!((all[2].entry, all[2].space), (1, false));
        assert_eq!((c.previous(0), c.previous(1)), (Some(1), None));
        assert_eq!(c.choices(1).len(), 0);
    }

    #[test]
    fn colons_and_bounds() {
        let c = parse("default_entry: 9\n/A\npath: /k\ncmdline: a=b:c d\n").unwrap();
        assert_eq!((c.default, c.entries[0].cmdline.as_str()), (0, "a=b:c d"));
        assert_eq!(parse("default_entry: 0\n/A\npath: /k").unwrap().default, 0);
    }

    #[test]
    fn refused() {
        assert!(parse("").is_err());
        assert!(parse("timeout: soon\n/A\npath: /k").is_err());
        assert!(parse("/A\ncmdline: x").is_err());
    }
}
