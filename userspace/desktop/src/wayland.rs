// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! A Wayland server inside the desktop: Linux programs that draw with
//! Wayland (through Debian's libwayland-client, unchanged) get a window.
//!
//! It listens on `/run/wayland-0` and speaks the wire protocol itself:
//! `wl_display`, `wl_registry`, `wl_callback`, `wl_compositor`,
//! `wl_surface`, `wl_region`, `wl_shm` (with pools and buffers in shared
//! memory passed as descriptors), `wl_output` and the window role from
//! `xdg_wm_base` (`xdg_surface`, `xdg_toplevel`; positioners are accepted,
//! popups refused), a seat with a pointer (the mouse over a window goes to
//! its program) and a keyboard (the focused window's program gets the
//! keys, US layout), and a data device manager with the clipboard (text, or
//! one picture;
//! `wayland/clipboard.rs`; no dragging between windows).
//!
//! The desktop gets characters, not key presses and releases, so each one
//! is sent as the key that types it on a US keyboard (with Shift or Ctrl
//! held around it), pressed and released at once. Each keyboard gets its
//! own copy of the keymap in fresh shared memory, so no program can change
//! another's.
//!
//! A committed buffer is copied at once into the window's own pixels and
//! released, so a program can never change what is on screen except by
//! committing, and nothing here keeps pointing into its memory between
//! messages. Every number a program sends is checked: a buffer must lie
//! inside its pool, sizes are bounded, and a program that breaks the
//! protocol gets `wl_display.error` and is disconnected, as libwayland's
//! own server does.

use alloc::collections::{BTreeMap, VecDeque};
use alloc::rc::Rc;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::cell::RefCell;
use libsefar as os;

#[path = "wayland/answers.rs"]
pub mod answers;
#[path = "wayland/arabic.rs"]
pub mod arabic;
#[path = "wayland/clipboard.rs"]
pub mod clipboard;
#[path = "wayland/damage.rs"]
mod damage;
use clipboard::Clipboard;
use damage::Damage;

pub const SOCKET: &str = "/run/wayland-0";
/// Largest buffer accepted, per side.
const MAX_SIDE: i32 = 4096;
const MAX_OBJECTS: usize = 4096;
const MAX_CLIENTS: usize = 32;
/// Bytes of requests buffered per client before it is cut off.
const MAX_IN: usize = 256 * 1024;
const MAX_OUT: usize = 256 * 1024;

const SHM_ARGB8888: u32 = 0;
const SHM_XRGB8888: u32 = 1;

// wl_display error codes.
const ERR_INVALID_OBJECT: u32 = 0;
const ERR_INVALID_METHOD: u32 = 1;
const ERR_NO_MEMORY: u32 = 2;
const ERR_IMPLEMENTATION: u32 = 3;

/// The globals offered: (name, interface, version).
const GLOBALS: [(u32, &str, u32); 12] = [
    // show(text), request 1: something to tell the person. The desktop says
    // who it is from, and the person who may (Settings > Notifications).
    (13, "sefar_notice_v1", 1),
    (10, "sefar_appearance_v1", 1),
    (11, "sefar_text_v1", 1),
    (1, "wl_compositor", 4),
    (2, "wl_shm", 1),
    (3, "xdg_wm_base", 2),
    (4, "wl_output", 2),
    (5, "wl_seat", 7), // 6 and 7 change only touch and keyboard, not offered
    (6, "wl_data_device_manager", 3),
    (7, "wl_subcompositor", 1),
    // The desktop draws every window's frame (title, buttons, trust
    // colour). These tell programs so, so they don't draw a second one:
    // GTK 3 (Firefox) asks through KDE's protocol, others through xdg's.
    (8, "org_kde_kwin_server_decoration_manager", 1),
    (9, "zxdg_decoration_manager_v1", 1),
];
/// For the programs the desktop started isolated (documents.rs) only, no
/// other sees it: the file the person opened, and saving it. Requests:
/// 1 open, 2 save(size)+fd, 3 save_as(size, name)+fd, 4 show(index),
/// 5 peek(index), 6 changed(on), 7 fresh, 8 copy(size)+fd (a picture), and
/// since version 2: 9 export(size, name)+fd (a copy beside the file it has),
/// 10 draft(size)+fd (a safety copy; size 0: not needed any more). Events:
/// 0 document(name, flags, index, count, there)+fd, 1 saved(how, name),
/// 2 peek(index, there)+fd; since version 2: 3 draft(time)+fd (a safety copy
/// left by a crash).
const DOCUMENT: (u32, &str, u32) = (12, "sefar_document_v1", 2);
/// org_kde_kwin_server_decoration mode, and zxdg_toplevel_decoration_v1
/// mode: both use 2 for "the compositor draws the frame".
const DECO_SERVER: u32 = 2;
const SEAT_POINTER: u32 = 1;
const SEAT_KEYBOARD: u32 = 2;
const KEYMAP_XKB_V1: u32 = 1;
/// The US keyboard, compiled by the program's libxkbcommon from the
/// layouts in /usr/share/X11/xkb (xkb-data).
const KEYMAP: &str = "xkb_keymap {\n\
    xkb_keycodes { include \"evdev+aliases(qwerty)\" };\n\
    xkb_types { include \"complete\" };\n\
    xkb_compat { include \"complete\" };\n\
    xkb_symbols { include \"pc+us+inet(evdev)\" };\n\
};\n";
// Modifier masks of that keymap.
const MOD_SHIFT: u32 = 1;
const MOD_CTRL: u32 = 4;
const MOD_ALT: u32 = 8;

/// A window: which client and which of its surfaces.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Key {
    pub client: u32,
    pub surface: u32,
}

/// What changed, for the desktop.
pub enum Change {
    /// A window got its first picture.
    New(Key),
    /// New contents or title.
    Update(Key),
    /// Updated pixels of a plain toplevel, in buffer coordinates.
    Pixels(Key, i32, i32, (i32, i32, i32, i32)),
    /// The program asks for the whole screen, or gives it back.
    Full(Key, bool),
    /// A program copied text: what became of it.
    Copied(clipboard::Outcome),
    /// The window is gone (destroyed, or the program closed or broke).
    Gone(Key),
    /// An isolated program asks about the person's file.
    Document(u32, Ask),
    /// A program has something to tell the person.
    Told(u32, String),
    /// An isolated program ended, with or without a window.
    Left(u32),
}

/// What an isolated program asks for (see `DOCUMENT`).
pub enum Ask {
    /// It is there: give it its file.
    Ready,
    Open,
    /// What to save; None: it could not be read.
    Save(Option<Vec<u8>>),
    SaveAs(Option<Vec<u8>>, String),
    Show(u32),
    Peek(u32),
    Changed(bool),
    Fresh,
    /// A copy, of another kind perhaps: its own file stays the one it has.
    Export(Option<Vec<u8>>, String),
    /// A safety copy of what is not saved yet; None: not needed any more.
    Draft(Option<Vec<u8>>),
}

/// The most an isolated program may save.
const MOST_SAVED: usize = 16 << 20;

/// `size` bytes of the shared memory `fd` (which is closed), copied, so the
/// program can change them no more.
fn copy_shared(fd: u64, size: usize) -> Option<Vec<u8>> {
    let map = (size <= MOST_SAVED).then(|| os::mmap_fd(fd).ok()).flatten();
    let _ = os::close(fd);
    let map = map?;
    let data = map.get(..size).map(<[u8]>::to_vec);
    let _ = os::munmap(map);
    data
}

struct Pool {
    fd: u64,
    map: Option<&'static mut [u8]>,
}

impl Pool {
    fn bytes(&self) -> &[u8] {
        self.map.as_deref().unwrap_or(&[])
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        if let Some(m) = self.map.take() {
            let _ = os::munmap(m);
        }
        let _ = os::close(self.fd);
    }
}

// The compositor owns this memory. Clients still submit ordinary shm.
// A retired window bank can still have a lease in an old surface. Unmap
// only when the last owner of the slot releases it.
#[derive(Default)]
struct LayerSlot(RefCell<Option<&'static mut [u32]>>);
impl Drop for LayerSlot {
    fn drop(&mut self) {
        if let Some(bank) = self.0.get_mut().take() {
            crate::blt::release_pixels(bank);
        }
    }
}
type PoolSlot = Rc<LayerSlot>;
struct Lease {
    slot: PoolSlot,
    pixels: Option<&'static mut [u32]>,
    layout: os::gpu::v2::Layout,
}
impl Drop for Lease {
    fn drop(&mut self) {
        *self.slot.0.borrow_mut() = self.pixels.take();
    }
}

#[derive(Default)]
struct Surface {
    layer: Option<Lease>,
    /// `attach` since the last commit: Some(buffer id or 0 for none).
    attached: Option<u32>,
    damage: Damage,
    frames: Vec<u32>,
    /// The picture shown: 0x00RRGGBB, `w` x `h`.
    px: Vec<u32>,
    w: i32,
    h: i32,
    /// Its xdg_toplevel, once it has that role.
    toplevel: Option<u32>,
    xdg: Option<u32>,
    configured: bool,
    shown: bool,
    title: String,
    /// The xdg_toplevel app id the program gave (its own claim).
    app_id: String,
    /// The window's visible part inside the buffer (xdg window geometry):
    /// what is around it is the program's own shadow.
    geometry: Option<(i32, i32, i32, i32)>,
    /// A size we asked for and the program has not drawn yet.
    asked: Option<(i32, i32)>,
    asked_serial: u32,
    acked: bool,
    /// The last visible size the desktop was told about.
    last_geo: (i32, i32),
    /// A popup (a menu): its xdg_popup, the parent surface, and where it is
    /// relative to the parent's visible part.
    popup: Option<Popup>,
    /// A sub-surface: its parent surface and position in the parent.
    sub: Option<(u32, i32, i32)>,
    /// The picture with its sub-surfaces drawn over it (empty: none).
    out: Vec<u32>,
    /// The frame mode it asked for (see View::deco_asked).
    deco_asked: u32,
    /// The smallest visible size it asked for (0: it did not say).
    min: (i32, i32),
}

#[derive(Clone, Copy)]
struct Popup {
    id: u32,
    parent: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

/// What a positioner says about where a popup goes.
#[derive(Clone, Copy, Default)]
struct Place {
    size: (i32, i32),
    rect: (i32, i32, i32, i32),
    anchor: u32,
    gravity: u32,
    offset: (i32, i32),
}

impl Place {
    /// The popup's top-left corner relative to its parent's visible part.
    fn position(&self) -> (i32, i32) {
        let (rx, ry, rw, rh) = self.rect;
        // anchor/gravity: 0 none, 1 top, 2 bottom, 3 left, 4 right,
        // 5 top-left, 6 bottom-left, 7 top-right, 8 bottom-right
        let horiz = |e: u32| match e {
            3 | 5 | 6 => -1,
            4 | 7 | 8 => 1,
            _ => 0,
        };
        let vert = |e: u32| match e {
            1 | 5 | 7 => -1,
            2 | 6 | 8 => 1,
            _ => 0,
        };
        let ax = match horiz(self.anchor) {
            -1 => rx,
            1 => rx + rw,
            _ => rx + rw / 2,
        };
        let ay = match vert(self.anchor) {
            -1 => ry,
            1 => ry + rh,
            _ => ry + rh / 2,
        };
        let (w, h) = self.size;
        let x = match horiz(self.gravity) {
            -1 => ax - w,
            1 => ax,
            _ => ax - w / 2,
        };
        let y = match vert(self.gravity) {
            -1 => ay - h,
            1 => ay,
            _ => ay - h / 2,
        };
        (x + self.offset.0, y + self.offset.1)
    }
}

/// What the desktop draws for a window or a popup.
pub struct View<'a> {
    pub px: &'a [u32],
    pub pitch: i32,
    pub layer: Option<u64>,
    pub w: i32,
    pub h: i32,
    pub title: &'a str,
    /// The app id the program claims (xdg_toplevel.set_app_id).
    pub app_id: &'a str,
    /// The visible part of the buffer (x, y, w, h).
    pub geo: (i32, i32, i32, i32),
    /// Who the program asked to draw its frame, through a decoration
    /// protocol: 1 itself, 2 the desktop; 0 if it never asked.
    pub deco_asked: u32,
    /// The smallest visible size the program works at (0: it did not say).
    pub min: (i32, i32),
}

impl Surface {
    fn geo(&self) -> (i32, i32, i32, i32) {
        match self.geometry {
            Some((x, y, w, h)) if w > 0 && h > 0 => {
                let x = x.clamp(0, self.w.max(1) - 1);
                let y = y.clamp(0, self.h.max(1) - 1);
                (x, y, w.min(self.w - x).max(1), h.min(self.h - y).max(1))
            }
            _ => (0, 0, self.w, self.h),
        }
    }
    fn backing(&self) -> (&[u32], i32) {
        if let Some(ref lease) = self.layer {
            (lease.pixels.as_deref().unwrap(), lease.layout.width)
        } else {
            (&self.px, self.w)
        }
    }

    fn view(&self) -> View<'_> {
        View {
            px: if self.out.is_empty() {
                self.backing().0
            } else {
                &self.out
            },
            pitch: if self.out.is_empty() {
                self.backing().1
            } else {
                self.w
            },
            layer: self
                .layer
                .as_ref()
                .filter(|_| self.out.is_empty())
                .map(|l| l.layout.generation),
            w: self.w,
            h: self.h,
            title: &self.title,
            app_id: &self.app_id,
            geo: self.geo(),
            deco_asked: self.deco_asked,
            min: self.min,
        }
    }
}

