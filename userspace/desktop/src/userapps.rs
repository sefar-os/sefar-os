// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Apps installed with `app install` (a `.sefar` file, docs/sdk-plan.md
//! step 4): read from /disk/apps/ID/, shown in Start and search with their
//! own icons, and started from there.
//!
//! The installer checked each app's signature before writing it; this only
//! reads what it wrote. An app whose files are missing or unreadable is
//! left out. The list is read again each time Start opens, so a new or
//! removed app shows at once.

use crate::documents::{EDITOR_ID, IMAGES_ID, Opener, Tool};
use crate::theme::Icon;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use gui::Canvas;
use libsefar as os;

pub const DIR: &str = "/disk/apps";
pub const BROWSER: &str = "/bin/sefar-browser";
pub const BROWSER_ID: &str = "org.sefar.browser";

#[derive(Clone)]
pub struct UserApp {
    pub id: String,
    pub en: String,
    pub ar: String,
    pub program: String,
    /// The icon, 64 x 64 RGBA (scaled from the app's icon.png), if it reads.
    pub icon: Option<Vec<u8>>,
    /// The kinds of file it opens: it is started isolated, and given them.
    pub opens: Vec<String>,
}

impl UserApp {
    /// What works on files for the person, if this app does.
    pub fn tool(&self) -> Option<Tool> {
        if self.program.starts_with(DIR) {
            return (!self.opens.is_empty()).then(|| {
                Tool::App(Rc::new(Opener {
                    id: self.id.clone(),
                    program: self.program.clone(),
                    en: self.en.clone(),
                    ar: self.ar.clone(),
                    opens: self.opens.clone(),
                }))
            });
        }
        Tool::of(&self.program)
    }

    pub fn title(&self, ar: bool) -> &str {
        if ar { &self.ar } else { &self.en }
    }
}

const SIDE: usize = 64;
const CALCULATOR_ICON: &[u8] = include_bytes!("../../../examples/calculator/icon.png");

fn read_bytes(path: &str) -> Option<Vec<u8>> {
    let fd = os::open(path, os::o::READ).ok()?;
    let mut out = Vec::new();
    let mut buf = [0u8; 8192];
    while let Ok(n) = os::read(fd, &mut buf) {
        if n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n]);
        if out.len() > 4 << 20 {
            break;
        }
    }
    let _ = os::close(fd);
    Some(out)
}

/// Box-average an image down (or nearest up) to SIDE x SIDE.
fn scale(img: &sefar_package::png::Image) -> Vec<u8> {
    let mut out = alloc::vec![0u8; SIDE * SIDE * 4];
    let (w, h) = (img.w as usize, img.h as usize);
    for y in 0..SIDE {
        let (y0, y1) = (y * h / SIDE, ((y + 1) * h / SIDE).max(y * h / SIDE + 1));
        for x in 0..SIDE {
            let (x0, x1) = (x * w / SIDE, ((x + 1) * w / SIDE).max(x * w / SIDE + 1));
            let mut sum = [0u32; 4];
            let mut n = 0;
            for sy in y0..y1.min(h) {
                for sx in x0..x1.min(w) {
                    let p = &img.rgba[(sy * w + sx) * 4..][..4];
                    let a = p[3] as u32;
                    // Premultiplied, so transparent pixels add no colour.
                    sum[0] += p[0] as u32 * a;
                    sum[1] += p[1] as u32 * a;
                    sum[2] += p[2] as u32 * a;
                    sum[3] += a;
                    n += 1;
                }
            }
            let o = &mut out[(y * SIDE + x) * 4..][..4];
            if let Some(d) = core::num::NonZeroU32::new(sum[3]) {
                for c in 0..3 {
                    o[c] = (sum[c] / d) as u8;
                }
                o[3] = (sum[3] / n.max(1)) as u8;
            }
        }
    }
    out
}

