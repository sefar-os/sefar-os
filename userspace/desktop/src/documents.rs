// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The text editor and the picture viewer, and the files they work on; and
//! the calculator, which has none.
//!
//! They run isolated (`os::spawn_isolated`): they can open no file, reach
//! no network and start nothing. The desktop connects their window, gives
//! them the one file the person opened (the viewer: the pictures beside it
//! too, to read only), and writes what the editor saves, with the rights of
//! the person logged in. So a picture made to break the viewer reaches
//! nothing else of theirs.
//!
//! An installed app whose `sefar.toml` says which files it opens
//! (`opens = ["xlsx", "csv"]`) runs the same way: it is given the file the
//! person opened, and saves through the desktop. For such an app the desktop
//! also keeps a safety copy of work not saved yet (`Ask::Draft`), in a
//! folder only that person reads, and hands it back after a crash.

use crate::files::{self, Files};
use crate::wayland::Ask;
use crate::*;
use alloc::rc::Rc;

pub const EDITOR_ID: &str = "org.sefar.editor";
pub const IMAGES_ID: &str = "org.sefar.images";
pub const CALCULATOR_ID: &str = "org.sefar.calculator";

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Tool {
    Editor,
    Images,
    Calculator,
    /// An installed app that works on files.
    App(Rc<Opener>),
}

/// An installed app that works on the person's files.
#[derive(PartialEq, Eq, Debug)]
pub struct Opener {
    pub id: String,
    pub program: String,
    pub en: String,
    pub ar: String,
    /// The kinds it works on, by extension.
    pub opens: Vec<String>,
}

impl Tool {
    pub fn id(&self) -> &str {
        match self {
            Tool::Editor => EDITOR_ID,
            Tool::Images => IMAGES_ID,
            Tool::Calculator => CALCULATOR_ID,
            Tool::App(a) => &a.id,
        }
    }

    pub fn program(&self) -> &str {
        match self {
            Tool::Editor => "/bin/editor",
            Tool::Images => "/bin/images",
            Tool::Calculator => "/bin/calculator",
            Tool::App(a) => &a.program,
        }
    }

    pub fn name(&self, l: Lang) -> &str {
        match self {
            Tool::Editor => tr(l, "Text Editor", "محرر النصوص"),
            Tool::Images => tr(l, "Images", "الصور"),
            Tool::Calculator => tr(l, "Calculator", "الحاسبة"),
            Tool::App(a) if l == Lang::Ar => &a.ar,
            Tool::App(a) => &a.en,
        }
    }

    /// The system's tool whose program this is: an installed app with the
    /// calculator's name is not one.
    pub fn of(program: &str) -> Option<Tool> {
        [Tool::Editor, Tool::Images, Tool::Calculator]
            .into_iter()
            .find(|t| t.program() == program)
    }
}

/// One of them, running.
pub struct Doc {
    /// Its connection's number in the window server.
    client: u32,
    pid: u64,
    pub tool: Tool,
    /// The file it works on; None: a new text.
    pub path: Option<String>,
    /// The pictures of that file's folder, by name.
    beside: Vec<String>,
    /// It has changes that are not saved.
    pub changed: bool,
    /// Text waiting for the person to choose a place for it, and whether it
    /// is a copy only: the program goes on with the file it has.
    waiting: Option<(Vec<u8>, bool)>,
    /// The name of its safety copy, once it has one.
    draft: Option<String>,
    /// When it was last asked to close, and when it last did anything.
    asked: u64,
    heard: u64,
}

/// A window that will not close is asked again after this long, then ended.
const STUCK_MS: u64 = 3000;

impl Ui {
    /// The tools that are running, by their processes.
    pub fn document_programs(&self) -> impl Iterator<Item = (u64, String)> {
        self.docs.iter().map(|d| (d.pid, d.tool.id().into()))
    }

