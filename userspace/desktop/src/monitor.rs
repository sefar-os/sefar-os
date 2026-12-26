// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! System Monitor (docs/design/monitor): what the computer is doing now,
//! which program uses it, and the details of each part. The figures of the
//! last minute are read once a second (`Ui::monitor_refresh`); those of the
//! programs only while the window can be seen.

use crate::edit::Place;
use crate::page::{Page, card};
use crate::panes::{self, Kind};
use crate::theme::*;
use crate::usage::{self, Files, History, KEPT, Known, Row, Table};
use crate::userapps::{self, UserApp};
use crate::{Bar, Hit, Ui};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use gui::field::Field;
use gui::{Canvas, Rect, Sign, Style, label_width};
use libsefar as os;

const C_VIEW: u32 = 300;
const C_PART: u32 = 310;
const C_END: u32 = 320;
const C_END_YES: u32 = 321;
const C_END_NO: u32 = 322;
const C_DRIVER: u32 = 323;
/// The sheet itself, and what is behind it: a click there does nothing.
const C_SHEET: u32 = 324;
/// From a program back to the list, in a narrow window.
const C_LIST: u32 = 325;
const C_ROW: u32 = 1000;

const NOW: u8 = 0;
const PROGRAMS: u8 = 1;
const DETAILS: u8 = 2;

const CPU: usize = 0;
const MEMORY: usize = 1;
const CARD: usize = 2;
const DISK: usize = 3;
const NET: usize = 4;
const COLORS: [u32; 3] = [0x3B82F6, 0xD6569F, 0x3BA53A];

/// What is known of the graphics card's use.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Card {
    /// No driver is installed for it.
    #[default]
    Bare,
    /// Its driver does not measure.
    Silent,
    Measured,
}

/// Figures read once a second that are not kept for the minute.
#[derive(Default)]
struct Facts {
    model: String,
    card: String,
    driver: String,
    drawing: String,
    cached_kib: u64,
    /// The drive the person's files are on: KiB in all and free.
    drive: (u64, u64),
    reading: u64,
    writing: u64,
    received: u64,
    sent: u64,
}

pub struct Monitor {
    view: u8,
    part: usize,
    /// The program selected in Programs (its key in the table).
    pick: String,
    /// A program was chosen by a click. A window too narrow for the list and
    /// the program beside each other then shows the program alone.
    chosen: bool,
    /// The program is shown alone now.
    alone: bool,
    pub search: Field,
    /// The sheet that asks before a program is ended.
    ask: bool,
    /// Memory in thousandths, the processor and the card in hundredths,
    /// bytes a second of all drives, packets a second.
    parts: [History; 5],
    table: Table,
    /// The rows on the screen, as clicks number them.
    shown: Vec<String>,
    card: Card,
    facts: Facts,
    /// When the drives and the network were read last, and their totals.
    before: (u64, [u64; 4]),
    /// The plot on the screen, and the reading under the pointer.
    plot: Option<Rect>,
    tip: Option<usize>,
}

impl Default for Monitor {
    fn default() -> Self {
        Monitor {
            view: NOW,
            part: CPU,
            pick: String::new(),
            chosen: false,
            alone: false,
            search: Field::new(""),
            ask: false,
            parts: Default::default(),
            table: Table::default(),
            shown: Vec::new(),
            card: Card::Bare,
            facts: Facts::default(),
            before: (0, [0; 4]),
            plot: None,
            tip: None,
        }
    }
}

impl Monitor {
    /// What is looked at: another one starts at the top of its list.
    pub fn view_key(&self) -> String {
        format!("{}{}", self.view, self.part)
    }

    /// Typing goes into the search.
    pub fn searching(&self) -> bool {
        self.view == PROGRAMS && !self.ask && !self.alone
    }

    /// Escape: true if it closed something.
    pub fn escape(&mut self) -> bool {
        if core::mem::take(&mut self.ask) {
            return true;
        }
        if self.view == PROGRAMS && core::mem::take(&mut self.alone) {
            self.chosen = false;
            return true;
        }
        let some = self.view == PROGRAMS && !self.search.is_empty();
        if some {
            self.search.clear();
        }
        some
    }

    /// The pointer moved: the plot to draw again, if it shows another
    /// reading now.
    pub fn point(&mut self, x: i32, y: i32, over: bool) -> Option<Rect> {
        let r = self.plot?;
        let tip = (over && !self.ask && r.contains(x, y)).then(|| {
            let last = KEPT as i32 - 1;
            (((x - r.x) * last + r.w / 2) / r.w.max(1)).clamp(0, last) as usize
        });
        (tip != self.tip).then(|| {
            self.tip = tip;
            r.grow(12)
        })
    }
}

impl Ui {
    /// The window can be seen.
    fn monitor_open(&self) -> bool {
        self.wins
            .iter()
            .any(|w| !w.minimized && matches!(w.app, crate::apps::App::Monitor))
            && !self.locked
    }

    /// The programs started for the person, by their first process.
    fn started_programs(&self) -> Vec<(u64, String)> {
        let mut v = self.started.clone();
        v.extend(self.document_programs());
        for w in &self.wins {
            match &w.app {
                crate::apps::App::Term(t) => v.push((t.pid, TERMINAL.into())),
                crate::apps::App::Chat(c) => v.push((c.pid, ASSISTANT.into())),
                _ => {}
            }
        }
        v
    }