/// The app in the folder `id` of `DIR`, without its icon.
fn installed(id: &str) -> Option<UserApp> {
    if !sefar_manifest::valid_id(id) {
        return None;
    }
    let base = alloc::format!("{DIR}/{id}");
    // sefar.toml, or miux.toml for an app installed under the old name.
    let text = os::users::read_file(&alloc::format!("{base}/sefar.toml"))
        .or_else(|| os::users::read_file(&alloc::format!("{base}/miux.toml")))?;
    let m = sefar_manifest::parse(&text).ok().filter(|m| m.id == id)?;
    let program = alloc::format!("{base}/program");
    os::stat(&program).ok()?;
    Some(UserApp {
        id: id.into(),
        en: m.name.into(),
        ar: m.name_ar.into(),
        program,
        icon: None,
        opens: m.opens().iter().map(|e| (*e).into()).collect(),
    })
}

/// The installed apps that open files ending in `ext`, by name.
pub fn openers(ext: &str) -> Vec<Tool> {
    if ext.is_empty() {
        return Vec::new();
    }
    let mut v: Vec<UserApp> = os::readdir(DIR)
        .unwrap_or_default()
        .into_iter()
        .filter(|(_, id)| ![BROWSER_ID, EDITOR_ID, IMAGES_ID].contains(&id.as_str()))
        .filter_map(|(_, id)| installed(&id))
        .filter(|a| a.opens.iter().any(|e| e == ext))
        .collect();
    v.sort_by(|a, b| a.en.cmp(&b.en));
    v.iter().filter_map(UserApp::tool).collect()
}

/// The installed apps, by name.
pub fn load() -> Vec<UserApp> {
    let mut v = Vec::new();
    // Developer images with the headless test binary have no browser UI.
    let bundled = os::stat(BROWSER).is_ok() && os::stat("/bin/sefar-ui/index.html").is_ok();
    if bundled {
        let icon = Some(
            crate::theme::pixels(crate::theme::Icon::Browser, SIDE)
                .0
                .to_vec(),
        );
        v.push(UserApp {
            id: BROWSER_ID.into(),
            en: "Sefar Browser".into(),
            ar: "متصفح سفار".into(),
            program: BROWSER.into(),
            icon,
            opens: Vec::new(),
        });
    }
    // The system's own tools for files: nothing installed takes their names.
    let tools = [
        (Tool::Editor, "Text Editor", "محرر النصوص", Icon::Editor),
        (Tool::Images, "Images", "الصور", Icon::Images),
    ];
    for (tool, en, ar, icon) in tools {
        if os::stat(tool.program()).is_ok() {
            v.push(UserApp {
                id: tool.id().into(),
                en: en.into(),
                ar: ar.into(),
                program: tool.program().into(),
                icon: Some(crate::theme::pixels(icon, SIDE).0.to_vec()),
                opens: Vec::new(),
            });
        }
    }
    for (_, id) in os::readdir(DIR).unwrap_or_default() {
        if (bundled && id == BROWSER_ID) || id == EDITOR_ID || id == IMAGES_ID {
            continue;
        }
        if let Some(mut a) = installed(&id) {
            a.icon = read_bytes(&alloc::format!("{DIR}/{id}/icon.png"))
                .and_then(|d| sefar_package::png::decode(&d))
                .map(|img| scale(&img));
            v.push(a);
        }
    }
    // The system's own calculator, unless one is installed under its name
    // (an administrator allowed it): that one is shown, and can be removed.
    let own = Tool::Calculator;
    if os::stat(own.program()).is_ok() && !v.iter().any(|a| a.id == own.id()) {
        v.push(UserApp {
            id: own.id().into(),
            en: "Calculator".into(),
            ar: "الحاسبة".into(),
            program: own.program().into(),
            icon: sefar_package::png::decode(CALCULATOR_ICON).map(|img| scale(&img)),
            opens: Vec::new(),
        });
    }
    v.sort_by(|a, b| a.en.cmp(&b.en));
    v
}

