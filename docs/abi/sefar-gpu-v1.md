# Sefar GPU v1

This preview covers one active scanout. A signed display driver can publish
capabilities and handle synchronous copies. Only the display owner can request
a copy. Applications continue to present through Sefar Display.

## Native ABI

Use [syscall 86](sefar-c-v1.md) with arguments `1, op, generation, a, b, 0`.
Mapping calls return a positive user address. Other successful calls return zero. Errors return a negative errno. The wire types and validation
rules live in [sefar-gpu](../../crates/sefar-gpu/src/lib.rs).

| op | generation | a | b | caller |
| --- | --- | --- | --- | --- |
| 0 INFO | 0 | writable pointer to seven u64 words | 0 | any |
| 1 REGISTER | current | capability bits | 0 | claiming driver |
| 2 COPY | current | packed points | packed extent | display owner |
| 3 MAP_SCENE | current | 0 | 0 | display owner |
| 4 PRESENT_SCENE | current | x high, y low | width high, height low | mapped owner |
| 5 MAP_LAYER | current | 0 | 0 | mapped owner |
| 6 COMPOSE_LAYER | current | packed points | packed extent | mapped owner |

Operations 3–6 require a desktop started with `gpu=auto` and a driver that
registered these services. Both mappings are private to the display owner,
each holding one picture of the screen's size, XRGB, rows without a gap
between them. PRESENT_SCENE uses 32-bit lanes. COMPOSE_LAYER
uses the COPY lane layout, allowing identical coordinates in two separate
banks. It copies an opaque source rectangle to the scene, synchronously,
before subsequent decorations or presentation. Retiring the display
invalidates submissions; its memory is freed once the last mapping is gone.
The client must serialize access to
the affected regions through return from the syscall.

INFO writes version, generation, capabilities, PCI vendor shifted left by
16 bits OR device ID, width, height and byte pitch, in that order. Width and
height are in pixels. A firmware-only display returns ENODEV. Before a driver
registers its capabilities the bit mask is zero.

REGISTER succeeds once per generation. A new scanout invalidates the previous
registration. Bit 0 (`COPY_RECT`) permits copying disjoint rectangles in the
current image. Bit 1 (`HARDWARE_COPY`) requires bit 0 and indicates that the
driver reports hardware execution. Other bits are reserved and must be zero.
Both preview drivers advertise bit 0 alone.

COPY takes four unsigned 16-bit lanes in a from least to most significant,
ordered source X, source Y, destination X, destination Y. The low two lanes of
b are width and height. The high 32 bits must be zero. Coordinates start at
the top left. Both rectangles must be nonempty, entirely on screen and
disjoint. Adjacent edges are allowed.

The SDK exposes [libsefar::gpu](../../userspace/libsefar/src/gpu.rs).
For example, with an acquired screen of at least 32 by 8 pixels,

```rust
use libsefar::{gpu, Result};

fn copy_sample() -> Result<()> {
    let screen = gpu::info()?;
    gpu::copy(screen.generation, gpu::CopyRect {
        src: (0, 0), dst: (16, 0), width: 16, height: 8,
    })
}
```

For a stale generation at submission, EAGAIN means the owner must refresh
the mapping and recheck geometry before retrying. EBUSY indicates another
outstanding request. On driver loss or timeout, recheck the display state.
Retain the ability to repaint from the compositor's own buffer.

## Adding a driver

1. Supply a signed display-driver package listing supported PCI IDs. Claim
   the matching device and publish the validated scanout with `gfx_set_scanout`.
2. Call `gpu::register` with the returned generation and supported bits.
   Repeat after every successful mode change. Preserve the legacy display
   path on systems where the call is unavailable.
3. In the `gfx_next` loop handle `gpu::DRIVER_COPY` (0x100). The two payload
   words carry a and b unchanged. Decode them again against the current
   driver mapping. Acknowledge with zero only after the copy has completed.
   See [the CPU implementation](../../userspace/libsefar/src/gpu/driver.rs).
   A driver gets all of this, and the drawing services below, from
   [libsefar::gpu::card](../../userspace/libsefar/src/gpu/card.rs): it
   implements the `Card` trait and calls `serve`.
4. Verify new drivers on their target devices. A different command engine
   still requires its own implementation, inside the driver. The API
   supplies no raw command stream, 3D context or EGL provider.

## Memory for the card's engine

Version 2 of the call (first argument 2), for the claiming driver only. The
kernel gives a card memory only behind an Intel VT-d unit, so the card
reaches the memory the firmware keeps for it, the pages given here and
nothing else. Without a unit every operation fails with ENODEV and the
driver leaves drawing to the CPU. `libsefar::gpu::driver::Dma` wraps them.

