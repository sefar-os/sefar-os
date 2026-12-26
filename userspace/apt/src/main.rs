// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! `apt`: install Debian 12 (bookworm) packages onto the data partition.
//!
//!   apt update                 fetch and check Debian's package list
//!   apt install PACKAGE...     install packages and what they depend on
//!   apt list                   the packages installed by apt
//!   --repo URL                 another copy of the archive (file:// too)
//!
//! Sefar OS's own tool, not Debian's apt, but it keeps Debian's chain of
//! trust: the list's index (InRelease) must carry a valid signature from
//! Debian's archive keys (checked by Debian's own `gpgv`), the list must
//! have the SHA-256 that index gives, and every package the SHA-256 the
//! list gives. Nothing is installed when a check fails. Files go to
//! `/usr`, `/etc`, `/lib` and `/var`, which are the data partition laid
//! over the system image (`/data/sys`); unpacking uses Debian's `tar` and
//! `xz`. Maintainer scripts are not run.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use libsefar::crypto::{Sha256, hex};
use libsefar::{self as os, entry, o};

entry!(main);

const DEFAULT_REPO: &str = "https://deb.debian.org/debian";
const SUITE: &str = "bookworm";
const KEYRING: &str = "/usr/share/keyrings/debian-archive-keyring.gpg";
const STATE: &str = "/var/lib/sefar-apt";
const OLD_STATE: &str = "/var/lib/openos-apt"; // old name
const BASE: &str = "/usr/share/sefar/base-packages";

struct Pkg {
    version: String,
    depends: String,
    filename: String,
    sha256: String,
    size: u64,
}

fn main(args: &[&str]) -> i32 {
    let mut repo = String::from(DEFAULT_REPO);
    let mut rest: Vec<&str> = Vec::new();
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--repo" && i + 1 < args.len() {
            repo = args[i + 1].trim_end_matches('/').to_string();
            i += 2;
        } else {
            rest.push(args[i]);
            i += 1;
        }
    }
    let r = match rest.first().copied() {
        Some("update") => update(&repo),
        Some("install") if rest.len() > 1 => install(&repo, &rest[1..]),
        Some("list") => {
            for l in read(&alloc::format!("{STATE}/installed"))
                .unwrap_or_default()
                .lines()
            {
                os::println!("{}", l);
            }
            Ok(())
        }
        _ => Err("usage: apt [--repo URL] update | install PACKAGE... | list".to_string()),
    };
    match r {
        Ok(()) => 0,
        Err(e) => {
            os::eprintln!("apt: {}", e);
            1
        }
    }
}

fn read(path: &str) -> Option<String> {
    os::users::read_file(path)
}

/// Is the data partition laid over the system directories?
fn ready() -> Result<(), String> {
    if os::getuid() != 0 {
        return Err("only root installs packages".into());
    }
    if os::stat("/data/sys/usr").is_err() {
        return Err("no data partition (/data): install Sefar OS on a disk first".into());
    }
    let _ = os::mkdir("/var/lib");
    // Systems installed before 0.80 keep apt's list under the old name: move it.
    if os::stat(STATE).is_err() && os::stat(OLD_STATE).is_ok() {
        let _ = os::rename(OLD_STATE, STATE);
    }
    let _ = os::mkdir(STATE);
    let _ = os::mkdir("/var/cache");
    let _ = os::mkdir("/var/cache/sefar-apt");
    Ok(())
}

/// Download `url` (http, https or file) into the file `to`.
fn fetch(url: &str, to: &str) -> Result<(), String> {
    if let Some(path) = url.strip_prefix("file://") {
        // A copy on a FAT drive made with mtools may have "_" for "+" in
        // file names (libexpat1_2.5.0-1+deb12u2). The SHA-256 from the
        // signed index is checked after, whichever name was read.
        if os::stat(path).is_err() && path.contains('+') {
            return copy(&path.replace('+', "_"), to);
        }
        return copy(path, to);
    }
    // Like apt's Acquire::Retries: Wi-Fi drops connections now and then.
    const TRIES: u32 = 4;
    for n in 1..=TRIES {
        let fd = os::open(to, o::WRITE | o::CREATE | o::TRUNCATE)
            .map_err(|e| alloc::format!("{to}: {e}"))?;
        let pid = os::spawn("/bin/http", &["http", url], os::INHERIT, fd);
        let _ = os::close(fd);
        let pid = pid.map_err(|e| alloc::format!("/bin/http: {e}"))?;
        if let Ok(0) = os::wait(pid) {
            return Ok(());
        }
        if n < TRIES {
            os::eprintln!("apt: download failed, retrying ({n}/{}): {url}", TRIES - 1);
        }
    }
    Err(alloc::format!("cannot download {url}"))
}

