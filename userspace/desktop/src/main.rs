// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Sefar OS desktop: compositor, window manager, top bar, dock, start menu,
//! agents hub, notifications, lock screen, the system consent sheet and
//! the built-in apps.
//!
//! Visual identity "Seal Glass" (docs/design/identity.md): frosted glass
//! over a calm wallpaper, and a seal on every window whose colour says who
//! is behind it (jade = system, lapis = you, saffron = a sandboxed agent).
//! System requests appear as a paper sheet that only this process can draw
//! or answer (the kernel's consent channel).
//!
//! One user process owns the framebuffer and input. Everything is drawn
//! into an off-screen scene, copied to the screen when something changes;
//! the mouse cursor is drawn on top separately so moving it is cheap.
//! While drawing, every clickable area is recorded in `hits`, and the
//! pointer is matched against that list (topmost first).
#![no_std]
#![no_main]

extern crate alloc;

mod access;
mod adminpass;
mod ahead;
mod apps;
mod ask;
mod blt;
mod chat;
mod desk;
mod documents;
mod edit;
mod events;
mod filejob;
mod files;
mod frame;
mod gate;
mod icons;
mod installer;
mod layouts;
mod logo;
mod machine;
mod monitor;
mod page;
mod panes;
mod pkginstall;
mod said;
mod settings;
mod shot;
mod shot_view;
mod sound;
mod term;
mod term_view;
mod theme;
mod thumbs;
mod timing;
mod unheard;
mod usage;
mod userapps;
mod users_page;
mod vault;
mod wayland;
mod wifi_menu;

use alloc::string::String;
use alloc::vec::Vec;
use alloc::{format, vec};
use apps::{App, Term};
use desk::What;
use gui::look::{self, Look};
use gui::timing::{Part, within};
use gui::{Canvas, Rect, Screen, Sign, Style, blend, fit, label_width};
use libsefar::{
    self as os, ConsentRequest, EV_DISPLAY, EV_KEY, EV_LID, EV_MOUSE, EV_POWER, EV_WHEEL, Event,
    entry, key,
};
use page::Page;
use panes::Kind;
use sefar_icon::CURSOR;
use theme::*;
use wayland::now_us;

entry!(main);

pub const SAVED_STDERR: u64 = 60;
/// The version of the system (scripts/build-initrd.sh writes it).
pub fn version() -> String {
    let v = os::users::read_file("/share/install/version").unwrap_or_default();
    v.trim().into()
}

/// The full-width bar along the top edge.
pub const BAR_H: i32 = 40;
/// The length of a meter in the top bar (processor, memory).
const METER_W: i32 = 36;
pub const TOP_H: i32 = BAR_H;
/// A short message under the top bar's place.
const PILL_Y: i32 = BAR_H + 16;
const PILL_H: i32 = 42;
pub const TITLE_H: i32 = 46;
pub const RADIUS: i32 = look::WINDOW_RADIUS;
/// A tile of the dock. The mock-up's measures about 43 on its 1344-wide
/// picture (41 at 1280), with gaps of about 16 between tiles.
const DOCK_TILE: i32 = 44;
/// The gap between two tiles of the dock (the mock-up's).
const DOCK_GAP: i32 = 16;
/// Its height, and its distance from the bottom of the screen.
const DOCK_H: i32 = DOCK_TILE + 24;
const DOCK_UP: i32 = 14;

/// Delay before "Allow" can be clicked, so a click meant for something
/// else cannot approve a request that just appeared.
const ARM_MS: u64 = 800;
/// Length of the open animations (windows rise, panels slide in).
const ANIM_MS: u64 = 180;

pub struct AppInfo {
    pub en: &'static str,
    pub ar: &'static str,
    pub trust: Trust,
    pub icon: Icon,
}

pub const APPS: [AppInfo; 12] = [
    AppInfo {
        en: "Files",
        ar: "الملفات",
        trust: Trust::System,
        icon: Icon::Files,
    },
    AppInfo {
        en: "Terminal",
        ar: "الطرفية",
        trust: Trust::User,
        icon: Icon::Terminal,
    },
    AppInfo {
        en: "Assistant",
        ar: "المساعد",
        trust: Trust::Agent,
        icon: Icon::Agent,
    },
    AppInfo {
        en: "System Monitor",
        ar: "مراقب النظام",
        trust: Trust::System,
        icon: Icon::Monitor,
    },
    AppInfo {
        en: "Activity",
        ar: "النشاط",
        trust: Trust::System,
        icon: Icon::Activity,
    },
    AppInfo {
        en: "Settings",
        ar: "الإعدادات",
        trust: Trust::System,
        icon: Icon::Settings,
    },
    AppInfo {
        en: "Install Sefar OS",
        ar: "تثبيت Sefar OS",
        trust: Trust::System,
        icon: Icon::Install,
    },
    AppInfo {
        en: "Welcome",
        ar: "مرحباً",
        trust: Trust::System,
        icon: Icon::Install,
    },
    AppInfo {
        en: "Linux app",
        ar: "برنامج لينكس",
        trust: Trust::User,
        icon: Icon::App,
    },
    AppInfo {
        en: "Install",
        ar: "تثبيت",
        trust: Trust::System,
        icon: Icon::Install,
    },
    AppInfo {
        en: "Sefar Browser",
        ar: "متصفح سفار",
        trust: Trust::User,
        icon: Icon::Browser,
    },
    AppInfo {
        en: "Screenshot",
        ar: "لقطة الشاشة",
        trust: Trust::System,
        icon: Icon::Screenshot,
    },
];
// Stable shortcut id only. The browser remains a sandboxed user app.
const A_BROWSER: usize = 10;
pub const A_FILES: usize = 0;
pub const A_TERMINAL: usize = 1;
pub const A_AGENT: usize = 2;
pub const A_MONITOR: usize = 3;
pub const A_ACTIVITY: usize = 4;
pub const A_SETTINGS: usize = 5;
pub const A_INSTALL: usize = 6;
/// Shown once when the system runs from the USB drive or ISO; never in the
/// dock or Start.
pub const A_WELCOME: usize = 7;
/// A window of a Linux program drawn through Wayland (never in the dock or
/// Start: the program opens it).
pub const A_LINUX: usize = 8;
/// Installing a .sr file opened in Files (never in the dock or Start).
pub const A_PACKAGE: usize = 9;
/// Taking a picture of the screen: no window of its own (shot.rs).
pub const A_SHOT: usize = 11;

/// With this file on the save partition, the desktop prints how long it
/// takes to draw (to compare a change of the look before and after).
const DRAW_TIMING: &str = "/disk/draw-timing";

/// A right-click menu: where it opened, and its items.
/// Words at the corner of the screen until `end`; a click opens the page
/// `tab` of Settings.
struct Notice {
    title: String,
    text: String,
    tab: u32,
    /// From this program: a click goes to its window instead.
    from: Option<u32>,
    end: u64,
}

// Open the compressed executable away from the event loop. The descriptor
// pins the program until spawn has attached its own address-space reference.
struct BrowserLoad {
    user: u32,
    thread: os::thread::JoinHandle,
    result: alloc::sync::Arc<os::thread::Mutex<Option<os::Result<u64>>>>,
}

type Menu = (i32, i32, Vec<(String, MenuAct)>);

/// What a right-click menu item does.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MenuAct {
    Open(usize),
    AddIcon(usize),
    /// An installed app's icon (index in `user_apps`).
    UserIcon(usize),
    /// The icon with this number on the desktop.
    RemoveIcon(usize),
    /// Show a place of Files (`files::places`).
    Place(u8),
    /// Open Settings at this tab.
    Tab(u32),
    /// Do what clicking this button does (Lock, Restart, Shut down...).
    Press(Hit),
    /// Do what this click does in the Files window with this number
    /// (`Win::id`): found again by it, since windows may move in the list,
    /// or close, while the menu is open.
    Files(u64, u32),
    /// Start, or remove, an installed app (index in `user_apps`).
    UserOpen(usize),
    UserRemove(usize),
    /// Cut, copy, paste, select all; false: not now (shown dim).
    Edit(edit::Place, edit::Edit, bool),
    /// Another mode of the screen (`apps::C_MODE` and up); true: the one now.
    Mode(u32, bool),
    /// The same for a setting (`settings::Preferences`).
    Choice(u32, bool),
}

/// The language, the keyboard and the look the person chose, from
/// /disk/desktop.cfg on the save partition (gui/src/look.rs reads and
/// writes it; SDK programs read it too).
fn load_cfg() -> look::Settings {
    look::Settings::parse(&os::users::read_file(look::FILE).unwrap_or_default())
}

impl AppInfo {
    pub fn title(&self, l: Lang) -> &'static str {
        tr(l, self.en, self.ar)
    }
}

// layouts.rs has them written again, to be checked without the system.
const _: () = assert!(
    layouts::SHIFT == os::HELD_SHIFT
        && layouts::CTRL == os::HELD_CTRL
        && layouts::ALTGR == os::HELD_ALTGR
        && layouts::CAPS == os::HELD_CAPS
        && layouts::EXTRA == key::EXTRA
        && layouts::CTRL_BASE == key::CTRL_BASE
        && layouts::CTRL_ONE == key::CTRL_ONE
);

/// A clickable area recorded while drawing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hit {
    Nothing,
    Backdrop,
    Start,
    DockApp(usize),
    DisplayShortcut,
    AgentsButton,
    Clock,
    Lang,
    /// Switch the keyboard between English and Arabic.
    Keyboard,
    WinClose(usize),
    WinMin(usize),
    WinMax(usize),
    /// The right or bottom edge, or the bottom-right corner: resize.
    WinResize(usize),
    WinTitle(usize),
    WinBody(usize),
    /// A window's scroll bar.
    Scroll(usize),
    /// The Wi-Fi icon, menu and password dialog (codes in wifi_menu).
    Wifi(u32),
    /// The sound icon, its panel and Settings > Sound (codes in sound).
    Sound(u32),
    StartApp(usize),
    /// An app installed from a .sefar file (index in `user_apps`).
    UserApp(usize),
    /// A running installed app's tile in the Dock (index in `user_apps`).
    DockUser(usize),
    StartAsk,
    /// A Start menu category, and the Power Menu row.
    StartCat(u8),
    StartPage(usize),
    OpenMedia,
    /// What the system says at the corner (`Ui::notice`).
    Notice,
    PowerMenu,
    /// A desktop icon (its number in `Desk::icons`) and the System
    /// Monitor widget.
    DeskIcon(usize),
    /// The screenshot tool and its card (codes in shot.rs).
    Shot(u8),
    Widget,
    /// An item of the right-click menu.
    Menu(u8),
    /// A menu's name in the top bar: Applications, Places, System, Dev Tools.
    TopMenu(u8),
    Lock,
    TextConsole,
    Restart,
    ShutDown,
    AgentStop(u64),
    OpenActivity,
    OpenSettings,
    Allow,
    Refuse,
    /// Inside an app window: window index and an app-specific code.
    App(usize, u32),
    /// The text of a field, or a terminal's screen (edit.rs).
    Field(edit::Place),
    NotifLang,
    NotifAgents,
    Unlock,
    /// The consent sheet's administrator name (0) and password (1) fields.
    ConsentField(u8),
    ConsentMore,
    /// The first-run setup and login screen (codes in gate.rs).
    Gate(u32),
    LogOut,
    AllowSession,
    Revoke(u64),
    /// Put back what an agent (uid) changed; asks for a second click.
    Undo(u32),
    /// Keep what an agent (uid) changed: it can no longer be undone.
    UndoKeep(u32),
}

/// The next window's number (`Win::id`).
/// How long all drawing took so far, in ms.
static DRAWN: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// The time to tell a double click by. It stands still while the desktop
/// draws: a click that waited for a slow picture is not later for it.
pub fn click_ms() -> u64 {
    os::uptime_ms().saturating_sub(DRAWN.load(core::sync::atomic::Ordering::Relaxed))
}

static WIN_IDS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(1);

fn new_win_id() -> u64 {
    WIN_IDS.fetch_add(1, core::sync::atomic::Ordering::Relaxed)
}

pub struct Win {
    /// Its own number, never given to another window.
    pub id: u64,
    pub kind: usize,
    pub r: Rect,
    pub app: App,
    pub minimized: bool,
    /// When it opened (for the opening animation).
    pub born: u64,
    /// Size and place before snapping or maximising.
    pub restore: Option<Rect>,
    /// Maximised: it fills the screen under the top bar (`max_area`), with
    /// no title bar of its own. Its buttons, name and trust label are in the
    /// top bar instead (`draw_bar_window`), so they never show twice.
    pub max: bool,
    /// The program has the whole screen, the top bar's place too (a video,
    /// a game): its place and `max` from before. `max` is true meanwhile.
    pub full: Option<(Rect, bool)>,
    /// How far the content is scrolled (in the app's unit; see `Bar`).
    pub scroll: i32,
    /// The scroll bar drawn last frame (None: everything fits).
    pub bar: Option<Bar>,
}

/// A scroll bar: where it is, and the content in the app's unit (lines,
/// rows or pixels). `pos` is the first unit shown, counted from the top.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Bar {
    pub track: Rect,
    pub total: i32,
    pub visible: i32,
    pub pos: i32,
    /// Units per wheel notch.
    pub step: i32,
}

impl Bar {
    pub fn max(&self) -> i32 {
        (self.total - self.visible).max(0)
    }
    /// The thumb: its top and height inside the track.
    pub fn thumb(&self) -> (i32, i32) {
        let t = self.track;
        let h = (t.h * self.visible / self.total.max(1)).clamp(24.min(t.h), t.h);
        let y = t.y + (t.h - h) * self.pos / self.max().max(1);
        (y, h)
    }
    /// The position that puts the thumb's top at `y`.
    pub fn pos_at(&self, y: i32) -> i32 {
        let (_, h) = self.thumb();
        let room = (self.track.h - h).max(1);
        ((y - self.track.y) * self.max() / room).clamp(0, self.max())
    }
}

/// Draw `b` (only when the content does not fit).
pub fn draw_bar(s: &mut Canvas, b: &Bar, hot: bool) {
    if b.total <= b.visible {
        return;
    }
    let t = b.track;
    s.round_rect(Rect::new(t.x + t.w - 7, t.y, 5, t.h), 2, edge(), 18);
    let (y, h) = b.thumb();
    let (w, a) = if hot { (8, 150) } else { (5, 95) };
    s.round_rect(Rect::new(t.x + t.w - 2 - w, y, w, h), w / 2, edge(), a);
}

