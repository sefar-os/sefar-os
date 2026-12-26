// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! What System Monitor knows about each program, from the kernel's
//! /proc/sefar-programs: which processes belong to which program, and what
//! each used of the processor over the last minute. No system calls, so
//! `make test` runs its tests on the building computer.

#[cfg(not(test))]
use alloc::{collections::BTreeMap, format, string::String, vec::Vec};
#[cfg(test)]
use std::collections::BTreeMap;

/// One reading a second, for a minute.
pub const KEPT: usize = 60;

/// The readings of the last minute, the newest last.
#[derive(Default, Clone)]
pub struct History(pub Vec<u32>);

impl History {
    pub fn push(&mut self, v: u32) {
        self.0.push(v);
        if self.0.len() > KEPT {
            self.0.remove(0);
        }
    }
    pub fn last(&self) -> u32 {
        self.0.last().copied().unwrap_or(0)
    }
    pub fn max(&self) -> u32 {
        self.0.iter().max().copied().unwrap_or(0)
    }
    /// The average of the newest `n`.
    pub fn mean(&self, n: usize) -> u32 {
        let v = &self.0[self.0.len().saturating_sub(n)..];
        v.iter().sum::<u32>() / (v.len() as u32).max(1)
    }
}

/// Where a program may read and write files, the least first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub enum Files {
    /// Only what it was given (a file the person opened).
    #[default]
    Given,
    /// Reads, writes nothing.
    Reads,
    /// Writes in some folders only.
    Home,
    All,
}

/// One line of /proc/sefar-programs.
pub struct Process<'a> {
    pub pid: u64,
    parent: u64,
    user: u32,
    ticks: u64,
    kib: u64,
    files: Files,
    net: bool,
    mic: bool,
    service: bool,
    name: &'a str,
}

pub fn parse(text: &str) -> Vec<Process<'_>> {
    text.lines()
        .skip(1)
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            let n = |i: usize| f.get(i)?.parse::<u64>().ok();
            Some(Process {
                pid: n(0)?,
                parent: n(1)?,
                user: n(2)? as u32,
                ticks: n(3)?,
                kib: n(4)?,
                files: match *f.get(6)? {
                    "given" => Files::Given,
                    "none" => Files::Reads,
                    "home" => Files::Home,
                    _ => Files::All,
                },
                net: *f.get(7)? == "net",
                mic: *f.get(8)? == "mic",
                service: *f.get(9)? == "service",
                name: f.get(10)?,
            })
        })
        .collect()
}

/// Bytes all drives read and wrote (/proc/sefar-sched, its last line).
pub fn drives(text: &str) -> Option<(u64, u64)> {
    let l = text.lines().find_map(|l| l.strip_prefix("drives: read "))?;
    let mut w = l.split_whitespace();
    let read = w.next()?.parse().ok()?;
    Some((read, w.nth(1)?.parse().ok()?))
}

/// The rows that are not a program the person started.
pub const DESKTOP: &str = "desktop";
pub const SOUND: &str = "sound";
pub const CARD: &str = "card";
pub const SYSTEM: &str = "system";
/// Before the name of a program whose starter ended.
pub const OTHER: &str = "program:";

/// Who is asking: the desktop's own process, the person logged in, and the
/// programs started for them, by their first process.
pub struct Known<'a> {
    pub desktop: u64,
    pub person: u32,
    pub started: &'a [(u64, String)],
}

/// The program a process belongs to, and whether the person started it.
pub fn owner(all: &[Process], known: &Known, pid: u64) -> (String, bool) {
    let find = |pid| all.iter().find(|p| p.pid == pid);
    let mut at = find(pid);
    for _ in 0..64 {
        let Some(p) = at else { break };
        if let Some((_, key)) = known.started.iter().find(|(s, _)| *s == p.pid) {
            return (key.clone(), true);
        }
        if p.service {
            let card = p.name.contains("driver");
            return ((if card { CARD } else { SOUND }).into(), false);
        }
        if p.pid == known.desktop {
            return (DESKTOP.into(), false);
        }
        at = find(p.parent);
    }
    match find(pid) {
        Some(p) if known.person != 0 && p.user == known.person => {
            let name = p.name.rsplit('/').next().unwrap_or(p.name);
            (format!("{OTHER}{name}"), true)
        }
        _ => (SYSTEM.into(), false),
    }
}

/// A program: all of its processes together.
#[derive(Default)]
pub struct Row {
    pub key: String,
    /// The person started it, so they may end it.
    pub theirs: bool,
    pub pids: Vec<u64>,
    pub kib: u64,
    pub files: Files,
    pub net: bool,
    pub mic: bool,
    /// Its use of the whole processor, in thousandths.
    pub cpu: History,
}

