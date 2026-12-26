// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

// Bake the Sefar icons once on the host: each app on a tile of its own
// colour, with a white glyph (docs/design/color-icons). No floating point,
// vector parser, asset I/O or icon cache allocations in the desktop paint loop.
#[path = "src/icons.rs"]
mod icons;
use Icon::*;
use icons::{Icon, SIZES};

const WHITE: u32 = 0xffffff;

type Pt = (f32, f32);

fn mix(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0., 1.);
    let ch =
        |i: u32| (((a >> i) & 255) as f32 * (1. - t) + ((b >> i) & 255) as f32 * t).round() as u32;
    ch(16) << 16 | ch(8) << 8 | ch(0)
}

/// The tile's colours, top and bottom.
fn tile(icon: Icon) -> (u32, u32) {
    match icon {
        Apps => (0xffffff, 0xdfe6f0),
        Files | Display => (0x66bbff, 0x2c78f0),
        Terminal => (0x2a3d68, 0x0f1a33),
        Agent => (0xc9a8ff, 0x8e5cf0),
        Security => (0x5be38e, 0x16a34a),
        Monitor => (0x2b384d, 0x0d131d),
        Activity | Sound => (0xff8fb0, 0xe5446f),
        Settings | Appearance => (0x8d95ff, 0x4b45d6),
        Install | Language => (0x3fe0cf, 0x0c9488),
        Browser | About => (0xffb560, 0xf26a1b),
        Users => (0xffcf5c, 0xe38a00),
        App => (0x9db0cc, 0x53657f),
        Editor => (0xffdf70, 0xe79a06),
        Images => (0xc3ea6a, 0x5e9e17),
        Screenshot => (0xff9a8b, 0xe0412f),
    }
}

/// Is (x, y) in the rounded rectangle at (a, b), w by h, corners of radius r?
fn rrect(x: f32, y: f32, a: f32, b: f32, w: f32, h: f32, r: f32) -> bool {
    let i = (a + r - x).max(x - a - w + r).max(0.);
    let j = (b + r - y).max(y - b - h + r).max(0.);
    i * i + j * j <= r * r
}

/// Signed distance from (x, y) to that rounded rectangle's edge.
fn edge(x: f32, y: f32, a: f32, b: f32, w: f32, h: f32, r: f32) -> f32 {
    let i = (x - a - w / 2.).abs() - (w / 2. - r);
    let j = (y - b - h / 2.).abs() - (h / 2. - r);
    (i.max(0.).powi(2) + j.max(0.).powi(2)).sqrt() + i.max(j).min(0.) - r
}

/// Distance from (x, y) to the segment from a to b.
fn dist(x: f32, y: f32, a: Pt, b: Pt) -> f32 {
    let (i, j) = (b.0 - a.0, b.1 - a.1);
    let t = (((x - a.0) * i + (y - a.1) * j) / (i * i + j * j).max(1e-9)).clamp(0., 1.);
    ((x - a.0 - i * t).powi(2) + (y - a.1 - j * t).powi(2)).sqrt()
}

/// Is (x, y) within r of the line through these points?
fn near(line: &[Pt], x: f32, y: f32, r: f32) -> bool {
    line.windows(2).any(|w| dist(x, y, w[0], w[1]) <= r)
}

/// Is (x, y) inside the shape these points close? (even-odd)
fn inside(shape: &[Pt], x: f32, y: f32) -> bool {
    let mut odd = false;
    let mut j = shape.len() - 1;
    for i in 0..shape.len() {
        let ((xi, yi), (xj, yj)) = (shape[i], shape[j]);
        if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
            odd = !odd;
        }
        j = i;
    }
    odd
}

/// Is (x, y) within r of the arc about (cx, cy) through `end` and its mirror
/// below, on the right side, with round ends? (the sound waves)
fn wave(x: f32, y: f32, cx: f32, cy: f32, end: Pt, r: f32) -> bool {
    let big = ((end.0 - cx).powi(2) + (end.1 - cy).powi(2)).sqrt();
    let (dx, dy) = (x - cx, y - cy);
    let on = ((dx * dx + dy * dy).sqrt() - big).abs() <= r
        && dx > 0.
        && dy.abs() <= dx * (cy - end.1).abs() / (end.0 - cx);
    on || dist(x, y, end, end) <= r
        || dist(x, y, (end.0, 2. * cy - end.1), (end.0, 2. * cy - end.1)) <= r
}

