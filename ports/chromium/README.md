# Building Chromium's components for Sefar OS

The pinned version is `160.0.8195.20`, at revision
`898886e262c2e43ef3558ca73b7d988b67b82b51`.
V8 is at revision `f5349d9e6131bae953ae813abecd43949782069b`.
The [fetch script](../../scripts/fetch-chromium.py) sets the revisions of the other dependencies.
Fetching checks digests of the file names and contents after the archive is unpacked.
The download time, which changes in Gitiles archives, is left out.

## Building from the project's root

The path used here needs macOS on Apple Silicon, Homebrew LLVM, Zig, the Rust
nightly named in the relibc script, cbindgen, and Python 3. `LLVM` can be set
to the folder of the LLVM tools, and `GN` and `NINJA` to their absolute paths.
The first build needs the network. What it fetches is kept in `build/ports/chromium`.

| Command | Result |
| --- | --- |
| `make chromium-url` | the `sefar-url` tool, which splits an HTTP or HTTPS address into its parts |
| `make chromium-base` | the tool and the static libraries `sefar_base`, `v8_libbase`, `v8_libplatform` and `mojo_system` |
| `make native-iso` | the image `build/sefar-native.iso`, with the tool in `/bin`; it refuses Linux programs |
| `make iso` | the usual system image, with compatibility for Linux programs |

The executables and libraries are in `build/ports/chromium/components/out/sefar`.
GN builds the targets in [BUILD.gn](BUILD.gn) with Chromium's real
`BUILDCONFIG.gn` and `target_os="sefar"`. Clang uses the target
`x86_64-unknown-sefar` and Sefar's static libraries. The system's program
loader knows the ABI from the ELF note named `Sefar`. Host tools may show the
word GNU for the ELF header.

Where GN, Ninja, the system's libraries and the archives are already on the
computer, use `SEFAR_OFFLINE=1 make chromium-base`. It skips preparing the
system's libraries and stops when anything it needs is missing. It does not
cover building the system image.

## Limits of this stage

- `libsefar_base.a` has seventeen files of Base: files, time, threads,
  synchronisation and local sockets. Thread numbers come from Sefar's header.
  This build supports stream sockets only. Asking for the sender's identity
  and changing a file's times are refused with `ENOTSUP`. Starting processes
  still needs descriptors and the environment to be passed through spawn. Lock
  metrics and file tracing are off in this separate build, and Rust bindings
  are not built in it.
- `libv8_libplatform.a` adds task queues, worker threads and basic tracing,
  from 13 files of V8.
- The tool only splits an address into its fields. It does not use the network
  and does not judge whether the address is safe. The [separate build's
  patch](standalone.patch) is only for the separate components: it leaves out
  `filesystem:` addresses and the Crubit annotation, and uses the C library's
  diagnostics in Mojo. Do not apply it to the full browser tree.
- The V8 base library has the platform, threads, time, memory and number
  parts. The engine and the snapshot generator are linked in the separate d8
  build below. The Sefar layer supports static linking, and uses V8's fallback
  when V8 asks for a free range of addresses.
- The Mojo library has the public C entry points and their dispatch table.
  Mojo Core still has to be linked and started, channels run, and descriptors
  passed between processes.
- Nothing was run again after the ABI changed. Static archives do not prove
  that every symbol is found when the browser is linked.

## Completing the browser tree

The full tree needs DEPS synchronised and the host's tools. Its patches are
`0001-sefar.patch`, `0002-platform.patch` and `0003-rust.patch`, with
`platform-sefar.cc` under `v8/src/base/platform` and the toolchain in
`build/toolchain/sefar/BUILD.gn`. That toolchain builds static C and C++
targets only. It does not provide a full Rust build, host tools or shared
libraries.

## Generating the GN project on macOS

In the full Chromium tree, `full/0004-mac-clt.patch` is added to the platform
patches above, with patches `0005` to `0007` for sockets, threads and files.
Run `./scripts/gn-sefar.sh` from the project's root once the tree is ready.
Its absolute path can be given in `CHROMIUM_SRC`. The script asks `xcrun` for
the SDK's version and path and for the host's tools. `SEFAR_CLT=0` goes back
to the original Xcode path.

## Building the JavaScript engine

This needs the pinned Chromium and V8 tree in `build/ports/chromium/full` and
Sefar's libraries in `build/sefar-sysroot`. The scripts below complete a tree
that is already there; they do not make a Chromium checkout from nothing.
Fetching the GN files needs the Git data of the revision above in the folder
`upstream` beside it.

```sh
python3 scripts/fetch-chromium-gn.py
python3 scripts/fetch-v8-deps.py
python3 scripts/fetch-chromium-clang.py
make chromium-d8
```

The compiler script checks the SHA-256 of the Clang and libclang packages
before unpacking them. The build command applies the patches in `full/` and in
the platform folder, then GN generates only `//v8:d8` and what it depends on.
It starts with `v8_libbase` and `v8_libplatform` before the engine. Three jobs
run at once by default; `JOBS` changes that. The code generators run on the
Mac with the host's SDK. Files for the target use `x86_64-unknown-sefar` and
Sefar's headers. Temporal and Perfetto tracing are off in the present d8
configuration.

