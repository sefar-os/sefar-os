# Glass, second drawing: glass in one layer

A drawing for review (2026-12-25). Nothing of it is in the system. Open `index.html`; build it with `python3 -I make.py`.

The question was how the Mac uses its glass, and why ours looks less settled. Apple keeps glass for controls and
navigation, keeps it out of the content, and never lays glass on glass. The drawing of `../liquid-glass`, which the
desktop follows today, made every window, card, button and chosen row glass.

What changes here:

- The page of a window is plain (white, or dark grey). Only its side is glass, from top to foot.
- Cards, switches, choices and the chosen row are flat colours.
- Edges: bar 2, menu 2, Dock 6, side 1 (today 18, 30, 26 and the whole window 26). Numbers: `NEW` in `src/page.js`.
- Window corners 16 (today 26): a proposal.
- A window not in use loses its colour and its glass.

The order of each window stays as it was approved. A button shows a separate proposal, one row on top: name and tools
together, the path at the foot, back and forward in Settings.

Kept: coloured icons, square window buttons at the left with their colours on hover, the full top bar, the Arabic
face, the edge light that follows the hour, the clearer slider, and "no glass".

Later, not part of the first step: the page passing under the buttons (a button shows it, with the one row on top). It works
the glass out again on every scroll, so it has to be measured on a real machine first.

`src/` holds what is new. The engine, the signs and the old look are read from `../liquid-glass/src` and
`../settings-pages/src`, which stay as they are. `pictures/` holds the before and after pictures used in the page;
make them again from `?bare=1&view=files|settings|two&mat=old|new&theme=light|dark`, with `rows=1` for the proposal.