/// Points along a cubic curve from p0, p0 left out.
fn cubic(out: &mut Vec<Pt>, p0: Pt, p1: Pt, p2: Pt, p3: Pt) {
    for k in 1..=24 {
        let t = k as f32 / 24.;
        let u = 1. - t;
        let (a, b, c, d) = (u * u * u, 3. * u * u * t, 3. * u * t * t, t * t * t);
        out.push((
            a * p0.0 + b * p1.0 + c * p2.0 + d * p3.0,
            a * p0.1 + b * p1.1 + c * p2.1 + d * p3.1,
        ));
    }
}

/// A quadratic curve from p0 through p1's pull to p2, as points.
fn quad(p0: Pt, p1: Pt, p2: Pt) -> Vec<Pt> {
    (0..=16)
        .map(|k| {
            let t = k as f32 / 16.;
            let u = 1. - t;
            (
                u * u * p0.0 + 2. * u * t * p1.0 + t * t * p2.0,
                u * u * p0.1 + 2. * u * t * p1.1 + t * t * p2.1,
            )
        })
        .collect()
}

/// Cubic curves from `start`, each given by its other three points.
fn path(start: Pt, curves: &[[Pt; 3]]) -> Vec<Pt> {
    let mut out = vec![start];
    let mut at = start;
    for &[a, b, c] in curves {
        cubic(&mut out, at, a, b, c);
        at = c;
    }
    out
}

/// A four-pointed star with curved sides, r from its centre to each point.
fn star(cx: f32, cy: f32, r: f32) -> Vec<Pt> {
    // The side from the top point to the right one; the others are it turned.
    let mut side = [(0., -1.), (0.089, -0.452), (0.452, -0.089), (1., 0.)];
    let at = |(u, v): Pt| (cx + u * r, cy + v * r);
    let mut out = vec![at(side[0])];
    for _ in 0..4 {
        cubic(&mut out, at(side[0]), at(side[1]), at(side[2]), at(side[3]));
        side = side.map(|(u, v)| (-v, u));
    }
    out
}

/// The curved shapes, flattened once.
struct Art {
    star: Vec<Pt>,
    spark: Vec<Pt>,
    upper: Vec<Pt>,
    lower: Vec<Pt>,
    speaker: Vec<Pt>,
    shoulders: Vec<Pt>,
    shield: Vec<Pt>,
    body: Vec<Pt>,
    arms: [Vec<Pt>; 2],
}

impl Art {
    fn new() -> Art {
        let mut speaker = vec![
            (14.5, 26.5),
            (22., 26.5),
            (31., 18.5),
            (31., 45.5),
            (22., 37.5),
            (14.5, 37.5),
        ];
        speaker.push(speaker[0]);
        let mut shield = vec![(32., 13.5), (47.5, 19.2), (47.5, 29.8)];
        cubic(
            &mut shield,
            (47.5, 29.8),
            (47.5, 40.1),
            (40.9, 47.8),
            (32., 51.),
        );
        cubic(
            &mut shield,
            (32., 51.),
            (23.1, 47.8),
            (16.5, 40.1),
            (16.5, 29.8),
        );
        shield.push((16.5, 19.2));
        let mut body = quad((86., 84.), (100., 79.), (114., 84.));
        body.extend([(109., 130.), (91., 130.)]);
        Art {
            star: star(30., 31.7, 15.7),
            spark: star(45., 18.4, 5.4),
            // The Sefar mark (ports/chromium/ui/sefar.svg), its two waves.
            upper: path(
                (13., 48.),
                &[
                    [(44., 50.), (70., 5.), (104., 1.)],
                    [(138., -3.), (162., 17.), (185., 34.)],
                    [(119., 19.), (74., 103.), (13., 48.)],
                ],
            ),
            lower: path(
                (0., 91.),
                &[
                    [(79., 117.), (108., 11.), (176., 84.)],
                    [(134., 78.), (90., 170.), (0., 91.)],
                ],
            ),
            speaker,
            shoulders: path(
                (16.5, 48.),
                &[
                    [(18.1, 39.2), (24.3, 34.6), (32., 34.6)],
                    [(39.7, 34.6), (45.9, 39.2), (47.5, 48.)],
                ],
            ),
            shield,
            // The figure (docs/design/sefar/sefar-icon.svg): body and arms.
            body,
            arms: [
                quad((89., 90.), (70., 82.), (60., 58.)),
                quad((111., 90.), (130., 82.), (140., 58.)),
            ],
        }
    }
}

