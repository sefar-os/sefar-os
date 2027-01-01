// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! The user database.
//!
//! - `/etc/passwd` (read-only, in the initrd), overridden by `/disk/passwd`:
//!   lines `name:uid:home`, or the Linux form
//!   `name:x:uid:gid:info:home:shell` (which `/etc/passwd` uses, so Linux
//!   programs such as BusyBox can read it too).
//! - `/disk/shadow` (readable and writable only by root, enforced by the
//!   kernel): lines `name:iterations:salt:hash`, where hash is
//!   PBKDF2-HMAC-SHA256(password, salt, iterations) in hex.
use crate::crypto::{ct_eq, hex, pbkdf2_sha256, unhex};
use crate::{close, o, open, read, write};
use alloc::string::{String, ToString};
use alloc::vec::Vec;

pub const PASSWD: &str = "/disk/passwd";
pub const SHADOW: &str = "/disk/shadow";
/// PBKDF2 rounds for new hashes (stored per entry, so it can be raised; an
/// older hash is made again at the next login, `upgrade_hash`). No fewer
/// than the vault's: this hash must not be the cheaper way to the password.
pub const ITERATIONS: u32 = 200_000;

#[derive(Clone, Debug)]
pub struct User {
    pub name: String,
    pub uid: u32,
    pub home: String,
}

#[derive(Clone, Debug)]
pub struct Hash {
    pub name: String,
    pub iterations: u32,
    pub salt: Vec<u8>,
    pub hash: Vec<u8>,
}

/// What the file at `path` holds, whole: a read that fails is an error here,
/// not the end of the file.
fn read_whole(path: &str) -> crate::Result<String> {
    let fd = open(path, o::READ)?;
    let mut out = Vec::new();
    let mut buf = [0u8; 1024];
    let r = loop {
        match read(fd, &mut buf) {
            Ok(0) => break Ok(()),
            Ok(n) => out.extend_from_slice(&buf[..n]),
            Err(e) => break Err(e),
        }
    };
    let _ = close(fd);
    r.map(|()| String::from_utf8_lossy(&out).into_owned())
}

/// Has one of the account files ever been saved? Yes too if the disk does not
/// answer: only a file that is not there may be made anew by whoever sits at
/// the computer.
pub fn is_kept(path: &str) -> bool {
    !matches!(crate::stat(path), Err(crate::Errno(2)))
}

/// Put `text` in `path`, one of the account files. It is written beside it
/// first and then takes its name, so the file is whole whatever happens, the
/// old one or the new: also if the power goes meanwhile
/// (`scripts/test-accounts-power.py`). The kernel guards the name of the new
/// one as it does the file's own (`ROOT_ONLY` in its process.rs).
pub fn save_accounts(path: &str, text: &str) -> crate::Result<()> {
    let missing = crate::Errno(2);
    let now = match read_whole(path) {
        Ok(t) => Some(t),
        Err(e) if e == missing => None,
        // What cannot be read now is not written over.
        Err(e) => return Err(e),
    };
    let new = alloc::format!("{path}.new");
    match read_whole(&new) {
        // The power went while it took the name: on FAT both names may lead
        // to the same clusters, and deleting one would free the other's.
        Ok(left) if now.as_ref() == Some(&left) => crate::rename_over(&new, path)?,
        Err(e) if e == missing => {}
        _ => crate::unlink(&new)?,
    }
    let put = |at: &str| {
        write_file(at, text)?;
        flush(at)
    };
    if let Err(e) = put(&new).and_then(|()| crate::rename_over(&new, path)) {
        let _ = crate::unlink(&new);
        return Err(e);
    }
    flush(path)
}

/// Wait until the disk has what was written to `path`.
fn flush(path: &str) -> crate::Result<()> {
    let fd = open(path, o::READ)?;
    let r = crate::fsync(fd);
    let _ = close(fd);
    r
}

pub fn read_file(path: &str) -> Option<String> {
    let fd = open(path, o::READ).ok()?;
    let mut out = Vec::new();
    let mut buf = [0u8; 1024];
    while let Ok(n) = read(fd, &mut buf) {
        if n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n]);
    }
    let _ = close(fd);
    Some(String::from_utf8_lossy(&out).into_owned())
}

