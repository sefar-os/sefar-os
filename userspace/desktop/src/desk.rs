// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The icons on the desktop: the system's programs and installed apps.
//! Taking one off, here or by its menu, never removes the app.

use crate::*;

const ICONS_CFG: &str = "/disk/desktop-icons.cfg";
/// The grid: cells of this size from (GRID_X, GRID_Y).
const CELL_W: i32 = 104;
const CELL_H: i32 = 110;
const GRID_X: i32 = 14;
const GRID_Y: i32 = TOP_H + 16;
/// The size of an icon with its name.
const ICON: (i32, i32) = (96, 100);

/// What an icon opens.
#[derive(Clone, PartialEq, Eq)]
pub enum What {
    /// An index in `APPS`.
    App(usize),
    /// An installed app, by its id: the list of them changes.
    User(String),
}

#[derive(Clone)]
pub struct DeskIcon {
    pub what: What,
    pub x: i32,
    pub y: i32,
}

#[derive(Default)]
pub struct Desk {
    pub icons: Vec<DeskIcon>,
    /// The one selected, and when it was clicked.
    pub sel: Option<(usize, u64)>,
    /// The one being dragged: (which, grab offset x, y, moved yet).
    pub drag: Option<(usize, i32, i32, bool)>,
    /// Where it was before (it goes back if its new cell is taken).
    from: (i32, i32),
    /// A row of Start is pressed: what, and where. Moved, it becomes an
    /// icon; let go, it opens.
    pub press: Option<(What, i32, i32)>,
}

/// The icons from the saved file ("app x y" lines; an installed app by its
/// id), or the defaults.
pub fn load() -> Desk {
    let text = os::users::read_file(ICONS_CFG).unwrap_or_default();
    let mut icons: Vec<DeskIcon> = Vec::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        let [name, x, y] = f[..] else { continue };
        let (Ok(x), Ok(y)) = (x.parse(), y.parse()) else {
            continue;
        };
        let what = match name.parse::<usize>() {
            Ok(k) if k < APPS.len() => What::App(k),
            Err(_) if sefar_manifest::valid_id(name) => What::User(name.into()),
            _ => continue,
        };
        if !icons.iter().any(|i| i.what == what) {
            icons.push(DeskIcon { what, x, y });
        }
    }
    if text.is_empty() {
        for (n, k) in [A_FILES, A_BROWSER, A_SETTINGS].into_iter().enumerate() {
            icons.push(DeskIcon {
                what: What::App(k),
                x: GRID_X,
                y: GRID_Y + n as i32 * CELL_H,
            });
        }
    }
    Desk {
        icons,
        ..Desk::default()
    }
}

impl Desk {
    fn save(&self) {
        let mut text = String::new();
        for i in &self.icons {
            let (x, y) = (i.x, i.y);
            text.push_str(&match &i.what {
                What::App(k) => format!("{k} {x} {y}\n"),
                What::User(id) => format!("{id} {x} {y}\n"),
            });
        }
        let _ = os::users::write_file(ICONS_CFG, &text);
    }

    pub fn find(&self, what: &What) -> Option<usize> {
        self.icons.iter().position(|i| i.what == *what)
    }

    fn at(&self, x: i32, y: i32) -> Option<usize> {
        self.icons.iter().position(|i| (i.x, i.y) == (x, y))
    }

    /// The first free cell of the grid, top to bottom, then the next column.
    fn free_cell(&self, h: i32) -> (i32, i32) {
        let rows = ((h - GRID_Y - 190) / CELL_H + 1).max(1);
        (0..200)
            .map(|n| (GRID_X + n / rows * CELL_W, GRID_Y + n % rows * CELL_H))
            .find(|&(x, y)| self.at(x, y).is_none())
            .unwrap_or((GRID_X, GRID_Y))
    }

    pub fn add(&mut self, what: What, h: i32) -> usize {
        if let Some(n) = self.find(&what) {
            return n;
        }
        let (x, y) = self.free_cell(h);
        self.icons.push(DeskIcon { what, x, y });
        self.save();
        self.icons.len() - 1
    }