    /// Open `path` in a tool of its own, or bring forward the window that
    /// has it. None: an empty one.
    pub fn open_document(&mut self, tool: Tool, path: Option<String>) {
        if let Some(d) = self
            .docs
            .iter()
            .find(|d| d.tool == tool && path.is_some() && d.path == path)
            && let Some(i) = self.window_of(d.client)
        {
            self.wins[i].minimized = false;
            self.raise(i);
            return;
        }
        let Some(wl) = &mut self.wl else { return };
        let Ok((client, fd)) = wl.connect() else {
            return;
        };
        let name = String::from(tool.program());
        let name = name.as_str();
        let lang = if self.lang == Lang::Ar {
            "--ar"
        } else {
            "--en"
        };
        // Its messages go where the desktop's own do; nothing else is its.
        let fds = [(1, 1), (2, 2), (fd, 3)];
        let started = self.start_as_person(|_| os::spawn_isolated(name, &[name, lang], &fds));
        let _ = os::close(fd);
        let Ok(pid) = started else {
            if let Some(wl) = &mut self.wl {
                wl.disconnect(client);
            }
            let t = self.t("The app could not start", "تعذّر تشغيل التطبيق");
            self.say(t.into(), 4000);
            return;
        };
        self.zombies.push(pid);
        if !self.launched.iter().any(|l| l == tool.id()) {
            self.launched.push(tool.id().into());
        }
        if !self.user_apps.iter().any(|a| a.id == tool.id()) {
            self.load_user_apps();
        }
        self.docs.push(Doc {
            client,
            pid,
            tool,
            path,
            beside: Vec::new(),
            changed: false,
            draft: None,
            waiting: None,
            asked: 0,
            heard: os::uptime_ms(),
        });
    }

    /// After a click or a key in Files: open what it says, or take what was
    /// chosen for a program.
    pub fn files_opened(&mut self, i: usize) {
        let App::Files(f) = &mut self.wins[i].app else {
            return;
        };
        if let Some(ask) = f.ask.take() {
            let id = self.wins[i].id;
            return self.start_job(ask, id);
        }
        if let Some((tool, path)) = f.open.take() {
            return self.open_document(tool, Some(path));
        }
        if let Some(chosen) = f.chosen.take()
            && let Some(client) = f.chooses()
        {
            self.wins.remove(i);
            let path = match chosen {
                files::Chosen::File(p) => Some(p),
                files::Chosen::Nothing => None,
            };
            self.file_chosen(client, path);
        }
    }

    fn doc_at(&self, client: u32) -> Option<usize> {
        self.docs.iter().position(|d| d.client == client)
    }

    fn window_of(&self, client: u32) -> Option<usize> {
        self.wins
            .iter()
            .position(|w| matches!(w.app, App::Wayland(k) if k.client == client))
    }

    /// The document of window `i`, if it is one of these tools.
    pub fn doc_of(&self, i: usize) -> Option<&Doc> {
        let App::Wayland(k) = self.wins.get(i)?.app else {
            return None;
        };
        self.docs.iter().find(|d| d.client == k.client)
    }

    /// It drew something: it is not stuck.
    pub fn heard_from(&mut self, client: u32) {
        if let Some(d) = self.doc_at(client) {
            self.docs[d].heard = os::uptime_ms();
        }
    }

    /// The person closes window `i`. True: the program is asked, and its
    /// window stays until it ends (it may have changes to save).
    pub fn close_document(&mut self, i: usize) -> bool {
        let App::Wayland(k) = self.wins[i].app else {
            return false;
        };
        let Some(d) = self.doc_at(k.client) else {
            return false;
        };
        let now = os::uptime_ms();
        let d = &mut self.docs[d];
        if d.asked != 0 && d.heard < d.asked && now > d.asked + STUCK_MS {
            // It did not even draw since: end it.
            let _ = os::kill(d.pid);
            return false;
        }
        d.asked = now;
        if let Some(wl) = &mut self.wl {
            wl.close(k);
        }
        true
    }

    /// End them all, without asking (logging out).
    pub fn end_documents(&mut self) {
        for d in core::mem::take(&mut self.docs) {
            let _ = os::kill(d.pid);
        }
    }

