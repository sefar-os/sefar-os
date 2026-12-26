// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! "Install Sefar OS": a window that puts the system on a disk of this
//! computer, step by step: welcome, choose a disk, confirm, installing,
//! then done (restart) or failed.
//!
//! The work is done by `/bin/install --yes DISK`, started as a separate
//! program: the kernel then asks the person in the system request sheet
//! (which only the kernel shows and no program can answer) before it erases
//! anything, and the desktop stays responsive while the disk is written.
//!
//! On a disk that has Sefar OS already, the window offers to update it
//! (`install --update DISK`): its accounts and files stay. An `.update` file
//! opened in Files updates the running system in the same window
//! (`install --file FILE`; docs/system-update-plan.md).

use crate::page::{self, Page};
use crate::panes::{self, Kind};
use crate::theme::*;
use crate::{Hit, wrap};
use alloc::string::String;
use alloc::vec::Vec;
use gui::{Canvas, Rect, Style, blend, label_width};
use libsefar as os;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Welcome,
    Choose,
    /// The disk has Sefar OS: update it, or erase it?
    Keep,
    Confirm,
    Running,
    Done,
    Failed,
}

#[derive(Clone, PartialEq, Eq)]
enum What {
    Erase,
    Update,
    /// The running system, from this file.
    File(String),
}

pub struct Installer {
    pub step: Step,
    what: What,
    disks: Vec<os::Disk>,
    chosen: Option<usize>,
    pid: u64,
    out: u64,
    log: String,
    started: u64,
    error: String,
    /// What `install` ended with.
    code: i64,
    /// The kernel's last word on an install, from its log; the one that was
    /// there before this install; and when the log was read.
    stage: String,
    before: String,
    looked: u64,
}

/// What the kernel said last about an install: the whole line, and what of
/// it is for people.
fn last_stage(log: &str) -> Option<(&str, &str)> {
    log.lines().rev().find_map(|l| {
        let (_, said) = l.split_once("[install] ")?;
        let said = match said.strip_prefix("no UEFI boot entry: ") {
            Some(why) => why,
            None => said.split_once(" -> ")?.1,
        };
        Some((l, said))
    })
}

// Click codes of the welcome window (handled by the desktop).
pub const W_EN: u32 = 1;
pub const W_AR: u32 = 2;
pub const W_TRY: u32 = 3;
pub const W_INSTALL: u32 = 4;

// Click codes.
const C_NEXT: u32 = 1;
const C_BACK: u32 = 2;
const C_ERASE: u32 = 3;
const C_RESTART: u32 = 4;
const C_RETRY: u32 = 5;
const C_UPDATE: u32 = 6;
const C_DISK: u32 = 100;

/// The kernel's minimum (install::MIN_SECTORS): 1 MiB, the 256 MiB boot
/// partition, 64 MiB for saved files, 64 MiB for the ext2 data partition and
/// the backup partition table, about 386 MiB.
const MIN_SECTORS: u64 = 2048 + 256 * 2048 + 2 * 64 * 2048 + 34;

fn usable(d: &os::Disk) -> bool {
    d.installable() && d.sectors >= MIN_SECTORS
}

fn size(sectors: u64) -> String {
    let mib = sectors / 2048;
    if mib >= 10 * 1024 {
        alloc::format!("{} GiB", mib / 1024)
    } else {
        alloc::format!("{} MiB", mib)
    }
}

/// Why a disk cannot be chosen, or what will happen to it.
fn note(d: &os::Disk, l: Lang) -> &'static str {
    if d.boot {
        tr(l, "The system started from it", "يعمل النظام منه الآن")
    } else if d.raid {
        tr(
            l,
            "Part of a RAID array: cannot be used",
            "جزء من مصفوفة RAID: لا يمكن استخدامه",
        )
    } else if d.earlier && !d.read_only {
        tr(
            l,
            "Has Sefar OS: you can update it and keep its files",
            "عليه Sefar OS: يمكنك تحديثه مع إبقاء ملفاته",
        )
    } else if d.in_use {
        tr(l, "Holds /disk", "يحمل قسم الحفظ")
    } else if d.read_only {
        tr(l, "Read-only", "للقراءة فقط")
    } else if d.sectors < MIN_SECTORS {
        tr(
            l,
            "Too small (needs 322 MiB)",
            "صغير جداً (يلزم 322 ميغابايت)",
        )
    } else if d.partitioned {
        tr(l, "Has data: it will be erased", "فيه بيانات: ستُمسح")
    } else {
        tr(l, "Empty", "فارغ")
    }
}

