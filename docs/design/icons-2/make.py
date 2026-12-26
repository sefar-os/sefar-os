#!/usr/bin/env python3
"""Draws two proposed sets of icons for the apps (SVG files):
`mac`, built as macOS icons are, and `windows`, as Windows 11's are. The
drawings are our own. The Sefar icon is not part of it.
Usage: make.py   (writes beside itself)"""
import math, os
HERE = os.path.dirname(os.path.abspath(__file__))
APPS = ["calculator", "clipboard", "editor", "images", "screenshot"]
SYSTEM = ["files", "browser", "terminal", "settings", "monitor", "activity", "assistant", "users", "security",
          "appearance", "language", "display", "sound", "install", "launcher", "app"]


def lin(i, *stops, to=(0, 1)):
    n = len(stops) - 1
    return (f'<linearGradient id="{i}" x1="0" y1="0" x2="{to[0]}" y2="{to[1]}">'
            + "".join(f'<stop offset="{k/n:.2f}" stop-color="{c}"/>' for k, c in enumerate(stops)) + "</linearGradient>")


def shadow(i, dy, blur, opacity, colour="#0a1020"):
    return (f'<filter id="{i}" x="-30%" y="-30%" width="160%" height="170%"><feDropShadow dx="0" dy="{dy}" '
            f'stdDeviation="{blur}" flood-color="{colour}" flood-opacity="{opacity}"/></filter>')


def svg(defs, body):
    return ('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 128 128" width="128" height="128">'
            f'<defs>{defs}</defs>{body}</svg>')


def squircle(a, b, size, r=None):
    """A square whose straight sides ease into its corners, not arcs."""
    r = size * .235 if r is None else r
    # One corner, from the side into the next: distances from it, in radii.
    side = [(1.5287, 0), (1.0885, 0), (.8684, 0), (.6699, .0655), (.6315, .0749),
            (.3728, .1691), (.1691, .3728), (.0749, .6315), (0, .8684), (0, 1.0885), (0, 1.5287)]
    out = []
    for k in range(4):
        p = []
        for u, v in side:
            x, y = size - u * r, v * r  # the top right corner
            for _ in range(k):
                x, y = size - y, x  # a quarter turn clockwise
            p.append(f"{a+x:.2f} {b+y:.2f}")
        out.append(f"{'L' if k else 'M'}{p[0]}C{p[1]} {p[2]} {p[3]}L{p[4]}C{p[5]} {p[6]} {p[7]}C{p[8]} {p[9]} {p[10]}")
    return "".join(out) + "z"


# ---- The Mac way: every icon the same tile with a margin round it, lit from
# above, and the tile itself is the thing: real materials, fine shadows.
TILE = squircle(9, 7, 110)


def mac(defs, body, over=""):
    return svg(shadow("out", 2.5, 2.6, .36) + shadow("in", 1.2, 1.3, .32) + shadow("far", 2.5, 2.4, .4)
               + f'<clipPath id="tile"><path d="{TILE}"/></clipPath>'
               + lin("rim", "#ffffffcc", "#ffffff22", "#00000022") + defs,
               f'<path d="{TILE}" fill="#888" filter="url(#out)"/><g clip-path="url(#tile)">{body}</g>'
               f'<path d="{squircle(9.6, 7.6, 108.8)}" fill="none" stroke="url(#rim)" stroke-width="1.2"/>{over}')