// A Surface (with its app_id) is the largest object; there are few objects
// and they live in one table, so boxing it would gain nothing.
#[allow(clippy::large_enum_variant)]
enum Obj {
    Display,
    Registry,
    Callback,
    Compositor,
    Region,
    Shm,
    Pool(Rc<RefCell<Pool>>),
    Buffer {
        pool: Rc<RefCell<Pool>>,
        offset: i32,
        w: i32,
        h: i32,
        stride: i32,
    },
    Surface(Surface),
    WmBase,
    Positioner(Place),
    XdgSurface {
        surface: u32,
    },
    Popup {
        surface: u32,
    },
    Toplevel {
        surface: u32,
    },
    Appearance,
    Typed,
    Notice,
    Document,
    Output,
    Seat,
    Pointer {
        version: u32,
    },
    Keyboard,
    DataManager,
    DataDevice,
    /// What a program copied: the names of its kinds.
    DataSource(Vec<String>),
    /// The clipboard as a program sees it (made here, not by the program).
    DataOffer,
    Subcompositor,
    Subsurface {
        surface: u32,
    },
    KdeDecoManager,
    KdeDeco {
        surface: u32,
    },
    XdgDecoManager,
    XdgDeco {
        toplevel: u32,
    },
}

struct Client {
    num: u32,
    /// Offers of the clipboard made so far (their numbers are ours).
    offers: u32,
    fd: u64,
    objs: BTreeMap<u32, Obj>,
    inbuf: Vec<u8>,
    fds: VecDeque<u64>,
    out: Vec<u8>,
    /// Descriptors to send with the next bytes (the keymap).
    out_fds: Vec<u64>,
    dead: bool,
    /// The desktop started it isolated: it may bind `DOCUMENT`.
    given: bool,
    /// Versions of the objects bound to globals (for events added later).
    versions: BTreeMap<u32, u32>,
}

/// One argument of an event.
enum A<'a> {
    U(u32),
    I(i32),
    S(&'a str),
    Arr(&'a [u8]),
}

impl Client {
    fn event(&mut self, id: u32, op: u16, args: &[A]) {
        let start = self.out.len();
        self.out.extend_from_slice(&id.to_le_bytes());
        self.out.extend_from_slice(&[0; 4]);
        for a in args {
            match a {
                A::U(v) => self.out.extend_from_slice(&v.to_le_bytes()),
                A::I(v) => self.out.extend_from_slice(&v.to_le_bytes()),
                A::S(s) => {
                    self.out
                        .extend_from_slice(&(s.len() as u32 + 1).to_le_bytes());
                    self.out.extend_from_slice(s.as_bytes());
                    self.out.push(0);
                    while self.out.len() % 4 != 0 {
                        self.out.push(0);
                    }
                }
                A::Arr(b) => {
                    self.out.extend_from_slice(&(b.len() as u32).to_le_bytes());
                    self.out.extend_from_slice(b);
                    while self.out.len() % 4 != 0 {
                        self.out.push(0);
                    }
                }
            }
        }
        let size = (self.out.len() - start) as u32;
        let w = size << 16 | op as u32;
        self.out[start + 4..start + 8].copy_from_slice(&w.to_le_bytes());
        if self.out.len() > MAX_OUT {
            self.dead = true; // not reading its events
        }
    }

    fn error(&mut self, obj: u32, code: u32, msg: &str) {
        self.event(1, 0, &[A::U(obj), A::U(code), A::S(msg)]);
        self.flush();
        self.dead = true;
    }

    fn delete_id(&mut self, id: u32) {
        self.event(1, 1, &[A::U(id)]);
    }

    fn flush(&mut self) {
        while !self.out.is_empty() {
            match os::unix_send(self.fd, &self.out, &self.out_fds) {
                Ok(0) => break,
                Ok(n) => {
                    self.out.drain(..n);
                    for fd in self.out_fds.drain(..) {
                        let _ = os::close(fd);
                    }
                }
                Err(e) if e.0 == os::EAGAIN => break,
                Err(_) => {
                    self.dead = true;
                    break;
                }
            }
        }
    }

    /// A new object `id` from the client: in its range and unused.
    fn new_id(&mut self, id: u32, obj: Obj) -> bool {
        if id == 0 || id >= 0xff00_0000 || self.objs.contains_key(&id) {
            self.error(1, ERR_INVALID_OBJECT, "invalid new id");
            return false;
        }
        if self.objs.len() >= MAX_OBJECTS {
            self.error(1, ERR_NO_MEMORY, "too many objects");
            return false;
        }
        self.objs.insert(id, obj);
        true
    }

    fn destroy(&mut self, id: u32) {
        self.objs.remove(&id);
        self.delete_id(id);
    }
}

/// Reads the arguments of one request.
struct Args<'a> {
    b: &'a [u8],
    at: usize,
    bad: bool,
}

impl Args<'_> {
    fn u(&mut self) -> u32 {
        if self.at + 4 > self.b.len() {
            self.bad = true;
            return 0;
        }
        let v = u32::from_le_bytes(self.b[self.at..self.at + 4].try_into().unwrap());
        self.at += 4;
        v
    }
    fn i(&mut self) -> i32 {
        self.u() as i32
    }
    fn s(&mut self) -> String {
        let n = self.u() as usize;
        let padded = n.div_ceil(4) * 4;
        if n == 0 || self.at + padded > self.b.len() {
            self.bad |= n != 0;
            return String::new();
        }
        let raw = &self.b[self.at..self.at + n - 1];
        self.at += padded;
        String::from_utf8_lossy(raw).into_owned()
    }
}

/// The system's clock in microseconds, for `answers` and the desktop's timer.
pub fn now_us() -> u64 {
    let (s, us, _) = os::clock();
    s as u64 * 1_000_000 + us as u64
}

pub struct Server {
    /// How long programs take to answer, while the desktop is timed.
    pub answers: Option<answers::Answers>,
    layer_slot: PoolSlot,
    layer_layout: Option<os::gpu::v2::Layout>,
    layer_attempted: bool,
    appearance: (bool, u32),
    listen: u64,
    clients: Vec<Client>,
    next_num: u32,
    serial: u32,
    changes: Vec<Change>,
    /// The screen, for wl_output.
    screen: (i32, i32),
    /// The window the mouse is over.
    pointer_on: Option<Key>,
    /// The window that gets the keys.
    keyboard_on: Option<Key>,
    clip: Clipboard,
}

// sefar_appearance_v1.changed(light: uint, accent_rgb: uint).
// Read-only, sent at bind and when the desktop appearance changes.
fn send_appearance(c: &mut Client, id: u32, (light, accent): (bool, u32)) {
    c.event(id, 0, &[A::U(light as u32), A::U(accent)]);
}

/// wl_data_device.data_offer, its kinds, then selection; or an empty
/// selection.
fn offer(c: &mut Client, device: u32, kinds: &[&str]) {
    if kinds.is_empty() || c.objs.len() >= MAX_OBJECTS || c.offers >= 0xff_fffe {
        return c.event(device, 5, &[A::U(0)]);
    }
    let id = 0xff00_0000 + c.offers;
    c.offers += 1;
    c.objs.insert(id, Obj::DataOffer);
    c.event(device, 0, &[A::U(id)]);
    for kind in kinds {
        c.event(id, 0, &[A::S(kind)]);
    }
    c.event(device, 5, &[A::U(id)]);
}

impl Server {
    pub fn enable_layer(&mut self, layout: os::gpu::v2::Layout) {
        // Old leases can only return their bank to the old generation.
        self.layer_slot = Rc::default();
        self.layer_layout = (layout.available & os::gpu::v2::LAYER != 0).then_some(layout);
        self.layer_attempted = false;
    }

    pub fn set_appearance(&mut self, light: bool, accent: u32) {
        self.appearance = (light, accent);
        for c in &mut self.clients {
            let ids: Vec<_> = c
                .objs
                .iter()
                .filter_map(|(&id, o)| matches!(o, Obj::Appearance).then_some(id))
                .collect();
            for id in ids {
                send_appearance(c, id, self.appearance);
            }
        }
    }

