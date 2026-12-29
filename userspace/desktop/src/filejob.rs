// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Copying, moving and deleting that takes long: `/bin/filejob` does it
//! beside the desktop, and a small window shows how far it is, what it is
//! at, about how long it still takes, and stops it. The desktop itself
//! touches no file here, so the pointer and the windows never wait for a
//! slow drive. What is done quickly shows no window at all.

use crate::files::size_text;
use crate::installer::{button, line_at, paragraph};
use crate::theme::*;
use crate::{A_FILES, App, Hit, Ui};
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use gui::{Canvas, Rect, Style, fit};
use libsefar as os;
use os::tree::name_of;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum What {
    Copy,
    Move,
    Delete,
    /// For good, out of the Trash.
    Purge,
}

/// What a Files window asks for.
pub struct Ask {
    pub what: What,
    /// The folder to put things in ("" when deleting).
    pub dest: String,
    pub paths: Vec<String>,
}

pub struct Job {
    pub ask: Ask,
    pid: u64,
    /// To the program (closing it means stop), and from it.
    input: Option<u64>,
    output: Option<u64>,
    partial: String,
    /// Bytes and files, in all and done; None: still counting.
    total: Option<(u64, u64)>,
    at: (u64, u64),
    name: String,
    /// What is there now, by name.
    pub made: Vec<String>,
    /// What could not be done: why (errno), and its name.
    pub failed: Vec<(i64, String)>,
    /// It said that it was through (or had stopped as told).
    ended: bool,
    pub stopped: bool,
    over: bool,
    began: u64,
    /// The Files window that asked.
    pub window: u64,
}

const C_STOP: u32 = 1;
const C_CLOSE: u32 = 2;
/// Quicker than this, no window is shown.
const PATIENCE: u64 = 500;
/// At most this many at once.
const MOST: usize = 4;
pub const SIZE: (i32, i32) = (460, 178);

impl Job {
    /// Start `/bin/filejob` for the person `uid`.
    fn start(ask: Ask, uid: u32, window: u64) -> os::Result<Job> {
        let me = format!("{uid}");
        let argv = ["filejob", me.as_str()];
        let t = crate::term::Term::spawn(80, 4, "/bin/filejob", &argv)?;
        let mut job = Job {
            ask,
            pid: t.pid,
            input: Some(t.stdin),
            output: Some(t.stdout),
            partial: String::new(),
            total: None,
            at: (0, 0),
            name: String::new(),
            made: Vec::new(),
            failed: Vec::new(),
            ended: false,
            stopped: false,
            over: false,
            began: os::uptime_ms(),
            window,
        };
        let mut text = Vec::new();
        let word = match job.ask.what {
            What::Copy => "copy",
            What::Move => "move",
            What::Delete => "delete",
            What::Purge => "purge",
        };
        let dest = if job.ask.dest.is_empty() {
            "-"
        } else {
            &job.ask.dest
        };
        for part in [word, dest]
            .into_iter()
            .chain(job.ask.paths.iter().map(String::as_str))
        {
            text.extend_from_slice(part.as_bytes());
            text.push(0);
        }
        text.push(0);
        let mut rest = &text[..];
        while !rest.is_empty() {
            match os::write(t.stdin, rest) {
                Ok(n @ 1..) => rest = &rest[n..],
                _ => {
                    job.stop();
                    break;
                }
            }
        }
        Ok(job)
    }

    /// Tell it to stop; it takes away what is half copied, then ends.
    pub fn stop(&mut self) {
        if let Some(fd) = self.input.take() {
            let _ = os::close(fd);
        }
    }

    fn line(&mut self, l: &str) {
        let (word, rest) = l.split_once(' ').unwrap_or((l, ""));
        let mut w = rest.splitn(3, ' ');
        let mut number = || w.next().and_then(|n| n.parse::<u64>().ok()).unwrap_or(0);
        match word {
            "total" => self.total = Some((number(), number())),
            "at" => {
                self.at = (number(), number());
                self.name = w.next().unwrap_or("").into();
            }
            "made" => self.made.push(rest.into()),
            "failed" => {
                let (why, name) = rest.split_once(' ').unwrap_or((rest, ""));
                self.failed.push((why.parse().unwrap_or(5), name.into()));
            }
            "end" => self.ended = true,
            "stopped" => (self.ended, self.stopped) = (true, true),
            _ => {}
        }
    }

