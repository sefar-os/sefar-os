// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! The Sefar OS look in one file (docs/design/design-plan.md, phase 1): the
//! colours and sizes the desktop and the programs on it draw with, and the
//! choices the person makes in Settings > Appearance, kept with the
//! language in `/disk/desktop.cfg`.
//!
//! The desktop owns trust colours and the seal. Consent dialogs use the
//! current surface colours while retaining their distinctive warning band.
//!
//! Core only (and `alloc` for writing the file), so the host tests it:
//! `rustc --edition 2024 --test userspace/gui/src/look.rs`.

extern crate alloc;

use alloc::format;
use alloc::string::String;

/// Where the desktop keeps the person's choices (the save partition).
pub const FILE: &str = "/disk/desktop.cfg";

/// The colours of one theme, by role (0x00RRGGBB).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    /// Behind everything: the plain wallpaper.
    pub deep: u32,
    /// The body of a window.
    pub window: u32,
    /// A window's side bar.
    pub sidebar: u32,
    /// Cards: grouped rows, as in Settings.
    pub card: u32,
    /// A window's title bar.
    pub title_bar: u32,
    /// The selected row of a list.
    pub selected: u32,
    /// Text fields and search boxes.
    pub field: u32,
    /// Buttons and other raised controls.
    pub raised: u32,
    /// Code blocks.
    pub code: u32,
    /// The terminal's background.
    pub terminal: u32,
    /// The top bar and the dock, under their glass.
    pub bar: u32,
    /// Chat bubbles: the person's, and the assistant's.
    pub bubble_me: u32,
    pub bubble_other: u32,
    /// Text, secondary text, and hints or things that cannot be used.
    pub text: u32,
    pub soft: u32,
    pub muted: u32,
    /// A switch turned off: its track and its knob.
    pub switch_off: u32,
    pub knob_off: u32,
    /// Under text drawn straight on the wallpaper (desktop icon names).
    pub shadow: u32,
}

/// The dark theme. Measured from the mock-ups (design-plan.md, section 2),
/// except `bar`, `raised`, `terminal` and the text colours, which are
/// today's; the top bar and the dock take their mock-up colours with
/// their new shapes (phase 2).
pub const DARK: Palette = Palette {
    deep: 0x0F1724,
    window: 0x1B1E25,
    sidebar: 0x1E222B,
    card: 0x262A33,
    title_bar: 0x2A3341,
    selected: 0x2E3A4C,
    field: 0x1F2732,
    raised: 0x252F3A,
    code: 0x141C29,
    terminal: 0x080C10,
    bar: 0x0C121A,
    bubble_me: 0x233045,
    bubble_other: 0x1D2834,
    text: 0xEEF1F4,
    soft: 0xC7D0D8,
    muted: 0xA6B1BC,
    switch_off: 0x424F60,
    knob_off: 0xACB5BD,
    shadow: 0x060A10,
};

/// The light theme: cool greys and white, never the warm tone of the
/// consent paper (design-plan.md, section 4).
pub const LIGHT: Palette = Palette {
    deep: 0xDCE3EC,
    window: 0xFFFFFF,
    sidebar: 0xF0F2F6,
    card: 0xF4F5F7,
    title_bar: 0xE4E9EF,
    selected: 0xD5DEEA,
    field: 0xEDF0F4,
    raised: 0xE3E8EE,
    code: 0xEEF2F6,
    terminal: 0xFBFCFD,
    bar: 0xE9EEF4,
    bubble_me: 0xD6E4F7,
    bubble_other: 0xECEFF3,
    text: 0x161D29,
    soft: 0x303A4A,
    muted: 0x465161,
    switch_off: 0xC3CBD5,
    knob_off: 0xFFFFFF,
    shadow: 0x9AA5B4,
};

/// Text on an accent colour.
pub const ON_ACCENT: u32 = 0xFFFFFF;
/// Errors and things that cannot be undone.
pub const DANGER: u32 = 0xE2555F;

/// A window's three buttons (decision 4), as the mock-ups of Files, the
/// Assistant, Settings and the code editor draw them: squares with rounded
/// corners, always in colour, close red. Measured in `files.jpg` and
/// `assistant.jpg`.
pub const CLOSE: u32 = 0xF05E58;
pub const MINIMIZE: u32 = 0xF8BE48;
pub const MAXIMIZE: u32 = 0x3CBFB4;

/// A soft shadow under something raised: how far it spreads, how far down
/// it falls, how dark it is (0 to 255).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shadow {
    pub spread: i32,
    pub down: i32,
    pub alpha: u32,
}