    /// Listen on `SOCKET` (a stale name from an earlier run is removed).
    /// The screen changed size: every bound `wl_output` hears the new mode
    /// (and `done`, from version 2).
    pub fn set_screen(&mut self, screen: (i32, i32)) {
        self.screen = screen;
        for c in &mut self.clients {
            let outs: Vec<u32> = c
                .objs
                .iter()
                .filter(|(_, o)| matches!(o, Obj::Output))
                .map(|(&id, _)| id)
                .collect();
            for id in outs {
                c.event(
                    id,
                    1,
                    &[A::U(3), A::I(screen.0), A::I(screen.1), A::I(60000)],
                );
                if c.versions.get(&id).copied().unwrap_or(1) >= 2 {
                    c.event(id, 2, &[]);
                }
            }
        }
    }

    pub fn start(screen: (i32, i32)) -> os::Result<Server> {
        // /run is made by the kernel at start.
        let _ = os::unlink(SOCKET);
        let listen = os::unix_listen(SOCKET)?;
        Ok(Server {
            layer_slot: Rc::default(),
            layer_layout: None,
            layer_attempted: false,
            answers: None,
            appearance: (false, 0x3286e8),
            listen,
            clients: Vec::new(),
            next_num: 1,
            serial: 1,
            changes: Vec::new(),
            screen,
            pointer_on: None,
            keyboard_on: None,
            clip: Clipboard::default(),
        })
    }

    fn add_client(&mut self, fd: u64, given: bool) -> Option<u32> {
        if self.clients.len() >= MAX_CLIENTS {
            let _ = os::close(fd);
            return None;
        }
        let mut objs = BTreeMap::new();
        objs.insert(1, Obj::Display);
        let num = self.next_num;
        self.clients.push(Client {
            num,
            offers: 0,
            fd,
            objs,
            inbuf: Vec::new(),
            fds: VecDeque::new(),
            out: Vec::new(),
            out_fds: Vec::new(),
            dead: false,
            given,
            versions: BTreeMap::new(),
        });
        self.next_num += 1;
        Some(num)
    }

    /// A connection for a program about to be started isolated: its number
    /// here, and the descriptor to give it.
    pub fn connect(&mut self) -> os::Result<(u32, u64)> {
        let (ours, its) = os::socketpair()?;
        match self.add_client(ours, true) {
            Some(n) => Ok((n, its)),
            None => {
                let _ = os::close(its);
                Err(os::Errno(os::EAGAIN))
            }
        }
    }

    /// The program did not start, or does not answer: forget it.
    pub fn disconnect(&mut self, client: u32) {
        if let Some(c) = self.clients.iter_mut().find(|c| c.num == client) {
            c.dead = true;
        }
    }

    /// Send event `op` of `DOCUMENT` to an isolated program, with `fd`,
    /// which is then closed here.
    fn tell(&mut self, client: u32, op: u16, args: &[A], fd: Option<u64>) {
        let c = self.clients.iter_mut().find(|c| c.num == client);
        let to = c.and_then(|c| {
            let id = c.objs.iter().find(|(_, o)| matches!(o, Obj::Document));
            let id = *id?.0;
            Some((c, id))
        });
        let Some((c, id)) = to else {
            if let Some(fd) = fd {
                let _ = os::close(fd);
            }
            return;
        };
        c.out_fds.extend(fd);
        c.event(id, op, args);
        c.flush();
    }

    /// Give a program its file, open for reading; None: it cannot be read.
    pub fn give(
        &mut self,
        client: u32,
        name: &str,
        read_only: bool,
        (index, count): (u32, u32),
        fd: Option<u64>,
    ) {
        let args = [
            A::S(name),
            A::U(read_only as u32),
            A::U(index),
            A::U(count),
            A::U(fd.is_some() as u32),
        ];
        self.tell(client, 0, &args, fd);
    }

    /// What became of saving: 0 done, 1 failed, 2 the person said no.
    pub fn give_saved(&mut self, client: u32, how: u32, name: &str) {
        self.tell(client, 1, &[A::U(how), A::S(name)], None);
    }

    /// The safety copy left of what it works on, made at `time` ("2026-12-27 14:32").
    pub fn give_draft(&mut self, client: u32, time: &str, fd: u64) {
        self.tell(client, 3, &[A::S(time)], Some(fd));
    }

    /// One of the files beside a program's file, as it asked.
    pub fn give_peek(&mut self, client: u32, index: u32, fd: Option<u64>) {
        let args = [A::U(index), A::U(fd.is_some() as u32)];
        self.tell(client, 2, &args, fd);
    }

    /// Accept, read and answer; returns what changed for the windows.
    pub fn poll(&mut self) -> Vec<Change> {
        while let Ok(fd) = os::unix_accept(self.listen) {
            self.add_client(fd, false);
        }
        for ci in 0..self.clients.len() {
            self.read(ci);
            self.dispatch(ci);
            self.clients[ci].flush();
        }
        if let Some(outcome) = self.clip.poll() {
            self.changes.push(Change::Copied(outcome));
            self.offer_clipboard();
        }
        let (mut gone, mut left) = (Vec::new(), Vec::new());
        self.clients.retain_mut(|c| {
            if !c.dead {
                return true;
            }
            for (&id, o) in &c.objs {
                if let Obj::Surface(s) = o
                    && s.shown
                {
                    gone.push(Key {
                        client: c.num,
                        surface: id,
                    });
                }
            }
            if c.given {
                left.push(c.num);
            }
            for fd in c.fds.drain(..).chain(c.out_fds.drain(..)) {
                let _ = os::close(fd);
            }
            let _ = os::close(c.fd);
            false
        });
        self.changes.extend(gone.into_iter().map(Change::Gone));
        self.changes.extend(left.into_iter().map(Change::Left));
        if self
            .changes
            .iter()
            .any(|c| matches!(c, Change::Gone(k) if Some(*k) == self.pointer_on))
        {
            self.pointer_on = None;
        }
        if self
            .changes
            .iter()
            .any(|c| matches!(c, Change::Gone(k) if Some(*k) == self.keyboard_on))
        {
            self.keyboard_on = None;
        }
        core::mem::take(&mut self.changes)
    }

    fn read(&mut self, ci: usize) {
        let c = &mut self.clients[ci];
        let mut buf = [0u8; 4096];
        let mut fds = [0u64; 28];
        loop {
            match os::unix_recv(c.fd, &mut buf, &mut fds) {
                Ok((0, _)) => {
                    c.dead = true;
                    return;
                }
                Ok((n, k)) => {
                    c.inbuf.extend_from_slice(&buf[..n]);
                    c.fds.extend(&fds[..k]);
                    if c.inbuf.len() > MAX_IN || c.fds.len() > 64 {
                        c.dead = true;
                        return;
                    }
                }
                Err(e) if e.0 == os::EAGAIN => return,
                Err(_) => {
                    c.dead = true;
                    return;
                }
            }
        }
    }

    fn dispatch(&mut self, ci: usize) {
        let mut at = 0;
        loop {
            let c = &self.clients[ci];
            if c.dead || c.inbuf.len() < at + 8 {
                break;
            }
            let id = u32::from_le_bytes(c.inbuf[at..at + 4].try_into().unwrap());
            let w = u32::from_le_bytes(c.inbuf[at + 4..at + 8].try_into().unwrap());
            let (size, op) = ((w >> 16) as usize, (w & 0xffff) as u16);
            if size < 8 || size % 4 != 0 {
                self.clients[ci].error(1, ERR_INVALID_METHOD, "bad message size");
                break;
            }
            if c.inbuf.len() < at + size {
                break;
            }
            let body: Vec<u8> = c.inbuf[at + 8..at + size].to_vec();
            at += size;
            self.request(ci, id, op, &body);
        }
        self.clients[ci].inbuf.drain(..at);
    }

