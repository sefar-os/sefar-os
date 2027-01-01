// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Consent requests: a trusted path from a process to the person at the
//! screen.
//!
//! A process (for example the AI assistant) asks with `consent_ask`. The
//! kernel attaches the facts the process cannot forge (pid, program name,
//! user id, sandbox capabilities) and blocks it. Only the process that owns
//! the display (the desktop) can read pending requests and answer them, and
//! sandboxed processes cannot own the display. So a program can never draw
//! its own "Allow" button or approve its own request.
//!
//! A request is refused when the display owner goes away, when nobody
//! answers within two minutes, or when the asking process is killed. Every
//! question and answer goes to the audit log.
//!
//! A request may name a *scope* (for example `write_file:/disk/agents/assistant`). The
//! person can then allow it "for this session": for ten minutes, further
//! requests of the same process with the same scope are allowed without
//! asking (and audited). The desktop lists these grants and can revoke them.
//! A request may also carry *details* (for example the new content of a
//! file), shown as the program's own words.
//!
//! **Permits** (roadmap step 10): when an agent asks with a scope of the
//! form `write:/some/folder` or `net:IP:PORT`, optionally `@SECONDS` (10
//! minutes when absent, an hour at most), and the person allows it, the
//! kernel itself lets that agent write inside that folder, or reach that
//! address, past its sandbox, until the time runs out. The scope is
//! normalised by the kernel before it is shown, so what the person reads is
//! exactly what is granted. Permits belong to the agent's identity (its
//! uid), not to a process, are checked against the monotonic clock at each
//! use, and can be withdrawn from the desktop. Only the person can create
//! one: requests are answered only by the display owner, which no
//! sandboxed program can be. Without a desktop (server mode) there is
//! nobody to ask, so no permit is ever made. A file or socket opened while
//! a permit was valid stays usable after it expires (as on Unix, rights
//! are checked when opening); new opens and connections are refused.

use crate::errno::{Errno, KResult};
use crate::process::Process;
use crate::sched::WaitQueue;
use crate::sync::SpinLock;
use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};

struct Req {
    id: u64,
    pid: u64,
    uid: u32,
    caps: u64,
    name: String,
    text: String,
    detail: String,
    scope: String,
    /// The display owner the question was put to.
    owner: u64,
    answer: Option<u64>,
}

static REQS: SpinLock<Vec<Req>> = SpinLock::new(Vec::new());
static NEXT_ID: AtomicU64 = AtomicU64::new(1);
static ANSWERED: WaitQueue = WaitQueue::new();

struct Grant {
    pid: u64,
    scope: String,
    until: u64,
}

static GRANTS: SpinLock<Vec<Grant>> = SpinLock::new(Vec::new());

#[derive(Clone, PartialEq)]
enum PermitKind {
    /// Writes under this directory (path components).
    Write(Vec<String>),
    /// Connections and datagrams to this address and port.
    Net(u32, u16),
}

struct Permit {
    uid: u32,
    kind: PermitKind,
    until: u64,
    scope: String,
}

static PERMITS: SpinLock<Vec<Permit>> = SpinLock::new(Vec::new());

/// Default and longest permit, in seconds.
const PERMIT_DEFAULT_SECS: u64 = 600;
const PERMIT_MAX_SECS: u64 = 3600;

/// A permit scope (`write:PATH[@SECS]`, `net:A.B.C.D:PORT[@SECS]`) parsed
/// and written back in one canonical form. `None` for other scopes;
/// `Some(Err)` for a permit scope that does not parse.
fn parse_permit(scope: &str) -> Option<KResult<(PermitKind, u64, String)>> {
    let (kind, rest) = scope.split_once(':')?;
    if kind != "write" && kind != "net" {
        return None;
    }
    Some((|| {
        let (what, secs) = match rest.rsplit_once('@') {
            Some((w, s)) => (w, s.parse::<u64>().map_err(|_| Errno::Inval)?),
            None => (rest, PERMIT_DEFAULT_SECS),
        };
        if secs == 0 || secs > PERMIT_MAX_SECS {
            return Err(Errno::Inval);
        }
        if kind == "write" {
            let comps: Vec<String> = crate::fs::components(what)?
                .into_iter()
                .map(String::from)
                .collect();
            if comps.is_empty() {
                return Err(Errno::Inval); // never the whole file system
            }
            let canon = alloc::format!("write:/{}@{}", comps.join("/"), secs);
            Ok((PermitKind::Write(comps), secs, canon))
        } else {
            let (ip, port) = what.rsplit_once(':').ok_or(Errno::Inval)?;
            let mut b = [0u8; 4];
            let mut parts = ip.split('.');
            for x in b.iter_mut() {
                *x = parts
                    .next()
                    .and_then(|v| v.parse().ok())
                    .ok_or(Errno::Inval)?;
            }
            if parts.next().is_some() {
                return Err(Errno::Inval);
            }
            let port: u16 = port.parse().map_err(|_| Errno::Inval)?;
            if port == 0 {
                return Err(Errno::Inval);
            }
            let ip = u32::from_be_bytes(b);
            let canon = alloc::format!("net:{}.{}.{}.{}:{}@{}", b[0], b[1], b[2], b[3], port, secs);
            Ok((PermitKind::Net(ip, port), secs, canon))
        }
    })())
}