impl Win {
    /// A window of app `kind` itself, not one of Files that chooses a file
    /// for a program.
    fn is_app(&self, kind: usize) -> bool {
        self.kind == kind
            && !matches!(&self.app, App::Job(_))
            && !matches!(&self.app, App::Files(f) if f.chooses().is_some())
    }
    pub fn trust(&self) -> Trust {
        APPS[self.kind].trust
    }
    pub fn content(&self) -> Rect {
        if self.max {
            return self.r;
        }
        Rect::new(
            self.r.x + 1,
            self.r.y + TITLE_H,
            self.r.w - 2,
            self.r.h - TITLE_H - 1,
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    None,
    Start,
    Agents,
    Notifications,
    Wifi,
    Sound,
}

struct Consent {
    req: ConsentRequest,
    shown_ms: u64,
    /// An administrator's action (asked by an unrestricted root program,
    /// such as installing an app) while someone else than root is logged
    /// in: allowing needs an administrator's password.
    admin: bool,
    /// The administrator's name (when the person is not one) and password.
    admin_name: String,
    admin_pass: String,
    /// The field typed into: 0 name, 1 password.
    admin_focus: u8,
    admin_error: bool,
    /// "Show details" was pressed.
    open: bool,
}

pub struct Ui {
    scr: Screen,
    /// How large everything is, if the person chose it.
    scale: Option<u8>,
    /// What a finger or a tablet moved over in the screen's own pixels,
    /// short of one of the desktop's.
    fine: (i32, i32),
    /// Settings > Display: the driver's modes and the picture now (read
    /// once a second), the mode on trial (the one to go back to, and when),
    /// the one kept in the settings file, and a word about the last try.
    pub display: os::DisplayInfo,
    mode_trial: Option<((u32, u32), u64)>,
    saved_mode: Option<(u32, u32)>,
    /// The kept mode still to set at the start (the driver may come later).
    want_mode: Option<((u32, u32), u64)>,
    pub display_note: String,
    pub scene: Canvas,
    bg: Canvas,
    /// A blurred copy of the screen behind the consent sheet.
    frozen: Canvas,
    pub wins: Vec<Win>,
    mx: i32,
    my: i32,
    buttons: u32,
    /// The last mouse event came from a touchpad.
    pad: bool,
    /// Held on the keyboard at the last mouse event (`os::HELD_*`).
    held: i32,
    drag: Option<(i32, i32)>,
    /// Resizing the top window: pointer and window size when it started.
    resizing: Option<(i32, i32, Rect)>,
    /// Dragging a window's scroll bar: (window, pointer y minus thumb top).
    scroll_drag: Option<(usize, i32)>,
    /// A frame dragged over the items of a Files window: its id, and where
    /// it began.
    band: Option<(u64, i32, i32)>,
    /// Copying and deleting under way without a window yet (filejob.rs).
    #[allow(clippy::vec_box)] // windows hold and hand over the same boxes
    jobs: Vec<alloc::boxed::Box<filejob::Job>>,
    /// Last click on a title bar (time, window index), for double-clicks.
    last_title_click: (u64, usize),
    snap: Option<Rect>,
    browser_load: Option<BrowserLoad>,
    live_browser_home: Option<String>,
    zombies: Vec<u64>,
    /// The text editors and picture viewers running.
    docs: Vec<documents::Doc>,
    /// Until then, leaving again loses text that is not saved.
    leave_until: u64,
    cursor_drawn: Option<(i32, i32)>,
    // None probes once per scanout. Software fallback costs no extra syscalls.
    blt: blt::Binding,
    ahead: ahead::Ahead,
    hw_cursor: Option<bool>,
    /// Area that needs redrawing (when not the whole screen).
    dirty: Option<Rect>,
    // Only set if every invalidation in this turn came from the same
    // unscaled client. Any window chrome or layout change clears it.
    pixel_owner: Option<wayland::Key>,
    fast_frames: u64,
    /// The Dock is shown over a maximized window (the pointer went to the
    /// bottom edge of the screen).
    dock_peek: bool,
    /// The top bar is shown over a program that has the whole screen (the
    /// pointer went to the top edge).
    bar_peek: bool,
    /// A short message at the top of the screen, and until when.
    pill: Option<(String, u64)>,
    unheard: unheard::Unheard,
    pub lang: Lang,
    /// The Arabic keyboard layout is on (Alt+Shift switches).
    preferences: settings::Preferences,
    pub kbd_ar: bool,
    /// Settings > Appearance: accent, glass, wallpaper, what the desktop shows.
    pub look: Look,
    /// Drawing times, measured only when /disk/draw-timing exists:
    /// (frames, microseconds in all, the longest, full-screen frames,
    /// when the last line was printed in ms).
    timing: Option<(u64, u64, u64, u64, u64)>,
    /// And what of them, by movement.
    parts: Option<timing::Timing>,
    /// Started from an installed disk (not the USB drive or ISO).
    pub installed: bool,
    /// Apps installed from .sefar files (read again when Start opens).
    pub user_apps: Vec<userapps::UserApp>,
    /// Ids of installed apps this desktop started. A window shows an
    /// installed app's icon only if its program claims that app's id *and*
    /// the desktop started that app: another program cannot dress up as one
    /// the person never opened.
    pub launched: Vec<String>,
    pub hits: Vec<(Rect, Hit)>,
    pub hover: Hit,
    panel: Panel,
    /// Something was drawn on its way to its place: a picture has to follow,
    /// however long the last one took.
    moving: core::cell::Cell<bool>,
    /// When the open panel appeared (for its animation).
    panel_at: u64,
    /// Session grants in force: (pid, seconds left, scope).
    pub grants: Vec<(u64, u64, String)>,
    /// What agents changed that can be undone: (uid, name, paths, kept).
    undo: Vec<(u32, String, usize, usize)>,
    /// Undo button pressed once for this uid; the next press does it.
    undo_armed: Option<u32>,
    /// Keep button pressed once for this uid.
    keep_armed: Option<u32>,
    /// What the last undo did.
    undo_msg: String,
    search: gui::Field,
    /// The last press in a text field or a terminal, while it selects.
    press: Option<edit::Press>,
    /// The Start menu's category (0 = all apps) and whether it shows the
    /// power choices instead of apps.
    start_cat: u8,
    start_page: usize,
    media: Vec<String>,
    /// The last move was to a place, not by a mouse.
    exact: bool,
    media_notice: Option<(String, u64)>,
    /// Something the system says, at the corner of the screen.
    notice: Option<Notice>,
    /// The nearly empty battery was told of already.
    low_told: bool,
    /// The icons on the desktop (desk.rs).
    desk: desk::Desk,
    shots: shot::Shots,
    /// The right-click menu: where, and its items.
    menu: Option<Menu>,
    /// Which of the top bar's menus `menu` is, when it is one.
    menu_top: Option<u8>,
    /// The processor: the last busy and idle ticks read, and how busy it
    /// was since the reading before (percent).
    cpu: ((u64, u64), u32),
    /// The graphics card, where its driver measures it: how long its engines
    /// had worked and when that was read, and how busy they were (percent).
    gpu: Option<((u64, u64), u32)>,
    /// Ethernet: (a device, an address), read once a second.
    net: (bool, bool, bool),
    power_open: bool,
    consent: Option<Consent>,
    pub audit: Vec<String>,
    pub mem_hist: Vec<u32>,
    /// System Monitor's window, and the installed apps started for the
    /// person (process, app id).
    monitor: monitor::Monitor,
    started: Vec<(u64, String)>,
    access: access::Access,
    locked: bool,
    password: String,
    lock_error: bool,
    /// Wi-Fi: what the kernel says, the password dialog, `/bin/wifi` running.
    wifi: wifi_menu::Info,
    sound: sound::Sound,
    wifi_prompt: Option<wifi_menu::Prompt>,
    wifi_job: Option<wifi_menu::Job>,
    pub user: String,
    /// The uid of the person logged in (0: root, or no login on the USB).
    pub user_uid: u32,
    /// Their key, from login to logout (None: not installed, or the disk
    /// cannot keep one).
    vault: Option<vault::Vault>,
    /// First-run setup or login, before the desktop (installed systems).
    gate: Option<gate::Gate>,
    /// Settings > Users: unlocked by whom, and what is typed there.
    users_pg: users_page::Page,
    /// The Wayland server (None: it could not start).
    pub wl: Option<wayland::Server>,
}

fn main(args: &[&str]) -> i32 {
    let installed = args.contains(&"--installed");
    let cfg = load_cfg();
    let scr = match Screen::open(cfg.scale) {
        Ok(s) => s,
        Err(e) => {
            os::eprintln!("desktop: cannot open the screen: {}", e);
            return 1;
        }
    };
    let _ = os::dup2(2, SAVED_STDERR);
    let (w, h) = (scr.w, scr.h);
    let canvases = (Canvas::new(w, h), Canvas::new(w, h), Canvas::new(w, h));
    let (Some(scene), Some(mut bg), Some(mut frozen)) = canvases else {
        let _ = os::fb_release();
        return 1;
    };
    theme::set_look(&cfg.look);
    wallpaper(&mut bg, cfg.look.wallpaper);
    panes::set_picture(&bg, &mut frozen, cfg.look);
    let user = os::users::users()
        .into_iter()
        .find(|u| u.uid != 0)
        .map_or(String::from("root"), |u| u.name);
    let mut ui = Ui {
        scr,
        scale: cfg.scale,
        fine: (0, 0),
        display: os::display_info(),
        mode_trial: None,
        saved_mode: cfg.display,
        want_mode: cfg.display.map(|m| (m, os::uptime_ms() + 10_000)),
        display_note: String::new(),
        scene,
        bg,
        frozen,
        wins: Vec::new(),
        mx: w / 2,
        my: h / 2,
        buttons: 0,
        pad: false,
        held: 0,
        drag: None,
        resizing: None,
        scroll_drag: None,
        band: None,
        jobs: Vec::new(),
        last_title_click: (0, usize::MAX),
        snap: None,
        browser_load: None,
        live_browser_home: None,
        zombies: Vec::new(),
        docs: Vec::new(),
        leave_until: 0,
        cursor_drawn: None,
        blt: blt::Binding::default(),
        ahead: ahead::Ahead::default(),
        hw_cursor: None,
        dirty: None,
        pixel_owner: None,
        fast_frames: 0,
        dock_peek: false,
        bar_peek: false,
        pill: None,
        unheard: Default::default(),
        lang: if cfg.arabic { Lang::Ar } else { Lang::En },
        preferences: settings::Preferences::load(),
        kbd_ar: cfg.keyboard_ar,
        look: cfg.look,
        timing: os::stat(DRAW_TIMING).is_ok().then_some((0, 0, 0, 0, 0)),
        parts: None,
        installed,
        user_apps: userapps::load(),
        launched: Vec::new(),
        hits: Vec::new(),
        hover: Hit::Nothing,
        panel: Panel::None,
        moving: core::cell::Cell::new(false),
        panel_at: 0,
        grants: Vec::new(),
        undo: Vec::new(),
        undo_armed: None,
        keep_armed: None,
        undo_msg: String::new(),
        search: gui::Field::default(),
        press: None,
        start_cat: 0,
        start_page: 0,
        media: Vec::new(),
        exact: false,
        media_notice: None,
        notice: None,
        low_told: false,
        desk: desk::load(),
        shots: shot::Shots::default(),
        menu: None,
        menu_top: None,
        cpu: ((0, 0), 0),
        gpu: None,
        net: (false, false, false),
        power_open: false,
        consent: None,
        audit: Vec::new(),
        mem_hist: Vec::new(),
        monitor: monitor::Monitor::default(),
        started: Vec::new(),
        access: Default::default(),
        locked: false,
        password: String::new(),
        lock_error: false,
        user_uid: 0,
        vault: None,
        gate: gate::Gate::for_boot(installed),
        users_pg: users_page::Page::default(),
        wifi: wifi_menu::Info::default(),
        sound: sound::Sound::default(),
        wifi_prompt: None,
        wifi_job: None,
        user,
        wl: match wayland::Server::start((w, h)) {
            Ok(mut s) => {
                s.set_appearance(cfg.look.light, accent());
                // Only this session's own user (root here) may connect.
                let _ = os::chmod(wayland::SOCKET, 0o600);
                Some(s)
            }
            Err(e) => {
                os::eprintln!("desktop: no Wayland server: {}", e);
                None
            }
        },
    };
    // Installed: the home's folders are made after login, as the person.
    if ui.gate.is_none() {
        files::make_folders();
    }
    theme::set_contrast(ui.preferences.contrast);
    settings::reading(ui.preferences.reading);
    ui.refresh();
    ui.media = files::mounted_media();
    if ui.gate.is_some() {
        // Installed: first-run setup or login first (counts as locked).
        ui.locked = true;
    } else {
        ui.open_session_windows();
        if !installed
            && option_env!("SEFAR_BROWSER_SMOKE") == Some("1")
            && let Some(i) = ui
                .user_apps
                .iter()
                .position(|a| a.id == "org.sefar.browser")
        {
            ui.start_user_app(i);
        }
    }
    if ui.timing.is_some() {
        ui.parts = Some(timing::Timing::new(gui::timing::ticks(), os::uptime_ms()));
        if let Some(wl) = &mut ui.wl {
            wl.answers = Some(wayland::answers::Answers::default());
        }
    }
    ui.render();

    let mut last_sec = u64::MAX;
    let mut on_battery = false;
    let mut quiet_since = os::uptime_ms();
    let began = os::uptime_ms();
    loop {
        let mut changed = false;
        let mut events = ui.ahead.take();
        let read = events.len();
        events.resize(read + 64, Event::default());
        let n = read + os::input_poll(&mut events[read..]);
        if let Some(p) = &mut ui.parts {
            p.events(n);
        }
        let (ox, oy) = (ui.mx, ui.my);
        for e in &mut events[..n] {
            if matches!(e.kind, EV_KEY | EV_MOUSE | EV_WHEEL) {
                ui.preferences.active = os::uptime_ms();
            }
            // Releasing the button that requested standby must not wake it.
            if ui.preferences.dark && e.kind == EV_MOUSE && e.a & 7 == 0 && e.b == 0 && e.c == 0 {
                ui.buttons = 0;
                continue;
            }
            // What wakes a dark screen does nothing else.
            if matches!(e.kind, EV_KEY | EV_MOUSE | EV_WHEEL | EV_POWER) && ui.wake() {
                if e.kind == EV_MOUSE {
                    ui.buttons = e.a & 7;
                }
                changed = true;
                continue;
            }
            // What is held on the keyboard is kept apart from the buttons.
            if e.kind == EV_MOUSE {
                ui.held = (e.a >> os::MOUSE_HELD) as i32;
                ui.exact = e.a & os::MOUSE_OWN_PIXELS != 0;
                if e.a & os::MOUSE_OWN_PIXELS != 0 && ui.scr.scale > 1 {
                    let n = ui.scr.scale;
                    let (x, y) = (ui.fine.0 + e.b, ui.fine.1 + e.c);
                    ui.fine = (x.rem_euclid(n), y.rem_euclid(n));
                    (e.b, e.c) = (x.div_euclid(n), y.div_euclid(n));
                }
                ui.pad = e.a & os::MOUSE_TOUCHPAD != 0;
                e.a &= os::MOUSE_TOUCHPAD - 1;
            }
            let e = &*e;
            // A button press is matched against what is on screen: if an
            // earlier event in this batch changed it (a window was raised),
            // draw it first so the click lands on the right window.
            let press = e.kind == EV_MOUSE && e.a & 1 != 0 && ui.buttons & 1 == 0;
            if press && changed {
                ui.render();
                changed = false;
            }
            let before = ui.buttons;
            match ui.handle(e) {
                Some(true) => changed = true,
                Some(false) => {}
                None => return ui.quit(),
            }
            if e.kind == EV_MOUSE {
                ui.wayland_mouse(before);
            }
        }
        changed |= ui.heard(&events[..n]);
        ui.ahead.recycle(events);
        changed |= ui.pump_terminals();
        changed |= ui.pump_jobs();
        changed |= ui.finish_browser_load();
        changed |= ui.pump_wayland();
        ui.wayland_focus();
        changed |= ui.poll_consent();
        ui.zombies
            .retain(|&pid| matches!(os::try_wait(pid), Ok(None)));
        let now = os::uptime_ms();
        changed |= ui.small_pictures(now);
        changed |= n == 0 && ui.pref_count(now);
        if ui.pill.as_ref().is_some_and(|p| now >= p.1) {
            ui.pill = None;
            changed = true;
        }
        if now / 1000 != last_sec {
            last_sec = now / 1000;
            on_battery = os::battery().is_some_and(|b| b.ac == Some(false) && !b.charging);
            let recording = ui.sound.recording.clone();
            ui.refresh();
            changed |= recording != ui.sound.recording;
            let media = files::mounted_media();
            if !ui.locked
                && !ui.preferences.silent()
                && let Some(name) = media.iter().find(|n| !ui.media.contains(n))
            {
                ui.media_notice = Some((name.clone(), now + 6000));
                changed = true;
            } else if ui
                .media_notice
                .as_ref()
                .is_some_and(|(name, end)| now >= *end || !media.contains(name))
            {
                ui.media_notice = None;
                changed = true;
            }
            ui.media = media;
            changed |= ui.notice_tick(now);
            changed |= ui.display_tick();
            changed |= ui.unheard_tick(now - began);
            changed |= panes::follow_sun();
            changed |= ui.desk_tick();
            changed |= ui.pref_tick();
            // Once a second: the clock, and windows showing live numbers.
            if ui.panel != Panel::None || ui.locked {
                changed = true;
            } else {
                ui.tick_areas();
            }
        }
        if let Some(c) = &ui.consent
            && now >= c.shown_ms + ARM_MS
            && now < c.shown_ms + ARM_MS + 40
        {
            changed = true; // the Allow button becomes active
        }
        changed |= ui.shot_tick(now);
        if ui.animating(now) || ui.moving.take() {
            changed = true;
        }
        if (ox, oy) != (ui.mx, ui.my) {
            let h = ui.hit_at(ui.mx, ui.my);
            if h != ui.hover {
                // Only the two things that change look are redrawn.
                let (old, new) = (ui.hover, h);
                ui.hover = h;
                ui.invalidate_hit(old);
                ui.invalidate_hit(new);
            }
            let over = match h {
                Hit::WinBody(i) => matches!(ui.wins[i].app, App::Monitor),
                _ => false,
            };
            if let Some(r) = ui.monitor.point(ui.mx, ui.my, over) {
                ui.invalidate(r);
            }
        }
        if ui.preferences.dark {
            // Drawn when it wakes.
            changed = false;
            ui.dirty = None;
        }
        let partial = ui.dirty.take();
        let pixel_owner = ui.pixel_owner.take();
        if changed {
            ui.render();
        } else if let Some(area) = partial {
            ui.render_area(area, pixel_owner);
        } else if (ox, oy) != (ui.mx, ui.my) {
            ui.move_cursor();
        }
        ui.report_timing();
        if n != 0 || changed || partial.is_some() {
            quiet_since = now;
        }
        if n == 0 && !changed && partial.is_none() {
            // Keep interactive clients responsive, but let input interrupt an
            // idle desktop immediately instead of polling 100 times per second.
            let busy = !ui.zombies.is_empty()
                || ui
                    .wins
                    .iter()
                    .any(|w| matches!(w.app, App::Wayland(_) | App::Term(_)));
            // Input interrupts these waits. Back off only with no client
            // polling for frames or terminal output.
            os::input_wait(if ui.preferences.dark && !busy {
                250
            } else if ui.preferences.dark {
                100
            } else if on_battery
                && now.saturating_sub(quiet_since) >= 2000
                && ui.consent.is_none()
                && ui.zombies.is_empty()
            {
                // Input interrupts the wait. Any damage restores the normal cadence.
                if busy { 20 } else { 150 }
            } else if busy || now.saturating_sub(ui.preferences.active) < 1000 {
                10
            } else if ui.wins.is_empty() && now.saturating_sub(ui.preferences.active) >= 5000 {
                100
            } else {
                40
            });
        }
    }
}

impl Ui {
    pub fn t(&self, en: &'static str, ar: &'static str) -> &'static str {
        tr(self.lang, en, ar)
    }

    /// Have the small pictures Files asks for made, one after the other.
    /// True: there is a new one to show.
    fn small_pictures(&mut self, now: u64) -> bool {
        let new = thumbs::poll(now);
        let shown = !self.locked && self.wins.iter().any(|w| matches!(w.app, App::Files(_)));
        if shown && let Some(key) = thumbs::next() {
            self.as_person();
            let file = documents::open_file(&key.0);
            self.as_system();
            let run = file.and_then(|file| {
                let pipe = os::pipe().ok();
                let run = pipe.and_then(|(from, to)| {
                    let fds = [(to, 1), (2, 2), (file, 3)];
                    let args = ["images", "--small"];
                    let r =
                        self.start_as_person(|_| os::spawn_isolated("/bin/images", &args, &fds));
                    let _ = os::close(to);
                    if r.is_err() {
                        let _ = os::close(from);
                    }
                    r.ok().map(|pid| (pid, from))
                });
                let _ = os::close(file);
                run
            });
            thumbs::started(key, run);
        }
        new
    }

    fn work_area(&self) -> Rect {
        Rect::new(
            0,
            TOP_H,
            self.scene.w,
            self.scene.h - TOP_H - DOCK_H - DOCK_UP - 10,
        )
    }

    fn quit(&mut self) -> i32 {
        self.stop_jobs();
        for w in &mut self.wins {
            match &mut w.app {
                App::Term(t) => {
                    t.close();
                }
                App::Chat(c) => {
                    c.close();
                }
                _ => {}
            }
        }
        // The text console draws in the mode the computer started in.
        if self.blt.glass
            && let Some(g) = self.blt.for_damage(4096)
        {
            let _ = os::gpu::end_tint(g);
        }
        self.firmware_mode();
        let _ = os::fb_release();
        0
    }

    /// Give the screen back the mode the computer started in, if a driver
    /// changed it (`firmware WxH` in /proc/sefar-display).
    fn firmware_mode(&mut self) {
        let text = os::users::read_file("/proc/sefar-display").unwrap_or_default();
        let fw = text.lines().find_map(|l| {
            let (w, h) = l.strip_prefix("firmware ")?.split_once('x')?;
            Some((w.trim().parse::<u32>().ok()?, h.trim().parse::<u32>().ok()?))
        });
        if let Some((w, h)) = fw
            && (w as i32, h as i32) != (self.scene.w, self.scene.h)
            && text.contains("driver pid")
        {
            let _ = os::gfx_set_mode(w, h);
        }
    }

    fn refresh(&mut self) {
        apps::refresh();
        let n = os::netinfo();
        // Connected: an address from a DHCP server, and no unplugged cable.
        // Unplugged: the driver says there is no cable.
        self.net = (n.up != 0, n.dhcp != 0 && n.link != 1, n.link == 1);
        self.wifi_refresh();
        self.sound_refresh();
        let mut buf = vec![0u8; 12288];
        if let Ok(n) = os::audit_read(&mut buf) {
            let text = String::from_utf8_lossy(&buf[..n]);
            self.audit = text.lines().map(String::from).collect();
        }
        // How busy the processor was since the last reading (top bar).
        let sched = os::users::read_file("/proc/sefar-sched").unwrap_or_default();
        if let Some(now) = frame::cpu_ticks(&sched) {
            if self.cpu.0 != (0, 0) {
                self.cpu.1 = frame::cpu_percent(self.cpu.0, now);
            }
            self.cpu.0 = now;
        }
        // The same of the graphics card.
        self.gpu = os::users::read_file("/proc/sefar-gpu")
            .as_deref()
            .and_then(frame::gpu_worked)
            .map(|worked| {
                let now = (worked, os::uptime_ms());
                (now, self.gpu.map_or(0, |g| frame::gpu_percent(g.0, now)))
            });
        let i = os::sysinfo();
        let used = i.mem_total_kib - i.mem_free_kib;
        self.mem_hist
            .push((used * 1000 / i.mem_total_kib.max(1)) as u32);
        if self.mem_hist.len() > 60 {
            self.mem_hist.remove(0);
        }
        self.monitor_refresh(&sched, &n);
        self.grants = os::consent_grants().unwrap_or_default();
        self.undo = undo_summary(&os::undo_list().unwrap_or_default());
    }

    /// Something is still animating (a window or panel that just opened).
    fn animating(&self, now: u64) -> bool {
        if self.preferences.reduced {
            return false;
        }
        let recent = |t: u64| now < t + ANIM_MS + 20;
        (self.panel != Panel::None && recent(self.panel_at))
            || self.wins.iter().any(|w| recent(w.born))
    }

    /// Animation progress 0..=256 for something that started at `t`.
    fn progress(&self, t: u64) -> i32 {
        if self.preferences.reduced {
            return 256;
        }
        let now = os::uptime_ms();
        let p = (now.saturating_sub(t) * 256 / ANIM_MS).min(256) as i32;
        if p < 256 {
            self.moving.set(true);
        }
        // Ease out: fast at first, gentle at the end.
        256 - (256 - p) * (256 - p) / 256
    }

    /// Vertical offset of a panel that is sliding in.
    fn slide(&self) -> i32 {
        (256 - self.progress(self.panel_at)) * 16 / 256
    }

    /// Right button: a menu for a desktop icon, or for an app in Start or
    /// the dock (open it, put it on the desktop or take it off).
    fn right_click(&mut self) -> bool {
        let l = self.lang;
        if self.edit_menu() {
            return true;
        }
        let (from, what) = match self.hit_at(self.mx, self.my) {
            // In Files: the menu of the item under the pointer (selected
            // first), or of the space between the items.
            // The window comes to the front, as with any click.
            Hit::App(i, code) if matches!(self.wins[i].app, App::Files(_)) => {
                let i = self.raise(i);
                let id = self.wins[i].id;
                self.as_person();
                let App::Files(f) = &mut self.wins[i].app else {
                    self.as_system();
                    return true;
                };
                let items: Vec<(String, MenuAct)> = f
                    .menu(code, l)
                    .into_iter()
                    .map(|(t, c)| (t, MenuAct::Files(id, c)))
                    .collect();
                self.as_system();
                self.menu = (!items.is_empty()).then_some((self.mx, self.my, items));
                self.menu_top = None;
                return true;
            }
            h => match self.what_of(h) {
                Some(w) => (h, w),
                None => return self.menu.take().is_some(),
            },
        };
        let tr = |en: &'static str, ar: &'static str| String::from(tr(l, en, ar));
        let user = match &what {
            What::User(id) => self.user_app(id),
            What::App(_) => None,
        };
        let mut items = vec![(
            tr("Open", "فتح"),
            match (&what, user) {
                (What::App(k), _) => MenuAct::Open(*k),
                (_, Some(u)) => MenuAct::UserOpen(u),
                _ => return false,
            },
        )];
        if self.look.icons {
            items.push(match (self.desk.find(&what), &what, user) {
                (Some(n), ..) => (
                    tr("Remove from desktop", "إزالة من سطح المكتب"),
                    MenuAct::RemoveIcon(n),
                ),
                (None, What::App(k), _) => (
                    tr("Add to desktop", "إضافة إلى سطح المكتب"),
                    MenuAct::AddIcon(*k),
                ),
                (None, _, u) => (
                    tr("Add to desktop", "إضافة إلى سطح المكتب"),
                    MenuAct::UserIcon(u.unwrap_or(usize::MAX)),
                ),
            });
        }
        // An installed app: remove it (the installer asks through the
        // kernel's consent sheet). Not from its icon on the desktop, whose
        // menu takes away the icon only; nor one that is part of the system.
        if let (Some(u), Hit::UserApp(_) | Hit::DockUser(_)) = (user, from)
            && documents::Tool::of(&self.user_apps[u].program).is_none()
        {
            items.push((tr("Remove app…", "إزالة التطبيق…"), MenuAct::UserRemove(u)));
        }
        self.menu = Some((self.mx, self.my, items));
        self.menu_top = None;
        true
    }

    /// A press while the menu is open: run the item under the pointer, or
    /// close the menu. None if there is no menu (or no press).
    fn menu_input(&mut self, press: bool) -> Option<Option<bool>> {
        if !press || self.menu.is_none() {
            return None;
        }
        let at = self.hit_at(self.mx, self.my);
        // A top bar menu's name: its own closes it, another's opens that.
        if let Hit::TopMenu(n) = at {
            let same = self.menu_top == Some(n);
            self.menu = None;
            self.menu_top = None;
            if !same {
                self.open_top_menu(n);
            }
            return Some(Some(true));
        }
        // What cannot be done now does nothing, and leaves the menu open.
        if let Hit::Menu(n) = at
            && let Some(m) = &self.menu
            && matches!(m.2.get(n as usize), Some((_, MenuAct::Edit(_, _, false))))
        {
            return Some(Some(false));
        }
        let act = match at {
            Hit::Menu(n) => self
                .menu
                .as_ref()
                .and_then(|m| m.2.get(n as usize))
                .map(|i| i.1),
            _ => None,
        };
        self.menu = None;
        self.menu_top = None;
        match act {
            Some(MenuAct::Place(n)) => {
                let to = files::places(self.lang).into_iter().nth(n as usize);
                if let Some(p) = to
                    && let Some(i) = self.open(A_FILES)
                {
                    self.panel = Panel::None;
                    self.wins[i].app.go(p.path);
                }
            }
            Some(MenuAct::Tab(t)) => {
                if let Some(i) = self.open(A_SETTINGS)
                    && let App::Settings { tab, .. } = &mut self.wins[i].app
                {
                    *tab = t;
                }
            }
            // The same path as the button it stands for (Lock, Restart,
            // Shut down, the text console), with the same checks.
            Some(MenuAct::Press(h)) => return Some(self.click_hit(h, self.mx, self.my)),
            // Gone (closed meanwhile): nothing to do.
            Some(MenuAct::Files(id, code)) => {
                let at = self.wins.iter().position(|w| w.id == id);
                if let Some(i) = at
                    && matches!(self.wins[i].app, App::Files(_))
                {
                    return Some(self.click_hit(Hit::App(i, code), self.mx, self.my));
                }
            }
            Some(MenuAct::Edit(p, what, _)) => self.edit(p, what),
            Some(MenuAct::Mode(code, _)) => self.display_click(code),
            Some(MenuAct::Choice(code, _)) => self.pref_choice(code),
            Some(MenuAct::Open(k)) => self.open_app(k),
            Some(MenuAct::UserOpen(u)) => {
                self.panel = Panel::None;
                self.start_user_app(u);
            }
            Some(MenuAct::UserRemove(u)) => {
                self.panel = Panel::None;
                if let Some(a) = self.user_apps.get(u) {
                    let id = a.id.clone();
                    if let Ok(pid) = os::spawn(
                        "/bin/app",
                        &["app", "remove", &id],
                        os::INHERIT,
                        os::INHERIT,
                    ) {
                        self.zombies.push(pid);
                    }
                }
            }
            Some(MenuAct::AddIcon(k)) => {
                self.desk.add(What::App(k), self.scene.h);
            }
            Some(MenuAct::UserIcon(u)) => {
                if let Some(a) = self.user_apps.get(u) {
                    self.desk.add(What::User(a.id.clone()), self.scene.h);
                }
            }
            Some(MenuAct::RemoveIcon(n)) => self.desk.remove(n),
            None => {}
        }
        Some(Some(true))
    }

    /// The names of the top bar's menus (decision 4).
    fn top_menu_names(&self) -> [&'static str; 4] {
        [
            self.t("Applications", "التطبيقات"),
            self.t("Places", "الأماكن"),
            self.t("System", "النظام"),
            self.t("Dev Tools", "أدوات المطوّر"),
        ]
    }

    /// Open the top bar's menu `n` under its name. Each item is something
    /// that exists: programs from the same list as Start, places from
    /// Files, the system's own buttons.
    fn open_top_menu(&mut self, n: u8) {
        let l = self.lang;
        let x = self
            .hits
            .iter()
            .find(|(_, h)| *h == Hit::TopMenu(n))
            .map_or(16, |(r, _)| r.x);
        let item =
            |en: &'static str, ar: &'static str, act: MenuAct| (String::from(tr(l, en, ar)), act);
        let items: Vec<(String, MenuAct)> = match n {
            0 => self
                .visible_apps()
                .into_iter()
                .map(|k| (String::from(APPS[k].title(l)), MenuAct::Open(k)))
                .collect(),
            1 => files::places(l)
                .into_iter()
                .enumerate()
                .map(|(i, p)| (p.name, MenuAct::Place(i as u8)))
                .collect(),
            2 => vec![
                item("About Sefar OS", "حول Sefar OS", MenuAct::Tab(2)),
                item("Settings", "الإعدادات", MenuAct::Open(A_SETTINGS)),
                item("Appearance", "المظهر", MenuAct::Tab(4)),
                item("Lock", "قفل", MenuAct::Press(Hit::Lock)),
                item("Restart", "إعادة التشغيل", MenuAct::Press(Hit::Restart)),
                item("Shut down", "إيقاف التشغيل", MenuAct::Press(Hit::ShutDown)),
            ],
            _ => vec![
                item("Terminal", "الطرفية", MenuAct::Open(A_TERMINAL)),
                item("System Monitor", "مراقب النظام", MenuAct::Open(A_MONITOR)),
                item("Activity", "النشاط", MenuAct::Open(A_ACTIVITY)),
                item(
                    "Text console",
                    "الشاشة النصية",
                    MenuAct::Press(Hit::TextConsole),
                ),
            ],
        };
        self.menu = Some((x, BAR_H + 4, items));
        self.menu_top = Some(n);
    }

    /// Whether the menu that is open is that of the screen's modes.
    pub fn modes_open(&self) -> bool {
        self.menu
            .as_ref()
            .is_some_and(|m| matches!(m.2.first(), Some((_, MenuAct::Mode(..)))))
    }

    /// The modes, in a menu under the button that names the one now.
    fn open_modes(&mut self) {
        let now = self.display.picture.or(self.display.firmware);
        let items: Vec<_> = (self.display.modes.iter().enumerate())
            .map(|(i, &(w, h))| {
                let act = MenuAct::Mode(apps::C_MODE + i as u32, now == Some((w, h)));
                (format!("{w} × {h}"), act)
            })
            .collect();
        self.open_under(apps::C_MODES, items);
    }

    /// The choices of a setting under its button: (name, code, chosen).
    fn open_choices(&mut self, code: u32, all: Vec<(String, u32, bool)>) {
        let items = all
            .into_iter()
            .map(|(name, code, on)| (name, MenuAct::Choice(code, on)))
            .collect();
        self.open_under(code, items);
    }

    /// A menu under the button of Settings whose code is `code`, or over it
    /// where the screen ends.
    fn open_under(&mut self, code: u32, items: Vec<(String, MenuAct)>) {
        let button = |h: &&(Rect, Hit)| matches!(h.1, Hit::App(_, c) if c == code);
        let Some(&(b, _)) = self.hits.iter().rev().find(button) else {
            return;
        };
        let (w, h, _) = self.menu_size(&items);
        let x = match self.lang {
            Lang::Ar => b.x,
            Lang::En => b.x + b.w - w,
        };
        let under = b.y + b.h + 6;
        let y = match under + h > self.scene.h - 6 && b.y - 6 - h > TOP_H {
            true => b.y - 6 - h,
            false => under,
        };
        self.menu = Some((x, y, items));
        self.menu_top = None;
    }

    /// How wide and tall a menu is, and one of its rows.
    fn menu_size(&self, items: &[(String, MenuAct)]) -> (i32, i32, i32) {
        let w = items.iter().map(|i| label_width(Style::Body, &i.0)).max();
        let w = match items.first() {
            // The clipboard's menu shows the keys too, the modes a tick.
            Some((_, MenuAct::Edit(..))) => 236,
            Some((_, MenuAct::Mode(..) | MenuAct::Choice(..))) => w.unwrap_or(0) + 72,
            _ => w.unwrap_or(100) + 40,
        };
        // A long list is drawn closer, to stay on the screen.
        let n = items.len().max(1) as i32;
        let step = ((self.scene.h - TOP_H - 24) / n).clamp(22, 36);
        (w, n * step + 12, step)
    }

    fn draw_menu(&mut self) {
        let Some((mx, my, items)) = self.menu.clone() else {
            return;
        };
        let (w, h, step) = self.menu_size(&items);
        let x = mx.min(self.scene.w - w - 6);
        let y = my.min(self.scene.h - h - 6);
        let r = Rect::new(x, y, w, h);
        panes::shadow(&mut self.scene, r, 20, look::SHADOW_MENU);
        panes::draw(&mut self.scene, r, 20, Kind::Menu);
        for (n, (name, act)) in items.iter().enumerate() {
            let row = Rect::new(x + 6, y + 6 + n as i32 * step, w - 12, step - 2);
            let at = row.y + (step - 20) / 2;
            let hit = Hit::Menu(n as u8);
            let off = matches!(act, MenuAct::Edit(_, _, false));
            let on = self.hover == hit && !off;
            if on {
                let kind = if matches!(act, MenuAct::RemoveIcon(_)) {
                    Kind::Stop
                } else {
                    Kind::On
                };
                panes::draw(&mut self.scene, row, 14, kind);
            }
            let ink = match () {
                _ if off => blend(palette().window, palette().muted, 150),
                _ if on => WHITE,
                _ => palette().text,
            };
            let ar = self.lang == Lang::Ar;
            if let MenuAct::Edit(p, what, _) = act {
                let k = what.keys(matches!(p, edit::Place::Term(_)));
                let kc = if on || off { ink } else { palette().muted };
                if ar {
                    self.scene.label(Style::Small, row.x + 12, at + 2, k, kc);
                } else {
                    self.scene
                        .label_right(Style::Small, row.x + row.w - 12, at + 2, k, kc);
                }
            }
            // The one in use has a tick, and all of them room for it.
            let lead = if matches!(act, MenuAct::Mode(..) | MenuAct::Choice(..)) {
                38
            } else {
                12
            };
            if matches!(act, MenuAct::Mode(_, true) | MenuAct::Choice(_, true)) {
                let tx = if ar { row.x + row.w - 30 } else { row.x + 12 };
                self.scene
                    .sign(Sign::Ok, Rect::new(tx, at + 1, 18, 18), ink, 255);
            }
            if ar {
                self.scene
                    .label_right(Style::Body, row.x + row.w - lead, at, name, ink);
            } else {
                self.scene.label(Style::Body, row.x + lead, at, name, ink);
            }
            self.hit(row, hit);
        }
    }

    /// Bring app `k` forward, opening it if it is not running.
    fn browser_index(&self) -> Option<usize> {
        self.user_apps
            .iter()
            .position(|a| a.id == userapps::BROWSER_ID && a.program == "/bin/sefar-browser")
    }

    fn open_app(&mut self, k: usize) {
        if k == A_BROWSER {
            self.panel = Panel::None;
            if let Some(u) = self.browser_index() {
                if let Some(i) = (0..self.wins.len()).rfind(|&i| self.user_app_of(i) == Some(u)) {
                    self.wins[i].minimized = false;
                    self.raise(i);
                } else {
                    self.start_user_app(u);
                }
            }
            return;
        }
        self.panel = Panel::None;
        match self.wins.iter().rposition(|w| w.is_app(k)) {
            Some(i) => {
                self.wins[i].minimized = false;
                self.raise(i);
            }
            None => {
                self.open(k);
            }
        }
    }

    fn set_panel(&mut self, p: Panel) {
        self.panel = if self.panel == p { Panel::None } else { p };
        if self.panel == Panel::Start {
            // Not what was searched for the last time.
            self.search.clear();
            self.load_user_apps();
        }
        self.panel_at = os::uptime_ms();
    }

    fn poll_consent(&mut self) -> bool {
        if self.consent.is_some() {
            return false;
        }
        match os::consent_next() {
            Ok(Some(req)) => {
                // Freeze a blurred picture of the screen behind the sheet
                // (the scene is redrawn from it, so it can be the scratch).
                self.frozen.copy_from(&self.scene);
                self.frozen.blur(&mut self.scene, 10, 2);
                let admin = req.uid == 0 && req.caps == os::cap::ALL && self.user_uid != 0;
                let ask_name = admin && !os::users::is_admin(&self.user);
                self.consent = Some(Consent {
                    req,
                    shown_ms: os::uptime_ms(),
                    admin,
                    admin_name: String::new(),
                    admin_pass: String::new(),
                    admin_focus: if ask_name { 0 } else { 1 },
                    admin_error: false,
                    open: false,
                });
                self.panel = Panel::None;
                self.drag = None;
                self.menu = None;
                self.menu_top = None;
                self.snap = None;
                true
            }
            _ => false,
        }
    }

    fn answer_consent(&mut self, answer: u64) {
        if let Some(c) = self.consent.take() {
            let _ = os::consent_reply(c.req.id, answer);
            self.refresh();
        }
    }

    fn armed(&self) -> bool {
        self.consent
            .as_ref()
            .is_some_and(|c| os::uptime_ms() >= c.shown_ms + ARM_MS)
    }

    /// Open (or bring forward) an app.
    pub fn open(&mut self, kind: usize) -> Option<usize> {
        if kind == A_SHOT {
            self.open_shot();
            return None;
        }
        // Single-instance apps are raised instead of opened twice.
        if kind != A_TERMINAL
            && kind != A_AGENT
            && let Some(i) = self.wins.iter().position(|w| w.is_app(kind))
        {
            self.wins[i].minimized = false;
            return Some(self.raise(i));
        }
        let (app, cw, ch) = match kind {
            A_TERMINAL => {
                match self.start_as_person(|_| Term::spawn_tty(80, 24, "/bin/sh", &["sh"])) {
                    Ok(t) => (App::Term(t), 80 * 8 + 28, 24 * 16 + 24),
                    Err(e) => {
                        os::eprintln!("desktop: /bin/sh: {}", e);
                        return None;
                    }
                }
            }
            A_AGENT => match chat::Chat::spawn() {
                Ok(c) => (App::Chat(c), 640, 520),
                Err(e) => {
                    os::eprintln!("desktop: /bin/ai: {}", e);
                    return None;
                }
            },
            A_FILES => {
                // Most of the screen, as in the mock-up, within the space
                // between the top bar and the dock.
                let wa = self.work_area();
                let cw = (wa.w - 122).clamp(640, 1158);
                let ch = (wa.h - TITLE_H - 25).clamp(400, 597);
                // It lists the person's home, as them.
                self.as_person();
                let f = App::files();
                self.as_system();
                (f, cw, ch)
            }
            A_MONITOR => {
                let wa = self.work_area();
                let cw = (wa.w - 80).clamp(400, 1078);
                (App::Monitor, cw, (wa.h - TITLE_H - 25).clamp(400, 640))
            }
            A_ACTIVITY => (
                App::Activity {
                    filter: 0,
                    raw: false,
                },
                640,
                520,
            ),
            A_INSTALL => (App::Install(installer::Installer::new()), 720, 560),
            A_WELCOME => (App::Welcome, 620, 420),
            _ => (
                App::Settings {
                    tab: 4,
                    key: String::new(),
                    note: String::new(),
                },
                (self.work_area().w - 36).clamp(450, 922),
                (self.work_area().h - TITLE_H - 17).clamp(400, 601),
            ),
        };
        Some(self.place(kind, app, cw, ch))
    }

    /// Put a new window of app `kind` on the screen, its content `cw` x `ch`.
    fn place(&mut self, kind: usize, app: App, cw: i32, ch: i32) -> usize {
        let k = self.wins.len() as i32;
        let wa = self.work_area();
        let (w, h) = (cw + 2, ch + TITLE_H + 1);
        let margin = if self.look.icons { 144 } else { 60 };
        let x = (wa.x + margin + 36 * (k % 6)).min(wa.x + wa.w - w).max(0);
        let y = (wa.y + 26 + 28 * (k % 6)).min(wa.y + wa.h - h).max(wa.y);
        let (x, y) = if matches!(kind, A_SETTINGS | A_FILES | A_MONITOR) {
            let room = (wa.h - h).max(0);
            (
                wa.x + (wa.w - w).max(0) / 2,
                wa.y + (room / 2).max(room.min(22)),
            )
        } else {
            (x, y)
        };
        self.wins.push(Win {
            id: new_win_id(),
            kind,
            r: Rect::new(x, y, w, h),
            app,
            minimized: false,
            born: os::uptime_ms(),
            restore: None,
            max: false,
            full: None,
            scroll: 0,
            bar: None,
        });
        self.wins.len() - 1
    }

    fn raise(&mut self, i: usize) -> usize {
        let w = self.wins.remove(i);
        self.wins.push(w);
        self.wins.len() - 1
    }

    fn focused(&self) -> Option<usize> {
        self.wins.iter().rposition(|w| !w.minimized)
    }

    fn close(&mut self, i: usize) {
        if self.close_document(i) {
            return;
        }
        if matches!(self.wins[i].app, App::Settings { .. }) {
            self.preferences.reset();
            // Settings > Users locks again.
            self.users_pg = users_page::Page::default();
        }
        let mut w = self.wins.remove(i);
        if matches!(w.app, App::Files(_))
            && !self.wins.iter().any(|w| matches!(w.app, App::Files(_)))
        {
            thumbs::trim();
        }
        if let App::Files(f) = &w.app
            && let Some(client) = f.chooses()
        {
            self.file_chosen(client, None);
        }
        let pid = match &mut w.app {
            App::Term(t) => t.close(),
            App::Chat(c) => c.close(),
            App::Install(st) => st.close(),
            App::Package(st) => st.close(),
            App::Job(_) => {
                if let App::Job(j) = w.app {
                    self.job_closed(j);
                }
                return;
            }
            App::Wayland(k) => {
                if let Some(wl) = &mut self.wl {
                    wl.close(*k);
                }
                None
            }
            _ => None,
        };
        if let Some(pid) = pid {
            self.zombies.push(pid);
        }
    }

    /// Running agents: (window index, pid).
    pub fn agents(&self) -> Vec<(usize, u64)> {
        self.wins
            .iter()
            .enumerate()
            .filter_map(|(i, w)| match &w.app {
                App::Chat(c) if c.alive => Some((i, c.pid)),
                _ => None,
            })
            .collect()
    }

    fn hit_at(&self, x: i32, y: i32) -> Hit {
        self.hits
            .iter()
            .rev()
            .find(|(r, _)| r.contains(x, y))
            .map_or(Hit::Nothing, |(_, h)| *h)
    }

    pub fn hit(&mut self, r: Rect, h: Hit) {
        self.hits.push((r, h));
    }

    // ----- Input -----

    /// Returns Some(redraw needed), or None to quit the desktop.
    fn handle(&mut self, e: &Event) -> Option<bool> {
        match e.kind {
            // The power button: show the Start menu with Restart and Shut
            // down (on the lock screen it stays locked).
            EV_POWER => {
                if !self.locked && self.panel != Panel::Start {
                    self.set_panel(Panel::Start);
                }
                self.shots.open = false;
                self.power_open = true;
                os::audit("power button: shutdown choices shown");
                Some(true)
            }
            EV_WHEEL => {
                Some(!self.locked && self.wheel(if self.preferences.reverse { -e.c } else { e.c }))
            }
            EV_DISPLAY => {
                let changed = self.screen_changed();
                if self.preferences.dark {
                    self.paint_black();
                }
                Some(changed)
            }
            EV_LID => {
                self.lid_moved(e.a != 0);
                Some(true)
            }
            EV_MOUSE => {
                // What points at a place on the screen has no speed.
                let (x, y) = if self.exact {
                    (e.b, e.c)
                } else {
                    self.preferences.moved(e.b, e.c, self.pad)
                };
                self.mx = (self.mx + x).clamp(0, self.scene.w - 1);
                self.my = (self.my + y).clamp(0, self.scene.h - 1);
                // The hidden Dock shows at the bottom edge and stays while
                // the pointer is over it.
                let dock_top = self.scene.h - DOCK_UP - DOCK_H;
                let peek = if self.dock_peek {
                    self.my >= dock_top - 20
                } else {
                    self.my >= self.scene.h - 3
                };
                let bar_peek = if self.bar_peek {
                    self.my < BAR_H + 24
                } else {
                    self.my == 0
                };
                let peek_changed = peek != self.dock_peek || bar_peek != self.bar_peek;
                self.dock_peek = peek;
                self.bar_peek = bar_peek;
                let pressed = e.a & 1 != 0 && self.buttons & 1 == 0;
                let released = e.a & 1 == 0 && self.buttons & 1 != 0;
                let right = e.a & 2 != 0 && self.buttons & 2 == 0;
                if pressed || released {
                    panes::set_pressed(pressed);
                    self.invalidate_hit(self.hover);
                }
                self.buttons = e.a;
                if self.locked {
                    if pressed {
                        return self.click(self.mx, self.my);
                    }
                    return Some(false);
                }
                if self.shots.open && self.consent.is_none() {
                    return Some(self.shot_mouse(pressed, right));
                }
                if peek_changed && e.a == 0 && !released {
                    return Some(true); // draw the Dock, or hide it again
                }
                if let Some(m) = self.menu_input(pressed || right) {
                    return m;
                }
                // While a top bar menu is open, pointing at another's name
                // opens that one.
                if let Some(open) = self.menu_top
                    && let Hit::TopMenu(n) = self.hit_at(self.mx, self.my)
                    && n != open
                {
                    self.open_top_menu(n);
                    return Some(true);
                }
                if right {
                    return Some(self.right_click());
                }
                if self.desk.drag.is_some() {
                    return Some(self.desk_drag_move(released));
                }
                if self.desk.press.is_some() {
                    return Some(self.start_drag().unwrap_or(true));
                }
                let under = self.hit_at(self.mx, self.my);
                if pressed && self.start_press(under) {
                    return Some(false);
                }
                if pressed
                    && let Hit::DeskIcon(n) = under
                    && let Some(i) = self.desk.icons.get(n)
                {
                    self.desk.drag = Some((n, self.mx - i.x, self.my - i.y, false));
                    return Some(false);
                }
                if let Some((i, grab)) = self.scroll_drag {
                    if released || e.a & 1 == 0 {
                        self.scroll_drag = None;
                        return Some(true);
                    }
                    let pos = self
                        .wins
                        .get(i)
                        .and_then(|w| w.bar)
                        .map(|b| b.pos_at(self.my - grab));
                    return Some(pos.is_some_and(|p| self.set_scroll(i, p)));
                }
                if pressed
                    && let Hit::Scroll(i) = self.hit_at(self.mx, self.my)
                    && let Some(b) = self.wins[i].bar
                {
                    let i = self.raise(i);
                    let (ty, th) = b.thumb();
                    // On the thumb: drag it from where it was taken. Elsewhere
                    // on the track: jump there, the thumb centred on the pointer.
                    let grab = if (ty..ty + th).contains(&self.my) {
                        self.my - ty
                    } else {
                        th / 2
                    };
                    self.scroll_drag = Some((i, grab));
                    self.set_scroll(i, b.pos_at(self.my - grab));
                    return Some(true);
                }
                if self.band.is_some() {
                    return Some(self.band_move(e.a & 1 == 0));
                }
                if self.drag.is_some() {
                    return Some(self.drag_move(released));
                }
                if self.resizing.is_some() {
                    return Some(self.resize_move(released));
                }
                // In a field or a terminal the mouse selects.
                if let Some(changed) = self.edit_drag() {
                    return Some(changed);
                }
                if pressed && self.consent.is_none() && self.edit_press() {
                    return Some(true);
                }
                if pressed {
                    let r = self.click(self.mx, self.my);
                    self.start_band(under);
                    return r;
                }
                Some(false)
            }
            EV_KEY => {
                if e.b == key::LAYOUT {
                    self.next_keyboard();
                    return Some(true);
                }
                if !self.preferences.counts(e.c & os::HELD_REPEAT != 0, e.b) {
                    return Some(false);
                }
                let mut e = *e;
                let on = self.keyboard();
                if on == 2 {
                    use layouts::Out;
                    let accent = &mut self.preferences.accent;
                    let (one, two) = match layouts::french(e.a, e.b, e.c, accent) {
                        Out::Same => return Some(self.key(&e)),
                        Out::Nothing => return Some(false),
                        Out::One(c) => (Some(c), None),
                        Out::Two(a, c) => (Some(a), Some(c)),
                        Out::Code(b) => {
                            (e.a, e.b) = (0, b);
                            (None, None)
                        }
                    };
                    // The third sign of a key is no Alt shortcut.
                    if e.c & os::HELD_ALTGR != 0 {
                        e.c &= !os::HELD_ALT;
                    }
                    if one.is_none() {
                        return Some(self.key(&e));
                    }
                    let mut changed = false;
                    for c in one.into_iter().chain(two) {
                        (e.a, e.b) = (c as u32, 0);
                        changed |= self.key(&e);
                    }
                    return Some(changed);
                }
                if e.b == key::EXTRA {
                    e.b = 0;
                    return Some(self.key(&e));
                }
                let e = &e;
                // The Arabic layout: one key may type two letters (لا).
                if on == 0
                    && e.c & os::HELD_CTRL == 0
                    && let Some(t) = char::from_u32(e.a).and_then(wayland::arabic::key)
                {
                    let mut changed = false;
                    for c in t.chars() {
                        let mut k = *e;
                        k.a = c as u32;
                        changed |= self.key(&k);
                    }
                    return Some(changed);
                }
                Some(self.key(e))
            }
            _ => Some(false),
        }
    }

    /// The button went down on `under` (and was handled as a click): between
    /// the items of a Files window it may begin a frame around some.
    fn start_band(&mut self, under: Hit) {
        if let Hit::App(_, code) = under
            && files::Files::between(code)
            && let Some(w) = self.wins.last()
            && let App::Files(f) = &w.app
            && f.several()
        {
            self.band = Some((w.id, self.mx, self.my));
        }
    }

    /// The frame follows the pointer: what it touches is selected.
    fn band_move(&mut self, released: bool) -> bool {
        let Some((id, x, y)) = self.band else {
            return false;
        };
        let at = self.wins.iter().position(|w| w.id == id);
        let (mx, my) = (self.mx, self.my);
        let r = Rect::new(
            x.min(mx),
            y.min(my),
            (x - mx).abs().max(1),
            (y - my).abs().max(1),
        );
        // A click that trembles is not a frame.
        let real = r.w > 4 || r.h > 4;
        let over: Vec<usize> = self
            .hits
            .iter()
            .filter(|(area, _)| !area.intersect(&r).is_empty())
            .filter_map(|(_, h)| match h {
                Hit::App(i, code) if Some(*i) == at => files::Files::row_of(*code),
                _ => None,
            })
            .collect();
        if released {
            self.band = None;
        }
        let Some(w) = at.and_then(|i| self.wins.get_mut(i)) else {
            self.band = None;
            return false;
        };
        let area = w.r;
        let App::Files(f) = &mut w.app else {
            return false;
        };
        if real || f.band.is_some() {
            if !released {
                f.band_over(over);
            }
            f.band = (!released).then_some(r);
            self.invalidate(area);
        }
        false
    }

    /// Whether window `i`'s scroll bar is being dragged.
    pub fn scroll_drag_of(&self, i: usize) -> bool {
        self.scroll_drag.is_some_and(|(w, _)| w == i)
    }

    /// Scroll window `i` so that `pos` (from the top, in its bar's unit) is
    /// the first unit shown.
    fn set_scroll(&mut self, i: usize, pos: i32) -> bool {
        let Some(b) = self.wins.get(i).and_then(|w| w.bar) else {
            return false;
        };
        let pos = pos.clamp(0, b.max());
        let w = &mut self.wins[i];
        let before = w.scroll;
        match &mut w.app {
            App::Term(t) => {
                let view = b.max() - pos;
                let changed = t.view != view;
                t.view = view;
                return changed;
            }
            // The conversation is anchored at its newest message.
            App::Chat(_) => w.scroll = b.max() - pos,
            _ => w.scroll = pos,
        }
        w.scroll != before
    }

    /// The wheel turned `notches` over the window under the pointer.
    fn wheel(&mut self, notches: i32) -> bool {
        if self.shots.open {
            return false;
        }
        if let Some(p) = &mut self.parts {
            p.wheel(now_us());
        }
        let i = match self.hit_at(self.mx, self.my) {
            Hit::WinBody(i) | Hit::Scroll(i) | Hit::App(i, _) => i,
            Hit::Field(edit::Place::Term(id)) => {
                let Some(i) = self.wins.iter().position(|w| w.id == id) else {
                    return false;
                };
                i
            }
            _ => return false,
        };
        if matches!(self.wins[i].app, App::Settings { .. }) {
            let c = self.wins[i].content();
            let dx = if self.lang == Lang::Ar {
                c.x + c.w - self.mx
            } else {
                self.mx - c.x
            };
            if dx < settings::side(c.w) {
                self.preferences.scroll(notches, c.h - 8);
                return true;
            }
        }
        if let App::Wayland(k) = self.wins[i].app {
            if self.consent.is_none()
                && let Some(wl) = &mut self.wl
            {
                wl.pointer_wheel(k, notches, os::uptime_ms() as u32);
            }
            return false;
        }
        let Some(b) = self.wins[i].bar else {
            return false;
        };
        self.set_scroll(i, b.pos + notches * b.step)
    }

    /// The screen without a picture or a pointer.
    fn paint_black(&mut self) {
        let full = Rect::new(0, 0, self.scene.w, self.scene.h);
        self.scene.clip = full;
        self.scene.fill(full, 0);
        self.scr.present(&self.scene, full);
        self.cursor_drawn = None;
        if self.hw_cursor == Some(true) {
            // Past the edge: it has no off.
            let _ = os::gfx_cursor(full.w as u32, full.h as u32);
        }
    }

    /// Keep the language, the keyboard and the look in /disk/desktop.cfg.
    /// Files works with the rights of the person logged in: the kernel
    /// checks its file operations as them (`fs_as`), not as root.
    fn as_person(&self) {
        if self.user_uid != 0 {
            let _ = os::fs_as(Some(self.user_uid));
        }
    }

    fn as_system(&self) {
        if self.user_uid != 0 {
            let _ = os::fs_as(None);
        }
    }

    /// Run `f` with the programs it starts belonging to the person logged
    /// in: their uid, writing only in their home, /tmp and /data/home
    /// (Linux programs' settings, Firefox's profile). Root, or no login (the
    /// USB drive): as today.
    fn start_as_person<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let home = (self.user_uid != 0)
            .then(|| os::users::find(&self.user).map(|u| u.home))
            .flatten();
        if let Some(h) = &home {
            // The Wayland socket too: connecting to it counts as writing
            // (its own owner and mode, set at login, still decide).
            let roots = [
                h.as_str(),
                "/tmp",
                "/data/home",
                wayland::SOCKET,
                libsefar::audio::SOCKET,
            ];
            let _ = os::spawn_as(Some((self.user_uid, &roots)));
        }
        let r = f(self);
        if home.is_some() {
            let _ = os::spawn_as(None);
        }
        r
    }