    /// Once a second, after the top bar's figures.
    pub fn monitor_refresh(&mut self, sched: &str, net: &os::NetInfo) {
        let m = &mut self.monitor;
        m.parts[CPU].push(self.cpu.1 * 10);
        m.parts[MEMORY].push(self.mem_hist.last().copied().unwrap_or(0));
        m.parts[CARD].push(self.gpu.map_or(0, |g| g.1 * 10));
        // The drives and the network: what changed since the last reading.
        let now = os::uptime_ms();
        let (read, written) = usage::drives(sched).unwrap_or_default();
        let totals = [read, written, net.rx_frames, net.tx_frames];
        let (at, was) = m.before;
        let ms = now.saturating_sub(at).max(1);
        let rate = |i: usize| totals[i].saturating_sub(was[i]) * 1000 / ms;
        if at != 0 {
            let f = &mut m.facts;
            (f.reading, f.writing) = (rate(0), rate(1));
            (f.received, f.sent) = (rate(2), rate(3));
            m.parts[DISK].push((rate(0) + rate(1)).min(u32::MAX as u64) as u32);
            m.parts[NET].push((rate(2) + rate(3)) as u32);
        }
        m.before = (now, totals);
        if !self.monitor_open() {
            self.monitor.table = Table::default();
            return;
        }
        let started = self.started_programs();
        let known = Known {
            desktop: os::getpid(),
            person: self.user_uid,
            started: &started,
        };
        let text = os::users::read_file("/proc/sefar-programs").unwrap_or_default();
        let all = self.cpu.0.0 + self.cpu.0.1;
        let over = matches!(self.hover, Hit::App(_, c) if c >= C_ROW);
        self.monitor.table.read(&text, all, &known, over);
        let live = |pid: u64| {
            self.monitor
                .table
                .rows
                .iter()
                .any(|r| r.pids.contains(&pid))
        };
        self.started.retain(|(pid, _)| live(*pid));
        let measured = self.gpu.is_some();
        self.monitor.read_facts(measured, now);
    }

    /// A click in the window; the index of the window it left on top.
    pub fn monitor_click(&mut self, code: u32) {
        let m = &mut self.monitor;
        match code {
            C_SHEET => {}
            C_END => m.ask = true,
            C_END_NO => m.ask = false,
            C_LIST => m.chosen = false,
            C_END_YES => {
                m.ask = false;
                let key = m.pick.clone();
                self.end_program(&key);
            }
            C_DRIVER => {
                self.open(crate::A_FILES);
            }
            _ if code >= C_ROW => {
                if let Some(key) = m.shown.get((code - C_ROW) as usize) {
                    m.pick = key.clone();
                    m.chosen = true;
                    m.view = PROGRAMS;
                }
            }
            _ if (C_PART..C_PART + 5).contains(&code) => {
                m.view = DETAILS;
                m.part = (code - C_PART) as usize;
            }
            _ if (C_VIEW..C_VIEW + 3).contains(&code) => {
                m.view = (code - C_VIEW) as u8;
                m.chosen = false;
            }
            _ => {}
        }
    }

    /// End every process of a program the person started, and close the
    /// windows it leaves behind.
    fn end_program(&mut self, key: &str) {
        let Some(row) = self.monitor.table.row(key).filter(|r| r.theirs) else {
            return;
        };
        let pids = row.pids.clone();
        os::audit(&format!(
            "program ended in System Monitor: {key} ({} processes)",
            pids.len()
        ));
        for pid in pids {
            let _ = os::kill(pid);
        }
        for i in (0..self.wins.len()).rev() {
            let gone = match &self.wins[i].app {
                crate::apps::App::Term(_) => key == TERMINAL,
                crate::apps::App::Chat(_) => key == ASSISTANT,
                _ => false,
            };
            if gone {
                self.close(i);
            }
        }
    }
}

const TERMINAL: &str = "terminal";
const ASSISTANT: &str = "assistant";

impl Monitor {
    fn read_facts(&mut self, measured: bool, now: u64) {
        let read = |p: &str| os::users::read_file(p).unwrap_or_default();
        let after = |text: &str, key: &str| -> Option<String> {
            let l = text.lines().find_map(|l| l.strip_prefix(key))?;
            Some(l.trim_start_matches([' ', '\t', ':']).trim_end().into())
        };
        let f = &mut self.facts;
        if f.model.is_empty() {
            f.model = after(&read("/proc/cpuinfo"), "model name").unwrap_or_default();
            // The trade marks and the clock only make the name longer.
            for junk in ["(R)", "(TM)", " CPU", " Processor"] {
                f.model = f.model.replace(junk, "");
            }
            if let Some(at) = f.model.find(" @") {
                f.model.truncate(at);
            }
        }
        if f.card.is_empty()
            && let Some((_, vendor, device)) = os::first_display()
        {
            f.card = usage::card_name(vendor, device);
        }
        let display = read("/proc/sefar-display");
        self.card = match (measured, display.contains("driver pid ")) {
            (_, false) => Card::Bare,
            (true, _) => Card::Measured,
            _ => Card::Silent,
        };
        f.driver = after(&display, "package ")
            .map(|p| p.replace("org.sefar.driver.", ""))
            .unwrap_or_default();
        f.drawing = after(&read("/proc/sefar-gpu"), "programs open")
            .and_then(|l| l.split(' ').next().map(String::from))
            .unwrap_or_default();
        // The free space is counted slowly on some drives.
        if f.drive.0 == 0 || now / 1000 % 10 == 0 {
            f.cached_kib = after(&read("/proc/meminfo"), "Cached")
                .and_then(|l| l.split(' ').next()?.parse().ok())
                .unwrap_or(0);
            let root = ["/data", "/disk"].into_iter();
            f.drive = root
                .filter_map(|p| os::disk_space(p).ok())
                .find(|d| d.0 > 0)
                .map_or((0, 0), |(all, free)| (all / 1024, free / 1024));
        }
    }
}

fn name_of(p: &Page, part: usize) -> &'static str {
    match part {
        CPU => p.tr("Processor", "المعالج"),
        MEMORY => p.tr("Memory", "الذاكرة"),
        CARD => p.tr("Graphics card", "كرت الشاشة"),
        DISK => p.tr("Disk", "القرص"),
        _ => p.tr("Network", "الشبكة"),
    }
}

