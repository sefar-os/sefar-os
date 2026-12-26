// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! app: Sefar OS app files (`.sr`, made by `ssdk package`; the older
//! `.sefar` ones too: the same format).
//!
//!   app check FILE    open FILE, check its signature and its sefar.toml,
//!                     and show what it is and who signed it
//!   app install FILE  the same checks, then ask the person (the kernel's
//!                     consent sheet on the desktop; the terminal without
//!                     one) and install into /disk/apps/ID/
//!   app remove ID     ask, then remove the app (not the user's data)
//!   app list          the installed apps
//!
//! An installed app keeps the key that signed it (`key`): an update must
//! be signed by the same key, or it is refused, so nobody can replace an
//! app with a "newer" one of their own (docs/sdk-plan.md steps 3-4).
#![no_std]
#![no_main]
extern crate alloc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use libsefar::{self as os, entry};
use sefar_package::Error;

entry!(main);

fn read_bytes(path: &str) -> Option<Vec<u8>> {
    let fd = os::open(path, os::o::READ).ok()?;
    let mut out = Vec::new();
    let mut buf = [0u8; 16384];
    while let Ok(n) = os::read(fd, &mut buf) {
        if n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n]);
    }
    let _ = os::close(fd);
    Some(out)
}

const APPS: &str = "/disk/apps";

fn main(args: &[&str]) -> i32 {
    match args {
        [_, "check", file] => check(file),
        [_, "install", file] => install(file),
        [_, "install", "--progress", file] => {
            PROGRESS.store(true, Ordering::Relaxed);
            install(file)
        }
        [_, "remove", id] => remove(id),
        [_, "list"] => list(),
        _ => {
            os::eprintln!(
                "usage: app check FILE.sr | app install FILE.sr | app remove ID | app list"
            );
            2
        }
    }
}

fn check(file: &str) -> i32 {
    let Some(data) = read_bytes(file) else {
        os::eprintln!("app: cannot read {file}");
        return 1;
    };
    let p = match sefar_package::open(&data) {
        Ok(p) => p,
        Err(e) => {
            os::eprintln!(
                "app: {file}: {}",
                match e {
                    Error::NotPackage => "not a Sefar OS app file",
                    Error::Damaged => "the file is damaged or cut short",
                    Error::BadSignature =>
                        "REFUSED: the signature does not match: the file was changed after it was signed",
                    Error::BadManifest => "its sefar.toml is not text",
                }
            );
            return 1;
        }
    };
    let m = match sefar_manifest::parse(p.manifest) {
        Ok(m) => m,
        Err(e) => {
            os::eprintln!("app: {file}: sefar.toml, line {}: {:?}", e.line, e.problem);
            return 1;
        }
    };
    os::println!("{} {} ({})", m.name, m.version, m.id);
    os::println!("  name in Arabic: {}", m.name_ar);
    os::println!(
        "  developer (as they wrote it, not verified): {}",
        m.developer
    );
    os::println!("  signed by key: {}", sefar_package::fingerprint(&p.key));
    os::println!(
        "  program: {} KiB, icon: {} KiB",
        p.program.len().div_ceil(1024),
        p.icon.len().div_ceil(1024)
    );
    os::println!("signature: ok");
    0
}

/// Ask the person: the kernel's consent sheet when a desktop runs, else
/// this terminal (y/N).
fn ask(question: &str, detail: &str) -> bool {
    match os::consent_ex(question, detail, "") {
        Ok(a) => a != os::consent_answer::REFUSED,
        Err(_) => {
            os::println!("{question}");
            os::println!("{detail}");
            os::print!("Answer y to go on [y/N]: ");
            let mut b = [0u8; 16];
            let n = os::read(0, &mut b).unwrap_or(0);
            matches!(b[..n].first(), Some(b'y' | b'Y'))
        }
    }
}

/// Write `data` to `path`; on failure, says which file and why.
/// Lines for the desktop's install window (userspace/desktop/src/pkginstall.rs),
/// one per step, besides the messages for people:
/// `@pkg app|driver NAME VERSION`, `@step check|consent|register`,
/// `@step copy PERCENT`, `@done app|driver ID`, `@failed STEP WHY`.
fn mark(line: &str) {
    if PROGRESS.load(Ordering::Relaxed) {
        os::println!("@{line}");
    }
}

/// `app install --progress FILE`: the window asked for the `@` lines.
static PROGRESS: AtomicBool = AtomicBool::new(false);

/// Bytes the install writes, and written so far (for `@step copy`).
static COPY_TOTAL: AtomicUsize = AtomicUsize::new(0);
static COPY_DONE: AtomicUsize = AtomicUsize::new(0);

/// Count `n` more bytes written; a new percentage is told to the window.
fn copied(n: usize) {
    let total = COPY_TOTAL.load(Ordering::Relaxed).max(1);
    let before = COPY_DONE.fetch_add(n, Ordering::Relaxed);
    let (a, b) = (before * 100 / total, (before + n).min(total) * 100 / total);
    if a != b {
        mark(&alloc::format!("step copy {b}"));
    }
}

