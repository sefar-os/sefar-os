// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The frame of the desktop (docs/design/design-plan.md, phase 2).
//!
//! A window's title bar: the three buttons on the left, squares with rounded
//! corners, and the title in the middle with the program's icon. When the bar
//! is narrow the title is cut first, then the icon goes; an agent's icon, in
//! its ring, always stays.
//!
//! The top bar: what gives way when the screen is narrow (`bar`), and the
//! processor meter's figures (`cpu_ticks`).
//!
//! Core only, so the host tests it:
//! `rustc --edition 2024 --test userspace/desktop/src/frame.rs`.

/// The buttons (close, minimize, maximize): their middles from the
/// window's left edge, and half their side. The Assistant mock-up draws
/// them about 24 across (`assistant.jpg`, scaled to 1280 wide); these are a
/// little smaller, 20 across, with the mock-up's gap for their size.
pub const BUTTON_X: [i32; 3] = [27, 57, 87];
pub const BUTTON_HALF: i32 = 11;
/// A button can be hit this far from its middle (more than it is drawn).
pub const BUTTON_HIT: i32 = 13;
/// Nothing of the title goes left of this, nor right of the window's
/// width less `RIGHT_PAD`.
pub const LEFT: i32 = BUTTON_X[2] + BUTTON_HIT + 10;
pub const RIGHT_PAD: i32 = 16;
/// The icon beside the title, and the gaps between the parts.
pub const ICON: i32 = 20;
pub const GAP: i32 = 8;
/// The title keeps the icon only while this much of it (or all of it, if
/// it is shorter) still shows.
const KEEP_ICON: i32 = 48;

/// Where the parts go, as x from the window's left edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Title {
    /// The icon's left edge, when there is room for it.
    pub icon: Option<i32>,
    /// The title's left edge, and the width it may take (cut to fit).
    pub text: i32,
    pub room: i32,
}

/// Lay out a title bar `w` wide, for a title `text_w` wide. `agent`: the
/// icon is the sign of who is behind the window, and never gives way.
pub fn title(w: i32, text_w: i32, agent: bool) -> Title {
    let right = w - RIGHT_PAD;
    let space = right - LEFT;
    let icon = agent || space - ICON - GAP >= text_w.clamp(0, KEEP_ICON);
    // The ring round an agent's icon stands a little out of it.
    let gap = if agent { GAP + 6 } else { GAP };
    let lead = if icon { ICON + gap } else { 0 };
    let text = text_w.clamp(0, (space - lead).max(0));
    let group = lead + text;
    // In the middle of the window when it fits there, else as near as the
    // buttons allow.
    let x = ((w - group) / 2).min(right - group).max(LEFT);
    Title {
        icon: icon.then_some(x),
        text: x + lead,
        room: text,
    }
}

/// What the top bar shows. The clock's time, the keyboard, the network,
/// the battery and the agents' badge always show (the badge can say an
/// agent waits for an answer: it never gives way).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bar {
    /// How many of the menus show (from the first).
    pub menus: usize,
    /// The processor and memory meters.
    pub meters: bool,
    /// The date beside the time.
    pub date: bool,
}

/// The least room left between the menus and the right side.
pub const BAR_GAP: i32 = 24;

/// Lay out a top bar `w` wide whose menus start at `left`, `menus` wide
/// each, with `right` taken by what always shows on the right. `meters`
/// and `date` are the room these would add (`meters` 0 when they are
/// off). What gives way first: the meters, then the date, then the menus
/// from the last.
pub fn bar(w: i32, left: i32, menus: &[i32], right: i32, meters: i32, date: i32) -> Bar {
    let fits = |b: &Bar| {
        let m: i32 = menus[..b.menus].iter().sum();
        let extra = if b.meters { meters } else { 0 } + if b.date { date } else { 0 };
        left + m + BAR_GAP + right + extra <= w
    };
    let mut b = Bar {
        menus: menus.len(),
        meters: meters > 0,
        date: true,
    };
    if !fits(&b) {
        b.meters = false;
    }
    if !fits(&b) {
        b.date = false;
    }
    while b.menus > 0 && !fits(&b) {
        b.menus -= 1;
    }
    b
}

/// The processor's busy and idle ticks from the kernel's scheduler file
/// (`/proc/sefar-sched`: "cpu ticks: busy N  idle M  (P% idle)").
pub fn cpu_ticks(text: &str) -> Option<(u64, u64)> {
    let line = text.lines().find(|l| l.starts_with("cpu ticks:"))?;
    let mut w = line.split_whitespace();
    let mut after = |key: &str| -> Option<u64> {
        w.by_ref().find(|x| *x == key)?;
        w.next()?.parse().ok()
    };
    let busy = after("busy")?;
    let idle = after("idle")?;
    Some((busy, idle))
}

/// How busy the processor was between two readings, in percent.
pub fn cpu_percent(before: (u64, u64), now: (u64, u64)) -> u32 {
    let busy = now.0.saturating_sub(before.0);
    let idle = now.1.saturating_sub(before.1);
    (busy * 100 / (busy + idle).max(1)) as u32
}