fn permitted(uid: u32, f: impl Fn(&PermitKind) -> bool) -> bool {
    if !crate::agents::is_agent(uid) {
        return false;
    }
    let now = crate::time::ticks();
    let mut ps = PERMITS.lock();
    ps.retain(|x| x.until > now);
    ps.iter().any(|x| x.uid == uid && f(&x.kind))
}

/// Does agent `uid` hold a permit to write `comps` (inside the folder)?
pub fn write_permitted(uid: u32, comps: &[&str]) -> bool {
    permitted(uid, |k| match k {
        PermitKind::Write(root) => {
            comps.len() > root.len() && root.iter().zip(comps).all(|(a, b)| a == b)
        }
        PermitKind::Net(..) => false,
    })
}

/// Does agent `uid` hold any network permit (to make a socket at all)?
pub fn any_net_permit(uid: u32) -> bool {
    permitted(uid, |k| matches!(k, PermitKind::Net(..)))
}

/// May `p` send to or connect to `ip:port`? With the network capability,
/// anywhere; otherwise only to an address an unexpired permit names.
pub fn check_dest(p: &Process, ip: u32, port: u16) -> KResult<()> {
    let (caps, uid, agent_permits) = {
        let s = p.sandbox.lock();
        (s.caps, s.uid, s.read_roots.is_none())
    };
    if caps & crate::process::cap::NET != 0
        || (agent_permits && permitted(uid, |k| *k == PermitKind::Net(ip, port)))
    {
        Ok(())
    } else {
        Err(Errno::Acces)
    }
}

/// How long "allow for this session" lasts (100 Hz timer: ten minutes).
const SESSION_TICKS: u64 = 10 * 60 * 100;
pub const MAX_DETAIL: usize = 2048;
pub const MAX_SCOPE: usize = 200;

/// Answers to `consent_ask`.
pub const REFUSED: u64 = 0;
pub const ONCE: u64 = 1;
pub const SESSION: u64 = 2;

/// Ticks a request may wait (100 Hz timer: two minutes).
const TIMEOUT_TICKS: u64 = 120 * 100;
pub const MAX_TEXT: usize = 300;

/// Characters nobody sees that change how the text round them looks: the
/// direction marks and overrides, and those without width. The joiners of
/// Arabic and Persian words (U+200C, U+200D) are only refused in a scope.
fn unseen(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}' | '\u{200e}' | '\u{200f}'
        | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'
        | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}')
}

/// A scope must read as exactly what it grants.
fn plain_scope(s: &str) -> bool {
    !s.chars()
        .any(|c| c.is_control() || unseen(c) || matches!(c, '\u{200c}' | '\u{200d}'))
}

fn clean(s: &str, max: usize, keep_newlines: bool) -> String {
    s.chars()
        .map(|c| {
            if unseen(c) || c.is_control() && !(keep_newlines && c == '\n') {
                ' '
            } else {
                c
            }
        })
        .take(max)
        .collect()
}

