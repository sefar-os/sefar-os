// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! A window on the desktop, through its Wayland server.
//!
//! The desktop draws the frame (title, buttons, trust colour) and gives
//! the window the mouse and keys while it has them; the program draws
//! the inside. Pictures are drawn straight into shared memory that the
//! server copies at each commit and then releases. There are two, so the
//! next picture can start while the last one is on its way.

use crate::keys::{self, Key};
use crate::wire::{Arg::*, Conn, Msg};
use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;
use gui::{Canvas, Rect};
use libsefar as os;

/// Where the desktop's Wayland server listens.
pub const SOCKET: &str = "/run/wayland-0";
/// wl_shm format: 32-bit pixels 0x00RRGGBB, the top byte unused.
const XRGB8888: u32 = 1;
/// The largest picture: a shared region holds 16 MiB at most.
const MAX_PIXELS: i64 = 4 << 20;
/// How long the desktop may take to answer while the window opens.
const OPEN_MS: u64 = 5000;
/// How long the desktop may take to hand over what is pasted.
const PASTE_MS: u64 = 3000;
/// How text is offered on the clipboard.
const TEXT: &str = "text/plain;charset=utf-8";

/// A mouse button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
    /// Another button, by its Linux code.
    Other(u32),
}

/// Something that happened to the window. Positions are in pixels from
/// the window's top-left corner (inside the frame the desktop draws).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// The mouse moved over the window (or came into it).
    Motion {
        x: i32,
        y: i32,
    },
    /// The mouse left the window.
    Leave,
    Press {
        x: i32,
        y: i32,
        button: Button,
    },
    Release {
        x: i32,
        y: i32,
        button: Button,
    },
    Key(Key),
    /// What is held with the keys that follow.
    Held(Held),
    /// The wheel turned over the window: notches, positive downwards.
    Wheel(i32),
    /// The person made the window this size; the next picture has it.
    Resize {
        w: i32,
        h: i32,
    },
    /// The window got (true) or lost the keyboard.
    Focus(bool),
    /// System colours at bind time and on changes.
    Appearance {
        light: bool,
        accent: u32,
    },
    /// The person asked to close the window.
    Close,
}

/// The keys held down with another.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub shift: bool,
    pub ctrl: bool,
}

/// A file the person gave the program to work on, already open.
#[derive(Debug)]
pub struct Document {
    /// Its name, without the folder it is in.
    pub name: String,
    /// What is in it; None: a new one, or one that could not be read.
    pub data: Option<Vec<u8>>,
    pub read_only: bool,
    /// Its place among the files of its kind beside it, and how many.
    pub index: u32,
    pub count: u32,
}

