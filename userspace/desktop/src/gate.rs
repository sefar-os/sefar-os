// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The gate before the desktop on an installed system: first-run account
//! setup when there is no account yet, otherwise the login screen.
//!
//! From the USB drive or ISO there is no gate (the desktop opens as today).
//! While the gate is up the desktop counts as locked, so nothing else on the
//! screen takes clicks or keys. Passwords are checked here against
//! /disk/shadow (PBKDF2), never passed to another program.

use crate::Ui;
use crate::theme::Lang;
use alloc::string::String;
use alloc::vec::Vec;

use libsefar::{self as os, users};

const MIN_PASSWORD: usize = 4;

pub enum Mode {
    /// First run: make the first account (an administrator; root gets the
    /// same password).
    Setup,
    /// Log in: pick a user (or "Other user…" to type a name, root too).
    Login,
}

pub struct Gate {
    pub mode: Mode,
    /// Setup: name, password, again. Login: name (other user), password.
    pub fields: [String; 3],
    pub focus: usize,
    /// Login: the people with accounts (not root), and the one picked.
    pub users: Vec<String>,
    pub sel: usize,
    pub avatars: Vec<usize>,
    /// Login: typing a user name instead of picking one.
    pub other: bool,
    pub error: Option<(&'static str, &'static str)>,
}

impl Gate {
    /// The gate for an installed system: setup if nobody has an account,
    /// otherwise login. None: no gate (not installed).
    pub fn for_boot(installed: bool) -> Option<Gate> {
        if !installed {
            return None;
        }
        let people: Vec<String> = users::users()
            .into_iter()
            .filter(|u| u.uid >= 1000)
            .map(|u| u.name)
            .collect();
        // A list that is there but names nobody is no first start: the setup
        // makes an administrator without asking for a password.
        let mode = if people.is_empty() && !users::is_kept(users::PASSWD) {
            Mode::Setup
        } else {
            Mode::Login
        };
        Some(Gate {
            other: people.is_empty(),
            mode,
            fields: Default::default(),
            focus: if people.is_empty() { 0 } else { 1 },
            avatars: people
                .iter()
                .map(|name| crate::access::avatar_for(name))
                .collect(),
            users: people,
            sel: 0,
            error: None,
        })
    }

    fn shown_fields(&self) -> &'static [usize] {
        match self.mode {
            Mode::Setup => &[0, 1, 2],
            Mode::Login if self.other => &[0, 1],
            Mode::Login => &[1],
        }
    }
}

/// Hit codes inside the gate (`Hit::Gate(code)`).
pub const FIELD: u32 = 0; // + field index
pub const SUBMIT: u32 = 10;
pub const OTHER: u32 = 11;
pub const LANG_EN: u32 = 12;
pub const LANG_AR: u32 = 13;
pub const USER: u32 = 100; // + index in `users`

impl Ui {
    pub fn gate_click(&mut self, code: u32) {
        let Some(g) = self.gate.as_mut() else {
            return;
        };
        match code {
            SUBMIT => self.gate_submit(),
            OTHER => {
                g.other = true;
                g.focus = 0;
                g.fields = Default::default();
                g.error = None;
            }
            LANG_EN | LANG_AR => {
                self.lang = if code == LANG_AR { Lang::Ar } else { Lang::En };
                self.save_language();
            }
            c if c >= USER => {
                g.sel = (c - USER) as usize;
                g.other = false;
                g.focus = 1;
                g.fields = Default::default();
                g.error = None;
            }
            c if c < 3 => g.focus = c as usize,
            _ => {}
        }
    }

