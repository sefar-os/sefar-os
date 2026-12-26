# Ozone for Sefar

The `sefar` Ozone platform is registered alongside `headless` by
`ports/chromium/full/0110-sefar-ozone.patch`. Run the Sefar browser
on the desktop with `--ozone-platform=sefar --disable-gpu --in-process-gpu`.
For diskless layout tests leave the default offscreen platform selected.

## Appearance

The optional Wayland global `sefar_appearance_v1` version 1 has no requests.
Event 0 carries two unsigned words, light (0 or 1) and accent (0xRRGGBB).
It arrives at bind and when either value changes. Clients without this
extension continue to use the same display and input protocols.
The browser passes the event to its local toolbar and updates the preferred
colour scheme of open tabs. Websites choose how to respond to that preference.

## Display path

Each visible top-level window opens its own connection to
`/run/wayland-0` using the desktop protocol implemented in
`userspace/desktop/src/wayland.rs`. The browser negotiates the display
globals, creates an xdg_toplevel, acknowledges configuration and submits
XRGB8888 pixels through a shared memory descriptor. A compositor thread
publishes immutable Skia snapshots to a mailbox per widget. The UI thread
consumes the latest frame, waits for buffer release before reuse and handles
resize, focus, close, pointer and US keyboard events. Frame transfer is
limited to 16 MiB with up to 4096 pixels per side.

This first implementation requires software compositing in the browser
process. The mailbox does not span processes. GPU acceleration, clipboard,
IME, scrolling and desktop state requests such as minimize still require
integration. The desktop owns the external window frame. The browser
process must have permission to connect to the display socket.

## Host transport check

From the workspace root, use a C++20 compiler on macOS.

```sh
mkdir -p build/ports/chromium
clang++ -std=c++20 -Wall -Wextra -Werror \
  ports/chromium/ozone/sefar_display.cc ports/chromium/ozone/display_test.cc \
  -o build/ports/chromium/sefar-display-test
build/ports/chromium/sefar-display-test
```

The socket-pair test validates registry setup, fragmented configure and
input events, descriptor transfer, pixel visibility, release and invalid
message rejection. It substitutes a temporary unlinked file for the
native Sefar memfd and does not exercise a live desktop or Chromium's
compositor. Verify those with the browser on Sefar.