    /// The windows a session starts with.
    pub fn open_session_windows(&mut self) {
        self.open(A_MONITOR);
        self.open(A_TERMINAL);
        // From the USB drive or ISO: offer to try or install, and the language.
        if !self.installed {
            self.open(A_WELCOME);
        }
    }

    /// Close every window (logging out).
    pub fn close_all_windows(&mut self) {
        // These would be asked first, and keep their windows meanwhile.
        self.end_documents();
        self.shots = shot::Shots::default();
        self.desk.press = None;
        self.stop_jobs();
        while !self.wins.is_empty() {
            self.close(self.wins.len() - 1);
        }
    }

    pub fn save_language(&self) {
        self.save_cfg();
    }

    fn save_cfg(&self) {
        let cfg = look::Settings {
            arabic: self.lang == Lang::Ar,
            keyboard_ar: self.kbd_ar,
            look: self.look,
            display: self.saved_mode,
            scale: self.scale,
        };
        let _ = os::users::write_file(look::FILE, &(cfg.text() + &self.preferences.text()));
    }

    /// A choice made in Settings > Appearance: draw with it from now on
    /// (a new wallpaper at once) and keep it.
    fn set_look(&mut self, new: Look) {
        let paper = new.wallpaper != self.look.wallpaper
            || (new.light != self.look.light
                && matches!(
                    new.wallpaper,
                    look::Wallpaper::Silk | look::Wallpaper::Tassili
                ));
        let lighter = new.light != self.look.light;
        let appearance_changed = self.look.light != new.light || self.look.accent != new.accent;
        self.look = new;
        theme::set_look(&new);
        if appearance_changed && let Some(wl) = self.wl.as_mut() {
            wl.set_appearance(new.light, accent());
        }
        if paper && !self.preferences.photo {
            wallpaper(&mut self.bg, new.wallpaper);
        }
        if paper || lighter {
            panes::set_picture(&self.bg, &mut self.frozen, new);
        } else {
            panes::set_look(new);
        }
        self.save_cfg();
    }