/// A program's name and icon.
fn who<'a>(key: &'a str, apps: &'a [UserApp], l: Lang) -> (&'a str, Icon, Option<&'a [u8]>) {
    let own = match key {
        TERMINAL => (tr(l, "Terminal", "الطرفية"), Icon::Terminal),
        ASSISTANT => (tr(l, "Assistant", "المساعد"), Icon::Agent),
        usage::DESKTOP => (tr(l, "Desktop", "سطح المكتب"), Icon::Apps),
        usage::SOUND => (tr(l, "Sound service", "خدمة الصوت"), Icon::Sound),
        usage::CARD => (tr(l, "Card driver", "تعريف كرت الشاشة"), Icon::Display),
        usage::SYSTEM => (tr(l, "System services", "خدمات النظام"), Icon::Settings),
        _ => {
            if let Some(name) = key.strip_prefix(usage::OTHER) {
                return (name, Icon::App, None);
            }
            let app = apps.iter().find(|a| a.id == key);
            let icon = match key {
                userapps::BROWSER_ID => Icon::Browser,
                crate::documents::EDITOR_ID => Icon::Editor,
                crate::documents::IMAGES_ID => Icon::Images,
                _ => Icon::App,
            };
            let own = (icon == Icon::App).then(|| app?.icon.as_deref()).flatten();
            return (app.map_or(key, |a| a.title(l == Lang::Ar)), icon, own);
        }
    };
    (own.0, own.1, None)
}

fn draw_who(s: &mut Canvas, w: &(&str, Icon, Option<&[u8]>), r: Rect) {
    match w.2 {
        Some(px) => userapps::draw_icon(s, px, r.x, r.y, r.w),
        None => icon(s, w.1, r.x, r.y, r.w, false),
    }
}

/// The points of `h` in `r`, `top` being the height of the plot.
fn points(h: &History, r: Rect, top: u32) -> Vec<(i32, i32)> {
    let from = KEPT - h.0.len();
    let at = |(i, v): (usize, &u32)| {
        let x = r.x * 16 + r.w * 16 * (from + i) as i32 / (KEPT as i32 - 1);
        let up = (r.h as i64 * 16 * (*v).min(top) as i64 / top.max(1) as i64) as i32;
        (x, (r.y + r.h) * 16 - up)
    };
    h.0.iter().enumerate().map(at).collect()
}

/// A small line without a scale.
fn spark(s: &mut Canvas, h: &History, r: Rect, top: u32, c: u32) {
    let r = Rect::new(r.x + 1, r.y + 3, r.w - 2, r.h - 6);
    s.curve(&points(h, r, top), c, false, None);
}

/// The lines of the last minute on their grid, in percent.
fn plot(s: &mut Canvas, p: &Page, r: Rect, lines: &[(usize, &History)], tip: Option<usize>) {
    for i in 0..=4 {
        panes::hair(s, Rect::new(r.x, r.y + r.h * i / 4, r.w, 1));
    }
    let muted = palette().muted;
    for (i, t) in ["100%", "50%", "0%"].into_iter().enumerate() {
        s.label(
            Style::Small,
            r.x + r.w + 14,
            r.y + r.h * i as i32 / 2 - 8,
            t,
            muted,
        );
    }
    ends(s, p, r);
    for (part, h) in lines {
        let pts = points(h, r, 1000);
        let floor = (lines.len() == 1).then_some(r.y + r.h);
        s.curve(&pts, COLORS[*part], true, floor);
    }
    let Some(i) = tip else { return };
    let x = r.x + r.w * i as i32 / (KEPT as i32 - 1);
    s.shade(Rect::new(x, r.y, 1, r.h), muted, 255);
    let ago = KEPT - 1 - i;
    let when = match (ago, p.rtl) {
        (0, _) => String::from(p.tr("now", "الآن")),
        (_, true) => format!("قبل {ago} ث"),
        _ => format!("{ago} s ago"),
    };
    let rows: Vec<(u32, &str, String)> = lines
        .iter()
        .filter_map(|(part, h)| {
            let v = h.0.get((i + h.0.len()).checked_sub(KEPT)?)?;
            Some((
                COLORS[*part],
                name_of(p, *part),
                format!("{}%", v.div_ceil(10)),
            ))
        })
        .collect();
    let w = rows
        .iter()
        .map(|(_, n, v)| 42 + label_width(Style::Small, n) + label_width(Style::Small, v))
        .chain([22 + label_width(Style::Small, &when)])
        .max()
        .unwrap_or(0);
    let h = 14 + 19 * (rows.len() as i32 + 1);
    let left = if i < KEPT * 6 / 10 {
        x + 12
    } else {
        x - 12 - w
    };
    let b = Rect::new(left, r.y + 6, w, h);
    panes::draw(s, b, 12, Kind::Menu);
    let q = p.part(b);
    q.start(s, Style::Small, q.at(11, 7, w - 22, 19), &when, muted);
    for (n, (c, name, v)) in rows.iter().enumerate() {
        let row = q.at(11, 26 + 19 * n as i32, w - 22, 19);
        let dot = q.at(11, 0, 8, 8);
        s.disc(dot.x + 4, row.y + 9, 3, *c, 255);
        let text = q.at(25, 26 + 19 * n as i32, w - 36, 19);
        q.start(s, Style::Small, text, name, palette().soft);
        q.end(s, Style::Small, text, v, palette().text);
    }
}

/// "A minute ago" and "now" under a plot.
fn ends(s: &mut Canvas, p: &Page, r: Rect) {
    let (y, c) = (r.y + r.h + 5, palette().muted);
    s.label(Style::Small, r.x, y, p.tr("a minute ago", "قبل دقيقة"), c);
    s.label_right(Style::Small, r.x + r.w, y, p.tr("now", "الآن"), c);
}

/// A name, a big figure and a small line under it; its width.
struct Key<'a> {
    dot: Option<u32>,
    name: &'a str,
    value: String,
    note: String,
    off: bool,
}

impl Key<'_> {
    fn width(&self, notes: bool) -> i32 {
        let dot = if self.dot.is_some() { 17 } else { 0 };
        let note = if notes {
            label_width(Style::Small, &self.note)
        } else {
            0
        };
        (label_width(Style::Body, self.name) + dot)
            .max(label_width(Style::Title, &self.value))
            .max(note)
            + 2
    }
    fn draw(&self, s: &mut Canvas, p: &Page, x: i32, y: i32, notes: bool) -> Rect {
        let w = self.width(notes);
        let r = p.at(x, y, w, if notes { 70 } else { 54 });
        let q = p.part(r);
        let k = palette();
        let mut lead = 0;
        if let Some(c) = self.dot {
            let d = q.at(0, 6, 9, 9);
            s.disc(d.x + 4, d.y + 4, 4, if self.off { k.muted } else { c }, 255);
            lead = 17;
        }
        let (name, value) = if self.off {
            (k.muted, k.muted)
        } else {
            (k.soft, k.text)
        };
        q.start(s, Style::Body, q.at(lead, 0, w - lead, 20), self.name, name);
        q.start(s, Style::Title, q.at(0, 20, w, 32), &self.value, value);
        if notes {
            q.start(s, Style::Small, q.at(0, 53, w, 16), &self.note, k.muted);
        }
        r
    }
}