/// Draw an app's icon at (x, y), `size` square, over what is there.
pub fn draw_icon(s: &mut Canvas, rgba: &[u8], x: i32, y: i32, size: i32) {
    draw_rgba(s, rgba, SIDE, x, y, size);
}

pub fn draw_rgba(s: &mut Canvas, rgba: &[u8], side: usize, x: i32, y: i32, size: i32) {
    let _icons = gui::timing::within(gui::timing::Part::Icons);
    let clip = gui::Rect::new(x, y, size, size).intersect(&s.clip);
    if clip.is_empty() {
        return;
    }
    for ty in clip.y - y..clip.y - y + clip.h {
        for tx in clip.x - x..clip.x - x + clip.w {
            let p = smooth(rgba, side, size as usize, tx as usize, ty as usize);
            let a = p[3] as u32;
            let (px, py) = (x + tx, y + ty);
            if a == 0 {
                continue;
            }
            let i = (py * s.w + px) as usize;
            if a == 255 {
                s.px[i] = gui::rgb(p[0], p[1], p[2]);
                continue;
            }
            let d = s.px[i];
            let mix = |src: u8, dst: u32| (src as u32 * a + dst * (255 - a)) / 255;
            s.px[i] =
                mix(p[0], d >> 16 & 255) << 16 | mix(p[1], d >> 8 & 255) << 8 | mix(p[2], d & 255);
        }
    }
}

/// The colour at (x, y) of a square picture drawn `size` wide: smaller, the
/// mean of what falls there; larger, between the four points around it.
fn smooth(rgba: &[u8], side: usize, size: usize, x: usize, y: usize) -> [u8; 4] {
    // The first point, how many, and the weight of each, of 256.
    let along = |i: usize| -> (usize, usize, [u32; 2]) {
        if size <= side {
            let a = i * side / size;
            return (a, ((i + 1) * side / size - a).max(1), [1, 1]);
        }
        let at = ((2 * i + 1) * side * 128 / size).saturating_sub(128);
        let a = (at >> 8).min(side - 1);
        let part = (at & 255) as u32;
        (a, 2.min(side - a), [256 - part, part])
    };
    let ((x0, w, wx), (y0, h, wy)) = (along(x), along(y));
    let (mut sum, mut all, mut solid) = ([0u32; 3], 0, 0);
    for j in 0..h {
        for i in 0..w {
            let p = &rgba[((y0 + j) * side + x0 + i) * 4..][..4];
            let k = if size <= side { 1 } else { wx[i] * wy[j] / 256 };
            // A clear point has no colour of its own.
            let a = p[3] as u32 * k;
            for (s, c) in sum.iter_mut().zip(p) {
                *s += *c as u32 * a;
            }
            solid += a;
            all += k;
        }
    }
    if solid == 0 {
        return [0; 4];
    }
    let [r, g, b] = sum.map(|c| (c / solid) as u8);
    [r, g, b, ((solid + all / 2) / all) as u8]
}

/// Start an installed app (its window comes through Wayland like any
/// other program's). Returns its process ID: the desktop must reap it
/// when it ends, or the kernel keeps all of the app's memory.
/// `home`: the person's folder, if someone is logged in. The browser keeps
/// its bookmarks, sign-ins and history there, and nothing without one.
/// `key`: a pipe with the browser's key, for its standard input.
pub fn start(a: &UserApp, home: Option<&str>, key: Option<u64>) -> Option<u64> {
    os::audit(&alloc::format!("app started: {}", a.id));
    if a.program == BROWSER {
        let profile = home.map(|h| alloc::format!("--user-data-dir={h}/.sefar-browser"));
        let args: Vec<&str> = [BROWSER]
            .into_iter()
            .chain(profile.as_deref())
            .chain(key.map(|_| "--sefar-key-on-stdin"))
            .collect();
        return os::spawn(&a.program, &args, key.unwrap_or(os::INHERIT), os::INHERIT).ok();
    }
    os::spawn(&a.program, &[a.id.as_str()], os::INHERIT, os::INHERIT).ok()
}