fn write_file(path: &str, data: &[u8]) -> bool {
    let fd = match os::open(path, os::o::WRITE | os::o::CREATE | os::o::TRUNCATE) {
        Ok(fd) => fd,
        Err(e) => {
            os::eprintln!("app: cannot open {path} to write: {e}");
            return false;
        }
    };
    let mut at = 0;
    while at < data.len() {
        // In 64 KiB pieces, so the install window can show the progress.
        let end = (at + (64 << 10)).min(data.len());
        match os::write(fd, &data[at..end]) {
            Ok(n) if n > 0 => {
                at += n;
                copied(n);
            }
            r => {
                os::eprintln!("app: cannot write {path}: {:?}", r);
                let _ = os::close(fd);
                return false;
            }
        }
    }
    os::close(fd).is_ok()
}

fn install(file: &str) -> i32 {
    mark("step check");
    let Some(data) = read_bytes(file) else {
        mark("failed check unreadable");
        os::eprintln!("app: cannot read {file}");
        return 1;
    };
    let p = match sefar_package::open(&data) {
        Ok(p) => p,
        Err(_) => {
            mark("failed check signature");
            os::audit(&alloc::format!(
                "app install refused: {file}: not a valid signed app file"
            ));
            return check(file); // says why
        }
    };
    let Ok(m) = sefar_manifest::parse(p.manifest) else {
        mark("failed check description");
        return check(file);
    };
    let driver = m.kind == sefar_manifest::Kind::DisplayDriver;
    mark(&alloc::format!(
        "pkg {} {} {}",
        if driver { "driver" } else { "app" },
        m.version,
        m.name
    ));
    if driver {
        return install_driver(&data, &p, &m);
    }
    let dir = alloc::format!("{APPS}/{}", m.id);
    let fp = sefar_package::fingerprint(&p.key);
    let mut update = false;
    if let Some(old) = read_bytes(&alloc::format!("{dir}/key")) {
        if old != p.key {
            mark("failed check other-key");
            os::eprintln!(
                "app: REFUSED: {} is installed from another developer key; an update must be \
                 signed by the same key (remove the app first to install this one)",
                m.id
            );
            os::audit(&alloc::format!(
                "app install refused: {} signed by another key {fp}",
                m.id
            ));
            return 1;
        }
        update = true;
    }
    if !admin_here() {
        mark("failed consent not-admin");
        return 1;
    }
    let question = alloc::format!(
        "{} {} \"{}\" {}?",
        if update { "Update" } else { "Install" },
        "the app",
        m.name,
        m.version
    );
    let detail = alloc::format!(
        "{} ({})\nDeveloper: {} (as they wrote it; not verified)\nKey: {fp}\nSize: {} KiB",
        m.name,
        m.id,
        m.developer,
        data.len().div_ceil(1024)
    );
    mark("step consent");
    if !ask(&question, &detail) {
        mark("failed consent declined");
        os::println!("app: not installed");
        os::audit(&alloc::format!("app install declined: {}", m.id));
        return 1;
    }
    COPY_TOTAL.store(
        p.program.len() + p.icon.len() + p.manifest.len() + p.key.len(),
        Ordering::Relaxed,
    );
    mark("step copy 0");
    let _ = os::mkdir(APPS);
    let _ = os::mkdir(&dir);
    let prog = alloc::format!("{dir}/program");
    let ok = write_file(&alloc::format!("{dir}/program.new"), p.program)
        // A rename never replaces a file here: the old program moves
        // aside first and goes once the new one is in place.
        && (os::stat(&prog).is_err()
            || os::rename(&prog, &alloc::format!("{dir}/program.old")).is_ok())
        && os::rename(&alloc::format!("{dir}/program.new"), &prog)
            .map_err(|e| os::eprintln!("app: cannot replace {prog}: {e}"))
            .is_ok()
        && write_file(&alloc::format!("{dir}/icon.png"), p.icon)
        && write_file(&alloc::format!("{dir}/sefar.toml"), p.manifest.as_bytes())
        && write_file(&alloc::format!("{dir}/key"), &p.key);
    let _ = os::unlink(&alloc::format!("{dir}/program.old"));
    // An earlier install's description under the old name goes.
    let _ = os::unlink(&alloc::format!("{dir}/miux.toml"));
    if !ok {
        mark("failed copy write");
        os::eprintln!("app: could not write {dir}");
        return 1;
    }
    mark("step register");
    let _ = os::chmod(&prog, 0o755);
    os::audit(&alloc::format!(
        "app installed: {} {} key {fp}",
        m.id,
        m.version
    ));
    os::println!("Installed {} {} in {dir}.", m.name, m.version);
    mark(&alloc::format!("done app {}", m.id));
    0
}

/// An installed app's description: `sefar.toml`, or `sefar.toml` for an app
/// installed before the system was called Sefar OS.
fn installed_manifest(dir: &str) -> Option<alloc::string::String> {
    libsefar::users::read_file(&alloc::format!("{dir}/sefar.toml"))
        .or_else(|| libsefar::users::read_file(&alloc::format!("{dir}/miux.toml")))
}

/// Where installed display drivers go (init looks there after /lib/drivers).
const DRIVERS: &str = "/disk/drivers";