    /// Read what it said; true when something changed.
    fn poll(&mut self) -> bool {
        let mut changed = false;
        let mut buf = [0u8; 1024];
        while let Some(fd) = self.output.filter(|fd| os::fd_ready(*fd)) {
            changed = true;
            match os::read(fd, &mut buf) {
                Ok(n @ 1..) => {
                    self.partial.push_str(&String::from_utf8_lossy(&buf[..n]));
                    while let Some(i) = self.partial.find('\n') {
                        let l: String = self.partial.drain(..=i).collect();
                        self.line(l.trim_end_matches('\n'));
                    }
                }
                _ => {
                    let _ = os::close(fd);
                    self.output = None;
                }
            }
        }
        // Its output ends when it does.
        if self.output.is_none() && !self.over {
            self.over = true;
            self.stop();
            if !self.ended && self.failed.is_empty() {
                // It died: nothing says that all was done.
                self.failed.push((5, String::new()));
            }
        }
        changed
    }

    fn deleting(&self) -> bool {
        matches!(self.ask.what, What::Delete | What::Purge)
    }

    /// Done of all, 0 to 1000.
    fn part(&self) -> u64 {
        let Some((bytes, files)) = self.total else {
            return 0;
        };
        let (done, all) = if bytes > 0 {
            (self.at.0, bytes)
        } else {
            (self.at.1, files)
        };
        (done.min(all) * 1000).checked_div(all).unwrap_or(0)
    }

    /// The window's title.
    pub fn title(&self, l: Lang) -> &'static str {
        match self.ask.what {
            What::Copy => tr(l, "Copying", "نسخ"),
            What::Move => tr(l, "Moving", "نقل"),
            _ => tr(l, "Deleting", "حذف"),
        }
    }

    /// "Copying 5 items to STICK".
    fn heading(&self, l: Lang) -> String {
        let what = match self.ask.paths.as_slice() {
            [one] => format!("\"{}\"", name_of(one)),
            many => items(many.len(), l),
        };
        let word = self.title(l);
        if self.deleting() {
            return format!("{word} {what}");
        }
        let to = name_of(&self.ask.dest);
        format!("{word} {what} {} {to}", tr(l, "to", "إلى"))
    }

    /// "12 MB of 40 MB, 1.2 MB a second, about 25 s left".
    fn progress(&self, l: Lang, now: u64) -> String {
        let Some((bytes, files)) = self.total else {
            return tr(l, "Counting the files…", "عدّ الملفات…").into();
        };
        let of = tr(l, "of", "من");
        if bytes == 0 {
            return format!("{} {of} {files}", self.at.1);
        }
        let mut t = format!("{} {of} {}", size_text(self.at.0), size_text(bytes));
        let ms = now.saturating_sub(self.began);
        // A speed means something after a while only.
        if ms >= 2000 && self.at.0 > 0 {
            let speed = (self.at.0 * 1000 / ms).max(1);
            let left = bytes.saturating_sub(self.at.0) / speed;
            t += &format!("   |   {}{}", size_text(speed), tr(l, "/s", "/ث"));
            t += &format!("   |   {}", time_left(left, l));
        }
        t
    }

    /// Why something was not done, in words for people.
    fn why(&self, l: Lang) -> String {
        let n = self.failed.len();
        let (code, name) = &self.failed[0];
        let why = match code {
            28 => tr(
                l,
                "There is not enough room there.",
                "لا توجد مساحة كافية هناك.",
            ),
            27 => tr(
                l,
                "The file is too big for this drive.",
                "الملف أكبر مما يقبله هذا القرص.",
            ),
            1 | 13 => tr(l, "It is not yours to use this way.", "ليس لك حق في ذلك."),
            30 => tr(l, "That place is read-only.", "هذا المكان للقراءة فقط."),
            2 => tr(l, "It is no longer there.", "لم يعد موجودًا."),
            _ => tr(
                l,
                "The drive did not answer, or was pulled out.",
                "القرص لم يستجب، أو نُزع.",
            ),
        };
        let what = if n > 1 {
            items(n, l)
        } else if name.is_empty() {
            return why.into();
        } else {
            format!("\"{name}\"")
        };
        format!("{}: {what}. {why}", tr(l, "Not done", "لم يتم"))
    }

    /// What to say in the Files window once it is over.
    pub fn note(&self, l: Lang) -> (String, bool) {
        if !self.failed.is_empty() {
            return (self.why(l), false);
        }
        if self.stopped {
            let t = tr(
                l,
                "Stopped. What was finished stays.",
                "توقّف. ما اكتمل يبقى.",
            );
            return (t.into(), true);
        }
        let done = match self.ask.what {
            What::Copy => tr(l, "Pasted", "تم لصق"),
            What::Move => tr(l, "Moved", "تم نقل"),
            _ => tr(l, "Deleted", "تم حذف"),
        };
        (format!("{done} {}.", items(self.ask.paths.len(), l)), true)
    }
}

