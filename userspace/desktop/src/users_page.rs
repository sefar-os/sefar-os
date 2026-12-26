// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Settings > Users (installed systems): the accounts of this computer.
//!
//! Everyone sees the list. Changing it needs an administrator's password,
//! typed on this page ("Unlock", as on macOS): the person's own if they are
//! an administrator, otherwise an administrator's name. Checked here against
//! /disk/shadow (PBKDF2), never passed to another program. A wrong password
//! waits 2 s and is audited. The page locks again when the window closes or
//! the person logs out.
//!
//! Unlocked, it can add an account (optionally an administrator), change a
//! password, make or unmake an administrator, and delete an account
//! (keeping or deleting its home). It never removes the last administrator,
//! and nobody deletes their own account here. Root is shown, not changed.

use crate::page::{self, Page as Sheet};
use crate::panes::{self, Kind};
use crate::theme::*;
use crate::{Hit, Ui};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use gui::{Canvas, Rect, Sign, Style, rgb};
use libsefar::{self as os, key, users};

pub const C_BASE: u32 = 6000;
const C_UNLOCK: u32 = 6000;
const C_ADD: u32 = 6001;
const C_NEW_ADMIN: u32 = 6002;
const C_SAVE_PW: u32 = 6003;
const C_CANCEL: u32 = 6004;
pub const C_LOCK: u32 = 6005;
const C_FIELD: u32 = 6010;
const C_ACT_ADMIN: u32 = 6020;
const C_ACT_PW: u32 = 6021;
const C_ACT_DEL: u32 = 6022;
const C_ROW: u32 = 6100;
const C_DEL_KEEP: u32 = 6400;
const C_DEL_HOME: u32 = 6401;
pub const C_END: u32 = 6500;

/// Fields: 0 administrator name, 1 its password (locked); 2 new name,
/// 3 new password (unlocked).
#[derive(Default)]
pub struct Page {
    /// The administrator who unlocked the page.
    pub unlocked: Option<String>,
    pub fields: [String; 4],
    pub focus: u8,
    pub new_admin: bool,
    /// Setting a new password for this account (field 3).
    pub pw_for: Option<String>,
    /// Asking whether to delete this account's home too.
    pub del: Option<String>,
    pub note: String,
    pub error: bool,
    /// The name field was clicked (otherwise an administrator's typing
    /// goes to the password: the name is theirs).
    pub name_chosen: bool,
    /// The account chosen in the list (its actions are shown); none: the
    /// "add an account" form.
    pub sel: Option<String>,
}

/// The accounts shown: root first, then the people (uid 1000 and up).
fn accounts() -> Vec<users::User> {
    let mut v: Vec<users::User> = users::users()
        .into_iter()
        .filter(|u| u.uid >= 1000)
        .collect();
    v.sort_by_key(|u| u.uid);
    v
}

fn admins_count() -> usize {
    accounts()
        .iter()
        .filter(|u| users::is_admin(&u.name))
        .count()
}

fn set_admin(name: &str, on: bool) -> os::Result<()> {
    if on {
        return users::add_admin(name);
    }
    let text: String = users::read_file(users::ADMINS)
        .unwrap_or_default()
        .lines()
        .filter(|l| l.trim() != name && !l.trim().is_empty())
        .map(|l| format!("{}\n", l.trim()))
        .collect();
    users::write_file(users::ADMINS, &text)
}

fn remove_account(name: &str, home: bool) -> Result<(), &'static str> {
    let Some(u) = users::find(name) else {
        return Err("no such account");
    };
    let _ = set_admin(name, false);
    let rest: String = users::users()
        .iter()
        .filter(|x| x.name != name)
        .map(|x| format!("{}:{}:{}\n", x.name, x.uid, x.home))
        .collect();
    users::write_file(users::PASSWD, &rest).map_err(|_| "cannot write /disk/passwd")?;
    let shadow: String = users::shadow()
        .iter()
        .filter(|h| h.name != name)
        .map(users::Hash::line)
        .collect();
    users::write_file(users::SHADOW, &shadow).map_err(|_| "cannot write /disk/shadow")?;
    if users::valid_name(name) {
        let _ = os::unlink(&format!("/disk/.avatar-{}", name));
        crate::vault::forget(name);
    }
    if home && users::is_own_home(&u.home) {
        let _ = crate::files::remove_all(&u.home, true);
    }
    Ok(())
}

