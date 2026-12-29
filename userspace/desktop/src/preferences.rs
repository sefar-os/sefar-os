// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::Ui;
pub(super) const READING: u32 = 7272;
pub(crate) fn reading(level: usize) {
    gui::reading_font(include_bytes!("reading.font"), level);
}
const SEARCH: u32 = 7200;
const UP: u32 = 7201;
const DOWN: u32 = 7202;
const AUTO: u32 = 7203;
pub(super) const PHOTO: u32 = 7204;
pub(super) const TEST: u32 = 7205;
pub(super) const USB: u32 = 7206;
pub(super) const REVERSE: u32 = 7208;
pub(super) const CLOCK: u32 = 7209;
pub(super) const SECONDS: u32 = 7210;
pub(super) const TRASH: u32 = 7214;
pub(super) const MOTION: u32 = 7215;
pub(super) const CONTRAST: u32 = 7216;
pub(super) const DND: u32 = 7217;
pub(super) const NIGHT: u32 = 7218;
/// The buttons that open a menu of choices.
pub(super) const FROM: u32 = 7220;
pub(super) const UNTIL: u32 = 7221;
pub(super) const LOCK: u32 = 7225;
pub(super) const COPY: u32 = 7226;
/// From one app's page to the list of them.
const BACK: u32 = 7227;
pub(super) const SPEED: u32 = 7240;
pub(super) const PAD_SPEED: u32 = 7246;
/// How long a key is held before it repeats, and how fast then.
pub(super) const WAIT: u32 = 7252;
pub(super) const RATE: u32 = 7258;
/// Keyboards: use one, and have one or not (`KEYBOARDS`).
pub(super) const USE: u32 = 7264;
pub(super) const HAVE: u32 = 7268;
pub(super) const DARK: u32 = 7228;
pub(super) const REST: u32 = 7280;
pub(super) const ALLOW_NET: u32 = 7281;
pub(super) const ALLOW_SPAWN: u32 = 7282;
pub(super) const ONCE_NET: u32 = 7283;
pub(super) const LID: u32 = 7229;
/// Open window `code - OPEN` of the desktop.
pub(super) const OPEN: u32 = 7300;
/// Show a folder of the home, or a drive.
pub(super) const SHOW: u32 = 7320;
pub(super) const MEDIA: u32 = 7340;
/// A setting the search found: its place in `INDEX`.
pub(super) const FOUND: u32 = 7400;
/// The choices in the menus.
const FROM_AT: u32 = 7500;
const UNTIL_AT: u32 = 7530;
const DELAY_AT: u32 = 7560;
const DARK_AT: u32 = 7570;
const LID_AT: u32 = 7580;
pub(super) const REMOVE: u32 = 8000;
/// The page of an app: its place in the list, or `OWN_APP` and its place in
/// `pages::OWN`.
pub(super) const APP: u32 = 9000;
pub(super) const OWN_APP: u32 = 900;
/// Turn one app's notices on or off: its place in `tellers`.
pub(super) const TELLER: u32 = 7600;
const MOST_TELLERS: usize = 40;
const PICK: u32 = u32::MAX - 2;

/// How far the pointer goes, in hundredths of what the mouse says.
pub(super) const SPEEDS: [i32; 5] = [50, 75, 100, 150, 200];
/// A held key: milliseconds before it repeats, and between two.
pub(super) const WAITS: [u64; 5] = [250, 375, 500, 750, 1000];
pub(super) const RATES: [u64; 5] = [250, 150, 90, 50, 33];
/// The keyboards, in the order Alt+Shift goes through them: what stands in
/// the top bar, and their names.
pub(super) const KEYBOARDS: [(&str, &str, &str); 3] = [
    ("ع", "Arabic (101)", "العربية (101)"),
    ("EN", "English (US)", "الإنجليزية (US)"),
    ("FR", "French (AZERTY)", "الفرنسية (AZERTY)"),
];
/// What closing the lid does.
const LIDS: [(&str, &str); 3] = [
    ("Screen off and lock", "إطفاء الشاشة والقفل"),
    ("Screen off", "إطفاء الشاشة"),
    ("Nothing", "لا شيء"),
];
pub(super) fn lid_name(n: usize, l: Lang) -> &'static str {
    tr(l, LIDS[n].0, LIDS[n].1)
}
/// After how many minutes the screen goes dark or locks; 0: never.
const DELAYS: [u64; 7] = [1, 2, 5, 10, 15, 30, 0];

pub(super) fn delay_name(d: u64, l: Lang) -> String {
    match (d, l) {
        (0, _) => tr(l, "Never", "أبدًا").into(),
        (1, _) => tr(l, "After 1 minute", "بعد دقيقة").into(),
        (2, Lang::Ar) => "بعد دقيقتين".into(),
        (3..=10, Lang::Ar) => format!("بعد {d} دقائق"),
        (_, Lang::Ar) => format!("بعد {d} دقيقة"),
        _ => format!("After {d} minutes"),
    }
}

/// What the search looks in: (page, English, Arabic).
#[rustfmt::skip]
pub(super) const INDEX: &[(u32, &str, &str)] = &[
    (8, "Wi-Fi networks", "شبكات Wi-Fi"),
    (8, "Internet connection", "الاتصال بالإنترنت"),
    (8, "IP address, router, DNS", "عنوان IP والراوتر وDNS"),
    (8, "Card address (MAC)", "عنوان البطاقة (MAC)"),
    (8, "Address by hand", "عنوان يدوي"),
    (8, "Firewall and ports", "الجدار الناري والمنافذ"),
    (4, "Light or dark theme", "السمة الفاتحة أو الداكنة"),
    (4, "Accent color", "لون التمييز"),
    (4, "Liquid Glass and transparency", "الزجاج السائل والشفافية"),
    (4, "Wallpaper", "الخلفية"),
    (4, "Icons on the desktop", "الأيقونات على سطح المكتب"),
    (6, "Brightness", "السطوع"),
    (6, "Resolution of the screen", "دقة الشاشة"),
    (6, "Size of everything", "حجم كل شيء"),
    (7, "Volume and mute", "مستوى الصوت والكتم"),
    (7, "Speakers or HDMI", "السماعات أو HDMI"),
    (9, "Do not disturb", "عدم الإزعاج"),
    (9, "Quiet every night", "الهدوء كل ليلة"),
    (9, "A USB drive was connected", "توصيل فلاشة أو قرص USB"),
    (9, "Notices from apps", "إشعارات التطبيقات"),
    (10, "Text size", "حجم النص"),
    (10, "More contrast", "تباين أعلى"),
    (10, "Less motion", "حركة أقل"),
    (10, "No see-through glass", "بلا زجاج شفاف"),
    (11, "Keyboard layouts", "تخطيطات لوحة المفاتيح"),
    (12, "Direction of scrolling", "اتجاه التمرير"),
    (11, "French AZERTY keyboard", "لوحة AZERTY الفرنسية"),
    (11, "Holding a key, repeat", "إبقاء المفتاح مضغوطًا، التكرار"),
    (12, "Speed of the pointer", "سرعة المؤشر"),
    (13, "Battery", "البطارية"),
    (13, "Turn the screen off", "إطفاء الشاشة"),
    (13, "Closing the lid", "إغلاق الغطاء"),
    (13, "Lock by itself", "القفل التلقائي"),
    (1, "Language of the screens", "لغة الشاشات"),
    (14, "Time zone and city", "المنطقة الزمنية والمدينة"),
    (14, "Time from the internet", "الوقت من الإنترنت"),
    (14, "24 or 12 hours", "24 أو 12 ساعة"),
    (14, "Seconds in the clock", "الثواني في الساعة"),
    (15, "Installed apps and their size", "التطبيقات المثبّتة وأحجامها"),
    (15, "Remove an app", "إزالة تطبيق"),
    (16, "Free space on the disk", "المساحة الحرة على القرص"),
    (16, "Empty the Trash", "إفراغ المهملات"),
    (16, "USB drives", "وحدات USB"),
    (16, "Eject a USB drive", "إخراج فلاشة"),
    (17, "Install a new version", "تثبيت نسخة جديدة"),
    (5, "Accounts and passwords", "الحسابات وكلمات المرور"),
    (0, "What the assistant may do", "ما يُسمح للمساعد بفعله"),
    (3, "DeepSeek key", "مفتاح DeepSeek"),
    (2, "Computer name", "اسم الحاسوب"),
    (2, "Version of Sefar OS", "إصدار Sefar OS"),
    (2, "Processor and memory", "المعالج والذاكرة"),
];