/// What the glyph paints at (x, y) of the design's 64 unit square: colour
/// and opacity.
fn glyph(icon: Icon, art: &Art, x: f32, y: f32) -> Option<(u32, f32)> {
    let white: Option<(u32, f32)> = Some((WHITE, 1.));
    let disc = |a: f32, b: f32, r: f32| (x - a) * (x - a) + (y - b) * (y - b) <= r * r;
    let line = |a: f32, b: f32, c: f32, d: f32, r: f32| dist(x, y, (a, b), (c, d)) <= r;
    let rr = |a: f32, b: f32, w: f32, h: f32, r: f32| rrect(x, y, a, b, w, h, r);
    match icon {
        Apps => {
            for (a, b, c) in [
                (17., 17., 0x3b82f6),
                (34., 17., 0xf97316),
                (17., 34., 0x22c55e),
                (34., 34., 0xec4899),
            ] {
                if rr(a, b, 13., 13., 3.6) {
                    return Some((c, 1.));
                }
            }
        }
        Files => {
            if rr(13., 25., 38., 22., 3.) {
                return white;
            }
            let tab = rr(13., 17., 15., 10., 3.)
                || ((26. ..=33.).contains(&x) && y >= 17. + (x - 26.6).max(0.) * 0.74 && y <= 25.);
            if tab || rr(13., 21., 38., 25., 3.) {
                return Some((WHITE, 0.6));
            }
        }
        Terminal => {
            if line(19., 23., 28., 32., 2.6) || line(28., 32., 19., 41., 2.6) {
                return Some((0x5cf29c, 1.));
            }
            if line(32., 42., 45., 42., 2.6) {
                return Some((WHITE, 0.92));
            }
        }
        Agent => {
            if inside(&art.star, x, y) {
                return white;
            }
            if inside(&art.spark, x, y) {
                return Some((WHITE, 0.9));
            }
        }
        // Drawn whole by `pulse`.
        Monitor => {}
        Activity => {
            for b in [21., 32., 43.] {
                if disc(20., b, 3.3) || line(28.5, b, 46., b, 2.4) {
                    return white;
                }
            }
        }
        Settings => {
            let knobs = [(39., 21.), (25., 32.), (34., 43.)];
            for (a, b) in knobs {
                if disc(a, b, 2.1) {
                    return Some((0x5b57e0, 1.));
                }
            }
            for (a, b) in knobs {
                if disc(a, b, 5.8) {
                    return white;
                }
            }
            for (_, b) in knobs {
                if line(16., b, 48., b, 2.) {
                    return Some((WHITE, 0.8));
                }
            }
        }
        Install => {
            let tray = (edge(x, y, 15.5, 25., 33., 23., 4.5).abs() <= 2.6 && y >= 38.5)
                || disc(15.5, 38.5, 2.6)
                || disc(48.5, 38.5, 2.6);
            if tray
                || line(32., 14.5, 32., 35., 2.6)
                || line(22.5, 26.5, 32., 36., 2.6)
                || line(32., 36., 41.5, 26.5, 2.6)
            {
                return white;
            }
        }
        Browser => {
            let (u, v) = ((x - 10.5) / 0.2312, (y - 18.5) / 0.2312);
            if inside(&art.lower, u, v) {
                return white;
            }
            if inside(&art.upper, u, v) {
                return Some((WHITE, 0.72));
            }
        }
        Appearance => {
            let d = ((x - 32.).powi(2) + (y - 32.).powi(2)).sqrt();
            if (d - 14.5).abs() <= 2.5 || (x >= 32. && d <= 14.5) {
                return white;
            }
        }
        Display => {
            if edge(x, y, 13.5, 16.5, 37., 24.5, 4.).abs() <= 2.5
                || line(32., 41., 32., 48., 2.5)
                || line(23.5, 48.5, 40.5, 48.5, 2.5)
            {
                return white;
            }
        }
        Sound => {
            if inside(&art.speaker, x, y)
                || near(&art.speaker, x, y, 1.25)
                || wave(x, y, 30.8586, 32., (38., 25.), 2.4)
                || wave(x, y, 31.5527, 32., (43.8, 19.5), 2.4)
            {
                return white;
            }
        }
        Language => {
            let (dx, dy) = (x - 32., y - 32.);
            let d = (dx * dx + dy * dy).sqrt();
            // The meridian: an ellipse 6.5 by 15, by its distance to first order.
            let q = ((dx / 6.5).powi(2) + (dy / 15.).powi(2)).sqrt();
            let g = ((dx / 42.25).powi(2) + (dy / 225.).powi(2)).sqrt();
            let meridian = g > 1e-6 && (q - 1.).abs() * q / g <= 2.;
            if (d - 15.).abs() <= 2.3 || meridian || line(17.5, 32., 46.5, 32., 2.) {
                return white;
            }
        }
        Users => {
            if disc(32., 23.5, 8.5) || inside(&art.shoulders, x, y) {
                return white;
            }
        }
        Security => {
            if line(25.2, 31.6, 30.1, 36.5, 2.3) || line(30.1, 36.5, 39.1, 26.7, 2.3) {
                return Some((0x16a34a, 1.));
            }
            if inside(&art.shield, x, y) {
                return white;
            }
        }
        About => {
            let (u, v) = (100. + (x - 32.) / 0.262, 100. + (y - 33.5) / 0.262);
            if (u - 100.).powi(2) + (v - 56.).powi(2) <= 22. * 22.
                || inside(&art.body, u, v)
                || near(&art.arms[0], u, v, 5.)
                || near(&art.arms[1], u, v, 5.)
                || dist(u, v, (95., 128.), (89., 166.)) <= 5.
                || dist(u, v, (105., 128.), (111., 166.)) <= 5.
            {
                return white;
            }
        }
        App => {
            if rr(18., 25., 28., 18., 2.) {
                return Some((WHITE, 0.35));
            }
            if rr(14., 17., 36., 30., 4.5) {
                return white;
            }
        }
        // docs/design/basic-apps/{editor,images,screenshot}.svg
        Editor => {
            let pencil = [
                (48.6, 20.9),
                (50.2, 20.8),
                (51.6, 21.6),
                (52.9, 22.9),
                (53.8, 24.4),
                (53.7, 25.9),
                (52.9, 27.2),
                (36.2, 43.9),
                (29.2, 45.6),
                (30.9, 38.6),
                (47.3, 21.6),
            ];
            if inside(&pencil, x, y) {
                return white;
            }
            for (b, end) in [(24., 34.5), (31.5, 30.5), (39., 25.5)] {
                if line(18.5, b, end, b, 1.5) {
                    return Some((0xe79a06, 1.));
                }
            }
            if rr(12., 15., 30., 35., 3.) {
                return Some((WHITE, 0.6));
            }
        }
        Images => {
            let front = [
                (10., 44.3),
                (10.2, 43.3),
                (23.1, 24.2),
                (24.3, 23.1),
                (25.6, 22.9),
                (26.9, 23.1),
                (28.1, 24.2),
                (40.8, 43.3),
                (41.1, 45.2),
                (40.3, 46.6),
                (38.9, 47.),
                (12.1, 47.),
                (10.7, 46.5),
            ];
            if inside(&front, x, y) {
                return white;
            }
            let back = [
                (30., 47.),
                (41.4, 32.4),
                (42.4, 31.6),
                (43.5, 31.4),
                (44.6, 31.6),
                (45.5, 32.4),
                (54., 43.6),
                (54.3, 45.4),
                (53.6, 46.6),
                (52.3, 47.),
            ];
            if inside(&back, x, y) {
                return Some((WHITE, 0.6));
            }
            if disc(42., 22.5, 5.2) {
                return Some((WHITE, 0.75));
            }
        }
        Screenshot => {
            let (i, j) = ((x - 32.).abs(), (y - 32.).abs());
            let corner = edge(x, y, 14., 14., 36., 36., 3.).abs() <= 2.2 && i >= 9. && j >= 9.;
            // The round ends of the four corners, folded into one.
            let ends = [(18f32, 9f32), (9., 18.)];
            let round = ends
                .iter()
                .any(|(a, b)| (i - a).powi(2) + (j - b).powi(2) <= 2.2 * 2.2);
            if corner || round || disc(32., 32., 8.5) {
                return white;
            }
        }
    }
    None
}