/// "5 items".
pub fn items(n: usize, l: Lang) -> String {
    match (l, n) {
        (Lang::En, 1) => "1 item".into(),
        (Lang::En, _) => format!("{n} items"),
        (Lang::Ar, 1) => "عنصر واحد".into(),
        (Lang::Ar, 2) => "عنصرين".into(),
        (Lang::Ar, 3..=10) => format!("{n} عناصر"),
        (Lang::Ar, _) => format!("{n} عنصرًا"),
    }
}

fn time_left(s: u64, l: Lang) -> String {
    let (n, unit) = if s < 60 {
        (s.max(1), tr(l, "s left", "ث متبقية"))
    } else {
        (s.div_ceil(60), tr(l, "min left", "د متبقية"))
    };
    format!("{} {n} {unit}", tr(l, "about", "نحو"))
}

impl Ui {
    /// Files asked for something that may take long.
    pub fn start_job(&mut self, ask: Ask, window: u64) {
        let l = self.lang;
        let busy = self.jobs.len()
            + self
                .wins
                .iter()
                .filter(|w| matches!(w.app, App::Job(_)))
                .count();
        let job = if busy < MOST {
            Job::start(ask, self.user_uid, window).ok()
        } else {
            None
        };
        match job {
            Some(j) => self.jobs.push(Box::new(j)),
            None => self.say(
                tr(
                    l,
                    "Not started: too much is being copied now. Try again after it.",
                    "لم يبدأ: هناك نسخ كثير الآن. أعد المحاولة بعد انتهائه.",
                )
                .into(),
                5000,
            ),
        }
    }

    /// How far they are; those that take long get a window.
    pub fn pump_jobs(&mut self) -> bool {
        let now = os::uptime_ms();
        let mut changed = false;
        let mut done = Vec::new();
        for mut j in core::mem::take(&mut self.jobs) {
            j.poll();
            if j.over {
                done.push(j);
            } else if now >= j.began + PATIENCE && !self.locked {
                let i = self.place(A_FILES, App::Job(j), SIZE.0, SIZE.1);
                // In the middle: it is what the person is waiting for.
                let wa = self.work_area();
                let r = &mut self.wins[i].r;
                r.x = wa.x + (wa.w - r.w).max(0) / 2;
                r.y = wa.y + (wa.h - r.h).max(0) / 2;
                changed = true;
            } else {
                self.jobs.push(j);
            }
        }
        let mut areas = Vec::new();
        let mut i = 0;
        while i < self.wins.len() {
            let w = &mut self.wins[i];
            if let App::Job(j) = &mut w.app {
                let told = j.poll();
                if told && !w.minimized {
                    areas.push(w.r);
                }
                if told && j.over {
                    // Something went wrong: the window stays to say what.
                    if j.failed.is_empty() {
                        if let App::Job(j) = self.wins.remove(i).app {
                            done.push(j);
                        }
                        changed = true;
                        continue;
                    }
                    self.job_over(i);
                }
            }
            i += 1;
        }
        for r in areas {
            self.invalidate(r);
        }
        for j in done {
            changed = true;
            self.zombies.push(j.pid);
            self.show_result(&j);
        }
        changed
    }

    /// The job of window `i` is over, and the window stays.
    fn job_over(&mut self, i: usize) {
        let App::Job(j) = &self.wins[i].app else {
            return;
        };
        self.zombies.push(j.pid);
        let (dest, sources) = (j.ask.dest.clone(), j.ask.paths.clone());
        self.refresh_files(&dest, &sources);
    }

    /// Files windows that show what a job changed read it again.
    pub fn refresh_files(&mut self, dest: &str, sources: &[String]) {
        self.as_person();
        for w in &mut self.wins {
            if let App::Files(f) = &mut w.app
                && f.shows(dest, sources)
            {
                f.refresh_keeping();
            }
        }
        self.as_system();
    }