/// As it is looked for: small letters, and one form for the letters that
/// Arabic writes in several.
fn plain_letters(t: &str) -> String {
    t.chars()
        .filter(|c| !matches!(c, '\u{64b}'..='\u{652}' | '\u{640}'))
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'أ' | 'إ' | 'آ' => 'ا',
            'ة' => 'ه',
            'ى' => 'ي',
            c => c,
        })
        .collect()
}

/// The app whose page is open.
pub(super) struct One {
    pub id: String,
    pub name: String,
    pub version: String,
    pub developer: String,
    /// The fingerprint of the key it is signed with.
    pub key: String,
    pub grant: String,
    pub rights: u64,
    pub size: u64,
    /// What it keeps in the home, where that is known.
    pub data: Option<u64>,
    count: Storage,
}

#[derive(Default)]
pub struct Preferences {
    pub(super) storage: Storage,
    pub(super) app: Option<One>,
    /// When what is counted was last shown.
    counted: u64,
    pub(super) search: String,
    first: usize,
    pub(super) focus: u32,
    pub(super) test: String,
    pub(crate) active: u64,
    pub(super) delay: u64,
    pub(crate) reading: usize,
    pub(crate) contrast: bool,
    pub(crate) reduced: bool,
    pub(super) dnd: bool,
    pub(super) night: bool,
    /// The quiet hours, from and until.
    pub(super) from: u32,
    pub(super) until: u32,
    auto: bool,
    pub(super) quiet: bool,
    /// Its place in `SPEEDS`, and what of a move is not made yet.
    pub(super) speed: usize,
    rest: (i32, i32),
    pub(super) pad_speed: usize,
    /// A touchpad moved the pointer once: it has a speed of its own.
    pub(super) pad: bool,
    pub(super) wait: usize,
    pub(super) rate: usize,
    /// When the key held now was pressed, and when it last counted.
    pressed: (u64, u64, u64),
    /// Which of `KEYBOARDS` Alt+Shift goes through.
    pub(super) have: [bool; 3],
    /// The Latin keyboard is the French one, and its accent that waits.
    pub(crate) french: bool,
    pub(crate) accent: Option<char>,
    /// Minutes until the screen goes dark.
    pub(super) dark_after: u64,
    pub(super) lid: usize,
    /// It is dark, and the brightness it had.
    pub(crate) dark: bool,
    bright: Option<u32>,
    pub(crate) reverse: bool,
    pub(super) twelve: bool,
    pub(super) seconds: bool,
    pub(crate) photo: bool,
    pub(super) error: bool,
    pub(super) system: super::system_cfg::System,
    /// Capability masks keyed by user, package and signer.
    grants: Vec<(String, u64)>,

    /// The apps that told something once, and whether they may.
    pub(super) tellers: Vec<(String, bool)>,
    /// What they told since the start, the last few.
    told: Vec<Told>,
}

