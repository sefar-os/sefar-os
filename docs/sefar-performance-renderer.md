# Sefar Browser rendering checks

## Reproduce

- Run `bash scripts/test-sefar-rendering.sh` for the host damage, Intel BLT encoding and display protocol checks.
- Run `python3 scripts/test-sefar-browser-ui.py` to exercise the local start page, stopped state and desktop controls.
- Use `python3 scripts/bench-sefar-browser.py build/sefar-browser-preview.iso` for offline screenshots. Set OVMF_CODE to the x86_64 UEFI firmware path if needed. Check the window and terminal in each screenshot before using its numbers. The coordinates assume a 1280×800 desktop at the default scale.
- With networking, test News under QEMU with 6 GiB and `-cpu IvyBridge -smp 4 -accel tcg,thread=multi`. Wait for visible headlines and pictures. Open and close a blank tab six times and check the original page. Maximize and restore. Repeat on hardware. A TLS commit alone cannot establish that pixels appeared or that the renderer stayed alive.
- For kernel regressions include linux-net and linux-unix in KTEST_ONLY and run the network helper. The TCP test requires the host echo service at 10.0.2.2 port 17778.

## Initial offline timing

Single QEMU comparison, before renderer recovery and socket changes. Host wall times include emulation. The baseline image was sefar-browser-performance.iso and the second was sefar-browser-perf-display.iso.

| Action | Baseline | Second image |
| --- | ---: | ---: |
| First UI paint | 15.42 s | 12.72 s |
| New tab, median of three | 0.92 s | 0.62 s |
| Close tab, median of three | 1.08 s | 0.62 s |

The first new tab took 1.40 s on the second image and 0.92 s on the baseline. These samples do not measure hardware latency or HTTPS page load time. Boot page cache hits count reuse events. They cannot be converted directly to resident memory savings.

## Graphics