/// What came for a program that works on the person's files.
#[derive(Debug)]
pub enum Given {
    Document(Document),
    /// One of the files beside it, asked for with `Ask::Peek`.
    Peek(u32, Option<Vec<u8>>),
    /// What became of saving; the name it has now.
    Saved(Saved, String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Saved {
    Done,
    Failed,
    /// The person chose no place for it.
    Cancelled,
}

/// What a program that works on the person's files can ask the desktop.
#[derive(Debug)]
pub enum Ask {
    /// Let the person choose a file.
    Open,
    /// Put this in the file (the person chooses one if there is none yet).
    Save(Vec<u8>),
    /// Let the person choose the place and the name.
    SaveAs(Vec<u8>, String),
    /// Give the file at this place among those beside it.
    Show(u32),
    /// Give what is in it, for a small picture.
    Peek(u32),
    /// There are changes not saved yet: the frame shows it.
    Changed(bool),
    /// A new text begins, with no file yet.
    Fresh,
    /// Let the person choose where a copy goes, of another kind perhaps
    /// (its name ends as that kind does): what the program works on stays
    /// the file it has. Answered as `Save` is, with the copy's name.
    Export(Vec<u8>, String),
    /// Keep this as the safety copy of what is not saved yet, in the place
    /// of the last one; None: there is nothing to keep any more. For
    /// installed apps. Handed back after a crash (`App::draft`).
    Draft(Option<Vec<u8>>),
    /// Put this picture (a PNG file) on the clipboard; None, or more than
    /// `MOST_COPIED`: the desktop says that it is too large.
    Copy(Option<Vec<u8>>),
}

/// The largest picture that can be copied, as a PNG file.
pub const MOST_COPIED: usize = 16 << 20;

/// The most the desktop takes to save: a shared region holds no more.
pub const MOST_SAVED: usize = 16 << 20;

/// The most that is read from a file given to the program.
const MOST_GIVEN: usize = 64 << 20;

/// Why a window could not open, or stopped working.
#[derive(Debug)]
pub enum Error {
    /// No desktop is running: its Wayland socket is missing or refuses.
    NoDesktop(os::Errno),
    /// The desktop lacks an interface the SDK needs.
    Missing(&'static str),
    /// The desktop refused a request, broke the protocol or went away.
    Protocol(String),
    /// A system call failed.
    Sys(os::Errno),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::NoDesktop(e) => write!(f, "needs the desktop ({} on {})", e, SOCKET),
            Error::Missing(i) => write!(f, "the desktop has no {}", i),
            Error::Protocol(m) => write!(f, "the desktop: {}", m),
            Error::Sys(e) => write!(f, "{}", e),
        }
    }
}

/// One picture's shared memory and its wl_buffer.
struct Buf {
    id: u32,
    pool: u32,
    map: *mut u8,
    len: usize,
    w: i32,
    h: i32,
    /// With the server: not to be drawn in until it is released.
    busy: bool,
}

pub struct Window {
    c: Conn,
    shm: u32,
    wm: u32,
    surface: u32,
    xdg: u32,
    top: u32,
    pointer: u32,
    keyboard: u32,
    appearance: Option<u32>,
    /// `sefar_text_v1`: the letters no US key types.
    typed: Option<u32>,
    /// wl_data_device_manager and the device: the clipboard.
    data: Option<(u32, u32)>,
    /// The clipboard's text, as offered: its number.
    offer: Option<u32>,
    /// What is being offered, and whether it can be read as text.
    coming: (u32, bool),
    /// What this program copied, and its wl_data_source.
    copied: Option<(u32, String)>,
    /// `sefar_notice_v1`: something to tell the person.
    notices: Option<u32>,
    /// `sefar_document_v1`: the person's file (isolated programs only).
    files: Option<u32>,
    /// Its version: 2 has copies beside the file and safety copies.
    files_version: u32,
    /// A safety copy left by a crash, until `App::draft` has it.
    draft: Option<(String, Vec<u8>)>,
    given: VecDeque<Given>,
    w: i32,
    h: i32,
    /// A size the desktop asked for, taken at its xdg_surface.configure.
    asked: Option<(i32, i32)>,
    /// The configure the next picture answers.
    ack: Option<u32>,
    configured: bool,
    bufs: Vec<Buf>,
    events: VecDeque<Event>,
    mods: u32,
    at: (i32, i32),
    error: Option<Error>,
}

impl Window {
    /// Open a window titled `title`, `w` x `h` pixels inside its frame.
    /// `app_id` names the program (for example `org.example.calculator`).
    pub fn open(title: &str, app_id: &str, w: i32, h: i32) -> Result<Window, Error> {
        let c = Conn::connect(SOCKET).map_err(Error::NoDesktop)?;
        Window::open_on(c, title, app_id, w, h)
    }

    /// The same, on the connection the desktop started the program with:
    /// an isolated program can open none itself.
    pub fn open_given(fd: u64, title: &str, app_id: &str, w: i32, h: i32) -> Result<Window, Error> {
        Window::open_on(Conn::on(fd), title, app_id, w, h)
    }