/// System Monitor's lit line on a dark grid, over the tile's colour `c`
/// (docs/design/monitor/icon-1.svg).
fn pulse(mut c: u32, x: f32, y: f32) -> u32 {
    const LINE: [Pt; 10] = [
        (4., 36.),
        (17., 36.),
        (21., 31.),
        (25., 36.),
        (28., 38.5),
        (33., 13.),
        (38.5, 52.),
        (42.5, 31.),
        (45.5, 36.),
        (60., 36.),
    ];
    for at in [12., 22., 32., 42., 52.] {
        if (x - at).abs() <= 0.35 || (y - at).abs() <= 0.35 {
            c = mix(c, 0x9db4d6, 0.16);
        }
    }
    let away = LINE
        .windows(2)
        .map(|p| dist(x, y, p[0], p[1]))
        .fold(f32::MAX, f32::min);
    // The light around it falls off as a blur of 2.4 units does.
    c = mix(
        c,
        0x4c93ff,
        0.5 * (-((away - 1.5).max(0.) / 3.6).powi(2)).exp(),
    );
    if away <= 1.9 {
        let t = (x - 4.) / 56.;
        c = if t < 0.55 {
            mix(0x3b82f6, 0x7db2ff, t.max(0.) / 0.55)
        } else {
            mix(0x7db2ff, 0x5be3b0, ((t - 0.55) / 0.45).min(1.))
        };
    }
    if edge(x, y, 0., 0., 64., 64., 14.5) > -1.8 {
        c = mix(c, WHITE, 0.5 - 0.44 * y / 64.);
    }
    c
}

