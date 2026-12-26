# Sefar Browser

Run `./scripts/build-headless.sh sefar-browser` after preparing the pinned
Chromium checkout. The executable shares the content embedder, V8 snapshot,
ICU data and resource packs with the headless test. Use the separate
`headless_shell` target for automated DOM dumps. The interactive executable
selects Ozone Sefar and software compositing.

Place the assets from `ports/chromium/ui/` in a read-only
`/bin/sefar-ui/` directory. Keep these assets immutable. The browser loads
`file:///bin/sefar-ui/index.html?native=1` in a private browser context.
A second browser context owns web content. Never grant the local interface
remote scripts, frames or a generic native code execution API.

Each new tab starts on the local interface. Entering an HTTP or HTTPS URL
creates a separate WebContents above the page area. Switching tabs hides
inactive views and preserves each navigation controller. Home discards the
current page. The toolbar reports its measured height and requests temporary
access to the full window for overlays.

Only same-document fragment changes from the main frame of the designated
interface WebContents dispatch commands. The embedder posts JSON state
with the `sefar-state:` prefix to that frame using MessagePortProvider.
Page titles and URLs in that state are untrusted text.

For an interactive test, check a fresh tab, a local HTTP page, a second tab,
history back and forward, switching while loading, resizing, overlays, tab
closure and final window closure. Desktop support determines whether window
state requests are honored. This version does not restore sessions or
implement popup windows. Keep it in development images until renderer
isolation, native network access and interactive behavior have been verified.