    /// The person leaves (log out, restart, shut down) with text that is
    /// not saved: true the first time, and says so; pressed again soon, it
    /// is lost.
    pub fn text_would_be_lost(&mut self) -> bool {
        let now = os::uptime_ms();
        let Some(client) = self.docs.iter().find(|d| d.changed).map(|d| d.client) else {
            return false;
        };
        if now < self.leave_until {
            return false;
        }
        self.leave_until = now + 10_000;
        self.panel = Panel::None;
        if let Some(i) = self.window_of(client) {
            self.wins[i].minimized = false;
            self.raise(i);
        }
        let t = self.t(
            "Some text is not saved. Do it again to leave without it.",
            "يوجد نص لم يُحفظ. كرّر الأمر لتخرج من دونه.",
        );
        self.say(t.into(), 8000);
        true
    }

    /// One of the programs ended.
    pub fn document_left(&mut self, client: u32) {
        self.docs.retain(|d| d.client != client);
        // The window asking for its file has nobody to answer.
        self.wins
            .retain(|w| !matches!(&w.app, App::Files(f) if f.asks_for(client)));
    }

    pub fn document_ask(&mut self, client: u32, ask: Ask) {
        let Some(n) = self.doc_at(client) else { return };
        self.docs[n].heard = os::uptime_ms();
        // The viewer only looks: one broken by a picture gets nothing
        // written, whatever it asks for.
        if self.docs[n].tool == Tool::Calculator {
            return; // it has no file
        }
        if self.docs[n].tool == Tool::Images
            && !matches!(ask, Ask::Ready | Ask::Open | Ask::Show(_) | Ask::Peek(_))
        {
            os::audit("the picture viewer asked to write: refused");
            return;
        }
        match ask {
            Ask::Ready => {
                self.as_person();
                self.docs[n].look_beside();
                self.as_system();
                // Without a file, the editor begins a new text by itself.
                if self.docs[n].path.is_some() {
                    self.give_document(n);
                }
                self.offer_draft(n);
            }
            Ask::Open => self.choose_file(n, None),
            Ask::Save(data) => match (data, self.docs[n].path.clone()) {
                (Some(data), Some(path)) => self.save_document(n, &path, &data, false),
                (Some(data), None) => {
                    self.docs[n].waiting = Some((data, false));
                    self.choose_file(n, Some(String::new()));
                }
                (None, _) => self.answer_save(client, 1, ""),
            },
            Ask::SaveAs(Some(data), name) => {
                self.docs[n].waiting = Some((data, false));
                self.choose_file(n, Some(name));
            }
            Ask::Export(Some(data), name) => {
                self.docs[n].waiting = Some((data, true));
                self.choose_file(n, Some(name));
            }
            Ask::SaveAs(None, _) | Ask::Export(None, _) => self.answer_save(client, 1, ""),
            Ask::Draft(data) => self.keep_draft(n, data),
            Ask::Show(i) => {
                let d = &mut self.docs[n];
                if let Some(name) = d.beside.get(i as usize)
                    && let Some(dir) = d.path.as_deref().map(folder_of)
                {
                    d.path = Some(files::join(dir, name));
                    self.give_document(n);
                }
            }
            Ask::Peek(i) => {
                let d = &self.docs[n];
                let name = d.beside.get(i as usize);
                let dir = d.path.as_deref().map(folder_of);
                self.as_person();
                let fd = name
                    .zip(dir)
                    .and_then(|(name, dir)| open_file(&files::join(dir, name)));
                self.as_system();
                match &mut self.wl {
                    Some(wl) => wl.give_peek(client, i, fd),
                    None => drop(fd.map(os::close)),
                }
            }
            Ask::Changed(on) => self.docs[n].changed = on,
            Ask::Fresh => {
                let d = &mut self.docs[n];
                d.path = None;
                d.changed = false;
                d.draft = None;
            }
        }
    }

    fn answer_save(&mut self, client: u32, how: u32, name: &str) {
        if let Some(wl) = &mut self.wl {
            wl.give_saved(client, how, name);
        }
    }

    /// Hand a program the file it works on now, open.
    fn give_document(&mut self, n: usize) {
        let d = &self.docs[n];
        let (client, Some(path)) = (d.client, d.path.clone()) else {
            return;
        };
        let name = name_of(&path);
        let count = d.beside.len().max(1);
        let index = d.beside.iter().position(|b| b == name).unwrap_or(0);
        self.as_person();
        let fd = open_file(&path);
        let writes = os::open(&path, os::o::WRITE).map(os::close).is_ok();
        self.as_system();
        let id = d.tool.id();
        os::audit(&format!("{id} was given a file the person opened"));
        if let Some(wl) = &mut self.wl {
            wl.give(client, name, !writes, (index as u32, count as u32), fd);
        }
    }

