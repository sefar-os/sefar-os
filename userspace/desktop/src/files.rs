// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Files, as drawn in docs/design/liquid-glass ("files" and "small"):
//! a toolbar (back, forward, home, a path clicked part by part,
//! New folder, Sort, Search), the places with the disk's storage under
//! them, a grid of coloured folders and file icons or a list, and a status
//! bar. Deleting in the home moves to the Trash (`<home>/.trash`, in the
//! freedesktop.org layout: `files` and `info`), from where things are
//! restored; elsewhere deleting is for good and asked first. Kept from
//! before: the panel that says who may use the selected file, and what
//! agents may do to it.

use crate::documents::Tool;
use crate::filejob::{Ask, What, items};
use crate::page::{self, Page};
use crate::panes::{self, Kind as Glass};
use crate::theme::*;
use crate::{Bar, Hit, thumbs};
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use gui::{Canvas, Rect, Sign, Style, fit, label_width, rgb};
use libsefar as os;
use os::tree::{free_name, is_dir, name_of};
pub use os::tree::{join, remove_all};

pub struct Entry {
    pub dir: bool,
    pub name: String,
    pub owner: u32,
    pub mode: u16,
    /// Bytes (files only).
    pub size: u64,
    /// In the Trash: where it was, and when it was deleted.
    pub was: Option<(String, String)>,
}

/// Where typing goes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Field {
    None,
    Search,
    /// The name of a new folder (typed before it is made).
    NewFolder,
    /// A new name for the selected item.
    Rename,
    /// The name to save a program's text under.
    SaveAs,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    Name,
    Size,
    Kind,
}

pub struct Files {
    pub path: String,
    /// Everything in the folder but hidden (dot) names, folders first.
    pub entries: Vec<Entry>,
    /// The items selected, in the order they were: places in `entries`.
    picks: Vec<usize>,
    /// Where a frame is being dragged over the items.
    pub band: Option<Rect>,
    /// Something that may take long, for the desktop to start (filejob.rs).
    pub ask: Option<Ask>,
    /// "Delete …?" is being asked about the selected items.
    pub confirm: bool,
    /// "Empty the Trash?" is being asked.
    pub emptying: bool,
    /// The result of the last action, shown in the status bar.
    pub note: String,
    /// The note is news (moved to the Trash…), not an error.
    pub good: bool,
    back: Vec<String>,
    fwd: Vec<String>,
    pub grid: bool,
    sort: Sort,
    pub search: gui::Field,
    /// The name being typed: a new folder's, or a new name.
    pub name: gui::Field,
    pub field: Field,
    /// In a narrow window the details panel covers the items, so it opens
    /// with its button only (not under the pointer, between the two clicks
    /// of a double click).
    details: bool,
    /// A file to open, and with what; the desktop takes it after a click.
    pub open: Option<(Tool, String)>,
    /// It is here to choose a file for a program, or a place for one.
    choose: Option<Choose>,
    /// What was chosen; the desktop takes it, and closes the window.
    pub chosen: Option<Chosen>,
    /// A .sr file being installed: its window, for the desktop to show.
    pub install: Option<alloc::boxed::Box<crate::pkginstall::PkgInstall>>,
    /// An .update file opened: the system's next version.
    pub update: Option<String>,
}

struct Choose {
    client: u32,
    /// A place to save in, under this name.
    save: Option<gui::Field>,
    kinds: Kinds,
    /// The extension of the name offered.
    end: Option<String>,
    /// There is such a file: "Replace it?" is being asked.
    replace: bool,
}

/// The files a program can be given.
#[derive(Clone, PartialEq, Eq)]
pub enum Kinds {
    Any,
    Pictures,
    /// Those with one of these extensions (never none).
    Only(Vec<String>),
}

impl Kinds {
    fn has(&self, name: &str) -> bool {
        match self {
            Kinds::Any => true,
            Kinds::Pictures => is_picture(name),
            Kinds::Only(e) => e.contains(&ext(name)),
        }
    }
}

pub enum Chosen {
    File(String),
    Nothing,
}

// Click codes.
const C_PLACE: u32 = 1000;
const C_CRUMB: u32 = 3000;
/// Copy what is selected to a USB drive: the drive by number.
const C_SEND: u32 = 5000;
const C_SEND_END: u32 = 5100;
/// Open it with one of the things that open this kind of file, by place.
const C_WITH: u32 = 5200;
const C_WITH_END: u32 = 5206;
/// The items, above every other code: a folder may hold any number.
const C_ROW: u32 = 1 << 24;
/// The tick of an item: selects it beside the others, or no more.
const C_TICK: u32 = 1 << 25;
const C_DELETE: u32 = 4000;
const C_YES: u32 = 4001;
const C_NO: u32 = 4002;
const C_BACK: u32 = 4010;
const C_FWD: u32 = 4011;
const C_RELOAD: u32 = 4012;
const C_HOME: u32 = 4013;
const C_NEWDIR: u32 = 4014;
const C_SORT: u32 = 4015;
const C_SEARCH: u32 = 4016;
const C_GRID: u32 = 4017;
const C_LIST: u32 = 4018;
/// A click inside the new folder's name field (it keeps the field).
const C_FIELD: u32 = 4019;
const C_CANCEL: u32 = 4020;
/// A click on no item: nothing selected any more.
const C_EMPTY: u32 = 4021;
/// The details button of a narrow window.
const C_INFO: u32 = 4022;
const C_RENAME: u32 = 4023;
const C_RESTORE: u32 = 4024;
const C_EMPTY_TRASH: u32 = 4025;
const C_OPEN: u32 = 4026;
const C_COPY: u32 = 4027;
const C_CUT: u32 = 4028;
const C_PASTE: u32 = 4029;
const C_CHOOSE: u32 = 4030;
const C_CHOOSE_NO: u32 = 4031;
const C_ALL: u32 = 4032;

/// The foot of a window that chooses a file.
const CHOOSE_H: i32 = 56;

/// The columns at the sides (docs/design/liquid-glass/src/style.css).
const SIDE_W: i32 = 196;
const INFO_W: i32 = 204;
/// A cell of the grid is this wide at least, and this high.
const CELL_W: i32 = 160;
const CELL_H: i32 = 158;
const ROW_H: i32 = 46;
/// How full the disk is, at the foot of the places.
const STORE_H: i32 = 40;

/// The folders made in the home the first time the desktop starts there:
/// (name on disk, English, Arabic, glyph).
pub const FOLDERS: [(&str, &str, &str, Glyph); 7] = [
    ("Desktop", "Desktop", "سطح المكتب", Glyph::Desktop),
    ("Documents", "Documents", "المستندات", Glyph::Documents),
    ("Downloads", "Downloads", "التنزيلات", Glyph::Downloads),
    ("Music", "Music", "الموسيقى", Glyph::Music),
    ("Pictures", "Pictures", "الصور", Glyph::Pictures),
    ("Videos", "Videos", "الفيديو", Glyph::Videos),
    ("Projects", "Projects", "المشاريع", Glyph::Projects),
];

/// The marker left in a home once its folders were made, so that a folder
/// the person deletes does not come back.
const MADE: &str = ".sefar-folders";
/// The same marker in homes made before 0.80 (old name).
const OLD_MADE: &str = ".miux-folders"; // old name

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Glyph {
    Home,
    Desktop,
    Documents,
    Downloads,
    Music,
    Pictures,
    Videos,
    Projects,
    Agents,
    Temporary,
    Disk,
    System,
    Usb,
    Trash,
}

pub struct Place {
    pub name: String,
    pub path: String,
    pub glyph: Glyph,
    /// 0 places, 1 where agents may write, 2 drives.
    pub group: u8,
}

/// What `refresh` reads once a second instead of on every redraw (Files
/// draws often): the home, which of its folders exist, the drives in /media.
struct Cache {
    home: String,
    have: [bool; 7],
    media: Vec<String>,
    users: Vec<os::users::User>,
    /// Bytes in all and free on the home's disk.
    space: Option<(u64, u64)>,
}

static CACHE: os::thread::Mutex<Option<Cache>> = os::thread::Mutex::new(None);

/// The last click on an item: (time in ms, item), for double clicks.
static LAST_CLICK: os::thread::Mutex<(u64, usize)> = os::thread::Mutex::new((0, usize::MAX));

/// What was copied or cut, for Paste in any Files window: (paths, cut).
static CLIP: os::thread::Mutex<Option<(Vec<String>, bool)>> = os::thread::Mutex::new(None);
/// The paths just copied, a line each, until the windows' clipboard has it too.
static COPIED: os::thread::Mutex<Option<String>> = os::thread::Mutex::new(None);

pub fn take_copied() -> Option<String> {
    COPIED.lock().take()
}

/// The picture on the windows' clipboard, to paste as a file.
static PICTURE: os::thread::Mutex<Option<Arc<[u8]>>> = os::thread::Mutex::new(None);

pub fn set_picture(png: Option<&Arc<[u8]>>) {
    *PICTURE.lock() = png.cloned();
}

/// Something else was copied since: there is one clipboard.
pub fn forget_copied() {
    *CLIP.lock() = None;
    *PICTURE.lock() = None;
}

/// Agents' user ids start here (`FIRST_UID` in the kernel's `agents.rs`);
/// people's are below it.
const FIRST_AGENT_UID: u32 = 100_000;

/// The person's home: the first account's, else /disk (no account yet).
/// Who logged in (on an installed system): Files is theirs. None on the
/// USB drive, where the first account's home is used as before.
static PERSON: os::thread::Mutex<Option<String>> = os::thread::Mutex::new(None);

/// Files now belongs to `name` (after login; None after logout).
pub fn set_person(name: Option<&str>) {
    *PERSON.lock() = name.map(String::from);
    *CACHE.lock() = None;
}

fn home_of(users: &[os::users::User]) -> String {
    let person = PERSON.lock().clone();
    let user = match &person {
        Some(p) => users.iter().find(|u| &u.name == p),
        None => users.iter().find(|u| u.uid != 0),
    };
    user.filter(|u| u.uid != 0)
        .map_or(String::from("/disk"), |u| u.home.clone())
}

fn find_home() -> String {
    home_of(&os::users::users())
}

pub fn refresh() {
    let users = os::users::users();
    let home = home_of(&users);
    let mut have = [false; 7];
    for (n, f) in FOLDERS.iter().enumerate() {
        have[n] = is_dir(&join(&home, f.0));
    }
    let media = os::readdir("/media")
        .unwrap_or_default()
        .into_iter()
        .map(|(_, n)| n)
        .collect();
    let space = os::disk_space(&home).ok();
    *CACHE.lock() = Some(Cache {
        home,
        have,
        media,
        users,
        space,
    });
}

/// Bytes in all and free on the home's disk (as of the last `refresh`).
fn storage() -> Option<(u64, u64)> {
    CACHE.lock().as_ref().and_then(|c| c.space)
}

/// The home's trash, and its two folders: the things, and where each was.
fn trash_dir() -> String {
    join(&home(), ".trash")
}

fn trash_files() -> String {
    join(&trash_dir(), "files")
}

fn trash_info(name: &str) -> String {
    join(&join(&trash_dir(), "info"), &format!("{}.trashinfo", name))
}

/// Is `path` inside the home (and not the trash or in it, nor a secret)?
/// Deleting such a thing moves it to the trash; deleting anything else is
/// for good. (A secret in the trash would no longer be hidden from agents.)
fn goes_to_trash(path: &str, home: &str) -> bool {
    let t = join(home, ".trash");
    path.starts_with(&format!("{}/", home))
        && path != t
        && !path.starts_with(&format!("{}/", t))
        && !secret(path)
}

/// In the secrets folder, hidden from agents: Files neither copies nor
/// moves anything out of it, nor pastes into it (a copy elsewhere would be
/// open to them).
fn secret(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    p == "/disk/secrets" || p.starts_with("/disk/secrets/")
}

/// The system's own files on the disk, the folders at the top of the
/// system (`/bin`, `/disk`, `/tmp`…), and every account's home with the
/// folders above it (`/data/users`): Files neither deletes, renames nor
/// moves them. (The kernel refuses most of them to anyone but root; the
/// desktop may run as root.)
fn protected(path: &str, home: &str) -> bool {
    // On the disk, names are the same in any case.
    let p = path.to_ascii_lowercase();
    let holds = |h: &str| {
        let h = h.to_ascii_lowercase();
        p == h || h.starts_with(&format!("{}/", p))
    };
    if holds(home)
        || CACHE
            .lock()
            .as_ref()
            .is_some_and(|c| c.users.iter().any(|u| holds(&u.home)))
    {
        return true;
    }
    const SYSTEM: [&str; 9] = [
        "perms",
        "passwd",
        "shadow",
        "agents.db",
        "system.cfg",
        "audit.log",
        "secrets",
        "agents",
        ".trash",
    ];
    path.rfind('/') == Some(0)
        || path
            .strip_prefix("/disk/")
            .is_some_and(|n| SYSTEM.iter().any(|s| s.eq_ignore_ascii_case(n)))
}