    /// The picture changed size (a new mode, from Settings > Display or the
    /// `display` command): take the new one and lay everything out on it.
    /// With no memory for canvases of the new size, the old mode is asked
    /// for again (the old canvases are drawn clipped meanwhile).
    fn screen_changed(&mut self) -> bool {
        let Ok(scr) = Screen::open(self.scale) else {
            return false;
        };
        let (w, h) = (scr.w, scr.h);
        let (ow, oh) = (self.scene.w, self.scene.h);
        let before = self.scr.size;
        self.scr = scr;
        self.hw_cursor = None;
        // A restarted package can publish a new canvas at the same size.
        // Rebind once for that generation, never twice for a duplicate event.
        let generation = os::gpu::layout().ok().map(|l| l.generation);
        self.blt
            .screen_changed((w, h) == (ow, oh) && self.scr.native_xrgb(), generation);
        if (w, h) != (ow, oh) {
            let canvases = (Canvas::new(w, h), Canvas::new(w, h), Canvas::new(w, h));
            let (Some(scene), Some(mut bg), Some(mut frozen)) = canvases else {
                os::eprintln!("desktop: no memory for a {}x{} screen", w, h);
                if self.scr.size == before {
                    // Twice as large needed less: back to that.
                    self.scr.scale = self.scr.size.0 as i32 / ow;
                    (self.scr.w, self.scr.h) = (ow, oh);
                } else {
                    let _ = os::gfx_set_mode(before.0, before.1);
                }
                self.dirty = None;
                self.render();
                return false;
            };
            if self.preferences.photo {
                // The person's own photo, at the new size.
                let old = sefar_picture::scale::Pixels {
                    w: ow,
                    h: oh,
                    px: self.bg.px.to_vec(),
                };
                let new = sefar_picture::scale::cover(&old, w, h, palette().window);
                bg.px.copy_from_slice(&new);
            } else {
                wallpaper(&mut bg, self.look.wallpaper);
            }
            panes::set_picture(&bg, &mut frozen, self.look);
            for (slot, fresh) in [
                (&mut self.scene, scene),
                (&mut self.bg, bg),
                (&mut self.frozen, frozen),
            ] {
                blt::release_pixels(core::mem::replace(slot, fresh).px);
            }
            if self.scr.size == before {
                // Larger or smaller now: still at the same place.
                (self.mx, self.my) = (self.mx * w / ow, self.my * h / oh);
            }
            self.mx = self.mx.clamp(0, w - 1);
            self.my = self.my.clamp(0, h - 1);
            self.drag = None;
            self.resizing = None;
            self.snap = None;
            let wa = self.max_area();
            for win in &mut self.wins {
                let old = win.r;
                if let Some((before, _)) = &mut win.full {
                    before.w = before.w.min(w);
                    before.h = before.h.min(h - TOP_H);
                    before.x = before.x.clamp(0, (w - before.w).max(0));
                    before.y = before.y.clamp(TOP_H, (h - before.h).max(TOP_H));
                    win.r = Rect::new(0, 0, w, h);
                } else if win.max {
                    win.r = wa;
                } else {
                    // Keep it on the screen, its title bar reachable.
                    win.r.w = win.r.w.min(w);
                    win.r.h = win.r.h.min(h - TOP_H);
                    win.r.x = win.r.x.clamp(0, (w - win.r.w).max(0));
                    win.r.y = win.r.y.clamp(TOP_H, (h - win.r.h).max(TOP_H));
                }
                if let Some(r) = &mut win.restore {
                    r.w = r.w.min(w);
                    r.h = r.h.min(h - TOP_H);
                    r.x = r.x.clamp(0, (w - r.w).max(0));
                    r.y = r.y.clamp(TOP_H, (h - r.h).max(TOP_H));
                }
                if win.r != old {
                    let c = win.content();
                    win.app.resized(c);
                }
            }
            if let Some(wl) = &mut self.wl {
                wl.set_screen((w, h));
            }
            let (own, n) = (self.scr.size, self.scr.scale * 100);
            os::audit(&format!("screen now {}x{} ({n}%)", own.0, own.1));
        }
        self.cursor_drawn = None;
        self.dirty = None;
        self.render();
        true
    }

    /// Seconds left before a mode on trial goes back (Settings > Display).
    pub fn mode_left(&self) -> Option<u64> {
        let now = os::uptime_ms();
        self.mode_trial
            .map(|(_, at)| at.saturating_sub(now).div_ceil(1000))
    }

    /// A click in Settings > Display: a mode (tried for 15 s), Keep, or
    /// Go back.
    fn display_click(&mut self, code: u32) {
        let now_size = self.scr.size;
        if code == apps::C_MODES {
            return self.open_modes();
        }
        if let apps::C_SCALE..=apps::C_SCALE_END = code {
            let n = (code - apps::C_SCALE) as i32 + 1;
            if n != self.scr.scale {
                self.scale = Some(n as u8);
                self.screen_changed();
                self.save_cfg();
            }
            return;
        }
        match code {
            apps::C_MODE_KEEP => {
                if self.mode_trial.take().is_some() {
                    self.saved_mode = Some(now_size);
                    self.save_cfg();
                    self.display_note.clear();
                    os::audit(&format!("display: {}x{} kept", now_size.0, now_size.1));
                }
            }
            apps::C_MODE_BACK => self.mode_back(),
            apps::C_BRIGHT..=apps::C_BRIGHT_END => {
                let pct = apps::BRIGHT_LEVELS[(code - apps::C_BRIGHT) as usize];
                match os::gfx_set_brightness(pct) {
                    Ok(_) => self.display_note.clear(),
                    Err(e) => {
                        self.display_note = format!(
                            "{} {}%: {}",
                            tr(
                                self.lang,
                                "The driver refused brightness",
                                "رفض الدرايفر السطوع"
                            ),
                            pct,
                            e
                        );
                    }
                }
                self.display = os::display_info();
            }
            _ => {
                let Some(&(w, h)) = self.display.modes.get((code - apps::C_MODE) as usize) else {
                    return;
                };
                if self.mode_trial.is_some() || (w, h) == now_size {
                    return;
                }
                match os::gfx_set_mode(w, h) {
                    Ok(_) => {
                        let at = os::uptime_ms() + 15_000;
                        self.mode_trial = Some((now_size, at));
                        self.display_note.clear();
                    }
                    Err(e) => {
                        self.display_note = format!(
                            "{} {}x{}: {}",
                            tr(self.lang, "The driver refused", "رفض الدرايفر"),
                            w,
                            h,
                            e
                        );
                    }
                }
                self.display = os::display_info();
            }
        }
    }

    /// Go back to the mode before the trial (Go back, or 15 s with no
    /// answer). If the driver does not take it, what the kernel shows is
    /// read again rather than assumed.
    fn mode_back(&mut self) {
        let Some(((w, h), _)) = self.mode_trial.take() else {
            return;
        };
        if let Err(e) = os::gfx_set_mode(w, h) {
            self.display_note = format!(
                "{} {}x{}: {}",
                tr(self.lang, "Could not go back to", "تعذّر الرجوع إلى"),
                w,
                h,
                e
            );
        }
        os::audit(&format!("display: back to {}x{}", w, h));
        self.display = os::display_info();
        self.check_picture();
    }

    /// Once a second: the display's state, a trial that ran out, the kept
    /// mode once the driver is there, and a picture that changed without
    /// the event reaching us (the input queue drops the oldest when full).
    fn display_tick(&mut self) -> bool {
        self.display = os::display_info();
        let now = os::uptime_ms();
        let mut changed = self.mode_trial.is_some();
        if self.mode_trial.is_some_and(|(_, at)| now >= at) {
            self.mode_back();
        }
        if let Some((m, until)) = self.want_mode {
            if self.display.driver && self.display.modes.contains(&m) {
                self.want_mode = None;
                if self.display.picture != Some(m) {
                    let _ = os::gfx_set_mode(m.0, m.1);
                    self.display = os::display_info();
                }
            } else if now >= until {
                self.want_mode = None;
            }
        }
        changed |= self.check_picture();
        changed
    }

    /// Is the picture another size than the one drawn? Then take it.
    fn check_picture(&mut self) -> bool {
        match self.display.picture {
            Some(size) if size != self.scr.size => self.screen_changed(),
            _ => false,
        }
    }

    /// A maximized window: the whole screen under the top bar.
    fn max_area(&self) -> Rect {
        Rect::new(0, TOP_H, self.scene.w, self.scene.h - TOP_H)
    }

    /// Where window `i` lies while it is maximised or has the whole screen.
    fn cover_area(&self, i: usize) -> Rect {
        if self.wins[i].full.is_some() {
            Rect::new(0, 0, self.scene.w, self.scene.h)
        } else {
            self.max_area()
        }
    }

    /// Is the top bar hidden? While the program in front has the whole
    /// screen, until the pointer goes to the top edge.
    fn bar_hidden(&self) -> bool {
        !self.bar_peek
            && self.panel == Panel::None
            && self.menu.is_none()
            && self.focused().is_some_and(|i| self.wins[i].full.is_some())
    }

    /// Give window `i` the whole screen, or its place back.
    fn set_full(&mut self, i: usize, on: bool) {
        if on == self.wins[i].full.is_some() {
            return;
        }
        let (screen, wa) = (Rect::new(0, 0, self.scene.w, self.scene.h), self.max_area());
        let w = &mut self.wins[i];
        if let Some((r, max)) = w.full.take() {
            w.max = max;
            w.r = if max { wa } else { r };
            self.pill = None;
        } else {
            w.full = Some((w.r, w.max));
            w.max = true;
            w.r = screen;
            self.bar_peek = false;
            let name = self.win_title(i);
            self.pill = Some((
                format!(
                    "{} · {}",
                    fit(Style::Body, &name, 260),
                    self.t(
                        "whole screen: Esc leaves it, the top edge shows the bar",
                        "ملء الشاشة: المفتاح Esc للخروج، والحافة العليا تُظهر الشريط",
                    )
                ),
                os::uptime_ms() + 4000,
            ));
        }
        let c = self.wins[i].content();
        self.wins[i].app.resized(c);
    }

    /// Is the Dock hidden? While the window in front is maximized, until the
    /// pointer goes to the bottom edge (as on macOS).
    fn dock_hidden(&self) -> bool {
        !self.dock_peek
            && self.panel != Panel::Start
            && self.focused().is_some_and(|i| self.wins[i].max)
    }

    /// The maximised window whose frame the top bar carries: the topmost one
    /// on screen (it hides any below it). It has no title bar, so the bar
    /// keeps its buttons, name and trust label even while a smaller window
    /// is in front of it: its label never goes missing.
    fn bar_window(&self) -> Option<usize> {
        self.wins.iter().rposition(|w| !w.minimized && w.max)
    }

    /// Maximise window `i` to `max_area()`, with no title bar (its frame goes
    /// in the top bar, and the Dock hides while it is in front), or give it
    /// back its size. A window snapped to half the screen is maximised, and
    /// later gets back its size from before the snap.
    fn toggle_max(&mut self, i: usize) {
        // Maximized: the whole screen under the top bar; the Dock hides.
        if self.wins[i].full.is_some() {
            return self.set_full(i, false);
        }
        let wa = self.max_area();
        let w = &mut self.wins[i];
        if w.max {
            w.max = false;
            w.r = w.restore.take().unwrap_or(w.r);
        } else {
            if w.restore.is_none() {
                w.restore = Some(w.r);
            }
            w.max = true;
            w.r = wa;
        }
        let c = w.content();
        w.app.resized(c);
    }

    /// The smallest frame of window `i`: what its program asked for, and
    /// 320 x 200 for one that did not say.
    fn least_size(&self, i: usize) -> (i32, i32) {
        let min = match &self.wins[i].app {
            App::Wayland(k) => self.wl.as_ref().and_then(|s| s.window(*k)).map(|v| v.min),
            _ => None,
        };
        let (w, h) = min.unwrap_or_default();
        let or = |v: i32, frame: i32, least: i32, most: i32| match v {
            0 => least,
            v => v.saturating_add(frame).min(most),
        };
        (
            or(w, 2, 320, self.scene.w),
            or(h, TITLE_H + 1, 200, self.scene.h - TOP_H),
        )
    }

    /// Follow the pointer while resizing; the content is laid out again
    /// when the button is released.
    fn resize_move(&mut self, released: bool) -> bool {
        let Some((sx, sy, start)) = self.resizing else {
            return false;
        };
        let top = self.wins.len() - 1;
        let (sw, sh) = (self.scene.w, self.scene.h);
        let (least_w, least_h) = self.least_size(top);
        let w = &mut self.wins[top];
        let old = w.r;
        w.r.w = (start.w + self.mx - sx).min(sw - w.r.x.max(0)).max(least_w);
        w.r.h = (start.h + self.my - sy).min(sh - w.r.y).max(least_h);
        w.restore = None;
        w.max = false;
        let new = w.r;
        if released {
            self.resizing = None;
            let c = w.content();
            w.app.resized(c);
            return true;
        }
        if old != new {
            self.invalidate(old.grow(64));
            self.invalidate(new.grow(64));
        }
        false
    }

    fn drag_move(&mut self, released: bool) -> bool {
        let Some((dx, dy)) = self.drag else {
            return false;
        };
        let wa = self.work_area();
        let max_area = self.max_area();
        let sw = self.scene.w;
        let top = self.wins.len() - 1;
        // Snapping: the left or right edge takes half the screen, the top
        // edge maximises it.
        let target = if self.mx <= 2 {
            Some(Rect::new(wa.x + 8, wa.y + 8, wa.w / 2 - 12, wa.h - 8))
        } else if self.mx >= sw - 3 {
            Some(Rect::new(
                wa.x + wa.w / 2 + 4,
                wa.y + 8,
                wa.w / 2 - 12,
                wa.h - 8,
            ))
        } else if self.my <= 2 {
            Some(self.max_area())
        } else {
            None
        };
        if released {
            self.drag = None;
            if let Some(t) = self.snap.take() {
                let w = &mut self.wins[top];
                if w.restore.is_none() {
                    w.restore = Some(w.r);
                }
                w.max = t == max_area;
                w.r = t;
                let c = w.content();
                w.app.resized(c);
            }
            return true;
        }
        let changed_snap = self.snap != target;
        if changed_snap {
            for r in [self.snap, target].into_iter().flatten() {
                self.invalidate(r.grow(4));
            }
        }
        self.snap = target;
        let (mx, my) = (self.mx, self.my);
        let w = &mut self.wins[top];
        // Dragging a snapped window gives it back its old size.
        if let Some(old) = w.restore
            && target.is_none()
            && (mx - dx - w.r.x).abs() + (my - dy - w.r.y).abs() > 6
        {
            w.restore = None;
            w.max = false;
            let fx = dx * old.w / w.r.w.max(1);
            w.r = Rect::new(mx - fx, my - dy, old.w, old.h);
            let c = w.content();
            w.app.resized(c);
            self.drag = Some((fx, dy));
            return true;
        }
        let nx = (mx - dx).clamp(-w.r.w + 80, sw - 80);
        // The title bar never goes under the top bar: it would hide the
        // window's buttons and label, and a snap would remember that place.
        let ny = (my - dy).clamp(wa.y, wa.y + wa.h);
        let old = w.r;
        w.r.x = nx;
        w.r.y = ny;
        let new = w.r;
        if old != new {
            // The old and the new place, with room for the shadow.
            self.invalidate(old.grow(64));
            self.invalidate(new.grow(64));
        }
        false
    }

    fn key(&mut self, e: &Event) -> bool {
        // Ctrl with a sign (Ctrl and =) types nothing in the desktop's own.
        let ch = char::from_u32(e.a)
            .filter(|c| *c != '\0' && (c.is_control() || e.c & os::HELD_CTRL == 0));
        if self.locked && self.access_key(e.b) {
            return true;
        }
        if self.locked && self.gate.is_some() {
            self.gate_key(e.b, ch);
            return true;
        }
        if self.locked {
            match e.b {
                key::ENTER => self.try_unlock(),
                key::BACKSPACE => {
                    self.password.pop();
                }
                key::ESCAPE => {
                    self.password.clear();
                    self.access.splash = true;
                    self.access.reveal = [false; 3];
                }
                _ => {
                    if let Some(c) = ch.filter(|c| !c.is_control()) {
                        self.password.push(c);
                    }
                }
            }
            return true;
        }
        if self.consent.as_ref().is_some_and(|c| c.admin) {
            // Typing goes to the password; Esc refuses; allowing needs a click.
            return self.admin_key(e.b, ch);
        }
        if self.consent.is_some() {
            // The keyboard can only refuse; allowing needs a click.
            if e.b == key::ESCAPE || e.b == key::ENTER || ch == Some('n') {
                self.answer_consent(os::consent_answer::REFUSED);
                return true;
            }
            return false;
        }
        if self.wifi_prompt.is_some() {
            if self.menu.take().is_some() {
                return true; // a key closes the field's menu
            }
            return self.wifi_key(e, ch);
        }
        if self.shots.open {
            return self.shot_key(e);
        }
        // Not where it was refused above: the lock screen, and while a
        // password or a permission is asked for.
        if e.b == key::PRINT_SCREEN {
            if self.shots.counting() {
                return false;
            }
            self.open_shot();
            return true;
        }
        if self.menu.is_some() && e.b == key::ESCAPE {
            self.menu = None;
            self.menu_top = None;
            return true;
        }
        // Super opens Start; Alt+Tab brings the window at the back forward.
        if e.b == key::SUPER {
            self.set_panel(Panel::Start);
            return true;
        }
        if e.b == key::ALT_TAB {
            if self.wins.len() > 1 {
                self.wins[0].minimized = false;
                self.raise(0);
            } else if let Some(w) = self.wins.first_mut() {
                w.minimized = false;
            }
            self.panel = Panel::None;
            return true;
        }
        // The focused window is a Linux program's: the key is its own.
        if self.panel == Panel::None
            && self.menu.is_none()
            && let Some(i) = self.focused()
            && matches!(self.wins[i].app, App::Wayland(_))
        {
            let now = os::uptime_ms() as u32;
            if let Some(wl) = &mut self.wl {
                wl.key(e.a, e.b, e.c, now);
            }
            return false;
        }
        if self.panel == Panel::Start {
            match e.b {
                key::ESCAPE => self.panel = Panel::None,
                key::ENTER => self.start_enter(),
                _ => return self.field_key(edit::Place::Search, e, ch),
            }
            return true;
        }
        if e.b == key::ESCAPE && self.panel != Panel::None {
            self.panel = Panel::None;
            return true;
        }
        let Some(i) = self.focused() else {
            return false;
        };
        if matches!(self.wins[i].app, App::Settings { .. }) && self.pref_key(i, e.b, ch) {
            return true;
        }
        if self.users_key(e.b, ch) {
            return true;
        }
        // Settings › Assistant: typing goes into the hidden key field.
        let lang = self.lang;
        let id = self.wins[i].id;
        const CTRL_V: i32 = key::CTRL_BASE + 21;
        let pasted = (e.b == CTRL_V).then(|| self.key_to_paste()).flatten();
        if let App::Settings { tab: 3, key, note } = &mut self.wins[i].app {
            match e.b {
                CTRL_V => match pasted {
                    Some(t) if key.len() + t.len() <= 256 => key.push_str(&t),
                    _ => return false,
                },
                key::ENTER => apps::save_key(key, note, lang),
                key::BACKSPACE => {
                    key.pop();
                }
                _ => match ch.filter(|c| c.is_ascii_graphic()) {
                    Some(x) if key.len() < 256 => key.push(x),
                    _ => return false,
                },
            }
            return true;
        }
        if let App::Files(f) = &mut self.wins[i].app {
            let before = f.view_key();
            if self.user_uid != 0 {
                let _ = os::fs_as(Some(self.user_uid));
            }
            let used = f.key(e.b, lang);
            let typing = (f.field != files::Field::None).then_some(match f.field {
                files::Field::Search => edit::Place::FileSearch(id),
                _ => edit::Place::FileName(id),
            });
            if self.user_uid != 0 {
                let _ = os::fs_as(None);
            }
            if used {
                if f.view_key() != before {
                    self.wins[i].scroll = 0;
                }
                self.files_opened(i);
                return true;
            }
            if let Some(p) = typing {
                return self.field_key(p, e, ch);
            }
        }
        if matches!(self.wins[i].app, App::Monitor) {
            if e.b == key::ESCAPE {
                return self.monitor.escape();
            }
            return self.monitor.searching() && self.field_key(edit::Place::Monitor(id), e, ch);
        }
        if let App::Chat(c) = &mut self.wins[i].app {
            match e.b {
                key::ENTER => {
                    let q = c.input.take();
                    c.send(&q);
                    self.wins[i].scroll = 0;
                }
                _ => return self.field_key(edit::Place::Chat(id), e, ch),
            }
            return true;
        }
        if let Some(changed) = self.term_key(i, e) {
            return changed;
        }
        if let App::Term(t) = &mut self.wins[i].app {
            // Shift+Page Up/Down: scroll back through what went by.
            let page = t.rows - 1;
            match e.b {
                key::SHIFT_PAGE_UP => {
                    t.scroll_back(page);
                    return true;
                }
                key::SHIFT_PAGE_DOWN => {
                    t.scroll_back(-page);
                    return true;
                }
                _ => {}
            }
        }
        if let App::Term(t) = &mut self.wins[i].app
            && t.alive
        {
            // Typing brings the live screen back.
            let was_back = t.view != 0 || t.selection().is_some();
            t.view = 0;
            t.sel_clear();
            // The same bytes as the console sends (see libsefar::line).
            let mut utf8 = [0u8; 4];
            let bytes: &[u8] = match e.b {
                key::ENTER => b"\n",
                key::BACKSPACE => b"\x7f",
                key::TAB => b"\t",
                key::ESCAPE => b"\x1b",
                key::UP => b"\x1b[A",
                key::DOWN => b"\x1b[B",
                key::RIGHT => b"\x1b[C",
                key::LEFT => b"\x1b[D",
                key::HOME => b"\x1b[H",
                key::END => b"\x1b[F",
                key::DELETE => b"\x1b[3~",
                key::PAGE_UP => b"\x1b[5~",
                key::PAGE_DOWN => b"\x1b[6~",
                c if c == key::CTRL_BASE + 2 && !t.tty => {
                    // Ctrl+C: stop whatever the window's shell runs.
                    let _ = os::kill_children(t.pid);
                    return false;
                }
                c if (key::CTRL_BASE..key::CTRL_BASE + 26).contains(&c) => {
                    utf8[0] = (c - key::CTRL_BASE + 1) as u8;
                    &utf8[..1]
                }
                _ => match ch {
                    Some(c) => c.encode_utf8(&mut utf8).as_bytes(),
                    None => return false,
                },
            };
            let _ = os::write(t.stdin, bytes);
            return was_back;
        }
        false
    }

    /// Enter opens matching apps. Only the explicit assistant action sends text.
    fn start_enter(&mut self) {
        let q = String::from(self.search.text().trim());
        if q.is_empty() {
            return;
        }
        match self.start_matches().first() {
            Some(&k) if label_like(APPS[k].en, &q) || APPS[k].ar.contains(q.as_str()) => {
                self.panel = Panel::None;
                self.search.clear();
                self.open(k);
            }
            _ => {
                // An installed app whose name matches.
                let ar = self.lang == Lang::Ar;
                let found = self
                    .user_apps
                    .iter()
                    .position(|a| label_like(&a.en, &q) || a.title(ar).contains(q.as_str()));
                if let Some(i) = found {
                    self.panel = Panel::None;
                    self.search.clear();
                    self.start_user_app(i);
                }
            }
        }
    }

    /// Open an Assistant window and give it the search text as a request.
    fn ask_agent(&mut self) {
        let q = String::from(self.search.text().trim());
        self.panel = Panel::None;
        self.search.clear();
        if let Some(i) = self.open(A_AGENT)
            && let App::Chat(c) = &mut self.wins[i].app
        {
            c.queue(&q);
        }
    }

    /// Apps in the dock and Start: not the welcome window, and no installer
    /// on an installed system.
    fn visible_apps(&self) -> Vec<usize> {
        (0..APPS.len())
            .filter(|&k| {
                k != A_BROWSER
                    && k != A_WELCOME
                    && k != A_LINUX
                    && k != A_PACKAGE
                    && !(k == A_INSTALL && self.installed)
            })
            .collect()
    }

    pub fn start_matches(&self) -> Vec<usize> {
        let q = self.search.text().trim();
        self.visible_apps()
            .into_iter()
            .filter(|&i| q.is_empty() || label_like(APPS[i].en, q) || APPS[i].ar.contains(q))
            .collect()
    }

    fn try_unlock(&mut self) {
        let hashes = os::users::shadow();
        let ok = match hashes.iter().find(|h| h.name == self.user) {
            Some(h) => h.verify(&self.password),
            // Started from a USB drive: nobody has a password.
            None => !os::users::is_kept(os::users::SHADOW),
        };
        os::audit(if ok {
            "screen unlocked"
        } else {
            "screen unlock: wrong password"
        });
        self.password.clear();
        self.access.reveal = [false; 3];
        self.locked = !ok;
        if ok {
            self.restore_photo();
        }
        self.lock_error = !ok;
    }

    fn click(&mut self, x: i32, y: i32) -> Option<bool> {
        let h = self.hit_at(x, y);
        self.click_hit(h, x, y)
    }