/// The shadows of the desktop: windows (the focused one stands higher),
/// floating panels, the dock, cards on the desktop, menus.
pub const SHADOW_WINDOW: Shadow = Shadow {
    spread: 24,
    down: 10,
    alpha: 70,
};
pub const SHADOW_FOCUSED: Shadow = Shadow {
    spread: 44,
    down: 18,
    alpha: 125,
};
pub const SHADOW_PANEL: Shadow = Shadow {
    spread: 46,
    down: 20,
    alpha: 130,
};
pub const SHADOW_DOCK: Shadow = Shadow {
    spread: 22,
    down: 10,
    alpha: 120,
};
pub const SHADOW_CARD: Shadow = Shadow {
    spread: 18,
    down: 8,
    alpha: 90,
};
pub const SHADOW_MENU: Shadow = Shadow {
    spread: 16,
    down: 6,
    alpha: 120,
};

/// Corner radii and spacing.
pub const WINDOW_RADIUS: i32 = 16;
pub const CARD_RADIUS: i32 = 12;
pub const CONTROL_RADIUS: i32 = 10;
pub const BUTTON_RADIUS: i32 = 8;
pub const PAD: i32 = 16;
pub const GAP: i32 = 8;
/// A switch: its track.
pub const SWITCH_W: i32 = 44;
pub const SWITCH_H: i32 = 24;

/// The accent colour: selections, switches that are on, chosen options and
/// a window's main button. Never a window's frame, its trust label or the
/// consent sheet: those keep their colours whatever is chosen here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Accent {
    #[default]
    Blue,
    Teal,
    Purple,
    Orange,
    Green,
}

impl Accent {
    pub const ALL: [Accent; 5] = [
        Accent::Blue,
        Accent::Teal,
        Accent::Purple,
        Accent::Orange,
        Accent::Green,
    ];

    /// Measured from the mock-ups: blue as the screens use it for what is
    /// chosen (its swatch in Settings measures #3193F3), the others from
    /// their swatches in Settings.
    pub const fn color(self) -> u32 {
        match self {
            Accent::Blue => 0x3084EF,
            Accent::Teal => 0x209F9D,
            Accent::Purple => 0x9956CB,
            Accent::Orange => 0xF17346,
            Accent::Green => 0x35B56D,
        }
    }

    /// Its word in the file.
    pub const fn word(self) -> &'static str {
        match self {
            Accent::Blue => "blue",
            Accent::Teal => "teal",
            Accent::Purple => "purple",
            Accent::Orange => "orange",
            Accent::Green => "green",
        }
    }

    /// Its name on screen.
    pub const fn name(self, arabic: bool) -> &'static str {
        let (en, ar) = match self {
            Accent::Blue => ("Blue", "أزرق"),
            Accent::Teal => ("Teal", "فيروزي"),
            Accent::Purple => ("Purple", "بنفسجي"),
            Accent::Orange => ("Orange", "برتقالي"),
            Accent::Green => ("Green", "أخضر"),
        };
        if arabic { ar } else { en }
    }

    fn from_word(w: &str) -> Option<Accent> {
        Accent::ALL.into_iter().find(|a| a.word() == w)
    }
}

/// What is behind the windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Wallpaper {
    #[default]
    Silk,
    Tassili,
    /// Ribbons of colour over deep blue, as in the mock-up of the desktop
    /// (drawn in code until a clean file of it comes: decision 6).
    Waves,
    /// The picture: a desert under a night sky.
    Photo,
    /// A plain deep blue.
    Plain,
}

impl Wallpaper {
    pub const ALL: [Wallpaper; 5] = [
        Wallpaper::Silk,
        Wallpaper::Tassili,
        Wallpaper::Waves,
        Wallpaper::Photo,
        Wallpaper::Plain,
    ];

    pub const fn word(self) -> &'static str {
        match self {
            Wallpaper::Silk => "silk",
            Wallpaper::Tassili => "tassili",
            Wallpaper::Waves => "waves",
            Wallpaper::Photo => "photo",
            Wallpaper::Plain => "plain",
        }
    }

    pub const fn name(self, arabic: bool) -> &'static str {
        let (en, ar) = match self {
            Wallpaper::Silk => ("Sefar Silk", "حرير سفار"),
            Wallpaper::Tassili => ("Tassili", "طاسيلي"),
            Wallpaper::Waves => ("Waves", "أمواج"),
            Wallpaper::Photo => ("Desert night", "ليل الصحراء"),
            Wallpaper::Plain => ("Plain blue", "أزرق سادة"),
        };
        if arabic { ar } else { en }
    }

    fn from_word(w: &str) -> Option<Wallpaper> {
        Wallpaper::ALL.into_iter().find(|p| p.word() == w)
    }
}

