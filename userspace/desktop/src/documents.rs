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

use crate::files::{self, Files};
use crate::wayland::Ask;
use crate::*;

pub const EDITOR_ID: &str = "org.sefar.editor";
pub const IMAGES_ID: &str = "org.sefar.images";
pub const CALCULATOR_ID: &str = "org.sefar.calculator";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Editor,
    Images,
    Calculator,
}

impl Tool {
    pub fn id(self) -> &'static str {
        match self {
            Tool::Editor => EDITOR_ID,
            Tool::Images => IMAGES_ID,
            Tool::Calculator => CALCULATOR_ID,
        }
    }

    pub fn program(self) -> &'static str {
        match self {
            Tool::Editor => "/bin/editor",
            Tool::Images => "/bin/images",
            Tool::Calculator => "/bin/calculator",
        }
    }

    /// The tool whose program this is: an installed app with the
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
    /// Text waiting for the person to choose a place for it.
    waiting: Option<Vec<u8>>,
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
        let name = tool.program();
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
            }
            Ask::Open => self.choose_file(n, None),
            Ask::Save(data) => match (data, self.docs[n].path.clone()) {
                (Some(data), Some(path)) => self.save_document(n, &path, &data),
                (Some(data), None) => {
                    self.docs[n].waiting = Some(data);
                    self.choose_file(n, Some(String::new()));
                }
                (None, _) => self.answer_save(client, 1, ""),
            },
            Ask::SaveAs(Some(data), name) => {
                self.docs[n].waiting = Some(data);
                self.choose_file(n, Some(name));
            }
            Ask::SaveAs(None, _) => self.answer_save(client, 1, ""),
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

    fn save_document(&mut self, n: usize, path: &str, data: &[u8]) {
        let client = self.docs[n].client;
        self.as_person();
        let saved = write_over(path, data);
        self.as_system();
        os::audit(match saved {
            Ok(()) => "a file was saved for the text editor",
            Err(_) => "a file could not be saved for the text editor",
        });
        if saved.is_ok() {
            self.docs[n].path = Some(path.into());
        }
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
        let pictures = self.docs[n].tool == Tool::Images;
        let dir = self.docs[n].path.as_deref().map(folder_of);
        self.as_person();
        let f = Files::choosing(client, save, pictures, dir);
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
            (Some(data), Some(path)) => self.save_document(n, &path, &data),
            (Some(_), None) => self.answer_save(client, 2, ""),
            (None, Some(path)) => {
                self.docs[n].path = Some(path);
                self.docs[n].changed = false;
                self.as_person();
                self.docs[n].look_beside();
                self.as_system();
                self.give_document(n);
            }
            (None, None) => {}
        }
        if let Some(i) = self.window_of(client) {
            self.raise(i);
        }
    }
}

impl Doc {
    pub fn name(&self) -> Option<&str> {
        self.path.as_deref().map(name_of)
    }

    /// The viewer goes through the pictures of its file's folder.
    fn look_beside(&mut self) {
        self.beside.clear();
        let (Tool::Images, Some(path)) = (self.tool, &self.path) else {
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
/// takes its name, so that whatever happens one of the two is whole.
pub fn write_over(path: &str, data: &[u8]) -> os::Result<()> {
    let write = |to: &str| {
        let fd = os::open(to, os::o::WRITE | os::o::CREATE | os::o::TRUNCATE)?;
        let r = write_all(fd, data).and_then(|()| os::fsync(fd));
        let _ = os::close(fd);
        r
    };
    let new = files::join(
        folder_of(path),
        &format!(".{}.{:x}.new", name_of(path), os::uptime_ms()),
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
        .and_then(|()| os::rename_over(&new, path));
    if r.is_err() {
        let _ = os::unlink(&new);
    }
    r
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