struct Told {
    id: String,
    name: String,
    text: String,
    /// Milliseconds since the start.
    at: u64,
}
impl Preferences {
    pub(crate) fn load() -> Self {
        let data = os::users::read_file(gui::look::FILE).unwrap_or_default();
        let has = |k: &str| data.lines().any(|line| line == k);
        // The last one counts, as the file is written whole.
        let number = |k: &str| -> Option<u64> {
            let value = |line: &str| line.strip_prefix(k)?.strip_prefix('=')?.parse().ok();
            data.lines().rev().find_map(value)
        };
        let hour = |k: &str, or| number(k).filter(|h| *h < 24).map_or(or, |h| h as u32);
        let step = |k: &str| number(k).filter(|n| *n < 5).unwrap_or(2) as usize;
        Self {
            active: os::uptime_ms(),
            reading: number("reading").filter(|n| *n <= 3).unwrap_or(0) as usize,
            contrast: has("contrast=1"),
            reduced: has("reduced=1"),
            dnd: has("dnd=1"),
            night: has("quiet_night=1"),
            from: hour("quiet_from", 22),
            until: hour("quiet_until", 7),
            delay: number("idle").filter(|d| DELAYS.contains(d)).unwrap_or(10),
            auto: has("auto_theme=1"),
            quiet: has("quiet_usb=1"),
            speed: match number("pointer_speed") {
                Some(n) if (n as usize) < SPEEDS.len() => n as usize,
                // Before 0.66 there were two speeds.
                _ if has("fast_pointer=1") => 4,
                _ => 2,
            },
            pad_speed: match number("touchpad_speed") {
                Some(n) if (n as usize) < SPEEDS.len() => n as usize,
                _ => 2,
            },
            pad: has("touchpad=1"),
            wait: step("repeat_wait"),
            rate: step("repeat_rate"),
            have: {
                let old = "ar,en";
                let line = data.lines().find_map(|l| l.strip_prefix("keyboards="));
                let one = |k| line.unwrap_or(old).split(',').any(|x| x == k);
                let all = [one("ar"), one("en"), one("fr")];
                // Never none to write a password with.
                if all[1] || all[2] {
                    all
                } else {
                    [all[0], true, false]
                }
            },
            french: has("latin=fr"),
            dark_after: number("screen_off")
                .filter(|d| DELAYS.contains(d))
                .unwrap_or(0),
            lid: number("lid").filter(|n| *n < 3).unwrap_or(0) as usize,
            reverse: has("reverse_scroll=1"),
            twelve: has("clock12=1"),
            seconds: has("seconds=1"),
            grants: data
                .lines()
                .filter_map(|l| {
                    let (key, v) = l.strip_prefix("grant.")?.split_once('=')?;
                    let mask = v.parse::<u64>().ok()?;
                    (key.len() <= 256 && mask & !(os::cap::SPAWN | os::cap::NET) == 0)
                        .then(|| (key.into(), mask))
                })
                .collect(),
            tellers: data
                .lines()
                .filter_map(|line| line.strip_prefix("notices.")?.rsplit_once('='))
                .filter(|(id, _)| sefar_manifest::valid_id(id))
                .map(|(id, on)| (id.into(), on != "0"))
                .take(MOST_TELLERS)
                .collect(),
            ..Self::default()
        }
    }
    pub(crate) fn silent(&self) -> bool {
        self.quiet || self.hushed()
    }
    /// Nothing may come up over the work now.
    pub(crate) fn hushed(&self) -> bool {
        let h = os::local_time().3;
        let now = if self.from < self.until {
            (self.from..self.until).contains(&h)
        } else {
            h >= self.from || h < self.until
        };
        self.dnd || (self.night && now)
    }
    /// How far the pointer goes for what the mouse said.
    pub(crate) fn moved(&mut self, x: i32, y: i32, pad: bool) -> (i32, i32) {
        self.pad |= pad;
        let k = SPEEDS[if pad { self.pad_speed } else { self.speed }];
        let part = |d: i32, rest: &mut i32| {
            let all = d * k + *rest;
            *rest = all % 100;
            all / 100
        };
        (part(x, &mut self.rest.0), part(y, &mut self.rest.1))
    }
    /// Does this press count? A key held down says so 30 times a second.
    pub(crate) fn counts(&mut self, again: bool, code: i32) -> bool {
        use os::key::{ESCAPE, PRINT_SCREEN, SUPER};
        let now = os::uptime_ms();
        let (first, last, heard) = &mut self.pressed;
        // One that was silent for long was let go meanwhile.
        if !again || now > *heard + 1500 {
            (*first, *last, *heard) = (now, now, now);
            return true;
        }
        *heard = now;
        // They come every 33 ms: one a little early is on time.
        let due = now + 8 >= *last + RATES[self.rate] && now >= *first + WAITS[self.wait];
        if !due || matches!(code, ESCAPE | PRINT_SCREEN | SUPER) {
            return false;
        }
        *last = now;
        true
    }
    pub(crate) fn text(&self) -> String {
        let mut text = format!(
            "\nreading={}\ncontrast={}\nreduced={}\ndnd={}\nquiet_night={}\nquiet_from={}\nquiet_until={}\nidle={}\nauto_theme={}\nquiet_usb={}\npointer_speed={}\nreverse_scroll={}\nclock12={}\nseconds={}\n",
            self.reading,
            self.contrast as u8,
            self.reduced as u8,
            self.dnd as u8,
            self.night as u8,
            self.from,
            self.until,
            self.delay,
            self.auto as u8,
            self.quiet as u8,
            self.speed,
            self.reverse as u8,
            self.twelve as u8,
            self.seconds as u8
        );
        text.push_str(&format!(
            "touchpad_speed={}\ntouchpad={}\nrepeat_wait={}\nrepeat_rate={}\nscreen_off={}\nlid={}\n",
            self.pad_speed, self.pad as u8, self.wait, self.rate, self.dark_after, self.lid
        ));
        let names = ["ar", "en", "fr"];
        let have: Vec<&str> = (0..3).filter(|n| self.have[*n]).map(|n| names[n]).collect();
        text.push_str(&format!("keyboards={}\n", have.join(",")));
        if self.french {
            text.push_str("latin=fr\n");
        }
        for (id, mask) in &self.grants {
            text.push_str(&format!("grant.{id}={mask}\n"));
        }
        for (id, on) in &self.tellers {
            text.push_str(&format!("notices.{id}={}\n", *on as u8));
        }
        text
    }
    /// What the apps told, for the panel under the clock.
    pub(crate) fn told(&self) -> impl Iterator<Item = crate::events::Event> {
        self.told.iter().map(|t| crate::events::Event {
            secs: t.at / 1000,
            pid: 0,
            who: t.name.clone(),
            text: t.text.clone(),
            kind: crate::events::Kind::App,
            agent: false,
        })
    }
    pub(crate) fn time(&self, h: u32, m: u32, s: u32) -> String {
        let mut t = format!(
            "{:02}:{:02}",
            if self.twelve { (h + 11) % 12 + 1 } else { h },
            m
        );
        if self.seconds {
            t.push_str(&format!(":{s:02}"))
        }
        if self.twelve {
            t.push_str(if h >= 12 { " PM" } else { " AM" })
        }
        t
    }
    pub(crate) fn reset(&mut self) {
        self.focus = 0;
        self.search.clear();
        self.test.clear();
        self.first = 0;
        self.error = false;
        self.app = None;
        self.system.asking = None;
    }
    /// The settings the search finds, by their place in `INDEX`: those
    /// whose name, or whose page's, has all of the words.
    pub(super) fn found(&self, l: Lang) -> Vec<usize> {
        let words = plain_letters(&self.search);
        let has = |n: &usize| {
            let (tab, en, ar) = INDEX[*n];
            let pages = (
                settings_page(tab, Lang::En).1,
                settings_page(tab, Lang::Ar).1,
            );
            let all = plain_letters(&format!("{en} {ar} {} {}", pages.0, pages.1));
            // A Latin word from its start; an Arabic one anywhere, as what
            // stands before it is written with it.
            words.split_whitespace().all(|w| {
                all.split_whitespace()
                    .any(|a| a.starts_with(w) || (!w.is_ascii() && a.contains(w)))
            })
        };
        let mut all: Vec<usize> = (0..INDEX.len()).filter(has).collect();
        // Those that begin with the words come first.
        all.sort_by_key(|n| {
            let name = tr(l, INDEX[*n].1, INDEX[*n].2);
            !plain_letters(name).starts_with(words.trim())
        });
        all
    }
    pub(super) fn searching(&self) -> bool {
        !self.search.trim().is_empty()
    }
    pub(crate) fn scroll(&mut self, delta: i32, height: i32) {
        self.first = (self.first as i32 + delta)
            .clamp(0, (TABS.len() as i32 - count(height)).max(0)) as usize;
    }
}
fn count(h: i32) -> i32 {
    ((h - 106) / 34).clamp(1, 18)
}
pub(super) fn action(
    s: &mut Canvas,
    hits: &mut Hits,
    p: &Page,
    r: Rect,
    t: &str,
    h: Hit,
    hover: Hit,
) {
    p.button(s, r, Kind::Ctl, None, t, h == hover, false);
    hits.push((r, h));
}
pub(super) fn navigation(s: &mut Canvas, hits: &mut Hits, p: &Page, side: i32, v: &Shown) {
    let a = v.prefs;
    let hit = |n| Hit::App(v.window, n);
    let wide = side == SIDE_W;
    if wide {
        let r = p.at(5, 3, side - 12, 33);
        s.round_rect(
            r,
            9,
            if is_light() { 0xffffff } else { 0x111725 },
            if is_light() { 146 } else { 190 },
        );
        s.round_outline(
            r,
            9,
            if a.focus == SEARCH {
                accent()
            } else {
                palette().soft
            },
            if a.focus == SEARCH { 255 } else { 48 },
        );
        let q = p.part(r);
        s.sign(Sign::Find, q.at(12, 8, 17, 17), palette().soft, 255);
        let hint = if a.search.is_empty() {
            p.tr("Search settings", "بحث في الإعدادات")
        } else {
            &a.search
        };
        q.start(
            s,
            Style::Body,
            q.at(38, 0, r.w - 46, 32),
            hint,
            palette().soft,
        );
        hits.push((r, hit(SEARCH)));
    } else {
        action(s, hits, p, p.at(3, 6, 40, 36), "×", hit(SEARCH), v.hover);
    }
    let list = TABS;
    let cap = count(p.c.h) as usize;
    let first = a.first.min(list.len().saturating_sub(cap));
    let mut y = 50;
    for (i, &n) in list.iter().skip(first).take(cap).enumerate() {
        if i != 0 && [10, 1, 15, 5].contains(&n) {
            panes::hair(s, p.at(16, y + 6, side - 33, 1));
            y += 13;
        }
        let (art, name) = settings_page(n, v.l);
        let r = p.at(
            if wide { 5 } else { 0 },
            y,
            if wide { side - 11 } else { side },
            34,
        );
        let code = hit(C_TAB + n);
        let ink = p.side_row(s, r, 9, v.tab == n, v.hover == code);
        let q = p.part(r);
        let at = q.at(11, 5, 24, 24);
        if n < 8 {
            icon(s, art, at.x, at.y, 24, false)
        } else {
            let start = (n - 8) as usize * 1936;
            crate::userapps::draw_rgba(
                s,
                &include_bytes!("sections.rgba")[start..start + 1936],
                22,
                at.x,
                at.y,
                24,
            );
        }
        panes::fade(s, at);
        if wide {
            q.start(
                s,
                if n == v.tab {
                    Style::Strong
                } else {
                    Style::Body
                },
                q.at(46, 0, r.w - 48, 34),
                name,
                ink,
            );
        }
        hits.push((r, code));
        y += 34;
    }
    if list.len() > cap {
        for (i, (code, dy, enabled)) in [(UP, -3, first > 0), (DOWN, 3, first + cap < list.len())]
            .into_iter()
            .enumerate()
        {
            if enabled {
                let r = p.at(i as i32 * (side / 2), p.c.h - 23, side / 2, 23);
                let x = r.x + r.w / 2;
                let cy = r.y + 11;
                let ink = if v.hover == hit(code) {
                    accent()
                } else {
                    palette().muted
                };
                for dx in [-4, 4] {
                    s.line(x + dx, cy - dy / 2, x, cy + dy / 2, 2, ink);
                }
                hits.push((r, hit(code)));
            }
        }
    }
}
// A miniature of the same desktop and a two-column window in each theme.
fn miniature(s: &mut Canvas, r: Rect, dark: bool, night: bool) {
    preview_theme(s, r, 0, !night);
    let w = r.w * 3 / 5;
    let x = r.x + (r.w - w) / 2;
    let y = r.y + 17;
    let fg = if dark { 0xd0dcff } else { 0x6887b9 };
    s.round_rect(Rect::new(x - 2, y + 3, w + 4, 63), 7, 0x071732, 26);
    s.round_rect(
        Rect::new(x, y, w, 62),
        6,
        if dark { 0x111728 } else { 0xffffff },
        239,
    );
    s.round_rect(Rect::new(x, y, w, 13), 5, fg, 24);
    for j in 0..3 {
        s.disc(
            x + 8 + j * 8,
            y + 7,
            3,
            [0xf15b59, 0xf6bd32, 0x28c559][j as usize],
            255,
        );
    }
    s.round_rect(Rect::new(x + 5, y + 20, w / 4, 8), 2, fg, 55);
    s.round_rect(Rect::new(x + 5, y + 32, w / 5, 4), 2, fg, 34);
    for (i, (dy, h)) in [(19, 15), (39, 6), (49, 6)].into_iter().enumerate() {
        s.round_rect(
            Rect::new(x + w / 3 + 6, y + dy, w * 2 / 3 - 12, h),
            2,
            fg,
            if i == 0 { 44 } else { 34 },
        );
    }
    let dw = w.min(74);
    let dx = r.x + (r.w - dw) / 2;
    s.round_rect(Rect::new(dx, r.y + 89, dw, 11), 4, 0xffffff, 118);
    for i in 0..6 {
        s.round_rect(
            Rect::new(
                dx + 3 + i * (dw - 5) / 6,
                r.y + 91,
                ((dw - 5) / 6 - 3).clamp(2, 7),
                7,
            ),
            2,
            [0x7c99d9, 0x72b5ed, 0x7886b2, 0x947ee2, 0x6e99bd, 0x3c9cce][i as usize],
            165,
        );
    }
}
pub(super) fn previews(s: &mut Canvas, hits: &mut Hits, q: &Page, v: &Shown) {
    let pad = if q.c.w > 560 { 39 } else { 18 };
    let gap = if q.c.w > 560 { 28 } else { 12 };
    let w = (q.c.w - pad * 2 - gap * 2) / 3;
    for (i, (code, title, on)) in [
        (
            C_LIGHT,
            q.tr("Light", "فاتح"),
            v.look.light && !v.prefs.auto,
        ),
        (C_DARK, q.tr("Dark", "داكن"), !v.look.light && !v.prefs.auto),
        (AUTO, q.tr("Auto", "تلقائي"), v.prefs.auto),
    ]
    .into_iter()
    .enumerate()
    {
        let r = q.at(pad + i as i32 * (w + gap), 44, w, 103);
        let hit = Hit::App(v.window, code);
        if r.intersect(&s.clip).is_empty() {
            hits.push((Rect::new(r.x, r.y, w, 129), hit));
            continue;
        }
        miniature(s, r, i == 1, false);
        if i == 2 {
            // Preserve the light half across the diagonal, respecting partial repaints.
            let visible = r.intersect(&s.clip);
            let cut = |y: i32| {
                (r.x + w / 2 + 28 - (y - r.y) * 56 / 103).clamp(visible.x, visible.x + visible.w)
            };
            let mut left = Vec::with_capacity((visible.w * visible.h) as usize);
            for y in visible.y..visible.y + visible.h {
                let index = (y * s.w + visible.x) as usize;
                left.extend_from_slice(&s.px[index..index + (cut(y) - visible.x) as usize]);
            }
            miniature(s, r, true, true);
            let mut start = 0;
            for y in visible.y..visible.y + visible.h {
                let index = (y * s.w + visible.x) as usize;
                let n = (cut(y) - visible.x) as usize;
                s.px[index..index + n].copy_from_slice(&left[start..start + n]);
                start += n;
            }
            s.line(
                r.x + w / 2 + 28,
                r.y,
                r.x + w / 2 - 28,
                r.y + 102,
                1,
                0xffffff,
            );
        }
        if on || v.hover == hit {
            for j in 2..=3 {
                s.round_outline(r.grow(j), 9 + j, accent(), if on { 255 } else { 110 });
            }
        }
        if on {
            let x = if q.rtl { r.x + 13 } else { r.x + w - 13 };
            let y = r.y + 13;
            s.disc(x, y, 10, 0xffffff, 255);
            s.disc(x, y, 8, accent(), 255);
            s.line(x - 4, y, x - 1, y + 3, 2, 0xffffff);
            s.line(x - 1, y + 3, x + 4, y - 3, 2, 0xffffff);
        }
        s.label_center(Style::Body, r.x, w, r.y + 109, title, palette().text);
        hits.push((Rect::new(r.x, r.y, w, 129), hit));
    }
}
/// The button that goes from an app's page back to the list.
pub(super) fn back(s: &mut Canvas, hits: &mut Hits, p: &Page, r: Rect, v: &Shown) {
    let hit = Hit::App(v.window, BACK);
    p.button(s, r, Kind::Ctl, Some(p.back()), "", v.hover == hit, false);
    hits.push((r, hit));
}
impl Ui {
    /// The program `client` has something to tell. True: it is shown.
    pub(crate) fn told(&mut self, client: u32, text: &str) -> bool {
        let now = os::uptime_ms();
        // Only an app the computer knows, by its window; and the name shown
        // is the one it was installed with, not one it says.
        let id = self.wins.iter().find_map(|w| match w.app {
            App::Wayland(k) if k.client == client => Some(self.wl.as_ref()?.window(k)?.app_id),
            _ => None,
        });
        let Some(app) = id.and_then(|id| self.user_apps.iter().find(|a| a.id == id)) else {
            return false;
        };
        let (id, name) = (
            app.id.clone(),
            String::from(app.title(self.lang == Lang::Ar)),
        );
        let text: String = text.chars().filter(|c| !c.is_control()).take(200).collect();
        let a = &mut self.preferences;
        let soon = |t: &Told| t.id == id && now < t.at + 2000;
        if text.trim().is_empty() || a.told.iter().any(soon) {
            return false;
        }
        let new = !a.tellers.iter().any(|t| t.0 == id);
        if new && a.tellers.len() < MOST_TELLERS {
            a.tellers.push((id.clone(), true));
        }
        if a.tellers.iter().any(|t| t.0 == id && !t.1) {
            return false;
        }
        if a.told.len() == 6 {
            a.told.remove(0);
        }
        let title = name.clone();
        a.told.push(Told {
            id,
            name,
            text: text.clone(),
            at: now,
        });
        let show = !a.hushed() && !self.locked;
        if show {
            os::println!("[notice] {}", title);
            self.notice = Some(crate::Notice {
                title,
                text,
                tab: 9,
                from: Some(client),
                end: now + 8000,
            });
        }
        if new {
            self.save_cfg();
        }
        show
    }
    /// Nothing is shown until a key, the mouse or the lid. The lamp behind
    /// the picture goes as low as its driver lets it; none turns it off yet.
    fn screen_off(&mut self) {
        if self.preferences.dark {
            return;
        }
        self.preferences.dark = true;
        self.preferences.bright = os::display_info().brightness;
        if self.preferences.bright.is_some() {
            let _ = os::gfx_set_brightness(5);
        }
        self.paint_black();
        crate::thumbs::trim();
        crate::panes::release_cache();
        os::println!("[screen] off");
    }
    /// True: it was dark, and what woke it does nothing else.
    pub(crate) fn wake(&mut self) -> bool {
        if !core::mem::take(&mut self.preferences.dark) {
            return false;
        }
        if let Some(b) = self.preferences.bright.take() {
            let _ = os::gfx_set_brightness(b);
        }
        crate::panes::set_picture(&self.bg, &mut self.frozen, self.look);
        self.preferences.active = os::uptime_ms();
        os::println!("[screen] on");
        true
    }
    pub(crate) fn lid_moved(&mut self, closed: bool) {
        os::println!("[lid] {}", if closed { "closed" } else { "opened" });
        if !closed {
            self.wake();
        } else if self.preferences.lid < 2 {
            if self.preferences.lid == 0 && self.installed && !self.locked && self.consent.is_none()
            {
                self.click_hit(Hit::Lock, 0, 0);
            }
            self.screen_off();
        }
    }
    /// Which of `KEYBOARDS` types now. A password is written in Latin.
    pub(crate) fn keyboard(&self) -> usize {
        match (self.kbd_ar && !self.locked, self.preferences.french) {
            (true, _) => 0,
            (_, false) => 1,
            _ => 2,
        }
    }
    pub(crate) fn use_keyboard(&mut self, n: usize) {
        self.preferences.accent = None;
        if n > 0 {
            self.preferences.french = n == 2;
        }
        if !self.locked {
            self.kbd_ar = n == 0;
        }
        self.save_cfg();
    }
    /// Alt+Shift: the next one. Before the password, always one of the two
    /// Latin ones, so that no choice shuts anybody out.
    pub(crate) fn next_keyboard(&mut self) {
        let now = self.keyboard();
        let next = (1..4).map(|k| (now + k) % 3).find(|&n| {
            if self.locked {
                n > 0
            } else {
                self.preferences.have[n]
            }
        });
        self.use_keyboard(next.unwrap_or(1));
    }
    pub(crate) fn pref_tick(&mut self) -> bool {
        let mut changed = false;
        if self
            .wins
            .iter()
            .any(|w| matches!(w.app, App::Settings { tab: 15, .. }))
        {
            changed = self.apps_changed();
        }
        changed |= self.system_tick();
        let now = os::uptime_ms();
        let idle = now.saturating_sub(self.preferences.active);
        if self.preferences.dark_after > 0
            && idle >= self.preferences.dark_after * 60000
            && self.consent.is_none()
            && self.covering_browser().is_none()
        {
            self.screen_off();
        }
        if self.installed
            && !self.locked
            && self.consent.is_none()
            && self.covering_browser().is_none()
            && self.preferences.delay > 0
            && idle >= self.preferences.delay * 60000
        {
            self.click_hit(Hit::Lock, 0, 0);
            return true;
        }
        if !self.preferences.auto {
            return changed;
        }
        let light = (7..19).contains(&os::local_time().3);
        if self.preferences.auto && light != self.look.light {
            self.set_look(Look { light, ..self.look });
            return true;
        }
        changed
    }
    /// Read the list of apps again when one was added or removed.
    fn apps_changed(&mut self) -> bool {
        let there = os::readdir(crate::userapps::DIR).unwrap_or_default();
        let there = there.iter().filter(|a| sefar_manifest::valid_id(&a.1));
        let known = |id: &str| {
            self.user_apps
                .iter()
                .any(|a| a.id == id && a.program.starts_with(crate::userapps::DIR))
        };
        let added = self
            .user_apps
            .iter()
            .filter(|a| a.program.starts_with(crate::userapps::DIR));
        if there.clone().count() == added.count() && there.clone().all(|a| known(&a.1)) {
            return false;
        }
        self.user_apps = crate::userapps::load();
        true
    }
    /// Count a little more of what the open page asks for. True, twice a
    /// second and at the end: there is something new to show.
    pub(crate) fn pref_count(&mut self, now: u64) -> bool {
        let a = &mut self.preferences;
        let one = a.app.as_mut().map(|a| &mut a.count);
        if self.locked || (a.storage.pending.is_empty() && one.is_none_or(|c| c.pending.is_empty()))
        {
            return false;
        }
        let open = |n| {
            let on = |w: &crate::Win| matches!(w.app, App::Settings { tab, .. } if tab == n);
            self.wins.iter().any(|w| !w.minimized && on(w))
        };
        let (storage, app) = (open(16), open(15));
        self.as_person();
        let a = &mut self.preferences;
        let mut done = false;
        if storage && !a.storage.pending.is_empty() {
            a.storage.step();
            done |= a.storage.pending.is_empty();
        }
        if app
            && let Some(one) = &mut a.app
            && !one.count.pending.is_empty()
        {
            one.count.step();
            one.data = Some(one.count.sizes.iter().sum());
            done |= one.count.pending.is_empty();
        }
        let new = done || ((storage || app) && now >= a.counted + 500);
        if new {
            a.counted = now;
        }
        self.as_system();
        new
    }
    /// Go to a page of Settings, in the window `i`.
    pub(crate) fn pref_go(&mut self, i: usize, tab: u32) {
        self.pref_click(i, C_TAB + tab);
        self.wins[i].app.click(C_TAB + tab, self.lang);
        self.wins[i].scroll = 0;
    }
    /// A choice from one of the menus of these pages.
    pub(crate) fn pref_choice(&mut self, code: u32) {
        if self.system_choice(code) {
            return;
        }
        let a = &mut self.preferences;
        match code {
            FROM_AT..=7523 => a.from = code - FROM_AT,
            UNTIL_AT..=7553 => a.until = code - UNTIL_AT,
            DELAY_AT..=7566 => a.delay = DELAYS[(code - DELAY_AT) as usize],
            DARK_AT..=7576 => a.dark_after = DELAYS[(code - DARK_AT) as usize],
            LID_AT..=7582 => a.lid = (code - LID_AT) as usize,
            _ => return,
        }
        self.save_cfg();
    }
    /// Everything the page of an app says that takes reading files.
    fn grant_key(&self, app: &crate::userapps::UserApp) -> Option<String> {
        let dir = app.program.strip_suffix("/program")?;
        let key = read_key(&format!("{dir}/key"))?;
        let mut id = format!("{}.{}.", self.user_uid, app.id);
        for b in key {
            id.push_str(&format!("{b:02x}"));
        }
        Some(id)
    }
    pub(crate) fn app_rights(&self, app: &crate::userapps::UserApp) -> u64 {
        let Some(key) = self.grant_key(app) else {
            return 0;
        };
        self.preferences
            .grants
            .iter()
            .find(|(id, _)| *id == key)
            .map_or(0, |(_, m)| *m)
    }
    fn app_page(&self, n: u32) -> Option<One> {
        let mut one = One {
            id: String::new(),
            name: String::new(),
            version: String::new(),
            developer: String::new(),
            key: String::new(),
            grant: String::new(),
            rights: 0,
            size: 0,
            data: None,
            count: Storage::default(),
        };
        if n >= OWN_APP {
            let own = super::pages::OWN.get((n - OWN_APP) as usize)?;
            one.id = own.2.into();
            one.name = tr(self.lang, own.2, own.3).into();
            return Some(one);
        }
        let app = self.user_apps.get(n as usize)?;
        one.id = app.id.clone();
        one.grant = self.grant_key(app).unwrap_or_default();
        one.rights = self.app_rights(app);
        one.name = app.title(self.lang == Lang::Ar).into();
        one.size = super::pages::app_size(app);
        if let Some(dir) = app.program.strip_suffix("/program") {
            let text = os::users::read_file(&format!("{dir}/sefar.toml"))
                .or_else(|| os::users::read_file(&format!("{dir}/miux.toml")));
            if let Some(m) = text.as_deref().and_then(|t| sefar_manifest::parse(t).ok()) {
                one.version = m.version.into();
                one.developer = m.developer.into();
            }
            one.key = read_key(&format!("{dir}/key"))
                .map_or("—".into(), |k| sefar_package::fingerprint(&k));
        }
        // The one program whose folder in the home is known.
        if app.id == crate::userapps::BROWSER_ID && self.user_uid != 0 {
            let folder = format!("{}/.sefar-browser", crate::files::home());
            one.count.pending.push((folder, true, Some(ALL)));
            one.data = Some(0);
        }
        Some(one)
    }
    fn show_folder(&mut self, path: String) {
        if let Some(i) = self.open(crate::A_FILES) {
            self.as_person();
            self.wins[i].app.go(path);
            self.as_system();
        }
    }
    pub(crate) fn pref_key(&mut self, i: usize, key: i32, ch: Option<char>) -> bool {
        let a = &mut self.preferences;
        if a.focus == 0 {
            return false;
        }
        let search = a.focus == SEARCH;
        if a.focus >= super::system_cfg::FIELD && key != os::key::ESCAPE {
            return self.system_key(i, key, ch);
        }
        if key == os::key::ENTER || key == os::key::ESCAPE {
            let first = a.found(self.lang).first().copied();
            let go = search && key == os::key::ENTER && a.searching();
            if go && let Some(n) = first {
                self.pref_go(i, INDEX[n].0);
                return true;
            }
            a.focus = 0;
            a.search.clear();
            a.test.clear();
            return true;
        }
        let text = if search {
            self.wins[i].scroll = 0;
            &mut a.search
        } else {
            &mut a.test
        };
        if key == os::key::BACKSPACE {
            text.pop();
        } else if let Some(c) = ch
            && !c.is_control()
            && text.len() < 96
        {
            text.push(c);
        }
        true
    }
    pub(crate) fn pref_click(&mut self, i: usize, code: u32) -> bool {
        let h = self.wins[i].content().h - 8;
        let a = &mut self.preferences;
        a.focus = 0;
        if (C_TAB..C_TAB + 18).contains(&code) {
            if code == C_TAB + 15 {
                self.user_apps = crate::userapps::load();
            }
            if code == C_TAB + 16 {
                a.storage = Storage::begin();
            }
            a.search.clear();
            a.test.clear();
            a.error = false;
            a.app = None;
            let at = TABS.iter().position(|&n| n == code - C_TAB).unwrap_or(0);
            let cap = count(h) as usize;
            if at < a.first || at >= a.first + cap {
                a.first = at.saturating_sub(cap / 2);
            }
            os::println!(
                "[settings] page {} ar={} light={}",
                code - C_TAB,
                self.lang == Lang::Ar,
                self.look.light
            );
            self.system_open();
            return false;
        }
        if self.system_click(i, code) {
            return true;
        }
        let a = &mut self.preferences;
        match code {
            SEARCH | TEST => {
                if code == SEARCH && side(self.wins[i].content().w) < 100 {
                    a.reset()
                } else {
                    a.focus = code;
                }
                return true;
            }
            UP | DOWN => {
                a.scroll(if code == UP { -count(h) } else { count(h) }, h);
                return true;
            }
            C_LIGHT | C_DARK => {
                a.auto = false;
                return false;
            }
            AUTO => {
                a.auto = true;
                self.pref_tick();
            }
            BACK => {
                a.app = None;
                self.wins[i].scroll = 0;
                return true;
            }
            n if (FOUND..FOUND + INDEX.len() as u32).contains(&n) => {
                self.pref_go(i, INDEX[(n - FOUND) as usize].0);
                return true;
            }
            n if (APP..APP + 1000).contains(&n) => {
                self.preferences.app = self.app_page(n - APP);
                self.wins[i].scroll = 0;
                return true;
            }
            n if (SPEED..SPEED + SPEEDS.len() as u32).contains(&n) => {
                a.speed = (n - SPEED) as usize;
                a.rest = (0, 0);
            }
            n if (PAD_SPEED..PAD_SPEED + 5).contains(&n) => {
                a.pad_speed = (n - PAD_SPEED) as usize;
                a.rest = (0, 0);
            }
            n if (WAIT..WAIT + 5).contains(&n) => a.wait = (n - WAIT) as usize,
            n if (RATE..RATE + 5).contains(&n) => a.rate = (n - RATE) as usize,
            n if (USE..USE + 3).contains(&n) => {
                self.use_keyboard((n - USE) as usize);
                return true;
            }
            n if (HAVE..HAVE + 3).contains(&n) => {
                let n = (n - HAVE) as usize;
                a.have[n] = !a.have[n];
                if !a.have[n] && self.keyboard() == n {
                    self.next_keyboard();
                }
                let a = &mut self.preferences;
                // The other Latin one is written with from now on.
                if !a.have[1 + a.french as usize] {
                    a.french = !a.french;
                }
            }
            DARK => {
                let now = a.dark_after;
                let all = DELAYS
                    .iter()
                    .enumerate()
                    .map(|(k, &d)| (delay_name(d, self.lang), DARK_AT + k as u32, d == now))
                    .collect();
                self.open_choices(code, all);
                return true;
            }
            LID => {
                let now = a.lid;
                let all = (0..LIDS.len())
                    .map(|k| {
                        let name = String::from(lid_name(k, self.lang));
                        (name, LID_AT + k as u32, k == now)
                    })
                    .collect();
                self.open_choices(code, all);
                return true;
            }
            FROM | UNTIL => {
                let (base, now) = if code == FROM {
                    (FROM_AT, a.from)
                } else {
                    (UNTIL_AT, a.until)
                };
                let all = (0..24)
                    .map(|h| (super::pages::hour(h), base + h, h == now))
                    .collect();
                self.open_choices(code, all);
                return true;
            }
            LOCK => {
                let now = a.delay;
                let all = DELAYS
                    .iter()
                    .enumerate()
                    .map(|(k, &d)| (delay_name(d, self.lang), DELAY_AT + k as u32, d == now))
                    .collect();
                self.open_choices(code, all);
                return true;
            }
            COPY => {
                let mut text = format!("Sefar OS {}\n", crate::version());
                for (name, value) in super::pages::computer(&self.display, Lang::En) {
                    text.push_str(&format!("{name}: {value}\n"));
                }
                self.copy_text(text);
                return true;
            }
            n if (SHOW..SHOW + 7).contains(&n) => {
                let dir = super::pages::KINDS[(n - SHOW) as usize].3;
                self.show_folder(format!("{}/{dir}", crate::files::home()));
                return true;
            }
            n if (MEDIA..MEDIA + 8).contains(&n) => {
                let all = crate::files::mounted_media();
                if let Some(name) = all.get((n - MEDIA) as usize) {
                    self.show_folder(format!("/media/{name}"));
                }
                return true;
            }
            n if (READING..READING + 4).contains(&n) => {
                a.reading = (n - READING) as usize;
                reading(a.reading);
                os::println!("[settings] text level {}", a.reading);
            }
            REST => {
                if self.installed && !self.locked {
                    self.click_hit(Hit::Lock, 0, 0);
                }
                self.screen_off();
                return true;
            }
            ALLOW_NET | ALLOW_SPAWN | ONCE_NET => {
                let Some(one) = &mut a.app else {
                    return true;
                };
                if one.grant.is_empty() {
                    return true;
                }
                let id = one.id.clone();
                let key = one.grant.clone();
                let old = one.rights;
                let bit = if code == ALLOW_SPAWN {
                    os::cap::SPAWN
                } else {
                    os::cap::NET
                };
                one.rights ^= bit;
                a.grants.retain(|(k, _)| *k != key);
                if one.rights != 0 {
                    a.grants.push((key.clone(), one.rights));
                }
                if code == ONCE_NET {
                    if let Some(i) = self.user_apps.iter().position(|v| v.id == id) {
                        self.start_user_app(i);
                    }
                    self.preferences.grants.retain(|(k, _)| *k != key);
                    if old != 0 {
                        self.preferences.grants.push((key, old));
                    }
                    if let Some(one) = &mut self.preferences.app {
                        one.rights = old;
                    }
                    return true;
                }
            }
            CONTRAST => {
                a.contrast = !a.contrast;
                crate::theme::set_contrast(a.contrast);
            }
            MOTION => a.reduced = !a.reduced,
            DND => a.dnd = !a.dnd,
            NIGHT => a.night = !a.night,
            TRASH => {
                self.as_person();
                let mut f = crate::files::Files::new();
                f.review_trash();
                self.as_system();
                let wa = self.work_area();
                self.place(
                    crate::A_FILES,
                    App::Files(f),
                    (wa.w - 80).clamp(340, 820),
                    (wa.h - 100).clamp(260, 500),
                );
                return true;
            }
            n if (REMOVE..APP).contains(&n) => {
                if let Some(app) = self.user_apps.get((n - REMOVE) as usize)
                    && app.program.starts_with("/disk/apps/")
                    && sefar_manifest::valid_id(&app.id)
                {
                    if let Ok(pid) = os::spawn(
                        "/bin/app",
                        &["app", "remove", &app.id],
                        os::INHERIT,
                        os::INHERIT,
                    ) {
                        self.zombies.push(pid);
                        a.app = None;
                        self.wins[i].scroll = 0;
                    } else {
                        a.error = true;
                    }
                }
                return true;
            }
            USB => a.quiet = !a.quiet,
            n if (TELLER..TELLER + MOST_TELLERS as u32).contains(&n) => {
                if let Some(t) = a.tellers.get_mut((n - TELLER) as usize) {
                    t.1 = !t.1;
                }
            }
            REVERSE => a.reverse = !a.reverse,
            CLOCK => a.twelve = !a.twelve,
            SECONDS => a.seconds = !a.seconds,
            n if (C_WALL..C_WALL + 5).contains(&n) => {
                if let Some(path) = self.photo_path() {
                    self.as_person();
                    let gone = os::stat(&path).is_err() || os::unlink(&path).is_ok();
                    self.as_system();
                    if !gone {
                        self.preferences.error = true;
                        return true;
                    }
                }
                self.clear_photo();
                return false;
            }
            n if n == PHOTO || n == PHOTO + 20 => {
                a.error = false;
                let photo = n == PHOTO;
                self.as_person();
                let kinds = if photo {
                    crate::files::Kinds::Pictures
                } else {
                    crate::files::Kinds::Any
                };
                let f = crate::files::Files::choosing(PICK + u32::from(!photo), None, kinds, None);
                self.as_system();
                let wa = self.work_area();
                self.place(
                    crate::A_FILES,
                    App::Files(f),
                    (wa.w - 80).clamp(340, 820),
                    (wa.h - 100).clamp(260, 500),
                );
                return true;
            }
            n if (OPEN..OPEN + 12).contains(&n) => {
                self.open((n - OPEN) as usize);
                return true;
            }
            _ => return false,
        }
        self.save_cfg();
        true
    }
    fn photo_path(&self) -> Option<String> {
        if !self.installed || self.user_uid == 0 {
            return None;
        }
        let home = crate::files::home();
        if home == "/disk" {
            return None;
        }
        Some(format!("{home}/.sefar-wallpaper.png"))
    }
    pub(crate) fn restore_photo(&mut self) {
        let Some(path) = self.photo_path() else {
            return;
        };
        self.as_person();
        let img = load_picture(&path);
        self.as_system();
        if let Some(img) = img {
            let scaled = sefar_picture::scale::cover(&img, self.bg.w, self.bg.h, palette().window);
            self.bg.px.copy_from_slice(&scaled);
            panes::set_picture(&self.bg, &mut self.frozen, self.look);
            self.preferences.photo = true;
        }
    }
    pub(crate) fn forget_storage(&mut self) {
        self.preferences.storage = Storage::default();
    }
    pub(crate) fn clear_photo(&mut self) {
        if self.preferences.photo {
            self.preferences.photo = false;
            wallpaper(&mut self.bg, self.look.wallpaper);
            panes::set_picture(&self.bg, &mut self.frozen, self.look);
        }
    }
    pub(crate) fn pref_file(&mut self, client: u32, path: Option<&str>) -> bool {
        if client != PICK && client != PICK + 1 {
            return false;
        }
        let Some(path) = path else { return true };
        if client == PICK + 1 {
            if path.ends_with(".update") {
                let app = App::Install(crate::installer::Installer::update(path));
                self.place(crate::A_INSTALL, app, 720, 560);
            } else {
                self.preferences.error = true;
            }
            return true;
        }
        self.as_person();
        let picture = load_picture(path);
        self.as_system();
        if let Some(img) = picture {
            let scaled = sefar_picture::scale::cover(&img, self.bg.w, self.bg.h, palette().window);
            if let Some(saved) = self.photo_path() {
                let png = sefar_picture::encode_png(self.bg.w as u32, self.bg.h as u32, &scaled);
                self.as_person();
                let ok = !os::is_link(&saved)
                    && png.is_some_and(|data| {
                        data.len() <= 16 * 1024 * 1024
                            && crate::documents::write_over(&saved, &data).is_ok()
                    });
                self.as_system();
                if !ok {
                    self.preferences.error = true;
                    return true;
                }
            }
            self.bg.px.copy_from_slice(&scaled);
            panes::set_picture(&self.bg, &mut self.frozen, self.look);
            self.preferences.photo = true;
        } else {
            self.preferences.error = true;
        }
        true
    }
}
fn read_key(path: &str) -> Option<[u8; 32]> {
    let fd = os::open(path, os::o::READ).ok()?;
    let mut key = [0; 32];
    let n = os::read(fd, &mut key);
    let _ = os::close(fd);
    (n == Ok(32)).then_some(key)
}
fn load_picture(path: &str) -> Option<sefar_picture::scale::Pixels> {
    let st = os::stat(path).ok()?;
    if st.kind != 1 || st.size > 16 * 1024 * 1024 {
        return None;
    }
    let mut data = alloc::vec![0;st.size as usize];
    let fd = os::open(path, 0).ok()?;
    let mut off = 0;
    while off < data.len() {
        match os::read(fd, &mut data[off..]) {
            Ok(0) | Err(_) => break,
            Ok(n) => off += n,
        }
    }
    let _ = os::close(fd);
    let pic = sefar_picture::decode(&data[..off], 12000000).ok()?;
    pic.whole.then_some(sefar_picture::scale::Pixels {
        w: pic.w as i32,
        h: pic.h as i32,
        px: pic.px,
    })
}