    /// What clicking `h` at `x`, `y` does; also a menu item that stands for
    /// a button (Lock or Shut down in the top bar's System menu).
    fn click_hit(&mut self, h: Hit, x: i32, y: i32) -> Option<bool> {
        if self.locked {
            self.access_click(h);
            return Some(true);
        }
        if self.consent.is_some() {
            match h {
                Hit::Allow if self.armed() && self.consent.as_ref().is_some_and(|c| c.admin) => {
                    self.admin_allow()
                }
                Hit::Allow if self.armed() => self.answer_consent(os::consent_answer::ONCE),
                Hit::ConsentMore => {
                    if let Some(c) = self.consent.as_mut() {
                        c.open = !c.open;
                    }
                }
                Hit::ConsentField(f) => {
                    if let Some(c) = self.consent.as_mut() {
                        c.admin_focus = f;
                    }
                }
                Hit::AllowSession if self.armed() => {
                    self.answer_consent(os::consent_answer::SESSION)
                }
                Hit::Refuse => self.answer_consent(os::consent_answer::REFUSED),
                _ => return Some(false),
            }
            return Some(true);
        }
        if self.wifi_prompt.is_some() {
            return Some(match h {
                Hit::Wifi(c) => self.wifi_click(c),
                _ => false,
            });
        }
        if matches!(
            h,
            Hit::LogOut | Hit::Restart | Hit::ShutDown | Hit::TextConsole
        ) && self.text_would_be_lost()
        {
            return Some(true);
        }
        match h {
            Hit::Wifi(c) => {
                return Some(self.wifi_click(c));
            }
            Hit::Sound(c) => {
                return Some(self.sound_click(c));
            }
            Hit::Start => {
                self.power_open = false;
                self.set_panel(Panel::Start)
            }
            Hit::StartCat(c) => {
                self.start_cat = c;
                self.start_page = 0;
                self.power_open = false;
            }
            Hit::StartPage(page) => self.start_page = page,
            Hit::OpenMedia => {
                if let Some((name, _)) = self.media_notice.take()
                    && self.media.contains(&name)
                    && let Some(i) = self.open(A_FILES)
                {
                    self.wins[i].app.go(format!("/media/{}", name));
                }
            }
            Hit::Notice => {
                let n = self.notice.take();
                if let Some(client) = n.as_ref().and_then(|n| n.from) {
                    let of = |w: &Win| matches!(w.app, App::Wayland(k) if k.client == client);
                    if let Some(i) = self.wins.iter().position(of) {
                        self.wins[i].minimized = false;
                        self.raise(i);
                    }
                } else if let Some(n) = n
                    && let Some(i) = self.open(A_SETTINGS)
                {
                    self.pref_go(i, n.tab);
                }
            }
            Hit::PowerMenu => self.power_open = !self.power_open,
            Hit::Widget => self.open_app(A_MONITOR),
            Hit::Menu(_) => {}
            Hit::TopMenu(n) => self.open_top_menu(n),
            Hit::Shot(n) => self.shot_click(n),
            Hit::DeskIcon(k) => {
                // One click selects the icon; a second within half a
                // second opens it.
                let now = click_ms();
                match self.desk.sel {
                    Some((j, t)) if j == k && now < t + 500 => {
                        self.desk.sel = None;
                        if let Some(w) = self.what_of(h) {
                            self.open_what(&w);
                        }
                    }
                    _ => self.desk.sel = Some((k, now)),
                }
            }
            Hit::AgentsButton => self.set_panel(Panel::Agents),
            Hit::Clock => self.set_panel(Panel::Notifications),
            Hit::Revoke(pid) => {
                let _ = os::consent_revoke(pid);
                self.refresh();
            }
            Hit::Undo(uid) if self.undo_armed == Some(uid) => {
                self.undo_armed = None;
                self.undo_msg = match os::undo(uid) {
                    Ok(r) => undo_report(&r, self.lang),
                    Err(_) => String::from(tr(self.lang, "Undo failed.", "تعذّر التراجع.")),
                };
                self.refresh();
            }
            Hit::Undo(uid) => {
                self.undo_armed = Some(uid);
                self.keep_armed = None;
            }
            Hit::UndoKeep(uid) if self.keep_armed == Some(uid) => {
                self.keep_armed = None;
                self.undo_msg = match os::undo_keep(uid) {
                    Ok(_) => String::from(tr(
                        self.lang,
                        "Changes kept; they can no longer be undone.",
                        "أُبقيت التغييرات؛ لم يعد التراجع عنها ممكناً.",
                    )),
                    Err(_) => String::from(tr(self.lang, "Could not keep.", "تعذّر الإبقاء.")),
                };
                self.refresh();
            }
            Hit::UndoKeep(uid) => {
                self.keep_armed = Some(uid);
                self.undo_armed = None;
            }
            Hit::Lang => {
                self.lang = if self.lang == Lang::En {
                    Lang::Ar
                } else {
                    Lang::En
                };
                self.save_cfg();
            }
            Hit::Keyboard => self.next_keyboard(),
            // The language is chosen in Settings: the tile opens it there.
            Hit::NotifLang => {
                self.set_panel(Panel::None);
                if let Some(i) = self.open(A_SETTINGS)
                    && let App::Settings { tab, .. } = &mut self.wins[i].app
                {
                    *tab = 1;
                }
            }
            Hit::NotifAgents => {
                if os::stat(apps::NOAI).is_ok() {
                    let _ = os::unlink(apps::NOAI);
                } else {
                    let _ = os::users::write_file(apps::NOAI, "");
                }
                os::audit("assistant switched on or off in the desktop");
            }
            Hit::Backdrop => self.panel = Panel::None,
            Hit::DisplayShortcut => {
                self.panel = Panel::None;
                if let Some(i) = self.open(A_SETTINGS) {
                    self.wins[i].scroll = 0;
                    if let App::Settings { tab, .. } = &mut self.wins[i].app {
                        *tab = 6;
                    }
                }
            }
            Hit::DockApp(k) => {
                self.panel = Panel::None;
                match self.wins.iter().rposition(|w| w.is_app(k)) {
                    Some(i) if Some(i) == self.focused() => self.wins[i].minimized = true,
                    Some(i) => {
                        self.wins[i].minimized = false;
                        self.raise(i);
                    }
                    None => {
                        self.open(k);
                    }
                }
            }
            Hit::DockUser(u) => {
                self.panel = Panel::None;
                let wins: Vec<usize> = (0..self.wins.len())
                    .filter(|&wi| self.user_app_of(wi) == Some(u))
                    .collect();
                if let Some(&i) = wins.last() {
                    if Some(i) == self.focused() {
                        self.wins[i].minimized = true;
                    } else {
                        self.wins[i].minimized = false;
                        self.raise(i);
                    }
                }
            }
            Hit::StartApp(k) => {
                self.panel = Panel::None;
                self.search.clear();
                self.open(k);
            }
            Hit::UserApp(i) => {
                self.panel = Panel::None;
                self.search.clear();
                self.start_user_app(i);
            }
            Hit::StartAsk => self.ask_agent(),
            Hit::Lock => {
                self.panel = Panel::None;
                self.menu = None;
                self.menu_top = None;
                self.access.reset_lock();
                self.password.clear();
                self.clear_photo();
                self.preferences.reset();
                self.locked = true;
                self.lock_error = false;
                os::audit("screen locked");
            }
            Hit::LogOut => {
                self.panel = Panel::None;
                self.log_out();
            }
            Hit::TextConsole => return None,
            Hit::Restart | Hit::ShutDown => {
                self.quit();
                let _ = if h == Hit::Restart {
                    os::reboot()
                } else {
                    os::shutdown()
                };
                return Some(true); // only reached if not permitted
            }
            Hit::AgentStop(pid) => {
                let _ = os::kill(pid);
                os::audit(&format!("stopped agent pid {} from the agents hub", pid));
            }
            Hit::OpenActivity => {
                self.panel = Panel::None;
                self.open(A_ACTIVITY);
            }
            Hit::OpenSettings => {
                self.panel = Panel::None;
                self.open(A_SETTINGS);
            }
            Hit::WinClose(i) => self.close(i),
            Hit::WinMin(i) => self.wins[i].minimized = true,
            Hit::WinMax(i) => {
                let i = self.raise(i);
                self.toggle_max(i);
            }
            Hit::WinResize(i) => {
                let i = self.raise(i);
                self.resizing = Some((x, y, self.wins[i].r));
            }
            Hit::WinTitle(i) => {
                let i = self.raise(i);
                let now = click_ms();
                // A second click within 500 ms maximises or restores.
                if self.last_title_click.1 == i && now < self.last_title_click.0 + 500 {
                    self.last_title_click = (0, usize::MAX);
                    self.toggle_max(i);
                } else {
                    self.last_title_click = (now, i);
                    let w = &self.wins[i];
                    self.drag = Some((x - w.r.x, y - w.r.y));
                }
            }
            // Handled with the pointer (dragging, selecting).
            Hit::Scroll(_) | Hit::Field(_) => {}
            Hit::WinBody(i) => {
                self.raise(i);
            }
            Hit::App(i, edit::C_PASTE_YES) => self.paste_answer(i, true),
            Hit::App(i, edit::C_PASTE_NO) => self.paste_answer(i, false),
            Hit::App(i, code) => {
                let i = self.raise(i);
                if matches!(self.wins[i].app, App::Settings { .. }) && self.pref_click(i, code) {
                    return Some(true);
                }
                if self.wins[i].kind == A_WELCOME {
                    match code {
                        installer::W_EN | installer::W_AR => {
                            self.lang = if code == installer::W_AR {
                                Lang::Ar
                            } else {
                                Lang::En
                            };
                            self.save_cfg();
                        }
                        installer::W_TRY => self.close(i),
                        installer::W_INSTALL => {
                            self.close(i);
                            self.open(A_INSTALL);
                        }
                        _ => {}
                    }
                    return Some(true);
                }
                if matches!(self.wins[i].app, App::Settings { .. })
                    && (users_page::C_BASE..users_page::C_END).contains(&code)
                {
                    self.users_click(code);
                    return Some(true);
                }
                if matches!(self.wins[i].app, App::Settings { .. })
                    && ((apps::C_MODE..=apps::C_MODES).contains(&code)
                        || (apps::C_BRIGHT..=apps::C_BRIGHT_END).contains(&code)
                        || (apps::C_SCALE..=apps::C_SCALE_END).contains(&code))
                {
                    self.display_click(code);
                    return Some(true);
                }
                if matches!(self.wins[i].app, App::Settings { .. })
                    && let Some(new) = apps::look_click(code, self.look)
                {
                    self.set_look(new);
                    return Some(true);
                }
                if matches!(self.wins[i].app, App::Monitor) {
                    let before = self.monitor.view_key();
                    self.monitor_click(code);
                    if self.monitor.view_key() != before {
                        self.wins[i].scroll = 0;
                    }
                    return Some(true);
                }
                if matches!(self.wins[i].app, App::Job(_)) {
                    self.job_click(i, code);
                    return Some(true);
                }
                let lang = self.lang;
                let files = matches!(self.wins[i].app, App::Files(_));
                if files {
                    self.as_person();
                }
                let w = &mut self.wins[i];
                let before = w.app.view_key();
                let held = matches!(&w.app, App::Files(f) if f.several())
                    && self.held & (os::HELD_CTRL | os::HELD_SHIFT) != 0;
                match &mut w.app {
                    App::Files(f) if held => f.click_held(code, self.held, lang),
                    app => app.click(code, lang),
                }
                // Another folder, filter or tab starts at the top.
                if w.app.view_key() != before {
                    w.scroll = 0;
                }
                let (mut package, mut update) = (None, None);
                if let App::Files(f) = &mut w.app {
                    package = f.install.take();
                    update = f.update.take();
                }
                let mut ended = (false, None);
                if let App::Package(p) = &mut self.wins[i].app {
                    ended = (p.close_me, p.open_id.take());
                }
                if files {
                    self.as_system();
                    if let Some(file) = update {
                        let app = App::Install(installer::Installer::update(&file));
                        let j = self.place(A_INSTALL, app, 720, 560);
                        self.raise(j);
                        return Some(true);
                    }
                    if package.is_none() {
                        self.files_opened(i);
                        return Some(true);
                    }
                }
                if let Some(p) = package {
                    let j = self.place(A_PACKAGE, App::Package(p), 520, 400);
                    self.raise(j);
                }
                if let (close, Some(id)) = &ended {
                    self.load_user_apps();
                    if let Some(u) = self.user_apps.iter().position(|a| &a.id == id) {
                        self.start_user_app(u);
                    }
                    let _ = close;
                    self.close(i);
                } else if ended.0 {
                    self.close(i);
                }
            }
            Hit::Nothing => {
                // A click on the empty desktop drops the icon selection.
                if self.desk.sel.take().is_some() {
                    return Some(true);
                }
                if self.panel == Panel::None {
                    return Some(false);
                }
            }
            Hit::Allow
            | Hit::AllowSession
            | Hit::Refuse
            | Hit::Unlock
            | Hit::Gate(_)
            | Hit::ConsentField(_)
            | Hit::ConsentMore => {}
        }
        Some(true)
    }

    /// Move shell output into terminal windows. Returns whether anything changed.
    /// The keyboard goes to the focused window when it is a Wayland one
    /// (and nothing of the desktop's own is over it).
    fn wayland_focus(&mut self) {
        let k = match self.focused() {
            Some(i)
                if !self.locked
                    && self.consent.is_none()
                    && self.panel == Panel::None
                    && !self.shots.open =>
            {
                match self.wins[i].app {
                    App::Wayland(k) => Some(k),
                    _ => None,
                }
            }
            _ => None,
        };
        if let Some(wl) = &mut self.wl {
            wl.keyboard_focus(k);
        }
    }

    /// The mouse for Wayland windows: where it is over one (enter, leave,
    /// motion) and its buttons while it is.
    fn wayland_mouse(&mut self, before: u32) {
        // With a menu open, the mouse belongs to the program wherever it is.
        let front = self.focused().filter(|_| !self.shots.open);
        let menu = front.and_then(|i| match self.wins[i].app {
            App::Wayland(k) if self.wl.as_ref().is_some_and(|s| s.has_popups(k)) => {
                let c = self.wins[i].content();
                Some((k, self.mx - c.x, self.my - c.y))
            }
            _ => None,
        });
        let at = if menu.is_some() {
            menu
        } else {
            match self.hit_at(self.mx, self.my) {
                Hit::WinBody(i) if !self.locked && self.consent.is_none() && !self.shots.open => {
                    match self.wins[i].app {
                        App::Wayland(k) => {
                            let c = self.wins[i].content();
                            c.contains(self.mx, self.my)
                                .then(|| (k, self.mx - c.x, self.my - c.y))
                        }
                        _ => None,
                    }
                }
                _ => None,
            }
        };
        let now = os::uptime_ms() as u32;
        let buttons = self.buttons;
        let Some(wl) = &mut self.wl else {
            return;
        };
        wl.pointer_motion(at, now);
        for (bit, code) in [(1u32, 0x110u32), (2, 0x111), (4, 0x112)] {
            if (before ^ buttons) & bit != 0 {
                wl.pointer_button(code, buttons & bit != 0, now);
            }
        }
    }

    /// Wayland programs: new windows, new pictures, windows gone.
    fn pump_wayland(&mut self) -> bool {
        let focused = self.focused();
        let wa = self.work_area();
        let Some(wl) = &mut self.wl else {
            return false;
        };
        // A file copied in Files is its path for everyone else.
        if let Some(path) = files::take_copied() {
            wl.set_clipboard(Some(path));
        }
        let changes = wl.poll();
        files::set_picture(wl.picture());
        let mut changed = false;
        // Sizes: the person resized a window, or the program did.
        for (i, w) in self.wins.iter_mut().enumerate() {
            if let App::Wayland(k) = w.app
                && !w.minimized
            {
                let c = w.content();
                let active = focused == Some(i);
                if let Some((nw, nh)) = wl.sync_size(k, c.w, c.h, w.max, w.full.is_some(), active)
                    && !w.max
                {
                    // The program took another size: the frame follows. A
                    // maximised window keeps the work area.
                    w.r.w = (nw + 2).min(wa.w);
                    w.r.h = (nh + TITLE_H + 1).min(wa.h);
                    changed = true;
                }
            }
        }
        for ch in changes {
            match ch {
                wayland::Change::New(k) => {
                    let Some((w, h)) = self
                        .wl
                        .as_ref()
                        .and_then(|s| s.window(k))
                        .map(|v| (v.geo.2, v.geo.3))
                    else {
                        continue;
                    };
                    let wa = self.work_area();
                    let n = self.wins.len() as i32;
                    let (ww, wh) = ((w + 2).min(wa.w), (h + TITLE_H + 1).min(wa.h));
                    let x = (wa.x + 60 + 36 * (n % 6)).min(wa.x + wa.w - ww).max(0);
                    let y = (wa.y + 26 + 28 * (n % 6)).min(wa.y + wa.h - wh).max(wa.y);
                    self.wins.push(Win {
                        id: new_win_id(),
                        kind: A_LINUX,
                        r: Rect::new(x, y, ww, wh),
                        app: App::Wayland(k),
                        minimized: false,
                        born: os::uptime_ms(),
                        restore: None,
                        max: false,
                        full: None,
                        scroll: 0,
                        bar: None,
                    });
                    changed = true;
                }
                wayland::Change::Document(client, ask) => {
                    self.document_ask(client, ask);
                    changed = true;
                }
                wayland::Change::Told(client, text) => changed |= self.told(client, &text),
                wayland::Change::Left(client) => {
                    self.document_left(client);
                    changed = true;
                }
                wayland::Change::Pixels(k, width, height, (x, y, dw, dh)) => {
                    self.heard_from(k.client);
                    if let Some(w) = self
                        .wins
                        .iter()
                        .find(|w| matches!(w.app, App::Wayland(x) if x == k) && !w.minimized)
                    {
                        let c = w.content();
                        // A scaled preview during resize has different coordinates.
                        if (c.w, c.h) == (width, height) {
                            let single = self.dirty.is_none() || self.pixel_owner == Some(k);
                            self.invalidate(Rect::new(c.x + x, c.y + y, dw, dh));
                            self.pixel_owner = single.then_some(k);
                        } else {
                            self.invalidate(c);
                        }
                    }
                }
                wayland::Change::Full(k, on) => {
                    if let Some(i) = self
                        .wins
                        .iter()
                        .position(|w| matches!(w.app, App::Wayland(x) if x == k))
                    {
                        self.set_full(i, on);
                        changed = true;
                    }
                }
                wayland::Change::Copied(outcome) => {
                    self.copied(outcome);
                    changed = true;
                }
                wayland::Change::Update(k) => {
                    self.heard_from(k.client);
                    changed |= self
                        .wins
                        .iter()
                        .any(|w| matches!(w.app, App::Wayland(x) if x == k) && !w.minimized);
                }
                wayland::Change::Gone(k) => {
                    let before = self.wins.len();
                    self.wins
                        .retain(|w| !matches!(w.app, App::Wayland(x) if x == k));
                    changed |= self.wins.len() != before;
                }
            }
        }
        changed
    }

    fn pump_terminals(&mut self) -> bool {
        let mut changed = false;
        let mut areas: Vec<Rect> = Vec::new();
        let mut buf = [0u8; 2048];
        for w in self.wins.iter_mut() {
            if let App::Package(st) = &mut w.app {
                if st.poll() && !w.minimized {
                    areas.push(w.r);
                }
                continue;
            }
            if let App::Install(st) = &mut w.app {
                let was = st.step;
                if st.poll() && !w.minimized {
                    areas.push(w.r);
                }
                changed |= was != st.step;
                continue;
            }
            if let App::Chat(c) = &mut w.app {
                let was_alive = c.alive;
                if c.pump() && !w.minimized {
                    areas.push(w.r);
                }
                if !c.alive
                    && let Some(pid) = c.close()
                {
                    self.zombies.push(pid);
                }
                changed |= was_alive && !c.alive; // the dock and top bar change
                continue;
            }
            let App::Term(t) = &mut w.app else { continue };
            while t.alive && os::fd_ready(t.stdout) {
                match os::read(t.stdout, &mut buf) {
                    Ok(0) | Err(_) => {
                        t.alive = false;
                        t.feed(b"\n[program exited - close this window]\n");
                        if let Some(pid) = t.close() {
                            self.zombies.push(pid);
                        }
                    }
                    Ok(n) => t.feed(&buf[..n]),
                }
                if !w.minimized {
                    areas.push(w.r);
                }
            }
        }
        for r in areas {
            self.invalidate(r);
        }
        changed
    }

    // ----- Drawing -----

    /// Mark `r` for redrawing (shadows included).
    fn invalidate(&mut self, r: Rect) {
        let r = r.intersect(&Rect::new(0, 0, self.scene.w, self.scene.h));
        if r.is_empty() {
            return;
        }
        self.pixel_owner = None;
        self.dirty = Some(self.dirty.map_or(r, |d| d.union(&r)));
    }

    /// Redraw what hit `h` looks like (a button, a tile with its tooltip).
    fn invalidate_hit(&mut self, h: Hit) {
        if matches!(
            h,
            Hit::Nothing | Hit::Backdrop | Hit::WinBody(_) | Hit::WinTitle(_) | Hit::WinResize(_)
        ) {
            return;
        }
        // The tick of an item in Files is drawn with the item.
        let h = match h {
            Hit::App(i, code) => Hit::App(i, files::Files::tick_row(code).unwrap_or(code)),
            h => h,
        };
        if let Some(&(r, _)) = self.hits.iter().rev().find(|(_, x)| *x == h) {
            self.invalidate(r.grow(48));
        }
    }

    /// Once a second: the top bar and windows with live numbers.
    fn covering_browser(&self) -> Option<usize> {
        let i = self.focused()?;
        let win = &self.wins[i];
        if !win.max || win.r != self.cover_area(i) || self.progress(win.born) != 256 {
            return None;
        }
        let App::Wayland(key) = win.app else {
            return None;
        };
        let server = self.wl.as_ref()?;
        let v = server.window(key)?;
        let c = win.content();
        (v.app_id == "org.sefar.browser"
            && c == win.r
            && v.geo == (0, 0, c.w, c.h)
            && (v.w, v.h) == (c.w, c.h)
            && !server.has_popups(key))
        .then_some(i)
    }

    fn tick_areas(&mut self) {
        let (w, h) = (self.scene.w, self.scene.h);
        let _ = h;
        if !self.bar_hidden() {
            self.invalidate(Rect::new(0, 0, w, BAR_H));
        }
        if self.covering_browser().is_some() {
            return;
        }
        if self.look.widgets {
            self.invalidate(Rect::new(w - 460, 0, 460, TOP_H + 420));
        }
        let live: Vec<Rect> = self
            .wins
            .iter()
            .filter(|x| {
                !x.minimized
                    && matches!(
                        x.app,
                        App::Monitor
                            | App::Activity { .. }
                            | App::Files(_)
                            | App::Settings {
                                tab: apps::TAB_SOUND | 8 | 13 | 14 | 16,
                                ..
                            }
                    )
            })
            .map(|x| x.r)
            .collect();
        for r in live {
            self.invalidate(r);
        }
    }

    /// The tables of `timing.rs`, once a movement is over.
    fn report_timing(&mut self) {
        let now = now_us();
        let Some(p) = &mut self.parts else {
            return;
        };
        if !p.due(now) {
            return;
        }
        let Some(answers) = self.wl.as_ref().and_then(|w| w.answers.as_ref()) else {
            return;
        };
        let display = os::users::read_file("/proc/sefar-display").unwrap_or_default();
        let driver = display.lines().find_map(|l| l.strip_prefix("package "));
        let head = format!(
            "{}x{}, {}, {}, {}, system {}",
            self.scene.w,
            self.scene.h,
            if self.look.glass { "glass" } else { "no glass" },
            if self.look.light { "light" } else { "dark" },
            driver.unwrap_or("no display driver"),
            version(),
        );
        let screen = (self.scene.w * self.scene.h) as u64;
        let clocks = (gui::timing::ticks(), os::uptime_ms());
        let text = p.report(&head, screen, clocks, answers);
        if let Err(e) = os::users::write_file(timing::REPORT, &text) {
            os::println!("[desktop] {}: {}", timing::REPORT, e);
        }
    }

    fn render(&mut self) {
        let full = Rect::new(0, 0, self.scene.w, self.scene.h);
        self.render_area(full, None);
    }

    /// Redraw only `area` of the scene and copy only that to the screen.
    /// Everything is drawn in order, clipped to `area`, so overlapping
    /// windows stay right; the pointer's old spot is repaired too.
    fn render_area(&mut self, area: Rect, owner: Option<wayland::Key>) {
        let full = Rect::new(0, 0, self.scene.w, self.scene.h);
        let area = area.intersect(&full);
        let began = os::uptime_ms();
        // The cursor is drawn directly on the screen. Restore its old spot
        // separately instead of expanding a small repaint across the desktop.
        if let Some((x, y)) = self.cursor_drawn
            && (x, y) != (self.mx, self.my)
        {
            self.scr.present(&self.scene, Rect::new(x, y, 12, 18));
        }
        let start = self.timing.map(|_| now_us());
        if self.parts.is_some() {
            gui::timing::begin();
        }
        self.ahead.start(
            self.hw_cursor == Some(true),
            (self.mx, self.my),
            (full.w, full.h),
        );
        self.scene.clip = area;
        if owner.is_some_and(|key| self.repaint_surface(key, area)) {
            self.fast_frames = self.fast_frames.saturating_add(1);
            if self.fast_frames == 1 {
                os::println!("[desktop] direct surface repaint {}x{}", area.w, area.h);
            }
        } else {
            self.render_scene();
        }
        self.scene.clip = full;
        self.ahead.look();
        // Driver registration may arrive after the first desktop paint.
        // The card copies a picture as it is: one drawn twice as large goes
        // to the screen without it.
        if self.scr.native_xrgb()
            && self.scr.scale == 1
            && self.blt.try_map()
            && let Ok((layout, pixels)) = os::gpu::map_scene(full.w, full.h)
        {
            let generation = layout.generation;
            pixels.copy_from_slice(self.scene.px);
            blt::release_pixels(core::mem::replace(&mut self.scene.px, pixels));
            if let Some(wl) = &mut self.wl {
                wl.enable_layer(layout);
            }
            self.blt.mapped(generation);
            self.blt.glass = layout.available & os::gpu::v2::TINT != 0
                && os::gpu::start_tint(generation).is_ok();
            self.hw_cursor = None;
        }
        let screen = within(Part::Screen);
        if let Some(generation) = self.blt.for_damage(area.w * area.h) {
            let driver = within(Part::ScreenByDriver);
            let done = os::gpu::present_scene(
                generation,
                area.x as _,
                area.y as _,
                area.w as _,
                area.h as _,
            );
            drop(driver);
            if let Err(e) = done {
                // A concurrent mode or brightness request may own the queue.
                if e.0 != 16 {
                    self.blt.failed();
                } // EBUSY only skips this frame
                self.scr.present(&self.scene, full);
            }
        } else {
            self.scr.present(&self.scene, area);
        }
        drop(screen);
        self.ahead.look();
        self.cursor_drawn = None;
        self.draw_cursor();
        let took = os::uptime_ms().saturating_sub(began);
        DRAWN.fetch_add(took, core::sync::atomic::Ordering::Relaxed);
        if let (Some(p), Some(start)) = (&mut self.parts, start) {
            let ticks = gui::timing::end();
            let held = match (self.drag, self.resizing) {
                (Some(_), _) => Some(timing::Doing::Moving),
                (_, Some(_)) => Some(timing::Doing::Resizing),
                _ => None,
            };
            let pixels = (area.w * area.h) as u64;
            p.picture(held, (start, now_us()), &ticks, pixels);
        }
        if let (Some(t), Some(start)) = (self.timing.as_mut(), start) {
            let took = now_us().saturating_sub(start);
            t.0 += 1;
            t.1 += took;
            t.2 = t.2.max(took);
            t.3 += (area == full) as u64;
            let now = os::uptime_ms();
            if now >= t.4 + 3000 {
                os::println!(
                    "[desktop] draw: {} frames, mean {} us, longest {} us, {} full-screen",
                    t.0,
                    t.1 / t.0,
                    t.2,
                    t.3
                );
                *t = (0, 0, 0, 0, now);
            }
        }
    }