    /// `copy`: what the program works on stays the file it has.
    fn save_document(&mut self, n: usize, path: &str, data: &[u8], copy: bool) {
        let client = self.docs[n].client;
        self.as_person();
        let saved = write_over(path, data);
        self.as_system();
        let who = match &self.docs[n].tool {
            Tool::App(a) => a.id.as_str(),
            _ => "the text editor",
        };
        os::audit(&match saved {
            Ok(()) => format!("a file was saved for {who}"),
            Err(_) => format!("a file could not be saved for {who}"),
        });
        if saved.is_ok() && !copy {
            self.docs[n].path = Some(path.into());
        }
        // Files shows a new file at once.
        self.refresh_files(folder_of(path), &[]);
        let how = u32::from(saved.is_err());
        self.answer_save(client, how, name_of(path));
    }

    /// Let the person choose a file for a program; `save`: a place for its
    /// text, with the name to offer.
    fn choose_file(&mut self, n: usize, save: Option<String>) {
        let client = self.docs[n].client;
        let asked = |w: &Win| matches!(&w.app, App::Files(f) if f.asks_for(client));
        if let Some(i) = self.wins.iter().position(asked) {
            self.raise(i);
            return;
        }
        let kinds = match &self.docs[n].tool {
            Tool::Images => files::Kinds::Pictures,
            Tool::App(a) => {
                // A copy may be of another kind (a CSV file): the one the
                // program offers.
                let mut kinds = a.opens.clone();
                if let Some(e) = save.as_deref().map(files::ext)
                    && sefar_manifest::valid_extension(&e)
                    && !kinds.contains(&e)
                {
                    kinds.push(e);
                }
                files::Kinds::Only(kinds)
            }
            _ => files::Kinds::Any,
        };
        let dir = self.docs[n].path.as_deref().map(folder_of);
        self.as_person();
        let f = Files::choosing(client, save, kinds, dir);
        self.as_system();
        let wa = self.work_area();
        let (cw, ch) = ((wa.w - 80).clamp(340, 820), (wa.h - 100).clamp(260, 500));
        self.place(A_FILES, App::Files(f), cw, ch);
    }

    /// The person chose `path` in the window `Files::choosing` made (which
    /// closes), or closed it.
    pub fn file_chosen(&mut self, client: u32, path: Option<String>) {
        if self.pref_file(client, path.as_deref()) {
            return;
        }
        let Some(n) = self.doc_at(client) else { return };
        match (self.docs[n].waiting.take(), path) {
            (Some((data, copy)), Some(path)) => self.save_document(n, &path, &data, copy),
            (Some(_), None) => self.answer_save(client, 2, ""),
            (None, Some(path)) => {
                self.docs[n].path = Some(path);
                self.docs[n].changed = false;
                self.as_person();
                self.docs[n].look_beside();
                self.as_system();
                self.docs[n].draft = None;
                self.give_document(n);
                self.offer_draft(n);
            }
            (None, None) => {}
        }
        if let Some(i) = self.window_of(client) {
            self.raise(i);
        }
    }
}

/// The safety copies: work not saved yet of the installed apps that work on
/// files. Two files each: `NAME.data`, what the app handed over, and
/// `NAME.info`, the path of its file (empty: never saved) and the time.
/// They go when the app saves or closes as it should, so one that is there
/// when a file opens was left by a crash or a power cut.
impl Ui {
    fn drafts() -> String {
        files::join(&files::home(), ".sefar-drafts")
    }

