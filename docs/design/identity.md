# Seal Glass: the Open OS visual identity

**Status:** in use since 0.16.0 (`userspace/desktop`, `userspace/gui`). Mockups of every screen: the "Open OS identities" design canvas, page "Seal Glass 2".

## Idea
Open OS is an operating system for AI agents whose first goal is security. The identity makes that visible: **every window carries a seal whose colour says who is behind it**, and requests for permission come from the system itself, on a page no program can draw.

It borrows principles, not looks, from the two systems people know: the calm, frosted surfaces and generous spacing of macOS, and the clear organisation of Windows (a centred dock with a start menu, search, snapping windows to halves of the screen).

## The seal
An open ring with a dot: the ring is open at the upper right ("open" OS), and the dot is what the ring protects. It is drawn in code (`theme::seal`), so it scales to any size.

## Trust colours
| Colour | Hex | Meaning | Used for |
|---|---|---|---|
| Jade | `#3CCF9F` | the system | Files, System Monitor, Activity, Settings, the start button |
| Lapis | `#5B8DEF` | you | Terminal, your files, the lock screen |
| Saffron | `#F2A541` | an agent, sandboxed | the Assistant, agent requests, the Agents hub |
| Carmine | `#E2555F` | danger | close, stop, refused |

Each window shows its colour three times: a 3 px band along the top edge, a fine border, and the seal plus a label (`SYSTEM`, `YOU`, `AGENT · SANDBOXED`) in its title bar.

## Surfaces
- **Wallpaper:** navy (`#0B1220`) to deep teal (`#0A1416`), with a teal glow at the lower right, a blue glow at the upper left and open seal rings. Drawn once at start-up.
- **Glass:** windows, panels, the top bar and the dock show a blurred copy of the wallpaper (box blur, 3 passes), tinted with `#141C26` at about 80 %. The blur is computed once, so glass costs no more than a fill.
- **Paper:** system requests are a warm paper sheet (`#F6EFE2`) with a saffron crown, over a blurred and dimmed picture of the screen. Paper never appears anywhere else, so it always means "the system is asking you".

## Type
Readex Pro (SIL Open Font License), Latin and Arabic, rasterised at build time by `scripts/make-ui-font.py` into `userspace/gui/fonts/ui.font`: 15 px regular and semibold, 12 px, 19 px and 24 px headings, and a 96 px light clock face. Arabic letters are joined (initial, medial and final forms, lam-alef ligatures) and laid out right to left; the terminal keeps the 8×16 monospace font.

## Screens
Boot menu (text, from the boot loader), lock screen, desktop with top bar and dock, start menu (search, "ask the agent", pinned apps, power), Agents hub, notifications with quick switches, the system request sheet, Files, Terminal, Assistant, System Monitor, Activity, Settings, and the whole interface in Arabic.

## Rules
- A program's window can never look like the system: the paper sheet and the jade seal are drawn only by the desktop, and only the desktop can answer consent requests (ADR 0021).
- Allowing needs a click, and the Allow button wakes up 0.8 s after the sheet appears. Enter and Esc refuse.
- Events are shown in plain words ("Asked you: …", "Blocked by the rules: …"); the raw kernel log stays one click away.
