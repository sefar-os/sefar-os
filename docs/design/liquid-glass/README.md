# Sefar OS in liquid glass: a drawing for review

Asked for on 2026-12-24, approved and built into the desktop the same day. What the desktop looks like now is a second drawing, `../glass-2` (2026-12-25), which keeps glass to what lies over the content.

Open [index.html](index.html) in any recent browser. The glass is worked out pixel by pixel in the page and does not depend on Chromium's filters.

- **Screens:** the desktop, Start, Files, Settings, System Monitor, the lock screen, the consent sheet, a small window.
- **Options:** Arabic and English, dark and light, two wallpapers, how strong the glass is, the hour of the day, and signs for what moves.
- **Direct links:** `index.html?view=files&lang=en&theme=light&wall=tassili&glass=4&hour=17.5&moves=1`. With `bare=1` the screen is shown alone at 1280×800.

## Files

| File | What is in it |
|---|---|
| `index.html` | the whole page in one file, made by `make.py` from `src/` |
| `src/glass.js` | the glass: a table of refraction, two blurs, and the light at the edge. Written here; no code was copied from any library |
| `src/screens.js`, `src/icons.js` | the screens and the line signs |
| `src/page.html`, `src/page.js`, `src/style.css` | the page. Its colours are the roles of `userspace/gui/src/look.rs`, changed a little for reading |
| `src/art.js`, `src/avatar.png` | the system's wallpapers and the account's picture, from `assets/sefar` |
| `pictures/today-*.jpg` | real pictures of the system in QEMU, from before the change |
| the rest of `pictures/` | pictures of this drawing |

The typeface (Readex Pro, OFL licence) and the icons are read from `../basic-apps`, `../color-icons` and `../monitor` when `python3 -I make.py` runs. After that `index.html` opens by itself.

## Notes written with the drawing

- Before it, `Canvas::glass` showed a blurred copy of the wallpaper under a colour. New were the bend at the edge, its light, and a second, less blurred copy for the edge.
- Everything on the screens shows **only the wallpaper** behind the glass. Windows behind glass are drawn only in "Try the moving pane", and wait for step C5.
- Every time on the page is an estimate. Nothing was measured on a computer.
- The top bar keeps its shape and place; only its glass changes. All kinds are in `KIND` and `PIECES` in `src/page.js`.
- The consent sheet is all glass. It must show only the wallpaper, never programs' windows.
- Window titles have no trust labels ("System", "You", "Agent · isolated") and no coloured line. A warning: a comment at `draw_window` says that the label keeps an agent's window from posing as one of the system's, so agents' windows need a sign of their own.
- Window buttons: clear glass, and under the pointer each has its colour from `look::CLOSE/MINIMIZE/MAXIMIZE`. `hot=1` shows them coloured, for pictures.
- The power menu: the **small menu** was chosen on 2026-12-24 (`view=power&power=menu`). The other one, `power=screen`, stays for comparison, and `unsaved=1` shows the warning about unsaved text. The commands are those of `power_open`; Log out is only there on an installed system.
- The consent sheet: the **Sefar style** was chosen on 2026-12-24 (`ask=sefar`). `ask=mac|win` stay for comparison. There are four requests, `req=install|write|mic|erase`, and `more=1` opens the details.
- The facts on it are what `ConsentRequest` gives: the program, its pid, whose rights it runs with, what its sandbox allows, and the details. The icon is not among them: showing one needs a source that can be trusted, and it is not taken from the package without a decision.
- The title of "install" is shortened from the program's own text. The question stays as the asker sends it; only the kernel or the desktop shortens it, for known requests.
- Contrast was measured in this drawing alone. It is measured again in the system, whose type and edges differ.