impl Installer {
    /// The window's title, when it is not the app's own name.
    pub fn title(&self, l: Lang) -> Option<&'static str> {
        (self.what != What::Erase).then(|| tr(l, "Update Sefar OS", "تحديث Sefar OS"))
    }

    pub fn new() -> Installer {
        Installer {
            step: Step::Welcome,
            what: What::Erase,
            disks: Vec::new(),
            chosen: None,
            pid: 0,
            out: u64::MAX,
            log: String::new(),
            started: 0,
            error: String::new(),
            code: 0,
            stage: String::new(),
            before: String::new(),
            looked: 0,
        }
    }

    /// Update the running system from `file`, starting now: the kernel
    /// checks the file, then asks at the screen.
    pub fn update(file: &str) -> Installer {
        let mut i = Installer::new();
        i.what = What::File(file.into());
        i.start();
        i
    }

    fn refresh(&mut self) {
        self.disks = os::disk_list().unwrap_or_default();
        if let Some(i) = self.chosen
            && !self.disks.get(i).is_some_and(usable)
        {
            self.chosen = None;
        }
    }

    pub fn click(&mut self, code: u32) {
        match (self.step, code) {
            (Step::Welcome, C_NEXT) => {
                self.refresh();
                self.step = Step::Choose;
            }
            (Step::Choose, C_BACK) => self.step = Step::Welcome,
            (Step::Choose, c) if c >= C_DISK => {
                let i = (c - C_DISK) as usize;
                if self.disks.get(i).is_some_and(usable) {
                    self.chosen = Some(i);
                }
            }
            (Step::Choose, C_NEXT) if self.chosen.is_some() => {
                self.step = if self.earlier() {
                    Step::Keep
                } else {
                    Step::Confirm
                }
            }
            (Step::Keep, C_BACK) => self.step = Step::Choose,
            (Step::Keep, C_ERASE) => self.step = Step::Confirm,
            (Step::Keep, C_UPDATE) => {
                self.what = What::Update;
                self.start();
            }
            (Step::Confirm, C_BACK) if self.earlier() => self.step = Step::Keep,
            (Step::Confirm, C_BACK) => self.step = Step::Choose,
            (Step::Confirm, C_ERASE) => {
                self.what = What::Erase;
                self.start();
            }
            (Step::Done, C_RESTART) => {
                os::audit(if self.what == What::Erase {
                    "restart after installing"
                } else {
                    "restart after a system update"
                });
                let _ = os::reboot();
            }
            (Step::Failed, C_RETRY) if matches!(self.what, What::File(_)) => self.start(),
            (Step::Failed, C_RETRY) => {
                self.refresh();
                self.step = Step::Choose;
            }
            _ => {}
        }
    }

    /// Has the disk chosen an earlier Sefar OS?
    fn earlier(&self) -> bool {
        let d = self.chosen.and_then(|i| self.disks.get(i));
        d.is_some_and(|d| d.earlier)
    }

    /// Start `install` for the file, or for the chosen disk after checking
    /// the disk list again (it may have changed since it was shown).
    fn start(&mut self) {
        if let What::File(file) = &self.what {
            let file = file.clone();
            return self.run(&["install", "--yes", "--file", &file]);
        }
        let Some(name) = self
            .chosen
            .and_then(|i| self.disks.get(i))
            .map(|d| d.name.clone())
        else {
            return;
        };
        let before = self
            .chosen
            .and_then(|i| self.disks.get(i))
            .map(|d| d.sectors);
        self.refresh();
        let now = self.disks.iter().find(|d| d.name == name);
        if now.map(|d| d.sectors) != before || !now.is_some_and(usable) {
            self.error = "The list of disks changed; choose again.".into();
            self.step = Step::Failed;
            return;
        }
        if self.what == What::Update {
            self.run(&["install", "--yes", "--update", &name]);
        } else {
            self.run(&["install", "--yes", &name]);
        }
    }

    fn run(&mut self, args: &[&str]) {
        self.code = 0;
        self.stage.clear();
        let log = os::users::read_file("/proc/kmsg").unwrap_or_default();
        self.before = last_stage(&log).map_or(String::new(), |(line, _)| line.into());
        match crate::apps::Term::spawn(80, 4, "/bin/install", args) {
            Ok(t) => {
                let _ = os::close(t.stdin);
                self.pid = t.pid;
                self.out = t.stdout;
                self.log.clear();
                self.started = os::sysinfo().uptime_ms;
                self.step = Step::Running;
            }
            Err(e) => {
                self.error = alloc::format!("/bin/install: {}", e);
                self.step = Step::Failed;
            }
        }
    }

    /// While installing: collect the program's output and notice when it
    /// ends. Returns whether the window must be redrawn (always while
    /// running, for the progress animation).
    pub fn poll(&mut self) -> bool {
        if self.step != Step::Running {
            return false;
        }
        let mut buf = [0u8; 512];
        while self.out != u64::MAX && os::fd_ready(self.out) {
            match os::read(self.out, &mut buf) {
                Ok(0) | Err(_) => {
                    let _ = os::close(self.out);
                    self.out = u64::MAX;
                }
                Ok(n) => self.log.push_str(&String::from_utf8_lossy(&buf[..n])),
            }
        }
        let ended = os::try_wait(self.pid);
        let now = os::sysinfo().uptime_ms;
        if now.saturating_sub(self.looked) >= 500 || matches!(ended, Ok(Some(_))) {
            self.looked = now;
            let log = os::users::read_file("/proc/kmsg").unwrap_or_default();
            if let Some((_, said)) = last_stage(&log).filter(|(line, _)| *line != self.before) {
                self.stage = said.into();
            }
        }
        if let Ok(Some(code)) = ended {
            if self.out != u64::MAX {
                let _ = os::close(self.out);
                self.out = u64::MAX;
            }
            self.code = code;
            if code == 0 {
                self.step = Step::Done;
            } else {
                self.error = self
                    .log
                    .lines()
                    .rev()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or("the installer stopped")
                    .trim()
                    .into();
                self.step = Step::Failed;
            }
        }
        true
    }

    /// The window was closed: a running install goes on (the kernel holds
    /// it); its output is no longer read.
    pub fn close(&mut self) -> Option<u64> {
        if self.out != u64::MAX {
            let _ = os::close(self.out);
            self.out = u64::MAX;
        }
        (self.step == Step::Running).then_some(self.pid)
    }
}