`make d8-iso` makes the development image `build/sefar-d8.iso` with
`native-only`, and puts `snapshot_blob.bin` and `icudtl.dat` beside `/bin/d8`.
Start the program by its full path so that it finds its data. For a run by
itself before login, use the demo image.

```sh
DEVELOPER_DIR=/Library/Developer/CommandLineTools make d8-demo
./scripts/run-qemu.sh build/sefar-d8-demo.iso -display none -nic none -m 1536M
```

QEMU's serial port recorded this in `build/ports/chromium/d8-sefar-boot.log`:

```text
[d8] starting native V8
Sefar V8 16.0.141.13 / JS result 42
[d8] exit: Ok(0)
```

d8 runs with the interpreter by default, because the memory rights the JIT asks
for were refused under W^X, which stayed in force. The demo tests running
JavaScript only, not Blink, the network or WebAssembly.

## Preparing the target that draws without a screen

The next steps need more disk space and the partial Git tree in
`build/ports/chromium/upstream`. Check that it is there before fetching.
Fetching GN files checks each file's digest against the tree of the pinned
revision, and fetching host tools checks SHA-256. Other source archives come
over HTTPS at fixed revisions; these scripts have no separate archive digests
for them.

```sh
python3 scripts/fetch-chromium-clang.py --with-rust
python3 scripts/fetch-chromium-cxx.py
python3 scripts/fetch-chromium-graphics.py
python3 scripts/fetch-chromium-headless.py
python3 scripts/fetch-chromium-go.py
python3 scripts/fetch-chromium-gn.py --batch
python3 scripts/fetch-chromium-gn.py components/components_strings.grd.gritdeps chrome/app/generated_resources.grd.gritdeps components/components_strings.grd chrome/app/generated_resources.grd
python3 scripts/fetch-chromium-node.py
python3 scripts/fetch-chromium-tsgo.py
python3 scripts/fetch-chromium-esbuild.py
python3 scripts/fetch-chromium-gn.py third_party/expat/include/expat_config/expat_config.h third_party/crc32c/config/crc32c/crc32c_config.h third_party/sframe/namespace.h
make chromium-rust-core
./scripts/prepare-chromium.sh
./scripts/gn-sefar.sh headless
python3 scripts/fetch-headless-inputs.py --fetch
make chromium-headless
```

The drawing target uses the libc++ of this Chromium version, so that Crubit's
types match the C++ ones. The Rust target builds `core`, `compiler_builtins`
and `alloc` with the same definition as relibc. Ninja also builds `std` for the
Sefar platform in `out/headless/local_rustc_sysroot`. This port allocates memory
through relibc and synchronises threads with Sefar's call 83. Other interfaces,
such as Rust's files, network and starting threads straight from Rust, still
need porting and tests of their own. The page test picks Ozone headless, leaves
out loading a shared Vulkan library and Kerberos, and does not record crash
keys until Crashpad is ported. These are development settings. The GN command
makes no boot image and runs no web page. `./scripts/gn-sefar.sh` without
arguments asks for `//chrome:chrome`.

## Testing the runtime on Sefar OS

Once Rust's standard library is built in the headless project, and the
`d8-demo` image too, both images can be tested in QEMU without a network or a
data disk.

```sh
export DEVELOPER_DIR=/Library/Developer/CommandLineTools
make chromium-runtime-test-iso
python3 scripts/test-chromium-native.py
```

The C test starts a second process with `spawn` and gives it a socket as its
input descriptor. The parent makes a buffer after the process has started, then
sends its descriptor with `SCM_RIGHTS`. The test checks `FD_CLOEXEC`, and that
changes show in both shared mappings. The C program starts a thread with
pthread and calls a Rust program that uses HashMap, Mutex and Condvar. After
the thread is joined, it checks that the destructor of its local variable ran.
It also checks that two separate events come back through `epoll` and
`eventfd`, and the identity of both ends of a `socketpair` when `SO_PEERCRED`
is read with a full and with a short length. Each test passes when the expected
result appears and the program exits with 0. The logs are
`build/ports/chromium/runtime-boot.log` and
`build/ports/chromium/d8-sefar-boot.log`.

### Testing Mojo and the picture buffer

With the Chromium tree ready for headless, a separate C++ test can be run.

```sh
make chromium-ipc-test-iso
python3 scripts/test-chromium-native.py --ipc-only
```

`base::LaunchProcess` starts the second process through `SPAWN_WORKER`, with a
socket at descriptor 23. The test uses `gfx::CloneHandleForIPC`,
`mojo::SendmsgWithHandles` and `mojo::SocketRecvmsg` with a buffer shared by two
processes. It checks that there is no standard input and that opening a TCP
socket is refused, then starts another worker to check the right to end it and
to collect its exit status. Showing a window and running a renderer need more
tests.