impl Ui {
    fn users_settings_open(&self) -> bool {
        self.focused().is_some_and(|i| match self.wins[i].app {
            crate::apps::App::Settings { tab: 5, .. } => true,
            // The same lock, on another page.
            crate::apps::App::Settings { .. } => self.settings_asking(),
            _ => false,
        })
    }

    /// Typing on the Users page (true when it took the key).
    pub fn users_key(&mut self, b: i32, ch: Option<char>) -> bool {
        if !self.users_settings_open() {
            return false;
        }
        let p = &mut self.users_pg;
        let fields: &[u8] = if p.unlocked.is_none() {
            &[0, 1]
        } else if p.pw_for.is_some() {
            &[3]
        } else {
            &[2, 3]
        };
        if !fields.contains(&p.focus) {
            p.focus = fields[0];
        }
        if p.unlocked.is_none() && p.focus == 0 && !p.name_chosen && users::is_admin(&self.user) {
            p.focus = 1;
        }
        match b {
            key::TAB => {
                let i = fields.iter().position(|&f| f == p.focus).unwrap_or(0);
                p.focus = fields[(i + 1) % fields.len()];
            }
            key::BACKSPACE => {
                p.fields[p.focus as usize].pop();
            }
            key::ENTER => {
                let code = if p.unlocked.is_none() {
                    C_UNLOCK
                } else if p.pw_for.is_some() {
                    C_SAVE_PW
                } else {
                    C_ADD
                };
                self.users_click(code);
            }
            _ => match ch.filter(|c| !c.is_control()) {
                Some(c) if p.fields[p.focus as usize].len() < 128 => {
                    p.fields[p.focus as usize].push(c)
                }
                _ => return false,
            },
        }
        true
    }