/// Why an update did not happen, for the codes of `install` (`refused` in
/// userspace/install/src/main.rs).
fn why(code: i64, l: Lang) -> Option<&'static str> {
    let (en, ar) = match code {
        11 => (
            "The file is not signed by Sefar OS, or it was changed.",
            "الملف غير موقّع من Sefar OS، أو تغيّر بعد توقيعه.",
        ),
        12 => (
            "The file is damaged, or it is not an update.",
            "الملف تالف، أو ليس ملف تحديث.",
        ),
        13 => (
            "The version there is the same or newer.",
            "النسخة الموجودة هي نفسها أو أحدث.",
        ),
        14 => (
            "This disk was installed with a small boot partition. Update it from the USB drive.",
            "ثُبّت هذا القرص بقسم إقلاع صغير. حدّثه من الفلاشة.",
        ),
        15 => (
            "The system did not start from a disk it is installed on.",
            "لم يبدأ النظام من قرص مثبّت عليه.",
        ),
        16 => ("Not updated: you said no.", "لم يُحدَّث: اخترت الرفض."),
        17 => (
            "This update also needs a newer boot loader. Update from the USB drive.",
            "يحتاج هذا التحديث برنامج إقلاع أحدث أيضًا. حدّث من الفلاشة.",
        ),
        18 => (
            "Another update is running, or the disk is in use.",
            "تحديث آخر يعمل الآن، أو القرص مستخدم.",
        ),
        _ => return None,
    };
    Some(tr(l, en, ar))
}

