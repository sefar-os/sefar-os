# ADR 0011 Desktop: a single user-space compositor process

**Status:** Accepted (2026-11-15)

- **Ownership:** `fb_acquire` maps the framebuffer into one process, gives it the keyboard and mouse grab, and stops the kernel text console from drawing. Releasing it (explicitly or by exiting or crashing) gives both back to the text console. The kernel never depends on the desktop.
- **Device memory:** the framebuffer mapping is tagged `NOT_OWNED` (PTE bit 9), so freeing the address space never returns those frames to the PMM.
- **Input:** `input_poll` is a non-blocking queue of 16-byte events, with key presses and relative mouse motion. The PS/2 mouse driver uses IRQ12, and consecutive mouse moves are merged.
- **Rendering:** software only. The scene is redrawn into an off-screen canvas (allocated with `mmap_anon`) only when something changes, then copied to the framebuffer. The cursor is drawn straight onto the framebuffer and repaired from the scene, so moving the pointer costs about 200 pixels.
- **Window manager and apps live in the desktop process for now:** Terminal, System Monitor, Files and About. The Terminal runs the real `/bin/sh` through pipes (`dup2` routes the child's stderr, and `fd_ready` gives non-blocking reads). Separate GUI applications need shared memory and a window protocol; that is future work.
- **Session:** `init` starts `/bin/desktop`. Choosing "Text console" in the menu, or any desktop failure, falls back to the text shell.

**Limits:** no resizing or minimising, no clipboard, no long-name creation from the GUI, and no Ctrl+C. In QEMU's window, click to capture the mouse; the PS/2 mouse is relative, so the cursor speed follows the host.