    pub fn users_click(&mut self, code: u32) {
        let l = self.lang;
        let me = self.user.clone();
        let list = accounts();
        let p = &mut self.users_pg;
        p.error = false;
        match code {
            _ if (C_FIELD..C_FIELD + 4).contains(&code) => {
                p.focus = (code - C_FIELD) as u8;
                p.name_chosen |= p.focus == 0;
            }
            C_UNLOCK => {
                let name = if p.fields[0].is_empty() {
                    me.clone()
                } else {
                    p.fields[0].clone()
                };
                let pass = core::mem::take(&mut p.fields[1]);
                let ok = users::is_admin(&name)
                    && users::shadow()
                        .iter()
                        .find(|h| h.name == name)
                        .is_some_and(|h| h.verify(&pass));
                if ok {
                    os::audit(&format!("users page unlocked by administrator {}", name));
                    p.unlocked = Some(name);
                    p.focus = 2;
                    p.note.clear();
                    self.settings_unlocked();
                } else {
                    os::audit(&format!(
                        "users page: wrong administrator password ({:?})",
                        name
                    ));
                    os::sleep_ms(2000);
                    p.error = true;
                    p.note = tr(
                        l,
                        "Wrong administrator name or password.",
                        "اسم المدير أو كلمة المرور غير صحيحة.",
                    )
                    .into();
                }
            }
            _ if p.unlocked.is_none() => {}
            C_LOCK => {
                *p = Page::default();
            }
            C_NEW_ADMIN => p.new_admin = !p.new_admin,
            C_CANCEL => {
                p.pw_for = None;
                p.del = None;
                p.fields[3].clear();
            }
            C_ADD => {
                let name = String::from(p.fields[2].trim());
                let pass = p.fields[3].clone();
                if pass.len() < 4 {
                    p.error = true;
                    p.note = tr(
                        l,
                        "The password needs at least 4 characters.",
                        "كلمة المرور 4 أحرف على الأقل.",
                    )
                    .into();
                    return;
                }
                match users::add_user(&name) {
                    Ok(_) => {
                        let mut sh = users::shadow();
                        let _ = users::save_hash(&mut sh, users::make_hash(&name, &pass));
                        if p.new_admin {
                            let _ = users::add_admin(&name);
                        }
                        crate::gate::make_home(&name);
                        os::audit(&format!(
                            "account {} added by {}{}",
                            name,
                            p.unlocked.as_deref().unwrap_or("?"),
                            if p.new_admin { " (administrator)" } else { "" }
                        ));
                        p.note = format!("{} {}", tr(l, "Added:", "أُضيف:"), name);
                        p.fields[2].clear();
                        p.fields[3].clear();
                        p.new_admin = false;
                    }
                    Err(e) => {
                        p.error = true;
                        p.note = e.into();
                    }
                }
            }
            C_SAVE_PW => {
                let Some(name) = p.pw_for.clone() else { return };
                let pass = core::mem::take(&mut p.fields[3]);
                if pass.len() < 4 {
                    p.error = true;
                    p.note = tr(
                        l,
                        "The password needs at least 4 characters.",
                        "كلمة المرور 4 أحرف على الأقل.",
                    )
                    .into();
                    return;
                }
                // Who proved the old password keeps what it opened. Set by
                // another administrator, the new one opens nothing of theirs.
                let vault = self
                    .vault
                    .as_ref()
                    .filter(|_| p.unlocked.as_deref() == Some(name.as_str()));
                let kept = vault.is_none_or(|v| v.prepare(&name, &pass));
                let mut sh = users::shadow();
                let saved =
                    kept && users::save_hash(&mut sh, users::make_hash(&name, &pass)).is_ok();
                if !saved {
                    p.error = true;
                    p.note = tr(
                        l,
                        "The disk refused the change; the old password stays.",
                        "رفض القرص التغيير، وبقيت كلمة المرور القديمة.",
                    )
                    .into();
                    return;
                }
                if let Some(v) = vault {
                    v.settle(&name);
                }
                os::audit(&format!(
                    "password of {} changed by {}",
                    name,
                    p.unlocked.as_deref().unwrap_or("?")
                ));
                p.note = format!("{} {}", tr(l, "Password changed:", "تغيّرت كلمة مرور"), name);
                p.pw_for = None;
            }
            C_DEL_KEEP | C_DEL_HOME => {
                let Some(name) = p.del.take() else { return };
                p.sel = None;
                match remove_account(&name, code == C_DEL_HOME) {
                    Ok(()) => {
                        os::audit(&format!(
                            "account {} deleted by {}{}",
                            name,
                            p.unlocked.as_deref().unwrap_or("?"),
                            if code == C_DEL_HOME {
                                " (home deleted)"
                            } else {
                                " (home kept)"
                            }
                        ));
                        p.note = format!("{} {}", tr(l, "Deleted:", "حُذف:"), name);
                    }
                    Err(e) => {
                        p.error = true;
                        p.note = e.into();
                    }
                }
            }
            _ if (C_ROW..C_ROW + 100).contains(&code) => {
                let name = list.get((code - C_ROW) as usize).map(|u| u.name.clone());
                p.sel = if p.sel == name { None } else { name };
                p.pw_for = None;
                p.del = None;
                p.note.clear();
            }
            C_ACT_ADMIN => {
                let Some(name) = p.sel.clone() else { return };
                let on = !users::is_admin(&name);
                if !on && admins_count() <= 1 {
                    p.error = true;
                    p.note = tr(
                        l,
                        "There must be at least one administrator.",
                        "يجب أن يبقى مدير واحد على الأقل.",
                    )
                    .into();
                } else if set_admin(&name, on).is_ok() {
                    os::audit(&format!(
                        "{} {} by {}",
                        name,
                        if on {
                            "made an administrator"
                        } else {
                            "is no longer an administrator"
                        },
                        p.unlocked.as_deref().unwrap_or("?")
                    ));
                }
            }
            C_ACT_PW => {
                p.pw_for = p.sel.clone();
                p.del = None;
                p.fields[3].clear();
                p.focus = 3;
            }
            C_ACT_DEL => {
                let Some(name) = p.sel.clone() else { return };
                if name == me {
                    p.error = true;
                    p.note = tr(
                        l,
                        "You cannot delete your own account.",
                        "لا يمكنك حذف حسابك.",
                    )
                    .into();
                } else if users::is_admin(&name) && admins_count() <= 1 {
                    p.error = true;
                    p.note = tr(
                        l,
                        "There must be at least one administrator.",
                        "يجب أن يبقى مدير واحد على الأقل.",
                    )
                    .into();
                } else {
                    p.del = Some(name);
                    p.pw_for = None;
                }
            }
            _ => {}
        }
    }
}