    fn show_result(&mut self, j: &Job) {
        self.refresh_files(&j.ask.dest, &j.ask.paths);
        let (note, good) = j.note(self.lang);
        let from = self.wins.iter_mut().find_map(|w| match &mut w.app {
            App::Files(f) if w.id == j.window => Some(f),
            _ => None,
        });
        match from {
            Some(f) => f.job_done(&j.ask, &j.made, note, good),
            None if !good => self.say(note, 8000),
            None => {}
        }
    }

    /// Someone else will sit here, or the computer goes off: whatever is
    /// half copied is taken away, for which it gets a little time.
    pub fn stop_jobs(&mut self) {
        let mut jobs = core::mem::take(&mut self.jobs);
        let mut i = 0;
        while i < self.wins.len() {
            if matches!(self.wins[i].app, App::Job(_)) {
                if let App::Job(j) = self.wins.remove(i).app {
                    jobs.push(j);
                }
            } else {
                i += 1;
            }
        }
        jobs.retain(|j| !j.over);
        for j in &mut jobs {
            j.stop();
        }
        let end = os::uptime_ms() + 3000;
        for mut j in jobs {
            while !j.over && os::uptime_ms() < end {
                j.poll();
                os::sleep_ms(10);
            }
            self.zombies.push(j.pid);
        }
    }

    /// A click in the window of a job.
    pub fn job_click(&mut self, i: usize, code: u32) {
        if let App::Job(j) = &mut self.wins[i].app {
            match code {
                C_STOP => j.stop(),
                C_CLOSE => self.close(i),
                _ => {}
            }
        }
    }

    /// The window is closed: that stops it. It is watched to its end, for
    /// the Files windows to show what is there.
    pub fn job_closed(&mut self, mut j: Box<Job>) {
        if j.over {
            return;
        }
        j.stop();
        // No window again for what remains of it.
        j.began = u64::MAX - PATIENCE;
        self.jobs.push(j);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw(
    s: &mut Canvas,
    hits: &mut Vec<(Rect, Hit)>,
    wi: usize,
    c: Rect,
    j: &Job,
    hover: Hit,
    l: Lang,
) {
    let rtl = l == Lang::Ar;
    crate::page::card(s, Rect::new(c.x + 8, c.y, c.w - 16, c.h - 8));
    let m = Rect::new(c.x + 26, c.y + 14, c.w - 52, c.h - 36);
    let head = fit(Style::Strong, &j.heading(l), m.w);
    line_at(s, Style::Strong, m.x, m.y, m.w, &head, palette().text, rtl);
    let by = m.y + m.h - 36;
    let b = Rect::new(if rtl { m.x } else { m.x + m.w - 110 }, by, 110, 36);
    if j.over {
        let red = error_text();
        paragraph(s, m.x, m.y + 30, m.w, &j.why(l), red, rtl);
        let t = tr(l, "Close", "إغلاق");
        button(s, hits, b, t, Hit::App(wi, C_CLOSE), hover, accent(), true);
        return;
    }
    let bar = Rect::new(m.x, m.y + 34, m.w, 10);
    let p = crate::page::Page::new(m, l);
    crate::page::meter(s, &p, bar, j.part() as u32, accent());
    let t = fit(Style::Small, &j.progress(l, os::uptime_ms()), m.w);
    line_at(s, Style::Small, m.x, m.y + 54, m.w, &t, palette().soft, rtl);
    let t = fit(Style::Small, &j.name, m.w);
    line_at(
        s,
        Style::Small,
        m.x,
        m.y + 74,
        m.w,
        &t,
        palette().muted,
        rtl,
    );
    let percent = format!("{}%", j.part() / 10);
    let side = Rect::new(if rtl { b.x + b.w + 12 } else { m.x }, by, m.w - 122, 36);
    line_at(
        s,
        Style::Strong,
        side.x,
        side.y + 9,
        side.w,
        &percent,
        palette().text,
        rtl,
    );
    if j.input.is_some() {
        let t = tr(l, "Cancel", "إلغاء");
        button(s, hits, b, t, Hit::App(wi, C_STOP), hover, accent(), false);
    } else {
        let t = tr(l, "Stopping…", "يتوقف…");
        s.label_center(Style::Body, b.x, b.w, b.y + 9, t, palette().muted);
    }
}