// Coordinates in a 100 unit square; the glyphs are drawn in the design's
// 64 unit square.
fn sample(icon: Icon, art: &Art, x: f32, y: f32) -> Option<u32> {
    if !rrect(x, y, 1., 1., 98., 98., 21.) {
        return None;
    }
    let (top, bottom) = tile(icon);
    let mut c = mix(top, bottom, y / 100.);
    if icon == Monitor {
        return Some(pulse(c, x * 0.64, y * 0.64));
    }
    // A sheen over the upper half, and a thin light edge (darker on white).
    if y < 50. {
        c = mix(c, WHITE, 0.26 * (1. - y / 50.));
    }
    if !rrect(x, y, 3., 3., 94., 94., 19.) {
        c = if icon == Apps {
            mix(c, 0x0f172a, 0.1)
        } else {
            mix(c, WHITE, 0.2)
        };
    }
    // The glyph, over its soft shadow.
    let (gx, gy) = (x * 0.64, y * 0.64);
    let shade = [0.5, 1.2, 1.9]
        .into_iter()
        .filter(|d| glyph(icon, art, gx, gy - d).is_some())
        .count();
    c = mix(c, 0, 0.06 * shade as f32);
    if let Some((g, a)) = glyph(icon, art, gx, gy) {
        c = mix(c, g, a);
    }
    Some(c)
}

fn main() {
    println!("cargo:rerun-if-changed=src/icons.rs");
    println!("cargo:rerun-if-changed=build.rs");
    let art = Art::new();
    let mut out = Vec::new();
    for (index, icon) in [
        Files, Browser, Settings, Display, Sound, Terminal, Users, Security, Appearance, Language,
        Agent, Monitor, Activity, Install, App, Apps, About, Editor, Images, Screenshot,
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(index, icon as usize);
        for n in SIZES {
            for y in 0..n {
                for x in 0..n {
                    let coord = |i: usize, j| (i as f32 + (j as f32 + 0.5) / 4.) * 100. / n as f32;
                    let mut sum = [0u32; 3];
                    let mut count = 0u32;
                    for j in 0..4 {
                        for i in 0..4 {
                            if let Some(c) = sample(icon, &art, coord(x, i), coord(y, j)) {
                                for (s, shift) in sum.iter_mut().zip([16, 8, 0]) {
                                    *s += (c >> shift) & 255
                                }
                                count += 1;
                            }
                        }
                    }
                    out.extend(sum.map(|v| (v / count.max(1)) as u8));
                    out.push(((count * 255 + 8) / 16) as u8);
                }
            }
        }
    }
    std::fs::write(
        std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("icons.rgba"),
        out,
    )
    .unwrap();
}