    /// A pixel-only update cannot change the hit map. Keep the retained
    /// scene current so the software cursor can still restore its old spot.
    fn repaint_surface(&mut self, key: wayland::Key, area: Rect) -> bool {
        if self.locked
            || self.consent.is_some()
            || self.panel != Panel::None
            || self.menu.is_some()
            || self.wifi_prompt.is_some()
            || self.media_notice.is_some()
            || self.notice.is_some()
            || self.snap.is_some()
            || (area.y < 40 && self.sound.recording.is_some())
            || self.drag.is_some()
            || self.resizing.is_some()
            || self.shots.shown()
            || self.desk.drag.is_some()
            || (area.y < BAR_H && !self.bar_hidden())
            || matches!(self.unheard, unheard::Unheard::Shown(_))
            || (self.pill.is_some() && area.y < PILL_Y + PILL_H + 20)
            || area.is_empty()
        {
            return false;
        }
        let Some(i) = self.focused() else {
            return false;
        };
        let win = &self.wins[i];
        let c = win.content();
        if !matches!(win.app, App::Wayland(k) if k == key) || area.intersect(&c) != area {
            return false;
        }
        // The dock can lift icons and draw a tooltip 40px above a tile.
        let top = self.scene.h - DOCK_UP - DOCK_H;
        if !self.dock_hidden() && area.y + area.h > top - 48 {
            return false;
        }
        let Some(server) = self.wl.as_ref() else {
            return false;
        };
        let Some(v) = server.window(key) else {
            return false;
        };
        if v.app_id != "org.sefar.browser"
            || v.geo != (0, 0, c.w, c.h)
            || (v.w, v.h) != (c.w, c.h)
            || server.has_popups(key)
        {
            return false;
        }
        let (r, max) = (win.r, win.max);
        let corners = (!max).then(|| apps::Corners::keep(&self.scene, r, area));
        apps::blit(
            &mut self.scene,
            &v,
            c.x,
            c.y,
            area,
            self.blt.for_damage(area.w * area.h),
        );
        if let Some(k) = corners {
            k.put(&mut self.scene, true);
        }
        true
    }

    /// What of `r` the windows over window `i` leave to see. Glass shows the
    /// wallpaper and never what is under it, so a window hides like a solid
    /// one; a program's own picture may let something through.
    fn seen(&self, i: usize, r: Rect) -> Rect {
        let mut r = r;
        for w in self.wins[i + 1..].iter().rev() {
            if !w.minimized && !matches!(w.app, App::Wayland(_)) && self.progress(w.born) == 256 {
                let radius = if w.max { 0 } else { RADIUS };
                let [x, y, wide, high] =
                    frame::left([r.x, r.y, r.w, r.h], [w.r.x, w.r.y, w.r.w, w.r.h], radius);
                r = Rect::new(x, y, wide, high);
            }
        }
        r
    }

    fn render_scene(&mut self) {
        let area = self.scene.clip;
        panes::next_frame();
        set_language(self.lang);
        self.hits.clear();
        if self.locked {
            self.draw_access();
        } else if self.consent.is_some() {
            panes::set_cloth(false);
            self.scene.copy_rect(&self.frozen, area);
            self.draw_consent();
        } else {
            // The opaque client and the separately frosted bar cover the screen.
            // Keep painting overlays and rebuilding all visible hit targets.
            panes::set_cloth(false);
            let cover = self.covering_browser();
            if cover.is_none() {
                let wallpaper = within(Part::Wallpaper);
                self.scene.copy_rect(&self.bg, area);
                drop(wallpaper);
                self.draw_desktop();
            }
            let focused = self.focused();
            for i in cover.unwrap_or(0)..self.wins.len() {
                if !self.wins[i].minimized {
                    // A new window rises into place.
                    let off = (256 - self.progress(self.wins[i].born)) * 18 / 256;
                    self.wins[i].r.y += off;
                    // Only what the windows above leave to see.
                    let shade = look::SHADOW_FOCUSED;
                    let seen = self.wins[i].r.grow(shade.spread + shade.down);
                    self.scene.clip = self.seen(i, seen.intersect(&area));
                    self.draw_window(i, Some(i) == focused);
                    self.scene.clip = area;
                    self.wins[i].r.y -= off;
                    self.ahead.look();
                }
            }
            if let Some(t) = self.snap {
                self.scene.round_rect(t, RADIUS, accent(), 50);
                self.scene.round_outline(t, RADIUS, accent(), 160);
            }
            if !self.bar_hidden() {
                self.draw_task_bar();
            }
            if self.panel == Panel::Start {
                let r = self.start_place();
                panes::shadow(&mut self.scene, r, 30, look::SHADOW_PANEL);
            }
            if !self.dock_hidden() {
                self.draw_dock();
            }
            self.draw_desk_icons(true);
            if self.panel != Panel::None {
                let full = Rect::new(0, 0, self.scene.w, self.scene.h);
                self.hit(full, Hit::Backdrop);
            }
            match self.panel {
                Panel::Start => self.draw_start(),
                Panel::Agents => self.draw_agents(),
                Panel::Notifications => self.draw_notifications(),
                Panel::Wifi => self.draw_wifi_menu(),
                Panel::Sound => self.draw_sound_menu(),
                Panel::None => {}
            }
            if self.panel == Panel::None {
                if self.browser_load.is_some() && self.notice.is_none() {
                    self.draw_banner(
                        "Sefar Browser",
                        self.t("Opening the browser…", "جارٍ فتح المتصفح…"),
                        Hit::Nothing,
                    );
                } else if let Some(n) = &self.notice {
                    let (title, text) = (n.title.clone(), n.text.clone());
                    self.draw_banner(&title, &text, Hit::Notice);
                } else if !self.preferences.silent()
                    && let Some((name, _)) = &self.media_notice
                {
                    let title = format!("USB · {}", name);
                    let text = tr(self.lang, "Open in Files", "فتح في الملفات");
                    self.draw_banner(&title, text, Hit::OpenMedia);
                }
            }
            self.draw_pill();
            self.draw_wifi_prompt();
            self.draw_menu();
            self.draw_shot();
        }
        // The microphone's sign is seen wherever the top bar is not.
        if self.locked || self.consent.is_some() || self.bar_hidden() {
            let right = self.scene.w - 14;
            self.draw_mic_sign(right, 22);
        }
        self.draw_unheard();
    }

    /// Words at the corner of the screen, under the top bar.
    fn draw_banner(&mut self, title: &str, text: &str, hit: Hit) {
        let b = Rect::new(self.scene.w - 302, BAR_H + 16, 284, 70);
        panes::shadow(&mut self.scene, b, 24, look::SHADOW_MENU);
        panes::draw(&mut self.scene, b, 24, Kind::Menu);
        let p = page::Page::new(b, self.lang);
        let (ink, link) = (palette().text, link_text());
        p.start(
            &mut self.scene,
            Style::Strong,
            p.at(20, 11, 244, 22),
            title,
            ink,
        );
        p.start(
            &mut self.scene,
            Style::Small,
            p.at(20, 37, 244, 20),
            text,
            link,
        );
        self.hit(b, hit);
    }

    /// Once a second: a nearly empty battery is told of, once for each time
    /// it empties. True if the picture changed.
    fn notice_tick(&mut self, now: u64) -> bool {
        let shown = self.notice.is_some();
        self.notice.take_if(|n| now >= n.end);
        if let Some(b) = os::battery() {
            let mains = b.charging || b.ac == Some(true);
            if mains || b.percent > 20 {
                self.low_told = false;
            } else if b.percent <= 15 && !self.low_told && !self.locked {
                self.low_told = true;
                self.notice = Some(Notice {
                    title: format!("{} {}%", self.t("Battery at", "البطارية عند"), b.percent),
                    text: self
                        .t("Plug the computer in.", "وصّل الحاسوب بالكهرباء.")
                        .into(),
                    tab: 13,
                    from: None,
                    end: now + 15000,
                });
                return true;
            }
        }
        shown != self.notice.is_some()
    }

    /// A window's name: a Linux program names its own window (its
    /// xdg_toplevel title); the desktop names the others.
    fn win_title(&self, i: usize) -> String {
        let w = &self.wins[i];
        let fixed = APPS[w.kind].title(self.lang);
        // Of a file the desktop gave out, the name it knows itself.
        if let Some(name) = self.doc_of(i).and_then(|d| d.name()) {
            return name.into();
        }
        match &w.app {
            App::Files(f) => f.title(self.lang).unwrap_or(fixed).into(),
            App::Job(j) => j.title(self.lang).into(),
            App::Install(i) => i.title(self.lang).unwrap_or(fixed).into(),
            App::Wayland(k) => self
                .wl
                .as_ref()
                .and_then(|s| s.window(*k))
                .map(|x| x.title)
                .filter(|t| !t.is_empty())
                .unwrap_or(fixed)
                .into(),
            _ => fixed.into(),
        }
    }

    fn draw_pill(&mut self) {
        let Some((text, _)) = self.pill.clone() else {
            return;
        };
        // A tick before what went well.
        let (text, tick) = match text.strip_prefix('✓') {
            Some(t) => (String::from(t), 24),
            None => (text, 0),
        };
        let w = label_width(Style::Body, &text) + 44 + tick;
        let b = Rect::new((self.scene.w - w) / 2, PILL_Y, w, PILL_H);
        panes::shadow(&mut self.scene, b, PILL_H / 2, look::SHADOW_MENU);
        panes::draw(&mut self.scene, b, PILL_H / 2, Kind::Menu);
        // The tick is at the start of the line, on the right in Arabic.
        let rtl = self.lang == Lang::Ar;
        let x = b.x + 22 + if rtl { 0 } else { tick };
        self.scene
            .label(Style::Body, x, b.y + 11, &text, palette().text);
        if tick > 0 {
            let x = if rtl { b.x + w - 35 } else { b.x + 20 };
            let y = b.y + PILL_H / 2;
            self.scene.line(x, y, x + 5, y + 5, 2, JADE);
            self.scene.line(x + 5, y + 5, x + 15, y - 6, 2, JADE);
        }
    }

    fn draw_window(&mut self, i: usize, focused: bool) {
        let title = self.win_title(i);
        let w = &self.wins[i];
        let r = w.r;
        let agent = w.trust() == Trust::Agent;
        let hov = [
            self.hover == Hit::WinClose(i),
            self.hover == Hit::WinMin(i),
            self.hover == Hit::WinMax(i),
        ];
        let maxed = w.max;
        // Changes not saved yet: a dot after the name.
        let dot = if self.doc_of(i).is_some_and(|d| d.changed) {
            16
        } else {
            0
        };
        let app_icon = APPS[self.wins[i].kind].icon;
        let own_icon = self
            .user_app_of(i)
            .and_then(|u| self.user_apps[u].icon.clone());
        let s = &mut self.scene;
        let sh = if focused {
            look::SHADOW_FOCUSED
        } else {
            look::SHADOW_WINDOW
        };
        if maxed {
            // Maximised: square, and no title bar of its own. Its buttons
            // and name are in the top bar (`draw_bar_window`).
            if r != self.cover_area(i) {
                self.scene.shadow(r, 0, sh.spread, sh.down, sh.alpha);
            }
            // The unscaled Wayland content covers the entire maximized
            // rectangle. Avoid drawing a full page underneath it.
            if !matches!(w.app, App::Wayland(_)) {
                let side = apps::side(&self.wins[i], r, self.lang);
                panes::window(&mut self.scene, r, 0, side, false);
            }
            self.hit(r, Hit::WinBody(i));
            let c = self.wins[i].content();
            let saved = self.scene.clip;
            self.scene.clip = c.intersect(&saved);
            apps::draw(self, i, focused, c);
            self.scene.clip = saved;
            return;
        }
        panes::shadow(s, r, RADIUS, sh);
        if matches!(w.app, App::Wayland(_)) {
            // The client or its black padding will overwrite the content.
            // Keep exactly the same page on the title and one-pixel rim.
            let saved = s.clip;
            let c = w.content();
            for strip in [
                Rect::new(r.x, r.y, r.w, TITLE_H),
                Rect::new(r.x, c.y, 1, c.h),
                Rect::new(c.x + c.w, c.y, 1, c.h),
                Rect::new(r.x, c.y + c.h, r.w, 1),
            ] {
                s.clip = saved.intersect(&strip);
                panes::window(s, r, RADIUS, None, !focused);
            }
            s.clip = saved;
        } else {
            let side = apps::side(w, r, self.lang);
            panes::window(s, r, RADIUS, side, !focused);
        }
        // The title in the middle with the program's icon. An agent's icon
        // stands in the saffron ring and is never left out (frame.rs), so
        // that its window can never pass for the system's.
        let st = if w.kind == A_SETTINGS && r.w >= 650 {
            Style::Heading
        } else {
            Style::Strong
        };
        let lay = frame::title(r.w, label_width(st, &title) + dot, agent);
        if let Some(ix) = lay.icon {
            let iy = r.y + (TITLE_H - frame::ICON) / 2;
            title_icon(s, own_icon.as_deref(), app_icon, r.x + ix, iy, agent);
        }
        if lay.room > 0 {
            let t = fit(st, &title, lay.room - dot);
            let col = if focused {
                palette().text
            } else {
                palette().muted
            };
            let end = s.label(
                st,
                r.x + lay.text,
                r.y + if w.kind == A_SETTINGS && r.w >= 650 {
                    11
                } else {
                    13
                },
                &t,
                col,
            );
            if dot > 0 {
                s.disc(end + 11, r.y + TITLE_H / 2, 4, accent(), 255);
            }
        }
        // The three buttons on the left: plain, and each takes its
        // colour under the pointer (the user, 2026-12-24).
        let cy = r.y + TITLE_H / 2;
        let mut hit_r = [Rect::default(); 3];
        for (k, &bx) in frame::BUTTON_X.iter().enumerate() {
            let cx = r.x + bx;
            window_button(s, k, cx, cy, hov[k], focused, maxed);
            let h = frame::BUTTON_HIT;
            hit_r[k] = Rect::new(cx - h, cy - h, 2 * h, 2 * h);
        }
        self.hit(r, Hit::WinBody(i));
        self.hit(Rect::new(r.x, r.y, r.w, TITLE_H), Hit::WinTitle(i));
        self.hit(hit_r[1], Hit::WinMin(i));
        self.hit(hit_r[2], Hit::WinMax(i));
        self.hit(hit_r[0], Hit::WinClose(i));
        // Content.
        let c = self.wins[i].content();
        let saved = self.scene.clip;
        self.scene.clip = c.intersect(&saved);
        panes::set_behind(!focused);
        apps::draw(self, i, focused, c);
        panes::set_behind(false);
        self.scene.clip = saved;
        // The edges and the corner that resize.
        self.hit(
            Rect::new(r.x + r.w - 6, r.y + TITLE_H, 10, r.h - TITLE_H),
            Hit::WinResize(i),
        );
        self.hit(
            Rect::new(r.x + 16, r.y + r.h - 6, r.w - 16, 10),
            Hit::WinResize(i),
        );
        self.hit(
            Rect::new(r.x + r.w - 20, r.y + r.h - 20, 24, 24),
            Hit::WinResize(i),
        );
    }

    /// The bar along the top (decision 4): the M and the name, then the
    /// menus; on the right the agents' badge, the processor and memory
    /// meters, the keyboard, the network, the battery, the date and time.
    /// A maximised window has no title bar: while one is on screen its
    /// buttons, name and trust label take the menus' place (`bar_window`).
    /// What gives way when the screen is narrow: `frame::bar`.
    fn draw_task_bar(&mut self) {
        let (w, l) = (self.scene.w, self.lang);
        let full = self.bar_window();
        let mid = BAR_H / 2;
        let bar = Rect::new(0, 0, w, BAR_H);
        // Three of its sides lie outside the screen: only the lower edge
        // bends.
        panes::draw(
            &mut self.scene,
            bar.union(&bar.grow(BAR_H)).intersect(&Rect::new(
                -BAR_H,
                -BAR_H,
                w + 2 * BAR_H,
                2 * BAR_H,
            )),
            0,
            Kind::Bar,
        );
        // The figure from the system's icon, and the name.
        logo::figure(&mut self.scene, 16, 9, 22);
        let name_end = self.scene.label(
            Style::Strong,
            16 + logo::figure_width(22) + 8,
            11,
            "Sefar OS",
            palette().text,
        );

        // The right side, measured before anything is drawn.
        let c = os::local_time();
        let time = self.preferences.time(c.3, c.4, c.5);
        let (wd, mo) = (weekday(c.0, c.1, c.2), (c.1 as usize).clamp(1, 12) - 1);
        let date = if l == Lang::Ar {
            format!("{}، {} {}", DAYS_AR[wd], c.2, MONTHS_AR[mo])
        } else {
            format!("{}, {} {}", DAYS[wd], MONTHS[mo], c.2)
        };
        let time_w = label_width(Style::Strong, &time);
        let date_w = label_width(Style::Strong, &date) + 17;
        let pct = os::battery().map(|b| (b, format!("{}%", b.percent)));
        let battery_w = pct
            .as_ref()
            .map_or(0, |(_, p)| label_width(Style::Small, p) + 44);
        let (dev, up, unplugged) = self.net;
        let has_wifi = self.wifi.card || !self.wifi.broken.is_empty();
        let wired_shown = dev && !(has_wifi && (unplugged || self.wifi_in_use()));
        let net_w = if has_wifi { 34 } else { 0 } + if wired_shown || !has_wifi { 34 } else { 0 };
        let kb = settings::keyboard_sign(self.keyboard());
        let kw = label_width(Style::Strong, kb) + 16;
        // What the agents are doing: never gives way.
        let status = if self.consent.is_some() {
            Some(self.t("Waiting for your answer", "بانتظار ردّك"))
        } else if !self.agents().is_empty() {
            Some(self.t("Assistant is running", "المساعد يعمل"))
        } else {
            None
        };
        let badge_w = status.map_or(0, |t| label_width(Style::Small, t) + 44);
        let meter_w = |name: &str| label_width(Style::Small, name) + 6 + METER_W + 14;
        let mut meters_w = if self.look.meters {
            meter_w("CPU") + meter_w("RAM")
        } else {
            0
        };
        let gpu_w = meter_w("GPU");
        let sound_w = if self.sound.card_found() { 34 } else { 0 };
        let display_w = if w >= 960 { 34 } else { 0 };
        let right =
            10 + time_w + 20 + 22 + battery_w + net_w + sound_w + display_w + kw + 8 + badge_w;

        // The left side: the menus, or the maximised window's frame.
        let x0 = name_end + 18;
        let names = self.top_menu_names();
        let menu_w: Vec<i32> = names
            .iter()
            .map(|n| label_width(Style::Body, n) + 22)
            .collect();
        let lay = |meters| match full {
            // The window's buttons, its icon, at least some of its name.
            Some(_) => {
                // As `draw_bar_window` lays it out: the buttons, the icon,
                // and at least 60 of the name.
                let pitch = frame::BUTTON_X[1] - frame::BUTTON_X[0];
                let need = 4 + 2 * frame::BUTTON_HALF + 2 * pitch + 12 + 28 + 60;
                frame::bar(w, x0 + need, &[], right, meters, date_w)
            }
            None => frame::bar(w, x0, &menu_w, right, meters, date_w),
        };
        // The card's meter where there is room for one more.
        let gpu = self.gpu.map(|g| g.1).filter(|_| meters_w != 0);
        let gpu = gpu.filter(|_| lay(meters_w + gpu_w).meters);
        if gpu.is_some() {
            meters_w += gpu_w;
        }
        let lay = lay(meters_w);
        let right_start =
            w - right - if lay.meters { meters_w } else { 0 } - if lay.date { date_w } else { 0 };
        match full {
            Some(i) => self.draw_bar_window(i, x0, right_start - frame::BAR_GAP),
            None => {
                let mut x = x0;
                for (n, name) in names.iter().enumerate().take(lay.menus) {
                    let r = Rect::new(x, 5, menu_w[n] - 2, BAR_H - 10);
                    let h = Hit::TopMenu(n as u8);
                    if self.hover == h || self.menu_top == Some(n as u8) {
                        self.scene.round_rect(r, 8, edge(), 30);
                    }
                    self.scene
                        .label(Style::Body, r.x + 10, 11, name, palette().text);
                    self.hit(r, h);
                    x += menu_w[n];
                }
            }
        }

        // The date and time.
        let cw = time_w + 20 + if lay.date { date_w } else { 0 };
        let cr = Rect::new(w - cw - 10, 5, cw, BAR_H - 10);
        if self.hover == Hit::Clock || self.panel == Panel::Notifications {
            self.scene.round_rect(cr, 8, edge(), 30);
        }
        let mut tx = cr.x + 10;
        if lay.date {
            let end = self
                .scene
                .label(Style::Strong, tx, 11, &date, palette().text);
            self.scene
                .shade(Rect::new(end + 8, 13, 1, BAR_H - 26), edge(), 90);
            tx = end + 17;
        }
        self.scene
            .label(Style::Strong, tx, 11, &time, palette().text);
        self.hit(cr, Hit::Clock);
        let mut left = cr.x - 10;
        self.scene
            .shade(Rect::new(left, 10, 1, BAR_H - 20), edge(), 50);
        left -= 12;
        // The battery, when the firmware describes one: jade while
        // charging, saffron when low.
        if let Some((b, pct)) = &pct {
            let tw = label_width(Style::Small, pct);
            let x = left - tw - 30;
            let col = if b.charging || b.ac == Some(true) {
                JADE
            } else if b.critical || b.percent <= 15 {
                SAFFRON
            } else {
                palette().text
            };
            let y = mid - 6;
            self.scene.fill(Rect::new(x, y, 20, 1), col);
            self.scene.fill(Rect::new(x, y + 11, 20, 1), col);
            self.scene.fill(Rect::new(x, y, 1, 12), col);
            self.scene.fill(Rect::new(x + 19, y, 1, 12), col);
            self.scene.fill(Rect::new(x + 20, y + 3, 2, 6), col);
            let level = (b.percent.min(100) as i32 * 16 / 100).max(1);
            self.scene.fill(Rect::new(x + 2, y + 2, level, 8), col);
            self.scene.label(Style::Small, x + 26, 13, pct, col);
            left = x - 14;
        }
        // Wi-Fi (when there is a card): the signal, or how it fails.
        left -= self.draw_wifi_icon(left, mid);
        left -= self.draw_sound_icon(left, mid);
        left -= self.draw_mic_sign(left, mid);
        if display_w != 0 {
            let r = Rect::new(left - 32, mid - 14, 30, 28);
            if self.hover == Hit::DisplayShortcut {
                self.scene.round_rect(r, 8, WHITE, 25);
            }
            let at = Rect::new(left - 26, mid - 9, 18, 18);
            self.scene.sign(Sign::Sun, at, palette().text, 255);
            self.hit(r, Hit::DisplayShortcut);
            left -= display_w;
        }
        // The cable: a plug when an address was obtained, crossed out when
        // not. White: connected. Dim: a cable but no address yet. Crossed
        // out in red: no cable (not shown when Wi-Fi is there to say how
        // the machine is connected).
        if wired_shown {
            let (nx, ny) = (left - 22, mid - 7);
            let col = if up { palette().text } else { palette().muted };
            self.scene
                .sign(Sign::Net, Rect::new(nx, mid - 9, 18, 18), col, 255);
            if unplugged {
                self.scene
                    .line(nx - 2, ny - 2, nx + 20, ny + 16, 2, CARMINE);
            }
        }
        if wired_shown || !has_wifi {
            left -= 34;
        }
        // Keyboard layout (click or Alt+Shift to switch).
        let kr = Rect::new(left - kw, 5, kw, BAR_H - 10);
        if self.hover == Hit::Keyboard {
            self.scene.round_rect(kr, 8, edge(), 30);
        }
        self.scene
            .label(Style::Strong, kr.x + 8, 11, kb, palette().text);
        self.hit(kr, Hit::Keyboard);
        left = kr.x - 8;
        // How busy the processor is and how full the memory (the same
        // figures and colours as System Monitor).
        if lay.meters {
            let ram = self.mem_hist.last().copied().unwrap_or(0);
            let cpu = self.cpu.1.min(100) * 10;
            for (name, permille, col) in [
                ("GPU", gpu.unwrap_or(0) * 10, SAFFRON),
                ("RAM", ram, LAPIS),
                ("CPU", cpu, JADE),
            ] {
                if name == "GPU" && gpu.is_none() {
                    continue;
                }
                let track = Rect::new(left - METER_W, mid - 3, METER_W, 7);
                panes::meter(&mut self.scene, track, permille, col);
                let nw = label_width(Style::Small, name);
                self.scene
                    .label(Style::Small, track.x - 6 - nw, 13, name, palette().soft);
                left = track.x - 6 - nw - 14;
            }
        }
        // What the agents are doing.
        if let Some(text) = status {
            let tw = label_width(Style::Small, text) + 30;
            let pr = Rect::new(left - tw, 8, tw, BAR_H - 16);
            self.scene.round_rect(pr, 11, SAFFRON, 60);
            self.scene.disc(pr.x + 12, mid, 3, SAFFRON, 255);
            self.scene
                .label(Style::Small, pr.x + 21, 13, text, warning_text());
            self.hit(pr, Hit::AgentsButton);
        }
    }

