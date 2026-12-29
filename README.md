<p align="center">
  <img src="docs/design/sefar/sefar-icon.svg" width="112" alt="Sefar OS logo">
</p>

<h1 align="center">Sefar OS</h1>

<p align="center">
  <b>An x86-64 operating system written from scratch in Rust: its own kernel, drivers, desktop and native platform, with a browser built on Chromium.</b>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/version-0.71.0%20preview-D9824F" alt="Version 0.71.0, preview">
  <img src="https://img.shields.io/badge/license-MPL--2.0-blue" alt="License: MPL-2.0">
  <img src="https://img.shields.io/badge/arch-x86--64%20UEFI-555" alt="x86-64 UEFI">
  <a href="https://sefar-os.org"><img src="https://img.shields.io/badge/website-sefar--os.org-1E1410" alt="Website"></a>
</p>

<p align="center">
  <img src="docs/screenshots/0.65/desktop.jpg" width="860" alt="The Sefar OS desktop, version 0.65.1">
</p>

> **Status: preview.** Sefar OS is a research and development project. Most features are tested in QEMU; real-hardware results so far come from three machines, listed in [HARDWARE.md](HARDWARE.md). Do not install it on a computer whose data you need.

## Contents

- [Why Sefar OS](#why-sefar-os)
- [Features](#features)
- [Architecture](#architecture)
- [Screenshots](#screenshots)
- [Try it](#try-it)
- [Build from source](#build-from-source)
- [Project layout](#project-layout)
- [Documentation](#documentation)
- [How it is built](#how-it-is-built)
- [Contributing, security and license](#contributing-security-and-license)

## Why Sefar OS

- **Every layer is its own.** The boot loader, the kernel, the drivers, the file systems, the network stack with TLS 1.3, the desktop and the app platform are written for Sefar OS. The kernel has no crate dependencies; third-party code is limited to what [THIRD_PARTY.md](THIRD_PARTY.md) lists, such as Chromium.
- **Native first.** Apps are signed `.sr` packages built with the Sefar SDK. Compatibility with Linux programs is a separate, last layer, not the base.
- **Safe by design.** Drivers run outside the kernel as signed, sandboxed programs. Apps and AI agents ask for permission through a system sheet that only the desktop can draw. Code pages are never writable (W^X).
- **Arabic and English** throughout, right to left included; Arabic, English and French keyboards.

## Features

✅ works &nbsp;·&nbsp; 🖥️ also confirmed on real hardware &nbsp;·&nbsp; 🚧 in progress

| Area | What it does | Status |
|---|---|---|
| **Kernel** | Rust `no_std`, UEFI boot with Sefar Boot, our own loader, several cores (SMP), preemptive scheduling, isolated processes, W^X and ASLR, its own syscall ABI | ✅ 🖥️ |
| **Desktop** | Sefar Display and the desktop: windows, Dock, Files, Settings with 18 pages, Terminal, System Monitor, lock and first-run screens; liquid glass on the bar, Dock, menus and the side of windows, or none; light and dark themes (Tassili, Silk, Waves) | ✅ 🖥️ |
| **Sefar Browser** | Chromium 160 (Blink, V8) ported to Sefar OS as a native program; WebGL 1 on the graphics card (Intel HD 4000 on real hardware, UHD 630 on a model of the card only), WebGL 2 on the processor through ANGLE and SwiftShader; plays YouTube with sound on real hardware. Bookmarks, history, PDF, downloads, saved passwords, microphone and compiled JavaScript are tested in QEMU only | ✅ 🖥️ |
| **Everyday apps** | Text editor, picture viewer, calculator, pictures of the screen, one clipboard for text and pictures; the editor and the viewer open only the file you give them | ✅ 🖥️ |
| **Sefar Sheet** | A native spreadsheet (`apps/sheet`), a signed package of its own that is not in the image: opens and saves `.xlsx` and `.csv`, 176 functions, sheets from right to left; what it cannot show stays in the file. Tried on the Mac and in QEMU, compared with LibreOffice, never yet with Excel | 🚧 |
| **Graphics** | Sefar GPU Manager picks the signed driver for the card that is present. Intel HD 4000 (Gen7): copies, hardware cursor, and 3D for programs and WebGL pages, with vertex and pixel programs compiled from SPIR-V. Intel UHD 630 (Gen9): resolution, copies and 3D; one of the example's scenes still falls back to the processor on the real card. Each card is held to its own memory with Intel VT-d. Older drivers (up to 0.11.3) froze the test laptop in long 3D runs; three whole nights with later ones went without a freeze | 🚧 🖥️ |
| **Driver SDK** | Write a display driver as a signed `.sr` package outside the kernel; the Bochs driver is the reference | ✅ |
| **Storage** | SATA (AHCI), NVMe, VirtIO; FAT32 and ext2; an installer to the internal disk | ✅ 🖥️ |
| **Updates** | A signed update from a USB drive or from inside, without installing again and with a way back to the version before | ✅ |
| **USB** | xHCI, hubs, keyboard and mouse (HID), also on older USB 2 controllers (EHCI, QEMU only), USB drives: a stick's files appear in `/media/<label>` and in Files | ✅ 🖥️ |
| **Network** | Intel e1000 family, Realtek RTL8168/8111, VirtIO-net; TCP/IP, DHCP, DNS, TLS 1.3 written from scratch, an inbound firewall | ✅ 🖥️ |
| **Wi-Fi** | Intel Centrino 6000 family: its own 802.11 stack, WPA2-PSK and CCMP | ✅ 🖥️ |
| **Sound** | Intel HD Audio and HDMI audio in the kernel; `audio.sr` mixes every program's sound outside the kernel | ✅ 🖥️ |
| **Power** | Its own ACPI interpreter: power button, shutdown, reboot, screen brightness; the lid in QEMU only | ✅ 🖥️ |
| **Apps and SDK** | `ssdk` (macOS and Linux) makes signed `.sr` apps; C and C++ programs run natively on relibc; install asks for an administrator's consent | ✅ |
| **Users and security** | Users and administrators, PBKDF2 passwords, signed system drivers and services, sandboxes, an audit log | ✅ |
| **AI assistant** | An assistant and agents that act only through a permission gateway and a kernel sandbox | ✅ |
| **Linux programs** | Static and dynamic musl programs, in development builds | ✅ |

## Architecture

<p align="center">
  <img src="docs/architecture.svg" width="900" alt="Sefar OS architecture: applications, native platform and system services in user space; the syscall boundary; the Sefar Kernel with its drivers; firmware and hardware">
</p>

Everything above the kernel runs in its own address space. Graphics drivers run as signed, sandboxed services that Sefar GPU Manager starts for the card it finds; the storage, USB, network and sound drivers are in the kernel. The diagram is drawn by `scripts/draw-architecture.py`.

## Screenshots

| | |
|---|---|
| ![Start with its grid of apps](docs/screenshots/0.65/start.jpg) | ![Files](docs/screenshots/0.65/files.jpg) |
| Start | Files |
| ![Settings](docs/screenshots/0.65/settings.jpg) | ![System request to install an app](docs/screenshots/0.65/consent.jpg) |
| Settings | Installing an app asks for consent |
| ![System Monitor](docs/screenshots/0.65/monitor.jpg) | ![Text editor](docs/screenshots/0.65/editor.jpg) |
| System Monitor | Text editor |
| ![Sefar Browser](docs/screenshots/0.65/browser.jpg) | ![Desktop, dark Tassili theme](docs/screenshots/0.65/desktop-dark.jpg) |
| Sefar Browser | Desktop, dark Tassili theme |

Taken in QEMU, versions 0.65.0 and 0.65.1.

## Try it

Download the images from **[sefar-os.org](https://sefar-os.org)**:

- **Desktop Native**: the desktop with Sefar Browser.
- **Server Native**: a console with login, networking and an HTTP server.

This repository holds the source of version 0.71.0. The site says which version each image is, with its size and SHA-256.

Boot one in QEMU with UEFI firmware, or write it to a USB stick. Most features are tested in QEMU; what was confirmed on real computers, and with which version, is in [HARDWARE.md](HARDWARE.md).

## Build from source

**Requirements (macOS):**

```sh
brew install rustup qemu xorriso dosfstools mtools zig
export PATH=/opt/homebrew/opt/rustup/bin:$PATH
```

The pinned toolchain in `rust-toolchain.toml` installs itself. On Linux (Ubuntu 24.04): `sudo apt install qemu-system-x86 ovmf xorriso dosfstools mtools python3 musl-tools`, plus rustup.

| Command | Effect |
|---|---|
| `make run` | build and boot in QEMU; the boot menu offers desktop, console and server |
| `make run MODE=server` | headless: the shell runs in this terminal over the serial port; HTTP on http://localhost:8080 |
| `make test` | boot tests, USB tests and the in-kernel tests at 128 MiB and 4 GiB, plus host checks |
| `make sdk` | the Sefar SDK in `build/sefar-sdk` ([guide](tools/ssdk/README.md), example: `examples/calculator`) |
| `make native-iso` | the Desktop Native image with Sefar Browser (needs the Chromium build, see [ports/chromium](ports/chromium/README.md)) |
| `make lint` | rustfmt and clippy |

**Configuration:** `/disk/system.cfg` (start from `/etc/system.cfg`) sets the host name, time zone, network (`net.mode dhcp` or `static`) and firewall. On the first boot of console or server mode, log in as `root` and choose a password.

## Project layout

| Folder | What is in it |
|---|---|
| `boot/sefar-boot/` | Sefar Boot, our own UEFI loader |
| `kernel/` | the Sefar Kernel: memory, scheduler, syscalls, file systems, drivers, network |
| `apps/` | Sefar Sheet, the spreadsheet: an app built with the SDK |
| `userspace/` | init, the desktop, display and GPU drivers, the audio service, shell and tools |
| `crates/` | shared crates: TLS, Wi-Fi, ACPI (AML), HID, USB, packages, icons, pictures, updates, GPU and 3D |
| `ports/` | changes to outside projects: Chromium, relibc, LLVM's C++ runtime |
| `tools/` | `ssdk` and other host tools |
| `docs/` | guides, design notes and decisions, the ABIs |
| `examples/` | example apps for the SDK |

## Documentation

- [CHANGELOG.md](CHANGELOG.md): what changed in each version
- [HARDWARE.md](HARDWARE.md): the computers it was tested on
- [docs/abi/sefar-c-v1.md](docs/abi/sefar-c-v1.md): the native C ABI
- [tools/ssdk/README.md](tools/ssdk/README.md): making apps
- [ports/chromium/README.md](ports/chromium/README.md): building Sefar Browser
- [docs/abi/sefar-gpu-v1.md](docs/abi/sefar-gpu-v1.md): drawing on the graphics card
- [docs/ai.md](docs/ai.md), [docs/linux-compat.md](docs/linux-compat.md)

## How it is built

Sefar OS is developed by a small team led by its author, with substantial help from AI coding assistants. Every change is reviewed and tested by the project lead, in QEMU and on the test machines in [HARDWARE.md](HARDWARE.md). The design decisions are recorded in [docs/decisions](docs/decisions).

## Contributing, security and license

- How to help: [CONTRIBUTING.md](CONTRIBUTING.md)
- Reporting a vulnerability: [SECURITY.md](SECURITY.md)
- Created by MIMMI MOHAMMED ELDJILALI. Copyright (c) 2026 NET SERVICE OGX. The system is under **MPL-2.0** ([LICENSE](LICENSE)); the SDK and the examples are under **MIT OR Apache-2.0** ([LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE)), so apps may have any license. [LICENSING.md](LICENSING.md) says which part is which. Third-party parts keep their own licenses ([THIRD_PARTY.md](THIRD_PARTY.md)). The licenses cover the code, not the name or the logo: see [TRADEMARK.md](TRADEMARK.md).