/// A path as the trash's info files keep it: bytes other than letters,
/// digits and `/-_.~` as `%XX` (the freedesktop.org format).
fn escape(p: &str) -> String {
    let mut out = String::new();
    for b in p.bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

fn unescape(p: &str) -> String {
    let b = p.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let hex = b
            .get(i + 1..i + 3)
            .and_then(|h| core::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match hex {
            Some(v) if b[i] == b'%' => {
                out.push(v);
                i += 3;
            }
            _ => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Where a thing in the trash was, and when it was deleted (from its info
/// file).
fn trash_origin(name: &str) -> Option<(String, String)> {
    let text = os::users::read_file(&trash_info(name))?;
    let path = text.lines().find_map(|l| l.strip_prefix("Path="))?;
    let when = text
        .lines()
        .find_map(|l| l.strip_prefix("DeletionDate="))
        .unwrap_or("");
    // 2026-12-11T10:30:00 is shown as 2026-12-11 10:30.
    let when: String = when
        .chars()
        .take(16)
        .map(|c| if c == 'T' { ' ' } else { c })
        .collect();
    Some((unescape(path), when))
}

/// Move `full` to the trash. Its info file is written first (where it was,
/// when), then it moves, as the freedesktop.org trash does: a crash leaves
/// at worst an info file without its thing. Nothing is deleted if this
/// fails.
fn move_to_trash(full: &str, name: &str) -> os::Result<()> {
    let (dir, files) = (trash_dir(), trash_files());
    let info = join(&dir, "info");
    for d in [&dir, &files, &info] {
        if !is_dir(d) {
            os::mkdir(d)?;
        }
    }
    let unique = free_name(&files, name, |n| os::stat(&trash_info(n)).is_ok());
    let note = trash_info(&unique);
    let (y, mo, d, h, mi, sec) = os::local_time();
    os::users::write_file(
        &note,
        &format!(
            "[Trash Info]\nPath={}\nDeletionDate={:04}-{:02}-{:02}T{:02}:{:02}:{:02}\n",
            escape(full),
            y,
            mo,
            d,
            h,
            mi,
            sec
        ),
    )?;
    os::rename(full, &join(&files, &unique)).inspect_err(|_| {
        let _ = os::unlink(&note);
    })
}

/// Save a picture (`name` before ".png") in the Pictures folder, under a
/// name that is free there. Returns its path.
pub fn save_picture(name: &str, png: &[u8]) -> os::Result<String> {
    let dir = join(&home(), "Pictures");
    if !is_dir(&dir) {
        os::mkdir(&dir)?;
    }
    save_png(&dir, name, png)
}

fn save_png(dir: &str, name: &str, png: &[u8]) -> os::Result<String> {
    let path = join(dir, &free_name(dir, &format!("{name}.png"), |_| false));
    crate::documents::write_over(&path, png)?;
    Ok(path)
}

/// Delete one file: to the trash, when it is in the home.
pub fn discard(path: &str) -> os::Result<()> {
    let name = path.rsplit('/').next().unwrap_or(path);
    if goes_to_trash(path, &home()) {
        move_to_trash(path, name)
    } else {
        os::unlink(path)
    }
}

/// `"name"`: straight quotes in both languages (the interface font has
/// neither curly quotes nor « »).
fn quoted(name: &str) -> String {
    format!("\"{}\"", name)
}

/// Make `dir` and the folders above it that are missing.
fn make_dirs(dir: &str) -> bool {
    if is_dir(dir) {
        return true;
    }
    let Some(i) = dir.rfind('/') else {
        return false;
    };
    make_dirs(if i == 0 { "/" } else { &dir[..i] }) && os::mkdir(dir).is_ok()
}

/// Make the home's folders (Desktop, Documents…) the first time; never
/// again once the marker is there, so deleted ones stay deleted.
pub fn make_folders() {
    let home = find_home();
    let mark = join(&home, MADE);
    if os::stat(&mark).is_ok() || os::stat(&join(&home, OLD_MADE)).is_ok() || !is_dir(&home) {
        return;
    }
    for f in FOLDERS {
        let p = join(&home, f.0);
        if os::stat(&p).is_err() {
            let _ = os::mkdir(&p);
        }
    }
    let _ = os::users::write_file(&mark, "Folders made by the desktop.\n");
    refresh();
}

pub fn home() -> String {
    CACHE
        .lock()
        .as_ref()
        .map_or_else(find_home, |c| c.home.clone())
}

/// The places of the side bar and of the top bar's Places menu.
pub fn places(l: Lang) -> Vec<Place> {
    let (home, have, media) = match CACHE.lock().as_ref() {
        Some(c) => (c.home.clone(), c.have, c.media.clone()),
        None => (find_home(), [false; 7], Vec::new()),
    };
    let place = |name: &str, path: String, glyph, group| Place {
        name: name.into(),
        path,
        glyph,
        group,
    };
    let mut v = alloc::vec![place(
        tr(l, "Home", "الرئيسية"),
        home.clone(),
        Glyph::Home,
        0
    )];
    for (n, (dir, en, ar, g)) in FOLDERS.iter().enumerate() {
        if have[n] {
            v.push(place(tr(l, en, ar), join(&home, dir), *g, 0));
        }
    }
    v.push(place(
        tr(l, "Trash", "المهملات"),
        join(&join(&home, ".trash"), "files"),
        Glyph::Trash,
        0,
    ));
    // Where agents may write (the assistant's policy): theirs, and /tmp.
    v.push(place(
        tr(l, "Assistant files", "مساحة الوكيل"),
        "/disk/agents/assistant".into(),
        Glyph::Agents,
        1,
    ));
    v.push(place(
        tr(l, "Temporary", "مؤقت"),
        "/tmp".into(),
        Glyph::Temporary,
        1,
    ));
    if home != "/disk" {
        v.push(place(
            tr(l, "Disk", "القرص"),
            "/disk".into(),
            Glyph::Disk,
            2,
        ));
    }
    v.push(place(
        tr(l, "System", "النظام"),
        "/".into(),
        Glyph::System,
        2,
    ));
    for name in media {
        v.push(Place {
            name: format!("USB · {}", name),
            path: format!("/media/{}", name),
            glyph: Glyph::Usb,
            group: 2,
        });
    }
    v
}

/// The extension, lower case ("" if none).
pub fn ext(name: &str) -> String {
    match name.rfind('.') {
        Some(i) if i > 0 => name[i + 1..].to_ascii_lowercase(),
        _ => String::new(),
    }
}

/// What a file is, for its icon and for what a double click does.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Source code: the badge's letters and colour.
    Code(&'static str, u32),
    Text,
    Markdown,
    Json,
    Image,
    Archive,
    /// A build file (Makefile…) or a program.
    Gear,
    Disc,
    /// A Sefar OS app package.
    Sefar,
    Other,
}

fn kind_of(name: &str) -> Kind {
    let e = ext(name);
    match e.as_str() {
        "c" => Kind::Code("C", rgb(0x2f, 0x7c, 0xe0)),
        "h" | "hpp" => Kind::Code("H", rgb(0x6a, 0x5a, 0xe0)),
        "cpp" | "cc" => Kind::Code("C++", rgb(0x2f, 0x7c, 0xe0)),
        "rs" => Kind::Code("RS", rgb(0xde, 0x6a, 0x2a)),
        "py" => Kind::Code("PY", rgb(0x2f, 0x9a, 0xd0)),
        "js" | "mjs" => Kind::Code("JS", rgb(0xd8, 0xb0, 0x20)),
        "ts" => Kind::Code("TS", rgb(0x2f, 0x7c, 0xe0)),
        "sh" | "bash" => Kind::Code("SH", rgb(0x3c, 0xa0, 0x5a)),
        "asm" | "s" => Kind::Code("ASM", rgb(0x70, 0x7c, 0x8c)),
        "lua" => Kind::Code("LUA", rgb(0x3a, 0x4a, 0xc0)),
        "go" => Kind::Code("GO", rgb(0x2a, 0xa8, 0xc8)),
        "html" | "htm" | "css" | "xml" => Kind::Code("</>", rgb(0xe0, 0x5a, 0x3a)),
        "md" => Kind::Markdown,
        "json" => Kind::Json,
        "txt" | "log" | "cfg" | "conf" | "ini" | "toml" | "yml" | "yaml" | "csv" => Kind::Text,
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "ppm" | "webp" | "svg" | "ico" => Kind::Image,
        "tar" | "gz" | "tgz" | "xz" | "zst" | "zip" | "bz2" | "deb" | "7z" => Kind::Archive,
        "iso" | "img" => Kind::Disc,
        "sr" | "miux" | "update" => Kind::Sefar, // .miux: app files before 0.80 (old name)
        "mk" | "elf" | "bin" | "so" | "o" => Kind::Gear,
        _ if name == "Makefile" || name == "Dockerfile" => Kind::Gear,
        _ => Kind::Other,
    }
}

/// A picture the viewer reads.
pub fn is_picture(name: &str) -> bool {
    matches!(ext(name).as_str(), "png" | "jpg" | "jpeg" | "bmp")
}

/// Whether a file can be opened in the text editor: by its kind, or (no
/// known extension) by its first bytes: no NUL, not a program.
fn opens_as_text(path: &str, name: &str) -> bool {
    match kind_of(name) {
        Kind::Code(..) | Kind::Text | Kind::Markdown | Kind::Json => return true,
        Kind::Other => {}
        _ => return name == "Makefile" || name == "Dockerfile",
    }
    let Ok(fd) = os::open(path, os::o::READ) else {
        return false;
    };
    let mut buf = [0u8; 512];
    let n = os::read(fd, &mut buf).unwrap_or(0);
    let _ = os::close(fd);
    let b = &buf[..n];
    let utf8 = core::str::from_utf8(b).map_or_else(|e| e.error_len().is_none(), |_| true);
    n == 0 || (!b.starts_with(b"\x7fELF") && !b.contains(&0) && utf8)
}

/// "1.2 MB".
pub fn size_text(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n * 10;
    let mut u = 0;
    while v >= 10240 && u + 1 < UNITS.len() {
        v /= 1024;
        u += 1;
    }
    if u == 0 {
        format!("{} B", n)
    } else if v < 100 {
        format!("{}.{} {}", v / 10, v % 10, UNITS[u])
    } else {
        format!("{} {}", v / 10, UNITS[u])
    }
}

impl Files {
    pub fn new() -> Files {
        let mut f = Files {
            path: home(),
            entries: Vec::new(),
            picks: Vec::new(),
            band: None,
            ask: None,
            confirm: false,
            emptying: false,
            note: String::new(),
            good: false,
            back: Vec::new(),
            fwd: Vec::new(),
            grid: true,
            sort: Sort::Name,
            search: gui::Field::default(),
            name: gui::Field::default(),
            field: Field::None,
            details: false,
            open: None,
            choose: None,
            chosen: None,
            install: None,
            update: None,
        };
        f.refresh();
        f
    }

    /// To choose a file for the program `client`, or a place for its text
    /// (`save`: the name to offer), starting in `dir`.
    pub fn choosing(client: u32, save: Option<String>, kinds: Kinds, dir: Option<&str>) -> Files {
        let mut f = Files::new();
        let known = |name: &str| {
            let p = join(&f.path, name);
            is_dir(&p).then_some(p)
        };
        let pictures = kinds == Kinds::Pictures;
        let first = if pictures { "Pictures" } else { "Documents" };
        let path = dir.map(String::from).or_else(|| known(first));
        f.path = path.unwrap_or_else(|| f.path.clone());
        f.field = if save.is_some() {
            Field::SaveAs
        } else {
            Field::None
        };
        let end = save.as_deref().map(ext).filter(|e| !e.is_empty());
        f.choose = Some(Choose {
            client,
            end,
            save: save.map(|name| {
                // The program's own words: a name, never a path.
                let name = name
                    .rsplit('/')
                    .next()
                    .unwrap_or("")
                    .trim_start_matches('.');
                let mut n = gui::Field::new(name);
                // The part before the extension, to type another over it.
                n.place(0, false);
                n.place(name.rfind('.').unwrap_or(name.len()), true);
                n
            }),
            kinds,
            replace: false,
        });
        f.grid = false;
        f.refresh();
        f
    }

    /// Is it here to choose a file for this program?
    pub fn asks_for(&self, client: u32) -> bool {
        self.choose.as_ref().is_some_and(|c| c.client == client)
    }

    /// The program it chooses a file for.
    pub fn chooses(&self) -> Option<u32> {
        self.choose.as_ref().map(|c| c.client)
    }

    /// The title of its window, when it is not simply Files.
    pub fn title(&self, l: Lang) -> Option<&'static str> {
        let c = self.choose.as_ref()?;
        Some(match (&c.save, c.kinds == Kinds::Pictures) {
            (Some(_), _) => tr(l, "Save as", "حفظ باسم"),
            (None, true) => tr(l, "Open a picture", "فتح صورة"),
            (None, false) => tr(l, "Open a file", "فتح ملف"),
        })
    }

    /// The name being typed: of a folder, or of the file to save.
    pub fn name_field(&mut self) -> &mut gui::Field {
        match &mut self.choose {
            Some(Choose { save: Some(n), .. }) if self.field == Field::SaveAs => n,
            _ => &mut self.name,
        }
    }

    /// The name to save under was clicked.
    pub fn enter_name(&mut self) {
        if self.choose.as_ref().is_some_and(|c| c.save.is_some())
            && !matches!(self.field, Field::NewFolder | Field::Rename)
        {
            self.field = Field::SaveAs;
        }
    }

    /// The main button of a choosing window (or Enter).
    fn finish_choosing(&mut self, l: Lang) {
        let trash = self.in_trash();
        let Some(c) = &mut self.choose else { return };
        let Some(name) = &c.save else {
            if let Some(i) = self.one() {
                self.open_entry(i, l);
            }
            return;
        };
        let mut name = String::from(name.text().trim());
        // A program that knows its own kinds of file saves none without
        // one, or it could not be opened again.
        if let Kinds::Only(kinds) = &c.kinds
            && !name.is_empty()
            && !c.kinds.has(&name)
        {
            name = format!("{name}.{}", c.end.as_ref().unwrap_or(&kinds[0]));
        }
        let full = join(&self.path, &name);
        let kind = os::stat(&full).map(|s| s.kind);
        self.note = if name.is_empty() || name.starts_with('.') || name.contains('/') {
            tr(l, "Type a name for the file.", "اكتب اسمًا للملف.").into()
        } else if trash || protected(&full, &home()) {
            tr(l, "It cannot be saved here.", "لا يمكن الحفظ هنا.").into()
        } else if kind == Ok(2) {
            tr(l, "A folder has this name.", "يوجد مجلد بهذا الاسم.").into()
        } else if kind.is_ok() && !c.replace {
            c.replace = true;
            return;
        } else {
            self.chosen = Some(Chosen::File(full));
            return;
        };
    }

    /// Show the folder `to` (a place, a part of the path, a folder opened).
    pub fn go(&mut self, to: String) {
        if to != self.path {
            let from = core::mem::replace(&mut self.path, to);
            self.back.push(from);
            self.fwd.clear();
        }
        self.search.clear();
        self.field = Field::None;
        self.refresh();
    }

    pub(crate) fn review_trash(&mut self) {
        self.go(trash_files());
        self.emptying = !self.entries.is_empty();
    }
    pub fn refresh(&mut self) {
        self.details = false;
        let trash = self.in_trash();
        let kinds = self.choose.as_ref().map_or(Kinds::Any, |c| c.kinds.clone());
        let mut names = os::readdir(&self.path).unwrap_or_default();
        if crate::documents::mend(&self.path, &names) {
            names = os::readdir(&self.path).unwrap_or_default();
        }
        let mut list: Vec<Entry> = names
            .into_iter()
            .filter(|(_, n)| !n.starts_with('.'))
            .filter(|(k, n)| *k == 'd' || kinds.has(n))
            .map(|(k, name)| {
                let full = join(&self.path, &name);
                let (owner, mode) = os::perm(&full).unwrap_or((0, 0o644));
                let dir = k == 'd';
                let size = if dir {
                    0
                } else {
                    os::stat(&full).map_or(0, |s| s.size)
                };
                let was = if trash { trash_origin(&name) } else { None };
                Entry {
                    dir,
                    name,
                    owner,
                    mode,
                    size,
                    was,
                }
            })
            .collect();
        self.order(&mut list);
        self.entries = list;
        self.picks.clear();
        self.confirm = false;
        self.emptying = false;
    }

    /// The item selected, when it is the only one.
    fn one(&self) -> Option<usize> {
        match self.picks[..] {
            [i] if i < self.entries.len() => Some(i),
            _ => None,
        }
    }

    /// Select this item and no other (None: nothing).
    fn pick(&mut self, i: Option<usize>) {
        self.picks = i.into_iter().collect();
    }

    fn pick_names(&mut self, names: &[String]) {
        let at = |n: &String| self.entries.iter().position(|e| &e.name == n);
        self.picks = names.iter().filter_map(at).collect();
    }

    fn picked_names(&self) -> Vec<String> {
        let name = |i: &usize| self.entries.get(*i).map(|e| e.name.clone());
        self.picks.iter().filter_map(name).collect()
    }

    /// Everything shown (what the search finds, not what it hides).
    fn pick_all(&mut self) {
        if self.choose.is_none() {
            self.picks = self.shown();
        }
    }

    /// May several be selected here? (Not where one file is chosen.)
    pub fn several(&self) -> bool {
        self.choose.is_none() && !self.confirm && !self.emptying
    }

    /// A click of this code is on an item: which.
    pub fn row_of(code: u32) -> Option<usize> {
        (C_ROW..C_TICK)
            .contains(&code)
            .then_some((code - C_ROW) as usize)
    }

    /// The code of the item whose tick this is (to draw both together).
    pub fn tick_row(code: u32) -> Option<u32> {
        (C_TICK..C_TICK << 1)
            .contains(&code)
            .then_some(code - C_TICK + C_ROW)
    }

    /// Is this the space between the items?
    pub fn between(code: u32) -> bool {
        code == C_EMPTY
    }

    /// The frame dragged over the items holds these.
    pub fn band_over(&mut self, mut over: Vec<usize>) {
        over.sort_unstable();
        over.dedup();
        over.retain(|i| *i < self.entries.len());
        self.picks = over;
    }

    /// Read the folder again, with the same things selected and the same
    /// question asked: something else changed it.
    pub fn refresh_keeping(&mut self) {
        let names = self.picked_names();
        let was = (self.confirm, self.emptying, self.details);
        self.refresh();
        self.pick_names(&names);
        self.confirm = was.0 && self.picks.len() == names.len();
        self.emptying = was.1 && !self.entries.is_empty();
        self.details = was.2 && self.one().is_some();
    }

    /// Does this window show a folder that a job wrote into, or took from?
    pub fn shows(&self, dest: &str, sources: &[String]) -> bool {
        self.path == dest
            || sources
                .iter()
                .any(|p| p.rsplit_once('/').is_some_and(|(d, _)| d == self.path))
    }

    /// What this window asked for is over: show what is new.
    pub fn job_done(&mut self, ask: &Ask, made: &[String], note: String, good: bool) {
        if self.path == ask.dest && !made.is_empty() {
            self.pick_names(made);
        }
        self.note = note;
        self.good = good;
    }

    /// Is the folder shown the trash itself (where things are restored)?
    fn in_trash(&self) -> bool {
        self.path == trash_files()
    }

    /// Give the selected item the name typed. `rename` never replaces: a
    /// name already here is refused.
    fn rename_selected(&mut self, l: Lang) {
        let Some(e) = self.one().and_then(|n| self.entries.get(n)) else {
            self.field = Field::None;
            return;
        };
        let new = self.name.text().trim();
        if new.is_empty() || new == "." || new == ".." || new.contains('/') {
            self.note = tr(l, "Type a name.", "اكتب اسمًا.").into();
            return;
        }
        if new == e.name {
            self.name.clear();
            self.field = Field::None;
            return;
        }
        let new = String::from(new);
        match os::rename(&join(&self.path, &e.name), &join(&self.path, &new)) {
            Ok(()) => {
                self.name.clear();
                self.field = Field::None;
                self.refresh();
                self.pick_names(&[new]);
            }
            Err(os::Errno(17)) => {
                self.note = tr(
                    l,
                    "Something here already has that name.",
                    "يوجد هنا شيء بهذا الاسم.",
                )
                .into();
            }
            Err(_) => {
                self.note = tr(
                    l,
                    "Could not rename it (read-only, or not yours).",
                    "تعذّرت إعادة التسمية (للقراءة فقط، أو ليس ملكك).",
                )
                .into();
            }
        }
    }

    /// Delete what is selected: in the home it moves to the trash at once
    /// (it can be restored); elsewhere, and in the trash, it is asked first
    /// and then gone for good. A move that fails never turns into a delete.
    fn delete_selected(&mut self, l: Lang) {
        let home = home();
        let names = self.picked_names();
        let (mut moved, mut refused, mut failed) = (0, 0, 0);
        let mut left = Vec::new();
        for name in &names {
            let full = join(&self.path, name);
            if protected(&full, &home) {
                refused += 1;
            } else if !goes_to_trash(&full, &home) {
                left.push(name.clone());
            } else if move_to_trash(&full, name).is_ok() {
                moved += 1;
            } else {
                failed += 1;
            }
        }
        if moved > 0 {
            self.refresh();
        }
        if !left.is_empty() {
            self.pick_names(&left);
            self.confirm = true;
        }
        if failed > 0 {
            self.note = tr(
                l,
                "Could not move it to the Trash (read-only, or not yours). Nothing was deleted.",
                "تعذّر نقله إلى المهملات (للقراءة فقط، أو ليس ملكك). لم يُحذف شيء.",
            )
            .into();
        } else if refused > 0 {
            self.note = tr(
                l,
                "This belongs to the system: Files does not delete it.",
                "هذا من ملفات النظام: لا تحذفه نافذة الملفات.",
            )
            .into();
        } else if moved > 0 {
            self.note = if moved == 1 {
                tr(l, "Moved to the Trash.", "نُقل إلى المهملات.").into()
            } else {
                let to = tr(l, "Moved to the Trash", "نُقل إلى المهملات");
                format!("{to}: {}.", items(moved, l))
            };
            self.good = true;
        }
    }

    /// Yes, delete for good what is selected.
    fn delete_for_good(&mut self) {
        let home = home();
        let paths: Vec<String> = self
            .picked_names()
            .iter()
            .map(|n| join(&self.path, n))
            .filter(|p| !protected(p, &home))
            .collect();
        self.confirm = false;
        if !paths.is_empty() {
            self.ask = Some(Ask {
                what: if self.in_trash() {
                    What::Purge
                } else {
                    What::Delete
                },
                dest: String::new(),
                paths,
            });
        }
    }

    /// Put what is selected in the trash back where it was (under another
    /// name if that place has one now; its folder is made again if gone).
    fn restore_selected(&mut self, l: Lang) {
        let home = home();
        let mut back = Vec::new();
        let mut wrong = None;
        for &i in &self.picks {
            let Some(e) = self.entries.get(i) else {
                continue;
            };
            let to = e
                .was
                .as_ref()
                .map(|w| w.0.as_str())
                .filter(|w| goes_to_trash(w, &home));
            let Some((dir, orig)) = to.and_then(|t| t.rsplit_once('/')) else {
                wrong = Some(tr(
                    l,
                    "Where this was is not known, or not in the home.",
                    "لا يُعرف مكانه الأصلي، أو ليس في المنزل.",
                ));
                continue;
            };
            let target = join(dir, &free_name(dir, orig, |_| false));
            if !make_dirs(dir) || os::rename(&join(&self.path, &e.name), &target).is_err() {
                wrong = Some(tr(l, "Could not restore it.", "تعذّرت الاستعادة."));
                continue;
            }
            let _ = os::unlink(&trash_info(&e.name));
            back.push(String::from(dir));
        }
        if !back.is_empty() {
            self.refresh();
        }
        if let Some(why) = wrong {
            self.note = why.into();
        } else if let Some(dir) = back.first() {
            self.good = true;
            self.note = if back.len() == 1 {
                format!("{} {}", tr(l, "Restored to", "استُعيد إلى"), dir)
            } else {
                format!("{}: {}.", tr(l, "Restored", "استُعيد"), items(back.len(), l))
            };
        }
    }

    /// The right-click menu for what is under the pointer (`code`, what a
    /// click there gives): an item, selected first, or the space between
    /// the items. Each entry is a label and the click code it stands for;
    /// none: no menu here.
    pub fn menu(&mut self, code: u32, l: Lang) -> Vec<(String, u32)> {
        let item = |en: &'static str, ar: &'static str, c: u32| (String::from(tr(l, en, ar)), c);
        // Only on an item or between them (not on the toolbar, the panel,
        // nor over a question being asked).
        let code = Files::tick_row(code).unwrap_or(code);
        let row = Files::row_of(code).is_some_and(|i| i < self.entries.len());
        if code != C_EMPTY && !row {
            return Vec::new();
        }
        if matches!(self.field, Field::NewFolder | Field::Rename) {
            self.name.clear();
        }
        self.field = Field::None;
        self.confirm = false;
        self.emptying = false;
        self.note.clear();
        let trash = self.in_trash();
        let full = CLIP.lock().is_some() || PICTURE.lock().is_some();
        let can_paste = !trash && !secret(&self.path) && full;
        if code == C_EMPTY {
            self.picks.clear();
            self.details = false;
            let mut v = Vec::new();
            if trash {
                if !self.entries.is_empty() {
                    v.push(item("Empty Trash…", "إفراغ المهملات…", C_EMPTY_TRASH));
                }
            } else {
                v.push(item("New folder", "مجلد جديد", C_NEWDIR));
                if can_paste {
                    v.push(item("Paste", "لصق", C_PASTE));
                }
            }
            if self.choose.is_none() && !self.entries.is_empty() {
                v.push(item("Select all", "تحديد الكل", C_ALL));
            }
            v.push(item("Refresh", "تحديث", C_RELOAD));
            return v;
        }
        let i = (code - C_ROW) as usize;
        // One of several selected: the menu is for all of them.
        if !self.picks.contains(&i) {
            self.pick(Some(i));
        }
        let home = home();
        let mut v = Vec::new();
        if self.picks.len() > 1 {
            let named = |en: &'static str, ar: &'static str, c: u32| {
                let n = items(self.picks.len(), l);
                (format!("{} ({n})", tr(l, en, ar)), c)
            };
            if trash {
                v.push(named("Restore", "استعادة", C_RESTORE));
                v.push(named("Delete forever…", "حذف نهائي…", C_DELETE));
                return v;
            }
            v.push(named("Copy", "نسخ", C_COPY));
            v.push(named("Cut", "قص", C_CUT));
            self.drives(&mut v, l);
            let full = join(&self.path, &self.entries[i].name);
            v.push(if goes_to_trash(&full, &home) {
                named("Move to Trash", "نقل إلى المهملات", C_DELETE)
            } else {
                named("Delete…", "حذف…", C_DELETE)
            });
            return v;
        }
        let Some(e) = self.entries.get(i) else {
            return Vec::new();
        };
        let full = join(&self.path, &e.name);
        v.push(item("Open", "فتح", C_OPEN));
        if !trash && !e.dir && self.choose.is_none() && !is_picture(&e.name) {
            // More than one thing opens it: name them.
            let with = self.openers(&full, &e.name);
            if with.len() > 1 {
                for (n, tool) in with.iter().enumerate().take((C_WITH_END - C_WITH) as usize) {
                    let t = tr(l, "Open with", "فتح بواسطة");
                    v.push((format!("{t} {}", tool.name(l)), C_WITH + n as u32));
                }
            }
        }
        if trash {
            v.push(item("Restore", "استعادة", C_RESTORE));
            v.push(item("Delete forever…", "حذف نهائي…", C_DELETE));
        } else if !protected(&full, &home) {
            v.push(item("Rename", "إعادة التسمية", C_RENAME));
            if !secret(&full) {
                v.push(item("Copy", "نسخ", C_COPY));
                v.push(item("Cut", "قص", C_CUT));
                self.drives(&mut v, l);
            }
            v.push(if goes_to_trash(&full, &home) {
                item("Move to Trash", "نقل إلى المهملات", C_DELETE)
            } else {
                item("Delete…", "حذف…", C_DELETE)
            });
        }
        v
    }

    /// "Copy to STICK" for each USB drive but the one shown.
    fn drives(&self, v: &mut Vec<(String, u32)>, l: Lang) {
        if self.choose.is_some() {
            return;
        }
        let most = (C_SEND_END - C_SEND) as usize;
        for (n, name) in mounted_media().iter().enumerate().take(most) {
            if self.path != drive(name) {
                let t = tr(l, "Copy to", "نسخ إلى");
                v.push((format!("{t} {name}"), C_SEND + n as u32));
            }
        }
    }

    /// Open item `i`: a folder is shown, a text file goes to the editor.
    fn open_entry(&mut self, i: usize, l: Lang) {
        let Some(e) = self.entries.get(i) else {
            return;
        };
        let full = join(&self.path, &e.name);
        if e.dir {
            self.go(full);
        } else if let Some(c) = &mut self.choose {
            match &mut c.save {
                Some(name) => name.set(&e.name),
                None => self.chosen = Some(Chosen::File(full)),
            }
        } else if matches!(ext(&e.name).as_str(), "sr" | "miux") {
            // .miux: old name
            // An app file: the installer checks its signature and asks
            // through the kernel's consent sheet, which no program can
            // draw or answer (docs/sdk-plan.md step 4).
            match crate::pkginstall::PkgInstall::start(&full) {
                Ok(p) => {
                    self.install = Some(alloc::boxed::Box::new(p));
                    self.note.clear();
                }
                Err(_) => {
                    self.note = tr(l, "The installer could not start.", "تعذّر تشغيل المثبّت.").into()
                }
            }
        } else if ext(&e.name) == "update" {
            self.update = Some(full);
        } else if is_picture(&e.name) {
            self.open = Some((Tool::Images, full));
        } else if let Some(tool) = self.openers(&full, &e.name).into_iter().next() {
            self.open = Some((tool, full));
        } else {
            self.note = tr(
                l,
                "Nothing here opens this kind of file yet. Programs start from the Terminal.",
                "لا يوجد بعد ما يفتح هذا النوع من الملفات. البرامج تُشغَّل من الطرفية.",
            )
            .into();
        }
    }

    /// What opens the file `name`, the one a double click uses first: an
    /// installed app that says it opens this kind, then the text editor.
    fn openers(&self, full: &str, name: &str) -> Vec<Tool> {
        let mut v = crate::userapps::openers(&ext(name));
        if opens_as_text(full, name) {
            v.push(Tool::Editor);
        }
        v
    }

    /// The paths selected that may be copied or moved. What may not is left
    /// out, and said.
    fn portable(&mut self, l: Lang) -> Vec<String> {
        let home = home();
        let trash = self.in_trash();
        let mut paths: Vec<String> = self
            .picked_names()
            .iter()
            .map(|n| join(&self.path, n))
            .collect();
        let all = paths.len();
        paths.retain(|p| !trash && !protected(p, &home) && !secret(p));
        if paths.len() < all {
            let t = tr(
                l,
                "Files does not copy or move this.",
                "لا تنسخ نافذة الملفات هذا ولا تنقله.",
            );
            self.note = if all == 1 {
                t.into()
            } else {
                format!("{t} ({})", items(all - paths.len(), l))
            };
        }
        paths
    }

    /// Keep what is selected for Paste: copied, or cut (it moves).
    fn copy_selected(&mut self, cut: bool, l: Lang) {
        let paths = self.portable(l);
        if paths.is_empty() {
            return;
        }
        if self.note.is_empty() {
            let what = if cut {
                tr(l, "Cut", "قُصّ")
            } else {
                tr(l, "Copied", "نُسخ")
            };
            let name = match &paths[..] {
                [one] => quoted(name_of(one)),
                many => items(many.len(), l),
            };
            self.note = format!(
                "{} {}. {}",
                what,
                name,
                tr(
                    l,
                    "Right-click in a folder to paste it.",
                    "انقر بالزر الأيمن في مجلد للصقه."
                )
            );
            self.good = true;
        }
        *COPIED.lock() = Some(paths.join("\n"));
        *CLIP.lock() = Some((paths, cut));
        *PICTURE.lock() = None;
    }

    /// Copy what is selected to the `n`th USB drive.
    fn send_to(&mut self, n: usize, l: Lang) {
        let paths = self.portable(l);
        if let Some(name) = mounted_media().get(n)
            && !paths.is_empty()
        {
            self.put(What::Copy, drive(name), paths, l);
        }
    }

    /// Paste what was copied or cut into the folder shown, under another
    /// name if one here has its name. What was cut moves (to another disk:
    /// it is copied, then the original deleted).
    fn paste(&mut self, l: Lang) {
        let clip = CLIP.lock().clone();
        let picture = PICTURE.lock().clone();
        if clip.is_none() && picture.is_none() {
            return;
        }
        let dest = self.path.clone();
        if self.in_trash() || secret(&dest) {
            self.note = tr(l, "Nothing can be pasted here.", "لا يمكن اللصق هنا.").into();
            return;
        }
        let Some((mut paths, cut)) = clip else {
            let name = tr(l, "Picture", "صورة");
            let saved = picture.map(|p| save_png(&dest, name, &p));
            self.pasted(saved.and_then(Result::ok), l);
            return;
        };
        paths.retain(|p| os::stat(p).is_ok());
        if paths.is_empty() {
            *CLIP.lock() = None;
            self.note = tr(
                l,
                "What was copied is no longer there.",
                "ما نُسخ لم يعد موجودًا.",
            )
            .into();
            return;
        }
        if cut {
            *CLIP.lock() = None;
            // Pasted where they already are: nothing moves.
            paths.retain(|p| p.rsplit_once('/').is_none_or(|(d, _)| d != dest));
        }
        let what = if cut { What::Move } else { What::Copy };
        self.put(what, dest, paths, l);
    }

    /// Ask the desktop to copy or move `paths` into `dest`.
    fn put(&mut self, what: What, dest: String, mut paths: Vec<String>, l: Lang) {
        let all = paths.len();
        paths.retain(|p| dest != *p && !dest.starts_with(&format!("{p}/")));
        if paths.len() < all {
            self.note = tr(
                l,
                "A folder cannot go inside itself.",
                "لا يوضع المجلد داخل نفسه.",
            )
            .into();
            return;
        }
        if !paths.is_empty() {
            self.ask = Some(Ask { what, dest, paths });
        }
    }

    /// Show what was pasted (its path), or say that it could not be.
    fn pasted(&mut self, made: Option<String>, l: Lang) {
        self.refresh();
        let Some(made) = made else {
            self.note = tr(
                l,
                "Could not paste it (read-only, full, or not yours).",
                "تعذّر اللصق (للقراءة فقط، أو ممتلئ، أو ليس ملكك).",
            )
            .into();
            return;
        };
        self.pick_names(&[name_of(&made).into()]);
        self.note = tr(l, "Pasted.", "تم اللصق.").into();
        self.good = true;
    }

    /// Delete everything in the trash for good (after asking), and info
    /// files left without their thing.
    fn empty_trash(&mut self) {
        let files = trash_files();
        let mut names: Vec<String> = os::readdir(&files)
            .unwrap_or_default()
            .into_iter()
            .map(|(_, n)| n)
            .collect();
        for (_, n) in os::readdir(&join(&trash_dir(), "info")).unwrap_or_default() {
            if let Some(thing) = n.strip_suffix(".trashinfo")
                && !names.iter().any(|n| n == thing)
            {
                names.push(thing.into());
            }
        }
        self.emptying = false;
        if !names.is_empty() {
            self.ask = Some(Ask {
                what: What::Purge,
                dest: String::new(),
                paths: names.iter().map(|n| join(&files, n)).collect(),
            });
        }
    }

    /// "3 selected, 12 MB" (files only have a size here).
    fn picked_text(&self, l: Lang) -> String {
        let of = self.picks.iter().filter_map(|i| self.entries.get(*i));
        let bytes: u64 = of.filter(|e| !e.dir).map(|e| e.size).sum();
        let mut t = format!("{} {}", self.picks.len(), tr(l, "selected", "محددة"));
        if bytes > 0 {
            t += &format!("  {}", size_text(bytes));
        }
        t
    }

    /// Folders first, then by the chosen order.
    fn order(&self, list: &mut [Entry]) {
        use core::cmp::Reverse;
        match self.sort {
            Sort::Name => list.sort_by_cached_key(|e| (!e.dir, e.name.to_lowercase())),
            Sort::Size => {
                list.sort_by_cached_key(|e| (!e.dir, Reverse(e.size), e.name.to_lowercase()))
            }
            Sort::Kind => {
                list.sort_by_cached_key(|e| (!e.dir, ext(&e.name), e.name.to_lowercase()))
            }
        }
    }

    /// The items shown: all of them, or those whose name has the search.
    fn shown(&self) -> Vec<usize> {
        let q = self.search.text().to_lowercase();
        (0..self.entries.len())
            .filter(|&i| q.is_empty() || self.entries[i].name.to_lowercase().contains(&q))
            .collect()
    }

    /// What is being looked at: when it changes, the window scrolls back to
    /// the top.
    pub fn view_key(&self) -> String {
        format!("{}|{}|{}", self.path, self.grid, self.search.text())
    }

    /// Make the folder whose name was typed.
    fn make_folder(&mut self, l: Lang) {
        let name = self.name.text().trim();
        if name.is_empty() || name == "." || name == ".." || name.contains('/') {
            self.note = tr(l, "Type a name for the folder.", "اكتب اسمًا للمجلد.").into();
            return;
        }
        let full = join(&self.path, name);
        if os::stat(&full).is_ok() {
            self.note = tr(
                l,
                "Something here already has that name.",
                "يوجد هنا شيء بهذا الاسم.",
            )
            .into();
            return;
        }
        if os::mkdir(&full).is_err() {
            self.note = tr(
                l,
                "Could not make the folder (read-only, or not yours).",
                "تعذّر إنشاء المجلد (للقراءة فقط، أو ليس ملكك).",
            )
            .into();
            return;
        }
        let made = String::from(name);
        self.name.clear();
        self.field = Field::None;
        self.refresh();
        self.pick_names(&[made]);
    }

    /// A key while Files has the keyboard. Returns whether it was used.
    pub fn key(&mut self, code: i32, l: Lang) -> bool {
        use os::key;
        // Typing itself is the desktop's (edit.rs), as in every field.
        if self.field != Field::None {
            match (code, self.field) {
                (key::ESCAPE, Field::SaveAs) => self.click(C_CHOOSE_NO, l),
                (key::ENTER, Field::SaveAs) => self.finish_choosing(l),
                (key::ESCAPE, _) => {
                    if self.field == Field::Search {
                        self.search.clear();
                    }
                    self.name.clear();
                    self.field = Field::None;
                }
                (key::ENTER, Field::NewFolder) => self.make_folder(l),
                (key::ENTER, Field::Rename) => self.rename_selected(l),
                (key::ENTER, _) => self.field = Field::None,
                _ => return false,
            }
            self.enter_name_again();
            return true;
        }
        if self.choose.is_some() && matches!(code, key::ESCAPE | key::ENTER) {
            let yes = code == key::ENTER;
            self.click(if yes { C_CHOOSE } else { C_CHOOSE_NO }, l);
            return true;
        }
        if code == key::ESCAPE && (!self.picks.is_empty() || self.emptying) {
            self.picks.clear();
            self.confirm = false;
            self.emptying = false;
            self.details = false;
            return true;
        }
        // A question is being asked: only its buttons, or Esc,
        // answer it.
        if self.confirm || self.emptying {
            return false;
        }
        // Delete: to the Trash, or asked first (as the menu).
        if code == key::DELETE && !self.picks.is_empty() {
            self.note.clear();
            self.good = false;
            self.emptying = false;
            self.delete_selected(l);
            return true;
        }
        // Ctrl+A, Ctrl+C, Ctrl+X, Ctrl+V: the menu's Select all, Copy, Cut
        // and Paste.
        let ctrl = |c: u8| key::CTRL_BASE + (c - b'a') as i32;
        let act = match code {
            c if c == ctrl(b'a') => C_ALL,
            c if c == ctrl(b'c') && !self.picks.is_empty() => C_COPY,
            c if c == ctrl(b'x') && !self.picks.is_empty() => C_CUT,
            c if c == ctrl(b'v') => C_PASTE,
            _ => return false,
        };
        self.click(act, l);
        true
    }

    /// In a window that saves, keys go to the name when nothing else
    /// takes them.
    fn enter_name_again(&mut self) {
        if self.field == Field::None {
            self.enter_name();
        }
    }

    /// The name or the search was typed into, or pasted.
    pub fn typed(&mut self) {
        self.note.clear();
        if let Some(c) = &mut self.choose {
            c.replace = false;
        }
        if self.field == Field::Search {
            self.picks.clear();
            self.confirm = false;
        }
    }

    /// The search field was clicked.
    pub fn enter_search(&mut self) {
        if self.field != Field::Search {
            self.name.clear();
            self.note.clear();
            self.emptying = false;
            self.field = Field::Search;
        }
    }

    /// A click with Ctrl or Shift held. On an item, Ctrl adds it or takes
    /// it away; Shift selects everything from the first one selected to it.
    /// Anywhere else it is an ordinary click.
    pub fn click_held(&mut self, code: u32, held: i32, l: Lang) {
        let shown = self.shown();
        let at = |i: usize| shown.iter().position(|n| *n == i);
        let Some(to) = Self::row_of(code).and_then(at) else {
            return self.click(code, l);
        };
        // Not the first half of a double click.
        *LAST_CLICK.lock() = (0, usize::MAX);
        if held & os::HELD_SHIFT != 0 {
            // The first stays first: the next Shift click counts from it.
            let from = self.picks.first().and_then(|p| at(*p)).unwrap_or(to);
            self.picks = shown[from.min(to)..=from.max(to)].to_vec();
            if from > to {
                self.picks.reverse();
            }
        } else {
            self.click(code - C_ROW + C_TICK, l);
        }
    }

    pub fn click(&mut self, code: u32, l: Lang) {
        match code {
            C_CHOOSE => return self.finish_choosing(l),
            // "Replace it?" No; then the window itself.
            C_CHOOSE_NO => {
                match &mut self.choose {
                    Some(c) if c.replace => c.replace = false,
                    _ => self.chosen = Some(Chosen::Nothing),
                }
                return;
            }
            _ => {}
        }
        if let Some(c) = &mut self.choose {
            c.replace = false;
        }
        self.do_click(code, l);
        self.enter_name_again();
    }

    fn do_click(&mut self, code: u32, l: Lang) {
        self.note.clear();
        self.good = false;
        // A click anywhere else ends typing a name (and leaves the search
        // field, keeping what it finds), and stops asking to empty the
        // Trash.
        if !matches!(code, C_NEWDIR | C_FIELD | C_SEARCH) {
            if matches!(self.field, Field::NewFolder | Field::Rename) {
                self.name.clear();
            }
            self.field = Field::None;
        }
        if !matches!(code, C_YES | C_CANCEL | C_EMPTY_TRASH) {
            self.emptying = false;
        }
        match code {
            C_DELETE => self.delete_selected(l),
            C_RENAME => {
                if let Some(e) = self.one().and_then(|n| self.entries.get(n)) {
                    if protected(&join(&self.path, &e.name), &home()) {
                        self.note = tr(
                            l,
                            "This belongs to the system: Files does not rename it.",
                            "هذا من ملفات النظام: لا تعيد نافذة الملفات تسميته.",
                        )
                        .into();
                    } else {
                        self.name.set(&e.name);
                        self.name.select_all();
                        self.field = Field::Rename;
                        self.confirm = false;
                    }
                }
            }
            C_RESTORE => self.restore_selected(l),
            C_OPEN => {
                if let Some(i) = self.one() {
                    self.open_entry(i, l);
                }
            }
            C_COPY => self.copy_selected(false, l),
            C_CUT => self.copy_selected(true, l),
            C_PASTE => self.paste(l),
            C_ALL => self.pick_all(),
            C_SEND..C_SEND_END => self.send_to((code - C_SEND) as usize, l),
            C_WITH..C_WITH_END => {
                if let Some(e) = self.one().and_then(|i| self.entries.get(i)) {
                    let full = join(&self.path, &e.name);
                    let with = self.openers(&full, &e.name);
                    self.open = with
                        .into_iter()
                        .nth((code - C_WITH) as usize)
                        .map(|t| (t, full));
                }
            }
            C_EMPTY_TRASH => {
                self.emptying = !self.entries.is_empty();
                self.confirm = false;
            }
            C_NO => {
                self.confirm = false;
                self.emptying = false;
            }
            C_YES if self.emptying => self.empty_trash(),
            C_YES if self.confirm => self.delete_for_good(),
            C_BACK => {
                if let Some(p) = self.back.pop() {
                    let from = core::mem::replace(&mut self.path, p);
                    self.fwd.push(from);
                    self.search.clear();
                    self.refresh();
                }
            }
            C_FWD => {
                if let Some(p) = self.fwd.pop() {
                    let from = core::mem::replace(&mut self.path, p);
                    self.back.push(from);
                    self.search.clear();
                    self.refresh();
                }
            }
            C_RELOAD => self.refresh(),
            C_HOME => self.go(home()),
            C_NEWDIR => {
                if self.field == Field::NewFolder {
                    self.make_folder(l);
                } else if self.field == Field::Rename {
                    self.rename_selected(l);
                } else {
                    self.field = Field::NewFolder;
                    self.name.clear();
                    self.confirm = false;
                }
            }
            C_CANCEL => {}
            C_FIELD => {}
            C_EMPTY => {
                self.picks.clear();
                self.confirm = false;
                self.details = false;
            }
            C_INFO => {
                self.details = !self.details && self.one().is_some();
                self.confirm = false;
            }
            C_SORT => {
                self.sort = match self.sort {
                    Sort::Name => Sort::Size,
                    Sort::Size => Sort::Kind,
                    Sort::Kind => Sort::Name,
                };
                let names = self.picked_names();
                let mut list = core::mem::take(&mut self.entries);
                self.order(&mut list);
                self.entries = list;
                self.pick_names(&names);
            }
            C_SEARCH => self.field = Field::Search,
            C_GRID => self.grid = true,
            C_LIST => self.grid = false,
            _ if code >= C_TICK => {
                let i = (code - C_TICK) as usize;
                self.confirm = false;
                if self.picks.contains(&i) {
                    self.picks.retain(|n| *n != i);
                } else if i < self.entries.len() && self.choose.is_none() {
                    self.picks.push(i);
                }
            }
            _ if code >= C_ROW => {
                // One click selects; a second on the same item within half
                // a second opens it.
                let i = (code - C_ROW) as usize;
                let now = crate::click_ms();
                let double = {
                    let mut last = LAST_CLICK.lock();
                    let d = last.1 == i && now < last.0 + 500;
                    *last = if d { (0, usize::MAX) } else { (now, i) };
                    d
                };
                if i >= self.entries.len() {
                    return;
                }
                if !double {
                    self.pick(Some(i));
                    self.confirm = false;
                    return;
                }
                self.open_entry(i, l);
            }
            _ if code >= C_CRUMB => {
                let k = (code - C_CRUMB) as usize;
                let parts: Vec<&str> = self.path.split('/').filter(|p| !p.is_empty()).collect();
                let to = format!("/{}", parts[..(k + 1).min(parts.len())].join("/"));
                self.go(to);
            }
            _ if code >= C_PLACE => {
                if let Some(p) = places(l).into_iter().nth((code - C_PLACE) as usize) {
                    self.go(p.path);
                }
            }
            _ => {}
        }
    }
}

// ---- drawing ----

/// A folder in the design's two blues, in a box `size` wide and `size` x
/// 19/24 high.
pub fn folder(s: &mut Canvas, x: i32, y: i32, size: i32) {
    let p = |v: i32| v * size / 96;
    let (back, front) = (rgb(0x3b, 0x82, 0xe8), rgb(0x69, 0xb4, 0xff));
    let at = |a: i32, b: i32, c: i32, d: i32| Rect::new(x + p(a), y + p(b), p(c), p(d));
    let q = |a: i32, b: i32| ((x * 16 + a * size * 16 / 96), (y * 16 + b * size * 16 / 96));
    s.round_rect(at(4, 6, 32, 30), p(8), back, 255);
    s.polygon(
        &[q(28, 6), q(34, 6), q(43, 16), q(43, 30), q(28, 30)],
        |_, _| back,
    );
    s.round_rect(at(4, 16, 88, 30), p(8), back, 255);
    s.round_rect(at(4, 34, 88, 38), p(8), front, 255);
    s.fill(at(4, 28, 88, 34), front);
}

/// A page with a folded corner, `h` high, and what kind of file it is.
fn sheet(s: &mut Canvas, x: i32, y: i32, h: i32, k: Kind) {
    let w = h * 3 / 4;
    let paper = rgb(0xe9, 0xed, 0xf4);
    let fold = (h / 4).max(4);
    let q = |px: i32, py: i32| (px * 16, py * 16);
    s.polygon(
        &[
            q(x, y),
            q(x + w - fold, y),
            q(x + w, y + fold),
            q(x + w, y + h),
            q(x, y + h),
        ],
        |_, _| paper,
    );
    s.polygon(
        &[
            q(x + w - fold, y),
            q(x + w - fold, y + fold),
            q(x + w, y + fold),
        ],
        |_, _| rgb(0xb9, 0xc3, 0xd2),
    );
    let ink = rgb(0x8c, 0x99, 0xab);
    // Lines of writing: the design's page is 60 by 80.
    let lines = |s: &mut Canvas, from: i32, wide: &[i32]| {
        for (k, n) in wide.iter().enumerate() {
            let t = (h * 3 / 80).max(1);
            let ly = y + (from + 10 * k as i32) * h / 80 - t / 2;
            s.round_rect(
                Rect::new(x + w / 6 - t / 2, ly, w * n / 60 + t, t),
                t / 2,
                ink,
                255,
            );
        }
    };
    let small = h < 40;
    match k {
        Kind::Code(letters, col) => {
            // "</>" on the page, the language in a badge.
            let (mx, my, d) = (x + w / 2, y + h * 2 / 5, (h / 8).max(2));
            let t = (h / 22).max(1);
            s.line(mx - d / 2, my - d, mx - 3 * d / 2, my, t, col);
            s.line(mx - 3 * d / 2, my, mx - d / 2, my + d, t, col);
            s.line(mx + d / 2, my - d, mx + 3 * d / 2, my, t, col);
            s.line(mx + 3 * d / 2, my, mx + d / 2, my + d, t, col);
            s.line(mx + d / 4, my - d, mx - d / 4, my + d, t, col);
            if !small {
                badge(s, x + w, y + h, letters, col);
            }
        }
        Kind::Markdown => {
            lines(s, 28, &[26, 38, 38, 30]);
            if !small {
                badge(s, x + w, y + h, "MD", rgb(0x55, 0x62, 0x74));
            }
        }
        Kind::Json => {
            let col = rgb(0x5a, 0x6a, 0x80);
            if small {
                lines(s, 28, &[26, 38, 38, 30]);
            } else {
                s.label_center(Style::Strong, x, w, y + h / 4, "{ }", col);
                badge(s, x + w, y + h, "JSON", rgb(0x4a, 0x55, 0x66));
            }
        }
        Kind::Image => {
            let f = Rect::new(x + w / 8, y + h / 3, w * 3 / 4, h / 2);
            s.round_rect(f, 2, rgb(0x6f, 0xb6, 0xf0), 255);
            s.polygon(
                &[
                    q(f.x, f.y + f.h),
                    q(f.x + f.w * 2 / 5, f.y + f.h / 3),
                    q(f.x + f.w * 3 / 4, f.y + f.h),
                ],
                |_, _| rgb(0x2f, 0x8a, 0x5c),
            );
            s.disc(
                f.x + f.w * 3 / 4,
                f.y + f.h / 4,
                (h / 18).max(1),
                rgb(0xff, 0xd8, 0x5a),
                255,
            );
        }
        Kind::Archive => {
            let zx = x + w / 2 - (h / 16).max(1);
            for k in 0..6 {
                let zy = y + h / 10 + k * (h / 10);
                let off = if k % 2 == 0 { 0 } else { (h / 16).max(1) };
                s.fill(
                    Rect::new(zx + off, zy, (h / 16).max(1), (h / 20).max(1)),
                    rgb(0x6a, 0x76, 0x88),
                );
            }
            s.round_rect(
                Rect::new(zx - 2, y + h * 7 / 10, (h / 8).max(3), h / 8),
                2,
                rgb(0x6a, 0x76, 0x88),
                255,
            );
        }
        Kind::Gear => {
            lines(s, 24, &[26, 38, 38]);
            gear(
                s,
                x + w * 3 / 4,
                y + h * 3 / 4,
                (h / 5).max(3),
                rgb(0x4a, 0x55, 0x66),
                paper,
            );
        }
        Kind::Disc => {
            let (cx, cy, r) = (x + w / 2, y + h * 3 / 5, w / 3);
            s.disc(cx, cy, r, rgb(0xb8, 0xc6, 0xd8), 255);
            s.disc(cx, cy, (r / 3).max(1), paper, 255);
        }
        Kind::Sefar => {
            // The system's icon: an app for this system.
            let size = w * 3 / 5;
            crate::logo::icon(s, x + (w - size) / 2, y + h * 2 / 5, size);
        }
        Kind::Text | Kind::Other => lines(s, 28, &[26, 38, 38, 30]),
    }
}

/// The kind's badge at the page's bottom-right corner (x, y).
fn badge(s: &mut Canvas, x: i32, y: i32, letters: &str, col: u32) {
    let w = label_width(Style::Small, letters) + 10;
    let r = Rect::new(x - w + 6, y - 20, w, 20);
    s.round_rect(r, 5, col, 255);
    s.label_center(Style::Small, r.x, r.w, r.y + 2, letters, WHITE);
}

/// A small gear: a disc with teeth, and a hole in colour `hole`.
fn gear(s: &mut Canvas, cx: i32, cy: i32, r: i32, c: u32, hole: u32) {
    // Teeth at every 45 degrees (cos and sin in thousandths).
    const D: [(i32, i32); 8] = [
        (1000, 0),
        (707, 707),
        (0, 1000),
        (-707, 707),
        (-1000, 0),
        (-707, -707),
        (0, -1000),
        (707, -707),
    ];
    for (dx, dy) in D {
        s.disc(
            cx + dx * r / 1000,
            cy + dy * r / 1000,
            (r / 4).max(1),
            c,
            255,
        );
    }
    s.disc(cx, cy, r * 4 / 5, c, 255);
    s.disc(cx, cy, (r / 3).max(1), hole, 255);
}

/// What stands for an entry, in the middle of `r`: the picture itself, a
/// folder, or a page.
fn entry_icon(s: &mut Canvas, dir: &str, e: &Entry, r: Rect, radius: i32) {
    if e.dir {
        let w = (r.h * 96 / 76).min(r.w);
        folder(s, r.x + (r.w - w) / 2, r.y + (r.h - w * 76 / 96) / 2, w);
        return;
    }
    if is_picture(&e.name)
        && let Some(t) = thumbs::get(&join(dir, &e.name), e.size)
    {
        return t.draw(s, r, radius);
    }
    let h = r.h;
    sheet(s, r.x + (r.w - h * 3 / 4) / 2, r.y, h, kind_of(&e.name));
}

/// A question in the middle of the window `c`, over all of it, as other
/// programs ask: a title, a line or two, then Cancel and a red Delete.
/// Clicks elsewhere in the window wait for the answer (Esc cancels).
#[allow(clippy::too_many_arguments)]
fn dialog(
    s: &mut Canvas,
    hits: &mut Vec<(Rect, Hit)>,
    wi: usize,
    c: Rect,
    title: &str,
    body: &str,
    hover: Hit,
    l: Lang,
) {
    hits.push((c, Hit::App(wi, C_CANCEL)));
    let answers = [
        (Hit::App(wi, C_NO), Glass::Press, tr(l, "Cancel", "إلغاء")),
        (Hit::App(wi, C_YES), Glass::Stop, tr(l, "Delete", "احذف")),
    ];
    page::ask(s, hits, c, l, title, body, &answers, hover);
}

pub struct View<'a> {
    pub f: &'a Files,
    /// The window's number (`Win::id`).
    pub id: u64,
    pub scroll: i32,
    pub focused: bool,
}

/// The foot of a window that chooses: the name to save under, or what is
/// selected, and the two buttons.
#[allow(clippy::too_many_arguments)]
fn draw_choose(
    s: &mut Canvas,
    hits: &mut Vec<(Rect, Hit)>,
    wi: usize,
    r: Rect,
    v: &View,
    c: &Choose,
    hover: Hit,
    l: Lang,
) {
    let p = Page::new(r, l);
    panes::hair(s, p.at(3, 0, r.w - 6, 1));
    let picked = v.f.one().and_then(|i| v.f.entries.get(i));
    let (main, ready) = match (&c.save, c.replace) {
        (Some(_), true) => (tr(l, "Replace", "استبدال"), true),
        (Some(n), false) => (tr(l, "Save", "حفظ"), !n.text().trim().is_empty()),
        (None, _) => (tr(l, "Open", "فتح"), picked.is_some()),
    };
    let mut end = r.w - 3;
    for (code, label) in [(C_CHOOSE, main), (C_CHOOSE_NO, tr(l, "Cancel", "إلغاء"))] {
        let w = label_width(Style::Strong, label) + 40;
        let b = p.at(end - w, 10, w, 38);
        end -= w + 8;
        let hit = Hit::App(wi, code);
        let main = code == C_CHOOSE;
        let kind = if main && ready {
            Glass::On
        } else {
            Glass::Press
        };
        p.button(s, b, kind, None, label, hover == hit, main && !ready);
        hits.push((b, hit));
    }
    let t = p.at(3, 10, (end - 3).max(20), 38);
    let name = c.save.as_ref().filter(|_| !c.replace);
    if let Some(n) = name {
        let on = v.f.field == Field::SaveAs;
        let hint = tr(l, "Name of the file", "اسم الملف");
        let inner = p.field(s, t, n, on && v.focused, None, hint);
        hits.push((inner, Hit::Field(crate::edit::Place::FileName(v.id))));
    } else {
        let text = if c.replace {
            let name = c.save.as_ref().map_or("", |n| n.text().trim());
            if l == Lang::Ar {
                format!("يوجد ملف باسم {}. هل تستبدله؟", quoted(name))
            } else {
                format!("There is a {} here. Replace it?", quoted(name))
            }
        } else {
            picked
                .filter(|e| !e.dir)
                .map_or(String::new(), |e| e.name.clone())
        };
        let q = p.part(t);
        q.start(
            s,
            Style::Body,
            q.at(10, 0, t.w - 20, 38),
            &text,
            palette().text,
        );
    }
}

/// The parts of the path as they are shown, and which part of the real one
/// each is: the person's folder is "home", not the way to it.
fn crumbs(path: &str, l: Lang) -> Vec<(String, u32)> {
    let home = home();
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    let deep = home.split('/').filter(|p| !p.is_empty()).count();
    let mut v = Vec::new();
    let inside = deep > 1 && (path == home || path.starts_with(&format!("{home}/")));
    let mut from = 0;
    if parts.first() == Some(&"disk") {
        v.push((tr(l, "disk", "القرص").into(), 0));
        from = 1;
    }
    if inside {
        v.push((tr(l, "home", "المنزل").into(), deep as u32 - 1));
        from = deep;
    }
    for (k, part) in parts.iter().enumerate().skip(from) {
        let known = FOLDERS.iter().find(|f| inside && k == deep && f.0 == *part);
        let name = known.map_or(*part, |f| tr(l, f.1, f.2));
        v.push((name.into(), k as u32));
    }
    v
}

/// How wide the places are with the edge of the window's content, `w` wide.
/// None: the window is too narrow for them.
pub fn side(w: i32) -> Option<i32> {
    (w - 16 >= 640).then_some(8 + SIDE_W + 8)
}

/// What is under the places: the answers of a window that chooses a file.
pub fn foot(f: &Files) -> i32 {
    if f.choose.is_some() { CHOOSE_H + 12 } else { 0 }
}

/// Files (docs/design/glass-2): the tools, the
/// places, the items in their panel, what is selected beside them, the foot.
/// Under 640 points wide the places, the panel and the foot give way.
#[allow(clippy::too_many_arguments)]
pub fn draw(
    s: &mut Canvas,
    hits: &mut Vec<(Rect, Hit)>,
    wi: usize,
    whole: Rect,
    v: &View,
    hover: Hit,
    l: Lang,
    bar_out: &mut Option<Bar>,
) {
    let f = v.f;
    let h = |code: u32| Hit::App(wi, code);
    let (text, soft) = (palette().text, palette().soft);
    let mut c = Rect::new(whole.x + 8, whole.y, whole.w - 16, whole.h - 8);
    if let Some(ch) = &f.choose {
        c.h -= CHOOSE_H;
        let foot = Rect::new(c.x, c.y + c.h + 4, c.w, CHOOSE_H);
        draw_choose(s, hits, wi, foot, v, ch, hover, l);
    }
    let p = Page::new(c, l);
    let small = side(whole.w).is_none();
    // Where the page starts, beside the places.
    let page_x = if small { 0 } else { SIDE_W + 8 };

    // ---- the tools ----
    const Y: i32 = 7;
    const T: i32 = 36;
    const GAP: i32 = 8;
    let mut x = page_x + if small { 3 } else { 10 };
    for (code, sign, on) in [
        (C_BACK, p.back(), !f.back.is_empty()),
        (C_FWD, p.forward(), !f.fwd.is_empty()),
        (C_HOME, Sign::Home, true),
    ] {
        if small && code != C_BACK {
            continue;
        }
        let b = p.at(x, Y, T, T);
        p.button(s, b, Glass::Pill, Some(sign), "", hover == h(code), !on);
        if on {
            hits.push((b, h(code)));
        }
        x += T + GAP;
    }
    let naming = matches!(f.field, Field::NewFolder | Field::Rename);
    let searching = f.field == Field::Search || !f.search.is_empty();
    let trash = f.in_trash();
    let search = |s: &mut Canvas, hits: &mut Vec<(Rect, Hit)>, r: Rect| {
        let on = f.field == Field::Search;
        let hint = tr(l, "Search", "بحث");
        let t = p.field(s, r, &f.search, on && v.focused, Some(Sign::Find), hint);
        hits.push((r, h(C_SEARCH)));
        hits.push((t, Hit::Field(crate::edit::Place::FileSearch(v.id))));
    };
    // From the end: Search, the order, New folder; the path has the rest.
    let mut end = c.w - 3;
    let button = |s: &mut Canvas,
                  hits: &mut Vec<(Rect, Hit)>,
                  end: &mut i32,
                  (code, kind, sign, name, on): (u32, Glass, Sign, &str, bool)| {
        let w = if name.is_empty() {
            T
        } else {
            Page::button_width(true, name)
        };
        let b = p.at(*end - w, Y, w, T);
        p.button(s, b, kind, Some(sign), name, hover == h(code), !on);
        if on {
            hits.push((b, h(code)));
        }
        *end -= w + GAP;
    };
    let wide = c.w >= 860;
    if naming {
        let (sign, name) = if f.field == Field::NewFolder {
            (Sign::Folder, tr(l, "Create", "أنشئ"))
        } else {
            (Sign::Ok, tr(l, "Rename", "أعد التسمية"))
        };
        button(s, hits, &mut end, (C_NEWDIR, Glass::On, sign, name, true));
    } else {
        let new = if trash {
            let t = tr(l, "Empty Trash", "أفرغ المهملات");
            (C_EMPTY_TRASH, Sign::Bin, t, !f.entries.is_empty())
        } else {
            let t = tr(l, "New folder", "مجلد جديد");
            (C_NEWDIR, Sign::Folder, t, true)
        };
        let sort = match f.sort {
            Sort::Name => tr(l, "Name", "الاسم"),
            Sort::Size => tr(l, "Size", "الحجم"),
            Sort::Kind => tr(l, "Type", "النوع"),
        };
        let named = |t: &'static str| if wide { t } else { "" };
        if small {
            let sign = if trash { new.1 } else { Sign::Plus };
            button(s, hits, &mut end, (new.0, Glass::Pill, sign, "", new.3));
            let find = (C_SEARCH, Glass::Pill, Sign::Find, "", true);
            button(s, hits, &mut end, find);
        } else {
            let w = if wide { 210 } else { 160 };
            search(s, hits, p.at(end - w, Y, w, T));
            end -= w + GAP;
            button(
                s,
                hits,
                &mut end,
                (C_SORT, Glass::Pill, Sign::Sort, named(sort), true),
            );
            button(
                s,
                hits,
                &mut end,
                (new.0, Glass::Pill, new.1, named(new.2), new.3),
            );
        }
    }

    // The path, or the name being typed.
    let pb = p.at(x, Y, (end - x).max(40), T);
    let q = p.part(pb);
    if naming {
        let hint = if f.field == Field::Rename {
            tr(l, "New name · Esc to cancel", "الاسم الجديد · Esc للإلغاء")
        } else {
            tr(
                l,
                "Name of the new folder · Esc to cancel",
                "اسم المجلد الجديد · Esc للإلغاء",
            )
        };
        hits.push((pb, h(C_FIELD)));
        let t = p.field(s, pb, &f.name, v.focused, None, hint);
        hits.push((t, Hit::Field(crate::edit::Place::FileName(v.id))));
    } else if small && searching {
        search(s, hits, pb);
    } else {
        let mut parts = if trash {
            // Its folder is the home's `.trash/files`: shown by its name.
            alloc::vec![(String::from(tr(l, "Trash", "المهملات")), 0)]
        } else {
            crumbs(&f.path, l)
        };
        if parts.is_empty() {
            parts.push((tr(l, "System", "النظام").into(), 0));
        }
        if small {
            let name = &parts[parts.len() - 1].0;
            q.start(s, Style::Heading, q.at(6, 0, pb.w - 6, T), name, text);
        } else {
            p.button(s, pb, Glass::Pill, None, "", false, false);
            // Drop parts from the start until the rest fits; "…" stands
            // for them and opens the folder above the first one shown.
            let step = |n: &str, last: bool| {
                let st = if last { Style::Strong } else { Style::Body };
                label_width(st, n) + if last { 0 } else { 20 }
            };
            let all = |v: &[(String, u32)]| -> i32 {
                let last = v.len() - 1;
                v.iter()
                    .enumerate()
                    .map(|(k, a)| step(&a.0, k == last))
                    .sum()
            };
            let mut first = 0;
            while first + 1 < parts.len()
                && all(&parts[first..]) + if first > 0 { 36 } else { 0 } > pb.w - 34
            {
                first += 1;
            }
            if first > 0 {
                parts[first - 1].0 = "…".into();
                first -= 1;
            }
            let mut px = 17;
            let last = parts.len() - 1;
            for (k, (name, code)) in parts.iter().enumerate().skip(first) {
                let st = if k == last {
                    Style::Strong
                } else {
                    Style::Body
                };
                let name = fit(st, name, (pb.w - 17 - px).max(20));
                let w = label_width(st, &name);
                let r = q.at(px - 4, 4, w + 8, T - 8);
                let code = h(C_CRUMB + code);
                if k < last {
                    if hover == code {
                        panes::hovered(s, r, 14);
                    }
                    hits.push((r, code));
                }
                let (ink, low) = if k == last { (text, 1) } else { (soft, 0) };
                q.start(s, st, q.at(px, low, w + 2, T), &name, ink);
                px += w;
                if k < last {
                    let a = q.at(px + 6, 0, 8, T);
                    chevron(s, a.x + 4, a.y + T / 2 + 1, p.rtl, soft);
                    px += 20;
                }
            }
        }
    }

    // ---- the places ----
    const COLS: i32 = 52;
    let foot_h = if small { 0 } else { 28 + 8 };
    let ch = c.h - COLS - foot_h;
    let mut x = 0;
    if !small {
        // From under the title to the foot of the window.
        let ch = c.h;
        let side = p.at(0, 0, SIDE_W, ch);
        let q = p.part(side);
        let all = places(l);
        // Those of the design. The others (where the assistants write, the
        // system's own folders) are in the top bar's Places.
        let shown = |p: &Place| match p.glyph {
            Glyph::Agents | Glyph::Temporary | Glyph::System | Glyph::Projects => None,
            Glyph::Home => Some(Sign::Home),
            Glyph::Desktop => Some(Sign::Desk),
            Glyph::Documents => Some(Sign::Doc),
            Glyph::Downloads => Some(Sign::Down),
            Glyph::Music => Some(Sign::Music),
            Glyph::Pictures => Some(Sign::Picture),
            Glyph::Videos => Some(Sign::Film),
            Glyph::Trash => Some(Sign::Bin),
            Glyph::Disk => Some(Sign::Drive),
            Glyph::Usb => Some(Sign::Usb),
        };
        let list: Vec<_> = all
            .iter()
            .enumerate()
            .filter_map(|(n, p)| shown(p).map(|sign| (n, p, sign)))
            .collect();
        // The place that holds the folder shown: the longest that does.
        let current = list
            .iter()
            .filter(|(_, p, _)| f.path == p.path || f.path.starts_with(&format!("{}/", p.path)))
            .max_by_key(|(_, p, _)| p.path.len())
            .map(|(n, ..)| *n);
        let space = storage().filter(|s| s.0 > 0);
        let store = if space.is_some() && ch > 300 {
            STORE_H
        } else {
            0
        };
        let row = ((ch - store - 2 - 2 * 29) / list.len().max(1) as i32).clamp(26, 34);
        let mut y = 2;
        let mut group = u8::MAX;
        for (n, place, sign) in list {
            if place.group != group {
                group = place.group;
                let head = if group == 0 {
                    tr(l, "Places", "الأماكن")
                } else {
                    tr(l, "Drives", "الأقراص")
                };
                q.start(
                    s,
                    Style::Small,
                    q.at(13, y + 7, SIDE_W - 24, 20),
                    head,
                    soft,
                );
                y += 29;
            }
            if y + row > ch - store {
                break;
            }
            let r = q.at(0, y, SIDE_W, row);
            let code = h(C_PLACE + n as u32);
            let ink = q.side_row(s, r, 9, current == Some(n), hover == code);
            let i = q.part(r);
            let plain = current == Some(n) || crate::panes::behind();
            let tone = if plain { ink } else { accent() };
            s.sign(sign, i.at(12, (row - 18) / 2, 18, 18), tone, 255);
            i.start(
                s,
                Style::Body,
                i.at(41, 0, SIDE_W - 53, row),
                &place.name,
                ink,
            );
            hits.push((r, code));
            y += row;
        }
        // How full the home's disk is.
        if let Some((total, free)) = space
            && store > 0
        {
            let used = total.saturating_sub(free);
            let m = q.at(10, ch - 32, SIDE_W - 20, 5);
            let part = (used * 1000 / total) as u32;
            page::meter(s, &q, m, part, chosen_accent());
            let t = format!(
                "{} {} {} {}",
                tr(l, "Storage:", "المستعمل:"),
                size_text(used),
                tr(l, "of", "من"),
                size_text(total)
            );
            q.start(
                s,
                Style::Small,
                q.at(10, ch - 22, SIDE_W - 20, 20),
                &t,
                text,
            );
        }
        x = page_x;
    }

    // ---- the foot ----
    let shown = f.shown();
    let selected = f.one().and_then(|n| f.entries.get(n).map(|e| (n, e)));
    let info = !small && c.w - x >= 716;
    if !small {
        let y = COLS + ch + 8;
        panes::hair(s, p.at(x, y - 7, c.w + 7 - x, 1));
        let count = if f.search.is_empty() {
            match f.entries.len() {
                1 => String::from(tr(l, "1 item", "عنصر واحد")),
                n if l == Lang::Ar => items(n, l),
                n => format!("{n} items"),
            }
        } else {
            format!("{} {} {}", shown.len(), tr(l, "of", "من"), f.entries.len())
        };
        let seg = p.at(c.w - 10 - 82, y - 1, 82, 30);
        let codes = [C_GRID, C_LIST];
        let on = !f.grid as usize;
        let hot = codes.iter().position(|k| hover == h(*k));
        let at = p.segments(s, seg, &[], &[Sign::Grid, Sign::List], on, hot);
        for (r, code) in at.into_iter().zip(codes) {
            hits.push((r, h(code)));
        }
        let mut end = c.w - 100;
        if !info && f.one().is_some() {
            let r = p.at(end - 34, y - 1, 30, 30);
            let kind = if f.details { Glass::On } else { Glass::Ctl };
            let hot = hover == h(C_INFO);
            p.button(s, r, kind, Some(Sign::Info), "", hot, false);
            hits.push((r, h(C_INFO)));
            end -= 42;
        }
        let line = |x: i32| p.at(x, y + 1, end - x, 28);
        if !f.note.is_empty() {
            let col = if f.good { soft } else { error_text() };
            p.start(s, Style::Small, line(x + 14), &f.note, col);
        } else if naming {
            let t = if f.field == Field::Rename {
                tr(l, "Enter renames it.", "Enter يعيد التسمية.")
            } else {
                tr(l, "Enter makes the folder.", "Enter ينشئ المجلد.")
            };
            p.start(s, Style::Small, line(x + 14), t, soft);
        } else {
            p.start(s, Style::Small, line(x + 14), &count, soft);
            let x = x + 14 + label_width(Style::Small, &count) + 22;
            let t = if f.picks.len() > 1 {
                f.picked_text(l)
            } else if let Some((_, e)) = selected {
                let one = tr(l, "1 selected", "محدد: 1");
                if e.dir {
                    one.into()
                } else {
                    format!("{one} · {}", size_text(e.size))
                }
            } else {
                String::new()
            };
            p.start(s, Style::Small, line(x), &t, soft);
        }
    }

    // ---- the items ----
    let w = c.w - x - if info { INFO_W + 9 } else { 0 };
    let area = p.at(x, COLS, w, ch);
    let q = p.part(area);
    let ticks = f.choose.is_none();
    hits.push((area, h(C_EMPTY)));
    let saved = s.clip;
    s.clip = area.grow(-1).intersect(&saved);
    if shown.is_empty() {
        let t = if !f.search.is_empty() {
            format!(
                "{} \"{}\".",
                tr(l, "Nothing here has", "لا شيء هنا فيه"),
                f.search.text()
            )
        } else if trash {
            String::from(tr(l, "The Trash is empty.", "المهملات فارغة."))
        } else {
            String::from(tr(l, "This folder is empty.", "هذا المجلد فارغ."))
        };
        q.start(s, Style::Body, q.at(24, 20, w - 48, 24), &t, soft);
    } else if f.grid && !small {
        const PAD: i32 = 14;
        let cols = ((w - 2 * PAD + GAP) / (CELL_W + GAP)).max(1);
        let cw = (w - 2 * PAD - (cols - 1) * GAP) / cols;
        let rows = (shown.len() as i32 + cols - 1) / cols;
        let step = CELL_H + GAP;
        let fits = ((ch - 2 * PAD + GAP + 40) / step).max(1);
        let first = v.scroll.clamp(0, (rows - fits).max(0));
        *bar_out = Some(Bar {
            track: q.at(w - 14, 10, 12, ch - 20),
            total: rows,
            visible: fits,
            pos: first,
            step: 1,
        });
        for (k, &i) in shown.iter().enumerate().skip((first * cols) as usize) {
            let (row, col) = (k as i32 / cols - first, k as i32 % cols);
            let y = PAD + row * step;
            if y >= ch {
                break;
            }
            let cell = q.at(PAD + col * (cw + GAP), y, cw, CELL_H);
            let e = &f.entries[i];
            let code = h(C_ROW + i as u32);
            let tick = h(C_TICK + i as u32);
            let (picked, under) = (f.picks.contains(&i), hover == code || hover == tick);
            if picked {
                panes::chosen(s, cell, 13);
            } else if under {
                panes::hovered(s, cell, 13);
            }
            let (tw, th) = thumbs::SMALL;
            let r = Rect::new(cell.x + (cw - tw) / 2, cell.y + 27, tw, th);
            entry_icon(s, &f.path, e, r, 9);
            let name = fit(Style::Body, &e.name, cw - 12);
            s.label_center(Style::Body, cell.x, cw, r.y + th + 10, &name, text);
            hits.push((cell, code));
            // Only where the pointer is, or while several are selected.
            if ticks && (under || (picked && f.picks.len() > 1)) {
                let r = q.part(cell).at(4, 4, 28, 28);
                draw_tick(s, r, picked, hover == tick);
                hits.push((r, tick));
            }
        }
    } else {
        // Rows: the picture, the name, and what there is room for.
        let head = if w >= 560 { 30 } else { 0 };
        let inner = w - 14;
        let at = |n: i32| inner * n / 100;
        let (x1, x2, x3) = (at(48), at(64), at(82));
        if head > 0 {
            for (x, name) in [
                (61, tr(l, "Name", "الاسم")),
                (x1, tr(l, "Size", "الحجم")),
                (x2, tr(l, "Owner", "المالك")),
                (x3, tr(l, "Access", "الوصول")),
            ] {
                q.start(s, Style::Small, q.at(7 + x, 7, 140, 24), name, soft);
            }
            panes::hair(s, q.at(16, 33, w - 32, 1));
        }
        let top = 7 + head;
        let fits = ((ch - top - 7 + 20) / ROW_H).max(1);
        let first = v.scroll.clamp(0, (shown.len() as i32 - fits).max(0));
        *bar_out = Some(Bar {
            track: q.at(w - 14, top, 12, ch - top - 10),
            total: shown.len() as i32,
            visible: fits,
            pos: first,
            step: 2,
        });
        for (k, &i) in shown.iter().skip(first as usize).enumerate() {
            let y = top + k as i32 * ROW_H;
            if y >= ch {
                break;
            }
            let e = &f.entries[i];
            let row = q.at(7, y, inner, ROW_H);
            let code = h(C_ROW + i as u32);
            let tick = h(C_TICK + i as u32);
            let (picked, under) = (f.picks.contains(&i), hover == code || hover == tick);
            if picked {
                panes::chosen(s, row, 11);
            } else if under {
                panes::hovered(s, row, 11);
            }
            let r = q.part(row);
            entry_icon(s, &f.path, e, r.at(9, 7, 40, 32), 6);
            let size = if e.dir {
                String::from(if head > 0 {
                    ""
                } else {
                    tr(l, "folder", "مجلد")
                })
            } else {
                size_text(e.size)
            };
            hits.push((row, code));
            if head > 0 {
                r.start(s, Style::Body, r.at(61, 0, x1 - 71, ROW_H), &e.name, text);
                r.start(s, Style::Body, r.at(x1, 0, x2 - x1 - 8, ROW_H), &size, soft);
                let owner = owner_name(e.owner, l);
                r.start(
                    s,
                    Style::Body,
                    r.at(x2, 0, x3 - x2 - 8, ROW_H),
                    &owner,
                    soft,
                );
                let mode = os::mode_text(e.mode);
                r.start(
                    s,
                    Style::Body,
                    r.at(x3, 0, inner - x3 - 12, ROW_H),
                    &mode,
                    soft,
                );
            } else {
                let sw = label_width(Style::Small, &size);
                let ink = if picked { text } else { palette().muted };
                r.end(
                    s,
                    Style::Small,
                    r.at(inner - 15 - sw, 0, sw + 2, ROW_H),
                    &size,
                    ink,
                );
                let room = inner - 61 - sw - 27;
                r.start(s, Style::Body, r.at(61, 0, room, ROW_H), &e.name, text);
            }
            // Only where the pointer is, or while several are selected.
            if ticks && (under || (picked && f.picks.len() > 1)) {
                let r = r.at(0, 9, 28, 28);
                draw_tick(s, r, picked, hover == tick);
                hits.push((r, tick));
            }
        }
    }
    s.clip = saved;

    if let Some(b) = f.band {
        let b = b.intersect(&area);
        s.round_rect(b, 4, accent(), 50);
        s.round_outline(b, 4, accent(), 220);
    }

    // ---- what is selected ----
    // Information only: what can be done is in the right-click menu.
    if info || (!small && f.details && selected.is_some()) {
        let d = p.at(c.w - INFO_W, COLS, INFO_W, ch);
        if !info {
            panes::shadow(s, d, 12, gui::look::SHADOW_CARD);
            page::card(s, d);
        } else {
            panes::hair(s, p.at(c.w - INFO_W - 5, COLS, 1, ch));
        }
        // The panel takes clicks over the items under it.
        hits.push((d, h(C_CANCEL)));
        draw_info(s, &p.part(d), f, selected.map(|(_, e)| e));
    }

    // ---- the question, over all of the window ----
    if f.emptying {
        let body = if l == Lang::Ar {
            format!(
                "كل ما فيها ({}) يُحذف نهائيًا. لا يمكن التراجع.",
                f.entries.len()
            )
        } else {
            format!(
                "Everything in it ({}) is deleted for good. This cannot be undone.",
                f.entries.len()
            )
        };
        let title = tr(l, "Empty the Trash?", "إفراغ المهملات؟");
        dialog(s, hits, wi, whole, title, &body, hover, l);
    } else if f.confirm && f.picks.len() > 1 {
        let n = items(f.picks.len(), l);
        let title = if l == Lang::Ar {
            format!("حذف {n} نهائيًا؟")
        } else {
            format!("Delete {n} for good?")
        };
        let body = tr(
            l,
            "They are deleted, folders with everything in them, not moved to the Trash. This cannot be undone.",
            "تُحذف، والمجلدات بكل ما فيها، ولا تُنقل إلى المهملات. لا يمكن التراجع.",
        );
        dialog(s, hits, wi, whole, &title, body, hover, l);
    } else if let Some((_, e)) = selected.filter(|_| f.confirm) {
        let title = if l == Lang::Ar {
            format!("حذف {} نهائيًا؟", quoted(&e.name))
        } else {
            format!("Delete {} for good?", quoted(&e.name))
        };
        let body = if e.dir {
            tr(
                l,
                "The folder and everything in it are deleted. This cannot be undone.",
                "يُحذف المجلد وكل ما فيه. لا يمكن التراجع.",
            )
        } else {
            tr(
                l,
                "It is deleted, not moved to the Trash. This cannot be undone.",
                "يُحذف ولا يُنقل إلى المهملات. لا يمكن التراجع.",
            )
        };
        dialog(s, hits, wi, whole, &title, body, hover, l);
    }
}

/// What agents may do with a file. Each runs as a user of its own, so what
/// "others" may do is what they may do, except the agent that owns it (its
/// home and what it made). The kernel hides the secrets only from sandboxed
/// agents (the Assistant is one): one started with `agent` from a program
/// that is not sandboxed reads what the rights allow.
fn agents_may(e: &Entry, full: &str, l: Lang) -> (&'static str, u32) {
    let (ok, warn) = (success_text(), warning_text());
    if full.starts_with("/tmp/") || full.starts_with("/disk/agents/assistant/") {
        (
            tr(l, "may change it (asks you)", "قد يغيّرونه (بعد سؤالك)"),
            warn,
        )
    } else if e.owner >= FIRST_AGENT_UID {
        (tr(l, "its agent may change it", "وكيله قد يغيّره"), warn)
    } else if e.mode & 0o4 == 0 {
        (tr(l, "cannot read it", "لا يقرؤونه"), ok)
    } else if secret(full) {
        (tr(l, "hidden if sandboxed", "مخفي عن المعزولين منهم"), ok)
    } else {
        (tr(l, "can only read it", "يقرؤونه فقط"), ok)
    }
}

/// The panel beside the items: the picture of what is selected, its name,
/// and what is known about it.
fn draw_info(s: &mut Canvas, p: &Page, f: &Files, selected: Option<&Entry>) {
    let l = p.l;
    let (w, text, soft) = (p.c.w, palette().text, palette().soft);
    let (pw, ph) = thumbs::LARGE;
    let pic = p.at((w - pw) / 2, 12, pw, ph);
    let say = |s: &mut Canvas, y: i32, t: &str| {
        for (n, line) in crate::wrap(Style::Small, t, w - 28).iter().enumerate() {
            s.label_center(
                Style::Small,
                p.c.x,
                w,
                p.c.y + y + n as i32 * 19,
                line,
                soft,
            );
        }
    };
    if f.picks.len() > 1 {
        // The first few, one over the other, then how many and how big.
        for (n, i) in f.picks.iter().take(3).enumerate().rev() {
            if let Some(e) = f.entries.get(*i) {
                let n = n as i32;
                let at = Rect::new(pic.x + 24 + n * 14, pic.y + 14 + n * 9, 110, 69);
                entry_icon(s, &f.path, e, at, 8);
            }
        }
        let t = fit(Style::Strong, &f.picked_text(l), w - 16);
        s.label_center(Style::Strong, p.c.x, w, pic.y + ph + 9, &t, text);
        let t = if f.in_trash() {
            tr(
                l,
                "Right-click one of them to restore them all, or delete them for good.",
                "انقر بالزر الأيمن على أحدها لتستعيدها كلها أو تحذفها نهائيًا.",
            )
        } else {
            tr(
                l,
                "Right-click one of them to copy, move or delete them all.",
                "انقر بالزر الأيمن على أحدها لنسخها كلها أو نقلها أو حذفها.",
            )
        };
        return say(s, 164, t);
    }
    let Some(e) = selected else {
        let t = if f.in_trash() {
            s.sign(
                Sign::Bin,
                Rect::new(pic.x + (pw - 60) / 2, pic.y + 26, 60, 60),
                soft,
                255,
            );
            tr(
                l,
                "What you delete in your home waits here until the Trash is emptied. Right-click something to restore it.",
                "ما تحذفه في منزلك ينتظر هنا حتى تُفرغ المهملات. انقر بالزر الأيمن على شيء لتستعيده.",
            )
        } else {
            folder(s, pic.x + (pw - 96) / 2, pic.y + 18, 96);
            tr(
                l,
                "Select a file to see who can use it.",
                "اختر ملفًا لترى من يستطيع استخدامه.",
            )
        };
        return say(s, 136, t);
    };
    let full = join(&f.path, &e.name);
    let picture = (!e.dir && is_picture(&e.name))
        .then(|| thumbs::get(&full, e.size))
        .flatten();
    match &picture {
        Some(t) => t.draw(s, pic, 9),
        None => entry_icon(s, &f.path, e, Rect::new(pic.x, pic.y + 14, pw, 84), 9),
    }
    let name = fit(Style::Strong, &e.name, w - 16);
    s.label_center(Style::Strong, p.c.x, w, pic.y + ph + 9, &name, text);

    let owner = (tr(l, "Owner", "المالك"), owner_name(e.owner, l), text);
    let mut rows = Vec::new();
    if f.in_trash() {
        // Where it was ("Home/Documents" in the home), and when it was
        // deleted.
        let (was, when) = e.was.clone().unwrap_or_default();
        let dir = match was.rfind('/') {
            Some(0) => String::from("/"),
            Some(i) => String::from(&was[..i]),
            None => String::from(tr(l, "not known", "غير معروف")),
        };
        let dir = match dir.strip_prefix(home().as_str()) {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => {
                format!("{}{}", tr(l, "Home", "المنزل"), rest)
            }
            _ => dir,
        };
        rows.push((tr(l, "Was in", "كان في"), dir, text));
        rows.push((tr(l, "Deleted", "حُذف في"), when, text));
        rows.push(owner);
    } else {
        if !e.dir {
            rows.push((tr(l, "Size", "الحجم"), size_text(e.size), text));
        }
        if let Some(t) = &picture {
            let size = format!("{} × {}", t.w, t.h);
            rows.push((tr(l, "Picture", "الصورة"), size, text));
        }
        rows.push(owner);
        let (may, ink) = agents_may(e, &full, l);
        rows.push((tr(l, "Agents", "الوكلاء"), may.into(), ink));
    }
    // In a low window the first rows give way, never the agents'.
    const STEP: i32 = 47;
    let top = 12 + ph + 9 + 19 + 9;
    let room = ((p.c.h - top - 6) / STEP).max(0) as usize;
    let mut y = top;
    let skip = rows.len().saturating_sub(room);
    for (k, val, ink) in rows.into_iter().skip(skip) {
        p.start(s, Style::Small, p.at(15, y, w - 30, 18), k, soft);
        p.start(s, Style::Body, p.at(15, y + 18, w - 30, 20), &val, ink);
        y += STEP;
    }
    if !f.in_trash() && protected(&full, &home()) && y + 44 < p.c.h {
        let t = tr(
            l,
            "Part of the system: Files does not change it.",
            "من ملفات النظام: لا تغيّره نافذة الملفات.",
        );
        say(s, p.c.h - 48, t);
    }
}

/// The round tick of an item: empty until the item is selected.
fn draw_tick(s: &mut Canvas, r: Rect, on: bool, hot: bool) {
    let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
    if on {
        s.disc(x, y, 9, chosen_accent(), 255);
        s.ring(x, y, 10, 1, WHITE, 200, |_, _| false);
        s.line(x - 4, y, x - 1, y + 3, 2, WHITE);
        s.line(x - 1, y + 3, x + 4, y - 3, 2, WHITE);
    } else {
        s.disc(x, y, 9, palette().window, 200);
        let ink = if hot { accent() } else { palette().soft };
        s.ring(x, y, 10, 2, ink, 255, |_, _| false);
    }
}

/// "›" between two parts of the path; to the left in Arabic.
fn chevron(s: &mut Canvas, x: i32, y: i32, left: bool, c: u32) {
    let k = if left { -1 } else { 1 };
    s.line(x - 2 * k, y - 4, x + 2 * k, y, 1, c);
    s.line(x + 2 * k, y, x - 2 * k, y + 4, 1, c);
}

fn owner_name(uid: u32, l: Lang) -> String {
    if uid == 0 {
        return tr(l, "system", "النظام").into();
    }
    CACHE
        .lock()
        .as_ref()
        .and_then(|c| {
            c.users
                .iter()
                .find(|u| u.uid == uid)
                .map(|u| u.name.clone())
        })
        .unwrap_or_else(|| format!("{}", uid))
}

/// Where the USB drive `name` is.
fn drive(name: &str) -> String {
    join("/media", name)
}

pub fn mounted_media() -> Vec<String> {
    CACHE
        .lock()
        .as_ref()
        .map(|c| c.media.clone())
        .unwrap_or_default()
}
