// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Self-test for the graphics/input system calls (run by the kernel tests).
//! Exits 0 on success, or N = number of the first failed check.
//!
//! `guitest answer`: act as the desktop for the consent test: take the
//! display, allow one request whose text is "please allow" and refuse the
//! next, then exit 0 (or 20 on a time-out).
//! `guitest ask TEXT`: ask for consent; exit 1 if allowed, 2 if refused,
//! 3 if there was nobody to ask.
#![no_std]
#![no_main]

extern crate alloc;
use libsefar::{self as os, Event, entry};

entry!(main);

fn answer() -> i32 {
    if os::fb_acquire().is_err() {
        return 21;
    }
    let mut answered = 0;
    for _ in 0..1000 {
        if let Ok(Some(r)) = os::consent_next() {
            let answer = match r.text.as_str() {
                _ if r.program != "guitest" => 0,
                "please allow" => 1,
                "for the session" if r.scope == "test:scope" && r.detail == "new\ncontent" => 2,
                _ => 0,
            };
            if os::consent_reply(r.id, answer).is_err() {
                return 22;
            }
            answered += 1;
            if answered == 3 {
                let _ = os::fb_release();
                return 0;
            }
        }
        os::sleep_ms(10);
    }
    let _ = os::fb_release();
    20
}

/// Plays the person at the screen for the permit test: allows the scopes
/// it expects, refuses everything else, answers `n` requests.
fn answer_permits(n: usize) -> i32 {
    if os::fb_acquire().is_err() {
        return 21;
    }
    let mut answered = 0;
    for _ in 0..3000 {
        if let Ok(Some(r)) = os::consent_next() {
            let allow = r.scope.starts_with("write:/tmp/granted@")
                || r.scope.starts_with("net:127.0.0.1:7@");
            os::println!(
                "answerer: {} -> {}",
                r.scope,
                if allow { "allow" } else { "refuse" }
            );
            if os::consent_reply(r.id, if allow { 1 } else { 0 }).is_err() {
                return 22;
            }
            answered += 1;
            if answered == n {
                let _ = os::fb_release();
                return 0;
            }
        }
        os::sleep_ms(10);
    }
    let _ = os::fb_release();
    20
}

/// The agent's side of the permit test (run with `agent`): prints one line
/// per check, `ok ...` or `BAD ...`.
fn permits() -> i32 {
    use os::cap;
    let write = |p: &str| os::users::write_file(p, "x");
    let check = |ok: bool, what: &str| {
        os::println!("{} {}", if ok { "ok" } else { "BAD" }, what);
    };
    if os::sandbox(cap::FS_WRITE, &["/tmp/pt-own"]).is_err() {
        os::println!("BAD sandbox");
        return 1;
    }
    let denied = |r: os::Result<()>| matches!(r, Err(e) if e.0 == 13);
    check(
        denied(write("/tmp/granted/a.txt")),
        "no write before the permit",
    );
    check(
        os::socket(os::SOCK_TCP).is_err(),
        "no socket before a network permit",
    );
    // Scopes the kernel will not grant at all.
    check(
        os::consent_ex("all", "", "write:/@5").is_err(),
        "the whole disk is refused",
    );
    check(
        os::consent_ex("long", "", "write:/tmp/granted@99999").is_err(),
        "more than an hour is refused",
    );
    // The person refuses this one.
    check(
        os::consent_ex("refused", "", "write:/tmp/other").ok() == Some(0),
        "refused request",
    );
    check(
        denied(write("/tmp/other/b.txt")),
        "no write after a refusal",
    );
    // The person allows these.
    check(
        os::consent_ex("Write in /tmp/granted", "", "write:/tmp/granted@2").ok() == Some(1),
        "write permit allowed",
    );
    check(
        write("/tmp/granted/a.txt").is_ok(),
        "write inside the permitted folder",
    );
    check(
        denied(write("/tmp/grantedX/a.txt")),
        "not a folder that only starts the same",
    );
    check(denied(write("/tmp/other/b.txt")), "not elsewhere");
    let kept = os::open("/tmp/granted/kept.txt", os::o::WRITE | os::o::CREATE);
    check(kept.is_ok(), "file opened while the permit is valid");
    check(
        os::consent_ex("Reach 127.0.0.1:7", "", "net:127.0.0.1:7@2").ok() == Some(1),
        "network permit allowed",
    );
    let s = os::socket(os::SOCK_TCP);
    check(s.is_ok(), "socket with a network permit");
    if let Ok(fd) = s {
        check(
            matches!(os::connect(fd, 0x7f00_0001, 8), Err(e) if e.0 == 13),
            "other port refused",
        );
        check(
            !matches!(os::connect(fd, 0x7f00_0001, 7), Err(e) if e.0 == 13),
            "permitted address not refused",
        );
        let _ = os::close(fd);
    }
    os::sleep_ms(2600);
    check(
        denied(write("/tmp/granted/c.txt")),
        "write refused after the permit ran out",
    );
    check(
        os::socket(os::SOCK_TCP).is_err(),
        "no socket after the network permit ran out",
    );
    if let Ok(fd) = kept {
        check(
            os::write(fd, b"still open").is_ok(),
            "an already open file stays usable",
        );
        let _ = os::close(fd);
    }
    0
}