/// Ask the person at the screen. Blocks until answered and returns
/// `REFUSED`, `ONCE` or `SESSION`. `Err(NoEnt)` when no desktop is running
/// (the caller may then ask on its terminal).
pub fn ask(p: &Process, text: &str, detail: &str, scope: &str) -> KResult<u64> {
    // A scope that cannot be shown as it is grants nothing: a permit is
    // refused, and any other question is asked each time.
    let shown = plain_scope(scope) && scope.chars().count() <= MAX_SCOPE;
    if !shown && (scope.starts_with("write:") || scope.starts_with("net:")) {
        return Err(Errno::Inval);
    }
    let mut scope = String::from(if shown { scope } else { "" });
    let uid_now = p.sandbox.lock().uid;
    let permit = match parse_permit(&scope) {
        Some(Ok((kind, secs, canon))) => {
            scope = canon;
            Some((kind, secs))
        }
        Some(Err(e)) => return Err(e),
        None => None,
    };
    if let Some((kind, _)) = &permit
        && permitted(uid_now, |k| k == kind)
    {
        crate::audit::record(p, &alloc::format!("consent: permit {} still valid", scope));
        return Ok(SESSION);
    }
    if !scope.is_empty() && permit.is_none() {
        let now = crate::time::ticks();
        let mut g = GRANTS.lock();
        g.retain(|x| x.until > now);
        if g.iter().any(|x| x.pid == p.pid && x.scope == scope) {
            drop(g);
            crate::audit::record(
                p,
                &alloc::format!(
                    "consent allowed by session grant {}: {}",
                    scope,
                    clean(text, MAX_TEXT, false)
                ),
            );
            return Ok(SESSION);
        }
    }
    let owner = crate::input::owner();
    if owner == 0 || owner == p.pid {
        return Err(Errno::NoEnt);
    }
    let (uid, caps) = {
        let s = p.sandbox.lock();
        (s.uid, s.caps)
    };
    let clean_text = clean(text, MAX_TEXT, false);
    let id = NEXT_ID.fetch_add(1, Ordering::SeqCst);
    crate::audit::record(p, &alloc::format!("consent #{} asked: {}", id, clean_text));
    REQS.lock().push(Req {
        id,
        pid: p.pid,
        uid,
        caps,
        name: p.name(),
        text: clean_text,
        detail: clean(detail, MAX_DETAIL, true),
        scope: scope.clone(),
        owner,
        answer: None,
    });
    let deadline = crate::time::ticks() + TIMEOUT_TICKS;
    let answer = loop {
        {
            let mut r = REQS.lock();
            let i = r.iter().position(|q| q.id == id).expect("own request");
            let gone = crate::input::owner() != r[i].owner;
            let late = crate::time::ticks() >= deadline;
            let killed = p.killed.load(Ordering::SeqCst);
            if let Some(a) = r[i].answer {
                r.remove(i);
                break a;
            }
            if gone || late || killed {
                r.remove(i);
                drop(r);
                let why = if killed {
                    "process killed"
                } else if late {
                    "no answer in time"
                } else {
                    "the desktop closed"
                };
                crate::audit::record(p, &alloc::format!("consent #{} refused: {}", id, why));
                break REFUSED;
            }
        }
        ANSWERED.wait(10);
    };
    if let Some((kind, secs)) = permit {
        if answer != REFUSED && crate::agents::is_agent(uid) {
            PERMITS.lock().push(Permit {
                uid,
                kind,
                until: crate::time::ticks() + secs * 100,
                scope: scope.clone(),
            });
            crate::audit::record(p, &alloc::format!("permit granted: {}", scope));
        }
        return Ok(answer);
    }
    if answer == SESSION {
        GRANTS.lock().push(Grant {
            pid: p.pid,
            scope,
            until: crate::time::ticks() + SESSION_TICKS,
        });
    }
    Ok(answer)
}

/// The oldest unanswered request, for the display owner only. Writes
/// `id, pid, uid, caps` and the lengths of name, text, detail and scope
/// (8 x u64), then those four strings, into `out`. Returns 0 when nothing
/// is pending.
pub fn next(p: &Process, out: &mut [u8]) -> KResult<usize> {
    if crate::input::owner() != p.pid {
        return Err(Errno::Acces);
    }
    let r = REQS.lock();
    let Some(q) = r.iter().find(|q| q.answer.is_none() && q.owner == p.pid) else {
        return Ok(0);
    };
    let parts = [
        q.name.as_bytes(),
        q.text.as_bytes(),
        q.detail.as_bytes(),
        q.scope.as_bytes(),
    ];
    let head = [
        q.id,
        q.pid,
        q.uid as u64,
        q.caps,
        parts[0].len() as u64,
        parts[1].len() as u64,
        parts[2].len() as u64,
        parts[3].len() as u64,
    ];
    let need = 64 + parts.iter().map(|x| x.len()).sum::<usize>();
    if out.len() < need {
        return Err(Errno::Range);
    }
    for (i, v) in head.iter().enumerate() {
        out[i * 8..i * 8 + 8].copy_from_slice(&v.to_le_bytes());
    }
    let mut at = 64;
    for x in parts {
        out[at..at + x.len()].copy_from_slice(x);
        at += x.len();
    }
    Ok(need)
}

