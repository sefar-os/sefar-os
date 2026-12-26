// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The install window of a .sr file (an app or a display driver),
//! docs/install-progress-plan.md: what is being installed, its four steps
//! (check, consent, copy, register) with the copy's progress, and the end:
//! Open, Restart, or why it failed.
//!
//! The work is `/bin/app install --progress FILE`, a separate program: it checks the
//! signature and asks through the kernel's consent sheet, which no program
//! draws or answers. This window only shows the `@` lines it prints
//! (userspace/app/src/main.rs, `mark`); it decides nothing.

use crate::Hit;
use crate::installer::{button, line_at, paragraph};
use crate::page::{self, Page};
use crate::theme::*;
use alloc::string::String;
use alloc::vec::Vec;
use gui::{Canvas, Rect, Style};
use libsefar as os;

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Running,
    Done,
    Failed,
}

pub struct PkgInstall {
    file: String,
    driver: bool,
    name: String,
    version: String,
    /// The step now: 0 check, 1 consent, 2 copy, 3 register.
    step: usize,
    copy: u32,
    state: State,
    why: String,
    id: String,
    pid: u64,
    out: u64,
    partial: String,
    last: String,
    started: u64,
    /// Set by a click, taken by the desktop.
    pub open_id: Option<String>,
    pub close_me: bool,
}

const C_OPEN: u32 = 1;
const C_RESTART: u32 = 2;
const C_CLOSE: u32 = 3;

impl PkgInstall {
    /// Start `/bin/app install FILE` (as whoever calls: Files runs it).
    pub fn start(file: &str) -> os::Result<PkgInstall> {
        let t =
            crate::term::Term::spawn(80, 4, "/bin/app", &["app", "install", "--progress", file])?;
        let _ = os::close(t.stdin);
        let name = file.rsplit('/').next().unwrap_or(file).into();
        Ok(PkgInstall {
            file: file.into(),
            driver: false,
            name,
            version: String::new(),
            step: 0,
            copy: 0,
            state: State::Running,
            why: String::new(),
            id: String::new(),
            pid: t.pid,
            out: t.stdout,
            partial: String::new(),
            last: String::new(),
            started: os::sysinfo().uptime_ms,
            open_id: None,
            close_me: false,
        })
    }

    fn line(&mut self, l: &str) {
        let Some(m) = l.strip_prefix('@') else {
            if !l.trim().is_empty() {
                self.last = l.trim().into();
            }
            return;
        };
        let mut w = m.split_whitespace();
        match (w.next(), w.next()) {
            (Some("pkg"), Some(kind)) => {
                self.driver = kind == "driver";
                self.version = w.next().unwrap_or("").into();
                let rest: Vec<&str> = w.collect();
                if !rest.is_empty() {
                    self.name = rest.join(" ");
                }
            }
            (Some("step"), Some(s)) => {
                self.step = match s {
                    "check" => 0,
                    "consent" => 1,
                    "copy" => 2,
                    _ => 3,
                };
                if s == "copy" {
                    self.copy = w.next().and_then(|p| p.parse().ok()).unwrap_or(0).min(100);
                }
            }
            (Some("done"), Some(kind)) => {
                self.driver = kind == "driver";
                self.id = w.next().unwrap_or("").into();
                self.copy = 100;
                self.step = 4;
                self.state = State::Done;
            }
            (Some("failed"), Some(s)) => {
                self.step = match s {
                    "check" => 0,
                    "consent" => 1,
                    "copy" => 2,
                    _ => 3,
                };
                let rest: Vec<&str> = w.collect();
                self.why = rest.join(" ");
                self.state = State::Failed;
            }
            _ => {}
        }
    }