| op | generation | a | b | result |
| --- | --- | --- | --- | --- |
| 12 DMA_OPEN | 0 | pointer to 17 u64 words | 0 | count, then (base, end) of each range the firmware keeps; changes nothing |
| 12 DMA_OPEN | 0 | 0 | 1 | turns the unit on; before the first picture |
| 13 DMA_ALLOC | 0 | bytes, a multiple of 4096 | pointer to two words | the driver's address and the card's |
| 14 DMA_FREE | 0 | the card's address | 0 | the card must be done with it |
| 15 DMA_BANK | current | 0 scene, 1 layer, 2 tile | pointer to one word | the card's address, until the picture changes |

A driver checks between the two DMA_OPEN calls that its picture lies in the
kept ranges. If it does not, turning the unit on would darken the screen.
The kernel never hands out a physical address of RAM. At the end of a
driver it takes everything back before the pages are used again.

## Requests from the kernel itself

`gfx_next` also delivers these. Nobody waits for the answer.

| request | a | b | meaning |
| --- | --- | --- | --- |
| 0x300 RENEW | 0 | 0 | the desktop is gone: publish the same picture again |
| 0x301 MOVE_POINTER | x | y | newest place of the card's own pointer; a non-zero answer withdraws it |

A driver offers the pointer with the CURSOR bit, both as available and as
hardware.

## Programs that draw with the card

`crates/sefar-gpu/src/apps.rs`, `kernel/src/gfx/apps.rs`; version 2,
generation 0. A program shares one piece of memory with the driver and says
"do what is written there". The kernel does not read it. What is written is
an order of `crates/sefar-3d/src/wire.rs`; the driver copies it, checks the
copy and draws, or refuses it and the program draws on the CPU
(`sefar_3d::Far`, `libsefar::gpu::app`).

An order that starts with 0x5333_4407 (`crates/sefar-3d/src/shared.rs`) draws
on pictures that stay in the program's memory from one order to the next. The
driver then answers in the first 16 words how many of the draws are done, and
why the next one is not. The program writes its caches back before an order
and drops what they hold of the pictures after it.

| op | who | a | b | result |
| --- | --- | --- | --- | --- |
| 16 OPEN | program | bytes, a multiple of 4096, at most 128 MiB | pointer to one word | the memory's address; one per program |
| 17 RUN | program | words of the order | 0 | returns when it is done. EINVAL: not this one. EBUSY: nobody took it in 5 s. ENODEV: no more orders |
| 18 CLOSE | program | 0 | 0 | the memory leaves the card; the program's own mapping stays |
| 19 SERVE | driver | 1 or 0 | 0 | takes orders from now on, or no more |
| 20 TAKE | driver | the program's number, its order in hand | pointer to three words | the driver's address, the card's (0 without VT-d), bytes; once |
| 21 BUSY | driver | microseconds the engines worked so far | 0 | shown in `/proc/sefar-gpu` |

`gfx_next` gives the driver 0x302 JOB (program, words), answered with 0 done,
1 refused or 2 no more of this program, and 0x303 GONE (program, 0). Only
after the answer to GONE does the memory leave the card and become free.
The desktop's requests go first. At most 4 programs and 192 MiB together;
memory counts until its last mapping is gone. A driver that keeps an order
for a second is stopped. Not for Linux programs, programs that compile code
and isolated programs, except one that was started for the card
(`SPAWN_WORKER` with bit 62, docs/abi/sefar-c-v1.md): it has the card and
nothing else. No web page's process reaches the card.

## Tests

Run `bash scripts/test-sefar-rendering.sh` for the host suite.
`scripts/test-gpu-programs.py` and `scripts/test-gpu-cube.py` test programs
that draw, with a test build of the Bochs driver.
Run `python3 -I scripts/test-sefar-gpu.py build/sefar-gpu-api.iso` on a
fresh preview image with the default boot menu and QEMU Bochs video. Set
`OVMF_CODE` to the x86-64 UEFI firmware path if needed. This checks CPU
copy and readback, Intel package verification and wrong-card refusal.
The computers it was tried on are in [HARDWARE.md](../../HARDWARE.md).

For the install-and-reboot test, build a separate initrd with
`SEFAR_TEST_INSTALL_BOCHS=1` so that Bochs is installable instead of loaded
at boot. Package that image with `MODE=console BOOT_MENU_TIMEOUT=0`. Run
`python3 -I scripts/test-sefar-gpu.py --install-bochs path/to/test.iso`.
The script uses `mkfs.fat` to create a disposable disk in a new directory
under `build`, confirms driver absence, installs the package and boots a
second VM against the same disk to check registration and pixel readback.