/// What the window is drawn with besides its own state.
pub struct With<'a> {
    pub apps: &'a [UserApp],
    pub picture: (i32, i32),
    pub wifi: bool,
    pub online: bool,
    pub window: usize,
    pub id: u64,
    pub scroll: i32,
    pub focused: bool,
    pub hover: Hit,
    pub l: Lang,
}

type Hits = Vec<(Rect, Hit)>;

/// Between the pieces of the window, and how tall the row of pages is.
const GAP: i32 = 8;
const TOOLS: i32 = 52;

pub fn draw(s: &mut Canvas, hits: &mut Hits, c: Rect, m: &mut Monitor, w: &With) -> Option<Bar> {
    let p = Page::new(Rect::new(c.x + 8, c.y, c.w - 16, c.h - 8), w.l);
    m.plot = None;
    m.alone = false;
    m.shown.clear();
    // The three pages.
    let small = p.c.w < 460;
    let tabs = [
        p.tr("Now", "الآن"),
        p.tr("Programs", "البرامج"),
        p.tr("Details", "التفاصيل"),
    ];
    let tw = Page::segments_width(&tabs, if small { 13 } else { 20 });
    let r = p.at(3, 7, tw, 36);
    let hit = |i: usize| Hit::App(w.window, C_VIEW + i as u32);
    let hot = (0..3).find(|i| w.hover == hit(*i));
    let all = p.segments(s, r, &tabs, &[], m.view as usize, hot);
    for (i, r) in all.into_iter().enumerate() {
        hits.push((r, hit(i)));
    }
    let rest = p.part(p.at(3 + tw + GAP, 7, p.c.w - tw - 6 - GAP, 36));
    match m.view {
        PROGRAMS => draw_programs(s, hits, &p, &rest, m, w),
        DETAILS => {
            draw_details(s, hits, &p, m, w);
            None
        }
        _ => {
            state(s, &rest, m, w);
            draw_now(s, hits, &p, m, w);
            None
        }
    }
}

fn percent(h: &History) -> String {
    format!("{}%", h.last().div_ceil(10))
}

/// Used and installed memory, "4.2 / 8 GB".
fn memory_line() -> (u64, u64, String) {
    let i = os::sysinfo();
    let used = i.mem_total_kib - i.mem_free_kib.min(i.mem_total_kib);
    let line = format!("{} / {}", usage::size(used), usage::size(i.mem_total_kib));
    (used, i.mem_total_kib, line)
}

/// How the computer is, in words, beside the pages.
fn state(s: &mut Canvas, p: &Page, m: &Monitor, w: &With) {
    let k = palette();
    let (cpu, mem) = (m.parts[CPU].mean(5), m.parts[MEMORY].last());
    let state = if mem >= 880 {
        p.tr("Memory is almost full", "الذاكرة تكاد تمتلئ")
    } else if cpu >= 600 {
        p.tr("Your computer is busy", "جهازك مشغول")
    } else {
        p.tr("Your computer is at ease", "جهازك مرتاح")
    };
    let sw = label_width(Style::Heading, state) + 2;
    p.start(
        s,
        Style::Heading,
        p.at(10, 0, sw.min(p.c.w - 10), 36),
        state,
        k.text,
    );
    let top = m.table.top();
    let Some(first) = top.first().filter(|r| r.cpu.mean(5) >= 5) else {
        return;
    };
    let name = who(&first.key, w.apps, p.l).0;
    let t = match p.rtl {
        true => format!("الأكثر استعمالًا الآن: {name}"),
        false => format!("{name} is using it the most"),
    };
    let room = p.c.w - sw - 22;
    if room >= 120 {
        p.start(s, Style::Body, p.at(22 + sw, 0, room, 36), &t, k.soft);
    }
}