    /// Keep `data` as the safety copy of document `n`; None: it is not
    /// needed any more.
    fn keep_draft(&mut self, n: usize, data: Option<Vec<u8>>) {
        let d = &mut self.docs[n];
        let Tool::App(app) = &d.tool else { return };
        let name = match (&d.draft, &data) {
            (Some(name), _) => name.clone(),
            (None, None) => return,
            (None, Some(_)) => match &d.path {
                Some(path) => draft_name(&app.id, path),
                None => draft_name(&app.id, &format!("{}:{}", d.pid, os::uptime_ms())),
            },
        };
        d.draft = data.is_some().then(|| name.clone());
        let path = d.path.clone().unwrap_or_default();
        self.as_person();
        let dir = Self::drafts();
        let at = |end: &str| files::join(&dir, &format!("{name}.{end}"));
        match data {
            Some(data) => {
                let _ = os::mkdir(&dir).and_then(|()| os::chmod(&dir, 0o700));
                let (y, mo, day, h, m, _) = os::local_time();
                let info = format!("{path}\n{y}-{mo:02}-{day:02} {h:02}:{m:02}\n");
                // The copy first: without its info it is not offered.
                let kept = !os::is_link(&dir)
                    && write_over(&at("data"), &data).is_ok()
                    && write_over(&at("info"), info.as_bytes()).is_ok();
                if !kept {
                    os::println!("[apps] a safety copy could not be kept");
                }
            }
            None => {
                let _ = os::unlink(&at("info"));
                let _ = os::unlink(&at("data"));
            }
        }
        self.as_system();
    }

    /// Hand document `n` the safety copy left of it, if there is one.
    fn offer_draft(&mut self, n: usize) {
        let d = &self.docs[n];
        let Tool::App(app) = &d.tool else { return };
        let path = d.path.clone().unwrap_or_default();
        let used: Vec<&String> = self.docs.iter().filter_map(|d| d.draft.as_ref()).collect();
        self.as_person();
        let dir = Self::drafts();
        let start = format!("{}-", app.id);
        let found = os::readdir(&dir)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(_, f)| Some(String::from(f.strip_suffix(".info")?)))
            .filter(|f| f.starts_with(&start) && !used.contains(&f))
            .find_map(|f| {
                let info = os::users::read_file(&files::join(&dir, &format!("{f}.info")))?;
                let (of, at) = info.trim_end().rsplit_once('\n')?;
                (of == path).then(|| (f, String::from(at)))
            });
        let fd = found
            .as_ref()
            .and_then(|(f, _)| open_file(&files::join(&dir, &format!("{f}.data"))));
        self.as_system();
        let client = d.client;
        if let (Some((name, at)), Some(fd)) = (found, fd) {
            self.docs[n].draft = Some(name);
            if let Some(wl) = &mut self.wl {
                wl.give_draft(client, &at, fd);
            }
        }
    }
}

/// A name for the safety copy of `what`, of the app `id`.
fn draft_name(id: &str, what: &str) -> String {
    // FNV-1a: it only has to keep two files of one person apart, and the
    // path itself is checked against the one in the info file.
    let h = what.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100_0000_01b3)
    });
    format!("{id}-{h:016x}")
}

impl Doc {
    pub fn name(&self) -> Option<&str> {
        self.path.as_deref().map(name_of)
    }

    /// The viewer goes through the pictures of its file's folder.
    fn look_beside(&mut self) {
        self.beside.clear();
        let (Tool::Images, Some(path)) = (&self.tool, &self.path) else {
            return;
        };
        let mut names: Vec<String> = os::readdir(folder_of(path))
            .unwrap_or_default()
            .into_iter()
            .filter(|(k, n)| *k != 'd' && !n.starts_with('.') && files::is_picture(n))
            .map(|(_, n)| n)
            .collect();
        // One whose name says something else, opened all the same.
        let name = name_of(path);
        if !names.iter().any(|n| n == name) {
            names.push(name.into());
        }
        names.sort_by_key(|n| n.to_lowercase());
        self.beside = names;
    }
}

fn name_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn folder_of(path: &str) -> &str {
    match path.rfind('/') {
        Some(0) | None => "/",
        Some(i) => &path[..i],
    }
}

/// A file (nothing else: a device might never end) open for reading.
pub fn open_file(path: &str) -> Option<u64> {
    let is_file = os::stat(path).is_ok_and(|s| s.kind == 1);
    is_file.then(|| os::open(path, os::o::READ).ok()).flatten()
}