    fn open_on(mut c: Conn, title: &str, app_id: &str, w: i32, h: i32) -> Result<Window, Error> {
        let reg = c.new_id();
        c.request(1, 1, &[U(reg)]); // wl_display.get_registry
        let done = c.new_id();
        c.request(1, 0, &[U(done)]); // wl_display.sync: answered after the globals
        c.flush().map_err(Error::Sys)?;
        let mut globals: Vec<(u32, String, u32)> = Vec::new();
        let start = now();
        'sync: loop {
            if now() > start + OPEN_MS {
                return Err(Error::Protocol("no answer".into()));
            }
            let _ = os::poll(&[c.fd()], 100);
            c.read().map_err(Error::Sys)?;
            while let Some(mut m) = c.event() {
                match (m.id, m.op) {
                    (1, 0) => return Err(display_error(&mut m)),
                    (id, 0) if id == reg => {
                        let name = m.u();
                        let iface = m.s();
                        let ver = m.u();
                        globals.push((name, iface, ver));
                    }
                    (id, 0) if id == done => break 'sync,
                    _ => {}
                }
            }
            if c.closed {
                return Err(Error::Protocol("closed the connection".into()));
            }
        }
        let bind = |c: &mut Conn, iface: &'static str, max: u32| -> Result<u32, Error> {
            let (name, _, ver) = globals
                .iter()
                .find(|g| g.1 == iface)
                .ok_or(Error::Missing(iface))?;
            let id = c.new_id();
            // wl_registry.bind(name, interface, version, id)
            c.request(reg, 0, &[U(*name), S(iface), U(max.min(*ver)), U(id)]);
            Ok(id)
        };
        let compositor = bind(&mut c, "wl_compositor", 4)?;
        let shm = bind(&mut c, "wl_shm", 1)?;
        let wm = bind(&mut c, "xdg_wm_base", 2)?;
        let seat = bind(&mut c, "wl_seat", 5).ok();
        let appearance = bind(&mut c, "sefar_appearance_v1", 1).ok();
        let typed = bind(&mut c, "sefar_text_v1", 1).ok();
        let clipboard = bind(&mut c, "wl_data_device_manager", 1).ok();
        let notices = bind(&mut c, "sefar_notice_v1", 1).ok();
        let files = bind(&mut c, "sefar_document_v1", 2).ok();
        let files_version = globals.iter().find(|g| g.1 == "sefar_document_v1");
        let files_version = files_version.map_or(0, |g| g.2.min(2));
        let surface = c.new_id();
        c.request(compositor, 0, &[U(surface)]);
        let xdg = c.new_id();
        c.request(wm, 2, &[U(xdg), U(surface)]); // get_xdg_surface
        let top = c.new_id();
        c.request(xdg, 1, &[U(top)]); // get_toplevel
        c.request(top, 2, &[S(title)]);
        c.request(top, 3, &[S(app_id)]);
        // The first commit, with no picture: the desktop answers with the
        // window's first configure.
        c.request(surface, 6, &[]);
        let (mut pointer, mut keyboard) = (0, 0);
        let mut data = None;
        if let (Some(seat), Some(m)) = (seat, clipboard) {
            let device = c.new_id();
            c.request(m, 1, &[U(device), U(seat)]); // get_data_device
            data = Some((m, device));
        }
        if let Some(seat) = seat {
            pointer = c.new_id();
            c.request(seat, 0, &[U(pointer)]);
            keyboard = c.new_id();
            c.request(seat, 1, &[U(keyboard)]);
        }
        c.flush().map_err(Error::Sys)?;
        let mut win = Window {
            c,
            shm,
            wm,
            surface,
            xdg,
            top,
            pointer,
            keyboard,
            appearance,
            typed,
            data,
            offer: None,
            coming: (0, false),
            copied: None,
            notices,
            files,
            files_version,
            draft: None,
            given: VecDeque::new(),
            w: w.max(1),
            h: h.max(1),
            asked: None,
            ack: None,
            configured: false,
            bufs: Vec::new(),
            events: VecDeque::new(),
            mods: 0,
            at: (0, 0),
            error: None,
        };
        while !win.configured {
            if now() > start + OPEN_MS {
                return Err(Error::Protocol("the window was never configured".into()));
            }
            win.wait(100);
            if let Some(e) = win.error.take() {
                return Err(e);
            }
        }
        Ok(win)
    }

    /// The size of the inside of the window.
    pub fn size(&self) -> (i32, i32) {
        (self.w, self.h)
    }

    /// The next event, if one came.
    pub fn next_event(&mut self) -> Option<Event> {
        self.events.pop_front()
    }

    /// Did the connection break (the desktop closed it, or refused a
    /// request)? The window is gone then.
    pub fn failed(&self) -> Option<&Error> {
        self.error.as_ref()
    }

    /// Wait up to `ms` milliseconds (`u64::MAX`: as long as it takes) for
    /// the desktop, then read what it sent. Returns at once while events
    /// are waiting to be taken.
    pub fn wait(&mut self, ms: u64) {
        if self.error.is_some() {
            return;
        }
        if self.events.is_empty() && !self.c.has_event() {
            let _ = os::poll(&[self.c.fd()], ms);
        }
        self.take();
    }

    /// Wait up to `ms` milliseconds for a free picture (`ready`), reading
    /// what the desktop sends meanwhile. Unlike `wait`, this waits even
    /// while events are waiting to be taken (they stay queued): clicks that
    /// came together each need a picture, and the desktop frees one only
    /// once it has the last.
    pub fn wait_ready(&mut self, ms: u64) {
        let end = now().saturating_add(ms);
        while !self.ready() && self.error.is_none() {
            let left = end.saturating_sub(now());
            if left == 0 {
                break;
            }
            let _ = os::poll(&[self.c.fd()], left);
            self.take();
        }
    }

    /// Read and handle what the desktop sent, and answer its pings.
    fn take(&mut self) {
        if let Err(e) = self.c.read() {
            self.error = Some(Error::Sys(e));
            return;
        }
        while let Some(m) = self.c.event() {
            self.handle(m);
        }
        if self.c.closed && self.error.is_none() {
            self.error = Some(Error::Protocol("closed the connection".into()));
        }
        // Answers to pings.
        if let Err(e) = self.c.flush() {
            self.error = Some(Error::Sys(e));
        }
    }

    /// Can a picture be drawn now (a buffer is free)?
    pub fn ready(&self) -> bool {
        self.bufs.len() < 2
            || self
                .bufs
                .iter()
                .any(|b| !b.busy || (b.w, b.h) != (self.w, self.h))
    }

    /// Draw the next picture with `f`, then show it. Wait for `ready`
    /// first: with both pictures still at the desktop this draws nothing.
    pub fn draw(&mut self, f: impl FnOnce(&mut Canvas)) -> Result<(), Error> {
        if let Some(e) = &self.error {
            return Err(Error::Protocol(format!("{}", e)));
        }
        let (w, h) = (self.w, self.h);
        // Pictures of an old size are dropped once free.
        let old: Vec<usize> = (0..self.bufs.len())
            .filter(|&i| (self.bufs[i].w, self.bufs[i].h) != (w, h))
            .collect();
        for i in old.into_iter().rev() {
            let b = self.bufs.remove(i);
            self.drop_buf(b);
        }
        let i = match self.bufs.iter().position(|b| !b.busy) {
            Some(i) => i,
            None if self.bufs.len() < 2 => {
                let b = self.new_buf(w, h)?;
                self.bufs.push(b);
                self.bufs.len() - 1
            }
            None => return Ok(()),
        };
        let b = &mut self.bufs[i];
        // SAFETY: the mapping is w * h * 4 bytes or more, page-aligned, and
        // only this canvas touches it until the canvas is dropped below;
        // the server reads its own mapping of the region, after the commit.
        let px = unsafe { core::slice::from_raw_parts_mut(b.map.cast::<u32>(), (w * h) as usize) };
        let mut canvas = Canvas {
            px,
            w,
            h,
            clip: Rect::new(0, 0, w, h),
        };
        f(&mut canvas);
        b.busy = true;
        let id = b.id;
        if let Some(serial) = self.ack.take() {
            self.c.request(self.xdg, 4, &[U(serial)]); // ack_configure
        }
        self.c.request(self.surface, 1, &[U(id), I(0), I(0)]); // attach
        self.c.request(self.surface, 2, &[I(0), I(0), I(w), I(h)]); // damage
        self.c.request(self.surface, 6, &[]); // commit
        self.c.flush().map_err(Error::Sys)
    }

    /// The smallest inside the program can work at: the person cannot make
    /// the window smaller by dragging its edge. (Half of a small screen
    /// can still be less.)
    pub fn set_min_size(&mut self, w: i32, h: i32) {
        self.c.request(self.top, 8, &[I(w.max(0)), I(h.max(0))]);
        let _ = self.c.flush();
    }

    /// Put text on the clipboard (1 MiB at most: the desktop refuses more).
    /// Only while the window has the keyboard.
    pub fn copy(&mut self, text: String) {
        let Some((manager, device)) = self.data else {
            return;
        };
        if text.is_empty() {
            return;
        }
        let source = self.c.new_id();
        self.c.request(manager, 0, &[U(source)]);
        self.c.request(source, 0, &[S(TEXT)]); // offer
        self.c.request(device, 1, &[U(source), U(0)]); // set_selection
        if let Some((old, _)) = self.copied.replace((source, text)) {
            self.c.request(old, 1, &[]); // destroy
        }
        let _ = self.c.flush();
    }

    /// Tell the person something, at the corner of the screen: one line. The
    /// desktop adds which app it is from; the person may have turned it off.
    pub fn notify(&mut self, text: &str) {
        if let Some(id) = self.notices {
            self.c.request(id, 1, &[S(text)]);
            let _ = self.c.flush();
        }
    }

    /// Is there text on the clipboard to paste?
    pub fn can_paste(&self) -> bool {
        self.offer.is_some()
    }

    /// The clipboard's text. Only while the window has the keyboard.
    pub fn paste(&mut self) -> Option<String> {
        let offer = self.offer?;
        let (r, w) = os::pipe().ok()?;
        self.c.pass_fd(w);
        self.c.request(offer, 1, &[S(TEXT)]); // receive
        let _ = self.c.flush();
        let mut got = Vec::new();
        let mut buf = [0u8; 4096];
        let end = now() + PASTE_MS;
        loop {
            let left = end.saturating_sub(now());
            if left == 0 || os::poll(&[r], left) == Ok(0) {
                got.clear(); // not half of it
                break;
            }
            match os::read(r, &mut buf) {
                Ok(n @ 1..) => got.extend_from_slice(&buf[..n]),
                _ => break,
            }
        }
        let _ = os::close(r);
        String::from_utf8(got).ok().filter(|t| !t.is_empty())
    }

    /// What the desktop gave of the person's files since the last call.
    pub fn given(&mut self) -> Option<Given> {
        self.given.pop_front()
    }

    /// Work left unsaved by a crash (see `App::draft`), once.
    pub fn draft(&mut self) -> Option<(String, Vec<u8>)> {
        self.draft.take()
    }

    /// Ask the desktop about the person's files.
    pub fn ask(&mut self, a: Ask) {
        let Some(id) = self.files else { return };
        match a {
            Ask::Open => self.c.request(id, 1, &[]),
            Ask::Save(data) => {
                if self.send_data(&data) {
                    self.c.request(id, 2, &[U(data.len() as u32)]);
                }
            }
            Ask::SaveAs(data, name) => {
                if self.send_data(&data) {
                    self.c.request(id, 3, &[U(data.len() as u32), S(&name)]);
                }
            }
            Ask::Export(data, name) if self.files_version >= 2 => {
                if self.send_data(&data) {
                    self.c.request(id, 9, &[U(data.len() as u32), S(&name)]);
                }
            }
            Ask::Export(_, name) => self.given.push_back(Given::Saved(Saved::Failed, name)),
            Ask::Draft(data) if self.files_version >= 2 => {
                let data = data.unwrap_or_default();
                // What cannot be kept is no reason to say that saving failed.
                if data.len() <= MOST_SAVED && self.send_memory(&data) {
                    self.c.request(id, 10, &[U(data.len() as u32)]);
                }
            }
            Ask::Draft(_) => {}
            Ask::Show(i) => self.c.request(id, 4, &[U(i)]),
            Ask::Peek(i) => self.c.request(id, 5, &[U(i)]),
            Ask::Changed(on) => self.c.request(id, 6, &[U(on as u32)]),
            Ask::Fresh => self.c.request(id, 7, &[]),
            Ask::Copy(png) => {
                let png = png.filter(|p| p.len() <= MOST_COPIED).unwrap_or_default();
                if self.send_data(&png) {
                    self.c.request(id, 8, &[U(png.len() as u32)]);
                }
            }
        }
        let _ = self.c.flush();
    }

    /// Put `data` in memory that goes with the next request; if it cannot
    /// be, saving failed.
    fn send_data(&mut self, data: &[u8]) -> bool {
        let sent = self.send_memory(data);
        if !sent {
            self.given
                .push_back(Given::Saved(Saved::Failed, String::new()));
        }
        sent
    }

    fn send_memory(&mut self, data: &[u8]) -> bool {
        let made = os::memfd(data.len().max(1)).ok().and_then(|fd| {
            let map = os::mmap_fd(fd).ok().filter(|m| m.len() >= data.len());
            let Some(map) = map else {
                let _ = os::close(fd);
                return None;
            };
            map[..data.len()].copy_from_slice(data);
            let _ = os::munmap(map);
            Some(fd)
        });
        if let Some(fd) = made {
            self.c.pass_fd(fd);
        }
        made.is_some()
    }

    /// Change the title in the window's frame.
    pub fn set_title(&mut self, title: &str) {
        self.c.request(self.top, 2, &[S(title)]);
        let _ = self.c.flush();
    }

    /// A shared region for a `w` x `h` picture, given to the server.
    fn new_buf(&mut self, w: i32, h: i32) -> Result<Buf, Error> {
        let bytes = w as usize * h as usize * 4;
        let mut r = [0u8; 8];
        os::getrandom(&mut r);
        let name = format!("sdk-{}-{:016x}", os::getpid(), u64::from_le_bytes(r));
        // An isolated program may not make named memory.
        let fd = os::shm_open(&name, bytes)
            .or_else(|_| os::memfd(bytes))
            .map_err(Error::Sys)?;
        let map = match os::mmap_fd(fd) {
            Ok(m) if m.len() >= bytes => m,
            Ok(m) => {
                let _ = os::munmap(m);
                let _ = os::close(fd);
                return Err(Error::Sys(os::Errno(12))); // ENOMEM
            }
            Err(e) => {
                let _ = os::close(fd);
                return Err(Error::Sys(e));
            }
        };
        let pool = self.c.new_id();
        self.c.pass_fd(fd);
        self.c.request(self.shm, 0, &[U(pool), I(bytes as i32)]); // create_pool
        let id = self.c.new_id();
        self.c
            .request(pool, 0, &[U(id), I(0), I(w), I(h), I(w * 4), U(XRGB8888)]); // create_buffer
        Ok(Buf {
            id,
            pool,
            map: map.as_mut_ptr(),
            len: map.len(),
            w,
            h,
            busy: false,
        })
    }

    fn drop_buf(&mut self, b: Buf) {
        self.c.request(b.id, 0, &[]); // wl_buffer.destroy
        self.c.request(b.pool, 1, &[]); // wl_shm_pool.destroy
        // SAFETY: this is the whole mapping made in `new_buf`, and no
        // canvas uses it any more (they live only inside `draw`). The
        // server keeps its own mapping of the region.
        let _ = os::munmap(unsafe { core::slice::from_raw_parts_mut(b.map, b.len) });
    }

    fn push(&mut self, e: Event) {
        self.events.push_back(e);
    }

    fn handle(&mut self, mut m: Msg) {
        let (id, op) = (m.id, m.op);
        if id == 1 {
            // error; delete_id needs nothing, ids are never reused here
            if op == 0 {
                self.error = Some(display_error(&mut m));
            }
        } else if self.appearance == Some(id) && op == 0 {
            let (mode, accent) = (m.u(), m.u());
            if mode <= 1 && accent <= 0xffffff {
                self.push(Event::Appearance {
                    light: mode == 1,
                    accent,
                });
            }
        } else if id == self.wm {
            if op == 0 {
                let serial = m.u();
                self.c.request(self.wm, 3, &[U(serial)]); // pong
            }
        } else if id == self.top {
            match op {
                0 => {
                    let (w, h) = (m.i(), m.i());
                    // 0 x 0: the program chooses. Larger than a shared
                    // region holds: the size stays as it is.
                    if w > 0 && h > 0 && (w as i64) * (h as i64) <= MAX_PIXELS {
                        self.asked = Some((w, h));
                    }
                }
                1 => self.push(Event::Close),
                _ => {}
            }
        } else if id == self.xdg {
            if op == 0 {
                self.ack = Some(m.u());
                self.configured = true;
                if let Some((w, h)) = self.asked.take()
                    && (w, h) != (self.w, self.h)
                {
                    self.w = w;
                    self.h = h;
                    self.push(Event::Resize { w, h });
                }
            }
        } else if let Some(b) = self.bufs.iter_mut().find(|b| b.id == id) {
            if op == 0 {
                b.busy = false; // release
            }
        } else if id == self.pointer && id != 0 {
            self.pointer_event(op, &mut m);
        } else if id == self.keyboard && id != 0 {
            self.keyboard_event(op, &mut m);
        } else if Some(id) == self.typed && op == 0 {
            // typed(key, text): a letter that no US key types.
            m.u();
            for c in m.s().chars() {
                self.push(Event::Key(Key::Char(c)));
            }
        } else if self.data.is_some_and(|d| d.1 == id) {
            // data_offer(id), its kinds, then selection(id or 0). A picture
            // is not for these programs.
            if op == 0 {
                self.coming = (m.u(), false);
            } else if op == 5 {
                let id = m.u();
                let text = self.coming == (id, true);
                if id != 0 && !text {
                    self.c.request(id, 2, &[]); // destroy
                }
                let new = (id != 0 && text).then_some(id);
                if let Some(old) = core::mem::replace(&mut self.offer, new) {
                    self.c.request(old, 2, &[]); // destroy
                }
            }
        } else if id == self.coming.0 && id != 0 {
            self.coming.1 |= op == 0 && m.s() == TEXT;
        } else if self.copied.as_ref().is_some_and(|c| c.0 == id) {
            match op {
                // send(kind, fd): the desktop reads it now.
                1 => {
                    if let Some(fd) = self.c.take_fd() {
                        let text = self.copied.as_ref().map_or("", |c| &c.1);
                        let mut rest = text.as_bytes();
                        while let Ok(n @ 1..) = os::write(fd, rest) {
                            rest = &rest[n..];
                            if rest.is_empty() {
                                break;
                            }
                        }
                        let _ = os::close(fd);
                    }
                }
                // cancelled: something else was copied.
                2 => {
                    self.copied = None;
                    self.c.request(id, 1, &[]);
                }
                _ => {}
            }
        } else if self.files == Some(id) {
            self.file_event(op, &mut m);
        }
    }

    fn file_event(&mut self, op: u16, m: &mut Msg) {
        match op {
            // document(name, flags, index, count, there), with its
            // descriptor if it is there
            0 => {
                let name = m.s();
                let (flags, index, count, there) = (m.u(), m.u(), m.u(), m.u());
                let data = self.read_given(there);
                self.given.push_back(Given::Document(Document {
                    name,
                    data,
                    read_only: flags & 1 != 0,
                    index,
                    count,
                }));
            }
            1 => {
                let how = match m.u() {
                    0 => Saved::Done,
                    1 => Saved::Failed,
                    _ => Saved::Cancelled,
                };
                self.given.push_back(Given::Saved(how, m.s()));
            }
            2 => {
                let (index, there) = (m.u(), m.u());
                let data = self.read_given(there);
                self.given.push_back(Given::Peek(index, data));
            }
            3 => {
                let time = m.s();
                if let Some(data) = self.read_given(1) {
                    self.draft = Some((time, data));
                }
            }
            _ => {}
        }
    }

    /// All of the file whose descriptor came with this event.
    fn read_given(&mut self, there: u32) -> Option<Vec<u8>> {
        if there == 0 {
            return None;
        }
        let fd = self.c.take_fd()?;
        let mut out = Vec::new();
        let mut buf = alloc::vec![0u8; 64 * 1024];
        let ok = loop {
            match os::read(fd, &mut buf) {
                Ok(0) => break true,
                Ok(n) if out.len() + n <= MOST_GIVEN => out.extend_from_slice(&buf[..n]),
                _ => break false,
            }
        };
        let _ = os::close(fd);
        ok.then_some(out)
    }

    fn pointer_event(&mut self, op: u16, m: &mut Msg) {
        match op {
            // enter(serial, surface, x, y) and motion(time, x, y); the
            // position is in 1/256 pixels.
            0 | 2 => {
                if op == 0 {
                    m.u();
                }
                m.u();
                let x = m.i() / 256;
                let y = m.i() / 256;
                self.at = (x, y);
                self.push(Event::Motion { x, y });
            }
            1 => self.push(Event::Leave),
            // button(serial, time, button, state)
            3 => {
                m.u();
                m.u();
                let button = match m.u() {
                    0x110 => Button::Left,
                    0x111 => Button::Right,
                    0x112 => Button::Middle,
                    b => Button::Other(b),
                };
                let (x, y) = self.at;
                self.push(if m.u() == 1 {
                    Event::Press { x, y, button }
                } else {
                    Event::Release { x, y, button }
                });
            }
            // axis(time, axis, 1/256 pixels): 48 pixels to a notch
            4 => {
                m.u();
                if m.u() == 0 {
                    self.push(Event::Wheel(m.i() / (48 * 256)));
                }
            }
            _ => {} // frame
        }
    }

    fn keyboard_event(&mut self, op: u16, m: &mut Msg) {
        match op {
            // keymap(format, fd, size): not needed, keys are read with the
            // US layout the server says it uses (`keys`).
            0 => {
                if let Some(fd) = self.c.take_fd() {
                    let _ = os::close(fd);
                }
            }
            1 => self.push(Event::Focus(true)),
            2 => {
                self.held(0);
                self.push(Event::Focus(false));
            }
            // key(serial, time, key, state): only presses; the desktop
            // repeats held keys itself.
            3 => {
                m.u();
                m.u();
                let code = m.u();
                if m.u() == 1
                    && let Some(k) = keys::from_linux(code, self.mods)
                {
                    self.push(Event::Key(k));
                }
            }
            // modifiers(serial, depressed, latched, locked, group)
            4 => {
                m.u();
                let mods = m.u() | m.u();
                self.held(mods);
            }
            _ => {} // repeat info
        }
    }

    fn held(&mut self, mods: u32) {
        let held = |m: u32| Held {
            shift: m & keys::SHIFT != 0,
            ctrl: m & keys::CTRL != 0,
        };
        if held(mods) != held(self.mods) {
            self.push(Event::Held(held(mods)));
        }
        self.mods = mods;
    }
}

fn display_error(m: &mut Msg) -> Error {
    let (obj, code, msg) = (m.u(), m.u(), m.s());
    Error::Protocol(format!("{} (object {}, code {})", msg, obj, code))
}

fn now() -> u64 {
    os::sysinfo().uptime_ms
}