fn draw_now(s: &mut Canvas, hits: &mut Hits, p: &Page, m: &mut Monitor, w: &With) {
    let k = palette();
    let (cw, ch) = (p.c.w, p.c.h);
    let (narrow, small) = (cw < 760, cw < 460);
    let top: Vec<String> = m
        .table
        .top()
        .iter()
        .take(3)
        .map(|r| r.key.clone())
        .collect();
    // Under the chart: the drive and the network, and the programs that use
    // it most. In a narrow window these stand in a row of their own. What
    // does not fit a low window gives way.
    let room = ch - TOOLS - GAP - 210;
    let low = match room {
        ..100 => 0,
        _ if narrow => 112,
        r => r.min(211),
    };
    let list = if narrow && room >= low + GAP + 130 {
        130
    } else {
        0
    };
    let used = [low, list].into_iter().filter(|h| *h > 0).map(|h| h + GAP);
    let sheet = p.at(0, TOOLS, cw, ch - TOOLS - used.sum::<i32>());
    card(s, sheet);
    let threads = os::sysinfo().cpus;
    let keys = [
        Key {
            dot: Some(COLORS[CPU]),
            name: name_of(p, CPU),
            value: percent(&m.parts[CPU]),
            note: match p.rtl {
                true => format!("{threads} خيوط معالجة"),
                false => format!("{threads} threads"),
            },
            off: false,
        },
        Key {
            dot: Some(COLORS[MEMORY]),
            name: name_of(p, MEMORY),
            value: percent(&m.parts[MEMORY]),
            note: memory_line().2,
            off: false,
        },
        Key {
            dot: Some(COLORS[CARD]),
            name: name_of(p, CARD),
            value: match m.card {
                Card::Measured => percent(&m.parts[CARD]),
                _ => "—".into(),
            },
            note: match m.card {
                Card::Measured => m.facts.card.clone(),
                Card::Silent => p
                    .tr("Its driver does not measure this", "تعريفه لا يقيس هذا")
                    .into(),
                Card::Bare => p.tr("No driver installed", "التعريف غير مثبّت").into(),
            },
            off: m.card != Card::Measured,
        },
    ];
    let q = p.part(sheet);
    let side = if small { 14 } else { 20 };
    let mut x = side;
    for (i, key) in keys.iter().enumerate() {
        let r = key.draw(s, &q, x, 14, !small);
        hits.push((r, Hit::App(w.window, C_PART + i as u32)));
        x += r.w
            + if small {
                18
            } else if narrow {
                30
            } else {
                50
            };
    }
    let above = if small { 82 } else { 100 };
    let r = Rect::new(sheet.x + 20, sheet.y + above, cw - 90, sheet.h - above - 32);
    if r.h >= 30 {
        let mut lines = alloc::vec![(CPU, &m.parts[CPU]), (MEMORY, &m.parts[MEMORY])];
        if m.card == Card::Measured {
            lines.push((CARD, &m.parts[CARD]));
        }
        plot(s, p, r, &lines, m.tip);
        m.plot = Some(r);
    }
    if low == 0 {
        return;
    }
    let y = ch - low;
    let tile = if narrow { (cw - GAP) / 2 } else { 236 };
    for i in 0..2 {
        let q = p.part(p.at(i * (tile + GAP), y, tile, low));
        card(s, q.c);
        let (name, note) = if i == 0 {
            let free = usage::size(m.facts.drive.1);
            let note = match p.rtl {
                true => format!("{free} حرة"),
                false => format!("{free} free"),
            };
            (name_of(p, DISK), note)
        } else {
            (name_of(p, NET), network(p, w).into())
        };
        let wide = tile - 32;
        q.start(s, Style::Strong, q.at(16, 13, wide, 20), name, k.text);
        q.start(s, Style::Small, q.at(16, 35, wide, 18), &note, k.soft);
        let h = &m.parts[DISK + i as usize];
        // Not every whisper is a peak.
        let least = if i == 0 { 1_000_000 } else { 50 };
        let tall = (low - 74).min(74);
        spark(
            s,
            h,
            q.at(16, low - 14 - tall, wide, tall),
            h.max().max(least),
            k.soft,
        );
        hits.push((q.c, Hit::App(w.window, C_PART + (DISK as u32) + i as u32)));
    }
    // The programs that use it most.
    let r = if narrow {
        p.at(0, y - GAP - list, cw, list)
    } else {
        p.at(2 * (tile + GAP), y, cw - 2 * (tile + GAP), low)
    };
    if top.is_empty() || (narrow && list == 0) {
        return;
    }
    card(s, r);
    let q = p.part(r);
    let step = (r.h - 16) / top.len() as i32;
    let scale = m.table.highest();
    for (i, key) in top.into_iter().enumerate() {
        let tall = step.min(44);
        let y = 8 + step * i as i32 + (step - tall) / 2;
        let q = p.part(q.at(9, y, r.w - 18, tall));
        let Some(row) = m.table.row(&key) else {
            continue;
        };
        draw_row(s, hits, &q, row, m.shown.len(), scale, false, w);
        m.shown.push(key);
    }
}

fn network(p: &Page, w: &With) -> &'static str {
    match (w.online, w.wifi) {
        (false, _) => p.tr("Not connected", "غير متصل"),
        (_, true) => p.tr("Connected · Wi-Fi", "متصل · Wi-Fi"),
        _ => p.tr("Connected · cable", "متصل · سلك"),
    }
}

/// Where a row's columns stand: the name's width, the line's place and
/// width (0: too narrow for it), the processor's and the memory's places.
fn columns(w: i32) -> (i32, i32, i32, i32, i32) {
    let small = w < 400;
    let gap = if small { 10 } else { 14 };
    let (cpu, mem) = if small { (46, 70) } else { (50, 74) };
    let at_mem = w - 9 - mem;
    let at_cpu = at_mem - gap - cpu;
    let room = at_cpu - gap - (9 + 24 + 14);
    if small {
        return (room, 0, 0, at_cpu, at_mem);
    }
    let line = 190.min(room * 4 / 9);
    (room - gap - line, at_cpu - gap - line, line, at_cpu, at_mem)
}

#[allow(clippy::too_many_arguments)]
fn draw_row(
    s: &mut Canvas,
    hits: &mut Hits,
    q: &Page,
    row: &Row,
    at: usize,
    scale: u32,
    on: bool,
    w: &With,
) {
    let k = palette();
    let h = q.c.h;
    let hit = Hit::App(w.window, C_ROW + at as u32);
    if on {
        panes::chosen(s, q.c, 12);
    } else if w.hover == hit {
        panes::hovered(s, q.c, 12);
    }
    let (name_w, line, line_w, cpu, mem) = columns(q.c.w);
    let me = who(&row.key, w.apps, q.l);
    draw_who(s, &me, q.at(9, (h - 24) / 2, 24, 24));
    q.start(s, Style::Body, q.at(47, 0, name_w, h), me.0, k.text);
    if line_w > 0 {
        let r = q.at(line, (h - 28) / 2, line_w, 28);
        spark(s, &row.cpu, r, scale, COLORS[CPU]);
    }
    let r = q.at(cpu, 0, mem - 10 - cpu, h);
    q.end(s, Style::Strong, r, &percent(&row.cpu), k.text);
    let r = q.at(mem, 0, q.c.w - 9 - mem, h);
    q.end(s, Style::Body, r, &usage::size(row.kib), k.text);
    hits.push((q.c, hit));
}

/// The search, at the end of the row of pages.
fn search(s: &mut Canvas, hits: &mut Hits, p: &Page, r: Rect, m: &Monitor, w: &With) {
    let hint = p.tr("Search programs", "ابحث عن برنامج");
    let inside = p.field(s, r, &m.search, w.focused, Some(Sign::Find), hint);
    hits.push((inside, Hit::Field(Place::Monitor(w.id))));
}

