# The Settings pages: a drawing for review

Asked for on 2026-12-25. A drawing only: none of it is in the system yet.

Open [index.html](index.html) in any recent browser. Each page opens from the side of the window, and the switches, lists and search react.

- **Direct links:** `index.html?page=power&lang=en&theme=dark&wall=tassili&glass=off`. With `bare=1` the screen is shown alone at 1280×800, and `v.NAME=VALUE` changes a value of `src/state.js`.
- **What each page needs** (the desktop alone, the kernel, or a missing base) is in `NOTES` in `src/pages.js`, and is shown under the screen and in the page's table. It comes from reading the code of 0.64.1, not from trying it.

| File | What is in it |
|---|---|
| `index.html` | the whole page in one file, made by `python3 -I make.py` |
| `src/pages.js` | the 18 pages, the search words and the notes |
| `src/page.js`, `src/state.js`, `src/settings.css` | drawing and reacting, the values, the look |
| `icons.py`, `icons/` | ten new icons made the way of `../color-icons`. The eight old icons and the Sefar icon are read as they are |
| `pictures/` | a picture of each page (light, Arabic), and `all.jpg` with all of them |

The glass, its colours, its signs and the wallpapers are read from `../liquid-glass/src` when the page is made. Nothing of them is copied or changed here.

## Choices made in the drawing (proposals that can be changed)

- A search field and a grouped list at the side that scrolls, because there are 18 pages now.
- Keyboard layouts moved from Language to Keyboard. Automatic locking is with Power, with a link to it in Security.
- Network, time, updates and the computer's name are opened with an administrator's password, as Users is today.
- The password sheet is not drawn here. The system's present sheet will be used.