/// Put `data` in the file `path`: in a new file beside it first, which then
/// takes its name, so that whatever happens one of the two is whole: also if
/// the power goes meanwhile (`scripts/test-save-power.py`).
pub fn write_over(path: &str, data: &[u8]) -> os::Result<()> {
    let write = |to: &str| {
        let fd = os::open(to, os::o::WRITE | os::o::CREATE | os::o::TRUNCATE)?;
        let r = write_all(fd, data).and_then(|()| os::fsync(fd));
        let _ = os::close(fd);
        r
    };
    let new = files::join(
        folder_of(path),
        &format!(".{}.{:x}{NEW}", name_of(path), os::uptime_ms()),
    );
    // Into the file itself only where its name must stay with it: behind a
    // link, another person's, or in a folder where nothing new can be made.
    let old = os::perm(path).ok();
    if old.is_some() {
        let made = os::open(&new, os::o::WRITE | os::o::CREATE);
        let same = made.is_ok_and(|fd| {
            let _ = os::close(fd);
            os::perm(&new).ok().map(|p| p.0) == old.map(|p| p.0)
        });
        if !same || os::is_link(path) {
            let _ = os::unlink(&new);
            return write(path);
        }
    }
    let r = write(&new)
        .and_then(|()| match old {
            Some((_, mode)) => os::chmod(&new, mode),
            None => Ok(()),
        })
        .and_then(|()| match old {
            Some(_) if path.starts_with("/data/") => take_place(&new, path),
            _ => os::rename_over(&new, path),
        });
    if r.is_err() {
        let _ = os::unlink(&new);
    }
    r
}

/// Give the file `new` the name `path` on the data volume (ext2), where a
/// file is there. Renaming over it frees the old file and gives the name in
/// one pass of writes, the freeing first: if the power goes between the two,
/// the name leads to an empty file. So the old one steps aside, and goes
/// once the disk has the new one under the name.
fn take_place(new: &str, path: &str) -> os::Result<()> {
    let aside = format!("{}{ASIDE}", new.strip_suffix(NEW).unwrap_or(new));
    os::rename(path, &aside)?;
    if let Err(e) = os::rename(new, path) {
        let _ = os::rename(&aside, path);
        return Err(e);
    }
    // Any file writes the whole volume. If it cannot be written, the old one
    // stays aside.
    let fd = os::open(path, os::o::READ)?;
    let written = os::fsync(fd);
    let _ = os::close(fd);
    written.and_then(|()| os::unlink(&aside))
}

/// Ends of the names of a file being saved, and of the one it replaces.
const NEW: &str = ".new";
const ASIDE: &str = ".old";

/// The file that `name`, one that stepped aside, belongs to:
/// `.budget.xlsx.1a2b.old` is of `budget.xlsx`.
fn aside_of(name: &str) -> Option<&str> {
    let (name, time) = name
        .strip_suffix(ASIDE)?
        .strip_prefix('.')?
        .rsplit_once('.')?;
    let is_time = !time.is_empty() && time.bytes().all(|b| b.is_ascii_hexdigit());
    (is_time && !name.is_empty()).then_some(name)
}

/// The power went between the two names given in `take_place`: the file has
/// none, and both the old one and the new are beside it, whole. Give it to
/// the new one. `names`: what is in `folder`. True if something changed.
pub fn mend(folder: &str, names: &[(char, String)]) -> bool {
    let there = |n: &str| names.iter().any(|x| x.1 == n);
    let mut changed = false;
    for (_, aside) in names {
        let Some(name) = aside_of(aside).filter(|n| !there(n)) else {
            continue;
        };
        let new = format!("{}{NEW}", aside.strip_suffix(ASIDE).unwrap_or(aside));
        let from = if there(&new) { &new } else { aside };
        changed |= os::rename(&files::join(folder, from), &files::join(folder, name)).is_ok();
    }
    changed
}

fn write_all(fd: u64, mut data: &[u8]) -> os::Result<()> {
    while !data.is_empty() {
        match os::write(fd, data)? {
            0 => return Err(os::Errno(28)),
            n => data = &data[n..],
        }
    }
    Ok(())
}
