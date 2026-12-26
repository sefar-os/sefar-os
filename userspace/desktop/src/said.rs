// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! What a consent request says, in the person's language.

extern crate alloc;
use alloc::string::String;
use alloc::vec::Vec;
use alloc::{format, vec};

/// A request in the person's words. Only a question whose every word is
/// known (the kernel's own, and those of `app` and the Assistant) is said
/// anew; any other is shown exactly as it was asked.
#[derive(Default, Debug, PartialEq)]
pub struct Said {
    pub title: String,
    /// The line under it.
    pub sub: String,
    /// A warning, and whether what is asked cannot be undone.
    pub flag: String,
    pub bad: bool,
    /// Under "Show details": a name and what it is.
    pub rows: Vec<(&'static str, String)>,
    /// The program's own text goes in its box, not under a known name.
    pub known: bool,
    /// The file it is about.
    pub path: String,
}

/// What stands between `a` and `b` in `t`, when `t` is just that.
fn between<'a>(t: &'a str, a: &str, b: &str) -> Option<&'a str> {
    t.strip_prefix(a)?.strip_suffix(b)
}

fn line<'a>(detail: &'a str, name: &str) -> &'a str {
    detail
        .lines()
        .find_map(|l| l.strip_prefix(name))
        .unwrap_or("")
        .trim()
}

pub fn say(program: &str, t: &str, d: &str, ar: bool) -> Said {
    let plain = Said {
        title: t.into(),
        ..Said::default()
    };
    if t == "Listen to the microphone, until this program is closed?" {
        let mut rows = Vec::new();
        if !d.trim().is_empty() {
            rows.push((tr(ar, "In its words", "بكلماته"), d.replace('\n', " ")));
        }
        return Said {
            title: tr(ar, "Listen to the microphone?", "الاستماع إلى الميكروفون؟").into(),
            sub: tr(ar, "Until this program is closed", "حتى يُغلق هذا البرنامج").into(),
            rows,
            known: true,
            ..plain
        };
    }
    if program == "ai" {
        return assistant(t, ar).unwrap_or(plain);
    }
    if let Some((disk, size)) = between(
        t,
        "Erase the disk ",
        " MiB) and install Sefar OS on it? Everything on it will be lost.",
    )
    .and_then(|m| m.split_once(" ("))
    {
        return Said {
            title: match ar {
                true => format!("محو القرص {disk} وتثبيت Sefar OS عليه؟"),
                false => format!("Erase the disk {disk} and install Sefar OS?"),
            },
            sub: tr(ar, "Everything on it will be lost", "سيضيع كل ما عليه").into(),
            flag: tr(ar, "This cannot be undone", "لا يمكن التراجع عنه").into(),
            bad: true,
            rows: vec![
                (tr(ar, "Disk", "القرص"), format!("{disk} · {size} MiB")),
                (
                    tr(ar, "New partitions", "الأقسام الجديدة"),
                    tr(ar, "boot, and SEFAR for files", "الإقلاع، وSEFAR للملفات").into(),
                ),
            ],
            known: true,
            ..plain
        };
    }
    if let Some((disk, new)) = between(
        t,
        "Update the disk ",
        "? Your accounts, settings and files stay.",
    )
    .and_then(|m| m.split_once(" to "))
    {
        let keeps = d.contains("stays, to go back to");
        return Said {
            title: match ar {
                true => format!("تحديث النظام إلى {new}؟"),
                false => format!("Update the system to {new}?"),
            },
            sub: tr(
                ar,
                "Your accounts, settings and files stay",
                "تبقى حساباتك وإعداداتك وملفاتك",
            )
            .into(),
            rows: vec![
                (tr(ar, "Disk", "القرص"), disk.into()),
                (tr(ar, "Version now", "الإصدار الآن"), line(d, "Now:").into()),
                (
                    tr(ar, "After it", "بعده"),
                    if keeps {
                        tr(
                            ar,
                            "The version there now stays, to go back to",
                            "يبقى الإصدار الحالي للرجوع إليه",
                        )
                    } else {
                        tr(
                            ar,
                            "The version there now is replaced",
                            "يُستبدل الإصدار الحالي",
                        )
                    }
                    .into(),
                ),
            ],
            known: true,
            ..plain
        };
    }
    if program != "app" {
        return plain;
    }
    // "Install the app "Calculator" 1.0.0?" and the like.
    let quoted = |rest: &str| -> Option<(String, String)> {
        let (name, version) = rest.strip_prefix('"')?.rsplit_once("\" ")?;
        Some((name.into(), version.strip_suffix('?')?.into()))
    };
    for (head, en, a) in [
        ("Install the app ", "Install", "تثبيت"),
        ("Update the app ", "Update", "تحديث"),
    ] {
        let Some((name, version)) = t.strip_prefix(head).and_then(quoted) else {
            continue;
        };
        let by = line(d, "Developer:");
        let by = by
            .strip_suffix("(as they wrote it; not verified)")
            .unwrap_or(by)
            .trim();
        let id = d.lines().next().unwrap_or("");
        let id = id
            .rsplit_once('(')
            .map_or(id, |i| i.1)
            .trim_end_matches(')');
        return Said {
            title: match ar {
                true => format!("{a} «{name}»؟"),
                false => format!("{en} “{name}”?"),
            },
            sub: match ar {
                true => format!("الإصدار {version}، والمطوّر {by} كما كتبه هو"),
                false => format!("Version {version}, by {by} as they wrote it"),
            },
            flag: tr(ar, "Developer not verified", "المطوّر غير متحقَّق منه").into(),
            rows: vec![
                (tr(ar, "Name", "المعرّف"), id.into()),
                (tr(ar, "Key", "المفتاح"), line(d, "Key:").into()),
                (tr(ar, "Size", "الحجم"), line(d, "Size:").into()),
            ],
            known: true,
            ..plain
        };
    }
    if let Some(name) = between(t, "Remove the app ", "?") {
        let name = name.replace('"', "");
        return Said {
            title: match ar {
                true => format!("إزالة {name}؟"),
                false => format!("Remove {name}?"),
            },
            sub: tr(
                ar,
                "Its files go; your documents stay",
                "تُحذف ملفاته، وتبقى مستنداتك",
            )
            .into(),
            known: true,
            ..plain
        };
    }
    if let Some((name, rest)) = t
        .strip_prefix("Install the display driver \"")
        .and_then(|m| m.split_once("\" "))
        && let Some((version, card)) = rest
            .strip_suffix('?')
            .and_then(|m| m.split_once(" for the card "))
    {
        return Said {
            title: match ar {
                true => format!("تثبيت تعريف الشاشة «{name}»؟"),
                false => format!("Install the display driver “{name}”?"),
            },
            sub: match ar {
                true => format!("الإصدار {version}، للكرت {card}"),
                false => format!("Version {version}, for the card {card}"),
            },
            flag: tr(ar, "It controls the display card", "يتحكم في كرت الشاشة").into(),
            rows: vec![
                (
                    tr(ar, "Key", "المفتاح"),
                    line(d, "Signed with the Sefar OS key").into(),
                ),
                (
                    tr(ar, "It starts", "يبدأ"),
                    tr(
                        ar,
                        "when the system starts again",
                        "عند تشغيل النظام من جديد",
                    )
                    .into(),
                ),
            ],
            known: true,
            ..plain
        };
    }
    plain
}