fn copy(from: &str, to: &str) -> Result<(), String> {
    let src = os::open(from, o::READ).map_err(|e| alloc::format!("{from}: {e}"))?;
    let dst = os::open(to, o::WRITE | o::CREATE | o::TRUNCATE)
        .map_err(|e| alloc::format!("{to}: {e}"))?;
    let mut buf = alloc::vec![0u8; 64 * 1024];
    let r = loop {
        match os::read(src, &mut buf) {
            Ok(0) => break Ok(()),
            Ok(n) => {
                if let Err(e) = write_all(dst, &buf[..n]) {
                    break Err(e);
                }
            }
            Err(e) => break Err(alloc::format!("{from}: {e}")),
        }
    };
    let _ = os::close(src);
    let _ = os::close(dst);
    r
}

fn write_all(fd: u64, mut b: &[u8]) -> Result<(), String> {
    while !b.is_empty() {
        let n = os::write(fd, b).map_err(|e| e.to_string())?;
        b = &b[n..];
    }
    Ok(())
}

/// SHA-256 and size of a file.
fn sha256_file(path: &str) -> Result<(String, u64), String> {
    let fd = os::open(path, o::READ).map_err(|e| alloc::format!("{path}: {e}"))?;
    let mut h = Sha256::new();
    let mut buf = alloc::vec![0u8; 64 * 1024];
    let mut n_all = 0u64;
    loop {
        match os::read(fd, &mut buf) {
            Ok(0) => break,
            Ok(n) => {
                h.update(&buf[..n]);
                n_all += n as u64;
            }
            Err(e) => {
                let _ = os::close(fd);
                return Err(e.to_string());
            }
        }
    }
    let _ = os::close(fd);
    Ok((hex(&h.finish()), n_all))
}

/// Run a program; its standard output goes to `out` (a path) if given.
fn run(path: &str, args: &[&str], out: Option<&str>) -> Result<(), String> {
    let fd = match out {
        Some(p) => os::open(p, o::WRITE | o::CREATE | o::TRUNCATE)
            .map_err(|e| alloc::format!("{p}: {e}"))?,
        None => os::INHERIT,
    };
    let pid = os::spawn(path, args, os::INHERIT, fd);
    if out.is_some() {
        let _ = os::close(fd);
    }
    let pid = pid.map_err(|e| alloc::format!("{path}: {e}"))?;
    match os::wait(pid) {
        Ok(0) => Ok(()),
        Ok(c) => Err(alloc::format!("{} failed (exit {})", args[0], c)),
        Err(e) => Err(e.to_string()),
    }
}

/// The signed part of a clear-signed InRelease (after gpgv accepted it).
fn signed_text(s: &str) -> Result<&str, String> {
    let begin = "-----BEGIN PGP SIGNED MESSAGE-----\n";
    let sig = "\n-----BEGIN PGP SIGNATURE-----";
    if !s.starts_with(begin) || s.matches(begin).count() != 1 || s.matches(sig).count() != 1 {
        return Err("InRelease is not one clear-signed message".into());
    }
    let body = &s[begin.len()..s.find(sig).unwrap()];
    let start = body.find("\n\n").ok_or("InRelease has no body")? + 2;
    Ok(&body[start..])
}