/// The choices of Settings > Appearance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    /// The light theme was chosen.
    pub light: bool,
    pub accent: Accent,
    /// Windows, the top bar and the dock show the wallpaper through them.
    pub glass: bool,
    /// How much shows through glass: 0 (least) to `CLARITY_MAX` (most).
    pub clarity: u8,
    /// The light on the edges of glass moves with the hour.
    pub daylight: bool,
    pub wallpaper: Wallpaper,
    /// Icons on the desktop.
    pub icons: bool,
    /// The clock and the System Monitor card on the desktop.
    pub widgets: bool,
    /// How busy the processor is and how full the memory, in the top bar.
    pub meters: bool,
}

pub const CLARITY_MAX: u8 = 4;

/// The look of a new system: the light theme (the user, 2026-12-24), a clean desktop
/// (no icons, no big clock or monitor card: they are not in the design, and
/// Settings > Appearance shows them again), the meters in the top bar.
impl Default for Look {
    fn default() -> Look {
        Look {
            light: true,
            accent: Accent::Blue,
            glass: true,
            clarity: 2,
            daylight: true,
            wallpaper: Wallpaper::Silk,
            icons: true,
            widgets: false,
            meters: true,
        }
    }
}

impl Look {
    /// The colours of the chosen theme.
    pub fn palette(&self) -> &'static Palette {
        if self.light { &LIGHT } else { &DARK }
    }

    /// How opaque (0 to 255) a glass pane is that looks right at `alpha`
    /// with the default clarity: opaque with glass off; each step of
    /// clarity lets a quarter more (or less) of the wallpaper through.
    pub fn pane(&self, alpha: u32) -> u32 {
        if !self.glass {
            return 255;
        }
        let through = 255 - alpha.min(255);
        let through = through * (2 + self.clarity.min(CLARITY_MAX) as u32) / 4;
        255 - through.min(255)
    }
}

/// Can everything be drawn twice as large on a screen of this size? Half
/// of it must still hold the desktop.
pub fn can_double(size: (u32, u32)) -> bool {
    size.0 >= 2 * 1024 && size.1 >= 2 * 720
}

/// The pixels of a screen to one of the desktop's, each way: the person's
/// choice, else twice on screens of 1600 lines and more. Those are 13 to 16
/// inches on laptops and 4K ones on desks, where 1 to 1 cannot be read; a
/// 27-inch one of 2560 x 1440 stays as it is.
pub fn scale_for(size: (u32, u32), chosen: Option<u8>) -> u8 {
    match chosen {
        _ if !can_double(size) => 1,
        Some(n) => n.clamp(1, 2),
        None => 1 + (size.1 >= 1600) as u8,
    }
}

/// Everything in the file: the language, the keyboard and the look.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Settings {
    /// The screens are in Arabic.
    pub arabic: bool,
    /// The keyboard types Arabic (Alt+Shift switches it).
    pub keyboard_ar: bool,
    pub look: Look,
    /// The screen resolution chosen in Settings > Display (None: the one
    /// the computer starts with).
    pub display: Option<(u32, u32)>,
    /// How large everything is, chosen there: 1 or 2 (None: by the screen).
    pub scale: Option<u8>,
}

impl Settings {
    /// Read the file's text: a `key value` pair a line. A key or a value
    /// not known here leaves its default, so a file from before (only
    /// `lang` and `keyboard`) gives today's look.
    pub fn parse(text: &str) -> Settings {
        let mut s = Settings::default();
        for line in text.lines() {
            let mut words = line.split_whitespace();
            let (Some(key), Some(value), None) = (words.next(), words.next(), words.next()) else {
                continue;
            };
            let on = match value {
                "on" => Some(true),
                "off" => Some(false),
                _ => None,
            };
            let look = &mut s.look;
            match key {
                "lang" => s.arabic = value == "ar",
                "keyboard" => s.keyboard_ar = value == "ar",
                "theme" if value == "light" || value == "dark" => look.light = value == "light",
                "accent" => look.accent = Accent::from_word(value).unwrap_or(look.accent),
                "glass" => look.glass = on.unwrap_or(look.glass),
                "clarity" => {
                    if let Ok(n @ 0..=CLARITY_MAX) = value.parse::<u8>() {
                        look.clarity = n;
                    }
                }
                "daylight" => look.daylight = on.unwrap_or(look.daylight),
                "wallpaper" => {
                    look.wallpaper = Wallpaper::from_word(value).unwrap_or(look.wallpaper)
                }
                "icons" => look.icons = on.unwrap_or(look.icons),
                "widgets" => look.widgets = on.unwrap_or(look.widgets),
                "meters" => look.meters = on.unwrap_or(look.meters),
                "scale" => {
                    s.scale = match value {
                        "100" => Some(1),
                        "200" => Some(2),
                        _ => None,
                    }
                }
                "display" => {
                    s.display = value.split_once('x').and_then(|(w, h)| {
                        let (w, h) = (w.parse::<u32>().ok()?, h.parse::<u32>().ok()?);
                        (320..=16384).contains(&w).then_some(())?;
                        (200..=16384).contains(&h).then_some((w, h))
                    })
                }
                _ => {}
            }
        }
        s
    }