fn draw_programs(
    s: &mut Canvas,
    hits: &mut Hits,
    p: &Page,
    rest: &Page,
    m: &mut Monitor,
    w: &With,
) -> Option<Bar> {
    let k = palette();
    let (cw, ch) = (p.c.w, p.c.h);
    let pane = if cw >= 720 { 300 } else { 0 };
    if pane == 0 && m.chosen && m.table.row(&m.pick).is_some() {
        m.alone = true;
        let t = p.tr("All programs", "كل البرامج");
        let bw = Page::button_width(true, t);
        let (r, top) = if rest.c.w >= bw {
            (rest.at(rest.c.w - bw, 0, bw, 36), TOOLS)
        } else {
            (p.at(3, TOOLS, bw, 36), TOOLS + 44)
        };
        let hit = Hit::App(w.window, C_LIST);
        p.button(s, r, Kind::Ctl, Some(p.back()), t, w.hover == hit, false);
        hits.push((r, hit));
        let scale = m.table.highest();
        draw_pane(s, hits, &p.part(p.at(0, top, cw, ch - top)), m, scale, w);
        if m.ask {
            draw_ask(s, hits, p, m, w);
        }
        return None;
    }
    let mut top = TOOLS;
    if rest.c.w >= 180 {
        let fw = rest.c.w.min(240);
        search(s, hits, p, rest.at(rest.c.w - fw, 0, fw, 36), m, w);
    } else {
        search(s, hits, p, p.at(3, TOOLS, cw - 6, 36), m, w);
        top += 44;
    }
    let less = if pane > 0 { pane + GAP } else { 0 };
    let list = p.part(p.at(0, top, cw - less, ch - top));
    card(s, list.c);
    // The columns' names.
    let rw = list.c.w - 18;
    let (name_w, line, line_w, cpu, mem) = columns(rw);
    let small = |s: &mut Canvas, x: i32, w: i32, t: &str, end: bool| {
        let r = list.at(9 + x, 6, w, 30);
        if end {
            list.end(s, Style::Small, r, t, k.soft);
        } else {
            list.start(s, Style::Small, r, t, k.soft);
        }
    };
    small(s, 47, name_w, p.tr("Program", "البرنامج"), false);
    if line_w > 0 {
        small(s, line, line_w, p.tr("Last minute", "آخر دقيقة"), false);
    }
    // Beside no line there is room for a short name only.
    let cpu_name = if line_w == 0 {
        p.tr("CPU", "المعالج")
    } else {
        name_of(p, CPU)
    };
    small(s, cpu - 24, mem - 10 - cpu + 24, cpu_name, true);
    small(s, mem, rw - 9 - mem, name_of(p, MEMORY), true);
    panes::hair(s, list.at(18, 37, list.c.w - 36, 1));
    // The programs.
    let want = m.search.text().to_lowercase();
    let mut keys: Vec<String> = Vec::new();
    for r in &m.table.rows {
        let named = |l| who(&r.key, w.apps, l).0.to_lowercase().contains(&want);
        if want.is_empty() || named(Lang::En) || named(Lang::Ar) {
            keys.push(r.key.clone());
        }
    }
    // The pane shows, and ends, only a program that is in the list.
    if !keys.contains(&m.pick) {
        m.pick = keys.first().cloned().unwrap_or_default();
        m.ask = false;
        m.chosen = false;
    }
    let fits = ((list.c.h - 50) / 40).max(1);
    let first = w.scroll.clamp(0, (keys.len() as i32 - fits).max(0));
    let scale = m.table.highest();
    if keys.is_empty() {
        let t = p.tr("No program has this name", "لا برنامج بهذا الاسم");
        let r = list.at(18, 46, list.c.w - 36, 40);
        list.start(s, Style::Body, r, t, k.soft);
    }
    // The bar takes its place from the rows only when there is one.
    let long = keys.len() as i32 > fits;
    let shown = keys.iter().enumerate().skip(first as usize);
    for (i, key) in shown.take(fits as usize) {
        let q = p.part(list.at(9, 42 + 40 * (i as i32 - first), rw, 40));
        if let Some(row) = m.table.row(key) {
            draw_row(s, hits, &q, row, m.shown.len(), scale, *key == m.pick, w);
            m.shown.push(key.clone());
        }
    }
    let bar = Bar {
        track: list.at(list.c.w - 11, 42, 12, fits * 40),
        total: if long { keys.len() as i32 } else { 0 },
        visible: fits,
        pos: first,
        step: 1,
    };
    if pane > 0 && m.table.row(&m.pick).is_some() {
        let r = p.at(cw - pane, top, pane, ch - top);
        draw_pane(s, hits, &p.part(r), m, scale, w);
    }
    if m.ask {
        draw_ask(s, hits, p, m, w);
    }
    Some(bar)
}