    fn request(&mut self, ci: usize, id: u32, op: u16, body: &[u8]) {
        let mut a = Args {
            b: body,
            at: 0,
            bad: false,
        };
        let kind = match self.clients[ci].objs.get(&id) {
            Some(o) => kind_of(o),
            None => {
                // Requests to an object the client destroyed are ignored
                // (libwayland does the same for zombie objects).
                return;
            }
        };
        let screen = self.screen;
        let serial = self.serial;
        let mut changes = Vec::new();
        let mut commit = false;
        // A program whose copy was replaced; the clipboard to offer again.
        let (mut cancel, mut offered) = (None, false);
        let c = &mut self.clients[ci];
        match (kind, op) {
            // wl_display
            (K::Display, 0) => {
                // sync
                let cb = a.u();
                if !a.bad && c.new_id(cb, Obj::Callback) {
                    c.event(cb, 0, &[A::U(serial)]);
                    c.destroy(cb);
                }
            }
            (K::Display, 1) => {
                let r = a.u();
                if !a.bad && c.new_id(r, Obj::Registry) {
                    let own = c.given.then_some(DOCUMENT);
                    for (name, iface, ver) in GLOBALS.into_iter().chain(own) {
                        c.event(r, 0, &[A::U(name), A::S(iface), A::U(ver)]);
                    }
                }
            }
            // wl_registry.bind(name, interface, version, id)
            (K::Registry, 0) => {
                let name = a.u();
                let iface = a.s();
                let ver = a.u();
                let new = a.u();
                if a.bad {
                    return c.error(id, ERR_INVALID_METHOD, "bad bind");
                }
                let own = c.given.then_some(&DOCUMENT);
                let Some(&(_, gi, gv)) = GLOBALS.iter().chain(own).find(|g| g.0 == name) else {
                    return c.error(id, ERR_INVALID_METHOD, "no such global");
                };
                if gi != iface || ver == 0 || ver > gv {
                    let m = alloc::format!(
                        "cannot bind {} version {} (have {} {})",
                        iface,
                        ver,
                        gi,
                        gv
                    );
                    return c.error(id, ERR_INVALID_METHOD, &m);
                }
                let obj = match gi {
                    "wl_compositor" => Obj::Compositor,
                    "wl_shm" => Obj::Shm,
                    "xdg_wm_base" => Obj::WmBase,
                    "wl_seat" => Obj::Seat,
                    "wl_data_device_manager" => Obj::DataManager,
                    "wl_subcompositor" => Obj::Subcompositor,
                    "org_kde_kwin_server_decoration_manager" => Obj::KdeDecoManager,
                    "zxdg_decoration_manager_v1" => Obj::XdgDecoManager,
                    "sefar_appearance_v1" => Obj::Appearance,
                    "sefar_text_v1" => Obj::Typed,
                    "sefar_notice_v1" => Obj::Notice,
                    "sefar_document_v1" => Obj::Document,
                    _ => Obj::Output,
                };
                if !c.new_id(new, obj) {
                    return;
                }
                c.versions.insert(new, ver);
                match gi {
                    "sefar_document_v1" => changes.push(Change::Document(c.num, Ask::Ready)),
                    "sefar_appearance_v1" => send_appearance(c, new, self.appearance),
                    // default_mode
                    "org_kde_kwin_server_decoration_manager" => {
                        c.event(new, 0, &[A::U(DECO_SERVER)]);
                    }
                    "wl_seat" => {
                        c.event(new, 0, &[A::U(SEAT_POINTER | SEAT_KEYBOARD)]);
                        if ver >= 2 {
                            c.event(new, 1, &[A::S("seat0")]);
                        }
                    }
                    "wl_shm" => {
                        c.event(new, 0, &[A::U(SHM_ARGB8888)]);
                        c.event(new, 0, &[A::U(SHM_XRGB8888)]);
                    }
                    "wl_output" => {
                        // geometry: x, y, mm, subpixel, make, model, transform
                        c.event(
                            new,
                            0,
                            &[
                                A::I(0),
                                A::I(0),
                                A::I(screen.0 * 254 / 960),
                                A::I(screen.1 * 254 / 960),
                                A::I(0),
                                A::S("Sefar OS"),
                                A::S("screen"),
                                A::I(0),
                            ],
                        );
                        // mode: current | preferred, 60 Hz
                        c.event(
                            new,
                            1,
                            &[A::U(3), A::I(screen.0), A::I(screen.1), A::I(60000)],
                        );
                        if ver >= 2 {
                            c.event(new, 3, &[A::I(1)]);
                            c.event(new, 2, &[]);
                        }
                    }
                    _ => {}
                }
            }
            // wl_compositor
            (K::Compositor, 0) => {
                let s = a.u();
                if !a.bad {
                    c.new_id(s, Obj::Surface(Surface::default()));
                }
            }
            (K::Compositor, 1) => {
                let r = a.u();
                if !a.bad {
                    c.new_id(r, Obj::Region);
                }
            }
            (K::Region, 0) => c.destroy(id),
            (K::Region, _) => {}
            // wl_shm.create_pool(id, fd, size)
            (K::Shm, 0) => {
                let new = a.u();
                let size = a.i();
                let Some(fd) = c.fds.pop_front() else {
                    return c.error(id, ERR_INVALID_METHOD, "no descriptor");
                };
                if a.bad || size <= 0 {
                    let _ = os::close(fd);
                    return c.error(id, 1, "invalid size"); // wl_shm.error.invalid_stride
                }
                let pool = Pool {
                    fd,
                    map: os::mmap_fd(fd).ok(),
                };
                if pool.bytes().len() < size as usize {
                    return c.error(id, 2, "cannot map the pool"); // invalid_fd
                }
                c.new_id(new, Obj::Pool(Rc::new(RefCell::new(pool))));
            }
            // wl_shm_pool
            (K::Pool, 0) => {
                let new = a.u();
                let (offset, w, h, stride, format) = (a.i(), a.i(), a.i(), a.i(), a.u());
                let Some(Obj::Pool(p)) = c.objs.get(&id) else {
                    return;
                };
                let p = p.clone();
                let len = p.borrow().bytes().len() as i64;
                let fits = offset >= 0
                    && (1..=MAX_SIDE).contains(&w)
                    && (1..=MAX_SIDE).contains(&h)
                    && stride >= w * 4
                    && offset as i64 + stride as i64 * (h as i64 - 1) + w as i64 * 4 <= len;
                if a.bad || !fits {
                    return c.error(id, 1, "buffer outside the pool"); // invalid_stride
                }
                if format != SHM_ARGB8888 && format != SHM_XRGB8888 {
                    return c.error(id, 0, "unsupported format"); // invalid_format
                }
                c.new_id(
                    new,
                    Obj::Buffer {
                        pool: p,
                        offset,
                        w,
                        h,
                        stride,
                    },
                );
            }
            (K::Pool, 1) => c.destroy(id),
            (K::Pool, 2) => {
                // resize: map the larger region (buffers keep working).
                let size = a.i();
                if let Some(Obj::Pool(p)) = c.objs.get(&id) {
                    let mut p = p.borrow_mut();
                    if size as usize > p.bytes().len() {
                        if let Some(m) = p.map.take() {
                            let _ = os::munmap(m);
                        }
                        p.map = os::mmap_fd(p.fd).ok();
                        if p.bytes().len() < size as usize {
                            drop(p);
                            return c.error(id, 2, "cannot map the pool");
                        }
                    }
                }
            }
            (K::Buffer, 0) => c.destroy(id),
            // wl_surface
            (K::Surface, 0) => {
                let shown = matches!(c.objs.get(&id), Some(Obj::Surface(s)) if s.shown);
                c.destroy(id);
                if shown {
                    let k = Key {
                        client: c.num,
                        surface: id,
                    };
                    changes.push(Change::Gone(k));
                }
            }
            (K::Surface, 1) => {
                let buf = a.u();
                if buf != 0 && !matches!(c.objs.get(&buf), Some(Obj::Buffer { .. })) {
                    return c.error(id, ERR_INVALID_OBJECT, "not a buffer");
                }
                if let Some(Obj::Surface(s)) = c.objs.get_mut(&id) {
                    s.attached = Some(buf);
                }
            }
            (K::Surface, 2 | 9) => {
                let (x, y, w, h) = (a.i(), a.i(), a.i(), a.i());
                if let Some(Obj::Surface(s)) = c.objs.get_mut(&id) {
                    s.damage.add(x, y, w, h);
                }
            }
            (K::Surface, 3) => {
                let cb = a.u();
                if !a.bad
                    && c.new_id(cb, Obj::Callback)
                    && let Some(Obj::Surface(s)) = c.objs.get_mut(&id)
                {
                    s.frames.push(cb);
                }
            }
            (K::Surface, 6) => commit = true,
            (K::Surface, _) => {} // regions, transform, scale, offset
            // xdg_wm_base
            (K::WmBase, 0) => c.destroy(id),
            (K::WmBase, 1) => {
                let p = a.u();
                if !a.bad {
                    c.new_id(p, Obj::Positioner(Place::default()));
                }
            }
            (K::WmBase, 2) => {
                let new = a.u();
                let surface = a.u();
                let ok = matches!(c.objs.get(&surface), Some(Obj::Surface(s)) if s.xdg.is_none());
                if a.bad || !ok {
                    return c.error(id, 0, "surface already has a role"); // role
                }
                if c.new_id(new, Obj::XdgSurface { surface })
                    && let Some(Obj::Surface(s)) = c.objs.get_mut(&surface)
                {
                    s.xdg = Some(new);
                }
            }
            (K::WmBase, 3) => {} // pong
            (K::Positioner, 0) => c.destroy(id),
            (K::Positioner, op) => {
                let v: Vec<i32> = (0..4).map(|_| a.i()).collect();
                a.bad = false; // each request has its own number of arguments
                if let Some(Obj::Positioner(pl)) = c.objs.get_mut(&id) {
                    match op {
                        1 => pl.size = (v[0].clamp(1, MAX_SIDE), v[1].clamp(1, MAX_SIDE)),
                        2 => pl.rect = (v[0], v[1], v[2].max(0), v[3].max(0)),
                        3 => pl.anchor = v[0] as u32,
                        4 => pl.gravity = v[0] as u32,
                        6 => pl.offset = (v[0], v[1]),
                        _ => {} // constraint adjustment, reactive, parent size
                    }
                }
            }
            // xdg_surface
            (K::XdgSurface, 0) => c.destroy(id),
            (K::XdgSurface, 1) => {
                let new = a.u();
                let Some(Obj::XdgSurface { surface }) = c.objs.get(&id) else {
                    return;
                };
                let surface = *surface;
                if a.bad || !c.new_id(new, Obj::Toplevel { surface }) {
                    return;
                }
                if let Some(Obj::Surface(s)) = c.objs.get_mut(&surface) {
                    s.toplevel = Some(new);
                }
            }
            (K::XdgSurface, 2) => {
                // get_popup(id, parent xdg_surface, positioner)
                let (new, parent, pos) = (a.u(), a.u(), a.u());
                let surface = match c.objs.get(&id) {
                    Some(Obj::XdgSurface { surface }) => *surface,
                    _ => return,
                };
                let parent = match c.objs.get(&parent) {
                    Some(Obj::XdgSurface { surface }) => *surface,
                    _ => return c.error(id, ERR_IMPLEMENTATION, "a popup needs a parent"),
                };
                let Some(Obj::Positioner(pl)) = c.objs.get(&pos) else {
                    return c.error(id, ERR_INVALID_OBJECT, "not a positioner");
                };
                let pl = *pl;
                if a.bad || !c.new_id(new, Obj::Popup { surface }) {
                    return;
                }
                let (x, y) = pl.position();
                if let Some(Obj::Surface(s)) = c.objs.get_mut(&surface) {
                    s.popup = Some(Popup {
                        id: new,
                        parent,
                        x,
                        y,
                        w: pl.size.0,
                        h: pl.size.1,
                    });
                }
            }
            (K::XdgSurface, 3) => {
                let g = (a.i(), a.i(), a.i(), a.i());
                if let Some(Obj::XdgSurface { surface }) = c.objs.get(&id) {
                    let surface = *surface;
                    if let Some(Obj::Surface(s)) = c.objs.get_mut(&surface) {
                        s.geometry = Some(g);
                    }
                }
            }
            (K::XdgSurface, 4) => {
                let serial = a.u();
                if let Some(Obj::XdgSurface { surface }) = c.objs.get(&id) {
                    let surface = *surface;
                    if let Some(Obj::Surface(s)) = c.objs.get_mut(&surface)
                        && s.asked.is_some()
                        && serial >= s.asked_serial
                    {
                        s.acked = true;
                    }
                }
            }
            (K::XdgSurface, _) => {}
            // xdg_popup: destroy, grab
            (K::Popup, 0) => {
                let surface = match c.objs.get(&id) {
                    Some(Obj::Popup { surface }) => *surface,
                    _ => return,
                };
                c.destroy(id);
                if let Some(Obj::Surface(s)) = c.objs.get_mut(&surface) {
                    s.popup = None;
                    s.shown = false;
                    s.configured = false;
                }
                if let Some(root) = root_of(c, surface) {
                    changes.push(Change::Update(Key {
                        client: c.num,
                        surface: root,
                    }));
                }
            }
            (K::Popup, _) => {}
            // xdg_toplevel
            (K::Toplevel, 0) => {
                let surface = match c.objs.get(&id) {
                    Some(Obj::Toplevel { surface }) => *surface,
                    _ => return,
                };
                c.destroy(id);
                if let Some(Obj::Surface(s)) = c.objs.get_mut(&surface) {
                    s.toplevel = None;
                    if s.shown {
                        s.shown = false;
                        s.configured = false;
                        let k = Key {
                            client: c.num,
                            surface,
                        };
                        changes.push(Change::Gone(k));
                    }
                }
            }
            (K::Toplevel, 2) => {
                let t = a.s();
                let surface = match c.objs.get(&id) {
                    Some(Obj::Toplevel { surface }) => *surface,
                    _ => return,
                };
                if let Some(Obj::Surface(s)) = c.objs.get_mut(&surface) {
                    s.title = t.chars().take(120).collect();
                    if s.shown {
                        let k = Key {
                            client: c.num,
                            surface,
                        };
                        changes.push(Change::Update(k));
                    }
                }
            }
            (K::Toplevel, 3) => {
                let t = a.s();
                if let Some(Obj::Toplevel { surface }) = c.objs.get(&id) {
                    let surface = *surface;
                    if let Some(Obj::Surface(s)) = c.objs.get_mut(&surface) {
                        s.app_id = t.chars().take(120).collect();
                    }
                }
            }
            // set_min_size(width, height); 0 is "none".
            (K::Toplevel, 8) => {
                let min = (a.i(), a.i());
                if min.0 < 0 || min.1 < 0 {
                    return c.error(id, 5, "a negative size"); // invalid_size
                }
                if let Some(Obj::Toplevel { surface }) = c.objs.get(&id) {
                    let surface = *surface;
                    if let Some(Obj::Surface(s)) = c.objs.get_mut(&surface) {
                        s.min = min;
                    }
                }
            }
            // set_fullscreen(output), unset_fullscreen: taking the screen
            // needs the keyboard, giving it back does not.
            (K::Toplevel, 11 | 12) => {
                if let Some(Obj::Toplevel { surface }) = c.objs.get(&id) {
                    let k = Key {
                        client: c.num,
                        surface: *surface,
                    };
                    if op == 12 || self.keyboard_on == Some(k) {
                        changes.push(Change::Full(k, op == 11));
                    }
                }
            }
            (K::Toplevel, _) => {} // move, resize, sizes, states
            // org_kde_kwin_server_decoration_manager.create(id, surface):
            // the frame is always ours.
            (K::KdeDecoManager, 0) => {
                let new = a.u();
                let surface = a.u();
                if !a.bad && c.new_id(new, Obj::KdeDeco { surface }) {
                    c.event(new, 0, &[A::U(DECO_SERVER)]);
                }
            }
            (K::KdeDecoManager, _) => {}
            // org_kde_kwin_server_decoration: release, request_mode. Asking
            // to draw its own frame gets the answer: the desktop draws it.
            (K::KdeDeco, 0) => c.destroy(id),
            (K::KdeDeco, _) => {
                let mode = a.u();
                if let Some(Obj::KdeDeco { surface }) = c.objs.get(&id) {
                    let surface = *surface;
                    if let Some(Obj::Surface(s)) = c.objs.get_mut(&surface) {
                        s.deco_asked = mode;
                    }
                }
                c.event(id, 0, &[A::U(DECO_SERVER)]);
            }
            // zxdg_decoration_manager_v1: destroy, get_toplevel_decoration
            (K::XdgDecoManager, 0) => c.destroy(id),
            (K::XdgDecoManager, _) => {
                let new = a.u();
                let toplevel = a.u();
                let ok = matches!(c.objs.get(&toplevel), Some(Obj::Toplevel { .. }));
                if a.bad || !ok {
                    return c.error(id, ERR_INVALID_METHOD, "not a toplevel");
                }
                if c.new_id(new, Obj::XdgDeco { toplevel }) {
                    self.serial = self.serial.wrapping_add(1);
                    deco_configure(c, new, toplevel, self.serial);
                }
            }
            // zxdg_toplevel_decoration_v1: destroy, set_mode, unset_mode.
            // Whatever is asked, the desktop draws the frame.
            (K::XdgDeco, 0) => c.destroy(id),
            (K::XdgDeco, op) => {
                // set_mode(mode); unset_mode leaves the choice to us.
                let mode = if op == 1 { a.u() } else { DECO_SERVER };
                if let Some(Obj::XdgDeco { toplevel }) = c.objs.get(&id) {
                    let toplevel = *toplevel;
                    if let Some(Obj::Toplevel { surface }) = c.objs.get(&toplevel) {
                        let surface = *surface;
                        if let Some(Obj::Surface(s)) = c.objs.get_mut(&surface) {
                            s.deco_asked = mode;
                        }
                    }
                    self.serial = self.serial.wrapping_add(1);
                    deco_configure(c, id, toplevel, self.serial);
                }
            }
            // sefar_text_v1 has no requests.
            (K::Typed, _) => {}
            (K::Notice, 1) => {
                let text = a.s();
                if !a.bad {
                    changes.push(Change::Told(c.num, text));
                }
            }
            (K::Notice, _) => {}
            (K::Output, _) => {} // release
            // wl_seat: get_pointer; a keyboard or touch is not offered.
            (K::Seat, 0) => {
                let new = a.u();
                let version = c.versions.get(&id).copied().unwrap_or(1);
                if !a.bad {
                    c.new_id(new, Obj::Pointer { version });
                }
            }
            (K::Seat, 1) => {
                let new = a.u();
                let version = c.versions.get(&id).copied().unwrap_or(1);
                if a.bad || !c.new_id(new, Obj::Keyboard) {
                    return;
                }
                match keymap() {
                    Some((fd, size)) => {
                        c.out_fds.push(fd);
                        c.event(new, 0, &[A::U(KEYMAP_XKB_V1), A::U(size)]);
                    }
                    None => return c.error(id, ERR_NO_MEMORY, "no memory for the keymap"),
                }
                if version >= 4 {
                    // The desktop repeats held keys itself.
                    c.event(new, 5, &[A::I(0), A::I(0)]);
                }
                if let Some(k) = self.keyboard_on
                    && k.client == c.num
                {
                    self.serial = self.serial.wrapping_add(1);
                    let serial = self.serial;
                    c.event(new, 1, &[A::U(serial), A::U(k.surface), A::Arr(&[])]);
                    c.event(new, 4, &[A::U(serial), A::U(0), A::U(0), A::U(0), A::U(0)]);
                }
            }
            (K::Seat, 2) => c.error(id, 0, "no touch on this seat"), // missing_capability
            (K::Keyboard, 0) => c.destroy(id),
            (K::Seat, 3) => c.destroy(id),
            (K::Pointer, 1) => c.destroy(id),
            (K::Pointer, _) => {} // set_cursor: the desktop draws its own
            // copy(size), with a PNG picture; 0: it is larger than may be
            // copied. As with set_selection, only with the keyboard.
            (K::Document, 8) => {
                let size = a.u() as usize;
                let Some(fd) = c.fds.pop_front() else {
                    return c.error(id, ERR_INVALID_METHOD, "no descriptor with copy");
                };
                if a.bad || self.keyboard_on.is_none_or(|k| k.client != c.num) {
                    let _ = os::close(fd);
                    return;
                }
                let png = copy_shared(fd, size.min(clipboard::MOST_PICTURE + 1));
                let outcome = match png {
                    _ if size == 0 || size > clipboard::MOST_PICTURE => {
                        clipboard::Outcome::PictureTooBig
                    }
                    Some(png) => self.clip.set_picture(png.into()),
                    None => clipboard::Outcome::Failed,
                };
                if outcome == clipboard::Outcome::Picture {
                    cancel = self.clip.source.take();
                    offered = true;
                }
                changes.push(Change::Copied(outcome));
            }
            (K::Document, _) => {
                let ask = match op {
                    1 => Ask::Open,
                    2 | 3 | 9 | 10 => {
                        let size = a.u() as usize;
                        let named = matches!(op, 3 | 9);
                        let name = if named { a.s() } else { String::new() };
                        let Some(fd) = c.fds.pop_front() else {
                            return c.error(id, ERR_INVALID_METHOD, "no descriptor with save");
                        };
                        let data = copy_shared(fd, size);
                        match op {
                            2 => Ask::Save(data),
                            3 => Ask::SaveAs(data, name),
                            9 => Ask::Export(data, name),
                            _ => Ask::Draft(data.filter(|d| !d.is_empty())),
                        }
                    }
                    4 => Ask::Show(a.u()),
                    5 => Ask::Peek(a.u()),
                    6 => Ask::Changed(a.u() != 0),
                    7 => Ask::Fresh,
                    _ => return,
                };
                if !a.bad {
                    changes.push(Change::Document(c.num, ask));
                }
            }
            (K::DataManager, 0) => {
                let new = a.u();
                if !a.bad {
                    c.new_id(new, Obj::DataSource(Vec::new()));
                }
            }
            (K::DataManager, 1) => {
                let new = a.u();
                let _seat = a.u();
                if !a.bad
                    && c.new_id(new, Obj::DataDevice)
                    && self.keyboard_on.is_some_and(|k| k.client == c.num)
                {
                    offer(c, new, self.clip.kinds());
                }
            }
            // set_selection(source, serial): only from the program that has
            // the keyboard.
            (K::DataDevice, 1) => {
                let source = a.u();
                if a.bad {
                    return;
                }
                let kinds = match c.objs.get(&source) {
                    Some(Obj::DataSource(k)) => k.as_slice(),
                    _ if source == 0 => &[],
                    _ => return c.error(id, ERR_INVALID_METHOD, "not a data source"),
                };
                // Text before a picture, when it is both.
                let name = clipboard::TEXT
                    .into_iter()
                    .chain([clipboard::PICTURE])
                    .find(|t| kinds.iter().any(|k| k == t));
                if self.keyboard_on.is_none_or(|k| k.client != c.num) {
                    if source != 0 {
                        c.event(source, 2, &[]); // cancelled
                    }
                    return;
                }
                let new = (source != 0).then_some((c.num, source));
                if self.clip.source != new {
                    cancel = core::mem::replace(&mut self.clip.source, new);
                }
                if name.is_none() {
                    self.clip.set(None);
                }
                offered = true;
                if let Some(name) = name
                    && let Some(fd) = self.clip.expect(name == clipboard::PICTURE)
                {
                    c.out_fds.push(fd);
                    c.event(source, 1, &[A::S(name)]); // send(kind, fd)
                }
            }
            (K::DataSource, 0) => {
                let kind = a.s();
                if let Some(Obj::DataSource(kinds)) = c.objs.get_mut(&id)
                    && kinds.len() < 64
                    && kind.len() < 256
                {
                    kinds.push(kind);
                }
            }
            (K::DataSource, 1) => {
                if self.clip.source == Some((c.num, id)) {
                    self.clip.source = None; // what it copied stays
                }
                c.destroy(id)
            }
            (K::DataDevice, 2) => c.destroy(id),
            (K::DataDevice, _) | (K::DataSource, _) => {} // no dragging
            // receive(kind, fd): what it holds, while the program has the keyboard.
            (K::DataOffer, 1) => {
                let kind = a.s();
                let Some(fd) = c.fds.pop_front() else {
                    return c.error(id, ERR_INVALID_METHOD, "no descriptor with receive");
                };
                if self.keyboard_on.is_some_and(|k| k.client == c.num)
                    && self.clip.kinds().contains(&kind.as_str())
                {
                    self.clip.give(fd);
                } else {
                    let _ = os::close(fd);
                }
            }
            // Its number is ours, so no delete_id.
            (K::DataOffer, 2) => {
                c.objs.remove(&id);
            }
            (K::DataOffer, _) => {}
            // wl_subcompositor: destroy, get_subsurface(id, surface, parent)
            (K::Subcompositor, 0) => c.destroy(id),
            (K::Subcompositor, 1) => {
                let (new, surface, parent) = (a.u(), a.u(), a.u());
                let free = matches!(c.objs.get(&surface),
                    Some(Obj::Surface(s)) if s.xdg.is_none() && s.sub.is_none());
                let parent_ok =
                    surface != parent && matches!(c.objs.get(&parent), Some(Obj::Surface(_)));
                if a.bad || !free || !parent_ok {
                    return c.error(id, 0, "bad sub-surface"); // bad_surface
                }
                if c.new_id(new, Obj::Subsurface { surface })
                    && let Some(Obj::Surface(s)) = c.objs.get_mut(&surface)
                {
                    s.sub = Some((parent, 0, 0));
                }
            }
            // wl_subsurface: destroy, set_position; stacking and sync
            // modes are accepted (each commit is shown at once).
            (K::Subsurface, 0) | (K::Subsurface, 1) => {
                let Some(Obj::Subsurface { surface }) = c.objs.get(&id) else {
                    return;
                };
                let surface = *surface;
                let (x, y) = (a.i(), a.i());
                if op == 0 {
                    c.destroy(id);
                }
                let mut top = None;
                if let Some(Obj::Surface(s)) = c.objs.get_mut(&surface)
                    && let Some((parent, ox, oy)) = s.sub
                {
                    s.sub = if op == 0 { None } else { Some((parent, x, y)) };
                    if op == 1 && (ox, oy) == (x, y) {
                        return;
                    }
                    top = Some(sub_root(c, parent));
                }
                a.bad = false;
                if let Some(t) = top {
                    recompose(c, t);
                    if let Some(root) = root_of(c, t) {
                        changes.push(Change::Update(Key {
                            client: c.num,
                            surface: root,
                        }));
                    }
                }
            }
            (K::Subsurface, _) => {}
            (K::Callback, _) => {}
            (_, _) => c.error(id, ERR_INVALID_METHOD, "unknown request"),
        }
        if a.bad {
            c.error(id, ERR_INVALID_METHOD, "message too short");
        }
        self.changes.extend(changes);
        if let Some(old) = cancel.take() {
            self.cancel_source(old);
        }
        if offered {
            self.offer_clipboard();
        }
        if commit {
            self.commit(ci, id);
        }
    }