    pub fn remove(&mut self, n: usize) {
        if n < self.icons.len() {
            self.icons.remove(n);
            self.save();
        }
        self.sel = None;
        self.drag = None;
    }
}

impl Ui {
    /// What a click on this would open, if it can be put on the desktop.
    pub fn what_of(&self, h: Hit) -> Option<What> {
        match h {
            Hit::DeskIcon(n) => self.desk.icons.get(n).map(|i| i.what.clone()),
            Hit::StartApp(k) | Hit::DockApp(k) => Some(What::App(k)),
            // The browser is one of `APPS` too: one icon, not two.
            Hit::UserApp(u) | Hit::DockUser(u) if self.browser_index() == Some(u) => {
                Some(What::App(A_BROWSER))
            }
            Hit::UserApp(u) | Hit::DockUser(u) => {
                self.user_apps.get(u).map(|a| What::User(a.id.clone()))
            }
            _ => None,
        }
    }

    pub fn user_app(&self, id: &str) -> Option<usize> {
        self.user_apps.iter().position(|a| a.id == id)
    }

    /// Open it, or bring forward the window it has.
    pub fn open_what(&mut self, what: &What) {
        let u = match what {
            What::App(k) => return self.open_app(*k),
            What::User(id) => self.user_app(id),
        };
        self.panel = Panel::None;
        let Some(u) = u else { return };
        match (0..self.wins.len()).rfind(|&i| self.user_app_of(i) == Some(u)) {
            Some(i) => {
                self.wins[i].minimized = false;
                self.raise(i);
            }
            None => self.start_user_app(u),
        }
    }

    /// Read the installed apps again; the icons of removed ones go.
    pub fn load_user_apps(&mut self) {
        self.user_apps = userapps::load();
        let have = &self.user_apps;
        let before = self.desk.icons.len();
        self.desk.icons.retain(|i| match &i.what {
            What::App(_) => true,
            What::User(id) => have.iter().any(|a| a.id == *id),
        });
        if self.desk.icons.len() != before {
            self.desk.sel = None;
            self.desk.drag = None;
            self.desk.save();
        }
    }

    /// Once a second: was an app with an icon here removed?
    pub fn desk_tick(&mut self) -> bool {
        let gone = self.desk.icons.iter().any(|i| match &i.what {
            What::App(_) => false,
            What::User(id) => self
                .user_app(id)
                .is_none_or(|u| os::stat(&self.user_apps[u].program).is_err()),
        });
        if gone {
            self.menu = None;
            self.menu_top = None;
            self.load_user_apps();
        }
        gone
    }

    /// Begin to drag, from Start, what may be put on the desktop.
    pub fn start_press(&mut self, h: Hit) -> bool {
        if !self.look.icons || !matches!(h, Hit::StartApp(_) | Hit::UserApp(_)) {
            return false;
        }
        self.desk.press = self.what_of(h).map(|w| (w, self.mx, self.my));
        self.desk.press.is_some()
    }

    /// The mouse, while a row of Start is pressed.
    pub fn start_drag(&mut self) -> Option<bool> {
        let (what, x, y) = self.desk.press.clone()?;
        if self.buttons & 1 == 0 {
            self.desk.press = None;
            return self.click(x, y);
        }
        if (self.mx - x).abs() <= 6 && (self.my - y).abs() <= 6 {
            return Some(false);
        }
        self.desk.press = None;
        self.panel = Panel::None;
        self.search.clear();
        let n = self.desk.add(what, self.scene.h);
        let i = &mut self.desk.icons[n];
        // Dropped on a cell that is taken, it goes to its own.
        self.desk.from = (i.x, i.y);
        (i.x, i.y) = (self.mx - ICON.0 / 2, self.my - ICON.1 / 2);
        self.desk.drag = Some((n, ICON.0 / 2, ICON.1 / 2, true));
        Some(true)
    }