/// How much there is of each kind (`pages::KINDS`). Counted a little at each
/// tick of the desktop, as the person logged in; links are not followed, and
/// other drives not entered.
#[derive(Default)]
pub(super) struct Storage {
    /// (path, a folder, the kind of all that is in it if that is known)
    pub pending: Vec<(String, bool, Option<usize>)>,
    pub sizes: [u64; 7],
    pub partial: bool,
}
/// Any kind: only the sum matters.
const ALL: usize = 4;
impl Storage {
    fn begin() -> Self {
        let home = crate::files::home();
        Self {
            pending: alloc::vec![
                (format!("{home}/.trash/files"), true, Some(5)),
                (crate::userapps::DIR.into(), true, Some(6)),
                (home, true, None),
            ],
            ..Self::default()
        }
    }
    fn step(&mut self) {
        let start = os::uptime_ms();
        for _ in 0..96 {
            if os::uptime_ms().saturating_sub(start) >= 6 {
                break;
            }
            let Some((path, dir, kind)) = self.pending.pop() else {
                break;
            };
            if os::is_link(&path) {
                continue;
            }
            if dir {
                let Ok(entries) = os::readdir(&path) else {
                    // No Trash, or no app added: nothing is missing.
                    self.partial |= kind.is_none();
                    continue;
                };
                for (c, name) in entries {
                    let hidden = kind.is_none() && name.starts_with('.');
                    if hidden
                        || name == "."
                        || name == ".."
                        || name.contains('/')
                        || !matches!(c, 'd' | 'f')
                    {
                        continue;
                    }
                    let item = format!("{path}/{name}");
                    if self.pending.len() >= 8192 || item.len() > 512 {
                        self.partial = true;
                        continue;
                    }
                    self.pending.push((item, c == 'd', kind));
                }
            } else if let Ok(st) = os::stat(&path) {
                if st.kind != 1 {
                    continue;
                }
                let i = kind.unwrap_or_else(|| {
                    let ext = path.rsplit_once('.').map_or("", |(_, e)| e);
                    match ext.to_ascii_lowercase().as_str() {
                        "mp4" | "mkv" | "webm" | "mov" | "avi" => 0,
                        "png" | "jpg" | "jpeg" | "bmp" | "gif" | "webp" => 1,
                        "wav" | "flac" | "mp3" | "ogg" | "aac" => 2,
                        "txt" | "md" | "pdf" | "doc" | "docx" | "odt" | "csv" | "xlsx" => 3,
                        _ => ALL,
                    }
                });
                self.sizes[i] = self.sizes[i].saturating_add(st.size);
            } else {
                self.partial = true;
            }
        }
    }
}