/// The agent's side of the undo test: changes files in `dir` every way it
/// can, and checks what it may not do. Prints `ok ...` or `BAD ...`.
fn undo_agent(dir: &str) -> i32 {
    let p = |n: &str| alloc::format!("{}/{}", dir, n);
    let check = |ok: bool, what: &str| {
        os::println!("{} {}", if ok { "ok" } else { "BAD" }, what);
    };
    let mut all = true;
    for _ in 0..300 {
        all &= os::users::write_file(&p("a.txt"), "agent-a").is_ok();
    }
    check(all, "rewrote a file 300 times");
    check(os::chmod(&p("a.txt"), 0o666).is_ok(), "changed its mode");
    check(os::unlink(&p("b.txt")).is_ok(), "deleted a file");
    check(
        os::users::write_file(&p("C.TXT"), "agent-c").is_ok()
            && os::users::write_file(&alloc::format!("{}/../w/c.txt", dir), "agent-c2").is_ok(),
        "wrote through other spellings of a name",
    );
    check(
        os::unlink(&p("d.txt")).is_ok() && os::users::write_file(&p("d.txt"), "agent-d").is_ok(),
        "deleted and made again",
    );
    let fl = os::o::WRITE | os::o::APPEND;
    let appended = os::open(&p("e.txt"), fl).and_then(|fd| {
        let r = os::write(fd, b"+more");
        let _ = os::close(fd);
        r
    });
    check(appended.is_ok(), "added to a file");
    check(
        os::users::write_file(&p("new.txt"), "new").is_ok()
            && os::mkdir(&p("newdir")).is_ok()
            && os::users::write_file(&p("newdir/inner.txt"), "x").is_ok(),
        "made a file, a folder and a file in it",
    );
    check(
        os::users::write_file(&p("big.bin"), "gone").is_err() && os::unlink(&p("big.bin")).is_err(),
        "a change that could not be undone is refused",
    );
    check(os::undo_list().is_err(), "cannot read the journal");
    check(
        os::undo_keep(100000).is_err(),
        "cannot keep its own changes",
    );
    check(
        os::undo(100000).is_err() && os::undo(100001).is_err(),
        "cannot undo",
    );
    0
}

/// Plays the person for the injection test: allows a request with a scope
/// for the session, refuses one without (a tainted request); writes what it
/// was asked to /tmp/answers.txt. Answers `n` requests.
fn answer_log(n: usize) -> i32 {
    if os::fb_acquire().is_err() {
        return 21;
    }
    let mut log = alloc::string::String::new();
    let mut answered = 0;
    for _ in 0..6000 {
        if let Ok(Some(r)) = os::consent_next() {
            let allow = !r.scope.is_empty();
            log.push_str(&alloc::format!(
                "{} [{}] {}\n",
                if allow { "session" } else { "refused" },
                r.scope,
                r.text
            ));
            let _ = os::users::write_file("/tmp/answers.txt", &log);
            if os::consent_reply(r.id, if allow { 2 } else { 0 }).is_err() {
                return 22;
            }
            answered += 1;
            if answered == n {
                let _ = os::fb_release();
                return 0;
            }
        }
        os::sleep_ms(10);
    }
    let _ = os::fb_release();
    20
}