    /// A maximised window's frame in the top bar, from `x` to `end`: its
    /// buttons, its icon (in the ring, for an agent) and name. The window has
    /// no title bar meanwhile. While another window is in front its buttons
    /// and name are fainter, as in any frame of a window behind.
    fn draw_bar_window(&mut self, i: usize, x: i32, end: i32) {
        let front = self.focused() == Some(i);
        let mid = BAR_H / 2;
        let agent = self.wins[i].trust() == Trust::Agent;
        let title = self.win_title(i);
        let app_icon = APPS[self.wins[i].kind].icon;
        let own_icon = self
            .user_app_of(i)
            .and_then(|u| self.user_apps[u].icon.clone());
        let hov = [
            self.hover == Hit::WinClose(i),
            self.hover == Hit::WinMin(i),
            self.hover == Hit::WinMax(i),
        ];
        let maxed = self.wins[i].max;
        self.scene
            .shade(Rect::new(x - 9, 10, 1, BAR_H - 20), edge(), 50);
        let pitch = frame::BUTTON_X[1] - frame::BUTTON_X[0];
        let mut hit_r = [Rect::default(); 3];
        for (k, r) in hit_r.iter_mut().enumerate() {
            let cx = x + 4 + frame::BUTTON_HALF + k as i32 * pitch;
            window_button(&mut self.scene, k, cx, mid, hov[k], front, maxed);
            let h = frame::BUTTON_HIT;
            *r = Rect::new(cx - h, mid - h, 2 * h, 2 * h);
        }
        let ix = x + 4 + 2 * frame::BUTTON_HALF + 2 * pitch + 12;
        title_icon(
            &mut self.scene,
            own_icon.as_deref(),
            app_icon,
            ix,
            mid - 10,
            agent,
        );
        let room = (end - (ix + 28) - 24).max(0);
        let t = fit(Style::Strong, &title, room);
        let tx = ix + 28;
        if room > 0 && !t.is_empty() {
            let col = if front {
                palette().text
            } else {
                palette().muted
            };
            let end = self.scene.label(Style::Strong, tx, 11, &t, col);
            if self.doc_of(i).is_some_and(|d| d.changed) {
                self.scene.disc(end + 11, mid, 4, accent(), 255);
            }
        }
        self.hit(hit_r[1], Hit::WinMin(i));
        self.hit(hit_r[2], Hit::WinMax(i));
        self.hit(hit_r[0], Hit::WinClose(i));
    }

    /// Icons down the left, the big clock and the System Monitor card on
    /// the right. Drawn over the wallpaper, under the windows.
    fn draw_desktop(&mut self) {
        let (w, l) = (self.scene.w, self.lang);
        self.draw_desk_icons(false);
        if !self.look.widgets {
            return;
        }
        // The clock.
        let t = os::local_time();
        let time = self.preferences.time(t.3, t.4, t.5);
        let right = w - 36;
        self.scene
            .label_right(Style::Clock, right, TOP_H + 14, &time, WHITE);
        let wd = weekday(t.0, t.1, t.2);
        let m = (t.1 as usize).clamp(1, 12) - 1;
        let date = if l == Lang::Ar {
            format!("{}، {} {} {}", DAYS_AR[wd], t.2, MONTHS_AR[m], t.0)
        } else {
            format!("{}, {} {}, {}", DAYS[wd], MONTHS[m], t.2, t.0)
        };
        self.scene
            .label_right(Style::Title, right - 4, TOP_H + 124, &date, WHITE);
        self.scene.fill(
            Rect::new(w - 300, TOP_H + 168, 264, 1),
            blend(WHITE, palette().deep, 140),
        );
        // System Monitor card: memory, processes and threads, uptime.
        let card = Rect::new(w - 300, TOP_H + 186, 264, 150);
        let hov = self.hover == Hit::Widget;
        panes::shadow(&mut self.scene, card, 26, look::SHADOW_CARD);
        panes::button(&mut self.scene, card, 26, Kind::Menu, hov);
        icon(
            &mut self.scene,
            Icon::Monitor,
            card.x + 14,
            card.y + 12,
            22,
            false,
        );
        self.scene.label(
            Style::Strong,
            card.x + 44,
            card.y + 14,
            APPS[A_MONITOR].title(l),
            palette().text,
        );
        let info = os::sysinfo();
        let used = info.mem_total_kib.saturating_sub(info.mem_free_kib);
        let ram = (used * 100 / info.mem_total_kib.max(1)) as i32;
        let bat = os::battery().map(|b| b.percent.min(100) as i32);
        let up = info.uptime_ms / 60_000;
        let up_s = if up >= 60 {
            format!("{}h {}m", up / 60, up % 60)
        } else {
            format!("{}m", up)
        };
        let dials: [(&str, String, i32, u32); 3] = [
            (tr(l, "RAM", "الذاكرة"), format!("{}%", ram), ram, LAPIS),
            (
                tr(l, "Tasks", "المهام"),
                format!("{}", info.processes),
                100,
                JADE,
            ),
            match bat {
                Some(p) => (tr(l, "Battery", "البطارية"), format!("{}%", p), p, SAFFRON),
                None => (
                    tr(l, "Uptime", "مدة التشغيل"),
                    up_s,
                    100,
                    gui::rgb(0xb0, 0x7c, 0xf0),
                ),
            },
        ];
        for (i, (name, val, pct, col)) in dials.into_iter().enumerate() {
            let cx = card.x + 46 + i as i32 * 86;
            let cy = card.y + 88;
            dial(&mut self.scene, cx, cy, 32, pct, col);
            self.scene
                .label_center(Style::Small, cx - 40, 80, cy - 16, name, palette().soft);
            self.scene
                .label_center(Style::Strong, cx - 40, 80, cy + 1, &val, palette().text);
        }
        self.hit(card, Hit::Widget);
    }

    fn dock_items(&self) -> Vec<(Rect, Hit)> {
        let gap = DOCK_GAP;
        // Screenshot is only in Start and on Print Screen (the user,
        // 2026-12-22).
        let mut apps = self.visible_apps();
        apps.retain(|&k| k != A_SHOT);
        let users = self.running_user_apps();
        let n = (apps.len() + users.len()) as i32;
        let total = 15 + DOCK_TILE + gap + n * (DOCK_TILE + gap) - gap + 15;
        let x0 = (self.scene.w - total) / 2;
        let y = self.scene.h - DOCK_UP - DOCK_H;
        let mut v = vec![(Rect::new(x0, y, total, DOCK_H), Hit::Nothing)];
        let mut x = x0 + 15;
        v.push((Rect::new(x, y + 12, DOCK_TILE, DOCK_TILE), Hit::Start));
        x += DOCK_TILE + gap;
        for i in apps {
            v.push((Rect::new(x, y + 12, DOCK_TILE, DOCK_TILE), Hit::DockApp(i)));
            x += DOCK_TILE + gap;
        }
        for u in users {
            v.push((Rect::new(x, y + 12, DOCK_TILE, DOCK_TILE), Hit::DockUser(u)));
            x += DOCK_TILE + gap;
        }
        v
    }

    fn draw_dock(&mut self) {
        let items = self.dock_items();
        let base = items[0].0;
        let s = &mut self.scene;
        panes::shadow(s, base, 26, look::SHADOW_DOCK);
        panes::draw(s, base, 26, Kind::Dock);
        let mut tip = None;
        for &(r, h) in &items[1..] {
            let hover = self.hover == h;
            match h {
                Hit::Start => {
                    // The list of programs and the power menu: a grid of
                    // nine, which says what it opens. Not the system's logo
                    // (the user, 2026-12-13).
                    let on = self.panel == Panel::Start;
                    let lift = if hover { 5 } else { 0 };
                    icon(
                        &mut self.scene,
                        Icon::Apps,
                        r.x,
                        r.y - lift,
                        DOCK_TILE,
                        hover || on,
                    );
                    if hover && !on {
                        tip = Some((r, tr(self.lang, "Apps", "التطبيقات")));
                    }
                }
                Hit::DockApp(k) => {
                    let lift = if hover { 5 } else { 0 };
                    icon(
                        &mut self.scene,
                        APPS[k].icon,
                        r.x,
                        r.y - lift,
                        DOCK_TILE,
                        hover,
                    );
                    if let Some(w) = self.wins.iter().find(|w| w.kind == k) {
                        let col = w.trust().color();
                        self.scene.disc(r.x + r.w / 2, r.y + r.h + 6, 3, col, 255);
                    }
                    if hover {
                        tip = Some((r, APPS[k].title(self.lang)));
                    }
                }
                Hit::DockUser(u) => {
                    let lift = if hover { 5 } else { 0 };
                    match &self.user_apps[u].icon {
                        Some(px) => {
                            userapps::draw_icon(&mut self.scene, px, r.x, r.y - lift, DOCK_TILE)
                        }
                        None => icon(
                            &mut self.scene,
                            Icon::App,
                            r.x,
                            r.y - lift,
                            DOCK_TILE,
                            hover,
                        ),
                    }
                    // Running: the dot in the "you" colour, as other apps.
                    self.scene
                        .disc(r.x + r.w / 2, r.y + r.h + 6, 3, Trust::User.color(), 255);
                    if hover {
                        tip = Some((r, self.user_apps[u].title(self.lang == Lang::Ar)));
                    }
                }
                _ => {}
            }
        }
        if let Some((r, name)) = tip {
            let tw = label_width(Style::Small, name) + 20;
            let t = Rect::new(r.x + r.w / 2 - tw / 2, r.y - 40, tw, 26);
            panes::draw(&mut self.scene, t, 13, Kind::Press);
            self.scene
                .label_center(Style::Small, t.x, t.w, t.y + 5, name, palette().text);
        }
        for it in items {
            self.hit(it.0, it.1);
        }
    }

    /// A floating glass panel with a shadow.
    fn glass_panel(&mut self, r: Rect) {
        let s = &mut self.scene;
        // That of Start is drawn before the dock, which stands on its own.
        if self.panel != Panel::Start {
            panes::shadow(s, r, 30, look::SHADOW_PANEL);
        }
        panes::draw(s, r, 30, Kind::Menu);
        self.hit(r, Hit::Nothing);
    }

    /// Apps in Start category `c`: 0 all, 1 system, 2 utilities, 3 AI.
    fn start_apps(&self, c: u8) -> Vec<usize> {
        self.visible_apps()
            .into_iter()
            .filter(|&k| match c {
                1 => matches!(k, A_MONITOR | A_ACTIVITY | A_SETTINGS | A_INSTALL),
                2 => matches!(k, A_FILES | A_TERMINAL | A_SHOT),
                3 => k == A_AGENT,
                _ => true,
            })
            .collect()
    }

    /// Start: the user and power at the top, categories on the left, apps
    /// on the right, the power menu and search at the bottom.
    fn start_place(&self) -> Rect {
        let dock_top = self.scene.h - DOCK_UP - DOCK_H;
        let (w, h) = (
            640.min(self.scene.w - 20),
            592.min(dock_top - 14 - TOP_H - 8),
        );
        Rect::new(
            (self.scene.w - w) / 2,
            dock_top - 14 - h + self.slide(),
            w,
            h,
        )
    }

    fn draw_start(&mut self) {
        let l = self.lang;
        let r = self.start_place();
        let (w, h) = (r.w, r.h);
        self.glass_panel(r);
        let p = Page::new(r, l);
        let (text, soft) = (palette().text, palette().soft);
        // The person, and the power and lock buttons.
        let av = p.at(22, 22, 46, 46);
        let (ax, ay) = (av.x + 23, av.y + 23);
        if self.installed {
            access::portrait(&mut self.scene, ax, ay, 23, self.access.avatar);
        } else {
            // A slate disc with the user's initial.
            dgrad(&mut self.scene, ax, ay, 23, 0x809aaa, 0x3a536c);
            self.scene.ring(ax, ay, 23, 2, WHITE, 70, |_, _| false);
            let initial: String = self
                .user
                .chars()
                .take(1)
                .flat_map(|c| c.to_uppercase())
                .collect();
            self.scene
                .label_center(Style::Title, av.x, av.w, ay - 15, &initial, WHITE);
        }
        let user = self.user.to_uppercase();
        let s = &mut self.scene;
        p.start(s, Style::Strong, p.at(81, 26, w - 200, 20), &user, text);
        let hello = p.tr("Welcome back!", "أهلًا بعودتك!");
        p.start(s, Style::Small, p.at(81, 47, w - 200, 18), hello, soft);
        for (x, hit, sign) in [
            (w - 22 - 36 - 13 - 36, Hit::PowerMenu, Sign::Power),
            (w - 22 - 36, Hit::Lock, Sign::Lock),
        ] {
            let b = p.at(x, 27, 36, 36);
            let kind = if hit == Hit::PowerMenu && self.power_open {
                Kind::On
            } else {
                Kind::Ctl
            };
            let hover = self.hover == hit;
            p.button(&mut self.scene, b, kind, Some(sign), "", hover, false);
            self.hit(b, hit);
        }
        // Typing always goes to the search while Start is open: it keeps
        // the line round it and a caret, even before the first letter.
        let f = p.at(22, 84, w - 44, 44);
        let hint = p.tr("Search applications…", "ابحث في التطبيقات…");
        let t = p.field(
            &mut self.scene,
            f,
            &self.search,
            true,
            Some(Sign::Find),
            hint,
        );
        self.hit(t, Hit::Field(edit::Place::Search));
        // Categories.
        let top = 144;
        let foot = h - 12 - 46;
        let cats = [
            (p.tr("All apps", "كل التطبيقات"), Icon::Apps),
            (p.tr("System", "النظام"), Icon::Settings),
            (p.tr("Utilities", "الأدوات"), Icon::Terminal),
            (p.tr("Assistants", "المساعدون"), Icon::Agent),
        ];
        for (i, (name, art)) in cats.into_iter().enumerate() {
            let c = i as u8;
            let row = p.at(22, top + 2 + i as i32 * 42, 170, 42);
            let on = self.start_cat == c && self.search.is_empty();
            let hover = self.hover == Hit::StartCat(c);
            let ink = p.side_row(&mut self.scene, row, 14, on, hover);
            let q = p.part(row);
            let a = q.at(12, 10, 22, 22);
            icon(&mut self.scene, art, a.x, a.y, 22, false);
            let st = Style::Body;
            q.start(&mut self.scene, st, q.at(45, 0, 119, 42), name, ink);
            self.hit(row, Hit::StartCat(c));
        }
        // The apps.
        let grid = p.part(p.at(201, top, w - 201 - 22, foot - top));
        if self.search.text().trim().is_empty() {
            self.start_tiles(&grid);
        } else {
            self.start_results(&grid);
        }
        // The line under them.
        let line = p.at(22, foot, w - 44, 1);
        self.scene.shade(line, edge(), 38);
        for (hit, sign, name, end) in [
            (
                Hit::PowerMenu,
                Some(Sign::Power),
                p.tr("Power menu", "قائمة الطاقة"),
                false,
            ),
            (
                Hit::AgentsButton,
                None,
                p.tr("Background tasks", "مهام الخلفية"),
                true,
            ),
        ] {
            let lead = if sign.is_some() { 26 } else { 0 };
            let bw = label_width(Style::Body, name) + lead + 22;
            let x = if end { w - 22 - bw } else { 22 };
            let b = p.at(x, foot + 6, bw, 34);
            if self.hover == hit {
                panes::glow(&mut self.scene, b, 14);
            }
            let q = p.part(b);
            if let Some(sign) = sign {
                self.scene.sign(sign, q.at(10, 8, 18, 18), text, 255);
            }
            let at = q.at(10 + lead, 1, bw - lead - 18, 34);
            q.start(&mut self.scene, Style::Body, at, name, text);
            self.hit(b, hit);
        }
        if self.power_open {
            self.draw_power(&p);
        }
    }

    /// The apps of the chosen category, twelve to a page.
    fn start_tiles(&mut self, p: &Page) {
        let l = self.lang;
        let mut entries: Vec<_> = self
            .start_apps(self.start_cat)
            .into_iter()
            .map(Hit::StartApp)
            .collect();
        if matches!(self.start_cat, 0 | 2) {
            entries.extend((0..self.user_apps.len()).map(Hit::UserApp));
        }
        let cols = (p.c.w / 100).clamp(2, 4);
        let rows = ((p.c.h - 34) / 108).max(1);
        let count = (cols * rows) as usize;
        let pages = entries.len().div_ceil(count).max(1);
        let page = self.start_page.min(pages - 1);
        let width = (p.c.w - 4 * (cols - 1)) / cols;
        for (n, hit) in entries
            .into_iter()
            .skip(page * count)
            .take(count)
            .enumerate()
        {
            let (col, row) = (n as i32 % cols, n as i32 / cols);
            let b = p.at(col * (width + 4), row * 108, width, 104);
            if self.hover == hit {
                panes::button(&mut self.scene, b, 16, Kind::Ctl, true);
            }
            let (x, y) = (b.x + b.w / 2 - 24, b.y + 14);
            let name = match hit {
                Hit::StartApp(k) => {
                    icon(&mut self.scene, APPS[k].icon, x, y, 48, false);
                    APPS[k].title(l)
                }
                Hit::UserApp(i) => {
                    let app = &self.user_apps[i];
                    match &app.icon {
                        Some(px) => userapps::draw_icon(&mut self.scene, px, x, y, 48),
                        None => icon(&mut self.scene, Icon::App, x, y, 48, false),
                    }
                    app.title(l == Lang::Ar)
                }
                _ => continue,
            };
            let title = fit(Style::Small, name, b.w - 4);
            self.scene
                .label_center(Style::Small, b.x, b.w, b.y + 73, &title, palette().text);
            self.hit(b, hit);
        }
        if pages > 1 {
            let y = p.c.h - 34;
            for (x, sign, next) in [
                (p.c.w / 2 - 34, p.back(), (page + pages - 1) % pages),
                (p.c.w / 2 + 4, p.forward(), (page + 1) % pages),
            ] {
                let b = p.at(x, y, 30, 28);
                let hit = Hit::StartPage(next);
                let hover = self.hover == hit;
                p.button(&mut self.scene, b, Kind::Ctl, Some(sign), "", hover, false);
                self.hit(b, hit);
            }
        }
    }

    /// What the words in the search found.
    fn start_results(&mut self, p: &Page) {
        let mut y = 0;
        if self.start_cat == 3 {
            let b = p.at(0, 0, p.c.w, 44);
            let hover = self.hover == Hit::StartAsk;
            panes::button(&mut self.scene, b, 14, Kind::Warn, hover);
            let q = p.part(b);
            let dot = q.at(12, 14, 16, 16);
            seal(&mut self.scene, dot.x + 8, dot.y + 8, 8, SAFFRON);
            let words = fit(Style::Strong, self.search.text(), p.c.w - 170);
            let text = match p.rtl {
                true => format!("اطلب من الوكيل: \"{words}\""),
                false => format!("Ask the assistant: \"{words}\""),
            };
            let at = q.at(38, 0, p.c.w - 50, 44);
            q.start(&mut self.scene, Style::Body, at, &text, palette().text);
            self.hit(b, Hit::StartAsk);
            y = 52;
        }
        let first = y;
        let want = String::from(self.search.text().trim());
        let found = self.start_matches().into_iter().take(5).map(Hit::StartApp);
        let mut hits: Vec<Hit> = found.collect();
        for (i, a) in self.user_apps.iter().enumerate() {
            if label_like(&a.en, &want) || a.ar.contains(want.as_str()) {
                hits.push(Hit::UserApp(i));
            }
        }
        for hit in hits {
            if y + 46 > p.c.h {
                break;
            }
            let row = p.at(0, y, p.c.w, 46);
            if self.hover == hit {
                panes::button(&mut self.scene, row, 14, Kind::Ctl, true);
            }
            let q = p.part(row);
            let a = q.at(9, 7, 32, 32);
            let name = match hit {
                Hit::StartApp(k) => {
                    icon(&mut self.scene, APPS[k].icon, a.x, a.y, 32, false);
                    APPS[k].title(self.lang)
                }
                Hit::UserApp(i) => {
                    let app = &self.user_apps[i];
                    match &app.icon {
                        Some(px) => userapps::draw_icon(&mut self.scene, px, a.x, a.y, 32),
                        None => icon(&mut self.scene, Icon::App, a.x, a.y, 32, false),
                    }
                    app.title(p.rtl)
                }
                _ => continue,
            };
            let at = q.at(53, 0, p.c.w - 65, 46);
            q.start(&mut self.scene, Style::Body, at, name, palette().text);
            self.hit(row, hit);
            y += 48;
        }
        if y == first {
            let none = p.tr("No matching applications", "لا توجد تطبيقات مطابقة");
            let c = palette().soft;
            self.scene
                .label_center(Style::Body, p.c.x, p.c.w, p.c.y + y + 26, none, c);
        }
    }

    /// The small menu that drops from the power button.
    fn draw_power(&mut self, p: &Page) {
        let mut rows = vec![(Hit::Lock, Sign::Lock, p.tr("Lock", "قفل"))];
        // Logging out needs a login screen: an installed system.
        if self.installed {
            rows.push((Hit::LogOut, Sign::LogOut, p.tr("Log out", "تسجيل الخروج")));
        }
        rows.extend([
            (
                Hit::Restart,
                Sign::Restart,
                p.tr("Restart", "إعادة التشغيل"),
            ),
            (
                Hit::ShutDown,
                Sign::Power,
                p.tr("Shut down", "إيقاف التشغيل"),
            ),
            (
                Hit::TextConsole,
                Sign::Console,
                p.tr("Text console", "الشاشة النصية"),
            ),
        ]);
        let late = self.docs.iter().any(|d| d.changed);
        let n = rows.len() as i32;
        let h = 9 + 46 * n + 15 + 9 + if late { 66 } else { 0 };
        let r = p.at(p.c.w - 63 - 256, 72, 256, h);
        panes::shadow(&mut self.scene, r, 26, look::SHADOW_PANEL);
        panes::draw(&mut self.scene, r, 26, Kind::Menu);
        self.hit(r, Hit::Nothing);
        let q = p.part(r);
        let mut y = 9;
        for (hit, sign, name) in rows {
            if hit == Hit::TextConsole {
                self.scene.shade(q.at(21, y + 7, 214, 1), edge(), 38);
                y += 15;
            }
            let row = q.at(9, y, 238, 46);
            let s = &mut self.scene;
            if self.hover == hit {
                panes::glow(s, row, 17);
            }
            let (st, ink) = match hit {
                Hit::ShutDown => (Style::Strong, error_text()),
                Hit::TextConsole => (Style::Body, palette().soft),
                _ => (Style::Body, palette().text),
            };
            let q = p.part(row);
            // Leaving goes the other way in Arabic.
            let at = q.at(14, 13, 20, 20);
            s.sign(sign, at, ink, 255);
            q.start(s, st, q.at(47, 0, 180, 46), name, ink);
            self.hit(row, hit);
            y += 46;
        }
        if late {
            let b = q.at(11, y + 6, 234, 56);
            panes::draw(&mut self.scene, b, 16, Kind::Warn);
            let q = p.part(b);
            let ink = palette().text;
            self.scene.sign(Sign::Warn, q.at(12, 19, 17, 17), ink, 255);
            let t = p.tr(
                "Text editor: some text is not saved",
                "محرر النصوص: يوجد نص لم يُحفظ",
            );
            q.lines(
                &mut self.scene,
                Style::Small,
                q.at(38, 10, 186, 36),
                18,
                t,
                ink,
            );
        }
    }

    fn start_user_app(&mut self, i: usize) {
        if self
            .user_apps
            .get(i)
            .is_some_and(|a| a.program == userapps::BROWSER)
        {
            if self.browser_load.is_some() {
                return;
            }
            let result = alloc::sync::Arc::new(os::thread::Mutex::new(None));
            let done = result.clone();
            match os::thread::spawn(move || {
                let opened = os::open(userapps::BROWSER, os::o::READ);
                *done.lock() = Some(opened);
            }) {
                Ok(thread) => {
                    self.browser_load = Some(BrowserLoad {
                        user: self.user_uid,
                        thread,
                        result,
                    })
                }
                Err(e) => self.browser_failed(e),
            }
            return;
        }
        self.launch_ready(i);
    }

    fn browser_failed(&mut self, e: os::Errno) {
        os::println!("[desktop] cannot open browser: {}", e);
        self.notice = Some(Notice {
            title: "Sefar Browser".into(),
            text: self
                .t("Could not open the browser.", "تعذّر فتح المتصفح.")
                .into(),
            tab: 12,
            from: None,
            end: os::uptime_ms() + 5000,
        });
    }

    fn finish_browser_load(&mut self) -> bool {
        let Some(job) = &self.browser_load else {
            return false;
        };
        let Some(result) = job.result.lock().take() else {
            return false;
        };
        let job = self.browser_load.take().unwrap();
        let _ = job.thread.join();
        match result {
            Ok(fd) => {
                if job.user == self.user_uid
                    && !self.locked
                    && let Some(i) = self
                        .user_apps
                        .iter()
                        .position(|a| a.program == userapps::BROWSER)
                {
                    self.launch_ready(i);
                }
                let _ = os::close(fd);
            }
            Err(e) => self.browser_failed(e),
        }
        true
    }