#[derive(Default)]
pub struct Table {
    pub rows: Vec<Row>,
    /// Every process's ticks at the last reading, and all CPUs' together.
    last: BTreeMap<u64, u64>,
    all: u64,
}

impl Table {
    /// A new reading, `all` being the ticks of every CPU, busy or not.
    /// `still`: keep the order (the pointer is on a row).
    pub fn read(&mut self, text: &str, all: u64, known: &Known, still: bool) {
        let list = parse(text);
        let first = self.last.is_empty();
        let time = all.saturating_sub(self.all).max(1);
        let mut used: BTreeMap<String, u64> = BTreeMap::new();
        for r in &mut self.rows {
            r.pids.clear();
            (r.kib, r.files, r.net, r.mic) = (0, Files::Given, false, false);
        }
        for p in &list {
            let (key, theirs) = owner(&list, known, p.pid);
            let i = match self.rows.iter().position(|r| r.key == key) {
                Some(i) => i,
                None => {
                    self.rows.push(Row {
                        key: key.clone(),
                        ..Row::default()
                    });
                    self.rows.len() - 1
                }
            };
            let r = &mut self.rows[i];
            r.theirs = theirs;
            r.pids.push(p.pid);
            r.kib += p.kib;
            r.files = r.files.max(p.files);
            r.net |= p.net;
            r.mic |= p.mic;
            // A process that was not there before began since.
            let before = self.last.get(&p.pid).copied().unwrap_or(0);
            if !first {
                *used.entry(key).or_default() += p.ticks.saturating_sub(before);
            }
        }
        self.rows.retain(|r| !r.pids.is_empty());
        for r in &mut self.rows {
            let ticks = used.get(&r.key).copied().unwrap_or(0);
            if !first {
                r.cpu.push((ticks * 1000 / time).min(1000) as u32);
            }
        }
        self.last = list.iter().map(|p| (p.pid, p.ticks)).collect();
        self.all = all;
        if !still {
            // By the minute's average, so rows do not jump every second.
            self.rows.sort_by(|a, b| {
                let of = |r: &Row| (!r.theirs, u32::MAX - r.cpu.mean(KEPT) / 10);
                of(a).cmp(&of(b)).then_with(|| a.key.cmp(&b.key))
            });
        }
    }

    pub fn row(&self, key: &str) -> Option<&Row> {
        self.rows.iter().find(|r| r.key == key)
    }

    /// The programs that used the processor most in the last seconds.
    pub fn top(&self) -> Vec<&Row> {
        let mut v: Vec<&Row> = self.rows.iter().collect();
        v.sort_by_key(|r| core::cmp::Reverse((r.cpu.mean(5), r.kib)));
        v
    }

    /// The highest use of any program in the minute: one scale for all.
    pub fn highest(&self) -> u32 {
        let most = self.rows.iter().map(|r| r.cpu.max()).max();
        most.unwrap_or(0).max(20)
    }
}

/// The card's name, from its numbers on the PCI bus.
pub fn card_name(vendor: u16, device: u16) -> String {
    let known = match (vendor, device) {
        (0x8086, 0x0162 | 0x0166 | 0x016a) => "Intel HD Graphics 4000",
        (0x8086, 0x0152 | 0x0156 | 0x015a) => "Intel HD Graphics 2500",
        (0x8086, 0x9bc5 | 0x9bc8 | 0x3e91 | 0x3e92 | 0x3e98 | 0x3e9b) => "Intel UHD Graphics 630",
        (0x1234, 0x1111) => "QEMU",
        _ => "",
    };
    if !known.is_empty() {
        return known.into();
    }
    let maker = match vendor {
        0x8086 => "Intel ",
        0x1002 => "AMD ",
        0x10de => "NVIDIA ",
        _ => "",
    };
    format!("{maker}{vendor:04x}:{device:04x}")
}

/// KiB as a person reads it.
pub fn size(kib: u64) -> String {
    match kib {
        0..1024 => format!("{kib} KB"),
        1024..1_048_576 => format!("{} MB", kib / 1024),
        _ if kib < 10 * 1_048_576 => {
            let tenths = kib * 10 / 1_048_576;
            format!("{}.{} GB", tenths / 10, tenths % 10)
        }
        _ => format!("{} GB", kib / 1_048_576),
    }
}

