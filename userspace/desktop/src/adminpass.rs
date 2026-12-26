// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The administrator's password in the consent sheet.
//!
//! When someone other than root is logged in, a request from an
//! unrestricted root program (installing or removing an app) is an
//! administrator's action: allowing it needs the password of an
//! administrator (root, or a name in /disk/admins). The person's own
//! password if they are one; otherwise an administrator's name and
//! password, as on macOS. Checked here against /disk/shadow (PBKDF2); the
//! asking program never sees it.

use crate::Ui;
use libsefar::{self as os, key, users};

impl Ui {
    pub fn admin_key(&mut self, b: i32, ch: Option<char>) -> bool {
        let ask_name = !users::is_admin(&self.user);
        if b == key::ESCAPE {
            self.answer_consent(os::consent_answer::REFUSED);
            return true;
        }
        let Some(c) = self.consent.as_mut() else {
            return false;
        };
        let field = if c.admin_focus == 0 {
            &mut c.admin_name
        } else {
            &mut c.admin_pass
        };
        match b {
            key::TAB if ask_name => c.admin_focus ^= 1,
            key::BACKSPACE => {
                field.pop();
            }
            // Enter never allows: that needs a click.
            key::ENTER => {}
            _ => {
                if let Some(ch) = ch.filter(|c| !c.is_control())
                    && field.len() < 128
                {
                    field.push(ch);
                }
            }
        }
        true
    }

    /// "Allow once" on an administrator's action: check the password.
    pub fn admin_allow(&mut self) {
        let ask_name = !users::is_admin(&self.user);
        let Some(c) = self.consent.as_mut() else {
            return;
        };
        let name = if ask_name {
            c.admin_name.clone()
        } else {
            self.user.clone()
        };
        let pass = core::mem::take(&mut c.admin_pass);
        let id = c.req.id;
        let ok = users::is_admin(&name)
            && users::shadow()
                .iter()
                .find(|h| h.name == name)
                .is_some_and(|h| h.verify(&pass));
        if ok {
            os::audit(&alloc::format!(
                "consent #{}: administrator {} gave the password",
                id,
                name
            ));
            self.answer_consent(os::consent_answer::ONCE);
        } else {
            os::audit(&alloc::format!(
                "consent #{}: wrong administrator password ({:?})",
                id,
                name
            ));
            os::sleep_ms(2000); // slow down guessing
            if let Some(c) = self.consent.as_mut() {
                c.admin_error = true;
            }
        }
    }
}