def keys(xs, ys, w, h, r, fill):
    return "".join(f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{r}" fill="{fill}"/>' for y in ys for x in xs)


MAC = {
    "calculator": mac(
        lin("body", "#F7F8FA", "#C9CED8") + lin("lcd", "#1C2B3A", "#33495D") + lin("key", "#FFFFFF", "#E6E9EF")
        + lin("dark", "#6A7688", "#4A5567") + lin("eq", "#4AA3FF", "#1467E8"),
        '<rect width="128" height="128" fill="url(#body)"/>'
        '<rect x="21" y="18" width="86" height="28" rx="8" fill="#fff"/><rect x="21" y="17" width="86" height="28" rx="8" fill="url(#lcd)"/>'
        '<path d="M83 24v14M83 24l-5 4M91 24h7a0 0 0 0 1 0 0v7h-7v7h7" fill="none" stroke="#BFF3E0" stroke-width="3.400" stroke-linecap="round" stroke-linejoin="round"/>'
        '<g filter="url(#in)">' + keys([21, 43.500], [53, 73, 93], 19, 15, 5.5, "url(#key)")
        + keys([66], [53, 73, 93], 19, 15, 5.5, "url(#key)") + keys([88.5], [53], 19, 15, 5.5, "url(#dark)")
        + '<rect x="88.500" y="73" width="19" height="35" rx="6" fill="url(#eq)"/></g>'
        '<path d="M93.500 60.500h9M98 56v9" stroke="#fff" stroke-width="2.600" stroke-linecap="round"/>'
        '<path d="M93 87.500h10M93 93.500h10" stroke="#fff" stroke-width="2.800" stroke-linecap="round"/>'),
    "clipboard": mac(
        lin("board", "#B9773F", "#7C4419") + lin("paper", "#FFFFFF", "#EEF1F6") + lin("steel", "#FFFFFF", "#C3CAD5", "#8D97A6")
        + lin("ring", "#8D97A6", "#E9EDF3"),
        '<rect width="128" height="128" fill="url(#board)"/>'
        '<g filter="url(#in)"><rect x="26" y="27" width="76" height="100" rx="4" fill="#D8DEE8" transform="rotate(2.500 64 70)"/></g>'
        '<g filter="url(#in)"><rect x="26" y="27" width="76" height="100" rx="4" fill="url(#paper)"/></g>'
        '<g stroke="#B7C0CE" stroke-width="4.500" stroke-linecap="round"><path d="M37 53h54M37 66h54M37 79h54M37 92h32"/></g>',
        '<g filter="url(#far)"><path d="M41 37V27a7 7 0 0 1 7-7h6a10.500 10.500 0 0 1 20 0h6a7 7 0 0 1 7 7v10a3 3 0 0 1-3 3H44a3 3 0 0 1-3-3z" fill="url(#steel)"/></g>'
        '<circle cx="64" cy="19" r="4.200" fill="url(#ring)"/><circle cx="64" cy="19" r="2.700" fill="#5A3212"/><path d="M45 33h38" stroke="#7F8999" stroke-width="1.600" opacity=".6"/>'),
    "editor": mac(
        lin("paper", "#FFFFFF", "#EDEFF4") + lin("band", "#58B2FF", "#1F6FE5") + lin("pen", "#454D5E", "#141925", "#3A4252", to=(1, 0))
        + lin("gold", "#FFE7A3", "#D79A2B", "#FFE7A3", to=(1, 0)),
        '<rect width="128" height="128" fill="url(#paper)"/><rect width="128" height="31" fill="url(#band)"/><path d="M0 31.600h128" stroke="#0E3F92" stroke-width="1.200" opacity=".45"/>'
        '<g fill="#0E3F92" opacity=".55">' + "".join(f'<circle cx="{x}" cy="22.500" r="2.300"/>' for x in range(22, 112, 12)) + '</g>'
        '<g stroke="#D3DAE6" stroke-width="1.800"><path d="M0 50h128M0 67h128M0 84h128M0 101h128"/></g>'
        '<g stroke="#2D3850" stroke-width="4.600" stroke-linecap="round"><path d="M25 45h46M25 62h34M25 79h20"/></g>',
        '<g transform="rotate(38 84 72)" filter="url(#far)"><path d="M75 16a9 9 0 0 1 18 0v66H75z" fill="url(#pen)"/><rect x="75" y="40" width="18" height="5" fill="url(#gold)"/><rect x="88" y="18" width="3" height="27" rx="1.500" fill="url(#gold)"/><rect x="76" y="80" width="16" height="6" rx="1" fill="url(#gold)"/>'
        '<path d="M77 86h14c0 9-4 15-7 23-3-8-7-14-7-23z" fill="url(#gold)"/><path d="M84 93v14" stroke="#7A5210" stroke-width="1.300"/><circle cx="84" cy="93" r="1.700" fill="#7A5210"/></g>'),
    "images": mac(
        lin("sky", "#2F7FE0", "#8CC8F7", "#FFE0A8") + lin("d1", "#F5B25E", "#D9803A") + lin("d2", "#E08A3C", "#A34E1E")
        + lin("d3", "#7A3515", "#4E1E0C") + '<radialGradient id="sun"><stop offset="0" stop-color="#FFFDF0"/><stop offset=".55" stop-color="#FFF1B8"/><stop offset="1" stop-color="#FFE08A00"/></radialGradient>'
        '<clipPath id="pic"><path d="' + squircle(17, 15, 94) + '"/></clipPath>',
        '<rect width="128" height="128" fill="#fff"/><g clip-path="url(#pic)"><rect width="128" height="128" fill="url(#sky)"/>'
        '<circle cx="84" cy="44" r="21" fill="url(#sun)"/><circle cx="84" cy="44" r="10" fill="#FFFBEA"/>'
        '<path d="M0 82C22 70 34 58 47 56c14 6 30 20 81 14v60H0z" fill="url(#d1)"/><path d="M47 56c4 12-6 20-1 32s-16 22-16 42H0V82C22 70 34 58 47 56z" fill="#FFCF86" opacity=".55"/>'
        '<path d="M0 112c26-2 52-32 84-34 18 6 26 12 44 12v40H0z" fill="url(#d2)"/><path d="M84 78c-6 14 8 20-2 34-4 6-6 10-6 18h52V90c-18 0-26-6-44-12z" fill="url(#d3)" opacity=".62"/></g>'
        '<path d="' + squircle(17, 15, 94) + '" fill="none" stroke="#000" stroke-opacity=".16" stroke-width="1.200"/>'),
    "screenshot": mac(
        lin("bez", "#69738A", "#2A3140") + lin("wall", "#6D5BF0", "#B455DE", "#FF8E6E", to=(1, 1)),
        '<rect width="128" height="128" fill="url(#bez)"/><path d="' + squircle(15, 13, 98) + '" fill="url(#wall)"/>'
        '<path d="' + squircle(15, 13, 98) + '" fill="#0B0F1C" fill-opacity=".3"/>'
        '<clipPath id="cut"><rect x="33" y="33" width="62" height="54" rx="2"/></clipPath><g clip-path="url(#cut)"><path d="' + squircle(16, 14, 96) + '" fill="url(#wall)"/><path d="M33 33h62v54H33z" fill="#fff" opacity=".3"/></g>'
        '<g fill="none" stroke="#fff" stroke-width="5.500" stroke-linecap="round" stroke-linejoin="round" filter="url(#in)"><path d="M33 47V33h14M81 33h14v14M95 73v14H81M47 87H33V73"/></g>'
        '<g stroke="#fff" stroke-width="3" stroke-linecap="round"><path d="M64 52v16M56 60h16"/></g>'),
}


# ---- The Windows way: no tile. Each has its own outline, made of a few thick
# sheets of one colour family laid over each other, lit from the top left.
def win(defs, body):
    return svg(shadow("s", 2, 2.2, .30) + shadow("t", 1.6, 1.8, .34) + defs, body)


S = '<g filter="url(#s)">'
T = '<g filter="url(#t)">'
WINDOWS = {
    "calculator": win(
        lin("a", "#2B7BD6", "#123E8A", to=(1, 1)) + lin("b", "#9BE3FF", "#4FB7F5", to=(1, 1)) + lin("c", "#FFFFFF", "#CFE6FB", to=(1, 1)) + lin("d", "#FFC861", "#F28A1C", to=(1, 1)),
        S + '<rect x="20" y="7" width="88" height="112" rx="13" fill="url(#a)"/></g>'
        + T + '<path d="M20 20A13 13 0 0 1 33 7h62a13 13 0 0 1 13 13v24H20z" fill="url(#b)"/></g>'
        '<path d="M82 26h14" stroke="#0F3B82" stroke-width="7" stroke-linecap="round"/>'
        + T + keys([31, 55.500], [54, 74.500, 95], 17, 14, 4, "url(#c)") + '<rect x="80" y="54" width="17" height="14" rx="4" fill="url(#b)"/><rect x="80" y="74.500" width="17" height="34.500" rx="4" fill="url(#d)"/></g>'),
    "clipboard": win(
        lin("a", "#12A594", "#066A6E", to=(1, 1)) + lin("b", "#FFFFFF", "#CDEFEA", to=(1, 1)) + lin("c", "#A9F3DF", "#3FC9B4", to=(1, 1)) + lin("d", "#5BD9C5", "#149C8E", to=(1, 1)),
        S + '<rect x="14" y="14" width="78" height="104" rx="12" fill="url(#a)"/></g>'
        + T + '<path d="M35 23V17a7 7 0 0 1 7-7h22a7 7 0 0 1 7 7v6a5 5 0 0 1-5 5H40a5 5 0 0 1-5-5z" fill="url(#c)"/></g>'
        + '<path d="M28 44h30M28 60h16" stroke="#A9F3DF" stroke-width="6.500" stroke-linecap="round" opacity=".75"/>'
        + T + '<path d="M46 58a9 9 0 0 1 9-9h32l27 27v35a9 9 0 0 1-9 9H55a9 9 0 0 1-9-9z" fill="url(#b)"/></g>'
        + '<path d="M87 49l27 27H94a7 7 0 0 1-7-7z" fill="url(#d)"/><path d="M59 74h16M59 88h42M59 102h42" stroke="#149C8E" stroke-width="6.500" stroke-linecap="round"/>'),
    "editor": win(
        lin("a", "#FFFFFF", "#D5E4FA", to=(1, 1)) + lin("b", "#7FB9FF", "#2A6FE0", to=(1, 1)) + lin("p", "#FFD35C", "#F5871F", to=(1, 1)) + lin("q", "#E2571E", "#B0310F", to=(1, 1)),
        S + '<path d="M14 21A13 13 0 0 1 27 8h40l32 32v66a13 13 0 0 1-13 13H27a13 13 0 0 1-13-13z" fill="url(#a)"/></g>'
        + '<path d="M67 8l32 32H77a10 10 0 0 1-10-10z" fill="url(#b)"/><path d="M29 36h22M29 54h42M29 72h34M29 90h22" stroke="#4C8DF0" stroke-width="7" stroke-linecap="round"/>'
        + T + '<path d="M98 52a7.500 7.500 0 0 1 10.600 0l7.400 7.400a7.500 7.500 0 0 1 0 10.600l-37 37-18-18z" fill="url(#p)"/><path d="M61 89l18 18-21.500 7.500a3 3 0 0 1-4-4z" fill="#FFF0D4"/><path d="M55.700 104.400l7.900 7.900-6.100 2.200a3 3 0 0 1-4-4z" fill="#3A2A55"/><path d="M98 52a7.500 7.500 0 0 1 10.600 0l7.400 7.400a7.500 7.500 0 0 1 0 10.600l-6 6-18-18z" fill="url(#q)"/></g>'),
    "images": win(
        lin("k", "#3C62D8", "#1C2F8C", to=(1, 1)) + lin("a", "#BDEBFF", "#4DA8F6", to=(1, 1)) + lin("b", "#5B8DF5", "#2443B8", to=(1, 1)) + lin("c", "#5FE0D0", "#1590B8", to=(1, 1)) + lin("d", "#FFE27A", "#FF9F2E", to=(1, 1))
        + '<clipPath id="card"><rect x="8" y="26" width="98" height="90" rx="14"/></clipPath>',
        S + '<rect x="28" y="10" width="92" height="84" rx="14" fill="url(#k)"/></g>'
        + S + '<rect x="8" y="26" width="98" height="90" rx="14" fill="url(#a)"/></g><g clip-path="url(#card)">'
        + '<circle cx="80" cy="52" r="12" fill="url(#d)"/>'
        + T + '<path d="M8 100l30-37a10 10 0 0 1 15.500 0L98 118H8z" fill="url(#b)"/></g>'
        + T + '<path d="M44 118l25-28a10 10 0 0 1 15 0l24 27v4H44z" fill="url(#c)"/></g></g>'),
    "screenshot": win(
        lin("a", "#8F6BF7", "#4C28C4", to=(1, 1)) + lin("b", "#E9DDFF", "#B797FF", to=(1, 1)) + lin("c", "#FF9BC4", "#E0418F", to=(1, 1)) + lin("w", "#FFFFFF", "#E6DCFF", to=(1, 1)),
        S + '<rect x="6" y="14" width="102" height="80" rx="13" fill="url(#a)"/></g>'
        '<path d="M6 27A13 13 0 0 1 19 14h76a13 13 0 0 1 13 13v5H6z" fill="url(#b)"/><g fill="#5B35D0"><circle cx="19" cy="23" r="3"/><circle cx="29" cy="23" r="3"/><circle cx="39" cy="23" r="3"/></g>'
        + T + '<rect x="42" y="46" width="78" height="70" rx="11" fill="url(#c)"/></g>'
        '<path d="M56 71V63a4 4 0 0 1 4-4h8M94 59h8a4 4 0 0 1 4 4v8M106 91v8a4 4 0 0 1-4 4h-8M68 103h-8a4 4 0 0 1-4-4v-8" fill="none" stroke="url(#w)" stroke-width="6.500" stroke-linecap="round" stroke-linejoin="round"/><circle cx="81" cy="81" r="8.500" fill="#fff"/>'),
}

# ---- The rest of the system's apps, both ways.
def arc(x, y, r, a, b):
    """An arc round (x, y) from angle a to b, in degrees, 0 to the right."""
    p = [(x + r * math.cos(math.radians(d)), y + r * math.sin(math.radians(d))) for d in (a, b)]
    return f"M{p[0][0]:.1f} {p[0][1]:.1f}A{r} {r} 0 {int(b - a > 180)} 1 {p[1][0]:.1f} {p[1][1]:.1f}"


def sparkle(x, y, r, fill):
    k = r * .15
    return (f'<path fill="{fill}" d="M{x} {y-r}Q{x+k:.1f} {y-k:.1f} {x+r} {y}Q{x+k:.1f} {y+k:.1f} {x} {y+r}'
            f'Q{x-k:.1f} {y+k:.1f} {x-r} {y}Q{x-k:.1f} {y-k:.1f} {x} {y-r}z"/>')


def bust(x, y, r, fill):
    """A head and shoulders, down to the bottom of the picture."""
    return (f'<circle cx="{x}" cy="{y}" r="{r}" fill="{fill}"/><path fill="{fill}" d="M{x-r*1.95:.1f} 130v-{r*.6:.1f}'
            f'C{x-r*1.95:.1f} {y+r*1.75:.1f} {x-r:.1f} {y+r*1.3:.1f} {x} {y+r*1.3:.1f}S{x+r*1.95:.1f} {y+r*1.75:.1f} {x+r*1.95:.1f} {130-r*.6:.1f}v{r*.6:.1f}z"/>')


def cube(x, y, r, top, left, right):
    h = r * .5
    return (f'<path fill="{left}" d="M{x-r*.87:.1f} {y-h}V{y+h}L{x} {y+r}V{y}z"/><path fill="{right}" d="M{x+r*.87:.1f} {y-h}V{y+h}L{x} {y+r}V{y}z"/>'
            f'<path fill="{top}" d="M{x} {y-r}L{x+r*.87:.1f} {y-h}L{x} {y}L{x-r*.87:.1f} {y-h}z"/>')


# The Sefar Browser mark, its two waves (ports/chromium/ui/sefar.svg).
WAVE_DEFS = ('<linearGradient id="wf" x1="0" y1="1" x2=".38" y2="0"><stop stop-color="#662408"/><stop offset=".44" stop-color="#e57320"/><stop offset=".78" stop-color="#ffb656"/><stop offset="1" stop-color="#f18c30"/></linearGradient>'
             '<radialGradient id="wu" cx="49%" cy="55%" r="64%"><stop stop-color="#ffda86"/><stop offset=".36" stop-color="#ffa141"/><stop offset="1" stop-color="#aa390d"/></radialGradient>'
             '<linearGradient id="wh" x1=".25" x2=".85" y1=".26" y2=".67"><stop stop-color="#40190c"/><stop offset=".38" stop-color="#853310"/><stop offset="1" stop-color="#ef7a27"/></linearGradient>'
             '<linearGradient id="wg" x1=".3" x2=".58" y1=".14" y2="1"><stop stop-color="#ffb148"/><stop offset=".32" stop-color="#ffcb78"/><stop offset=".72" stop-color="#ff932e"/><stop offset="1" stop-color="#be4711"/></linearGradient>')
WAVES = ('<path d="M13 48C44 50 70 5 104 1S162 17 185 34C119 19 74 103 13 48" fill="url(#wu)"/><path d="M13 48C44 50 70 5 104 1C66 10 74 82 13 48" fill="url(#wf)"/><path d="M22 55C77 77 63 9 106 1C67 10 77 80 22 55" fill="#ffe391"/>'
         '<path d="M0 91C79 117 108 11 176 84C134 78 90 170 0 91" fill="url(#wh)"/><path d="M0 91C72 111 104 33 156 67C106 51 111 115 68 124Q32 122 0 91" fill="url(#wg)"/><path d="M66 124C108 115 101 49 157 67C105 54 111 120 66 124" fill="#ffd888"/>')
SHIELD = "M64 16c14 11 27 14 40 14 0 38-9 64-40 80-31-16-40-42-40-80 13 0 26-3 40-14z"
LATIN_A = "M0 26L10 0L20 26M4 17h12"
ARABIC_AIN = "M17 4a7.500 7.500 0 1 0-1 13M16 17a12 12 0 1 0 5 21"
COLOURS = [("#6FC0FF", "#2C78F0"), ("#FFB560", "#F26A1B"), ("#5BE38E", "#16A34A"), ("#C9A8FF", "#8E5CF0"), ("#FFDF70", "#E79A06"),
           ("#FF8FB0", "#E5446F"), ("#3FE0CF", "#0C9488"), ("#8D95FF", "#4B45D6"), ("#FF9A8B", "#E0412F")]
GRID = "".join(lin(f"g{k}", a, b) for k, (a, b) in enumerate(COLOURS))


def grid(x, y, size, gap, r):
    return "".join(f'<rect x="{x+(k%3)*(size+gap)}" y="{y+k//3*(size+gap)}" width="{size}" height="{size}" rx="{r}" fill="url(#g{k})"/>' for k in range(9))


FULL = '<rect width="128" height="128" fill="url(#%s)"/>'
MAC.update({
    "files": mac(lin("a", "#2F78DC", "#174CAE") + lin("b", "#8CCBFF", "#2F82EC") + lin("p", "#FFFFFF", "#DCE4EF"),
        FULL % "a" + '<g filter="url(#in)"><rect x="24" y="20" width="80" height="60" rx="4" fill="#C9D6E8" transform="rotate(-2.500 64 50)"/><rect x="22" y="26" width="84" height="60" rx="4" fill="url(#p)"/></g>'
        '<path d="M32 36h44M32 44h28" stroke="#B4C1D4" stroke-width="3.600" stroke-linecap="round"/>'
        '<g filter="url(#far)"><path d="M0 51h44c4 0 6 1.500 8.500 4l3 3c1.500 1.500 3 2 5 2H128v70H0z" fill="url(#b)"/></g><path d="M0 51.700h44c4 0 6 1.500 8.500 4l3 3c1.500 1.500 3 2 5 2H128" fill="none" stroke="#fff" stroke-opacity=".6" stroke-width="1.400"/>'),
    "browser": mac('<radialGradient id="a" cx="38%" cy="22%" r="95%"><stop offset="0" stop-color="#5FB4F2"/><stop offset=".5" stop-color="#1F5CB8"/><stop offset="1" stop-color="#0C2358"/></radialGradient>' + WAVE_DEFS,
        FULL % "a" + '<g fill="none" stroke="#fff" stroke-opacity=".2" stroke-width="2"><circle cx="64" cy="62" r="45"/><ellipse cx="64" cy="62" rx="20" ry="45"/><path d="M19 62h90M26 38h76M26 86h76"/></g>'
        '<g filter="url(#far)"><g transform="translate(17 30.500) scale(.505)">' + WAVES + '</g></g>'),
    "terminal": mac(lin("a", "#27303F", "#0B0F17") + lin("b", "#6B778D", "#3E485B") + shadow("glow", 0, 3, .75, "#3DF08A"),
        FULL % "a" + '<rect width="128" height="28" fill="url(#b)"/><path d="M0 28.500h128" stroke="#000" stroke-opacity=".5"/>'
        '<g fill="#D5DCE8"><circle cx="27" cy="18" r="3.300"/><circle cx="38" cy="18" r="3.300"/><circle cx="49" cy="18" r="3.300"/></g>'
        '<path d="M28 45l17 15-17 15" fill="none" stroke="#54F19A" stroke-width="8" stroke-linecap="round" stroke-linejoin="round" filter="url(#glow)"/><path d="M56 77h28" stroke="#F3F6FB" stroke-width="8" stroke-linecap="round"/>'
        '<path d="M28 97h30M66 97h16" stroke="#4A5870" stroke-width="4.500" stroke-linecap="round"/>'),
    "settings": mac(lin("a", "#F2F4F8", "#A9B2C1") + lin("b", "#5E6A7F", "#8B96A9") + lin("k", "#FFFFFF", "#C4CBD7") + lin("f", "#6D78FF", "#4038D0"),
        FULL % "a" + "".join(f'<rect x="{x-4.5}" y="22" width="9" height="80" rx="4.500" fill="url(#b)"/><rect x="{x-4.5}" y="{y}" width="9" height="{102-y}" rx="4.500" fill="url(#f)"/>'
        f'<g filter="url(#in)"><rect x="{x-13}" y="{y-10}" width="26" height="20" rx="6" fill="url(#k)"/></g><path d="M{x-7} {y}h14" stroke="#8792A5" stroke-width="2.400" stroke-linecap="round"/>' for x, y in ((35, 45), (64, 78), (93, 56)))),
    "monitor": mac(lin("a", "#FFFFFF", "#D3DAE6") + '<radialGradient id="d"><stop offset="0" stop-color="#2F3A4E"/><stop offset="1" stop-color="#121824"/></radialGradient>' + lin("rim2", "#8390A6", "#E8ECF3"),
        FULL % "a" + '<circle cx="64" cy="62" r="47" fill="url(#rim2)"/><circle cx="64" cy="62" r="43" fill="url(#d)"/>'
        '<g fill="none" stroke-width="8.500"><path d="' + arc(64, 65, 30, 160, 248) + '" stroke="#3FD97F" stroke-linecap="round"/><path d="' + arc(64, 65, 30, 256, 312) + '" stroke="#FFC83D"/><path d="' + arc(64, 65, 30, 320, 380) + '" stroke="#FF5A5A" stroke-linecap="round"/></g>'
        '<g filter="url(#in)"><path d="M60.500 68L82 41l-14.500 31z" fill="#fff"/><circle cx="64" cy="69" r="6.500" fill="#E9EDF4"/></g><path d="M53 89h22" stroke="#5E6E8A" stroke-width="5" stroke-linecap="round"/>'),
    "activity": mac(lin("a", "#FF8FAE", "#D83464") + lin("p", "#F1F3F7", "#FFFFFF", "#F1F3F7") + lin("sl", "#7C1235", "#A92350"),
        FULL % "a" + '<rect x="21" y="20" width="86" height="11" rx="5.500" fill="url(#sl)"/>'
        '<g filter="url(#far)"><path d="M30 26h68v74l-8.500-7-8.500 7-8.500-7-8.500 7-8.500-7-8.500 7-8.500-7-8.500 7z" fill="url(#p)"/></g><path d="M30 26h68v5H30z" fill="#000" opacity=".2"/>'
        '<path d="M42 46v32" stroke="#D5DBE6" stroke-width="2.500"/><circle cx="42" cy="45" r="5" fill="#3CCF9F"/><circle cx="42" cy="61" r="5" fill="#5B8DEF"/><circle cx="42" cy="77" r="5" fill="#F2A541"/>'
        '<path d="M54 45h33M54 61h24M54 77h30" stroke="#8C98AD" stroke-width="5" stroke-linecap="round"/>'),
    "assistant": mac('<radialGradient id="a" cx="50%" cy="112%" r="125%"><stop offset="0" stop-color="#FF9AD5"/><stop offset=".45" stop-color="#8B52F0"/><stop offset="1" stop-color="#2D1580"/></radialGradient>' + lin("w", "#FFFFFF", "#D9C6FF") + lin("y", "#FFF0B0", "#FFC044"),
        FULL % "a" + '<circle cx="57" cy="66" r="36" fill="#fff" opacity=".08"/><g filter="url(#far)">' + sparkle(57, 66, 38, "url(#w)") + sparkle(94, 32, 15, "url(#y)") + '</g>'),
    "users": mac(lin("a", "#FFE3A3", "#EE9A25") + lin("b", "#FFFFFF", "#F2DDBA") + lin("c", "#D9791A", "#A9500A"),
        FULL % "a" + bust(33, 55, 13, "url(#c)") + bust(95, 55, 13, "url(#c)") + '<g filter="url(#far)">' + bust(64, 47, 19, "url(#b)") + '</g>'),
    "security": mac(lin("a", "#F4F6FA", "#C3CBD8") + lin("m", "#FFFFFF", "#98A3B5") + lin("l", "#6BE59A", "#1E9E54") + lin("r", "#2FB56A", "#0B6A38"),
        FULL % "a" + '<g filter="url(#far)"><path d="' + SHIELD + '" fill="url(#m)"/></g><g transform="translate(64 63) scale(.84) translate(-64 -63)"><path d="' + SHIELD + '" fill="url(#l)"/><path d="M64 16c14 11 27 14 40 14 0 38-9 64-40 80z" fill="url(#r)"/></g>'
        '<path d="M48 62l11 11 21-23" fill="none" stroke="#fff" stroke-width="8.500" stroke-linecap="round" stroke-linejoin="round"/>'),
    "appearance": mac(lin("a", "#7CC9FF", "#D6F0FF") + lin("n", "#28357F", "#0C1236") + lin("u", "#FFF0A8", "#FFB627") + lin("mo", "#FFFFFF", "#C8D1EE"),
        FULL % "a" + '<g filter="url(#in)"><circle cx="43" cy="42" r="17" fill="url(#u)"/></g><g filter="url(#far)"><path d="M134-8V134H-8z" fill="url(#n)"/></g>'
        '<path d="M93 66a21 21 0 1 0 14 29 17 17 0 0 1-14-29z" fill="url(#mo)"/><g fill="#fff"><circle cx="103" cy="42" r="2.200"/><circle cx="107" cy="60" r="1.500"/><circle cx="54" cy="101" r="1.800"/></g>'),
    "language": mac(lin("a", "#E9FFFA", "#6FD3C3") + '<radialGradient id="g" cx="35%" cy="28%" r="80%"><stop offset="0" stop-color="#8FDCFF"/><stop offset=".6" stop-color="#2B86DC"/><stop offset="1" stop-color="#14488F"/></radialGradient>' + lin("br", "#FFE3A0", "#B9771C") + '<clipPath id="gl"><circle cx="62" cy="53" r="31"/></clipPath>',
        FULL % "a" + '<g filter="url(#in)"><path d="M64 92v10" stroke="#B9771C" stroke-width="8"/><rect x="40" y="99" width="48" height="9" rx="4.500" fill="url(#br)"/><path d="' + arc(62, 53, 38, -52, 128) + '" fill="none" stroke="url(#br)" stroke-width="6.500" stroke-linecap="round"/></g>'
        '<g filter="url(#in)"><circle cx="62" cy="53" r="31" fill="url(#g)"/></g><g clip-path="url(#gl)" fill="#58CE7C"><path d="M52 24c10-6 26 0 24 6s-10 3-12 9-10 2-14 6-10 0-8-7 4-11 10-14z"/><path d="M58 48c8-4 20-2 22 5s-7 11-9 19-9 11-12 3-9-23-1-27z"/><path d="M28 48c5 0 12 4 11 10s-8 6-12 3z"/><path d="M84 36c6 0 14 6 12 12s-12-4-12-12z"/></g>'
        '<ellipse cx="51" cy="37" rx="13" ry="8" fill="#fff" opacity=".28" transform="rotate(-35 51 37)"/>'),
    "display": mac(lin("a", "#D9ECFF", "#7DB2F2") + lin("m", "#F8FAFD", "#AEB8C8") + lin("s", "#0E1B4D", "#3A2C9A", "#E3628F", to=(1, 1)) + lin("st", "#8E99AB", "#DDE3EC") + '<clipPath id="sc"><rect x="22" y="26" width="84" height="54" rx="4"/></clipPath>',
        FULL % "a" + '<g filter="url(#in)"><path d="M54 86h20l3 17H51z" fill="url(#st)"/><rect x="42" y="101" width="44" height="7" rx="3.500" fill="url(#m)"/></g><g filter="url(#far)"><rect x="17" y="21" width="94" height="67" rx="9" fill="url(#m)"/></g><rect x="22" y="26" width="84" height="54" rx="4" fill="url(#s)"/>'
        '<g clip-path="url(#sc)" fill="none"><path d="M10 78C40 70 50 40 112 44" stroke="#FF9F6B" stroke-width="7" opacity=".85"/><path d="M10 88C46 80 60 52 112 56" stroke="#7FD4FF" stroke-width="5" opacity=".7"/></g>'),
    "sound": mac(lin("a", "#566076", "#1B212D") + '<radialGradient id="c"><stop offset="0" stop-color="#6C7690"/><stop offset=".55" stop-color="#2A3142"/><stop offset=".93" stop-color="#0D1119"/><stop offset="1" stop-color="#39435A"/></radialGradient>' + '<radialGradient id="q" cx="38%" cy="30%" r="80%"><stop offset="0" stop-color="#FFB7CB"/><stop offset=".5" stop-color="#F2517F"/><stop offset="1" stop-color="#99204A"/></radialGradient>' + lin("rg", "#E8ECF3", "#717C91"),
        FULL % "a" + '<circle cx="64" cy="25.500" r="10.500" fill="url(#rg)"/><circle cx="64" cy="25.500" r="8" fill="url(#c)"/><circle cx="64" cy="25.500" r="3.500" fill="url(#q)"/>'
        '<g filter="url(#in)"><circle cx="64" cy="75" r="36" fill="url(#rg)"/></g><circle cx="64" cy="75" r="32" fill="url(#c)"/><circle cx="64" cy="75" r="22" fill="none" stroke="#fff" stroke-opacity=".12" stroke-width="2"/><circle cx="64" cy="75" r="13" fill="url(#q)"/>'),
    "install": mac(lin("a", "#E5FFFA", "#79D6C8") + lin("m", "#FFFFFF", "#B3BDCC") + lin("w", "#2FD3BF", "#07776F") + lin("h", "#4A566B", "#1E2635"),
        FULL % "a" + '<g filter="url(#far)"><rect x="20" y="66" width="88" height="40" rx="9" fill="url(#m)"/></g><rect x="32" y="66" width="64" height="8" rx="4" fill="url(#h)"/><circle cx="95" cy="93" r="3.600" fill="#2FD36F"/><path d="M33 93h28" stroke="#97A3B6" stroke-width="4" stroke-linecap="round"/>'
        '<clipPath id="dn"><path d="M0 0h128v71H0z"/></clipPath><g clip-path="url(#dn)"><g filter="url(#far)"><path d="M54 17h20a4 4 0 0 1 4 4v23h10c4 0 5 3 3 6L67 79a4 4 0 0 1-6 0L37 50c-2-3-1-6 3-6h10V21a4 4 0 0 1 4-4z" fill="url(#w)"/></g></g>'),
    "launcher": mac(lin("a", "#FFFFFF", "#D5DCE8") + GRID, FULL % "a" + '<g filter="url(#in)">' + grid(24, 22, 23, 5.5, 6.5) + '</g>'),
    "app": mac(lin("a", "#F6F8FC", "#BCC7D9") + lin("t", "#DCE8FF", "#A9C1EE") + lin("l", "#7F9CD6", "#5673B4") + lin("r", "#4C67A6", "#2C4279"),
        FULL % "a" + '<g filter="url(#far)">' + cube(64, 62, 40, "url(#t)", "url(#l)", "url(#r)") + '</g><path d="M46.500 32l34.800 20v13" fill="none" stroke="#fff" stroke-opacity=".75" stroke-width="5"/>'),
})

D = dict(to=(1, 1))
WINDOWS.update({
    "files": win(lin("a", "#2C73DE", "#173FA0", **D) + lin("b", "#A6DEFF", "#3A8CF2", **D) + lin("p", "#FFFFFF", "#D3E3F8", **D),
        S + '<path d="M8 28a11 11 0 0 1 11-11h25a10 10 0 0 1 7 3l9 9h49a11 11 0 0 1 11 11v64a11 11 0 0 1-11 11H19a11 11 0 0 1-11-11z" fill="url(#a)"/></g>'
        + T + '<rect x="21" y="38" width="86" height="50" rx="6" fill="url(#p)"/></g>' + T + '<path d="M8 65a11 11 0 0 1 11-11h31a10 10 0 0 0 7-3l2-2a10 10 0 0 1 7-3h43a11 11 0 0 1 11 11v47a11 11 0 0 1-11 11H19a11 11 0 0 1-11-11z" fill="url(#b)"/></g>'),
    "browser": win(lin("a", "#9FE4FF", "#2C86EE", "#123C9E", **D) + WAVE_DEFS,
        S + '<circle cx="64" cy="63" r="54" fill="url(#a)"/></g><path d="M64 9a54 54 0 0 1 0 108c17-15 26-33 26-54S81 24 64 9z" fill="#fff" opacity=".16"/>'
        + T + '<g transform="translate(5 23) scale(.635)">' + WAVES + '</g></g>'),
    "terminal": win(lin("a", "#40527A", "#111830", **D) + lin("b", "#C6D4EE", "#7F95C4", **D) + lin("c", "#A8FFC9", "#22C86F", **D),
        S + '<rect x="6" y="13" width="116" height="102" rx="14" fill="url(#a)"/></g><path d="M6 27a14 14 0 0 1 14-14h88a14 14 0 0 1 14 14v7H6z" fill="url(#b)"/><g fill="#2A3A66"><circle cx="21" cy="23.500" r="3.300"/><circle cx="32" cy="23.500" r="3.300"/><circle cx="43" cy="23.500" r="3.300"/></g>'
        + T + '<path d="M29 53l20 18-20 18" fill="none" stroke="url(#c)" stroke-width="11" stroke-linecap="round" stroke-linejoin="round"/><path d="M63 91h30" stroke="#fff" stroke-width="11" stroke-linecap="round"/></g>'),
    "settings": win(lin("a", "#7E86FF", "#3A2FBE", **D) + lin("w", "#FFFFFF", "#D6D9FF", **D) + lin("y", "#FFE27A", "#FF9F2E", **D),
        S + '<rect x="10" y="9" width="108" height="108" rx="20" fill="url(#a)"/></g><g stroke-width="9" stroke-linecap="round"><path d="M28 37h72M28 63h72M28 89h72" stroke="#241A94"/><path d="M28 37h46M28 63h18M28 89h32" stroke="#B9BEFF"/></g>'
        + T + '<circle cx="78" cy="37" r="12" fill="url(#w)"/><circle cx="46" cy="63" r="12" fill="url(#y)"/><circle cx="64" cy="89" r="12" fill="url(#w)"/></g>'),
    "monitor": win(lin("a", "#1BA765", "#064D38", **D) + lin("b1", "#EBFFF1", "#A7F3C4", **D) + lin("b2", "#A7F5C5", "#4FDD8C", **D) + lin("b3", "#FFE27A", "#FF9F2E", **D),
        S + '<rect x="7" y="22" width="114" height="94" rx="15" fill="url(#a)"/></g>' + T + '<rect x="24" y="68" width="22" height="34" rx="6" fill="url(#b1)"/><rect x="53" y="46" width="22" height="56" rx="6" fill="url(#b2)"/><rect x="82" y="8" width="22" height="94" rx="6" fill="url(#b3)"/></g>'),
    "activity": win(lin("a", "#FF8FB0", "#C42457", **D) + lin("w", "#FFFFFF", "#FFDCE7", **D),
        S + '<rect x="10" y="8" width="88" height="108" rx="14" fill="url(#a)"/></g><g stroke="#fff" stroke-width="7.500" stroke-linecap="round"><path d="M45 31h36M45 52h30M45 73h14"/></g><g fill="#FFE3EC"><circle cx="28" cy="31" r="6"/><circle cx="28" cy="52" r="6"/><circle cx="28" cy="73" r="6"/><circle cx="28" cy="94" r="6"/></g>'
        + T + '<circle cx="90" cy="88" r="31" fill="url(#w)"/></g><path d="M90 71v18l12 8" fill="none" stroke="#C42457" stroke-width="7.500" stroke-linecap="round" stroke-linejoin="round"/>'),
    "assistant": win(lin("a", "#C09BFF", "#5B2BD0", **D) + lin("w", "#FFFFFF", "#E4D6FF", **D) + lin("y", "#FFE98F", "#FF9F2E", **D),
        S + '<path d="M30 9h62a23 23 0 0 1 23 23v36a23 23 0 0 1-23 23H56l-24 23a4 4 0 0 1-7-3V90A23 23 0 0 1 7 68V32A23 23 0 0 1 30 9z" fill="url(#a)"/></g>'
        + T + sparkle(57, 50, 30, "url(#w)") + sparkle(98, 92, 24, "url(#y)") + '</g>'),
    "users": win(lin("a", "#FF9A4D", "#C24A0E", **D) + lin("b", "#FFE58A", "#F59A1B", **D),
        S + '<circle cx="87" cy="37" r="19" fill="url(#a)"/><path d="M58 104V92a29 29 0 0 1 58 0v2a10 10 0 0 1-10 10z" fill="url(#a)"/></g>'
        + T + '<circle cx="47" cy="38" r="24" fill="url(#b)"/><path d="M9 106v-3a38 34 0 0 1 76 0v3a11 11 0 0 1-11 11H20a11 11 0 0 1-11-11z" fill="url(#b)"/></g>'),
    "security": win(lin("a", "#8AF0AE", "#2BB564", **D) + lin("b", "#23A05A", "#075C36", **D),
        S + '<g transform="translate(64 63) scale(1.1) translate(-64 -63)"><path d="' + SHIELD + '" fill="url(#a)"/><path d="M64 16c14 11 27 14 40 14 0 38-9 64-40 80z" fill="url(#b)"/></g></g>' + T + '<path d="M45 62l14 14 26-29" fill="none" stroke="#fff" stroke-width="11" stroke-linecap="round" stroke-linejoin="round"/></g>'),
    "appearance": win(lin("a", "#8D95FF", "#3D34C4", **D) + lin("b", "#FF9BC4", "#E0418F", **D) + lin("c", "#FFE98F", "#FF9F2E", **D),
        S + '<path d="M11 22a12 12 0 0 1 12-12h18a12 12 0 0 1 12 12v73a21 21 0 0 1-42 0z" fill="url(#a)"/></g>' + T + '<path d="M11 22a12 12 0 0 1 12-12h18a12 12 0 0 1 12 12v73a21 21 0 0 1-42 0z" fill="url(#b)" transform="rotate(38 32 95)"/></g>'
        + T + '<path d="M11 22a12 12 0 0 1 12-12h18a12 12 0 0 1 12 12v73a21 21 0 0 1-42 0z" fill="url(#c)" transform="rotate(76 32 95)"/></g><circle cx="32" cy="95" r="8.500" fill="#fff"/>'),
    "language": win(lin("a", "#2CC4B0", "#066E72", **D) + lin("b", "#FFFFFF", "#C8F1EA", **D),
        S + '<path d="M20 8h52a14 14 0 0 1 14 14v36a14 14 0 0 1-14 14H42L26 88a3 3 0 0 1-5-2V72a14 14 0 0 1-15-14V22A14 14 0 0 1 20 8z" fill="url(#a)"/></g>'
        f'<path d="{LATIN_A}" transform="translate(23 24)" fill="none" stroke="#fff" stroke-width="7.500" stroke-linecap="round" stroke-linejoin="round"/>'
        + T + '<path d="M62 44h46a14 14 0 0 1 14 14v38a14 14 0 0 1-14 14v9a3 3 0 0 1-5 2l-14-11H62a14 14 0 0 1-14-14V58a14 14 0 0 1 14-14z" fill="url(#b)"/></g>'
        f'<path d="{ARABIC_AIN}" transform="translate(73 55)" fill="none" stroke="#07807C" stroke-width="7.500" stroke-linecap="round" stroke-linejoin="round"/>'),
    "display": win(lin("a", "#4C9BF5", "#143F9E", **D) + lin("b", "#C4F0FF", "#57B4FA", **D) + lin("c", "#8FA6D6", "#4C639C", **D) + '<clipPath id="sc"><rect x="6" y="11" width="116" height="80" rx="13"/></clipPath>',
        S + '<path d="M50 86h28l5 24H45z" fill="url(#c)"/><rect x="32" y="106" width="64" height="11" rx="5.500" fill="url(#c)"/></g>' + S + '<rect x="6" y="11" width="116" height="80" rx="13" fill="url(#a)"/></g>'
        '<g clip-path="url(#sc)">' + T + '<path d="M6 74C40 74 44 30 122 34V0H6z" fill="url(#b)"/></g></g>'),
    "sound": win(lin("a", "#FFA6C0", "#D22E63", **D) + lin("b", "#E0467A", "#8F1745", **D),
        S + '<path d="M14 44h24v40H14a8 8 0 0 1-8-8V52a8 8 0 0 1 8-8z" fill="url(#b)"/></g>' + T + '<path d="M32 45L61 18a6 6 0 0 1 10 5v82a6 6 0 0 1-10 5L32 83z" fill="url(#a)"/></g>'
        + S + '<g fill="none" stroke-width="10" stroke-linecap="round"><path d="' + arc(66, 64, 25, -42, 42) + '" stroke="#FF8FB0"/><path d="' + arc(66, 64, 46, -46, 46) + '" stroke="#D22E63"/></g></g>'),
    "install": win(lin("a", "#1FB8A5", "#05595E", **D) + lin("b", "#D4FFF5", "#5BE0CC", **D) + lin("c", "#0B7F7C", "#05494F", **D),
        S + '<path d="M22 58h84a14 14 0 0 1 14 14v30a14 14 0 0 1-14 14H22a14 14 0 0 1-14-14V72a14 14 0 0 1 14-14z" fill="url(#a)"/></g><path d="M28 58h72l-9 24a8 8 0 0 1-7 5H44a8 8 0 0 1-7-5z" fill="url(#c)"/>'
        + T + '<path d="M55 8h18a6 6 0 0 1 6 6v26h10c6 0 8 5 4 9L69 75a7 7 0 0 1-10 0L35 49c-4-4-2-9 4-9h10V14a6 6 0 0 1 6-6z" fill="url(#b)"/></g><circle cx="101" cy="101" r="5" fill="#9DF5E3"/>'),
    "launcher": win(GRID, T + grid(10, 9, 31, 7.5, 9) + '</g>'),
    "app": win(lin("tp", "#DFF0FF", "#9CC4FA", **D) + lin("l", "#7FA6EE", "#4570CC", **D) + lin("r", "#4468BE", "#1F3580", **D),
        S + cube(64, 63, 56, "url(#tp)", "url(#l)", "url(#r)") + '</g><path d="M39 21l48.800 28v19" fill="none" stroke="#FFC04A" stroke-width="8"/>'),
})

for name, icons in (("mac", MAC), ("windows", WINDOWS)):
    os.makedirs(os.path.join(HERE, name), exist_ok=True)
    assert list(icons) == APPS + SYSTEM
    for app, text in icons.items():
        with open(os.path.join(HERE, name, app + ".svg"), "w", encoding="utf-8") as f:
            f.write(text + "\n")
