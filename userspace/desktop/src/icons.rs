// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

// Shared by the host rasterizer and the desktop. App identifiers in saved
// desktop layouts are independent of these internal atlas indices.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(usize)]
pub enum Icon {
    Files,
    Browser,
    Settings,
    Display,
    Sound,
    Terminal,
    Users,
    Security,
    Appearance,
    Language,
    Agent,
    Monitor,
    Activity,
    Install,
    App,
    Apps,
    About,
    Editor,
    Images,
    Screenshot,
}
pub const SIZES: [usize; 10] = [20, 22, 24, 26, 32, 44, 48, 56, 64, 96];