fn update(repo: &str) -> Result<(), String> {
    ready()?;
    let rel = alloc::format!("{STATE}/InRelease.new");
    os::println!("Get {repo}/dists/{SUITE}/InRelease");
    fetch(&alloc::format!("{repo}/dists/{SUITE}/InRelease"), &rel)?;
    // Debian's own signature check, with Debian's archive keys.
    run(
        "/usr/bin/gpgv",
        &["gpgv", "--quiet", "--keyring", KEYRING, &rel],
        Some("/dev/null"),
    )
    .map_err(|_| String::from("InRelease: the signature is not valid (not installed)"))?;
    let text = read(&rel).ok_or("cannot read InRelease")?;
    let body = signed_text(&text)?;
    let want = "main/binary-amd64/Packages.xz";
    let mut in_sha = false;
    let mut expect = None;
    for l in body.lines() {
        if !l.starts_with(' ') {
            in_sha = l == "SHA256:";
            continue;
        }
        let f: Vec<&str> = l.split_whitespace().collect();
        if in_sha && f.len() == 3 && f[2] == want {
            expect = Some((f[0].to_string(), f[1].parse::<u64>().unwrap_or(0)));
        }
    }
    let (sum, size) = expect.ok_or("InRelease does not list the package list")?;
    let xz = alloc::format!("{STATE}/Packages.xz");
    os::println!("Get {repo}/dists/{SUITE}/{want} ({} KiB)", size / 1024);
    fetch(&alloc::format!("{repo}/dists/{SUITE}/{want}"), &xz)?;
    let (got, n) = sha256_file(&xz)?;
    if got != sum || n != size {
        return Err("the package list does not match the signed index (not used)".into());
    }
    run(
        "/usr/bin/xz",
        &["xz", "-dc", &xz],
        Some(&alloc::format!("{STATE}/Packages")),
    )?;
    let _ = os::unlink(&xz);
    let _ = os::unlink(&alloc::format!("{STATE}/InRelease"));
    copy(&rel, &alloc::format!("{STATE}/InRelease"))?;
    let _ = os::unlink(&rel);
    os::println!("The package list is checked and up to date.");
    Ok(())
}