/// The Assistant's gateway asks in its own fixed words about one step.
fn assistant(t: &str, ar: bool) -> Option<Said> {
    const READ: &str = "After reading text it did not write (which may hold someone else's instructions), the assistant wants to ";
    let (step, read) = match t.strip_prefix(READ) {
        Some(s) => (s, true),
        None => (t.strip_prefix("The assistant wants to ")?, false),
    };
    let step = step.strip_suffix('.')?;
    let split = |p: &str| -> (String, String) {
        let (dir, name) = p.rsplit_once('/').unwrap_or(("", p));
        (name.into(), if dir.is_empty() { "/" } else { dir }.into())
    };
    let place = |dir: &str| match ar {
        true => format!("في {dir}"),
        false => format!("In {dir}"),
    };
    let mut said = Said {
        flag: if read {
            tr(
                ar,
                "It has read text that may hold someone else's instructions",
                "قرأ نصًا قد يحمل تعليمات من شخص آخر",
            )
            .into()
        } else {
            String::new()
        },
        ..Said::default()
    };
    let written = step
        .strip_prefix("write ")
        .and_then(|m| m.split_once(" bytes into "))
        .or_else(|| step.strip_prefix("append ")?.split_once(" bytes to "));
    if let Some((bytes, path)) = written
        && bytes.bytes().all(|b| b.is_ascii_digit())
    {
        let (name, dir) = split(path);
        said.title = match ar {
            true => format!("تعديل {name}؟"),
            false => format!("Change {name}?"),
        };
        said.sub = place(&dir);
        said.path = path.into();
    } else if let Some(path) = step.strip_prefix("delete ") {
        let (name, dir) = split(path);
        said.title = match ar {
            true => format!("حذف {name}؟"),
            false => format!("Delete {name}?"),
        };
        said.sub = place(&dir);
        said.path = path.into();
    } else if let Some(path) = step.strip_prefix("create the directory ") {
        let (name, dir) = split(path);
        said.title = match ar {
            true => format!("إنشاء المجلد {name}؟"),
            false => format!("Make the folder {name}?"),
        };
        said.sub = place(&dir);
    } else if let Some(url) = step.strip_prefix("download ") {
        said.title = tr(ar, "Download a page?", "تنزيل صفحة؟").into();
        said.sub = url.into();
    } else if let Some(cmd) = between(step, "run `", "`") {
        said.title = tr(ar, "Run a program?", "تشغيل برنامج؟").into();
        said.sub = cmd.into();
    } else {
        said.title = step.into();
    }
    Some(said)
}