/// How tall the page is.
pub fn tall(p: &Page, installed: bool) -> i32 {
    if !installed {
        return 80;
    }
    let rows = accounts().len() as i32 * ROW;
    let lock = if p.unlocked.is_some() { 66 } else { 66 + 54 };
    let act = if p.unlocked.is_some() { GAP + 148 } else { 0 };
    lock + GAP + 40 + rows + 10 + act + 40
}

const ROW: i32 = 57;
/// The panels of a page, as in settings.rs.
const GAP: i32 = crate::settings::GAP;

#[allow(clippy::too_many_arguments)]
fn button(
    s: &mut Canvas,
    hits: &mut Vec<(Rect, Hit)>,
    wi: usize,
    q: &Sheet,
    r: Rect,
    code: u32,
    label: &str,
    kind: Kind,
    hover: Hit,
) {
    let h = Hit::App(wi, code);
    q.button(s, r, kind, None, label, hover == h, false);
    hits.push((r, h));
}

#[allow(clippy::too_many_arguments)]
fn field(
    s: &mut Canvas,
    hits: &mut Vec<(Rect, Hit)>,
    wi: usize,
    q: &Sheet,
    r: Rect,
    f: u8,
    p: &Page,
    hint: &str,
    secret: bool,
) {
    let v = &p.fields[f as usize];
    let dots;
    let text = if secret {
        dots = "•".repeat(v.chars().count());
        dots.as_str()
    } else {
        v
    };
    let sign = secret.then_some(Sign::Lock);
    q.plain_field(s, r, text, p.focus == f, p.error, sign, hint);
    hits.push((r, Hit::App(wi, C_FIELD + f as u32)));
}

/// The circle with an account's initial.
fn avatar(s: &mut Canvas, cx: i32, cy: i32, name: &str, n: usize) {
    let colours = [LAPIS, JADE, SAFFRON, CARMINE, rgb(0x9b, 0x6b, 0xe8)];
    s.disc(cx, cy, 19, colours[n % colours.len()], 255);
    let ch: String = name.chars().take(1).flat_map(char::to_uppercase).collect();
    s.label_center(Style::Strong, cx - 19, 38, cy - 10, &ch, WHITE);
}

/// The card of the lock, at the top of `g`: an administrator's password, or
/// who opened it. Gives its height.
pub fn lock(
    s: &mut Canvas,
    hits: &mut Vec<(Rect, Hit)>,
    wi: usize,
    g: &Sheet,
    p: &Page,
    me: &str,
    hover: Hit,
) -> i32 {
    let l = g.l;
    let (text, soft, w) = (palette().text, palette().soft, g.c.w);
    let unlocked = p.unlocked.as_deref();
    let h = if unlocked.is_some() { 66 } else { 66 + 54 };
    let q = g.part(g.at(0, 0, w, h));
    page::card(s, q.c);
    let ink = if unlocked.is_some() {
        success_text()
    } else {
        warning_text()
    };
    s.sign(Sign::Lock, q.at(20, 21, 24, 24), ink, 255);
    match unlocked {
        None => {
            let t = tr(l, "Locked", "مقفل");
            q.start(s, Style::Strong, q.at(60, 12, w - 80, 22), t, text);
            let t = tr(
                l,
                "Changes need an administrator's password.",
                "التغييرات تحتاج كلمة مرور مدير.",
            );
            q.start(s, Style::Small, q.at(60, 34, w - 80, 20), t, soft);
            let bw = 120;
            let fw = (w - 36 - bw - 16) / 2;
            let name = if users::is_admin(me) {
                me
            } else {
                tr(l, "Administrator", "المدير")
            };
            let r = q.at(18, 66, fw, 42);
            field(s, hits, wi, &q, r, 0, p, name, false);
            let r = q.at(26 + fw, 66, fw, 42);
            field(
                s,
                hits,
                wi,
                &q,
                r,
                1,
                p,
                tr(l, "Password", "كلمة المرور"),
                true,
            );
            let r = q.at(w - 18 - bw, 66, bw, 42);
            let t = tr(l, "Unlock", "فتح القفل");
            button(s, hits, wi, &q, r, C_UNLOCK, t, Kind::On, hover);
        }
        Some(by) => {
            let t = format!("{} {}", tr(l, "Unlocked by", "مفتوح بواسطة"), by);
            q.start(s, Style::Strong, q.at(60, 0, w - 190, h), &t, text);
            let r = q.at(w - 18 - 96, 15, 96, 36);
            let t = tr(l, "Lock", "قفل");
            button(s, hits, wi, &q, r, C_LOCK, t, Kind::Ctl, hover);
        }
    }
    h
}