/// Microseconds the graphics card's engines have worked, if its driver
/// measures that (`/proc/sefar-gpu`: "engines worked N us").
pub fn gpu_worked(text: &str) -> Option<u64> {
    let line = text.lines().next()?;
    line.strip_prefix("engines worked ")?
        .strip_suffix(" us")?
        .parse()
        .ok()
}

/// How busy the card was between two readings: engine microseconds, and
/// the time in milliseconds. A new driver counts from 0 again.
pub fn gpu_percent(before: (u64, u64), now: (u64, u64)) -> u32 {
    let worked = now.0.checked_sub(before.0).unwrap_or(now.0);
    let time = now.1.saturating_sub(before.1).max(1);
    // Any work at all shows.
    (worked.div_ceil(time * 10)).min(100) as u32
}

/// A rectangle as x, y, width, height.
pub type Area = [i32; 4];

/// The part of `r` still to be seen when a window at `over`, with corners of
/// `radius`, lies on it: one rectangle, so it may be more than what shows,
/// never less.
pub fn left(r: Area, over: Area, radius: i32) -> Area {
    let [x, y, w, h] = over;
    let r = cut(r, [x, y + radius, w, h - 2 * radius]);
    cut(r, [x + radius, y, w - 2 * radius, h])
}

/// `r` without the solid rectangle `o`, where what is left is a rectangle.
fn cut(r: Area, o: Area) -> Area {
    let [x, y, w, h] = r;
    let (right, low) = (x + w, y + h);
    let (o_right, o_low) = (o[0] + o[2], o[1] + o[3]);
    if o[2] <= 0 || o[3] <= 0 || o[0] >= right || o_right <= x || o[1] >= low || o_low <= y {
        return r;
    }
    let (wide, tall) = (o[0] <= x && o_right >= right, o[1] <= y && o_low >= low);
    match (wide, tall) {
        (true, true) => [x, y, 0, 0],
        (true, _) if o[1] <= y => [x, o_low, w, low - o_low],
        (true, _) if o_low >= low => [x, y, w, o[1] - y],
        (_, true) if o[0] <= x => [o_right, y, right - o_right, h],
        (_, true) if o_right >= right => [x, y, o[0] - x, h],
        _ => r,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_window_leaves_to_see() {
        // Against every pixel: nothing that shows may be left out.
        let r = [4, 3, 12, 10];
        let inside =
            |a: Area, x: i32, y: i32| x >= a[0] && x < a[0] + a[2] && y >= a[1] && y < a[1] + a[3];
        for x in -2..18 {
            for y in -2..16 {
                for (w, h) in [(5, 5), (12, 10), (16, 14), (30, 6), (6, 30), (30, 30)] {
                    let radius = 2;
                    let seen = left(r, [x, y, w, h], radius);
                    for px in 0..20 {
                        for py in 0..18 {
                            let solid = inside([x, y + radius, w, h - 2 * radius], px, py)
                                || inside([x + radius, y, w - 2 * radius, h], px, py);
                            let shows = inside(r, px, py) && !solid;
                            assert!(!shows || inside(seen, px, py), "{x} {y} {w} {h}: {px} {py}");
                            assert!(inside(r, px, py) || !inside(seen, px, py));
                        }
                    }
                }
            }
        }
        assert_eq!(left(r, [0, 0, 40, 40], 2)[2..], [0, 0]);
        assert_eq!(left(r, [0, 0, 40, 8], 1), [4, 8, 12, 5]);
        // A corner bitten off leaves no rectangle: all of it is drawn.
        assert_eq!(left(r, [0, 0, 8, 8], 1), r);
    }

    #[test]
    fn the_cards_meter() {
        assert_eq!(
            gpu_worked("engines worked 1200 us\nprograms open 0"),
            Some(1200)
        );
        assert_eq!(gpu_worked("programs open 0 done 0 refused 0\n"), None);
        assert_eq!(gpu_worked(""), None);
        assert_eq!(gpu_percent((0, 0), (250_000, 1000)), 25);
        assert_eq!(gpu_percent((250_000, 1000), (250_000, 2000)), 0);
        assert_eq!(gpu_percent((250_000, 1000), (250_100, 2000)), 1);
        // The driver was replaced, the clock stood still, too much.
        assert_eq!(gpu_percent((250_000, 1000), (10_000, 2000)), 1);
        assert_eq!(gpu_percent((0, 5), (99, 5)), 10);
        assert_eq!(gpu_percent((0, 0), (u64::MAX, 1)), 100);
    }

    fn check(w: i32, text_w: i32, agent: bool) -> Title {
        let t = title(w, text_w, agent);
        if let Some(i) = t.icon {
            assert!(i >= LEFT && i + ICON + GAP <= t.text, "{:?}", t);
        }
        assert!(t.text >= LEFT && t.room >= 0 && t.room <= text_w, "{:?}", t);
        assert!(t.text + t.room <= (w - RIGHT_PAD).max(LEFT + ICON + GAP));
        t
    }

    #[test]
    fn a_wide_window_shows_everything_in_the_middle() {
        let t = check(820, 70, false);
        assert_eq!(t.room, 70);
        assert_eq!(t.icon, Some((820 - ICON - GAP - 70) / 2));
    }

    #[test]
    fn an_agents_icon_never_gives_way() {
        for w in [160, 180, 240, 300, 320, 344, 400, 500, 820, 1280] {
            for text_w in [0, 30, 80, 200, 600, 2000] {
                assert!(check(w, text_w, true).icon.is_some());
                check(w, text_w, false);
            }
        }
    }

    #[test]
    fn narrow_windows_cut_the_title_then_drop_the_icon() {
        let t = check(320, 300, false);
        assert!(t.icon.is_some() && t.room > 0 && t.room < 300);
        assert_eq!(check(180, 300, false).icon, None);
    }

    // The top bar as the desktop measures it (Readex Pro, roughly).
    const MENUS_EN: [i32; 4] = [110, 68, 72, 88];
    const NAME_END: i32 = 150;
    const CLOCK_SHORT: i32 = 62;
    const DATE: i32 = 86;
    const METERS: i32 = 156;
    // Separator, battery, Wi-Fi, keyboard: what always shows beside the time.
    const FIXED: i32 = 10 + CLOCK_SHORT + 22 + 74 + 34 + 46;
    const BADGE: i32 = 190;

    fn check_bar(w: i32, right: i32, meters: i32) -> Bar {
        let b = bar(w, NAME_END, &MENUS_EN, right, meters, DATE);
        let m: i32 = MENUS_EN[..b.menus].iter().sum();
        let used = NAME_END
            + m
            + BAR_GAP
            + right
            + if b.meters { meters } else { 0 }
            + if b.date { DATE } else { 0 };
        // It fits, or nothing more could give way.
        assert!(
            used <= w || (b.menus == 0 && !b.meters && !b.date),
            "{w}: {b:?}"
        );
        // The meters go before the date, the date before any menu.
        assert!(!b.meters || b.date, "{w}: {b:?}");
        assert!(b.date || b.menus < 4 || !b.meters, "{w}: {b:?}");
        if b.menus < 4 {
            assert!(!b.meters && !b.date, "{w}: {b:?}");
        }
        b
    }

    #[test]
    fn a_wide_bar_shows_everything() {
        let b = check_bar(1280, FIXED, METERS);
        assert_eq!(
            b,
            Bar {
                menus: 4,
                meters: true,
                date: true
            }
        );
        // With the agents' badge too.
        let b = check_bar(1366, FIXED + BADGE, METERS);
        assert_eq!(
            b,
            Bar {
                menus: 4,
                meters: true,
                date: true
            }
        );
    }

    #[test]
    fn the_meters_give_way_first_then_the_date_then_menus() {
        let b = check_bar(1024, FIXED + BADGE, METERS);
        assert!(!b.meters);
        for w in (300..=1920).step_by(7) {
            for right in [FIXED, FIXED + BADGE] {
                for meters in [0, METERS] {
                    check_bar(w, right, meters);
                }
            }
        }
        // Off in Settings: never shown, whatever the room.
        assert!(!check_bar(1920, FIXED, 0).meters);
        // 800 wide with the badge: the menus give way, the badge does not
        // (it is in `right`, which nothing here removes).
        let b = check_bar(800, FIXED + BADGE, METERS);
        assert!(b.menus < 4 && !b.meters && !b.date);
    }

    #[test]
    fn processor_ticks() {
        let t = "cpu ticks: busy 1520  idle 98480  (98% idle)\nnaps (10 ms each): epoll 3\n";
        assert_eq!(cpu_ticks(t), Some((1520, 98480)));
        assert_eq!(cpu_ticks("nothing\n"), None);
        assert_eq!(cpu_ticks("cpu ticks: busy x  idle 3\n"), None);
        assert_eq!(cpu_percent((1000, 9000), (1250, 9750)), 25);
        assert_eq!(cpu_percent((5, 5), (5, 5)), 0);
        // A counter that went back (it cannot, but): no nonsense.
        assert!(cpu_percent((9000, 9000), (10, 10)) <= 100);
    }

    #[test]
    fn buttons_do_not_overlap_and_end_before_the_title() {
        for k in 0..BUTTON_X.len() {
            let x = BUTTON_X[k];
            assert!(x - BUTTON_HIT >= 8, "the first button is clear of the edge");
            assert!(BUTTON_HALF < BUTTON_HIT);
            if k + 1 < BUTTON_X.len() {
                assert!(x + BUTTON_HIT <= BUTTON_X[k + 1] - BUTTON_HIT);
            }
        }
        assert!(BUTTON_X[2] + BUTTON_HIT < LEFT);
    }
}