    fn commit(&mut self, ci: usize, id: u32) {
        let began = self.answers.as_ref().map(|_| now_us());
        self.serial = self.serial.wrapping_add(1);
        let serial = self.serial;
        let c = &mut self.clients[ci];
        let Some(Obj::Surface(s)) = c.objs.get_mut(&id) else {
            return;
        };
        let attached = s.attached.take();
        let damage = core::mem::take(&mut s.damage);
        let mut pixels = None;
        let frames = core::mem::take(&mut s.frames);
        let (toplevel, xdg, configured, popup) = (s.toplevel, s.xdg, s.configured, s.popup);
        if s.acked {
            // The program drew after our size request: whatever it chose
            // stands (it may have limits).
            s.asked = None;
            s.acked = false;
        }
        // The first commit of a window: tell it to choose its own size.
        if let (Some(t), Some(x), false) = (toplevel, xdg, configured) {
            if let Some(Obj::Surface(s)) = c.objs.get_mut(&id) {
                s.configured = true;
            }
            c.event(t, 0, &[A::I(0), A::I(0), A::Arr(&[])]);
            c.event(x, 0, &[A::U(serial)]);
        }
        // A popup's first commit: where it goes and how big it is.
        if let (Some(p), Some(x), false) = (popup, xdg, configured) {
            if let Some(Obj::Surface(s)) = c.objs.get_mut(&id) {
                s.configured = true;
            }
            c.event(p.id, 0, &[A::I(p.x), A::I(p.y), A::I(p.w), A::I(p.h)]);
            c.event(x, 0, &[A::U(serial)]);
        }
        let mut changed = false;
        if let Some(buf) = attached {
            if buf == 0 {
                if let Some(Obj::Surface(s)) = c.objs.get_mut(&id) {
                    s.layer = None;
                    s.px.clear();
                    s.w = 0;
                    s.h = 0;
                }
                changed = true;
            } else if let Some(Obj::Buffer {
                pool,
                offset,
                w,
                h,
                stride,
            }) = c.objs.get(&buf)
            {
                let (w, h, stride, offset) = (*w, *h, *stride as usize, *offset as usize);
                // Keep the surface allocation across frames. Full-screen clients
                // otherwise allocate a second screen-sized Vec on every commit.
                let pool = Rc::clone(pool);
                let Some(Obj::Surface(s)) = c.objs.get_mut(&id) else {
                    return;
                };
                // Only the native unscaled toplevel has a 1:1 damage contract.
                // Always initialize new buffers and preserve the generic path
                // for popups, transformed clients and subsurfaces.
                let plain = s.app_id == "org.sefar.browser"
                    && s.geometry.is_none()
                    && s.toplevel.is_some()
                    && s.out.is_empty();
                let old_layer = s.layer.as_ref().map(|l| l.layout.generation);
                if let Some(layout) = self
                    .layer_layout
                    .filter(|l| l.fits(w, h) && s.toplevel.is_some())
                {
                    if s.layer
                        .as_ref()
                        .is_some_and(|l| l.layout.generation != layout.generation)
                    {
                        s.layer = None;
                    }
                    if s.layer.is_none() && w * h >= 64000 {
                        if !self.layer_attempted {
                            self.layer_attempted = true;
                            *self.layer_slot.0.borrow_mut() = os::gpu::map_layer(layout).ok();
                        }
                        if let Some(bank) = self.layer_slot.0.borrow_mut().take() {
                            s.px = Vec::new();
                            s.layer = Some(Lease {
                                slot: self.layer_slot.clone(),
                                pixels: Some(bank),
                                layout,
                            });
                        }
                    }
                } else {
                    s.layer = None;
                }
                // A new lease must always get a complete frame.
                let (x, y, dw, dh) = if plain
                    && old_layer == s.layer.as_ref().map(|l| l.layout.generation)
                    && (s.w, s.h) == (w, h)
                {
                    damage.region(w, h)
                } else {
                    (0, 0, w, h)
                };
                if plain {
                    pixels = Some((w, h, (x, y, dw, dh)));
                }
                let (px, pitch) = if let Some(lease) = &mut s.layer {
                    (lease.pixels.as_deref_mut().unwrap(), lease.layout.width)
                } else {
                    s.px.resize((w * h) as usize, 0);
                    (s.px.as_mut_slice(), w)
                };
                {
                    let p = pool.borrow();
                    let b = p.bytes();
                    for row in y..y + dh {
                        let start = offset + row as usize * stride + x as usize * 4;
                        let dst = (row * pitch + x) as usize;
                        let out = &mut px[dst..dst + dw as usize];
                        if let Some(line) = b.get(start..start + dw as usize * 4) {
                            for (pixel, q) in out.iter_mut().zip(line.as_chunks::<4>().0) {
                                *pixel = u32::from_le_bytes(*q) & 0x00ff_ffff;
                            }
                        } else {
                            out.fill(0);
                        }
                    }
                }
                s.w = w;
                s.h = h;
                if let (Some(a), Some(began)) = (&mut self.answers, began) {
                    a.picture(c.num, &s.app_id, (began, now_us()));
                }
                c.event(buf, 0, &[]); // wl_buffer.release
                changed = true;
            }
        }
        for cb in frames {
            c.event(cb, 0, &[A::U(serial)]);
            c.destroy(cb);
        }
        let num = c.num;
        let top = sub_root(c, id);
        recompose(c, top);
        if top != id {
            // A sub-surface: its window is redrawn.
            if changed && let Some(root) = root_of(c, top) {
                self.changes.push(Change::Update(Key {
                    client: num,
                    surface: root,
                }));
            }
            return;
        }
        if let Some(Obj::Surface(s)) = c.objs.get_mut(&id)
            && s.popup.is_some()
        {
            s.shown = s.w > 0;
            if let Some(root) = root_of(c, id) {
                self.changes.push(Change::Update(Key {
                    client: num,
                    surface: root,
                }));
            }
            return;
        }
        if let Some(Obj::Surface(s)) = c.objs.get_mut(&id)
            && s.toplevel.is_some()
        {
            let k = Key {
                client: num,
                surface: id,
            };
            if !s.shown && s.w > 0 {
                s.shown = true;
                self.changes.push(Change::New(k));
            } else if s.shown && changed {
                if let Some((w, h, rect)) = pixels
                    && s.out.is_empty()
                {
                    self.changes.push(Change::Pixels(k, w, h, rect));
                } else {
                    self.changes.push(Change::Update(k));
                }
            }
        }
    }