/// A button; `primary` ones are filled.
#[allow(clippy::too_many_arguments)]
pub(crate) fn button(
    s: &mut Canvas,
    hits: &mut Vec<(Rect, Hit)>,
    r: Rect,
    text: &str,
    code: Hit,
    hover: Hit,
    color: u32,
    primary: bool,
) {
    let kind = match (primary, color) {
        (true, CARMINE) => Kind::Stop,
        (true, _) => Kind::On,
        _ => Kind::Press,
    };
    // A name is the same from either side: the page only holds it.
    Page::new(r, Lang::En).button(s, r, kind, None, text, hover == code, false);
    hits.push((r, code));
}

/// A label at the start of a line `w` wide: the left edge, or the right
/// edge for Arabic (right to left).
#[allow(clippy::too_many_arguments)]
pub(crate) fn line_at(
    s: &mut Canvas,
    st: Style,
    x: i32,
    y: i32,
    w: i32,
    text: &str,
    color: u32,
    rtl: bool,
) {
    let x = if rtl {
        x + w - label_width(st, text)
    } else {
        x
    };
    s.label(st, x, y, text, color);
}

/// Wrapped body text; returns the y below it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paragraph(
    s: &mut Canvas,
    x: i32,
    mut y: i32,
    w: i32,
    text: &str,
    color: u32,
    rtl: bool,
) -> i32 {
    for line in wrap(Style::Body, text, w) {
        line_at(s, Style::Body, x, y, w, &line, color, rtl);
        y += 22;
    }
    y
}