    /// Read what `app` printed; true when the window must be redrawn.
    pub fn poll(&mut self) -> bool {
        if self.out == u64::MAX {
            return false;
        }
        let mut changed = false;
        let mut buf = [0u8; 512];
        while self.out != u64::MAX && os::fd_ready(self.out) {
            match os::read(self.out, &mut buf) {
                Ok(0) | Err(_) => {
                    let _ = os::close(self.out);
                    self.out = u64::MAX;
                }
                Ok(n) => {
                    self.partial.push_str(&String::from_utf8_lossy(&buf[..n]));
                    while let Some(i) = self.partial.find('\n') {
                        let l: String = self.partial.drain(..=i).collect();
                        self.line(l.trim_end());
                    }
                    changed = true;
                }
            }
        }
        if let Ok(Some(code)) = os::try_wait(self.pid) {
            if self.out != u64::MAX {
                let _ = os::close(self.out);
                self.out = u64::MAX;
            }
            if self.state == State::Running {
                self.state = if code == 0 {
                    State::Done
                } else {
                    State::Failed
                };
                if self.why.is_empty() {
                    self.why = core::mem::take(&mut self.last);
                }
            }
            changed = true;
        }
        // The dot of the running step moves.
        changed || self.state == State::Running
    }

    pub fn click(&mut self, code: u32) {
        match code {
            C_OPEN if !self.id.is_empty() => self.open_id = Some(self.id.clone()),
            C_RESTART => {
                os::audit("restart after installing a display driver");
                let _ = os::reboot();
            }
            C_CLOSE => self.close_me = true,
            _ => {}
        }
    }

    /// The window was closed: the install goes on; its output is not read.
    pub fn close(&mut self) -> Option<u64> {
        if self.out != u64::MAX {
            let _ = os::close(self.out);
            self.out = u64::MAX;
        }
        None
    }
}

/// Why it failed, in words for people.
fn why_text(st: &PkgInstall, l: Lang) -> String {
    let w = st.why.as_str();
    let (en, ar) = match w.split_whitespace().next().unwrap_or("") {
        "signature" => (
            "The file is damaged or its signature is not valid.",
            "الملف تالف أو توقيعه غير صحيح.",
        ),
        "unreadable" => ("The file could not be read.", "تعذّرت قراءة الملف."),
        "description" => (
            "The app's description inside the file is not valid.",
            "وصف التطبيق داخل الملف غير صالح.",
        ),
        "other-key" => (
            "An app with this id is installed from another developer: remove it first.",
            "تطبيق بهذا المعرّف مثبّت من مطوّر آخر: أزله أولًا.",
        ),
        "driver-key" => (
            "Display drivers must be signed by Sefar OS; this one is not.",
            "درايفر الشاشة يجب أن يوقّعه Sefar OS، وهذا ليس كذلك.",
        ),
        "other-card" => (
            "This driver is for another display card than this computer's.",
            "هذا الدرايفر لكرت شاشة غير كرت هذا الحاسوب.",
        ),
        "not-admin" => (
            "Installing needs an administrator.",
            "التثبيت يحتاج إلى مدير للنظام.",
        ),
        "declined" => ("Not installed: you said no.", "لم يُثبَّت: اخترت الرفض."),
        "write" => (
            "The files could not be written to the disk.",
            "تعذّرت كتابة الملفات على القرص.",
        ),
        _ => {
            return String::from(if w.is_empty() {
                tr(l, "It stopped.", "توقّف.")
            } else {
                w
            });
        }
    };
    String::from(tr(l, en, ar))
}