    /// The window's picture, size, title and visible part.
    pub fn window(&self, k: Key) -> Option<View<'_>> {
        let c = self.clients.iter().find(|c| c.num == k.client)?;
        match c.objs.get(&k.surface)? {
            Obj::Surface(s) if s.shown && s.toplevel.is_some() => Some(s.view()),
            _ => None,
        }
    }

    /// The window's popups, oldest first, each with where its visible
    /// part's top-left corner is relative to the window's visible part.
    pub fn popups(&self, k: Key) -> Vec<(i32, i32, View<'_>)> {
        let Some(c) = self.clients.iter().find(|c| c.num == k.client) else {
            return Vec::new();
        };
        c.objs
            .iter()
            .filter_map(|(&id, o)| match o {
                Obj::Surface(s)
                    if s.shown && s.popup.is_some() && root_of(c, id) == Some(k.surface) =>
                {
                    let (x, y) = abs_pos(c, id);
                    Some((x, y, s.view()))
                }
                _ => None,
            })
            .collect()
    }

    /// The window's visible part is now `w` x `h` on the desktop. If the
    /// program changed its own size, returns the size the window should
    /// take; if the person resized the window, asks the program to draw
    /// at the new size.
    pub fn sync_size(
        &mut self,
        k: Key,
        w: i32,
        h: i32,
        maximized: bool,
        full: bool,
        active: bool,
    ) -> Option<(i32, i32)> {
        self.serial = self.serial.wrapping_add(1);
        let serial = self.serial;
        let c = self.clients.iter_mut().find(|c| c.num == k.client)?;
        let Some(Obj::Surface(s)) = c.objs.get_mut(&k.surface) else {
            return None;
        };
        let (_, _, gw, gh) = s.geo();
        if s.last_geo != (gw, gh) {
            s.last_geo = (gw, gh);
            if s.asked.is_none() && (gw, gh) != (w, h) {
                return Some((gw, gh));
            }
        }
        // Restore can arrive before the maximized frame. In that case the
        // visible buffer already matches, but the pending request must still
        // be superseded or the next commit expands the window again.
        if s.asked.unwrap_or((gw, gh)) != (w, h) && w > 0 && h > 0 {
            s.asked = Some((w, h));
            s.asked_serial = serial;
            s.acked = false;
            let (t, x) = (s.toplevel?, s.xdg?);
            let mut states = Vec::new();
            if maximized {
                states.extend_from_slice(&1u32.to_le_bytes());
            }
            if full {
                states.extend_from_slice(&2u32.to_le_bytes());
            }
            if active {
                states.extend_from_slice(&4u32.to_le_bytes());
            }
            c.event(t, 0, &[A::I(w), A::I(h), A::Arr(&states)]);
            c.event(x, 0, &[A::U(serial)]);
            c.flush();
        }
        None
    }

    /// Does the window have popups open (menus)?
    pub fn has_popups(&self, k: Key) -> bool {
        !self.popups(k).is_empty()
    }

    /// The mouse is at (x, y) inside window `k` (None: over no Wayland
    /// window). Sends leave/enter on a change, then motion.
    pub fn pointer_motion(&mut self, at: Option<(Key, i32, i32)>, time: u32) {
        // Over a popup: that surface, in its coordinates; else the window,
        // in its buffer's coordinates (its visible part may be inset).
        let at = at.and_then(|(k, x, y)| {
            let pops = self.popups(k);
            for (px, py, v) in pops.iter().rev() {
                let (gx, gy, gw, gh) = v.geo;
                if x >= *px && y >= *py && x < px + gw && y < py + gh {
                    let c = self.clients.iter().find(|c| c.num == k.client)?;
                    let sid = c.objs.iter().find_map(|(&id, o)| match o {
                        Obj::Surface(s) if core::ptr::eq(s.backing().0.as_ptr(), v.px.as_ptr()) => {
                            Some(id)
                        }
                        _ => None,
                    })?;
                    return Some((
                        Key {
                            client: k.client,
                            surface: sid,
                        },
                        x - px + gx,
                        y - py + gy,
                    ));
                }
            }
            let (gx, gy, _, _) = self.window(k)?.geo;
            Some((k, x + gx, y + gy))
        });
        let old = self.pointer_on;
        let new = at.map(|(k, _, _)| k);
        if old != new {
            if let Some(k) = old {
                self.serial = self.serial.wrapping_add(1);
                let serial = self.serial;
                self.send_pointers(k, |c, p, _| c.event(p, 1, &[A::U(serial), A::U(k.surface)]));
            }
            if let Some((k, x, y)) = at {
                self.serial = self.serial.wrapping_add(1);
                let serial = self.serial;
                self.send_pointers(k, |c, p, _| {
                    c.event(
                        p,
                        0,
                        &[A::U(serial), A::U(k.surface), A::I(x * 256), A::I(y * 256)],
                    )
                });
            }
            self.pointer_on = new;
        } else if let Some((k, x, y)) = at {
            self.send_pointers(k, |c, p, _| {
                c.event(p, 2, &[A::U(time), A::I(x * 256), A::I(y * 256)])
            });
        }
    }

    /// Something was done to window `k`: it may answer with a picture.
    fn asked(&mut self, k: Key) {
        if let Some(a) = &mut self.answers {
            a.ask(k.client, now_us());
        }
    }

    /// wl_pointer.axis uses signed 24.8 fixed-point surface coordinates.
    pub fn pointer_wheel(&mut self, k: Key, notches: i32, time: u32) {
        if self.pointer_on != Some(k) || notches == 0 {
            return;
        }
        self.asked(k);
        let delta = notches.saturating_mul(48 * 256);
        self.send_pointers(k, |c, p, _| {
            c.event(p, 4, &[A::U(time), A::U(0), A::I(delta)])
        });
    }

    /// A button changed over the window under the mouse (Linux codes:
    /// 0x110 left, 0x111 right, 0x112 middle).
    pub fn pointer_button(&mut self, button: u32, pressed: bool, time: u32) {
        let Some(k) = self.pointer_on else {
            return;
        };
        self.asked(k);
        // A press outside the open popups closes them (menus).
        if pressed && let Some(c) = self.clients.iter_mut().find(|c| c.num == k.client) {
            let on_popup =
                matches!(c.objs.get(&k.surface), Some(Obj::Surface(s)) if s.popup.is_some());
            if !on_popup {
                let open: Vec<u32> = c
                    .objs
                    .values()
                    .filter_map(|o| match o {
                        Obj::Surface(s) if s.shown => s.popup.map(|p| p.id),
                        _ => None,
                    })
                    .collect();
                for p in open.into_iter().rev() {
                    c.event(p, 1, &[]); // popup_done
                }
            }
        }
        self.serial = self.serial.wrapping_add(1);
        let serial = self.serial;
        self.send_pointers(k, |c, p, _| {
            c.event(
                p,
                3,
                &[A::U(serial), A::U(time), A::U(button), A::U(pressed as u32)],
            )
        });
    }

    /// Send to every pointer of the client owning `k`, then `frame` (v5).
    fn send_pointers(&mut self, k: Key, f: impl Fn(&mut Client, u32, u32)) {
        let Some(c) = self.clients.iter_mut().find(|c| c.num == k.client) else {
            return;
        };
        let ptrs: Vec<(u32, u32)> = c
            .objs
            .iter()
            .filter_map(|(&id, o)| match o {
                Obj::Pointer { version } => Some((id, *version)),
                _ => None,
            })
            .collect();
        for (p, v) in ptrs {
            f(c, p, v);
            if v >= 5 {
                c.event(p, 5, &[]); // frame
            }
        }
        c.flush();
    }

    /// The window that gets the keys now (the focused one, if it is a
    /// Wayland window): leave and enter on a change.
    pub fn keyboard_focus(&mut self, k: Option<Key>) {
        if k == self.keyboard_on {
            return;
        }
        if let Some(old) = self.keyboard_on {
            self.serial = self.serial.wrapping_add(1);
            let serial = self.serial;
            self.send_keyboards(old, |c, kb| {
                c.event(kb, 2, &[A::U(serial), A::U(old.surface)])
            });
        }
        // The clipboard goes with the keyboard, before it.
        let same = self.keyboard_on.map(|o| o.client) == k.map(|n| n.client);
        self.keyboard_on = k;
        if !same {
            self.offer_clipboard();
        }
        if let Some(new) = k {
            self.serial = self.serial.wrapping_add(1);
            let serial = self.serial;
            self.send_keyboards(new, |c, kb| {
                c.event(kb, 1, &[A::U(serial), A::U(new.surface), A::Arr(&[])]);
                c.event(kb, 4, &[A::U(serial), A::U(0), A::U(0), A::U(0), A::U(0)]);
            });
        }
    }

    /// Text the desktop copied itself (`None`: forget what is there).
    pub fn set_clipboard(&mut self, text: Option<String>) {
        if let Some(old) = self.clip.source.take() {
            self.cancel_source(old);
        }
        self.clip.set(text);
        self.offer_clipboard();
    }

    pub fn clipboard(&self) -> Option<&str> {
        self.clip.text().map(|t| &**t)
    }

    /// A picture the desktop copies itself, as a PNG file.
    pub fn copy_picture(&mut self, png: Arc<[u8]>) -> clipboard::Outcome {
        let outcome = self.clip.set_picture(png);
        if outcome == clipboard::Outcome::Picture {
            if let Some(old) = self.clip.source.take() {
                self.cancel_source(old);
            }
            self.offer_clipboard();
        }
        outcome
    }

    pub fn picture(&self) -> Option<&Arc<[u8]>> {
        self.clip.picture()
    }

    fn cancel_source(&mut self, (client, source): (u32, u32)) {
        if let Some(c) = self.clients.iter_mut().find(|c| c.num == client)
            && matches!(c.objs.get(&source), Some(Obj::DataSource(_)))
        {
            c.event(source, 2, &[]);
            c.flush();
        }
    }

    /// Tell the program that has the keyboard what the clipboard holds.
    fn offer_clipboard(&mut self) {
        let kinds = self.clip.kinds();
        if let Some(k) = self.keyboard_on
            && let Some(c) = self.clients.iter_mut().find(|c| c.num == k.client)
        {
            let devices: Vec<u32> = c
                .objs
                .iter()
                .filter_map(|(&id, o)| matches!(o, Obj::DataDevice).then_some(id))
                .collect();
            for d in devices {
                offer(c, d, kinds);
            }
            c.flush();
        }
    }

    /// A key typed (the desktop's event: character `ch`, key code
    /// `code`, what was `held` with it: `os::HELD_*`) for the window with
    /// the keyboard. False: not one this keyboard has (it is dropped).
    pub fn key(&mut self, ch: u32, code: i32, held: i32, time: u32) -> bool {
        let Some(k) = self.keyboard_on else {
            return false;
        };
        self.asked(k);
        let Some((key, mods)) = evdev_key(ch, code) else {
            return self.typed(k, ch);
        };
        let bit = |on: i32, m: u32| if held & on != 0 { m } else { 0 };
        let mods = mods
            | bit(os::HELD_CTRL, MOD_CTRL)
            | bit(os::HELD_ALT, MOD_ALT)
            // Shift is already in a character (Caps Lock too); other keys
            // have it from here.
            | if ch < 0x20 { bit(os::HELD_SHIFT, MOD_SHIFT) } else { 0 };
        let mut serials = [0u32; 4];
        for s in serials.iter_mut() {
            self.serial = self.serial.wrapping_add(1);
            *s = self.serial;
        }
        self.send_keyboards(k, |c, kb| {
            if mods != 0 {
                c.event(
                    kb,
                    4,
                    &[A::U(serials[0]), A::U(mods), A::U(0), A::U(0), A::U(0)],
                );
            }
            c.event(kb, 3, &[A::U(serials[1]), A::U(time), A::U(key), A::U(1)]);
            c.event(kb, 3, &[A::U(serials[2]), A::U(time), A::U(key), A::U(0)]);
            if mods != 0 {
                c.event(
                    kb,
                    4,
                    &[A::U(serials[3]), A::U(0), A::U(0), A::U(0), A::U(0)],
                );
            }
        });
        true
    }

    /// A character no US key types (an Arabic letter), for a program that
    /// bound sefar_text_v1: typed(key: uint, text: string), where `key` is
    /// the key pressed on the Arabic keyboard, 0 if unknown.
    fn typed(&mut self, k: Key, ch: u32) -> bool {
        let Some(c) = char::from_u32(ch).filter(|c| *c >= '\u{a0}') else {
            return false;
        };
        let key = arabic::key_of(c)
            .and_then(|us| evdev_key(us as u32, 0))
            .map_or(0, |(key, _)| key);
        let Some(client) = self.clients.iter_mut().find(|c| c.num == k.client) else {
            return false;
        };
        let ids: Vec<u32> = client
            .objs
            .iter()
            .filter_map(|(&id, o)| matches!(o, Obj::Typed).then_some(id))
            .collect();
        let mut text = [0u8; 4];
        for id in &ids {
            client.event(*id, 0, &[A::U(key), A::S(c.encode_utf8(&mut text))]);
        }
        client.flush();
        !ids.is_empty()
    }

    fn send_keyboards(&mut self, k: Key, f: impl Fn(&mut Client, u32)) {
        let Some(c) = self.clients.iter_mut().find(|c| c.num == k.client) else {
            return;
        };
        let kbs: Vec<u32> = c
            .objs
            .iter()
            .filter_map(|(&id, o)| matches!(o, Obj::Keyboard).then_some(id))
            .collect();
        for kb in kbs {
            f(c, kb);
        }
        c.flush();
    }

    /// The person closed the window: ask the program to close it.
    pub fn close(&mut self, k: Key) {
        if let Some(c) = self.clients.iter_mut().find(|c| c.num == k.client) {
            let t = match c.objs.get(&k.surface) {
                Some(Obj::Surface(s)) => s.toplevel,
                _ => None,
            };
            if let Some(t) = t {
                c.event(t, 1, &[]);
                c.flush();
            }
        }
    }
}

