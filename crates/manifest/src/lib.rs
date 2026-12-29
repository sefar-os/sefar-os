// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! The description file of a Sefar OS app, `sefar.toml`: read by `ssdk` on
//! the developer's computer, by the SDK when the app starts (its id and
//! its name, as the window's title) and, later, by the system when it
//! installs the app (see docs/sdk-plan.md).
//!
//! The file is a small part of TOML: one `[app]` table of `key = "text"`
//! lines and one list of texts, with `#` comments.
//!
//! ```toml
//! [app]
//! id = "org.example.hello"
//! name = "Hello"
//! name_ar = "مرحبا"
//! version = "0.1.0"
//! developer = "Example"
//! permissions = []
//! ```
//!
//! Texts are kept as written: no `\` escapes and no `"` inside them. Every
//! key is checked, and a key this version does not know is refused rather
//! than skipped, so that a misspelt key (or a permission an older system
//! does not know) is never silently ignored. Never panics on any input;
//! tested on the host (`cargo test`).
#![no_std]

#[cfg(test)]
extern crate std;
#[cfg(test)]
mod tests;

use core::fmt;

/// The longest id, in bytes (it names the app's folder when installed).
pub const MAX_ID: usize = 100;
/// The longest name or developer, in characters.
pub const MAX_NAME: usize = 64;

/// What `sefar.toml` says about an app. The texts are the file's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Manifest<'a> {
    /// Unique to the app, the reverse of a domain name: `org.example.hello`.
    /// Lower-case ASCII letters, digits, `_` and `-`, in at least two parts
    /// separated by dots, each starting with a letter.
    pub id: &'a str,
    /// The app's name.
    pub name: &'a str,
    /// The name in Arabic; `name` when the file gives none.
    pub name_ar: &'a str,
    /// `MAJOR.MINOR.PATCH`.
    pub version: &'a str,
    /// Who made the app.
    pub developer: &'a str,
    /// What it is: an app (the default) or a display driver.
    pub kind: Kind,
    /// A display driver's cards, `vendor:device` (the first `n_devices`).
    pub devices: [(u16, u16); MAX_DEVICES],
    pub n_devices: usize,
    /// The kinds of file the app works on, by extension, in lower case
    /// (the first `n_opens`). The system starts such an app isolated, and
    /// hands it the files the person opens (`sefar_sdk::App::given`).
    pub opens: [&'a str; MAX_OPENS],
    pub n_opens: usize,
}

/// What a `.sr` file holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    App,
    /// A display card's driver (docs/display-step-b-plan.md): accepted only
    /// signed by Sefar OS's own key, and only with `devices`.
    DisplayDriver,
    /// The sound service (docs/audio-plan.md, audio 2): mixes every
    /// program's sound outside the kernel; signed with the Sefar OS key, no
    /// `devices`.
    AudioService,
}

/// The most cards one driver names.
pub const MAX_DEVICES: usize = 16;
/// The most kinds of file one app opens.
pub const MAX_OPENS: usize = 8;
/// The kinds that are the system's own: apps and system updates.
const NOT_OPENED: [&str; 3] = ["sr", "miux", "update"];

impl<'a> Manifest<'a> {
    /// The kinds of file the app works on.
    pub fn opens(&self) -> &[&'a str] {
        &self.opens[..self.n_opens]
    }

    /// The cards a driver names.
    pub fn devices(&self) -> &[(u16, u16)] {
        &self.devices[..self.n_devices]
    }
}