#[allow(clippy::too_many_arguments)]
pub fn draw(
    s: &mut Canvas,
    hits: &mut Vec<(Rect, Hit)>,
    wi: usize,
    c: Rect,
    st: &PkgInstall,
    hover: Hit,
    l: Lang,
    now_ms: u64,
) {
    page::card(s, Rect::new(c.x + 8, c.y, c.w - 16, c.h - 8));
    let m = Rect::new(c.x + 28, c.y + 18, c.w - 56, c.h - 44);
    let rtl = l == Lang::Ar;
    let p = Page::new(m, l);
    let kind = if st.driver {
        tr(l, "Display driver", "درايفر شاشة")
    } else {
        tr(l, "App", "تطبيق")
    };
    let mut title = st.name.clone();
    if !st.version.is_empty() {
        title = alloc::format!("{} {}", title, st.version);
    }
    line_at(s, Style::Title, m.x, m.y, m.w, &title, palette().text, rtl);
    line_at(
        s,
        Style::Small,
        m.x,
        m.y + 34,
        m.w,
        kind,
        palette().muted,
        rtl,
    );

    let names = [
        tr(l, "Check the signature", "فحص التوقيع"),
        tr(l, "Your answer", "موافقتك"),
        tr(l, "Copy the files", "نسخ الملفات"),
        if st.driver {
            tr(l, "Add the driver", "تسجيل الدرايفر")
        } else {
            tr(l, "Add the app", "تسجيل التطبيق")
        },
    ];
    let mut y = m.y + 70;
    for (n, name) in names.iter().enumerate() {
        let done = n < st.step || st.state == State::Done;
        let failed = st.state == State::Failed && n == st.step;
        let now = n == st.step && st.state == State::Running;
        // A dot for each step: green done, red failed, the accent (blinking)
        // for the one running, grey for those to come.
        let color = if failed {
            CARMINE
        } else if done {
            JADE
        } else if now {
            accent()
        } else {
            palette().raised
        };
        let dx = if rtl { m.x + m.w - 9 } else { m.x + 9 };
        let blink = now && (now_ms / 400) % 2 == 0;
        if !blink {
            s.disc(dx, y + 10, 7, color, 255);
        }
        let tx = if rtl { m.x } else { m.x + 28 };
        line_at(
            s,
            Style::Body,
            tx,
            y,
            m.w - 28,
            name,
            if done || now || failed {
                palette().text
            } else {
                palette().muted
            },
            rtl,
        );
        y += 32;
        if n == 2 && (now || done) {
            let bar = Rect::new(m.x + 28, y - 4, m.w - 56, 8);
            page::meter(s, &p, bar, st.copy * 10, accent());
            y += 14;
        }
    }

    y += 6;
    match st.state {
        State::Running => {
            let secs = now_ms.saturating_sub(st.started) / 1000;
            let t = if st.step == 1 {
                tr(
                    l,
                    "The system asks you in its own window before installing.",
                    "يسألك النظام في نافذته الخاصة قبل التثبيت.",
                )
            } else {
                tr(l, "Installing…", "جارٍ التثبيت…")
            };
            paragraph(s, m.x, y, m.w, t, palette().soft, rtl);
            let _ = secs;
        }
        State::Done => {
            let t = if st.driver {
                tr(
                    l,
                    "Installed. The driver starts when the system starts again.",
                    "تم التثبيت. يعمل الدرايفر بعد إعادة تشغيل النظام.",
                )
            } else {
                tr(l, "Installed.", "تم التثبيت.")
            };
            paragraph(s, m.x, y, m.w, t, success_text(), rtl);
        }
        State::Failed => {
            let t = why_text(st, l);
            paragraph(s, m.x, y, m.w, &t, error_text(), rtl);
        }
    }

    let bw = 150;
    let by = m.y + m.h - 44;
    let main = Rect::new(if rtl { m.x } else { m.x + m.w - bw }, by, bw, 44);
    let second = Rect::new(
        if rtl {
            m.x + bw + 12
        } else {
            m.x + m.w - 2 * bw - 12
        },
        by,
        bw,
        44,
    );
    let code = |c| Hit::App(wi, c);
    match st.state {
        State::Done if st.driver => {
            button(
                s,
                hits,
                main,
                tr(l, "Restart now", "أعد التشغيل الآن"),
                code(C_RESTART),
                hover,
                accent(),
                true,
            );
            button(
                s,
                hits,
                second,
                tr(l, "Later", "لاحقًا"),
                code(C_CLOSE),
                hover,
                accent(),
                false,
            );
        }
        State::Done => {
            button(
                s,
                hits,
                main,
                tr(l, "Open", "افتح"),
                code(C_OPEN),
                hover,
                accent(),
                true,
            );
            button(
                s,
                hits,
                second,
                tr(l, "Close", "أغلق"),
                code(C_CLOSE),
                hover,
                accent(),
                false,
            );
        }
        _ => {
            button(
                s,
                hits,
                main,
                tr(l, "Close", "أغلق"),
                code(C_CLOSE),
                hover,
                accent(),
                false,
            );
        }
    }
    let _ = &st.file;
}