#[allow(clippy::too_many_arguments)]
pub fn draw(
    s: &mut Canvas,
    hits: &mut Vec<(Rect, Hit)>,
    wi: usize,
    c: Rect,
    st: &Installer,
    hover: Hit,
    l: Lang,
    now_ms: u64,
) {
    // On a panel of glass, as every page.
    page::card(s, Rect::new(c.x + 8, c.y, c.w - 16, c.h - 8));
    let m = Rect::new(c.x + 32, c.y + 22, c.w - 64, c.h - 52);
    let rtl = l == Lang::Ar;
    let p = Page::new(m, l);
    // Steps across the top (from the right in Arabic).
    let names = [
        tr(l, "Welcome", "مرحباً"),
        tr(l, "Disk", "القرص"),
        tr(l, "Confirm", "التأكيد"),
        if st.what == What::Erase {
            tr(l, "Install", "التثبيت")
        } else {
            tr(l, "Update", "التحديث")
        },
    ];
    // From a file there is nothing to choose: one step.
    let names = match st.what {
        What::File(_) => &names[3..],
        _ => &names[..],
    };
    let at = match st.step {
        Step::Welcome => 0,
        Step::Choose => 1,
        Step::Keep | Step::Confirm => 2,
        _ => names.len() - 1,
    };
    let mut x = m.x;
    let mut xr = m.x + m.w;
    for (n, name) in names.iter().enumerate() {
        let on = n == at;
        let done = n < at;
        let item = 24 + label_width(Style::Small, name);
        let (dot, tx) = if rtl {
            (xr - 9, xr - item)
        } else {
            (x + 9, x + 24)
        };
        let dot_color = if on {
            accent()
        } else if done {
            blend(accent(), palette().window, 120)
        } else {
            palette().raised
        };
        s.disc(dot, m.y + 9, 9, dot_color, 255);
        if done {
            s.line(dot - 4, m.y + 9, dot - 1, m.y + 12, 2, palette().text);
            s.line(dot - 1, m.y + 12, dot + 4, m.y + 6, 2, palette().text);
        } else if on {
            s.disc(dot, m.y + 9, 3, WHITE, 255);
        }
        s.label(
            Style::Small,
            tx,
            m.y + 2,
            name,
            if on { palette().text } else { palette().muted },
        );
        x += item + 22;
        xr -= item + 22;
    }
    let body = m.y + 46;
    let bw = 170;
    let next = p.at(m.w - bw, m.h - 44, bw, 44);
    let back = p.at(m.w - 2 * bw - 12, m.h - 44, bw, 44);
    let code = |c| Hit::App(wi, c);
    let title =
        |s: &mut Canvas, t: &str| line_at(s, Style::Title, m.x, body, m.w, t, palette().text, rtl);
    match st.step {
        Step::Welcome => {
            let ix = if rtl { m.x + m.w - 44 } else { m.x };
            icon(s, Icon::Install, ix, body, 44, false);
            let left = if rtl { m.x } else { m.x + 58 };
            line_at(
                s,
                Style::Title,
                left,
                body + 6,
                m.w - 58,
                tr(l, "Install Sefar OS", "تثبيت Sefar OS"),
                palette().text,
                rtl,
            );
            let y = paragraph(
                s,
                m.x,
                body + 62,
                m.w,
                tr(
                    l,
                    "This puts Sefar OS on a disk of this computer, so it starts without the USB drive. The disk you choose is erased completely: it gets a boot partition, a partition for your settings and files (/disk) and a Unix data partition (/data). A disk that has Sefar OS already can be updated instead, and keeps its files.",
                    "يضع هذا Sefar OS على قرص في هذا الحاسوب، فيعمل دون الفلاشة. القرص الذي تختاره يُمسح كله، ويصبح فيه قسم للإقلاع، وقسم لإعداداتك وملفاتك، وقسم بيانات بنظام لينكس (/data). والقرص الذي عليه Sefar OS من قبل يمكن تحديثه بدل ذلك، فتبقى ملفاته.",
                ),
                palette().soft,
                rtl,
            );
            paragraph(
                s,
                m.x,
                y + 12,
                m.w,
                tr(
                    l,
                    "Before you start: save anything you need from that disk. Afterwards, Secure Boot must be off, and you may need the computer's boot menu (often F12) to choose the disk.",
                    "قبل البدء: احفظ ما تحتاجه من ذلك القرص. وبعد التثبيت يجب أن يكون Secure Boot مطفأً، وقد تحتاج قائمة الإقلاع في الحاسوب لاختيار القرص، وتظهر غالباً بالمفتاح F12 عند التشغيل.",
                ),
                palette().soft,
                rtl,
            );
            button(
                s,
                hits,
                next,
                tr(l, "Next", "التالي"),
                code(C_NEXT),
                hover,
                accent(),
                true,
            );
        }
        Step::Choose => {
            title(s, tr(l, "Choose a disk", "اختر قرصاً"));
            let mut y = body + 50;
            if st.disks.is_empty() {
                line_at(
                    s,
                    Style::Body,
                    m.x,
                    y,
                    m.w,
                    tr(l, "No disks found.", "لم يُعثر على أقراص."),
                    palette().muted,
                    rtl,
                );
            }
            for (i, d) in st.disks.iter().enumerate() {
                let r = Rect::new(m.x, y, m.w, 58);
                let ok = usable(d);
                let picked = st.chosen == Some(i);
                let h = Hit::App(wi, C_DISK + i as u32);
                panes::draw(s, r, 17, Kind::Panel);
                if picked {
                    panes::chosen(s, r, 17);
                } else if ok && hover == h {
                    panes::hovered(s, r, 17);
                }
                let dot = if rtl { r.x + r.w - 26 } else { r.x + 26 };
                s.disc(
                    dot,
                    r.y + 29,
                    8,
                    if picked { accent() } else { palette().raised },
                    255,
                );
                let color = if ok { palette().text } else { palette().muted };
                let (tx, tw) = (r.x + 48, r.w - 96);
                line_at(s, Style::Strong, tx, r.y + 10, tw, &d.name, color, rtl);
                let info = if rtl {
                    alloc::format!("{} · {}", note(d, l), size(d.sectors))
                } else {
                    alloc::format!("{} · {}", size(d.sectors), note(d, l))
                };
                let info_color = if ok && d.partitioned && !d.earlier {
                    warning_text()
                } else {
                    palette().muted
                };
                line_at(s, Style::Small, tx, r.y + 34, tw, &info, info_color, rtl);
                if ok {
                    hits.push((r, h));
                }
                y += 66;
            }
            button(
                s,
                hits,
                back,
                tr(l, "Back", "رجوع"),
                code(C_BACK),
                hover,
                accent(),
                false,
            );
            if st.chosen.is_some() {
                button(
                    s,
                    hits,
                    next,
                    tr(l, "Next", "التالي"),
                    code(C_NEXT),
                    hover,
                    accent(),
                    true,
                );
            }
        }
        Step::Keep => {
            title(
                s,
                tr(l, "Sefar OS is on this disk", "على هذا القرص Sefar OS"),
            );
            let y = paragraph(
                s,
                m.x,
                body + 46,
                m.w,
                tr(
                    l,
                    "Update it to the version on this USB drive: accounts, settings, apps and files stay as they are.",
                    "حدّثه إلى النسخة التي على هذه الفلاشة: تبقى الحسابات والإعدادات والتطبيقات والملفات كما هي.",
                ),
                palette().soft,
                rtl,
            );
            paragraph(
                s,
                m.x,
                y + 12,
                m.w,
                tr(
                    l,
                    "Or erase the disk and install again. Then nothing on it stays.",
                    "أو امسح القرص وثبّت من جديد، فلا يبقى عليه شيء.",
                ),
                palette().soft,
                rtl,
            );
            let y = m.h - 44;
            let keep = p.at(m.w - 236, y, 236, 44);
            let erase = p.at(m.w - 236 - 12 - bw, y, bw, 44);
            let back = p.at(m.w - 236 - 24 - bw - 112, y, 112, 44);
            for (r, text, c, primary) in [
                (back, tr(l, "Back", "رجوع"), C_BACK, false),
                (
                    erase,
                    tr(l, "Erase and install", "امسح وثبّت"),
                    C_ERASE,
                    false,
                ),
                (
                    keep,
                    tr(l, "Update, keep my files", "حدّث واحتفظ بملفاتي"),
                    C_UPDATE,
                    true,
                ),
            ] {
                button(s, hits, r, text, code(c), hover, accent(), primary);
            }
        }
        Step::Confirm => {
            let d = st.chosen.and_then(|i| st.disks.get(i));
            title(s, tr(l, "Erase and install?", "مسح القرص والتثبيت؟"));
            let r = Rect::new(m.x, body + 50, m.w, 96);
            panes::draw(s, r, 17, Kind::Bad);
            if let Some(d) = d {
                let what = alloc::format!("{} · {}", d.name, size(d.sectors));
                line_at(
                    s,
                    Style::Strong,
                    r.x + 20,
                    r.y + 16,
                    r.w - 40,
                    &what,
                    palette().text,
                    rtl,
                );
            }
            paragraph(
                s,
                r.x + 20,
                r.y + 44,
                r.w - 40,
                tr(
                    l,
                    "Everything on this disk will be lost. This cannot be undone.",
                    "سيُحذف كل ما على هذا القرص، ولا يمكن التراجع عن ذلك.",
                ),
                palette().soft,
                rtl,
            );
            paragraph(
                s,
                m.x,
                r.y + r.h + 20,
                m.w,
                tr(
                    l,
                    "The system will ask you once more, in its own request sheet, before it writes anything.",
                    "سيسألك النظام مرة أخرى، في نافذة طلباته الخاصة، قبل أن يكتب أي شيء.",
                ),
                palette().soft,
                rtl,
            );
            button(
                s,
                hits,
                back,
                tr(l, "Back", "رجوع"),
                code(C_BACK),
                hover,
                accent(),
                false,
            );
            button(
                s,
                hits,
                next,
                tr(l, "Erase and install", "امسح وثبّت"),
                code(C_ERASE),
                hover,
                CARMINE,
                true,
            );
        }
        Step::Running => {
            let erase = st.what == What::Erase;
            title(
                s,
                if erase {
                    tr(l, "Installing...", "جارٍ التثبيت...")
                } else {
                    tr(l, "Updating...", "جارٍ التحديث...")
                },
            );
            paragraph(
                s,
                m.x,
                body + 46,
                m.w,
                if erase {
                    tr(
                        l,
                        "Approve in the system request when it appears. Writing the disk takes a few minutes; do not turn the computer off.",
                        "وافق في طلب النظام عندما يظهر. كتابة القرص تأخذ بضع دقائق، فلا تطفئ الحاسوب.",
                    )
                } else {
                    tr(
                        l,
                        "Approve in the system request when it appears. The new version is written and then checked; do not turn the computer off.",
                        "وافق في طلب النظام عندما يظهر. تُكتب النسخة الجديدة ثم تُفحص، فلا تطفئ الحاسوب.",
                    )
                },
                palette().soft,
                rtl,
            );
            // What the kernel is at: if the computer stops here, the
            // screen says where.
            let at = Rect::new(m.x, body + 152, m.w, 22);
            line_at(
                s,
                Style::Body,
                at.x,
                at.y,
                at.w,
                &st.stage,
                palette().soft,
                false,
            );
            // An indeterminate bar: a segment sliding along the track.
            let track = Rect::new(m.x, body + 130, m.w, 10);
            s.round_rect(track, 5, palette().text, 40);
            let seg = track.w / 4;
            let t = (now_ms.saturating_sub(st.started) / 12) as i32 % (track.w + seg);
            let (x0, x1) = if rtl {
                let right = track.x + track.w - t;
                (right.max(track.x), (right + seg).min(track.x + track.w))
            } else {
                (
                    (track.x + t - seg).max(track.x),
                    (track.x + t).min(track.x + track.w),
                )
            };
            if x1 > x0 {
                s.round_rect(Rect::new(x0, track.y, x1 - x0, track.h), 5, accent(), 255);
            }
        }
        Step::Done => {
            title(
                s,
                if st.what == What::Erase {
                    tr(l, "Sefar OS is installed", "تم تثبيت Sefar OS")
                } else {
                    tr(l, "Sefar OS is updated", "تم تحديث Sefar OS")
                },
            );
            let y = paragraph(
                s,
                m.x,
                body + 46,
                m.w,
                match st.what {
                    What::Erase => tr(
                        l,
                        "Remove the USB drive, then restart. If another system starts, choose this disk in the computer's boot menu (often F12; on a Mac, hold Option).",
                        "انزع الفلاشة ثم أعد التشغيل. إن بدأ نظام آخر، اختر هذا القرص من قائمة الإقلاع في الحاسوب، وتظهر غالباً بالمفتاح F12 عند التشغيل، وعلى الماك بالضغط على Option.",
                    ),
                    What::Update => tr(
                        l,
                        "Your accounts and files are as they were. Remove the USB drive, then restart.",
                        "حساباتك وملفاتك كما كانت. انزع الفلاشة ثم أعد التشغيل.",
                    ),
                    What::File(_) => tr(
                        l,
                        "The new version starts when you restart. If something is wrong with it, press the space bar while the computer starts and choose the previous version.",
                        "تبدأ النسخة الجديدة عند إعادة التشغيل. إن كان فيها خلل، فاضغط مفتاح المسافة أثناء بدء الحاسوب واختر النسخة السابقة.",
                    ),
                },
                palette().soft,
                rtl,
            );
            if st.what == What::Erase && !st.stage.is_empty() && st.stage != "done" {
                let y = paragraph(
                    s,
                    m.x,
                    y + 10,
                    m.w,
                    tr(
                        l,
                        "The computer's own start menu could not be changed:",
                        "لم يمكن تغيير قائمة الإقلاع في الحاسوب:",
                    ),
                    palette().soft,
                    rtl,
                );
                paragraph(s, m.x, y, m.w, &st.stage, palette().soft, false);
            }
            button(
                s,
                hits,
                next,
                tr(l, "Restart now", "أعد التشغيل الآن"),
                code(C_RESTART),
                hover,
                accent(),
                true,
            );
        }
        Step::Failed => {
            title(
                s,
                if st.what == What::Erase {
                    tr(l, "Not installed", "لم يتم التثبيت")
                } else {
                    tr(l, "Not updated", "لم يتم التحديث")
                },
            );
            let y = paragraph(
                s,
                m.x,
                body + 46,
                m.w,
                match st.what {
                    What::Erase => tr(
                        l,
                        "Nothing was installed. If the disk was being written when it stopped, it may need installing again.",
                        "لم يُثبَّت النظام. إن توقف أثناء الكتابة على القرص، فقد يلزم تثبيته من جديد.",
                    ),
                    What::Update => tr(
                        l,
                        "Accounts and files were not touched. If it stopped while writing, update once more from this USB drive.",
                        "لم تُمس الحسابات ولا الملفات. إن توقف أثناء الكتابة، فحدّث مرة أخرى من هذه الفلاشة.",
                    ),
                    What::File(_) => tr(
                        l,
                        "The version you have still starts, as before.",
                        "النسخة التي لديك تبدأ كما كانت.",
                    ),
                },
                palette().soft,
                rtl,
            );
            match why(st.code, l).filter(|_| st.what != What::Erase) {
                Some(t) => paragraph(s, m.x, y + 10, m.w, t, error_text(), rtl),
                None => paragraph(s, m.x, y + 10, m.w, &st.error, error_text(), false),
            };
            button(
                s,
                hits,
                next,
                tr(l, "Try again", "حاول مجدداً"),
                code(C_RETRY),
                hover,
                accent(),
                true,
            );
        }
    }
}