/// Answer request `id` (display owner only) with `REFUSED`, `ONCE` or
/// `SESSION` (only for a request that names a scope).
pub fn reply(p: &Process, id: u64, answer: u64) -> KResult<()> {
    if crate::input::owner() != p.pid {
        return Err(Errno::Acces);
    }
    let mut r = REQS.lock();
    let q = r
        .iter_mut()
        .find(|q| q.id == id && q.answer.is_none() && q.owner == p.pid)
        .ok_or(Errno::Srch)?;
    if answer > SESSION || (answer == SESSION && q.scope.is_empty()) {
        return Err(Errno::Inval);
    }
    q.answer = Some(answer);
    let (asker, name, scope) = (q.pid, q.name.clone(), q.scope.clone());
    drop(r);
    let how = match answer {
        REFUSED => String::from("refused by the user"),
        ONCE => String::from("allowed by the user"),
        _ => alloc::format!("allowed by the user for this session ({})", scope),
    };
    crate::audit::record(
        p,
        &alloc::format!("consent #{} for pid {} {}: {}", id, asker, name, how),
    );
    ANSWERED.wake_all();
    Ok(())
}

/// Session grants still in force, as text lines `pid seconds-left scope`
/// (display owner only).
pub fn grants(p: &Process) -> KResult<String> {
    if crate::input::owner() != p.pid {
        return Err(Errno::Acces);
    }
    let now = crate::time::ticks();
    let mut g = GRANTS.lock();
    g.retain(|x| x.until > now && crate::process::get(x.pid).is_some());
    let mut out = String::new();
    for x in g.iter() {
        out.push_str(&alloc::format!(
            "{} {} {}\n",
            x.pid,
            (x.until - now) / 100,
            x.scope
        ));
    }
    drop(g);
    let mut ps = PERMITS.lock();
    ps.retain(|x| x.until > now);
    let procs = crate::process::all();
    // An agent's permits are shown on each of its running programs (the
    // desktop's cards are per program); revoking one withdraws them all.
    for x in ps.iter() {
        for q in procs.iter().filter(|q| q.sandbox.lock().uid == x.uid) {
            out.push_str(&alloc::format!(
                "{} {} {}\n",
                q.pid,
                (x.until - now) / 100,
                x.scope
            ));
        }
    }
    Ok(out)
}

/// Withdraw every permit of agent `uid` (display owner only).
pub fn revoke_agent(p: &Process, uid: u32) -> KResult<()> {
    if crate::input::owner() != p.pid {
        return Err(Errno::Acces);
    }
    PERMITS.lock().retain(|x| x.uid != uid);
    crate::audit::record(
        p,
        &alloc::format!("permits of agent uid {} revoked by the user", uid),
    );
    Ok(())
}

/// Withdraw every session grant of `pid` (display owner only).
pub fn revoke(p: &Process, pid: u64) -> KResult<()> {
    if crate::input::owner() != p.pid {
        return Err(Errno::Acces);
    }
    GRANTS.lock().retain(|x| x.pid != pid);
    let uid = crate::process::get(pid).map(|q| q.sandbox.lock().uid);
    if let Some(uid) = uid.filter(|u| crate::agents::is_agent(*u)) {
        PERMITS.lock().retain(|x| x.uid != uid);
    }
    crate::audit::record(
        p,
        &alloc::format!("session grants of pid {} revoked by the user", pid),
    );
    Ok(())
}

/// Wake waiters so they notice that the display owner changed.
pub fn display_released() {
    ANSWERED.wake_all();
}

/// For ktest: what the person reads is what was asked.
#[cfg(feature = "ktest")]
pub fn self_test() {
    assert!(plain_scope("write:/data/users/sara/\u{645}\u{644}\u{641}"));
    for bad in [
        '\u{202e}', '\u{2066}', '\u{200b}', '\u{200d}', '\u{feff}', '\n',
    ] {
        assert!(
            !plain_scope(&alloc::format!("write:/tmp/a{bad}b")),
            "{bad:?}"
        );
    }
    assert_eq!(clean("a\u{202e}b\nc", 9, true), "a b\nc");
    // Persian words keep their joiner.
    assert_eq!(
        clean("\u{645}\u{6cc}\u{200c}\u{62e}", 9, false),
        "\u{645}\u{6cc}\u{200c}\u{62e}"
    );
}
