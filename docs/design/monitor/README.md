# System Monitor: a new design (2026-12-24)

**Approved and built into the desktop the same day** (`userspace/desktop/src/monitor.rs`). The page `index.html` reacts to clicks; its figures are examples.

- **The idea:** one sheet for the graph from edge to edge, with three lines on one scale (0 to 100%): the processor `#3B82F6`, memory `#D6569F`, the graphics card `#3BA53A`. The colours were checked for colour blindness, dark and light.
- **The pages:** Now, Programs (with what each may do and the button that ends it), Details (processor, memory, card, disk, network).
- **The graphics card:** three states. The driver is installed and measures (`/proc/sefar-gpu`: `engines worked`), is installed and does not measure, or is not installed.
- **The icon:** `icons.py` draws `icon-1.svg` (a pulse, the one used), `icon-2.svg` (the three lines) and `icon-3.svg` (a light face). The Sefar icon was not touched.
- **What it needed in the kernel:** only the processor time of each program (the column and the programs' lines). The other figures were there.
