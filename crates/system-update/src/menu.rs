// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The boot menu of an installed disk. Each version has a folder of its
//! own on the boot partition, `/boot/a` or `/boot/b`; the menu starts the
//! newer one and has a last entry for the version before it, which Sefar
//! Boot offers when the space bar is pressed (boot/sefar-boot/src/config.rs).

use crate::{Version, title};
use alloc::string::String;

/// The menu of a version (`menu`, as its image has it: files in `/boot`)
/// for the folder `dir` ("boot/a") it was put in.
pub fn place(menu: &str, dir: &str, version: Option<Version>) -> String {
    let mut out = String::new();
    for line in menu.lines() {
        match line.split_once("/boot/") {
            Some((key, file)) if is_path(key) => {
                out += &alloc::format!("{key}/{dir}/{file}\n");
            }
            _ => {
                out += line;
                out.push('\n');
            }
        }
        if let (true, Some(v)) = (line.starts_with('/'), version) {
            out += &alloc::format!("    version: {v}\n");
        }
    }
    out
}

/// Is this the start of a `path:` or `module_path:` line?
fn is_path(key: &str) -> bool {
    matches!(
        key.trim().trim_end_matches("boot():").trim_end(),
        "path:" | "module_path:"
    )
}

/// A version the menu starts.
#[derive(Debug, PartialEq, Eq)]
pub struct Entry<'a> {
    /// The folder of its kernel: "boot/a", or "boot" on a disk installed
    /// before there were two.
    pub dir: &'a str,
    pub version: Option<Version>,
    /// Its lines, without the name.
    lines: &'a str,
}

/// The first entry whose kernel is in `dir` (None: the first of all).
pub fn entry<'a>(menu: &'a str, dir: Option<&str>) -> Option<Entry<'a>> {
    let mut rest = menu;
    while let Some(at) = start(rest) {
        let body = rest[at..].split_once('\n')?.1;
        let lines = &body[..start(body).unwrap_or(body.len())];
        rest = &body[lines.len()..];
        let value = |key: &str| {
            let mut all = lines.lines().map(str::trim);
            all.find_map(|l| l.strip_prefix(key)).map(str::trim)
        };
        let Some(kernel) = value("path:") else {
            continue;
        };
        let kernel = kernel.trim_start_matches("boot():").trim_start_matches('/');
        let here = kernel.rsplit_once('/').map_or("", |k| k.0);
        if dir.is_none_or(|d| d == here) {
            return Some(Entry {
                dir: here,
                version: value("version:").and_then(Version::parse),
                lines,
            });
        }
    }
    None
}

/// Where the next entry's name starts.
fn start(text: &str) -> Option<usize> {
    if text.starts_with('/') {
        return Some(0);
    }
    text.find("\n/").map(|i| i + 1)
}

/// A menu that starts `e` and nothing else.
pub fn only(e: &Entry) -> String {
    let mut out = alloc::format!("timeout: 0\ndefault_entry: 1\n\n/{}\n", title(e.version));
    lines(&mut out, e);
    out
}

/// `menu` with `old` as its last entry: the way back.
pub fn with_previous(menu: &str, old: &Entry) -> String {
    let mut out = String::from(menu.trim_end());
    out += &alloc::format!(
        "\n\n/{} (previous version)\n    previous: yes\n",
        title(old.version)
    );
    lines(&mut out, old);
    out
}

fn lines(out: &mut String, e: &Entry) {
    for line in e.lines.lines() {
        if !line.trim().is_empty() && !line.trim().starts_with("previous:") {
            *out += line;
            out.push('\n');
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const MENU: &str = "timeout: 0\ndefault_entry: 1\n\n/Sefar OS Desktop\n    path: boot():/boot/kernel\n    module_path: boot():/boot/initrd.tar.gz\n    cmdline: mode=desktop root=/boot/x installed\n    space_cmdline: mode=desktop display=firmware installed\n";
    const V1: Option<Version> = Some(Version([0, 62, 0]));
    const V2: Option<Version> = Some(Version([0, 63, 0]));

    #[test]
    fn put_in_a_folder() {
        let m = place(MENU, "boot/a", V1);
        assert!(m.contains("    path: boot():/boot/a/kernel\n"));
        assert!(m.contains("    module_path: boot():/boot/a/initrd.tar.gz\n"));
        assert!(m.contains("root=/boot/x "), "only the paths change");
        assert!(m.contains("/Sefar OS Desktop\n    version: 0.62.0\n"));
        let e = entry(&m, None).unwrap();
        assert_eq!((e.dir, e.version), ("boot/a", V1));
        assert_eq!(entry(MENU, None).unwrap().dir, "boot");
        assert_eq!(entry(MENU, None).unwrap().version, None);
        assert_eq!(entry("timeout: 0\n", None), None);
        assert_eq!(entry("/A", None), None);
    }

    #[test]
    fn two_versions_and_no_more() {
        let first = place(MENU, "boot/a", V1);
        let second = place(MENU, "boot/b", V2);
        let m = with_previous(&second, &entry(&first, None).unwrap());
        assert_eq!(entry(&m, None).unwrap().version, V2);
        let back = entry(&m, Some("boot/a")).unwrap();
        assert_eq!(back.version, V1);
        assert!(m.contains("/Sefar OS 0.62.0 (previous version)\n    previous: yes\n"));
        assert_eq!(entry(&m, Some("boot/c")), None);
        let alone = only(&back);
        assert_eq!(entry(&alone, None).unwrap().dir, "boot/a");
        assert!(!alone.contains("previous") && !alone.contains("/boot/b/"));
        // Updated again while the previous version runs: it stays, the one
        // that was given up goes.
        let third = place(MENU, "boot/b", Some(Version([0, 64, 0])));
        let m = with_previous(&third, &back);
        assert_eq!(m.matches("previous: yes").count(), 1);
        assert_eq!(m.matches("/boot/a/kernel").count(), 1);
        assert_eq!(m.matches("\n/").count(), 2);
    }
}