/// The welcome window when the system runs from the USB drive or ISO:
/// the language, then try it or install it.
pub fn draw_welcome(
    s: &mut Canvas,
    hits: &mut Vec<(Rect, Hit)>,
    wi: usize,
    c: Rect,
    hover: Hit,
    l: Lang,
) {
    // On a panel of glass, as every page.
    page::card(s, Rect::new(c.x + 8, c.y, c.w - 16, c.h - 8));
    let m = Rect::new(c.x + 32, c.y + 22, c.w - 64, c.h - 52);
    let rtl = l == Lang::Ar;
    let p = Page::new(m, l);
    line_at(
        s,
        Style::Title,
        m.x,
        m.y,
        m.w,
        tr(l, "Welcome to Sefar OS", "مرحباً بك في Sefar OS"),
        palette().text,
        rtl,
    );
    // The system's icon at the other end of the title line.
    let ix = if rtl { m.x } else { m.x + m.w - 40 };
    icon(s, Icon::About, ix, m.y - 6, 40, false);
    paragraph(
        s,
        m.x,
        m.y + 44,
        m.w,
        tr(
            l,
            "It is running from the USB drive. Try it as it is, or install it on this computer's disk.",
            "النظام يعمل الآن من الفلاشة. جرّبه كما هو، أو ثبّته على قرص هذا الحاسوب.",
        ),
        palette().soft,
        rtl,
    );
    // Language: two choices side by side.
    let t = tr(l, "Language", "اللغة");
    p.start(s, Style::Body, p.at(0, 116, m.w, 22), t, palette().soft);
    let half = (m.w - 12) / 2;
    let all = [("English", Lang::En, W_EN), ("العربية", Lang::Ar, W_AR)];
    for (n, (name, lang, code)) in all.into_iter().enumerate() {
        let r = p.at(n as i32 * (half + 12), 146, half, 48);
        let on = l == lang;
        let h = Hit::App(wi, code);
        let kind = if on { Kind::On } else { Kind::Press };
        p.button(s, r, kind, None, name, !on && hover == h, false);
        if !on {
            hits.push((r, h));
        }
    }
    let try_r = p.at(0, m.h - 48, half, 48);
    let inst_r = p.at(half + 12, m.h - 48, half, 48);
    button(
        s,
        hits,
        try_r,
        tr(l, "Try Sefar OS", "جرّب Sefar OS"),
        Hit::App(wi, W_TRY),
        hover,
        accent(),
        false,
    );
    button(
        s,
        hits,
        inst_r,
        tr(l, "Install Sefar OS", "ثبّت Sefar OS"),
        Hit::App(wi, W_INSTALL),
        hover,
        accent(),
        true,
    );
}