/// The selected program: its line, what it may do, and ending it.
fn draw_pane(s: &mut Canvas, hits: &mut Hits, p: &Page, m: &Monitor, scale: u32, w: &With) {
    let k = palette();
    card(s, p.c);
    let Some(row) = m.table.row(&m.pick) else {
        return;
    };
    let me = who(&row.key, w.apps, p.l);
    let wide = p.c.w - 36;
    draw_who(s, &me, p.at(18, 18, 44, 44));
    p.start(s, Style::Heading, p.at(74, 17, wide - 56, 26), me.0, k.text);
    let by = match row.theirs {
        true => p.tr("Opened by you", "فتحته أنت"),
        false => p.tr("Part of the system", "جزء من النظام"),
    };
    p.start(s, Style::Small, p.at(74, 44, wide - 56, 18), by, k.soft);
    spark(s, &row.cpu, p.at(18, 74, wide, 64), scale, COLORS[CPU]);
    let (mut x, y) = (18, 150);
    for (name, value) in [
        (name_of(p, CPU), percent(&row.cpu)),
        (name_of(p, MEMORY), usage::size(row.kib)),
    ] {
        let vw = label_width(Style::Title, &value).max(label_width(Style::Small, name)) + 2;
        p.start(s, Style::Small, p.at(x, y, vw, 18), name, k.soft);
        p.start(s, Style::Title, p.at(x, y + 18, vw, 32), &value, k.text);
        x += vw + 28;
    }
    if !row.theirs {
        let t = p.tr(
            "The system needs it, so it cannot be ended here.",
            "النظام يحتاجه، فلا يمكن إنهاؤه من هنا.",
        );
        let n = gui::breaks(Style::Small, t, wide).len() as i32 + 1;
        let r = p.at(18, p.c.h - 16 - 20 * n, wide, 0);
        p.lines(s, Style::Small, r, 20, t, k.soft);
        return;
    }
    let bottom = p.c.h - 16 - 42;
    let y = y + 62;
    if y + 24 + 102 <= bottom - 8 {
        let t = p.tr("What it may do", "ما يُسمح له به");
        p.start(s, Style::Strong, p.at(18, y, wide, 20), t, k.text);
        let no = error_text();
        let rights = [
            (
                p.tr("Files", "الملفات"),
                match row.files {
                    Files::Given => p.tr("Only what you opened", "ما فتحته أنت فقط"),
                    Files::Reads => p.tr("Reads only", "قراءة فقط"),
                    Files::Home => p.tr("Changes yours only", "يغيّر ملفاتك فقط"),
                    Files::All => p.tr("All", "كلها"),
                },
                k.text,
            ),
            (
                p.tr("Network", "الشبكة"),
                if row.net {
                    p.tr("Allowed", "مسموحة")
                } else {
                    p.tr("Refused", "ممنوعة")
                },
                if row.net { success_text() } else { no },
            ),
            (
                p.tr("Microphone", "الميكروفون"),
                if row.mic {
                    p.tr("Allowed", "مسموح")
                } else {
                    p.tr("Not allowed", "غير مسموح")
                },
                if row.mic { success_text() } else { k.text },
            ),
        ];
        for (i, (name, value, c)) in rights.into_iter().enumerate() {
            let y = y + 24 + 34 * i as i32;
            if i > 0 {
                panes::hair(s, p.at(18, y, wide, 1));
            }
            let r = p.at(18, y + 1, wide, 33);
            p.start(s, Style::Body, r, name, k.soft);
            p.end(s, Style::Body, r, value, c);
        }
    }
    let r = p.at(18, bottom, wide, 42);
    let hit = Hit::App(w.window, C_END);
    let t = p.tr("End program…", "إنهاء البرنامج…");
    p.button(s, r, Kind::Stop, None, t, w.hover == hit, false);
    hits.push((r, hit));
}

/// "End it?": what is not saved is lost.
fn draw_ask(s: &mut Canvas, hits: &mut Hits, p: &Page, m: &Monitor, w: &With) {
    let name = who(&m.pick, w.apps, p.l).0;
    let title = match p.rtl {
        true => format!("إنهاء {name}؟"),
        false => format!("End {name}?"),
    };
    let t = p.tr(
        "It closes at once. Anything you did not save in it is lost.",
        "يُغلق فورًا، ويضيع كل ما لم تحفظه فيه.",
    );
    let whole = Rect::new(p.c.x - 8, p.c.y, p.c.w + 16, p.c.h + 8);
    let hit = |code| Hit::App(w.window, code);
    hits.push((whole, hit(C_SHEET)));
    let answers = [
        (hit(C_END_NO), Kind::Press, p.tr("Cancel", "إلغاء")),
        (
            hit(C_END_YES),
            Kind::Stop,
            p.tr("End program", "إنهاء البرنامج"),
        ),
    ];
    crate::page::ask(s, hits, whole, p.l, &title, t, &answers, w.hover);
}

fn draw_details(s: &mut Canvas, hits: &mut Hits, p: &Page, m: &mut Monitor, w: &With) {
    let k = palette();
    let (cw, ch) = (p.c.w, p.c.h);
    let (narrow, small) = (cw < 760, cw < 460);
    // The five parts.
    let names: [&str; 5] = core::array::from_fn(|i| match i {
        CPU if small => p.tr("CPU", "المعالج"),
        CARD if small => p.tr("Card", "الكرت"),
        _ => name_of(p, i),
    });
    let least = Page::segments_width(&names, 6);
    let parts = Page::segments_width(&names, 18).min(cw - 6).max(least);
    let hit = |i: usize| Hit::App(w.window, C_PART + i as u32);
    let hot = (0..5).find(|i| w.hover == hit(*i));
    let all = p.segments(s, p.at(3, TOOLS, parts, 36), &names, &[], m.part, hot);
    for (i, r) in all.into_iter().enumerate() {
        hits.push((r, hit(i)));
    }
    let facts = facts(p, m, w);
    let columns = if narrow { 2 } else { 4 };
    let under = 20 + 50 * ((facts.len() as i32 + columns - 1) / columns);
    let top = TOOLS + 45;
    let sheet = p.at(0, top, cw, (ch - top - under - GAP).max(0));
    card(s, sheet);
    let side = if small { 14 } else { 20 };
    let foot = p.part(p.at(0, ch - under, cw, under));
    card(s, foot.c);
    for (i, (name, value)) in facts.iter().enumerate() {
        let (col, row) = (i as i32 % columns, i as i32 / columns);
        let fw = (cw - 2 * side - 24 * (columns - 1)) / columns;
        let r = foot.part(foot.at(side + col * (fw + 24), 10 + 50 * row, fw, 50));
        r.start(s, Style::Small, r.at(0, 5, fw, 18), name, k.soft);
        r.start(s, Style::Strong, r.at(0, 23, fw, 20), value, k.text);
    }
    let q = p.part(sheet);
    if m.part == CARD && m.card != Card::Measured {
        return draw_no_meter(s, hits, &q, m, w);
    }
    let h = &m.parts[m.part];
    let key = |name, value| Key {
        dot: None,
        name,
        value,
        note: String::new(),
        off: false,
    };
    let above = 14 + 54 + 16;
    let room = sheet.h - above - 32;
    if m.part >= DISK {
        let (name, value) = if m.part == DISK {
            (
                p.tr("Reading and writing", "القراءة والكتابة"),
                usage::speed(h.last() as u64),
            )
        } else {
            (
                p.tr("Received and sent", "المستقبَل والمرسل"),
                packets(p, h.last() as u64),
            )
        };
        key(name, value).draw(s, &q, side, 14, false);
        let r = Rect::new(sheet.x + 20, sheet.y + above, cw - 40, room);
        if room >= 30 {
            let least = if m.part == DISK { 1_000_000 } else { 50 };
            spark(s, h, r, h.max().max(least), k.soft);
            ends(s, p, r);
        }
        return;
    }
    let now = key(p.tr("In use now", "المستعمل الآن"), percent(h));
    let r = now.draw(s, &q, side, 14, false);
    let most = format!("{}%", h.max().div_ceil(10));
    let most = key(p.tr("Highest in the minute", "الأعلى في الدقيقة"), most);
    most.draw(s, &q, side + r.w + 50, 14, false);
    if room >= 30 {
        let r = Rect::new(sheet.x + 20, sheet.y + above, cw - 90, room);
        plot(s, p, r, &[(m.part, h)], m.tip);
        m.plot = Some(r);
    }
}