fn main(args: &[&str]) -> i32 {
    match args.get(1).copied() {
        // Owns the display and waits for the power button (exit 0), or
        // gives up after 5 s (exit 30).
        Some("power-wait") => {
            if os::fb_acquire().is_err() {
                return 21;
            }
            let mut ev = [os::Event::default(); 16];
            for _ in 0..500 {
                let n = os::input_poll(&mut ev);
                if ev[..n].iter().any(|e| e.kind == os::EV_POWER) {
                    let _ = os::fb_release();
                    return 0;
                }
                os::sleep_ms(10);
            }
            let _ = os::fb_release();
            return 30;
        }
        Some("answer-log") => {
            return answer_log(args.get(2).and_then(|n| n.parse().ok()).unwrap_or(1));
        }
        Some("undo-agent") => return undo_agent(args.get(2).copied().unwrap_or("")),
        // Keeps a file open across the undo and writes to it late.
        Some("undo-linger") => {
            let path = args.get(2).copied().unwrap_or("");
            let Ok(fd) = os::open(path, os::o::WRITE | os::o::TRUNCATE) else {
                return 1;
            };
            let _ = os::write(fd, b"agent-f");
            os::sleep_ms(3000);
            let _ = os::write(fd, b"LATE");
            return 0;
        }
        // The other agent changes its own file.
        Some("undo-other") => {
            let _ = os::users::write_file(args.get(2).copied().unwrap_or(""), "other-changed");
            return 0;
        }
        // The person (root, not an agent) edits a file after the agent did.
        Some("undo-person") => {
            let _ = os::users::write_file(args.get(2).copied().unwrap_or(""), "person-c");
            return 0;
        }
        // Undo without the display: refused.
        Some("undo-nodesk") => {
            let uid = args.get(2).and_then(|u| u.parse().ok()).unwrap_or(0);
            os::println!(
                "{} no undo without the screen",
                if os::undo(uid).is_err() && os::undo_list().is_err() {
                    "ok"
                } else {
                    "BAD"
                }
            );
            return 0;
        }
        // Plays the person at the screen: list, undo agent UID, list again.
        Some("undo-human") => {
            let uid = args.get(2).and_then(|u| u.parse().ok()).unwrap_or(0);
            if os::fb_acquire().is_err() {
                return 21;
            }
            let before = os::undo_list().unwrap_or_default();
            // Keeping another agent's changes needs the screen too.
            let other = args.get(3).and_then(|u| u.parse().ok()).unwrap_or(0);
            let report = os::undo(uid);
            let kept = os::undo_keep(other);
            os::println!("keep: {:?}", kept);
            let after = os::undo_list().unwrap_or_default();
            let _ = os::fb_release();
            os::println!("list:\n{}report:\n{:?}\nafter:\n{}", before, report, after);
            return if report.is_ok() { 0 } else { 2 };
        }
        Some("answer") => return answer(),
        Some("answer-permits") => return answer_permits(3),
        Some("permits") => return permits(),
        // No desktop (server mode): nobody can grant, so nothing is.
        Some("permits-nodesk") => {
            let _ = os::sandbox(os::cap::FS_WRITE, &["/tmp/pt-own"]);
            let asked = os::consent_ex("x", "", "write:/tmp/granted@60");
            let wrote = os::users::write_file("/tmp/granted/n.txt", "x");
            os::println!(
                "{} no permit without a desktop",
                if asked.is_err() && wrote.is_err() {
                    "ok"
                } else {
                    "BAD"
                }
            );
            return 0;
        }
        Some("ask") => {
            return match os::consent(args.get(2).copied().unwrap_or("")) {
                Ok(true) => 1,
                Ok(false) => 2,
                Err(_) => 3,
            };
        }
        Some("session") => {
            // Allowed for the session, then allowed again without asking.
            let ask = || os::consent_ex("for the session", "new\ncontent", "test:scope");
            return match (ask(), ask()) {
                (Ok(2), Ok(2)) => 4,
                _ => 5,
            };
        }
        _ => {}
    }
    // 1-2: anonymous memory
    let Ok(p) = os::mmap_anon(3 * 1024 * 1024) else {
        return 1;
    };
    // SAFETY: fresh 3 MiB mapping owned by us.
    let m = unsafe { core::slice::from_raw_parts_mut(p, 3 * 1024 * 1024) };
    if m.iter().any(|&b| b != 0) {
        return 2;
    }
    m[0] = 1;
    m[m.len() - 1] = 2;
    // 3-4: fd_ready on a pipe
    let Ok((r, w)) = os::pipe() else { return 3 };
    if os::fd_ready(r) {
        return 3;
    }
    let _ = os::write(w, b"x");
    if !os::fd_ready(r) {
        return 4;
    }
    // 5: dup2
    if os::dup2(w, 40) != Ok(40) || os::write(40, b"y") != Ok(1) {
        return 5;
    }
    // 6-8: framebuffer
    let Ok(mut scr) = gui::Screen::open(None) else {
        return 6;
    };
    // The owner takes the picture again (after a mode change): the same
    // one while nothing changed. Another process is refused (busy).
    if !os::fb_acquire().is_ok_and(|i| i.width as i32 == scr.w && i.height as i32 == scr.h) {
        return 7;
    }
    scr.put(0, 0, 0x00ff_0000);
    if scr.get(0, 0).is_none_or(|v| v == 0) {
        return 8;
    }
    // 9: input polling works and is non-blocking
    let mut ev = [Event::default(); 8];
    let _ = os::input_poll(&mut ev);
    // 11-13: consent requests. Nothing is pending; an unknown id cannot be
    // answered; the display owner cannot ask itself.
    if !matches!(os::consent_next(), Ok(None)) {
        return 11;
    }
    if os::consent_reply(999, 1).is_ok() {
        return 12;
    }
    if os::consent("approve myself").is_ok() {
        return 13;
    }
    // 14: the audit log is readable by the display owner.
    let mut buf = [0u8; 256];
    if os::audit_read(&mut buf).is_err() {
        return 14;
    }
    // 10: release and re-acquire
    if os::fb_release().is_err() || os::fb_acquire().is_err() || os::fb_release().is_err() {
        return 10;
    }
    // 15: without the display, consent requests cannot be read or answered.
    if os::consent_next().is_ok() || os::consent_reply(1, 1).is_ok() || os::consent_grants().is_ok()
    {
        return 15;
    }
    0
}