    pub fn gate_key(&mut self, b: i32, ch: Option<char>) {
        use libsefar::key;
        let Some(g) = self.gate.as_mut() else {
            return;
        };
        let shown = g.shown_fields();
        match b {
            key::ENTER => {
                // Enter goes to the next empty field, then submits.
                match shown.iter().position(|&i| i > g.focus) {
                    Some(n) if g.fields[shown[n]].is_empty() => g.focus = shown[n],
                    _ => self.gate_submit(),
                }
            }
            key::TAB => {
                let at = shown.iter().position(|&i| i == g.focus).unwrap_or(0);
                g.focus = shown[(at + 1) % shown.len()];
            }
            key::BACKSPACE => {
                g.fields[g.focus].pop();
            }
            key::ESCAPE => g.fields[g.focus].clear(),
            _ => {
                if let Some(c) = ch.filter(|c| !c.is_control()) {
                    let f = &mut g.fields[g.focus];
                    // A user name is lower-case letters, digits and _.
                    if g.focus == 0 {
                        let c = c.to_ascii_lowercase();
                        if f.len() < 32
                            && (c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
                        {
                            f.push(c);
                        }
                    } else if f.len() < 128 {
                        f.push(c);
                    }
                }
            }
        }
    }

    fn gate_submit(&mut self) {
        self.access.reveal = [false; 3];
        let Some(g) = self.gate.as_mut() else {
            return;
        };
        match g.mode {
            Mode::Setup => {
                let [name, a, b] = g.fields.clone();
                let err = if !users::valid_name(&name) {
                    Some((
                        "Choose a user name: a-z, 0-9, _",
                        "اختر اسم مستخدم: a-z و0-9 و_",
                    ))
                } else if name == "root" {
                    Some(("That name is taken", "هذا الاسم محجوز"))
                } else if a.chars().count() < MIN_PASSWORD {
                    Some((
                        "The password needs at least 4 characters",
                        "كلمة المرور 4 أحرف على الأقل",
                    ))
                } else if a != b {
                    Some(("The passwords differ", "كلمتا المرور مختلفتان"))
                } else {
                    None
                };
                if err.is_some() {
                    g.error = err;
                    return;
                }
                match create_first_account(&name, &a) {
                    Ok(()) => {
                        crate::access::save_avatar(&name, self.access.avatar);
                        self.vault = crate::vault::Vault::unlock(&name, &a);
                        self.enter_session(&name);
                    }
                    Err(e) => {
                        os::eprintln!("desktop: first run: {}", e);
                        if let Some(g) = self.gate.as_mut() {
                            g.error = Some(("Could not save the account", "تعذّر حفظ الحساب"));
                        }
                    }
                }
            }
            Mode::Login => {
                let name = if g.other {
                    g.fields[0].clone()
                } else {
                    g.users.get(g.sel).cloned().unwrap_or_default()
                };
                let password = core::mem::take(&mut g.fields[1]);
                let known = users::users().iter().any(|u| u.name == name);
                // A user without a password cannot log in here (set one
                // with `passwd NAME` on the text console).
                let entry = users::shadow().into_iter().find(|h| h.name == name);
                if let Some(h) = entry.filter(|h| known && h.verify(&password)) {
                    os::audit(&alloc::format!("login {} (desktop)", name));
                    users::upgrade_hash(&h, &password);
                    self.vault = crate::vault::Vault::unlock(&name, &password);
                    self.enter_session(&name);
                } else {
                    os::audit(&alloc::format!("login failed for {:?} (desktop)", name));
                    os::sleep_ms(2000); // slow down guessing
                    if let Some(g) = self.gate.as_mut() {
                        g.error = Some((
                            "Wrong user name or password",
                            "اسم المستخدم أو كلمة المرور غير صحيحة",
                        ));
                        g.focus = 1;
                    }
                }
            }
        }
    }

    /// Past the gate: the desktop is this person's.
    pub fn enter_session(&mut self, name: &str) {
        self.access = Default::default();
        self.access.avatar = crate::access::avatar_for(name);
        self.gate = None;
        self.locked = false;
        self.lock_error = false;
        self.user = String::from(name);
        self.user_uid = users::find(name).map_or(0, |u| u.uid);
        make_home(name);
        crate::files::set_person(Some(name));
        // Their programs (apps, Firefox) draw through the Wayland socket.
        let _ = os::chown(crate::wayland::SOCKET, self.user_uid);
        // Their Desktop, Documents… folders, made as them (so theirs).
        self.as_person();
        crate::files::make_folders();
        self.as_system();
        self.restore_photo();
        self.open_session_windows();
    }

    /// Log out: close this person's windows and show the login screen.
    pub fn log_out(&mut self) {
        self.clear_photo();
        self.forget_storage();
        self.preferences.reset();
        os::audit(&alloc::format!("logout {} (desktop)", self.user));
        self.close_all_windows();
        self.users_pg = crate::users_page::Page::default();
        self.user_uid = 0;
        self.vault = None;
        crate::files::set_person(None);
        // What this person copied is not the next one's.
        crate::files::forget_copied();
        crate::thumbs::forget();
        if let Some(wl) = &mut self.wl {
            wl.set_clipboard(None);
        }
        let _ = os::chown(crate::wayland::SOCKET, 0);
        self.panel = crate::Panel::None;
        self.menu = None;
        self.menu_top = None;
        self.access = Default::default();
        self.gate = Gate::for_boot(true);
        self.locked = true;
    }
}

/// The first account: password (also root's), administrator, user. The user
/// last: until then the setup is shown again if the power goes.
fn create_first_account(name: &str, password: &str) -> Result<(), &'static str> {
    users::may_add(name)?;
    let both = [name, "root"].map(|who| users::make_hash(who, password));
    users::save_hashes(&both).map_err(|_| "cannot write /disk/shadow")?;
    users::save_accounts(users::ADMINS, &alloc::format!("{name}\n"))
        .map_err(|_| "cannot write /disk/admins")?;
    users::add_user(name)?;
    os::audit(&alloc::format!(
        "first run: account {} created (administrator; root has the same password)",
        name
    ));
    Ok(())
}

/// The person's home: theirs and private (rwx------), as `login` makes it.
pub(crate) fn make_home(name: &str) {
    if let Some(u) = users::find(name) {
        users::make_home(&u);
    }
}