/// Bytes a second.
pub fn speed(bytes: u64) -> String {
    let tenths = bytes * 10 / 1_000_000;
    match bytes {
        0..100_000 => format!("{} KB/s", bytes / 1000),
        _ if tenths < 1000 => format!("{}.{} MB/s", tenths / 10, tenths % 10),
        _ => format!("{} MB/s", tenths / 10),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "pid\tparent\tuser\t...\n";

    fn line(pid: u64, parent: u64, user: u32, ticks: u64, rest: &str) -> String {
        format!(
            "{pid}\t{parent}\t{user}\t{ticks}\t2048\t1\t{}\n",
            rest.replace(' ', "\t")
        )
    }

    fn text(browser: u64, page: u64) -> String {
        [
            HEAD.into(),
            line(1, 0, 0, 5, "all net - - init /bin/init"),
            line(2, 1, 0, 100, "all net - - desktop /bin/desktop"),
            line(3, 1, 900, 50, "home net - service /lib/drivers/x.driver x"),
            line(4, 1, 900, 50, "home - - service /lib/services/audio x"),
            line(10, 2, 1000, browser, "home net mic - sefar-browser x"),
            line(11, 10, 1000, page, "given - - - sefar-browser x"),
            line(12, 2, 0, 0, "all net - - filejob /bin/filejob"),
            line(20, 99, 1000, 0, "home net - - /bin/lua /bin/lua"),
        ]
        .concat()
    }

    fn known(started: &[(u64, String)]) -> Known<'_> {
        Known {
            desktop: 2,
            person: 1000,
            started,
        }
    }

    #[test]
    fn processes_belong_to_programs() {
        let t = text(0, 0);
        let list = parse(&t);
        assert_eq!(list.len(), 8);
        let started = [(10, "org.sefar.browser".to_string())];
        let of = |pid| owner(&list, &known(&started), pid);
        assert_eq!(of(11), ("org.sefar.browser".into(), true));
        assert_eq!(of(12), (DESKTOP.into(), false));
        assert_eq!(of(3), (CARD.into(), false));
        assert_eq!(of(4), (SOUND.into(), false));
        assert_eq!(of(1), (SYSTEM.into(), false));
        // Its starter ended: still the person's.
        assert_eq!(of(20), ("program:lua".into(), true));
    }

    #[test]
    fn what_each_uses() {
        let started = [(10, "org.sefar.browser".to_string())];
        let mut t = Table::default();
        t.read(&text(100, 10), 1000, &known(&started), false);
        assert!(t.rows[0].cpu.0.is_empty(), "one reading says nothing");
        // Of 400 ticks on four CPUs, the browser's two processes had 60.
        t.read(&text(140, 30), 1400, &known(&started), false);
        let b = t.row("org.sefar.browser").unwrap();
        assert_eq!(b.cpu.last(), 150);
        assert_eq!((b.kib, b.pids.len()), (4096, 2));
        // The most any of its processes may do.
        assert_eq!((b.files, b.net, b.mic), (Files::Home, true, true));
        assert_eq!(t.top()[0].key, "org.sefar.browser");
        assert_eq!(t.rows[0].key, "org.sefar.browser", "the busy one is first");
        assert!(t.rows.iter().rev().take(4).all(|r| !r.theirs));
        // The browser ended.
        t.read(HEAD, 1800, &known(&started), false);
        assert!(t.rows.is_empty());
    }

    #[test]
    fn a_minute_is_kept() {
        let mut h = History::default();
        (0..100).for_each(|v| h.push(v));
        assert_eq!((h.0.len(), h.last(), h.max()), (KEPT, 99, 99));
        assert_eq!(h.mean(2), 98);
        assert_eq!(History::default().mean(5), 0);
    }

    #[test]
    fn figures_in_words() {
        assert_eq!(size(900), "900 KB");
        assert_eq!(size(212 * 1024), "212 MB");
        assert_eq!(size(1_500_000), "1.4 GB");
        assert_eq!(size(186 * 1_048_576), "186 GB");
        assert_eq!(speed(1_230_000), "1.2 MB/s");
        assert_eq!(speed(4_000), "4 KB/s");
        assert_eq!(speed(250_000_000), "250 MB/s");
        assert_eq!(
            drives("x\ndrives: read 512  written 1024 bytes\n"),
            Some((512, 1024))
        );
        assert_eq!(drives("cpu ticks: busy 1"), None);
        assert_eq!(card_name(0x8086, 0x0166), "Intel HD Graphics 4000");
        assert_eq!(card_name(0x10de, 0x1c82), "NVIDIA 10de:1c82");
    }
}
