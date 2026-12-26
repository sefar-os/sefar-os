# The basic apps: their look and how they change size (2026-12-22)

**Approved with its sizes on 2026-12-22, and built since.** The page is `index.html`; the pictures are in `pictures/`.
On 2026-12-22 the screenshot tool was also taken out of the Dock. It was removed from `index.html`; the saved pictures are older than that decision and still show it.

## The rule

Every app arranges its contents by **the size of its own window**, not of the screen. The sizes the system has (`userspace/desktop/src/main.rs`):

- **Half of the screen:** the window is dragged to the left or right edge.
- **Maximised:** the whole screen under the top bar (`max_area`), with the window's frame in the bar and the Dock hidden.
- **The smallest size when this was drawn:** 320×200 for every window (`resize_move`).

## What changes (widths in points)

| App | Narrow | Middle | Wide |
|---|---|---|---|
| Calculator | The sum, the result and the keys. Under a height of 440 the line of the last sum goes | The same; keys and numbers grow with the window | From 600: a history at the side. The keys are in the middle, no wider than 780 or 92% of the window's height, whichever is more |
| Images | Under 560: turning, copying and information are behind "More". Under a height of 360 the strip of small pictures goes | All buttons | From 1100: larger small pictures |
| Text Editor | Under 620: buttons without words, and search is an icon. A long line wraps and keeps one number | Everything | The text is a column in the middle, up to 980 |
| Screenshot | On a narrow screen: only the chosen option has its word | All words | All words |
| Clipboard | The question about pasting narrows with its window | 430 | 430, in the middle |

## What it needed in the code

- The calculator (`examples/calculator`) had a fixed size of 344×428: its places are worked out from the window's size. The SDK's library sends changes of size (`Resize` in `userspace/sdk/src/window.rs`).
- A smallest size for each app, which neither the desktop nor the SDK had. Proposed: 300×400 for the calculator, 360×340 for Images and Text Editor.