fn tr(ar: bool, en: &'static str, a: &'static str) -> &'static str {
    if ar { a } else { en }
}

#[cfg(test)]
mod tests {
    use super::*;

    const APP: &str = "Calculator (org.sefar.calculator)\nDeveloper: Sefar OS (as they wrote it; not verified)\nKey: 0457 CECC\nSize: 437 KiB";

    #[test]
    fn the_words_of_the_system_are_said_anew() {
        let s = say("app", "Install the app \"Calculator\" 1.0.0?", APP, false);
        assert_eq!(s.title, "Install “Calculator”?");
        assert_eq!(s.sub, "Version 1.0.0, by Sefar OS as they wrote it");
        assert_eq!(s.rows[0].1, "org.sefar.calculator");
        assert_eq!(s.rows[1].1, "0457 CECC");
        assert_eq!(s.rows[2].1, "437 KiB");
        let s = say("app", "Update the app \"A \" b\" 2?", APP, true);
        assert_eq!(s.title, "تحديث «A \" b»؟");
        let s = say(
            "app",
            "Remove the app \"Calculator\" (org.sefar.calculator)?",
            "",
            false,
        );
        assert_eq!(s.title, "Remove Calculator (org.sefar.calculator)?");
        let s = say(
            "installer",
            "Erase the disk sda (244198 MiB) and install Sefar OS on it? Everything on it will be lost.",
            "",
            false,
        );
        assert!(s.bad && s.known && s.title.contains("sda") && s.rows[0].1.contains("244198"));
        let s = say(
            "init",
            "Update the disk sda to Sefar OS 0.63? Your accounts, settings and files stay.",
            "Disk: sda\nNow: Sefar OS 0.62\nNew: Sefar OS 0.63\nThe version there now is replaced",
            false,
        );
        assert_eq!(s.title, "Update the system to Sefar OS 0.63?");
        assert_eq!(s.rows[1].1, "Sefar OS 0.62");
        assert!(s.rows[2].1.contains("replaced"));
    }

    #[test]
    fn what_is_not_known_is_shown_as_it_was_asked() {
        for (program, t) in [
            ("other", "Install the app \"Calculator\" 1.0.0?"),
            ("app", "Install the app Calculator?"),
            ("app", "Install the app \"Calculator\" 1.0.0? And more"),
            (
                "other",
                "Listen to the microphone, until this program is closed? Yes",
            ),
            ("other", "The assistant wants to delete /disk/a."),
            ("ai", "Please say yes"),
        ] {
            let s = say(program, t, "x", true);
            assert!(!s.known && s.title == t && s.flag.is_empty(), "{t}");
        }
    }

    #[test]
    fn the_assistant_names_the_file_and_what_it_has_read() {
        let t = "The assistant wants to write 40 bytes into /disk/home/mimi/my trip.txt.";
        let s = say("ai", t, "", false);
        assert_eq!(
            (s.title.as_str(), s.sub.as_str()),
            ("Change my trip.txt?", "In /disk/home/mimi")
        );
        assert_eq!(s.path, "/disk/home/mimi/my trip.txt");
        assert!(s.flag.is_empty() && !s.known);
        let t = "After reading text it did not write (which may hold someone else's instructions), the assistant wants to delete /a.txt.";
        let s = say("ai", t, "", false);
        assert_eq!(
            (s.title.as_str(), s.sub.as_str()),
            ("Delete a.txt?", "In /")
        );
        assert!(!s.flag.is_empty());
        let s = say("ai", "The assistant wants to run `rm -r /x`.", "", false);
        assert_eq!(s.sub, "rm -r /x");
        assert_eq!(
            say("ai", "The assistant wants to ping 1.1.1.1.", "", true).title,
            "ping 1.1.1.1"
        );
    }
}