Sefar Display and Ozone propagate damage rectangles. Chromium still uses software rendering.
The Intel Gen7 command encoder follows the [Ivy Bridge programming reference, volume 1 part 4](https://kiwitree.net/~lina/intel-gfx-docs/prm/ivb/ivb_ihd_os_vol1_part4.pdf), sections 1.9.8 and 1.9.14.
Its lines in `display accel` are an offline check: no commands go to the GPU from there. The commands the card really gets come from its signed driver ([gpu-v2.md](gpu-v2.md)). The brightness driver is independent.

## Renderer termination on parallel CPUs

Two four-vCPU diagnostic runs reached fatal Skia assertions in SkMutex.h (owner mismatch) and SkTHash.h (unexpected count). Native abort emits UD2. The re-raised signal can produce a final status of 9 on Sefar. This status alone does not identify an out-of-memory event.

The semaphore in relibc used to pass EAGAIN from FUTEX_WAIT_BITSET to sem_wait if a post raced with entering the kernel. Skia retries EINTR only and can then enter a critical section without a permit. The relibc patch retries the atomic decrement on EAGAIN, preserving the absolute timeout and all other errors. Skia asserts stay enabled.

The native c-threads case uses four competing threads and 8000 acquisitions. In one four-vCPU guest the same object linked against the previous libc failed this check and the patched build passed. This test is timing-sensitive. A single successful run cannot exclude other renderer failures.

## Offline RAM sample

On the patched build with 6 GiB assigned to QEMU, the free memory readings in /proc/meminfo were 5,579,272 KiB before launch, 5,489,392 KiB with one start tab and 5,554,656 KiB after close. The decrease while open was about 88 MiB. About 24 MiB remained below the starting point at the final sample. This is a whole-guest measurement with caches, not browser RSS, a leak test or a measurement of a live news site.

## Final image check

Image SHA-256 `6596017d4b73e237de57798fd53bc63c0ece40cfb3f24fa0b128e7c14b4d4124`. QEMU with four parallel Ivy Bridge vCPUs and 6144 MiB.

The News shortcut was still loading at 15 seconds. At 40 seconds there were headlines and at 75 and 100 seconds an article image was visible. All six returns from Ctrl+T / Ctrl+W showed News. Two of the six new tabs had not finished drawing at the three-second sample. The desktop maximized and restored the window. The page had not filled the right edge of the maximized view. No renderer exit was logged. See build/accel/final4.log and final4-*.png locally.

A desktop SYSINFO call took 7774 ms of elapsed time during this run. The timer covers scheduling and waits as well as execution. SYSINFO reads PMM, heap, scheduler and process counts under separate locks, then writes the result to userspace. The serial timing alone cannot identify a contended lock. Correlate /proc/sefar-locks and /proc/sefar-sched with the next stall on hardware.

## Browser preview after 0.60.0

The 6 GiB UEFI QEMU run (build/matte/final061.log) showed the modern Google
homepage over HTTPS with five tabs. Screenshots confirmed mouse selection,
Ctrl+Tab, Ctrl+Shift+Tab, numbered shortcuts, maximize and restore. Guest
MemFree was 5,391,732 KiB with three tabs, 5,319,608 KiB with five, and
5,699,836 KiB after closing the browser. These are system snapshots. They
cannot establish browser RSS, leak freedom or physical device performance.

QEMU used software rendering. Intel Gen7 dirty rectangle batches were tested
for encoding and bounds only. Hardware submission still needs pinned GPU
buffers, queue ownership, completion tracking and recovery. Separate worker
tests covered IPC and permission denials. Chromium renderer isolation still
requires independent verification.

## Intel and WebGL diagnostics (development builds)

- Run `display accel` for the PCI ID, the display owner, the pointer plane
  and the CPU scene path. On a normal HD 4000 boot the BLT lines are a dry run. The
  ring is a CPU array. No hardware tail is written. The sequence number
  is simulated. The tests exercise wrap padding, overlapping allocations,
  late completions and timeout quarantine. They do not measure GPU speed.
  See [Intel IVB PRM vol 1 part 4, §2.2.5](https://kiwitree.net/~lina/intel-gfx-docs/prm/ivb/ivb_ihd_os_vol1_part4.pdf#page=137).
- Open `sefar://gpu` in the native address bar for two local WebGL probes.
  Each creates its own context, compiles a shader program, draws a red
  triangle on blue and verifies a pixel on each side of the edge. The
  reported renderer may be masked. A software renderer can pass both.
  No general file URL navigation is enabled.
- A developer launch with `/bin/sefar-browser --sefar-egl-test` requests
  EGL instead of setting disable-gpu. The regular launcher keeps its CPU
  fallback. The Sefar EGL view copies a BGRA readback into the existing
  mailbox, since the headless file surface discards frames without a PNG
  directory. This is a full-frame copy, not zero-copy presentation.
  No native EGL/GLES provider for Ivy Bridge is bundled. A hardware cursor
  does not provide GLES, and a BLT engine cannot execute WebGL shaders.


## Software WebGL preview

Build the standard native browser first, using the prepared Chromium checkout
with the pinned Vulkan Memory Allocator and patch 0136. Then run
`python3 -I scripts/build-sefar-webgl.py -j 4`. This generates separate GN
directories for ANGLE and SwiftShader. Each uses its own SPIRV-Tools ABI.
The preview browser and standalone Vulkan test go into `build/sefar-webgl/`.
Use `SEFAR_BROWSER=1 SEFAR_WEBGL_PREVIEW=1 SEFAR_GPU_EXAMPLE=1` when
assembling the preview initrd.
The normal browser still defaults to raster. The preview keeps Viz on raster
and uses ANGLE with static SwiftShader Vulkan (Subzero, CPU) for WebGL.

The desktop reads the monotonic clock for animation. It can blit browser
damage directly into the scene when geometry matches and overlays are absent.
Ozone can snapshot just the accumulated damage up to a quarter of the
surface after a matching full frame has been committed. Resizes require a
fresh full frame. These changes reduce work for small repaints.

- `python3 -I scripts/test-sefar-gpu.py --vulkan build/sefar-webgl-preview.iso`
  checks CPU copy, a 32×32 Vulkan clear, fence and all 1024 pixels.
- `python3 -I scripts/bench-sefar-browser.py --webgl build/sefar-webgl-preview.iso`
  captures browser, maximize, tabs, WebGL and restore. Inspect both context
  results in the PNG. A navigation commit alone cannot verify the draw.
- QEMU with 6 GiB showed WebGL 1 and 2 draw and readback passing with ANGLE
  and SwiftShader. This test exercises the software path only.
- The sixth boot option requests a separate one-shot offscreen hardware BLT
  on 8086:0166.
