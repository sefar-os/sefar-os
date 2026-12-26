# Sefar GPU v2 preview

Desktop Native 0.61.0 boots with `mode=desktop gpu=auto` and a single entry.
Server Native boots with `mode=server`. Both use the native-only kernel.
Keep the separate 0.60.0 desktop image for recovery. The multi-entry
instructions below apply to development builds only.

## Driver SDK

The primary display is selected by PCI ID, independent of laptop brand.
Use userspace/gfx/src/bin/bochsdrv.rs as a complete Rust example.
Build the reference clients from userspace with
`cargo build --offline --release -p gfx`. The signed packages shipped on
the test image still speak v1. Rebuilding the examples does not sign them.

1. Declare `kind = "display-driver"` and list supported PCI IDs in
   `devices`, for example `devices = ["1234:1111"]` for Bochs. Use the
   existing Sefar signed package process. Auto mode checks /disk/drivers,
   /lib/drivers and /share/drivers in order, by filename within each.
   The first manifest match wins. Kernel authorization is mandatory.
   Failure to start the selected package leaves firmware display available.
2. Check the PCI identity again, claim the device, map the BAR and validate
   the XRGB8888 scanout. Publish it with libsefar::gfx_set_scanout.
3. For a CPU copy provider, create libsefar::gpu::driver::Linear with the
   exclusive writable framebuffer mapping and its byte length. Call
   register(generation, width, height, pitch_bytes) after every successful
   mode set. In the gfx_next loop pass DRIVER_COPY arguments to Linear::copy
   and return its completion status. A hardware copy implementation must
   validate CopyRect::decode and wait for completion before reporting success.
4. To let the card itself draw, implement the `Card` trait of
   [libsefar::gpu::card](../userspace/libsefar/src/gpu/card.rs) in the
   driver and register the services it offers. The kernel knows no display
   card: it gives the driver memory for its card only behind an Intel VT-d
   unit ([the memory calls](abi/sefar-gpu-v1.md)), checks every request, and
   hands it over (`kernel/src/gfx/packaged.rs`). Without VT-d, or when the
   card's engine does not start, the CPU draws. No multi-GPU switching.

## Client contract

GPU syscall 86 accepts v1 or v2. INFO v2 writes nine u64 words, in order
version, generation, driver copy capabilities, PCI vendor/device, width,
height, scanout byte pitch, available mask and active mask. Use
libsefar::gpu::layout(). Available allows attempting the operation. Active
means the resource was initialized, not that a particular frame used it.
Bits 1, 2, 4, 8 and 16 represent scene, layer, tint, page tile and cursor.
The first two banks are tightly packed XRGB, independent of scanout pitch.
Requery after a mode change. Never reuse a generation for another screen.

The banks are ordinary zeroed memory of at most 64 MiB together, made when a
driver registers its services. They belong to one picture: the card loses
them first, then the pages become free once their last mapping is gone.

## Verification

Run bash scripts/test-sefar-rendering.sh and
python3 -I scripts/test-gpu-manager.py build/sefar-gpu2.iso from the root.
Check webgl.png and accel.png. On Bochs expect zero hardware bits and
software Vulkan. On a card with its driver run `display accel` as root before
and after window moves, resizes and sefar://gpu: the line `GPU done:` counts
what the driver finished, and the driver's own messages follow. A request
count alone is insufficient. Chromium tries PAGE_FILL only for eligible opaque
Skia rectangles and repaints on failure.

`gpu-engine=look` on the kernel's command line reports what the driver would
do and changes nothing. Of several drivers for one card the newest version is
started.

Until 2026-12-26 the kernel also held an engine of its own for the Intel HD
4000 (8086:0166). It was replaced by the signed `intel-gen7` driver, which
does the same work outside the kernel, and taken out.