    fn launch_ready(&mut self, i: usize) {
        let Some(a) = self.user_apps.get(i).cloned() else {
            return;
        };
        if let Some(tool) = a.tool() {
            return self.open_document(tool, None);
        }
        // An installed app runs as the person, like the terminal.
        let home = os::users::find(&self.user).map(|u| u.home);
        // A live USB without an account has a read-only root. Give Chromium
        // a private temporary profile parent for this desktop session.
        let home = if a.program == userapps::BROWSER && !self.installed && self.user_uid == 0 {
            if self.live_browser_home.is_none() {
                let mut nonce = [0u8; 8];
                os::getrandom(&mut nonce);
                let path = format!("/tmp/browser-{:016x}", u64::from_le_bytes(nonce));
                if let Err(e) = os::mkdir(&path).and_then(|_| os::chmod(&path, 0o700)) {
                    return self.browser_failed(e);
                }
                self.live_browser_home = Some(path);
            }
            self.live_browser_home.clone()
        } else {
            home
        };
        // The browser keeps passwords only with a key; no other program
        // is given one yet.
        let key = (a.program == userapps::BROWSER)
            .then(|| self.vault.as_ref()?.pipe_for(&a.id))
            .flatten();
        let pid = if a.program.starts_with("/disk/apps/") {
            let rights = self.app_rights(&a);
            if self.user_uid != 0 && home.is_none() {
                return;
            }
            let roots = [wayland::SOCKET, libsefar::audio::SOCKET];
            if self.user_uid != 0 && os::spawn_as(Some((self.user_uid, &roots))).is_err() {
                return;
            }
            os::audit(&format!("app started: {}", a.id));
            let pid = os::spawn_limited(&a.program, &a.id, rights | os::cap::FS_WRITE);
            if self.user_uid != 0 {
                let _ = os::spawn_as(None);
            }
            if let Err(e) = pid {
                os::println!("[apps] {}: {}", a.id, e);
            }
            pid.ok()
        } else {
            self.start_as_person(|_| userapps::start(&a, home.as_deref(), key))
        };
        if let Some(fd) = key {
            let _ = os::close(fd);
        }
        let Some(pid) = pid else {
            return;
        };
        // Reaped once it ends, which frees its memory.
        self.zombies.push(pid);
        self.started.push((pid, a.id.clone()));
        if !self.launched.contains(&a.id) {
            self.launched.push(a.id.clone());
        }
    }

    /// The installed app a window belongs to (index in `user_apps`).
    fn user_app_of(&self, wi: usize) -> Option<usize> {
        let App::Wayland(k) = &self.wins.get(wi)?.app else {
            return None;
        };
        let id = self.wl.as_ref()?.window(*k)?.app_id;
        if !self.launched.iter().any(|l| l == id) {
            return None;
        }
        self.user_apps.iter().position(|a| a.id == id)
    }

    /// Installed apps with a window open, each once, by first window.
    fn running_user_apps(&self) -> Vec<usize> {
        let mut v = Vec::new();
        for wi in 0..self.wins.len() {
            if let Some(u) = self.user_app_of(wi)
                && !v.contains(&u)
            {
                v.push(u);
            }
        }
        v
    }

    fn draw_agents(&mut self) {
        let agents = self.agents();
        let l = self.lang;
        let rows = agents.len().clamp(1, 3) as i32;
        let urows = self.undo.len().min(3) as i32;
        let extra = if urows > 0 || !self.undo_msg.is_empty() {
            40 + urows * 44
        } else {
            0
        };
        let (w, h) = (600, 130 + rows * 216 + extra);
        let items = self.dock_items();
        let anchor = items.last().map_or(self.scene.w / 2, |(r, _)| r.x + r.w);
        let x = (anchor - w).clamp(12, self.scene.w - w - 12);
        let bottom = self.scene.h - DOCK_UP - DOCK_H - 14;
        let r = Rect::new(x, bottom - h + self.slide(), w, h);
        self.glass_panel(r);
        let p = Page::new(r, l);
        let (text, soft) = (palette().text, palette().soft);
        let s = &mut self.scene;
        seal(s, p.at(24, 24, 20, 20).x + 10, r.y + 35, 9, SAFFRON);
        let t = tr(l, "Background tasks", "مهام الخلفية");
        p.start(s, Style::Heading, p.at(54, 20, 230, 30), t, text);
        let sub = tr(
            l,
            "Every agent runs in a kernel sandbox",
            "كل وكيل يعمل داخل عزل تفرضه النواة",
        );
        p.end(s, Style::Small, p.at(280, 20, w - 304, 30), sub, soft);
        let mut y = 64;
        let now = os::uptime_ms() / 1000;
        if agents.is_empty() {
            let c = p.at(22, y, w - 44, 160);
            page::card(s, c);
            let q = p.part(c);
            let t = tr(l, "No agent is running.", "لا يعمل أي وكيل الآن.");
            q.start(s, Style::Body, q.at(20, 22, w - 84, 24), t, text);
            let t = tr(
                l,
                "Open the Assistant from the dock, or type a request in Start.",
                "افتح المساعد من الشريط، أو اكتب طلبك في قائمة البداية.",
            );
            q.start(s, Style::Small, q.at(20, 50, w - 84, 20), t, soft);
        }
        for (wi, pid) in agents.into_iter().take(3) {
            let c = p.at(22, y, w - 44, 200);
            let q = p.part(c);
            let wide = c.w - 40;
            let s = &mut self.scene;
            page::card(s, c);
            let at = q.at(18, 16, 28, 28);
            seal(s, at.x + 14, at.y + 14, 13, SAFFRON);
            let name = APPS[self.wins[wi].kind].title(l);
            q.start(s, Style::Strong, q.at(56, 12, 260, 20), name, text);
            let meta = format!("pid {pid}");
            q.start(s, Style::Small, q.at(56, 32, 260, 18), &meta, soft);
            let t = tr(l, "Stop now", "إيقاف فوري");
            let bw = label_width(Style::Strong, t) + 36;
            let stop = q.at(c.w - 14 - bw, 13, bw, 36);
            let hov = self.hover == Hit::AgentStop(pid);
            q.button(s, stop, Kind::Stop, None, t, hov, false);
            // Latest thing it did.
            let tag = format!("pid {pid} ");
            let last = self
                .audit
                .iter()
                .rev()
                .filter(|x| x.contains(&tag))
                .find_map(|x| events::describe(x, l));
            let now_t = match &last {
                Some(e) => format!("{} {}", tr(l, "Latest:", "آخر شيء:"), e.text),
                None => String::from(tr(l, "Waiting for a request", "بانتظار طلب")),
            };
            q.start(s, Style::Body, q.at(20, 60, wide, 22), &now_t, text);
            if let Some(e) = &last {
                let a = events::ago(now, e.secs, l);
                q.start(s, Style::Small, q.at(20, 82, wide, 18), &a, soft);
            }
            // What its sandbox allows (from the kernel's own audit line).
            let caps = events::caps_of(&self.audit, pid).unwrap_or(0);
            let perms = [
                (
                    os::cap::FS_WRITE,
                    tr(l, "Write in its places", "الكتابة في أماكنه"),
                ),
                (os::cap::NET, tr(l, "Network", "الشبكة")),
                (os::cap::SPAWN, tr(l, "Start programs", "تشغيل البرامج")),
                (os::cap::DISPLAY, tr(l, "Screen", "الشاشة")),
            ];
            let mut px = 20;
            for (bit, label) in perms {
                let on = caps & bit != 0;
                let col = if on { success_text() } else { error_text() };
                let lw = label_width(Style::Small, label) + 38;
                if px + lw > c.w - 16 {
                    break;
                }
                let chip = q.at(px, 112, lw, 28);
                s.round_rect(chip, 14, col, 34);
                let i = q.part(chip);
                let sign = if on { Sign::Ok } else { Sign::X };
                s.sign(sign, i.at(10, 7, 14, 14), col, 255);
                i.start(s, Style::Small, i.at(28, 0, lw - 34, 28), label, text);
                px += lw + 8;
            }
            // Session permissions the person gave this agent.
            let mine = self.grants.iter().find(|g| g.0 == pid);
            if let Some((_, secs, scope)) = mine {
                let t = format!(
                    "{} {} · {} {}",
                    tr(l, "Allowed for this session:", "مسموح لهذه الجلسة:"),
                    scope_text(scope, l),
                    secs.div_ceil(60),
                    tr(l, "min left", "د متبقية"),
                );
                let dot = q.at(20, 163, 8, 8);
                s.disc(dot.x + 4, dot.y + 4, 4, SAFFRON, 255);
                let t2 = tr(l, "Revoke", "اسحب الإذن");
                let bw = Page::button_width(false, t2);
                let ink = warning_text();
                let room = c.w - 36 - 20 - bw - 10;
                q.start(s, Style::Small, q.at(36, 152, room, 32), &t, ink);
                let b = q.at(c.w - 16 - bw, 152, bw, 32);
                let hov = self.hover == Hit::Revoke(pid);
                q.button(s, b, Kind::Ctl, None, t2, hov, false);
                self.hit(b, Hit::Revoke(pid));
            } else {
                let t = tr(
                    l,
                    "No permissions given for this session.",
                    "لم تُعطَ أي أذونات لهذه الجلسة.",
                );
                q.start(s, Style::Small, q.at(20, 158, wide, 20), t, soft);
            }
            self.hit(stop, Hit::AgentStop(pid));
            y += 216;
        }
        if extra > 0 {
            self.draw_undo(&p, y.max(64 + 176));
        }
        // Links.
        for (name, hit, end) in [
            (
                tr(l, "Full activity", "كل النشاط"),
                Hit::OpenActivity,
                false,
            ),
            (
                tr(l, "Agent rules in Settings", "قواعد الوكلاء في الإعدادات"),
                Hit::OpenSettings,
                true,
            ),
        ] {
            let bw = label_width(Style::Strong, name) + 8;
            let x = if end { w - 24 - bw } else { 24 };
            let b = p.at(x, h - 46, bw, 30);
            let c = if self.hover == hit { text } else { link_text() };
            p.start(&mut self.scene, Style::Strong, b, name, c);
            self.hit(b, hit);
        }
    }

    /// Agents' changes to files that the person can put back (step 11).
    fn draw_undo(&mut self, p: &Page, y: i32) {
        let l = self.lang;
        let (w, text) = (p.c.w, palette().text);
        let head = if self.undo_msg.is_empty() {
            String::from(tr(
                l,
                "Changes to files you can undo",
                "تغييرات في الملفات يمكنك التراجع عنها",
            ))
        } else {
            self.undo_msg.clone()
        };
        let at = p.at(24, y + 4, w - 48, 20);
        p.start(&mut self.scene, Style::Small, at, &head, palette().soft);
        let mut y = y + 34;
        for (uid, name, n, kept) in self.undo.clone().into_iter().take(3) {
            let more = if kept > 0 {
                let t = tr(l, "changed later, kept", "تغيّرت بعده، ستبقى");
                format!(" ({kept} {t})")
            } else {
                String::new()
            };
            let t = format!(
                "{name} · {n} {}{more}",
                tr(l, "files or folders", "ملفات أو مجلدات")
            );
            let at = p.at(24, y, w - 300, 34);
            p.start(&mut self.scene, Style::Small, at, &t, text);
            let undo = if self.undo_armed == Some(uid) {
                (Kind::Warn, tr(l, "Click to confirm", "اضغط للتأكيد"))
            } else {
                (Kind::Ctl, tr(l, "Undo", "تراجع"))
            };
            let keep = if self.keep_armed == Some(uid) {
                (Kind::Warn, tr(l, "Confirm", "تأكيد"))
            } else {
                (Kind::Ctl, tr(l, "Keep", "أبقِها"))
            };
            for (x, bw, hit, (kind, name)) in [
                (w - 160, 136, Hit::Undo(uid), undo),
                (w - 266, 96, Hit::UndoKeep(uid), keep),
            ] {
                let b = p.at(x, y, bw, 34);
                let hov = self.hover == hit;
                p.button(&mut self.scene, b, kind, None, name, hov, false);
                self.hit(b, hit);
            }
            y += 44;
        }
    }

    fn draw_notifications(&mut self) {
        let w = 380;
        let l = self.lang;
        let h = self.scene.h - TOP_H - DOCK_H - DOCK_UP - 24;
        let r = Rect::new(self.scene.w - w - 12, TOP_H + 10 - self.slide(), w, h);
        self.glass_panel(r);
        let p = Page::new(r, l);
        let (text, soft) = (palette().text, palette().soft);
        let s = &mut self.scene;
        let t = tr(l, "Notifications", "الإشعارات");
        p.start(s, Style::Heading, p.at(22, 16, w - 44, 28), t, text);
        let mut y = 58;
        let now = os::uptime_ms() / 1000;
        let mut evs: Vec<_> = self
            .audit
            .iter()
            .rev()
            .filter_map(|x| events::describe(x, l))
            .take(6)
            .collect();
        // What the apps told, among what the system did.
        evs.extend(self.preferences.told());
        evs.sort_by_key(|e| core::cmp::Reverse(e.secs));
        if evs.is_empty() {
            let t = tr(l, "Nothing new.", "لا جديد.");
            p.start(s, Style::Body, p.at(22, y, w - 44, 24), t, soft);
        }
        for e in evs {
            if y + 70 > h - 112 {
                break;
            }
            let c = p.at(14, y, w - 28, 70);
            if e.kind == events::Kind::Request {
                panes::draw(s, c, look::CARD_RADIUS, Kind::Warn);
            } else {
                page::card(s, c);
            }
            let q = p.part(c);
            let dot = q.at(16, 15, 8, 8);
            s.disc(dot.x + 4, dot.y + 4, 4, e.kind.color(), 255);
            let who = e.who.to_uppercase();
            q.start(s, Style::Small, q.at(32, 10, 160, 18), &who, soft);
            let a = events::ago(now, e.secs, l);
            q.end(s, Style::Small, q.at(190, 10, c.w - 206, 18), &a, soft);
            q.start(s, Style::Body, q.at(16, 34, c.w - 32, 24), &e.text, text);
            y += 78;
        }
        // Quick switches.
        let half = (w - 40) / 2;
        let ai_on = os::stat(apps::NOAI).is_err();
        for (x, hit, on, name, state) in [
            (
                14,
                Hit::NotifLang,
                true,
                tr(l, "Language", "اللغة"),
                if l == Lang::En {
                    "English"
                } else {
                    "العربية"
                },
            ),
            (
                26 + half,
                Hit::NotifAgents,
                ai_on,
                tr(l, "Assistant", "المساعد"),
                if ai_on {
                    tr(l, "on", "يعمل")
                } else {
                    tr(l, "off", "متوقف")
                },
            ),
        ] {
            let c = p.at(x, h - 94, half, 80);
            let kind = if on { Kind::On } else { Kind::Ctl };
            panes::button(&mut self.scene, c, 24, kind, self.hover == hit);
            let ink = if on { WHITE } else { text };
            let q = p.part(c);
            let s = &mut self.scene;
            q.start(s, Style::Strong, q.at(18, 16, half - 36, 22), name, ink);
            q.start(s, Style::Small, q.at(18, 42, half - 36, 20), state, ink);
            self.hit(c, hit);
        }
    }

    fn draw_cursor(&mut self) {
        if self.scr.scale == 1 && self.hw_cursor != Some(false) {
            let (x, y) = self.ahead.shown().unwrap_or((self.mx, self.my));
            let active = os::gfx_cursor(x as u32, y as u32).is_ok();
            self.hw_cursor = Some(active);
            if active {
                return;
            }
        }
        for (dy, row) in CURSOR.iter().enumerate() {
            for (dx, &c) in row.iter().enumerate() {
                let col = match c {
                    b'#' => INK,
                    b'o' => WHITE,
                    _ => continue,
                };
                self.scr.put(self.mx + dx as i32, self.my + dy as i32, col);
            }
        }
        self.cursor_drawn = Some((self.mx, self.my));
    }

    /// Repair the screen under the old cursor, then draw it at the new spot.
    fn move_cursor(&mut self) {
        if let Some((x, y)) = self.cursor_drawn {
            self.scr.present(&self.scene, Rect::new(x, y, 12, 18));
        }
        self.draw_cursor();
    }
}

/// A consent scope such as `write_file:/disk/agents/assistant` in words.
/// Group the kernel's undo list (`UID:NAME STATE PATH` lines) by agent:
/// (uid, name, paths, paths someone else changed later).
fn undo_summary(text: &str) -> Vec<(u32, String, usize, usize)> {
    let mut out: Vec<(u32, String, usize, usize)> = Vec::new();
    for line in text.lines() {
        let mut w = line.splitn(3, ' ');
        let (Some(who), Some(state)) = (w.next(), w.next()) else {
            continue;
        };
        let (uid, name) = who.split_once(':').unwrap_or((who, ""));
        let Ok(uid) = uid.parse::<u32>() else {
            continue;
        };
        let kept = usize::from(state == "kept");
        match out.iter_mut().find(|e| e.0 == uid) {
            Some(e) => {
                e.2 += 1;
                e.3 += kept;
            }
            None => out.push((uid, String::from(name), 1, kept)),
        }
    }
    out
}

/// The kernel's undo report, short: "Put back N; M kept."
fn undo_report(r: &str, l: Lang) -> String {
    let done = r
        .lines()
        .next()
        .and_then(|f| f.strip_prefix("put back "))
        .unwrap_or("0");
    let kept = r.lines().filter(|x| x.starts_with("kept ")).count();
    format!(
        "{} {}; {} {}",
        tr(l, "Put back:", "أُعيد:"),
        done,
        kept,
        tr(
            l,
            "kept (changed later or not possible)",
            "بقي كما هو (تغيّر بعده أو تعذّر)"
        )
    )
}

pub fn scope_text(scope: &str, l: Lang) -> String {
    let (tool, what) = scope.split_once(':').unwrap_or((scope, ""));
    let (en, ar) = match tool {
        "write_file" => ("writing files in", "كتابة الملفات في"),
        "append_file" => ("adding to files in", "الإضافة إلى الملفات في"),
        "delete" => ("deleting files in", "حذف الملفات في"),
        "make_dir" => ("making folders in", "إنشاء المجلدات في"),
        "http_get" => ("fetching pages from", "جلب الصفحات من"),
        "run" => ("running", "تشغيل"),
        // Kernel permits: "write:/path@secs", "net:ip:port@secs".
        "write" => ("writing in", "الكتابة في"),
        "net" => ("connecting to", "الاتصال بـ"),
        _ => return String::from(scope),
    };
    let what = match tool {
        "write" | "net" => what.rsplit_once('@').map_or(what, |w| w.0),
        _ => what,
    };
    format!("{} {}", tr(l, en, ar), what)
}

/// What a request would change, read by the desktop itself: a title and
/// lines marked ' ' (unchanged), '+' (added) or '-' (removed).
/// `path`: the file, when the request's words name it.
fn consent_diff(req: &ConsentRequest, path: &str, l: Lang) -> (String, Vec<(char, String)>) {
    let tool = req.scope.split(':').next().unwrap_or("");
    let path = if path.is_empty() {
        req.text
            .split_whitespace()
            .rev()
            .find(|w| w.starts_with('/'))
            .map(|w| String::from(w.trim_end_matches('.')))
            .unwrap_or_default()
    } else {
        String::from(path)
    };
    let old = if path.is_empty() {
        None
    } else {
        os::users::read_file(&path)
    };
    let new_lines = |t: &str| t.lines().map(String::from).collect::<Vec<_>>();
    match tool {
        "write_file" => match &old {
            Some(o) => (
                format!("{} {}", tr(l, "Changes to", "التغييرات في"), path),
                line_diff(&new_lines(o), &new_lines(&req.detail)),
            ),
            None => (
                format!("{} {}", tr(l, "New file", "ملف جديد"), path),
                new_lines(&req.detail)
                    .into_iter()
                    .map(|x| ('+', x))
                    .collect(),
            ),
        },
        "append_file" => {
            let mut v: Vec<(char, String)> = Vec::new();
            if let Some(o) = &old {
                let ol = new_lines(o);
                for x in ol.iter().skip(ol.len().saturating_sub(2)) {
                    v.push((' ', x.clone()));
                }
            }
            v.extend(new_lines(&req.detail).into_iter().map(|x| ('+', x)));
            (
                format!(
                    "{} {}",
                    tr(l, "Added to the end of", "يُضاف إلى نهاية"),
                    path
                ),
                v,
            )
        }
        "delete" => match &old {
            Some(o) => (
                format!("{} {}", tr(l, "Will be deleted:", "سيُحذف:"), path),
                new_lines(o).into_iter().map(|x| ('-', x)).collect(),
            ),
            None => (String::new(), Vec::new()),
        },
        _ if !req.detail.is_empty() => (
            String::from(tr(l, "Details from the program", "تفاصيل من البرنامج")),
            new_lines(&req.detail)
                .into_iter()
                .map(|x| (' ', x))
                .collect(),
        ),
        _ => (String::new(), Vec::new()),
    }
}

/// Line diff (longest common subsequence), for up to 60 lines each.
fn line_diff(a: &[String], b: &[String]) -> Vec<(char, String)> {
    let (a, b) = (&a[..a.len().min(60)], &b[..b.len().min(60)]);
    let (n, m) = (a.len(), b.len());
    let mut t = vec![vec![0u16; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            t[i][j] = if a[i] == b[j] {
                t[i + 1][j + 1] + 1
            } else {
                t[i + 1][j].max(t[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while i < n || j < m {
        if i < n && j < m && a[i] == b[j] {
            out.push((' ', a[i].clone()));
            i += 1;
            j += 1;
        } else if i < n && (j == m || t[i + 1][j] >= t[i][j + 1]) {
            // Removed lines first, then the added ones.
            out.push(('-', a[i].clone()));
            i += 1;
        } else {
            out.push(('+', b[j].clone()));
            j += 1;
        }
    }
    out
}

fn label_like(name: &str, q: &str) -> bool {
    let n = name.to_ascii_lowercase();
    let q = q.to_ascii_lowercase();
    n.starts_with(&q) || n.split(' ').any(|w| w.starts_with(&q))
}

/// One of a window's three buttons at `cx`, `cy`, as the mock-ups draw
/// them: a square with rounded corners, always in its colour, with its
/// sign. 0 close: red, a cross. 1 minimize: yellow, a dash. 2 maximize:
/// teal, two arrows pointing out (pointing in when the window is maximised:
/// it gives the window back its size). Lighter under the
/// pointer, fainter in a window that is not in front. The colours are the
/// look file's constants: never the accent.
/// A program's icon beside its name; an agent's in the open saffron ring of
/// the consent sheet.
fn title_icon(s: &mut Canvas, own: Option<&[u8]>, art: Icon, x: i32, y: i32, agent: bool) {
    match own {
        Some(px) => userapps::draw_icon(s, px, x, y, frame::ICON),
        None => icon(s, art, x, y, frame::ICON, false),
    }
    if agent {
        let h = frame::ICON / 2;
        s.ring(x + h, y + h, h + 7, 2, SAFFRON, 255, |dx, dy| {
            dx > 3 && dy < -3 && dx - 6 < -dy && -dy < dx + 10
        });
    }
}

fn window_button(
    s: &mut Canvas,
    k: usize,
    cx: i32,
    cy: i32,
    hover: bool,
    bright: bool,
    maxed: bool,
) {
    let h = frame::BUTTON_HALF;
    let r = Rect::new(cx - h, cy - h, 2 * h, 2 * h);
    let g = if hover {
        let base = [look::CLOSE, look::MINIMIZE, look::MAXIMIZE][k.min(2)];
        panes::halo(s, r, 7, 5, base, 70);
        panes::draw(
            s,
            r,
            7,
            [Kind::Close, Kind::Minimize, Kind::Maximize][k.min(2)],
        );
        0x10161F
    } else {
        panes::draw(s, r, 7, Kind::Press);
        if bright {
            palette().text
        } else {
            palette().muted
        }
    };
    let sign = match k {
        0 => Sign::Close,
        1 => Sign::Min,
        _ if maxed => Sign::Unmax,
        _ => Sign::Max,
    };
    s.sign(sign, Rect::new(cx - 6, cy - 6, 12, 12), g, 255);
}

/// The days (from Sunday) and months, for the top bar and the desktop's
/// clock.
pub const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
pub const DAYS_AR: [&str; 7] = [
    "الأحد",
    "الإثنين",
    "الثلاثاء",
    "الأربعاء",
    "الخميس",
    "الجمعة",
    "السبت",
];
pub const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
pub const MONTHS_AR: [&str; 12] = [
    "يناير",
    "فبراير",
    "مارس",
    "أبريل",
    "مايو",
    "يونيو",
    "يوليو",
    "أغسطس",
    "سبتمبر",
    "أكتوبر",
    "نوفمبر",
    "ديسمبر",
];

/// Day of the week (0 = Sunday) by Sakamoto's method.
pub fn weekday(y: i64, m: u32, d: u32) -> usize {
    const T: [i64; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if m < 3 { y - 1 } else { y };
    (y + y / 4 - y / 100 + y / 400 + T[(m as usize).clamp(1, 12) - 1] + d as i64).rem_euclid(7)
        as usize
}

/// Split `text` into lines no wider than `max` pixels.
pub fn wrap(st: Style, text: &str, max: i32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    for word in text.split(' ') {
        let candidate = if cur.is_empty() {
            word.into()
        } else {
            format!("{} {}", cur, word)
        };
        if label_width(st, &candidate) > max && !cur.is_empty() {
            lines.push(core::mem::take(&mut cur));
            cur = word.into();
        } else {
            cur = candidate;
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}