/// Why a file was refused, and on which line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Error<'a> {
    /// The line, counted from 1; 0 for the file as a whole.
    pub line: usize,
    pub problem: Problem,
    /// The key, table or permission concerned (empty if none).
    pub text: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The file has no `[app]` table.
    NoApp,
    /// A table other than `[app]`.
    UnknownTable,
    /// A key before `[app]`.
    OutsideApp,
    /// A line that is neither a table, a `key = value` nor a comment.
    NotKeyValue,
    UnknownKey,
    /// A key or `[app]` given twice.
    Repeated,
    /// The value should be a text in double quotes, without `"` or `\`.
    NotText,
    /// The value should be a list of texts: `["a", "b"]`.
    NotList,
    /// A key the file must give.
    Missing,
    BadId,
    /// Not `MAJOR.MINOR.PATCH`.
    BadVersion,
    /// An empty name or developer, or one with control characters.
    BadName,
    TooLong,
    /// A permission this version of the system does not know.
    UnknownPermission,
    /// `kind` is not "app", "display-driver" or "audio-service".
    BadKind,
    /// A device is not `vendor:device` in hexadecimal (`1234:1111`), or
    /// there are too many.
    BadDevice,
    /// A display driver without `devices`, or an app with them.
    DevicesKind,
    /// An extension is not 1 to 8 lower-case letters and digits, is one of
    /// the system's own, or there are too many.
    BadExtension,
    /// Only an app opens files.
    OpensKind,
}

impl fmt::Display for Error<'_> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        if self.line > 0 {
            write!(f, "line {}: ", self.line)?;
        }
        let t = self.text;
        match self.problem {
            Problem::NoApp => write!(f, "no [app] table"),
            Problem::UnknownTable => write!(f, "unknown table [{t}]: only [app] is known"),
            Problem::OutsideApp => write!(f, "\"{t}\" comes before [app]; put it under [app]"),
            Problem::NotKeyValue => write!(f, "not a `key = value` line"),
            Problem::UnknownKey => write!(
                f,
                "unknown key \"{t}\" (known: id, name, name_ar, version, developer, permissions, \
                 kind, devices, opens)"
            ),
            Problem::Repeated => write!(f, "\"{t}\" is given twice"),
            Problem::NotText => write!(
                f,
                "{t} should be a text in double quotes, without \" or \\ inside"
            ),
            Problem::NotList => write!(f, "{t} should be a list of texts, like [] or [\"a\"]"),
            Problem::Missing => write!(f, "\"{t}\" is missing"),
            Problem::BadId => write!(
                f,
                "id \"{t}\" should be like org.example.app: at least two parts separated by dots, \
                 each starting with a letter, in lower-case letters, digits, _ and -"
            ),
            Problem::BadVersion => write!(f, "version \"{t}\" should be like 1.0.0"),
            Problem::BadName => write!(f, "{t} is empty or holds control characters"),
            Problem::TooLong => write!(f, "{t} is too long"),
            Problem::UnknownPermission => write!(
                f,
                "unknown permission \"{t}\" (this version of Sefar OS knows none yet)"
            ),
            Problem::BadKind => {
                write!(f, "kind \"{t}\" should be \"app\" or \"display-driver\"")
            }
            Problem::BadDevice => write!(
                f,
                "device \"{t}\" should be vendor:device in hexadecimal, like \"1234:1111\" \
                 (at most {MAX_DEVICES})"
            ),
            Problem::DevicesKind => write!(
                f,
                "a display driver needs devices = [\"vendor:device\", ...]; an app has none"
            ),
            Problem::BadExtension => write!(
                f,
                "extension \"{t}\" should be 1 to 8 lower-case letters and digits, like \"csv\" \
                 (at most {MAX_OPENS}; not sr, miux or update)"
            ),
            Problem::OpensKind => write!(f, "only an app has opens"),
        }
    }
}

/// The keys of `[app]`, in the order of `Manifest`'s fields.
const KEYS: [&str; 9] = [
    "id",
    "name",
    "name_ar",
    "version",
    "developer",
    "permissions",
    "kind",
    "devices",
    "opens",
];