/// This machine's name: `hostname` in /disk/system.cfg (the user's copy,
/// which wins) or else /etc/system.cfg; "sefar" when neither names one.
pub fn hostname() -> String {
    let cfg = read_file("/disk/system.cfg").or_else(|| read_file("/etc/system.cfg"));
    cfg.unwrap_or_default()
        .lines()
        .find_map(|l| {
            l.split('#')
                .next()?
                .trim()
                .strip_prefix("hostname")
                .map(|v| String::from(v.trim()))
        })
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| String::from("sefar"))
}

pub fn write_file(path: &str, data: &str) -> crate::Result<()> {
    let fd = open(path, o::WRITE | o::CREATE | o::TRUNCATE)?;
    // One call writes at most 64 KiB.
    let mut rest = data.as_bytes();
    let mut r = Ok(());
    while r.is_ok() && !rest.is_empty() {
        r = match write(fd, rest) {
            Ok(0) => Err(crate::Errno(5)),
            Ok(n) => {
                rest = &rest[n..];
                Ok(())
            }
            Err(e) => Err(e),
        };
    }
    let _ = close(fd);
    r
}

fn fields(text: &str) -> impl Iterator<Item = Vec<&str>> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| l.split(':').collect::<Vec<_>>())
}

/// The accounts; root's alone (`/etc/passwd`) when `/disk/passwd` is not there
/// or names nobody.
pub fn users() -> Vec<User> {
    let kept = read_whole(PASSWD).map(|t| parse_users(&t));
    match kept {
        Ok(list) if !list.is_empty() => list,
        _ => parse_users(&read_file("/etc/passwd").unwrap_or_default()),
    }
}

fn parse_users(text: &str) -> Vec<User> {
    fields(text)
        .filter_map(|f| {
            // Linux form: name:x:uid:gid:info:home:shell.
            let (uid, home) = if f.len() >= 7 {
                (f[2], f[5])
            } else {
                (*f.get(1)?, *f.get(2).unwrap_or(&"/"))
            };
            Some(User {
                name: (*f.first()?).to_string(),
                uid: uid.parse().ok()?,
                home: home.to_string(),
            })
        })
        .filter(|u| valid_name(&u.name))
        .collect()
}

/// Who may manage the computer, one name a line (root always may).
pub const ADMINS: &str = "/disk/admins";

/// Where people's homes are: on the data volume, which has the rest of the
/// disk, or on /disk without one (started from a USB drive).
const HOMES: [&str; 2] = ["/data/users", "/disk/home"];

fn new_home(name: &str) -> String {
    let there = crate::stat("/data").is_ok();
    alloc::format!("{}/{}", HOMES[usize::from(!there)], name)
}

/// Is `home` one of those `add_user` gives (so it is the person's alone)?
pub fn is_own_home(home: &str) -> bool {
    HOMES.iter().any(|h| {
        home.strip_prefix(h)
            .and_then(|n| n.strip_prefix('/'))
            .is_some_and(valid_name)
    })
}

/// Make the home of `u` if it is missing: theirs and private (rwx------).
/// Root only.
pub fn make_home(u: &User) {
    if u.uid == 0 || u.home == "/" {
        return;
    }
    if let Some((parent, _)) = u.home.rsplit_once('/').filter(|p| !p.0.is_empty()) {
        let _ = crate::mkdir(parent);
    }
    let _ = crate::mkdir(&u.home);
    if crate::perm(&u.home).is_ok_and(|(owner, _)| owner != u.uid) {
        let _ = crate::chown(&u.home, u.uid);
        let _ = crate::chmod(&u.home, 0o700);
    }
}

/// The accounts there are, if `name` may become another.
pub fn may_add(name: &str) -> Result<Vec<User>, &'static str> {
    if !valid_name(name) {
        return Err("bad user name (use a-z, 0-9, _)");
    }
    let list = users();
    if list.iter().any(|u| u.name == name) {
        return Err("that user already exists");
    }
    Ok(list)
}