#[derive(Clone, Copy)]
enum K {
    Display,
    Registry,
    Callback,
    Compositor,
    Region,
    Shm,
    Pool,
    Buffer,
    Surface,
    WmBase,
    Positioner,
    XdgSurface,
    Popup,
    Toplevel,
    Appearance,
    Typed,
    Notice,
    Document,
    Output,
    Seat,
    Pointer,
    Keyboard,
    DataManager,
    DataDevice,
    DataSource,
    DataOffer,
    Subcompositor,
    Subsurface,
    KdeDecoManager,
    KdeDeco,
    XdgDecoManager,
    XdgDeco,
}

fn kind_of(o: &Obj) -> K {
    match o {
        Obj::Display => K::Display,
        Obj::Registry => K::Registry,
        Obj::Callback => K::Callback,
        Obj::Compositor => K::Compositor,
        Obj::Region => K::Region,
        Obj::Shm => K::Shm,
        Obj::Pool(_) => K::Pool,
        Obj::Buffer { .. } => K::Buffer,
        Obj::Surface(_) => K::Surface,
        Obj::WmBase => K::WmBase,
        Obj::Positioner(_) => K::Positioner,
        Obj::XdgSurface { .. } => K::XdgSurface,
        Obj::Popup { .. } => K::Popup,
        Obj::Toplevel { .. } => K::Toplevel,
        Obj::Appearance => K::Appearance,
        Obj::Typed => K::Typed,
        Obj::Notice => K::Notice,
        Obj::Document => K::Document,
        Obj::Output => K::Output,
        Obj::Seat => K::Seat,
        Obj::Pointer { .. } => K::Pointer,
        Obj::Keyboard => K::Keyboard,
        Obj::DataManager => K::DataManager,
        Obj::DataDevice => K::DataDevice,
        Obj::DataSource(_) => K::DataSource,
        Obj::DataOffer => K::DataOffer,
        Obj::Subcompositor => K::Subcompositor,
        Obj::Subsurface { .. } => K::Subsurface,
        Obj::KdeDecoManager => K::KdeDecoManager,
        Obj::KdeDeco { .. } => K::KdeDeco,
        Obj::XdgDecoManager => K::XdgDecoManager,
        Obj::XdgDeco { .. } => K::XdgDeco,
    }
}