/// Read `sefar.toml` and check every value.
pub fn parse(text: &str) -> Result<Manifest<'_>, Error<'_>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut seen_app = false;
    let mut values: [Option<(usize, &str)>; KEYS.len()] = [None; KEYS.len()];
    for (i, raw) in text.lines().enumerate() {
        let n = i + 1;
        let err = |problem, text| Error {
            line: n,
            problem,
            text,
        };
        let line = without_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if let Some(inner) = line.strip_prefix('[') {
            let Some(name) = inner.strip_suffix(']') else {
                return Err(err(Problem::NotKeyValue, ""));
            };
            let name = name.trim();
            if name != "app" {
                return Err(err(Problem::UnknownTable, name));
            }
            if seen_app {
                return Err(err(Problem::Repeated, "[app]"));
            }
            seen_app = true;
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(err(Problem::NotKeyValue, ""));
        };
        let (key, value) = (key.trim(), value.trim());
        if key.is_empty()
            || !key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Err(err(Problem::NotKeyValue, ""));
        }
        if !seen_app {
            return Err(err(Problem::OutsideApp, key));
        }
        let Some(k) = KEYS.iter().position(|&known| known == key) else {
            return Err(err(Problem::UnknownKey, key));
        };
        if values[k].is_some() {
            return Err(err(Problem::Repeated, key));
        }
        values[k] = Some((n, value));
    }
    if !seen_app {
        return Err(Error {
            line: 0,
            problem: Problem::NoApp,
            text: "",
        });
    }
    let get = |k: usize| -> Result<Option<(usize, &str)>, Error<'_>> {
        match values[k] {
            None => Ok(None),
            Some((n, v)) => match quoted(v) {
                Some(t) => Ok(Some((n, t))),
                None => Err(Error {
                    line: n,
                    problem: Problem::NotText,
                    text: KEYS[k],
                }),
            },
        }
    };
    let need = |k: usize| -> Result<(usize, &str), Error<'_>> {
        get(k)?.ok_or(Error {
            line: 0,
            problem: Problem::Missing,
            text: KEYS[k],
        })
    };
    let (n, id) = need(0)?;
    if id.len() > MAX_ID {
        return Err(Error {
            line: n,
            problem: Problem::TooLong,
            text: "id",
        });
    }
    if !valid_id(id) {
        return Err(Error {
            line: n,
            problem: Problem::BadId,
            text: id,
        });
    }
    let name = checked_name(need(1)?, "name")?;
    let name_ar = match get(2)? {
        Some(v) => checked_name(v, "name_ar")?,
        None => name,
    };
    let (n, version) = need(3)?;
    if !valid_version(version) {
        return Err(Error {
            line: n,
            problem: Problem::BadVersion,
            text: version,
        });
    }
    let developer = checked_name(need(4)?, "developer")?;
    if let Some((n, v)) = values[5] {
        let Some(list) = v.strip_prefix('[').and_then(|v| v.strip_suffix(']')) else {
            return Err(Error {
                line: n,
                problem: Problem::NotList,
                text: "permissions",
            });
        };
        for item in list.split(',').map(str::trim) {
            if item.is_empty() {
                continue; // `[]`, or a comma at the end
            }
            let Some(p) = quoted(item) else {
                return Err(Error {
                    line: n,
                    problem: Problem::NotList,
                    text: "permissions",
                });
            };
            // No permission is known yet: the app's own window needs none.
            return Err(Error {
                line: n,
                problem: Problem::UnknownPermission,
                text: p,
            });
        }
    }
    let kind = match get(6)? {
        None | Some((_, "app")) => Kind::App,
        Some((_, "display-driver")) => Kind::DisplayDriver,
        Some((_, "audio-service")) => Kind::AudioService,
        Some((n, k)) => {
            return Err(Error {
                line: n,
                problem: Problem::BadKind,
                text: k,
            });
        }
    };
    let mut devices = [(0u16, 0u16); MAX_DEVICES];
    let mut n_devices = 0;
    if let Some((n, v)) = values[7] {
        let bad = |text| Error {
            line: n,
            problem: Problem::BadDevice,
            text,
        };
        let Some(list) = v.strip_prefix('[').and_then(|v| v.strip_suffix(']')) else {
            return Err(Error {
                line: n,
                problem: Problem::NotList,
                text: "devices",
            });
        };
        for item in list.split(',').map(str::trim).filter(|i| !i.is_empty()) {
            let d = quoted(item).ok_or(Error {
                line: n,
                problem: Problem::NotList,
                text: "devices",
            })?;
            let id = parse_device(d).ok_or(bad(d))?;
            if n_devices == MAX_DEVICES {
                return Err(bad(d));
            }
            devices[n_devices] = id;
            n_devices += 1;
        }
    }
    if (kind == Kind::DisplayDriver) != (n_devices > 0) {
        return Err(Error {
            line: values[7].map_or(0, |(n, _)| n),
            problem: Problem::DevicesKind,
            text: "devices",
        });
    }
    let mut opens = [""; MAX_OPENS];
    let mut n_opens = 0;
    if let Some((n, v)) = values[8] {
        let err = |problem, text| Error {
            line: n,
            problem,
            text,
        };
        let list = v.strip_prefix('[').and_then(|v| v.strip_suffix(']'));
        let list = list.ok_or(err(Problem::NotList, "opens"))?;
        for item in list.split(',').map(str::trim).filter(|i| !i.is_empty()) {
            let e = quoted(item).ok_or(err(Problem::NotList, "opens"))?;
            if !valid_extension(e) || n_opens == MAX_OPENS {
                return Err(err(Problem::BadExtension, e));
            }
            opens[n_opens] = e;
            n_opens += 1;
        }
        if kind != Kind::App {
            return Err(err(Problem::OpensKind, "opens"));
        }
    }
    Ok(Manifest {
        id,
        name,
        name_ar,
        version,
        developer,
        kind,
        devices,
        n_devices,
        opens,
        n_opens,
    })
}