/// Add user `name` to /disk/passwd: the next free uid from 1000, home
/// `/data/users/NAME` (made when they first log in). Root only.
pub fn add_user(name: &str) -> Result<User, &'static str> {
    let mut list = may_add(name)?;
    let uid = list
        .iter()
        .map(|u| u.uid)
        .filter(|&u| u >= 1000)
        .max()
        .map_or(1000, |m| m + 1);
    let user = User {
        name: name.into(),
        uid,
        home: new_home(name),
    };
    list.push(user.clone());
    let text: String = list
        .iter()
        .map(|u| alloc::format!("{}:{}:{}\n", u.name, u.uid, u.home))
        .collect();
    save_accounts(PASSWD, &text).map_err(|_| "cannot write /disk/passwd")?;
    Ok(user)
}

/// Is `name` an administrator (root, or listed in /disk/admins)?
pub fn is_admin(name: &str) -> bool {
    name == "root"
        || read_file(ADMINS)
            .unwrap_or_default()
            .lines()
            .any(|l| l.trim() == name)
}

/// Make `name` an administrator. Root only.
pub fn add_admin(name: &str) -> crate::Result<()> {
    if is_admin(name) {
        return Ok(());
    }
    let mut text = read_file(ADMINS).unwrap_or_default();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(name);
    text.push('\n');
    save_accounts(ADMINS, &text)
}

pub fn find(name: &str) -> Option<User> {
    users().into_iter().find(|u| u.name == name)
}

pub fn valid_name(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 32
        && n.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

pub fn parse_shadow(text: &str) -> Vec<Hash> {
    fields(text)
        .filter_map(|f| {
            Some(Hash {
                name: (*f.first()?).to_string(),
                iterations: f.get(1)?.parse().ok()?,
                salt: unhex(f.get(2)?)?,
                hash: unhex(f.get(3)?)?,
            })
        })
        .collect()
}

pub fn shadow() -> Vec<Hash> {
    parse_shadow(&read_whole(SHADOW).unwrap_or_default())
}

pub fn make_hash(name: &str, password: &str) -> Hash {
    let mut salt = alloc::vec![0u8; 16];
    crate::getrandom(&mut salt);
    let hash = pbkdf2_sha256(password.as_bytes(), &salt, ITERATIONS).to_vec();
    Hash {
        name: name.to_string(),
        iterations: ITERATIONS,
        salt,
        hash,
    }
}

impl Hash {
    pub fn verify(&self, password: &str) -> bool {
        self.iterations > 0
            && ct_eq(
                &pbkdf2_sha256(password.as_bytes(), &self.salt, self.iterations),
                &self.hash,
            )
    }
    pub fn line(&self) -> String {
        alloc::format!(
            "{}:{}:{}:{}\n",
            self.name,
            self.iterations,
            hex(&self.salt),
            hex(&self.hash)
        )
    }
}

/// Replace (or add) `h` in the shadow list and write it to the disk.
pub fn save_hash(list: &mut Vec<Hash>, h: Hash) -> crate::Result<()> {
    list.retain(|x| x.name != h.name);
    list.push(h);
    save_hashes(list)
}

/// Write the whole list to the disk.
pub fn save_hashes(list: &[Hash]) -> crate::Result<()> {
    let text: String = list.iter().map(Hash::line).collect();
    save_accounts(SHADOW, &text)
}

/// Called only with the record that authenticated this login. Avoid a second
/// read on normal logins. Never reserialize or drop unrelated shadow lines.
pub fn upgrade_hash(verified: &Hash, password: &str) {
    if verified.iterations >= ITERATIONS {
        return;
    }
    let name = &verified.name;
    let replacement = make_hash(name, password).line();
    // Recheck after the expensive derivation in case passwd has changed it.
    let Ok(text) = read_whole(SHADOW) else {
        return;
    };
    let old = verified.line();
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        if line == old {
            let mut updated = text;
            updated.replace_range(offset..offset + old.len(), &replacement);
            if save_accounts(SHADOW, &updated).is_ok() {
                crate::audit(&alloc::format!("password hash of {} made stronger", name));
            }
            return;
        }
        offset += line.len();
    }
}

/// Read a line from stdin; `echo` = show what is typed (off for passwords).
/// Cursor keys and other escape sequences are ignored (see `line`).
pub fn read_line(echo: bool) -> Option<String> {
    crate::line::read_line(echo)
}