/// A display driver (docs/display-step-b-plan.md): only one signed with the
/// Sefar OS key, for this computer's card, after an administrator allows
/// it. The kernel checks the signature and the card again at every start.
fn install_driver(data: &[u8], p: &sefar_package::Package, m: &sefar_manifest::Manifest) -> i32 {
    let info = os::display_info();
    let fp = sefar_package::fingerprint(&p.key);
    if info.system_key.is_empty() || fp != info.system_key {
        mark("failed check driver-key");
        os::eprintln!(
            "app: REFUSED: display drivers must be signed with the Sefar OS key ({}); this one \
             is signed by the key {fp}",
            info.system_key
        );
        os::audit(&alloc::format!(
            "display driver install refused: {} signed by {fp}, not the Sefar OS key",
            m.id
        ));
        return 1;
    }
    let card = info.card.filter(|c| m.devices().contains(c));
    let Some((vendor, device)) = card else {
        let here = info
            .card
            .map_or(alloc::string::String::from("none"), |(v, d)| {
                alloc::format!("{v:04x}:{d:04x}")
            });
        mark(&alloc::format!("failed check other-card {here}"));
        os::eprintln!(
            "app: REFUSED: {} is for other display cards; this computer's card is {here}",
            m.name
        );
        os::audit(&alloc::format!(
            "display driver install refused: {} is not for card {here}",
            m.id
        ));
        return 1;
    };
    if !admin_here() {
        mark("failed consent not-admin");
        return 1;
    }
    let question = alloc::format!(
        "Install the display driver \"{}\" {} for the card {vendor:04x}:{device:04x}?",
        m.name,
        m.version
    );
    let detail = alloc::format!(
        "{} ({})\nSigned with the Sefar OS key {fp}\nIt controls the display card; it starts \
         when the system starts again.",
        m.name,
        m.id
    );
    mark("step consent");
    if !ask(&question, &detail) {
        mark("failed consent declined");
        os::println!("app: not installed");
        os::audit(&alloc::format!("display driver install declined: {}", m.id));
        return 1;
    }
    COPY_TOTAL.store(data.len(), Ordering::Relaxed);
    mark("step copy 0");
    let _ = os::mkdir(DRIVERS);
    let path = alloc::format!("{DRIVERS}/{}.sr", m.id);
    let new = alloc::format!("{path}.new");
    // A rename never replaces a file here: the old one goes first.
    let ok = write_file(&new, data)
        && (os::stat(&path).is_err() || os::unlink(&path).is_ok())
        && os::rename(&new, &path).is_ok();
    if !ok {
        mark("failed copy write");
        os::eprintln!("app: could not write {path}");
        return 1;
    }
    mark("step register");
    os::audit(&alloc::format!(
        "display driver installed: {} {} for card {vendor:04x}:{device:04x}",
        m.id,
        m.version
    ));
    os::println!(
        "Installed the display driver {} {} in {path}. It starts when the system starts again.",
        m.name,
        m.version
    );
    mark(&alloc::format!("done driver {}", m.id));
    0
}

/// Installing and removing apps writes /disk/apps, which is root's: a
/// person's Terminal runs as them, so say so before asking anything (a
/// consent sheet that can only fail helps no one). The desktop's Files and
/// Start run `app` as root and ask for an administrator's password.
fn admin_here() -> bool {
    if os::getuid() == 0 {
        return true;
    }
    os::eprintln!(
        "app: installing and removing apps is for an administrator: open the .sr file \
         in Files (or use Remove app… in Start) and give an administrator's password"
    );
    false
}

fn remove(id: &str) -> i32 {
    if !sefar_manifest::valid_id(id) {
        os::eprintln!("app: \"{id}\" is not an app id");
        return 2;
    }
    let dir = alloc::format!("{APPS}/{id}");
    if os::stat(&dir).is_err() {
        os::eprintln!("app: {id} is not installed");
        return 1;
    }
    if !admin_here() {
        return 1;
    }
    let name = installed_manifest(&dir)
        .and_then(|t| {
            sefar_manifest::parse(&t)
                .ok()
                .map(|m| alloc::format!("\"{}\" ({id})", m.name))
        })
        .unwrap_or_else(|| id.into());
    if !ask(
        &alloc::format!("Remove the app {name}?"),
        "Its files go; your documents stay.",
    ) {
        os::println!("app: not removed");
        return 1;
    }
    for f in [
        "program",
        "icon.png",
        "sefar.toml",
        "miux.toml",
        "key",
        "program.new",
    ] {
        let _ = os::unlink(&alloc::format!("{dir}/{f}"));
    }
    let _ = os::unlink(&dir);
    os::audit(&alloc::format!("app removed: {id}"));
    os::println!("Removed {id}.");
    0
}

fn list() -> i32 {
    for (_, id) in os::readdir(APPS).unwrap_or_default() {
        if let Some(t) = installed_manifest(&alloc::format!("{APPS}/{id}"))
            && let Ok(m) = sefar_manifest::parse(&t)
        {
            os::println!("{}  {} {}", m.id, m.name, m.version);
        }
    }
    0
}