/// Is `e` the end of a file's name that an app may say it opens?
pub fn valid_extension(e: &str) -> bool {
    (1..=8).contains(&e.len())
        && e.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && !NOT_OPENED.contains(&e)
}

/// `"1234:1111"`: vendor and device, four hexadecimal digits each.
pub fn parse_device(d: &str) -> Option<(u16, u16)> {
    let (v, dev) = d.split_once(':')?;
    let hex = |s: &str| {
        (s.len() == 4 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| u16::from_str_radix(s, 16).ok())
            .flatten()
    };
    Some((hex(v)?, hex(dev)?))
}

/// The line up to a `#` that is not inside a text.
fn without_comment(line: &str) -> &str {
    let mut inside = false;
    for (i, c) in line.char_indices() {
        match c {
            '"' => inside = !inside,
            '#' if !inside => return &line[..i],
            _ => {}
        }
    }
    line
}

/// The text inside `"..."`, if `v` is one and holds no `"` or `\`.
fn quoted(v: &str) -> Option<&str> {
    let t = v.strip_prefix('"')?.strip_suffix('"')?;
    (!t.contains(['"', '\\'])).then_some(t)
}

fn checked_name<'a>((n, v): (usize, &'a str), key: &'a str) -> Result<&'a str, Error<'a>> {
    let problem = if v.trim().is_empty() || v.chars().any(char::is_control) {
        Problem::BadName
    } else if v.chars().count() > MAX_NAME {
        Problem::TooLong
    } else {
        return Ok(v);
    };
    Err(Error {
        line: n,
        problem,
        text: key,
    })
}

/// Is `id` like `org.example.app` (see [`Manifest::id`])?
pub fn valid_id(id: &str) -> bool {
    let mut parts = 0;
    for part in id.split('.') {
        let mut b = part.bytes();
        if !b.next().is_some_and(|c| c.is_ascii_lowercase()) {
            return false;
        }
        if !b.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_' || c == b'-') {
            return false;
        }
        parts += 1;
    }
    parts >= 2 && id.len() <= MAX_ID
}

/// Is `v` like `1.0.0`: three numbers of at most 9 digits?
pub fn valid_version(v: &str) -> bool {
    let mut parts = 0;
    for part in v.split('.') {
        if part.is_empty() || part.len() > 9 || !part.bytes().all(|c| c.is_ascii_digit()) {
            return false;
        }
        parts += 1;
    }
    parts == 3
}