fn packets(p: &Page, n: u64) -> String {
    match p.rtl {
        true => format!("{n} حزمة/ث"),
        false => format!("{n} packets/s"),
    }
}

type Fact = (&'static str, String);

fn facts(p: &Page, m: &Monitor, w: &With) -> Vec<Fact> {
    let f = &m.facts;
    let or = |v: &str, other: &'static str| -> String {
        if v.is_empty() { other.into() } else { v.into() }
    };
    let i = os::sysinfo();
    let picture = format!("{} × {}", w.picture.0, w.picture.1);
    match m.part {
        CPU => {
            let up = i.uptime_ms / 60_000;
            alloc::vec![
                (p.tr("Model", "النوع"), or(&f.model, "—")),
                (
                    p.tr("Threads of the processor", "خيوط المعالجة"),
                    format!("{}", i.cpus)
                ),
                (
                    p.tr("Running for", "يعمل منذ"),
                    format!("{}:{:02}", up / 60, up % 60)
                ),
                (
                    p.tr("Running processes", "العمليات الجارية"),
                    format!("{}", i.processes)
                ),
            ]
        }
        MEMORY => {
            let (used, all, _) = memory_line();
            alloc::vec![
                (p.tr("Installed", "المركّبة"), usage::size(all)),
                (p.tr("Used", "المستعملة"), usage::size(used)),
                (p.tr("Free", "الحرة"), usage::size(all - used)),
                (
                    p.tr("Files kept ready", "ملفات جاهزة للسرعة"),
                    usage::size(f.cached_kib)
                ),
            ]
        }
        CARD => alloc::vec![
            (p.tr("Card", "الكرت"), or(&f.card, "—")),
            (
                p.tr("Driver", "التعريف"),
                match m.card {
                    Card::Bare => p.tr("None", "لا يوجد").into(),
                    _ => or(&f.driver, "—"),
                },
            ),
            (p.tr("Picture", "الصورة"), picture),
            match m.card {
                Card::Bare => (p.tr("Drawing done by", "من يرسم"), name_of(p, CPU).into()),
                _ => (
                    p.tr("Programs drawing with it", "برامج ترسم به"),
                    or(&f.drawing, "0")
                ),
            },
        ],
        DISK => alloc::vec![
            (p.tr("Size", "الحجم"), usage::size(f.drive.0)),
            (p.tr("Free", "الحرة"), usage::size(f.drive.1)),
            (p.tr("Reading", "القراءة"), usage::speed(f.reading)),
            (p.tr("Writing", "الكتابة"), usage::speed(f.writing)),
        ],
        _ => {
            let n = os::netinfo();
            let ip = n.ip as u32;
            let address = match w.online {
                true => format!(
                    "{}.{}.{}.{}",
                    ip >> 24,
                    ip >> 16 & 255,
                    ip >> 8 & 255,
                    ip & 255
                ),
                false => p.tr("None", "لا يوجد").into(),
            };
            alloc::vec![
                (p.tr("Address", "العنوان"), address),
                (p.tr("Received", "المستقبَلة"), packets(p, f.received)),
                (p.tr("Sent", "المرسلة"), packets(p, f.sent)),
                (p.tr("Lost", "المفقودة"), format!("{}", n.rx_dropped)),
            ]
        }
    }
}

/// The card's page while nothing measures it: why, and what to do.
fn draw_no_meter(s: &mut Canvas, hits: &mut Hits, p: &Page, m: &Monitor, w: &With) {
    let k = palette();
    let none = m.card == Card::Bare;
    let (title, text) = if none {
        (
            p.tr("No driver for this card", "لا تعريف لهذا الكرت"),
            p.tr(
                "The picture works without it, but the processor does all the drawing. Install the driver and its use shows here.",
                "الصورة تعمل دونه، لكن المعالج يرسم كل شيء وحده. ثبّت التعريف ليظهر استهلاك الكرت هنا.",
            ),
        )
    } else {
        (
            p.tr(
                "This driver does not measure use",
                "هذا التعريف لا يقيس الاستهلاك",
            ),
            p.tr(
                "The card works. A newer driver that measures its use will fill this page.",
                "الكرت يعمل. وعندما يصدر تعريف يقيس الاستهلاك يظهر الرسم هنا.",
            ),
        )
    };
    let wide = 470.min(p.c.w - 40);
    let cuts = gui::breaks(Style::Body, text, wide);
    let lines = cuts.len() as i32 + 1;
    let height = 60 + 36 + 24 * lines + if none { 50 } else { 0 };
    let mut y = p.c.y + ((p.c.h - height) / 2).max(4);
    let dots = 420.min(p.c.w * 8 / 10);
    let x0 = p.c.x + (p.c.w - dots) / 2;
    for i in 0..dots / 12 {
        s.disc(x0 + 6 + i * 12, y + 24, 1, k.muted, 255);
    }
    y += 60;
    s.label_center(Style::Heading, p.c.x, p.c.w, y, title, k.text);
    y += 36;
    let mut from = 0;
    for to in cuts.into_iter().chain([text.len()]) {
        s.label_center(Style::Body, p.c.x, p.c.w, y, text[from..to].trim(), k.soft);
        from = to;
        y += 24;
    }
    if none {
        let t = p.tr("Choose a driver file…", "اختر ملف التعريف…");
        let bw = label_width(Style::Strong, t) + 36;
        let r = Rect::new(p.c.x + (p.c.w - bw) / 2, y + 12, bw, 40);
        let hit = Hit::App(w.window, C_DRIVER);
        p.button(s, r, Kind::On, None, t, w.hover == hit, false);
        hits.push((r, hit));
    }
}