/// Settings > Users, from `y` in the page `g`.
pub fn draw(
    s: &mut Canvas,
    hits: &mut Vec<(Rect, Hit)>,
    wi: usize,
    g: &Sheet,
    mut y: i32,
    (p, me, installed, portrait): (&Page, &str, bool, usize),
    hover: Hit,
) {
    let l = g.l;
    let (text, soft, w) = (palette().text, palette().soft, g.c.w);
    if !installed {
        let t = tr(
            l,
            "Accounts are made on an installed system (Install Sefar OS).",
            "الحسابات تُنشأ على النظام المثبّت (ثبّت Sefar OS).",
        );
        g.start(s, Style::Body, g.at(16, y, w - 32, 24), t, soft);
        return;
    }
    let unlocked = p.unlocked.as_deref();
    let note = |s: &mut Canvas, y: i32| {
        let ink = if p.error {
            error_text()
        } else {
            success_text()
        };
        g.start(s, Style::Small, g.at(16, y, w - 32, 20), &p.note, ink);
    };
    y += lock(s, hits, wi, &g.part(g.at(0, y, w, 0)), p, me, hover) + GAP;
    // The accounts.
    let list = accounts();
    let h = 40 + list.len() as i32 * ROW + 6;
    let name = tr(l, "Accounts", "الحسابات");
    let q = crate::settings::panel(s, g, y, h, name);
    y += h + GAP;
    for (i, u) in list.iter().enumerate() {
        let r = q.at(8, 38 + i as i32 * ROW, w - 16, ROW - 1);
        let code = Hit::App(wi, C_ROW + i as u32);
        if i > 0 {
            panes::hair(s, Rect::new(r.x + 10, r.y - 1, r.w - 20, 1));
        }
        if p.sel.as_deref() == Some(u.name.as_str()) {
            panes::chosen(s, r, 13);
        } else if unlocked.is_some() && hover == code {
            panes::hovered(s, r, 13);
        }
        let i_ = q.part(r);
        let at = i_.at(10, 9, 38, 38);
        if u.name == me {
            crate::access::portrait(s, at.x + 19, at.y + 19, 19, portrait);
        } else {
            avatar(s, at.x + 19, at.y + 19, &u.name, i);
        }
        let mut end = r.w - 10;
        if unlocked.is_some() {
            s.sign(i_.forward(), i_.at(end - 18, 19, 18, 18), soft, 255);
            hits.push((r, code));
            end -= 26;
        }
        let (kind, ink) = if users::is_admin(&u.name) {
            (tr(l, "Administrator", "مدير"), warning_text())
        } else {
            (tr(l, "Standard", "عادي"), link_text())
        };
        end -= page::chip(s, &i_, end, kind, ink) + 8;
        let name = if u.name == me {
            format!("{} {}", u.name, tr(l, "(you)", "(أنت)"))
        } else {
            u.name.clone()
        };
        i_.start(s, Style::Strong, i_.at(60, 0, end - 60, r.h), &name, text);
    }
    if unlocked.is_none() {
        note(s, y - 4);
        return;
    }
    // What to do: the chosen account's actions, or a new account.
    let head = if let Some(name) = &p.del {
        format!(
            "{} {}{}",
            tr(l, "Delete the account", "حذف الحساب"),
            name,
            tr(l, "?", "؟")
        )
    } else if let Some(name) = &p.pw_for {
        format!(
            "{} {}",
            tr(l, "New password for", "كلمة مرور جديدة لـ"),
            name
        )
    } else if let Some(name) = &p.sel {
        name.clone()
    } else {
        tr(l, "Add an account", "إضافة حساب").into()
    };
    let q = crate::settings::panel(s, g, y, 148, &head);
    let inner = w - 36;
    if p.del.is_some() {
        let t = tr(
            l,
            "Its files in its home can be kept or deleted.",
            "ملفاته في مجلده يمكن إبقاؤها أو حذفها.",
        );
        q.start(s, Style::Small, q.at(18, 38, inner, 20), t, soft);
        let bw = (inner - 16) / 3;
        for (n, code, kind, t) in [
            (0, C_CANCEL, Kind::Press, tr(l, "Cancel", "إلغاء")),
            (
                1,
                C_DEL_KEEP,
                Kind::Press,
                tr(l, "Keep its files", "أبقِ ملفاته"),
            ),
            (
                2,
                C_DEL_HOME,
                Kind::Stop,
                tr(l, "Delete its files", "احذف ملفاته"),
            ),
        ] {
            let r = q.at(18 + n * (bw + 8), 82, bw, 44);
            button(s, hits, wi, &q, r, code, t, kind, hover);
        }
    } else if p.pw_for.is_some() {
        let fw = inner - 2 * 108;
        let r = q.at(18, 60, fw, 44);
        let hint = tr(l, "New password", "كلمة المرور الجديدة");
        field(s, hits, wi, &q, r, 3, p, hint, true);
        for (n, code, kind, t) in [
            (0, C_SAVE_PW, Kind::On, tr(l, "Save", "حفظ")),
            (1, C_CANCEL, Kind::Ctl, tr(l, "Cancel", "إلغاء")),
        ] {
            let r = q.at(18 + fw + 8 + n * 108, 60, 100, 44);
            button(s, hits, wi, &q, r, code, t, kind, hover);
        }
    } else if let Some(name) = &p.sel {
        let t = tr(l, "Administrator", "مدير");
        q.start(s, Style::Body, q.at(18, 38, inner - 70, 42), t, soft);
        let sw = q.at(w - 18 - 52, 46, 52, 26);
        let hit = Hit::App(wi, C_ACT_ADMIN);
        q.switch(s, sw, users::is_admin(name), hover == hit);
        hits.push((sw, hit));
        let bw = (inner - 8) / 2;
        let t = tr(l, "Change password", "تغيير كلمة المرور");
        let r = q.at(18, 90, bw, 42);
        button(s, hits, wi, &q, r, C_ACT_PW, t, Kind::Press, hover);
        let t = tr(l, "Delete account", "حذف الحساب");
        let r = q.at(26 + bw, 90, bw, 42);
        button(s, hits, wi, &q, r, C_ACT_DEL, t, Kind::Stop, hover);
    } else {
        let fw = (inner - 8) / 2;
        let hint = tr(l, "Name (a-z, 0-9)", "الاسم: حروف a-z وأرقام");
        field(s, hits, wi, &q, q.at(18, 40, fw, 42), 2, p, hint, false);
        let hint = tr(l, "Password", "كلمة المرور");
        field(s, hits, wi, &q, q.at(26 + fw, 40, fw, 42), 3, p, hint, true);
        let t = tr(l, "Administrator", "مدير");
        q.start(s, Style::Body, q.at(18, 92, 110, 42), t, soft);
        let sw = q.at(136, 100, 52, 26);
        let hit = Hit::App(wi, C_NEW_ADMIN);
        q.switch(s, sw, p.new_admin, hover == hit);
        hits.push((sw, hit));
        let t = tr(l, "Add", "إضافة");
        let r = q.at(w - 18 - 130, 92, 130, 42);
        button(s, hits, wi, &q, r, C_ADD, t, Kind::On, hover);
    }
    if !p.note.is_empty() {
        note(s, y + 148 + 6);
    }
}