## Limits of the Chromium build on Sefar OS

A page of Sefar's own server was fetched inside QEMU with `net::URLRequest`.
The test checks for status 200, for the page's title in the body, and that the
process then ends well. It uses a numeric address and plain HTTP inside the
guest. It does not test outside DNS, TLS, or showing the page with Blink.

```sh
make chromium-http-test-iso
python3 scripts/test-chromium-native.py --http-only
```

`obj/base/libbase.a` was built in the headless project with the
`MessagePumpEpoll` event loop, and so were `libmojo_cpp_platform.a` and
`libskia.a`. Making a static archive does not prove that programs link fully or
that Mojo channels work between processes.

`headless_shell` and `sefar-browser` link statically. The browser chooses
`--ozone-platform=sefar` and loads its own interface from `/bin/sefar-ui`. The
page test runs Chromium's engine without a window, and wants JavaScript to
produce the text `Sefar layout 42` from measuring a CSS element and the process
to end well.

```sh
make chromium-headless-test-iso
python3 scripts/test-chromium-native.py --headless-only
```

`make sefar-browser-iso` builds the desktop image. The test of passing frames
and input is separate from the test of the full browser. Loading outside media
decoders is off on Sefar OS. `study.proto` defines the local value
`PLATFORM_SEFAR`, to tell the platform apart when Chromium's experiments are
filtered.

The build uses relibc's `malloc`, with PartitionAlloc for the partitions that
Chromium asks for by name. Memory figures come from `/proc/meminfo`. There are
no mallinfo figures, no mincore and no stack sampling by signals. Asking for
the processor's use returns an error, because the process clock shows the
system's running time. Sefar Display turns PS/2 and USB events into evdev
codes, and Ozone turns those into DOM keys. The browser supports Ctrl+Tab and
Ctrl+Shift+Tab, Ctrl with 1 to 8 for a tab, and Ctrl+9 for the last one.

The browser people use has the `sefar-desktop-browser` switch, which gives it a
desktop identity instead of the test tool's HeadlessChrome. That identity has
the name Sefar and the version of Chromium's engine. The word X11 in the HTTP
identity is there for websites' sake; windows still use Ozone-Sefar. The test
tool's identity does not change.

Hardware acceleration inside Chromium is still off. `display accel` checks how
commands are prepared and does not send them to the hardware. The screen's
driver controls brightness on its own.

## Two Vulkan devices

ANGLE draws WebGL through Vulkan. The browser has two devices for it in one
program: SwiftShader, and a small one of our own over `crates/sefar-3d`, in
[crates/sefar-vk](../../crates/sefar-vk). `scripts/build-sefar-webgl.py`
compiles ours with Chromium's Rust, gives SwiftShader's functions the names
`sw_vk...`, and links both; `front.rs` hands each call to the device it is for.

By default SwiftShader does everything. With
`--sefar-webgl-device=0x5EFA00000001` (patch `full/0142`), or that number in
`/etc/webgl-device` of a trial image, WebGL 1 pages use ours and WebGL 2 stays
with SwiftShader. Ours leaves out pictures of floats, and writes what it cannot
do in the log once. Smooth edges, WebGL's default, take four samples a pixel.
Ours offers them only where the card's driver has drawn its trial pictures with
them at the start and they were right; else a page draws into its canvas
directly and is told so (`full/0144-sefar-no-empty-smoothing.patch`). The same
patch leaves them out for a canvas of more than 1.3 million pixels: samples take
36 bytes a pixel of the 128 MiB that a program may share with the card.

`sefar://gpu` has a table of what the card drew, what went to the processor and
what was not drawn at all, each with its reason (`crates/sefar-vk/src/meter.rs`).

Ours draws on the processor. An image built with `SEFAR_WEBGL_CARD=1` has
`/etc/webgl-card` as well: then pictures live in memory shared with the display
driver, and the graphics card draws (`crates/sefar-vk/src/card.rs`). What the
card does not take, the processor draws on the same pictures. The log says
`WebGL draws with the graphics card` and how many draws went where; without
these lines a test says nothing about the card. Page programs then run on the
card from the browser's main process, unless the image is built with
`SEFAR_DRAW_APART=1` too (`/etc/draw-apart`): then ANGLE, both devices and the
compositor are in a process of their own, started with a right to the card and
to nothing else (`full/0143-sefar-draw-apart.patch`). Pictures of the window
come from it through shared memory (`ozone/sefar_frames.cc`).

```sh
(cd crates/sefar-vk && cargo test)
(cd crates/sefar-vk && SEFAR_VK_CARD="slow picky busy" cargo test)  # a stand-in card
bash scripts/build-browser.sh
python3 -I scripts/test-browser.py IMAGE.iso KEEP_FOLDER webgl two alike
```

`alike` draws 56 small scenes with both kinds of WebGL and compares every
texel. All of this was tried in QEMU only.
