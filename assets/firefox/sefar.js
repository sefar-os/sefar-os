// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

// Sefar OS: Firefox ESR (Debian's package) settings this system needs.
// Installed as /etc/firefox-esr/sefar.js; Debian's Firefox reads every
// file in /etc/firefox-esr.

// The kernel never gives memory that is writable and executable at once
// (W^X). Firefox's content processes ask for that for JavaScript's compiled
// code unless told to switch pages between writable and executable, as its
// main process already does.
pref("javascript.options.content_process_write_protect_code", true);

// This kernel has no seccomp filters or namespaces yet, which Firefox's own
// sandbox for its content processes is built on; without them it cannot
// start that sandbox. Each process still runs under the kernel's limits.
pref("security.sandbox.content.level", 0);

// The desktop draws every window's frame: title, buttons and the trust
// colour. Firefox would otherwise put its tabs in the title bar and draw
// its own buttons too, so each window had two sets.
pref("browser.tabs.inTitlebar", 0);
