# ssdk: the Sefar SDK tool

Build apps for Sefar OS on your own computer (macOS or Linux; so far tried
on macOS only), outside the
system's sources. An app is a Rust program on the `sefar-sdk` crate: it
opens a window on the Sefar OS desktop and draws its inside, with Arabic and
Latin text; the desktop draws the frame and shows who is behind the window.

This folder:

| | |
|---|---|
| `bin/ssdk` | the tool: makes and builds apps |
| `sdk/` | the `sefar-sdk` crate: windows, buttons, text, keys |
| `libsefar/`, `gui/` | the system calls and the drawing it builds on |
| `manifest/` | the reader of `sefar.toml`, the app's description |
| `rust-toolchain.toml` | the Rust that Sefar OS itself is built with |

## Before the first app

1. Install Rust with rustup: <https://rustup.rs>. The first build installs
   the toolchain named in the app's `rust-toolchain.toml`, with the target
   `x86_64-unknown-none` (a large download, once).
2. Put `bin` on your PATH, or call `ssdk` by its full path.

## An app

```sh
ssdk new hello                    # the folder hello/, a window with a button
cd hello
ssdk build                        # out/hello, the program
ssdk package                      # out/hello.sr, the signed app to install
```

The first `ssdk package` makes your developer key in
`~/.sefar/developer.key`. Keep a copy of it and show it to nobody: an update
of your app must be signed with the same key.

`ssdk new NAME --id org.example.NAME` sets the app's id: unique to it, the
reverse of a domain name of yours. The app's folder holds:

- `sefar.toml`: its id, name (`name_ar` in Arabic), version and developer;
- `src/main.rs`: the program. `draw` is called for every picture; `ui.button`
  is true when its button was clicked, `ui.keys()` gives the typed keys,
  `ui.arabic()` says whether the desktop is in Arabic;
- `icon.png`: its icon (128 x 128; replace it with yours);
- `.sefar-sdk`: a link to this folder, kept by ssdk (not to be shared or
  committed).

`ssdk build` checks `sefar.toml`, builds with the settings Sefar OS programs
need, checks the result is one (a static x86-64 program at a fixed address,
nothing both writable and executable, marked as a Sefar OS program) and
leaves paths of your computer out of it.

## An app that works on files

Say in `sefar.toml` which kinds of file it opens, by the ends of their
names, at most eight:

```toml
opens = ["csv", "txt"]
```

Once installed, the app stands in Files for those files, and the desktop
starts it isolated: it sees no file but the ones the person opens with it,
and nothing else of the system. It asks, and the desktop shows the window
for choosing a file:

- `App::given` hands over the file that was opened (`Given::Document`), and
  says what became of a saving (`Given::Saved`);
- `ui.ask(Ask::Open)` lets the person choose a file, `Ask::Save(bytes)`
  writes to the one that is open, `Ask::SaveAs(bytes, name)` asks where to,
  `Ask::Export(bytes, name)` saves a copy of another kind; at most 16 MiB;
- `ui.ask(Ask::Changed(true))` puts the dot of unsaved changes in the frame,
  and `App::close` may ask before the window goes;
- `Ask::Draft(Some(bytes))` keeps a safety copy of work that is not saved,
  handed back by `App::draft` when the file is opened after a crash;
  `Ask::Draft(None)` drops it.

`apps/sheet`, the spreadsheet in the Sefar OS repository, is such an app.

## Trying it

Copy `out/hello.sr` to the `SEFAR` partition of a Sefar OS drive (it is
`/disk` on Sefar OS) and double-click it in Files. A sheet shows the app's
name, its developer and the key that signed it, and asks before installing.
Without a desktop, type `app install /disk/hello.sr`.

To try the program without installing it, copy `out/hello` there and type
`/disk/hello` in the Terminal.

The full guide: <https://sefar-os.org/en/sdk/first-app/>.

## Licences

MIT or Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`); your apps may
have any licence. The program `bin/ssdk` also contains the crates `package`,
`system-update` and `tls` of Sefar OS, which are under the MPL-2.0
(https://mozilla.org/MPL/2.0/); their source is in the Sefar OS repository,
<https://github.com/sefar-os/sefar-os>, in the folder `crates`.
The fonts in
`gui/fonts`: Readex Pro, under the SIL Open Font License (`OFL.txt`), and
Spleen 8x16, under the BSD 2-clause licence (`LICENSE-spleen`).
