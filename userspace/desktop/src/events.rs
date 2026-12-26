// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Kernel audit-log lines turned into short sentences for people.
//!
//! A line looks like `[12.345] pid 4 ai: consent #1 asked: ...`. The raw
//! log stays available (Activity: "Raw log"); this is only the friendly view.

use crate::theme::*;
use alloc::format;
use alloc::string::String;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Request,
    Allowed,
    Refused,
    Sandbox,
    Done,
    /// An app told something.
    App,
    Other,
}

impl Kind {
    pub fn color(self) -> u32 {
        match self {
            Kind::Request => SAFFRON,
            Kind::Allowed | Kind::Done => JADE,
            Kind::Refused => CARMINE,
            Kind::Sandbox | Kind::App => LAPIS,
            Kind::Other => palette().muted,
        }
    }
}

pub struct Event {
    pub secs: u64,
    pub pid: u64,
    pub who: String,
    pub text: String,
    pub kind: Kind,
    /// Written by or about an agent.
    pub agent: bool,
}

fn who_name(program: &str, l: Lang) -> String {
    match program {
        "ai" => tr(l, "Assistant", "المساعد").into(),
        "desktop" => tr(l, "You", "أنت").into(),
        "kernel" => tr(l, "System", "النظام").into(),
        p => p.into(),
    }
}

/// Parse and describe one audit line.
pub fn describe(line: &str, l: Lang) -> Option<Event> {
    let line = line.trim_end();
    let (time, rest) = line.strip_prefix('[')?.split_once("] ")?;
    let secs = time.split('.').next()?.parse().ok()?;
    let (head, msg) = rest.split_once(": ")?;
    let mut f = head.split(' ');
    let _ = f.next();
    let pid = f.next()?.parse().ok()?;
    let program = f.next().unwrap_or("?");
    let who = who_name(program, l);
    let agent = head.contains(" agent=")
        || program == "ai"
        || msg.contains(" ai:")
        || msg.contains("pid") && msg.contains(" ai");
    let ar = l == Lang::Ar;
    let (kind, text) = if let Some(r) = msg.strip_prefix("request via ") {
        let what = r.split_once(": ").map_or(r, |x| x.1);
        (
            Kind::Other,
            if ar {
                format!("طلب جديد: {}", what)
            } else {
                format!("New task: {}", what)
            },
        )
    } else if let Some((_, q)) = msg.split_once(" asked: ") {
        (
            Kind::Request,
            if ar {
                format!("يطلب إذنك: {}", q)
            } else {
                format!("Asked you: {}", q.trim_end_matches('.'))
            },
        )
    } else if msg.ends_with("allowed by the user") {
        (
            Kind::Allowed,
            tr(l, "Allowed the request", "سمح بالطلب").into(),
        )
    } else if msg.ends_with("refused by the user") {
        (
            Kind::Refused,
            tr(l, "Refused the request", "رفض الطلب").into(),
        )
    } else if let Some((_, why)) = msg.split_once(" refused: ") {
        (
            Kind::Refused,
            if ar {
                format!("رُفض الطلب: {}", why)
            } else {
                format!("Request refused: {}", why)
            },
        )
    } else if let Some(r) = msg.strip_prefix("deny ") {
        let (what, why) = r.split_once(": ").unwrap_or((r, ""));
        let what = what.split_once(' ').map_or(what, |x| x.1);
        let _ = why;
        (
            Kind::Refused,
            if ar {
                format!("منعته القواعد: {}", what)
            } else {
                format!("Blocked by the rules: {}", what)
            },
        )
    } else if msg.starts_with("user approved") || msg.starts_with("user declined") {
        return None; // the dialog's own line already says it
    } else if let Some(r) = msg.strip_prefix("done ") {
        let what = r.split_once(' ').map_or(r, |x| x.1);
        (
            Kind::Done,
            if ar {
                format!("تم: {}", what)
            } else {
                format!("Done: {}", what)
            },
        )
    } else if let Some(r) = msg.strip_prefix("failed ") {
        let what = r.split_once(' ').map_or(r, |x| x.1);
        (
            Kind::Refused,
            if ar {
                format!("فشل: {}", what)
            } else {
                format!("Failed: {}", what)
            },
        )
    } else if let Some(c) = msg.strip_prefix("sandbox caps=") {
        let caps = u64::from_str_radix(c.trim_start_matches("0x"), 16).unwrap_or(0);
        let screen = caps & libsefar::cap::DISPLAY != 0;
        (
            Kind::Sandbox,
            if screen {
                tr(l, "Started in a sandbox", "بدأ داخل العزل").into()
            } else {
                tr(
                    l,
                    "Started in a sandbox · no screen access",
                    "بدأ داخل العزل · بلا وصول للشاشة",
                )
                .into()
            },
        )
    } else if let Some(u) = msg.strip_prefix("setuid ") {
        (
            Kind::Other,
            if ar {
                format!("بدأ جلسة المستخدم {}", u)
            } else {
                format!("Session for user {}", u)
            },
        )
    } else if msg == "screen locked" {
        (Kind::Other, tr(l, "Locked the screen", "قفل الشاشة").into())
    } else if msg == "screen unlocked" {
        (
            Kind::Other,
            tr(l, "Unlocked the screen", "فتح قفل الشاشة").into(),
        )
    } else if msg.starts_with("screen unlock: wrong") {
        (
            Kind::Refused,
            tr(
                l,
                "Wrong password at the lock screen",
                "كلمة مرور خاطئة في شاشة القفل",
            )
            .into(),
        )
    } else if let Some(r) = msg.strip_prefix("stopped agent pid ") {
        let pid = r.split(' ').next().unwrap_or("");
        (
            Kind::Refused,
            if ar {
                format!("أوقف الوكيل (pid {})", pid)
            } else {
                format!("Stopped the agent (pid {})", pid)
            },
        )
    } else if msg.starts_with("assistant switched") {
        (
            Kind::Other,
            tr(
                l,
                "Switched the assistant on or off",
                "شغّل المساعد أو أوقفه",
            )
            .into(),
        )
    } else if msg == "reboot" || msg == "shutdown" {
        (
            Kind::Other,
            if ar {
                "إعادة التشغيل أو الإيقاف".into()
            } else {
                format!("Asked to {}", msg)
            },
        )
    } else {
        (Kind::Other, msg.into())
    };
    Some(Event {
        secs,
        pid,
        who,
        text,
        kind,
        agent,
    })
}

/// Capability bits from the newest "sandbox caps=" line of `pid`.
pub fn caps_of(log: &[String], pid: u64) -> Option<u64> {
    let tag = format!("pid {} ", pid);
    log.iter().rev().find_map(|l| {
        if !l.contains(&tag) {
            return None;
        }
        let c = l.split("sandbox caps=").nth(1)?;
        u64::from_str_radix(c.trim().trim_start_matches("0x"), 16).ok()
    })
}

pub fn ago(now_s: u64, at: u64, l: Lang) -> String {
    let d = now_s.saturating_sub(at);
    match (d, l) {
        (0..=9, Lang::En) => "now".into(),
        (0..=9, Lang::Ar) => "الآن".into(),
        (10..=59, Lang::En) => format!("{} s ago", d),
        (10..=59, Lang::Ar) => format!("قبل {} ث", d),
        (_, Lang::En) => format!("{} min ago", d / 60),
        (_, Lang::Ar) => format!("قبل {} د", d / 60),
    }
}