    /// The file's text: the language and the keyboard, then only the
    /// choices that differ from the defaults, so that a later version can
    /// change a default (phase 2 hid the desktop icons and widgets) without
    /// a value nobody chose standing in its way.
    pub fn text(&self) -> String {
        let yes = |b: bool| if b { "on" } else { "off" };
        let (l, d) = (&self.look, Look::default());
        let mut t = format!(
            "lang {}\nkeyboard {}\n",
            if self.arabic { "ar" } else { "en" },
            if self.keyboard_ar { "ar" } else { "en" },
        );
        let mut put = |differs: bool, key: &str, value: &str| {
            if differs {
                t.push_str(&format!("{} {}\n", key, value));
            }
        };
        put(
            l.light != d.light,
            "theme",
            if l.light { "light" } else { "dark" },
        );
        put(l.accent != d.accent, "accent", l.accent.word());
        put(l.glass != d.glass, "glass", yes(l.glass));
        put(l.clarity != d.clarity, "clarity", &format!("{}", l.clarity));
        put(l.daylight != d.daylight, "daylight", yes(l.daylight));
        put(l.wallpaper != d.wallpaper, "wallpaper", l.wallpaper.word());
        put(l.icons != d.icons, "icons", yes(l.icons));
        put(l.widgets != d.widgets, "widgets", yes(l.widgets));
        put(l.meters != d.meters, "meters", yes(l.meters));
        if let Some((w, h)) = self.display {
            t.push_str(&format!("display {}x{}\n", w, h));
        }
        if let Some(n) = self.scale {
            t.push_str(&format!("scale {}\n", n as u32 * 100));
        }
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_from_before_keeps_todays_look() {
        let s = Settings::parse("lang ar\nkeyboard en\n");
        assert!(s.arabic && !s.keyboard_ar);
        assert_eq!(s.look, Look::default());
        assert_eq!(Settings::parse(""), Settings::default());
    }

    #[test]
    fn paired_wallpapers_and_legacy_choices() {
        assert_eq!(Settings::default().look.wallpaper, Wallpaper::Silk);
        for (word, paper) in [
            ("silk", Wallpaper::Silk),
            ("tassili", Wallpaper::Tassili),
            ("waves", Wallpaper::Waves),
            ("photo", Wallpaper::Photo),
            ("plain", Wallpaper::Plain),
        ] {
            for mode in ["light", "dark"] {
                let s = Settings::parse(&format!("wallpaper {word}\ntheme {mode}"));
                assert_eq!(s.look.wallpaper, paper);
                assert_eq!(s.look.light, mode == "light");
                assert_eq!(Settings::parse(&s.text()), s);
            }
        }
    }

    #[test]
    fn what_is_written_reads_back() {
        let mut s = Settings {
            arabic: true,
            keyboard_ar: true,
            look: Look::default(),
            display: Some((1280, 800)),
            scale: Some(2),
        };
        for accent in Accent::ALL {
            for wallpaper in Wallpaper::ALL {
                for clarity in 0..=CLARITY_MAX {
                    for bits in 0..64u8 {
                        s.look = Look {
                            light: bits & 1 != 0,
                            accent,
                            glass: bits & 2 != 0,
                            clarity,
                            wallpaper,
                            icons: bits & 4 != 0,
                            widgets: bits & 8 != 0,
                            meters: bits & 16 != 0,
                            daylight: bits & 32 != 0,
                        };
                        assert_eq!(Settings::parse(&s.text()), s, "{}", s.text());
                    }
                }
            }
        }
    }

    #[test]
    fn only_what_was_chosen_is_written() {
        let mut s = Settings::default();
        assert_eq!(s.text(), "lang en\nkeyboard en\n");
        s.look.accent = Accent::Orange;
        s.look.icons = false;
        s.look.meters = false;
        assert_eq!(
            s.text(),
            "lang en\nkeyboard en\naccent orange\nicons off\nmeters off\n"
        );
    }

    #[test]
    fn a_file_of_phase_1_reads_as_written() {
        // Phase 1 wrote only what differed from its defaults (icons and
        // widgets on, the photo); what it wrote still means the same.
        let s = Settings::parse("lang ar\nkeyboard en\nicons off\nwidgets off\nwallpaper plain\n");
        assert!(!s.look.icons && !s.look.widgets);
        assert_eq!(s.look.wallpaper, Wallpaper::Plain);
        let s = Settings::parse("wallpaper photo\n");
        assert_eq!(s.look.wallpaper, Wallpaper::Photo);
    }

    #[test]
    fn unknown_or_broken_lines_keep_the_defaults() {
        let s = Settings::parse(
            "accent pink\nclarity 9\nclarity -1\nglass maybe\nicons\nwidgets off now\ntheme sepia\nwallpaper sunset\nmeters sometimes\nnoise\n",
        );
        assert_eq!(s, Settings::default());
    }

    #[test]
    fn spaces_and_crlf() {
        let s = Settings::parse("  accent   green \r\nglass off\r\n\r\nlang ar\r\n");
        assert_eq!(s.look.accent, Accent::Green);
        assert!(!s.look.glass);
        assert!(s.arabic);
    }

    #[test]
    fn glass_panes() {
        let mut l = Look::default();
        assert_eq!(l.pane(235), 235);
        assert_eq!(l.pane(300), 255);
        l.clarity = CLARITY_MAX;
        assert!(l.pane(160) < 160);
        l.clarity = 0;
        assert!(l.pane(160) > 160 && l.pane(160) < 255);
        l.clarity = 200; // out of range: treated as the most
        assert!(l.pane(0) <= 255);
        l.glass = false;
        assert_eq!(l.pane(160), 255);
    }

    fn colours(p: &Palette) -> [u32; 19] {
        [
            p.deep,
            p.window,
            p.sidebar,
            p.card,
            p.title_bar,
            p.selected,
            p.field,
            p.raised,
            p.code,
            p.terminal,
            p.bar,
            p.bubble_me,
            p.bubble_other,
            p.text,
            p.soft,
            p.muted,
            p.switch_off,
            p.knob_off,
            p.shadow,
        ]
    }

    #[test]
    fn small_print_is_doubled() {
        // Laptops of 13 to 16 inches with many pixels, and 4K.
        for size in [(2560, 1600), (2880, 1800), (3072, 1920), (3840, 2160)] {
            assert_eq!(scale_for(size, None), 2, "{size:?}");
            assert_eq!(scale_for(size, Some(1)), 1);
        }
        for size in [(1366, 768), (1920, 1200), (2560, 1440), (3440, 1440)] {
            assert_eq!(scale_for(size, None), 1, "{size:?}");
        }
        assert_eq!(scale_for((2560, 1440), Some(2)), 2);
        // Never less than the desktop needs, whatever the file says.
        assert_eq!(scale_for((1366, 768), Some(2)), 1);
        assert_eq!(scale_for((1200, 1920), None), 1);
        assert_eq!(scale_for((3840, 2160), Some(9)), 2);
        assert_eq!(Settings::parse("scale 200").scale, Some(2));
        assert_eq!(Settings::parse("scale 0").scale, None);
    }

    #[test]
    fn theme_selection_survives_reload() {
        let mut settings = Settings::default();
        for light in [true, false] {
            settings.look.light = light;
            let saved = Settings::parse(&settings.text());
            assert_eq!(
                saved.look.palette().window,
                if light { LIGHT.window } else { DARK.window }
            );
        }
    }

    #[test]
    fn the_light_theme_is_never_warm() {
        // Warm = more red than blue, as the consent paper (#F6EFE2) is.
        for c in colours(&LIGHT) {
            let (r, b) = ((c >> 16) & 0xFF, c & 0xFF);
            assert!(r <= b, "{:06X} is warm", c);
        }
        let paper = 0xF6EFE2u32;
        assert!(((paper >> 16) & 0xFF) > (paper & 0xFF));
    }

    #[test]
    fn text_stands_out() {
        // Text against window and card, in both themes: a clear
        // difference in brightness (a rough contrast check).
        let lum = |c: u32| {
            let (r, g, b) = ((c >> 16) & 0xFF, (c >> 8) & 0xFF, c & 0xFF);
            (r * 299 + g * 587 + b * 114) / 1000
        };
        for p in [&DARK, &LIGHT] {
            for bg in [p.window, p.card, p.sidebar] {
                assert!(lum(p.text).abs_diff(lum(bg)) > 150);
                assert!(lum(p.muted).abs_diff(lum(bg)) > 60);
            }
        }
    }
}