/// Tell a program through zxdg_toplevel_decoration_v1 that the desktop
/// draws its frame. The mode applies at the next xdg_surface.configure:
/// the window's first one comes at its first commit; a window already
/// shown gets one now.
fn deco_configure(c: &mut Client, deco: u32, toplevel: u32, serial: u32) {
    c.event(deco, 0, &[A::U(DECO_SERVER)]);
    let Some(Obj::Toplevel { surface }) = c.objs.get(&toplevel) else {
        return;
    };
    if let Some(Obj::Surface(s)) = c.objs.get(surface)
        && s.configured
        && let Some(x) = s.xdg
    {
        c.event(x, 0, &[A::U(serial)]);
    }
}

/// A fresh copy of the keymap in shared memory: (descriptor, size with
/// the final NUL).
fn keymap() -> Option<(u64, u32)> {
    let mut r = [0u8; 8];
    os::getrandom(&mut r);
    let name = alloc::format!("wl-keymap-{:016x}", u64::from_le_bytes(r));
    let size = KEYMAP.len() + 1;
    let fd = os::shm_open(&name, size).ok()?;
    match os::mmap_fd(fd) {
        Ok(m) => {
            m[..KEYMAP.len()].copy_from_slice(KEYMAP.as_bytes());
            m[KEYMAP.len()] = 0;
            let _ = os::munmap(m);
            Some((fd, size as u32))
        }
        Err(_) => {
            let _ = os::close(fd);
            None
        }
    }
}

/// The Linux key (evdev code) that types `ch` on a US keyboard, or the
/// desktop's key `code`, and the modifiers to hold.
fn evdev_key(ch: u32, code: i32) -> Option<(u32, u32)> {
    use os::key;
    if code == key::CTRL_TAB || code == key::CTRL_SHIFT_TAB {
        return Some((
            15,
            MOD_CTRL
                | if code == key::CTRL_SHIFT_TAB {
                    MOD_SHIFT
                } else {
                    0
                },
        ));
    }
    if (key::CTRL_ONE..key::CTRL_ONE + 9).contains(&code) {
        return Some((2 + (code - key::CTRL_ONE) as u32, MOD_CTRL));
    }
    let special = match code {
        key::ENTER => Some(28),
        key::BACKSPACE => Some(14),
        key::TAB => Some(15),
        key::ESCAPE => Some(1),
        key::UP => Some(103),
        key::DOWN => Some(108),
        key::LEFT => Some(105),
        key::RIGHT => Some(106),
        key::HOME => Some(102),
        key::END => Some(107),
        key::DELETE => Some(111),
        key::PAGE_UP | key::SHIFT_PAGE_UP => Some(104),
        key::PAGE_DOWN | key::SHIFT_PAGE_DOWN => Some(109),
        _ => None,
    };
    if let Some(k) = special {
        return Some((k, 0));
    }
    if (key::CTRL_BASE..key::CTRL_BASE + 26).contains(&code) {
        let c = (b'a' + (code - key::CTRL_BASE) as u8) as char;
        return letter(c).map(|k| (k, MOD_CTRL));
    }
    let c = char::from_u32(ch)?;
    if c.is_ascii_uppercase() {
        return letter(c.to_ascii_lowercase()).map(|k| (k, MOD_SHIFT));
    }
    if let Some(k) = letter(c) {
        return Some((k, 0));
    }
    const PLAIN: &[(char, u32)] = &[
        ('1', 2),
        ('2', 3),
        ('3', 4),
        ('4', 5),
        ('5', 6),
        ('6', 7),
        ('7', 8),
        ('8', 9),
        ('9', 10),
        ('0', 11),
        ('-', 12),
        ('=', 13),
        ('[', 26),
        (']', 27),
        (';', 39),
        ('\'', 40),
        ('`', 41),
        ('\\', 43),
        (',', 51),
        ('.', 52),
        ('/', 53),
        (' ', 57),
    ];
    const SHIFTED: &[(char, u32)] = &[
        ('!', 2),
        ('@', 3),
        ('#', 4),
        ('$', 5),
        ('%', 6),
        ('^', 7),
        ('&', 8),
        ('*', 9),
        ('(', 10),
        (')', 11),
        ('_', 12),
        ('+', 13),
        ('{', 26),
        ('}', 27),
        (':', 39),
        ('"', 40),
        ('~', 41),
        ('|', 43),
        ('<', 51),
        ('>', 52),
        ('?', 53),
    ];
    if let Some(&(_, k)) = PLAIN.iter().find(|p| p.0 == c) {
        return Some((k, 0));
    }
    SHIFTED
        .iter()
        .find(|p| p.0 == c)
        .map(|&(_, k)| (k, MOD_SHIFT))
}

/// The key of a lower-case letter.
fn letter(c: char) -> Option<u32> {
    const ROWS: [(&str, u32); 3] = [("qwertyuiop", 16), ("asdfghjkl", 30), ("zxcvbnm", 44)];
    ROWS.iter()
        .find_map(|(row, first)| row.find(c).map(|i| first + i as u32))
}

/// The toplevel surface a surface (or popup chain) belongs to.
fn root_of(c: &Client, mut id: u32) -> Option<u32> {
    for _ in 0..16 {
        match c.objs.get(&id)? {
            Obj::Surface(s) => match (s.toplevel, s.popup) {
                (Some(_), _) => return Some(id),
                (None, Some(p)) => id = p.parent,
                _ => return None,
            },
            _ => return None,
        }
    }
    None
}

/// Where a popup's visible part is relative to its window's visible part.
fn abs_pos(c: &Client, mut id: u32) -> (i32, i32) {
    let (mut x, mut y) = (0, 0);
    for _ in 0..16 {
        match c.objs.get(&id) {
            Some(Obj::Surface(s)) => match s.popup {
                Some(p) => {
                    x += p.x;
                    y += p.y;
                    id = p.parent;
                }
                None => break,
            },
            _ => break,
        }
    }
    (x, y)
}

/// The surface a sub-surface (or a chain of them) is drawn into.
fn sub_root(c: &Client, mut id: u32) -> u32 {
    for _ in 0..16 {
        match c.objs.get(&id) {
            Some(Obj::Surface(s)) => match s.sub {
                Some((parent, _, _)) => id = parent,
                None => break,
            },
            _ => break,
        }
    }
    id
}

/// Draw `top`'s sub-surfaces over its picture, into its `out`.
fn recompose(c: &mut Client, top: u32) {
    let mut subs: Vec<(i32, i32, u32)> = Vec::new();
    for (&id, o) in c.objs.iter() {
        let Obj::Surface(s) = o else { continue };
        if s.sub.is_none() || s.w <= 0 || sub_root(c, id) != top {
            continue;
        }
        // Position relative to `top`'s buffer.
        let (mut x, mut y, mut at) = (0, 0, id);
        for _ in 0..16 {
            match c.objs.get(&at) {
                Some(Obj::Surface(t)) => match t.sub {
                    Some((p, dx, dy)) => {
                        x += dx;
                        y += dy;
                        at = p;
                    }
                    None => break,
                },
                _ => break,
            }
        }
        subs.push((x, y, id));
    }
    let mut out = Vec::new();
    if !subs.is_empty()
        && let Some(Obj::Surface(t)) = c.objs.get(&top)
    {
        let (data, pitch) = t.backing();
        for row in 0..t.h {
            let start = (row * pitch) as usize;
            out.extend_from_slice(&data[start..start + t.w as usize]);
        }
        let (tw, th) = (t.w, t.h);
        for (x, y, id) in subs {
            let Some(Obj::Surface(s)) = c.objs.get(&id) else {
                continue;
            };
            for row in 0..s.h {
                let ty = y + row;
                if ty < 0 || ty >= th {
                    continue;
                }
                for col in 0..s.w {
                    let tx = x + col;
                    if tx >= 0 && tx < tw {
                        out[(ty * tw + tx) as usize] =
                            s.backing().0[(row * s.backing().1 + col) as usize];
                    }
                }
            }
        }
    }
    if let Some(Obj::Surface(t)) = c.objs.get_mut(&top) {
        t.out = out;
    }
}