/// Read the package list, keeping what installing needs.
fn load(
    names: &mut BTreeMap<String, Pkg>,
    provides: &mut BTreeMap<String, String>,
) -> Result<(), String> {
    let path = alloc::format!("{STATE}/Packages");
    let fd =
        os::open(&path, o::READ).map_err(|_| String::from("no package list: run apt update"))?;
    let mut buf = alloc::vec![0u8; 256 * 1024];
    let mut carry: Vec<u8> = Vec::new();
    loop {
        let n = os::read(fd, &mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        carry.extend_from_slice(&buf[..n]);
        // Whole paragraphs only.
        let Some(end) = carry.windows(2).rposition(|w| w == b"\n\n") else {
            continue;
        };
        let done: Vec<u8> = carry.drain(..end + 2).collect();
        parse(&String::from_utf8_lossy(&done), names, provides);
    }
    parse(&String::from_utf8_lossy(&carry), names, provides);
    let _ = os::close(fd);
    Ok(())
}

/// Read paragraphs line by line, keeping only the fields install needs
/// (the list is about 46 MiB: no copies, no maps per paragraph).
fn parse(text: &str, names: &mut BTreeMap<String, Pkg>, provides: &mut BTreeMap<String, String>) {
    let mut cur: [&str; 8] = [""; 8];
    const KEYS: [&str; 8] = [
        "Package: ",
        "Version: ",
        "Depends: ",
        "Pre-Depends: ",
        "Provides: ",
        "Filename: ",
        "SHA256: ",
        "Size: ",
    ];
    let mut flush = |cur: &mut [&str; 8]| {
        let name = cur[0];
        if !name.is_empty() && !names.contains_key(name) {
            for p in cur[4].split(',') {
                let p = p.split_whitespace().next().unwrap_or("");
                if !p.is_empty() && !provides.contains_key(p) {
                    provides.insert(p.to_string(), name.to_string());
                }
            }
            let depends = match (cur[3].is_empty(), cur[2].is_empty()) {
                (true, _) => cur[2].to_string(),
                (false, true) => cur[3].to_string(),
                (false, false) => alloc::format!("{}, {}", cur[3], cur[2]),
            };
            names.insert(
                name.to_string(),
                Pkg {
                    version: cur[1].to_string(),
                    depends,
                    filename: cur[5].to_string(),
                    sha256: cur[6].to_string(),
                    size: cur[7].parse().unwrap_or(0),
                },
            );
        }
        *cur = [""; 8];
    };
    for l in text.split('\n') {
        if l.is_empty() {
            flush(&mut cur);
            continue;
        }
        if l.as_bytes()[0] == b' ' {
            continue; // continuation lines (descriptions): not needed
        }
        for (k, key) in KEYS.iter().enumerate() {
            if let Some(v) = l.strip_prefix(key) {
                cur[k] = v;
                break;
            }
        }
    }
    flush(&mut cur);
}

fn install(repo: &str, want: &[&str]) -> Result<(), String> {
    ready()?;
    let mut names = BTreeMap::new();
    let mut provides = BTreeMap::new();
    load(&mut names, &mut provides)?;
    let mut have: BTreeSet<String> = BTreeSet::new();
    for f in [BASE.to_string(), alloc::format!("{STATE}/installed")] {
        for l in read(&f).unwrap_or_default().lines() {
            if let Some(n) = l.split_whitespace().next() {
                have.insert(n.to_string());
            }
        }
    }
    // What to install, dependencies first.
    let mut order: Vec<String> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    fn add(
        n: &str,
        names: &BTreeMap<String, Pkg>,
        provides: &BTreeMap<String, String>,
        have: &BTreeSet<String>,
        seen: &mut BTreeSet<String>,
        order: &mut Vec<String>,
    ) -> Result<(), String> {
        let n = if names.contains_key(n) {
            n
        } else {
            provides.get(n).map(String::as_str).unwrap_or(n)
        };
        if have.contains(n) || !seen.insert(n.to_string()) {
            return Ok(());
        }
        let p = names
            .get(n)
            .ok_or_else(|| alloc::format!("no package named {n}"))?;
        for alt in p.depends.split(',') {
            let choices: Vec<&str> = alt
                .split('|')
                .map(|a| a.trim().split([' ', '(', ':']).next().unwrap_or(""))
                .filter(|a| !a.is_empty())
                .collect();
            if choices.is_empty()
                || choices
                    .iter()
                    .any(|c| have.contains(*c) || seen.contains(*c))
            {
                continue;
            }
            if let Some(c) = choices
                .iter()
                .find(|c| names.contains_key(**c) || provides.contains_key(**c))
            {
                add(c, names, provides, have, seen, order)?;
            }
        }
        order.push(n.to_string());
        Ok(())
    }
    for w in want {
        add(w, &names, &provides, &have, &mut seen, &mut order)?;
    }
    if order.is_empty() {
        os::println!("Already installed.");
        return Ok(());
    }
    let total: u64 = order.iter().map(|n| names[n].size).sum();
    os::println!(
        "Installing {} package(s), {} KiB to download:",
        order.len(),
        total / 1024
    );
    os::println!("  {}", order.join(" "));
    // Download and check every package before unpacking any.
    let cache = "/var/cache/sefar-apt";
    for n in &order {
        let p = &names[n];
        let to = alloc::format!("{cache}/{n}.deb");
        fetch(&alloc::format!("{repo}/{}", p.filename), &to)?;
        let (got, size) = sha256_file(&to)?;
        if got != p.sha256 || size != p.size {
            let _ = os::unlink(&to);
            return Err(alloc::format!(
                "{n}: the download does not match the signed list (nothing installed)"
            ));
        }
    }
    for n in &order {
        let deb = alloc::format!("{cache}/{n}.deb");
        let data = alloc::format!("{cache}/{n}.data.tar.xz");
        extract_data(&deb, &data)?;
        // List the files, then unpack over / (the data partition).
        run(
            "/usr/bin/tar",
            &["tar", "-tJf", &data],
            Some(&alloc::format!("{STATE}/{n}.list")),
        )?;
        run(
            "/usr/bin/tar",
            &[
                "tar",
                "-xJf",
                &data,
                "-C",
                "/",
                "--no-same-owner",
                "--skip-old-files",
            ],
            None,
        )?;
        let _ = os::unlink(&data);
        let _ = os::unlink(&deb);
        let line = alloc::format!("{} {}\n", n, names[n].version);
        let fd = os::open(
            &alloc::format!("{STATE}/installed"),
            o::WRITE | o::CREATE | o::APPEND,
        )
        .map_err(|e| e.to_string())?;
        let r = write_all(fd, line.as_bytes());
        let _ = os::close(fd);
        r?;
        os::println!("Installed {} {}", n, names[n].version);
    }
    triggers();
    Ok(())
}

/// What Debian's package scripts would rebuild after an install (the
/// "triggers"): the caches programs read their fonts, image loaders, file
/// types, settings and icons from. Each runs if its tool is installed.
fn triggers() {
    const PIXBUF: &str = "/usr/lib/x86_64-linux-gnu/gdk-pixbuf-2.0/gdk-pixbuf-query-loaders";
    let steps: [(&str, &[&str], &str); 5] = [
        ("/usr/bin/fc-cache", &["fc-cache"], "/usr/share/fonts"),
        (
            PIXBUF,
            &["gdk-pixbuf-query-loaders", "--update-cache"],
            "/usr/lib/x86_64-linux-gnu/gdk-pixbuf-2.0",
        ),
        (
            "/usr/bin/update-mime-database",
            &["update-mime-database", "/usr/share/mime"],
            "/usr/share/mime/packages",
        ),
        (
            "/usr/bin/glib-compile-schemas",
            &["glib-compile-schemas", "/usr/share/glib-2.0/schemas"],
            "/usr/share/glib-2.0/schemas",
        ),
        (
            "/usr/sbin/update-icon-caches",
            &[
                "update-icon-caches",
                "/usr/share/icons/hicolor",
                "/usr/share/icons/Adwaita",
            ],
            "/usr/share/icons",
        ),
    ];
    for (tool, args, needs) in steps {
        if os::stat(tool).is_err() || os::stat(needs).is_err() {
            continue;
        }
        match run(tool, args, None) {
            Ok(()) => os::println!("Updated: {}", args[0]),
            Err(e) => os::println!("apt: {} ({}); programs may miss it", e, args[0]),
        }
    }
}

/// Take `data.tar.xz` out of a .deb (an `ar` archive).
fn extract_data(deb: &str, to: &str) -> Result<(), String> {
    let fd = os::open(deb, o::READ).map_err(|e| e.to_string())?;
    let mut all = Vec::new();
    let mut buf = alloc::vec![0u8; 64 * 1024];
    loop {
        match os::read(fd, &mut buf) {
            Ok(0) => break,
            Ok(n) => all.extend_from_slice(&buf[..n]),
            Err(e) => {
                let _ = os::close(fd);
                return Err(e.to_string());
            }
        }
    }
    let _ = os::close(fd);
    if !all.starts_with(b"!<arch>\n") {
        return Err(alloc::format!("{deb}: not a Debian package"));
    }
    let mut at = 8;
    while at + 60 <= all.len() {
        let h = &all[at..at + 60];
        let name = core::str::from_utf8(&h[0..16])
            .unwrap_or("")
            .trim_end()
            .trim_end_matches('/');
        let size: usize = core::str::from_utf8(&h[48..58])
            .unwrap_or("")
            .trim()
            .parse()
            .map_err(|_| "bad ar header")?;
        let body = all
            .get(at + 60..at + 60 + size)
            .ok_or("truncated package")?;
        if name == "data.tar.xz" {
            let out =
                os::open(to, o::WRITE | o::CREATE | o::TRUNCATE).map_err(|e| e.to_string())?;
            let r = write_all(out, body);
            let _ = os::close(out);
            return r;
        }
        if name.starts_with("data.tar") {
            return Err(alloc::format!("{deb}: {name} is not supported (only xz)"));
        }
        at += 60 + size + (size & 1);
    }
    Err(alloc::format!("{deb}: no data.tar.xz"))
}