    /// Follow the pointer with a dragged icon; on release, put it in the
    /// nearest free grid cell (or treat it as a click if it did not move).
    pub fn desk_drag_move(&mut self, released: bool) -> bool {
        let Some((n, ox, oy, moved)) = self.desk.drag else {
            return false;
        };
        let Some((old_x, old_y)) = self.desk.icons.get(n).map(|i| (i.x, i.y)) else {
            self.desk.drag = None;
            return false;
        };
        let (nx, ny) = (self.mx - ox, self.my - oy);
        let was = moved;
        let moved = moved || (nx - old_x).abs() > 4 || (ny - old_y).abs() > 4;
        if released {
            self.desk.drag = None;
            if !moved {
                return self.click(self.mx, self.my).unwrap_or(true);
            }
            let (w, h) = (self.scene.w, self.scene.h);
            let col = ((nx - GRID_X + CELL_W / 2) / CELL_W).clamp(0, (w - GRID_X - 96) / CELL_W);
            let row = ((ny - GRID_Y + CELL_H / 2) / CELL_H)
                .clamp(0, ((h - GRID_Y - 190) / CELL_H).max(0));
            let cell = (GRID_X + col * CELL_W, GRID_Y + row * CELL_H);
            let taken = self.desk.at(cell.0, cell.1).is_some_and(|k| k != n);
            let to = if taken { self.desk.from } else { cell };
            (self.desk.icons[n].x, self.desk.icons[n].y) = to;
            self.desk.save();
            return true;
        }
        if !moved {
            return false;
        }
        if !was {
            self.desk.from = (old_x, old_y);
        }
        self.desk.drag = Some((n, ox, oy, true));
        for (x, y) in [(old_x, old_y), (nx, ny)] {
            self.invalidate(Rect::new(x, y, ICON.0, ICON.1).grow(14));
        }
        (self.desk.icons[n].x, self.desk.icons[n].y) = (nx, ny);
        false
    }

    /// The icons that lie on the desktop, or the one held above it all.
    pub fn draw_desk_icons(&mut self, held: bool) {
        if !self.look.icons {
            return;
        }
        let drag = self.desk.drag.filter(|d| d.3).map(|d| d.0);
        for n in 0..self.desk.icons.len() {
            if (drag == Some(n)) == held {
                self.draw_desk_icon(n);
            }
        }
    }

    fn draw_desk_icon(&mut self, n: usize) {
        let DeskIcon { what, x, y } = self.desk.icons[n].clone();
        let c = Rect::new(x, y, ICON.0, ICON.1);
        let user = match &what {
            What::App(A_BROWSER) if self.browser_index().is_none() => return,
            What::App(_) => None,
            What::User(id) => match self.user_app(id) {
                Some(u) => Some(u),
                None => return,
            },
        };
        let hov = self.hover == Hit::DeskIcon(n);
        if self.desk.sel.is_some_and(|(j, _)| j == n) {
            panes::chosen(&mut self.scene, c, 17);
        } else if hov {
            panes::hovered(&mut self.scene, c, 17);
        }
        let ar = self.lang == Lang::Ar;
        let (art, name) = match (&what, user) {
            (What::App(k), _) => (APPS[*k].icon, APPS[*k].title(self.lang)),
            (_, Some(u)) => (Icon::App, self.user_apps[u].title(ar)),
            _ => return,
        };
        match user.and_then(|u| self.user_apps[u].icon.as_ref()) {
            Some(px) => userapps::draw_icon(&mut self.scene, px, c.x + 20, c.y + 8, 56),
            None => icon(&mut self.scene, art, c.x + 20, c.y + 8, 56, hov),
        }
        let name = fit(Style::Body, name, c.w + 24);
        let light = access::light_background(self.look);
        if !light {
            self.scene
                .label_center(Style::Body, c.x - 11, c.w + 24, c.y + 73, &name, INK);
        }
        let ink = if light { palette().text } else { WHITE };
        self.scene
            .label_center(Style::Body, c.x - 12, c.w + 24, c.y + 72, &name, ink);
        self.hit(c, Hit::DeskIcon(n));
    }
}
