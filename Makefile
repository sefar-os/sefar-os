# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0

# Sefar OS build entry point. Usage: make | make run | make test | make clean
# Homebrew installs rustup keg-only; make sure cargo is found without shell setup.
export PATH := /opt/homebrew/opt/rustup/bin:$(PATH)
LIMINE_VERSION := v9.6.7-binary
BUILD          := build
ISO            := $(BUILD)/sefar-os.iso
PROFILE        ?= dev
KERNEL_DIR     := kernel
FEATURES       ?=
export NATIVE_ONLY := $(if $(findstring native-only,$(FEATURES)),1,0)

ifeq ($(PROFILE),dev)
KERNEL_BIN := $(KERNEL_DIR)/target/x86_64-unknown-none/debug/kernel
else
KERNEL_BIN := $(KERNEL_DIR)/target/x86_64-unknown-none/$(PROFILE)/kernel
endif

# Rust writes source paths into what it builds (panic messages, debug
# information). These two rules write this computer's folders there as ~
# (the home folder: rustup's toolchain, cargo's registry) and as sefar-os
# (this checkout), so that no program or ISO names them; the last rule
# that matches is used. Computed here, so that no file in the repository
# holds a path; scripts/check-no-home.py checks the result
# (docs/home-path-plan.md).
REMAP_HOME := --remap-path-prefix=$(HOME)=~
REMAP_TREE := --remap-path-prefix=$(CURDIR)=sefar-os
# Added to the rustflags of kernel/ and userspace/.cargo/config.toml, as
# TOML strings: the checkout's folder name may hold a space.
REMAP      := --config 'target.x86_64-unknown-none.rustflags=["$(REMAP_HOME)", "$(REMAP_TREE)"]'

.PHONY: all kernel userspace initrd iso run debug test lint clean distclean sdk syskey

all: iso

.PHONY: chromium-url chromium-base native-iso
chromium-url:
	./scripts/build-chromium.sh sefar-url

chromium-base:
	./scripts/build-chromium.sh sefar-url sefar_base v8_libbase v8_libplatform mojo_system

.PHONY: chromium-rust-core
chromium-rust-core:
	./scripts/build-chromium-rust-core.sh

.PHONY: chromium-http-test-iso
chromium-http-test-iso:
	./scripts/build-headless.sh sefar-http-test
	$(MAKE) iso MODE=console BOOT_MENU_TIMEOUT=0 FEATURES=native-only CMDLINE_EXTRA=c-test CHROMIUM_HTTP_TEST=1 ISO=$(BUILD)/sefar-http-test.iso

.PHONY: chromium-ipc-test-iso
chromium-ipc-test-iso:
	./scripts/build-headless.sh sefar-ipc-test
	$(MAKE) iso MODE=console BOOT_MENU_TIMEOUT=0 FEATURES=native-only CMDLINE_EXTRA=c-test CHROMIUM_IPC_TEST=1 ISO=$(BUILD)/sefar-ipc-test.iso

.PHONY: chromium-runtime-test-iso
chromium-runtime-test-iso:
	./scripts/build-chromium-runtime-test.sh
	$(MAKE) iso MODE=console BOOT_MENU_TIMEOUT=0 FEATURES=native-only CMDLINE_EXTRA=c-test CHROMIUM_RUNTIME_TEST=1 ISO=$(BUILD)/sefar-runtime-test.iso

.PHONY: chromium-headless
chromium-headless:
	./scripts/build-headless.sh

.PHONY: chromium-headless-test-iso
chromium-headless-test-iso: chromium-headless
	$(MAKE) iso FEATURES=native-only SEFAR_HEADLESS_TEST=1 MODE=console BOOT_MENU_TIMEOUT=0 ISO=$(BUILD)/sefar-headless-test.iso

.PHONY: sefar-display-test-iso
sefar-display-test-iso:
	./scripts/build-sefar-display-test.sh
	$(MAKE) iso FEATURES=native-only SEFAR_DISPLAY_TEST=1 MODE=console BOOT_MENU_TIMEOUT=0 ISO=$(BUILD)/sefar-display-test.iso

.PHONY: sefar-browser sefar-browser-iso
sefar-browser:
	./scripts/build-headless.sh sefar-browser

sefar-browser-iso: sefar-browser
	$(MAKE) iso FEATURES=native-only SEFAR_BROWSER=1 MODE=desktop BOOT_MENU_TIMEOUT=0 ISO=$(BUILD)/sefar-browser.iso

.PHONY: chromium-d8
chromium-d8:
	./scripts/build-d8.sh

.PHONY: d8-iso
d8-iso: chromium-d8
	$(MAKE) iso FEATURES=native-only CHROMIUM_D8=1 ISO=$(BUILD)/sefar-d8.iso

.PHONY: d8-demo
d8-demo: chromium-d8
	$(MAKE) iso FEATURES=native-only CHROMIUM_D8=1 SEFAR_D8_DEMO=1 MODE=console BOOT_MENU_TIMEOUT=0 ISO=$(BUILD)/sefar-d8-demo.iso

native-iso: chromium-base
	$(MAKE) iso FEATURES=native-only CHROMIUM_URL=1 ISO=$(BUILD)/sefar-native.iso

# The Sefar OS key (docs/display-step-b-plan.md): a system runs only display
# drivers, and takes only updates, signed with the key it was built for. Its
# secret half is the owner's ~/.sefar/system.key, never in these sources, and
# signs only what people get: name it for those builds,
# SYSTEM_KEY=~/.sefar/system.key. Every other build (tests, CI, another
# developer) signs with this checkout's own key in build/, made on first use,
# so a file made for a test is worth nothing on a real computer.
SYSTEM_KEY ?= $(BUILD)/dev-system.key
export SYSTEM_KEY
SIGNER := tools/ssdk/target/release/ssdk
export SIGNER
syskey:
	cd tools/ssdk && cargo build --release --quiet
	mkdir -p $(BUILD)
	$(SIGNER) public-key "$(SYSTEM_KEY)" $(BUILD)/system.pub

kernel: syskey
	cd $(KERNEL_DIR) && cargo build --profile $(PROFILE) $(REMAP) $(if $(FEATURES),--features $(FEATURES))

userspace:
	cd userspace && cargo build --release $(REMAP)

# A display driver as its own signed package, installed from a file, not in
# the image (docs/intel-gpu-plan.md): make driver DRIVER=intel-gen7
.PHONY: driver
driver: syskey userspace
	./scripts/build-driver.sh $(DRIVER)

# The boot loader of the ISO and of the systems it installs is Sefar Boot
# (docs/decisions/0035-sefar-boot.md). LOADER=limine builds with the loader
# used before it, to compare the two; only then is Limine fetched.
LOADER ?= sefar
export LOADER
LIMINE := $(if $(filter limine,$(LOADER)),$(BUILD)/limine/BOOTX64.EFI)
# BOOT_MENU=none: the desktop starts without a menu.
export BOOT_MENU

# Sefar Boot is all our own: a crate from anywhere else stops the build.
.PHONY: sefar-boot
sefar-boot:
	mkdir -p $(BUILD)
	! grep -q '^source = ' boot/sefar-boot/Cargo.lock
	cd boot/sefar-boot && cargo build --release --locked --config 'target.x86_64-unknown-uefi.rustflags=["$(REMAP_HOME)", "$(REMAP_TREE)"]'
	cp boot/sefar-boot/target/x86_64-unknown-uefi/release/sefar-boot.efi $(BUILD)/sefar-boot.efi

# The initrd carries the loader's UEFI program for the installer (/share/install).
initrd: userspace syskey sefar-boot $(LIMINE)
	mkdir -p $(BUILD)
	./scripts/build-initrd.sh $(BUILD)/initrd.tar

$(BUILD)/limine/BOOTX64.EFI:
	mkdir -p $(BUILD)
	rm -rf $(BUILD)/limine
	git clone --depth 1 --branch $(LIMINE_VERSION) https://github.com/limine-bootloader/limine.git $(BUILD)/limine

# MODE=desktop|console|server selects the default boot-menu entry.
MODE ?= desktop
export MODE
export BOOT_MENU_TIMEOUT BOOT_DEFAULT CMDLINE_EXTRA

iso: kernel initrd sefar-boot $(LIMINE)
	./scripts/build-iso.sh "$(KERNEL_BIN)" "$(ISO)"

# Persistent disk for `make run` (created once; delete it to start fresh).
$(BUILD)/disk.img:
	mkdir -p $(BUILD)
	./scripts/make-disk.sh $@

# For trying the system by hand: more memory and CPUs than the tests use,
# and QEMU's multi-threaded translation (on an ARM Mac every x86 instruction
# is translated in software, so this matters). RUN_MEM / RUN_CPUS override.
RUN_MEM  ?= 2G
RUN_CPUS ?= 4
# The SDK folder (docs/sdk-plan.md): ssdk and the crates apps build on,
# for building apps outside these sources.
SDK  := $(BUILD)/sefar-sdk
SSDK := $(SDK)/bin/ssdk
# ssdk has no rustflags of its own: the same two rules reach the cargo
# that make-sdk.py runs through the environment, 0x1f between them.
sdk:
	CARGO_ENCODED_RUSTFLAGS="$$(printf '%s\037%s' '$(REMAP_HOME)' '$(REMAP_TREE)')" \
	  python3 -I scripts/make-sdk.py $(SDK)

run: iso $(BUILD)/disk.img
	NET=1 DISK=$(BUILD)/disk.img ./scripts/run-qemu.sh "$(ISO)" \
	  -m $(RUN_MEM) -smp $(RUN_CPUS) -accel tcg,thread=multi,tb-size=512

debug: iso $(BUILD)/disk.img
	NET=1 DISK=$(BUILD)/disk.img ./scripts/run-qemu.sh "$(ISO)" -s -S

TEST_DISK := $(BUILD)/test-disk.img
# The tests that need only Rust and Python, no QEMU: some minutes.
.PHONY: test-host
test-host:
	mkdir -p $(BUILD)
	cd crates/aml && cargo test --quiet
	cd crates/hid && cargo test --quiet
	cd crates/usb-host && cargo test --quiet
	# 3D: the reader of programs and the renderer on the CPU, with every
	# overflow caught; then the cube on Sefar OS gives the same picture.
	cd crates/sefar-3d && CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS=true CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true cargo test --release --quiet
	# The browser's Vulkan device over it, called as ANGLE calls it.
	cd crates/sefar-vk && cargo test --quiet
	cd crates/tls && cargo test --quiet
	cd crates/wifi && cargo test --quiet
	cd crates/manifest && cargo test --quiet
	cd crates/package && cargo test --quiet
	cd crates/sefar-icon && cargo test --quiet
	cd crates/picture && cargo test --quiet
	cd crates/vault && cargo test --quiet
	# Text fields and caret places (gui), over a stand-in for the system.
	python3 -I scripts/preview-app.py test
	cd tools/ssdk && cargo test --quiet
	# Sefar Boot's own logic: ISO 9660, ELF, the menu, the memory map.
	cd boot/sefar-boot && cargo test --quiet --lib --target $$(rustc -vV | sed -n 's/^host: //p')
	# The system's update file: its signature, its files, the two versions' menu.
	cd crates/system-update && cargo test --quiet
	# The spreadsheet's cells, formulas and files; the formulas' answers are
	# compared with those of another program (tests/known.txt).
	cd apps/sheet/core && cargo test --release --quiet
	# The calculator's arithmetic, on this computer (it uses only `core`).
	rustc --edition 2024 --test examples/calculator/src/decimal.rs -o $(BUILD)/calculator-decimal-test
	$(BUILD)/calculator-decimal-test --quiet
	# Its layout, at every size of the window.
	rustc --edition 2024 --test examples/calculator/src/layout.rs -o $(BUILD)/calculator-layout-test
	$(BUILD)/calculator-layout-test --quiet
	# TCP window recovery, retries and closing with an in-memory peer.
	rustc --edition 2024 --test scripts/test-tcp.rs -o $(BUILD)/tcp-test
	$(BUILD)/tcp-test --quiet
	# The look file (gui/src/look.rs): the settings file it reads and writes,
	# and the rules of its colours (light never warm, text stands out).
	rustc --edition 2024 --test userspace/gui/src/look.rs -o $(BUILD)/look-test
	$(BUILD)/look-test --quiet
	# The desktop's frame (desktop/src/frame.rs): a window's trust label never
	# gives way in its title bar; what the top bar drops when it is narrow.
	rustc --edition 2024 --test userspace/desktop/src/frame.rs -o $(BUILD)/frame-test
	$(BUILD)/frame-test --quiet
	# What an agent's request says in plain words (desktop/src/said.rs).
	rustc --edition 2024 --test userspace/desktop/src/said.rs -o $(BUILD)/said-test
	$(BUILD)/said-test --quiet
	# The glass (gui/src/glass.rs).
	sh scripts/test-glass.sh
	# The shapes and shadows (gui/src/shapes.rs).
	sh scripts/test-shapes.sh
	sh scripts/test-machine.sh
	# System Monitor's figures (desktop/src/usage.rs).
	rustc --edition 2024 --test userspace/desktop/src/usage.rs -o $(BUILD)/usage-test
	$(BUILD)/usage-test --quiet

# All of them: test-host, then the whole system in QEMU, about an hour or more.
test: test-host
	$(MAKE) iso MODE=server BOOT_MENU_TIMEOUT=0
	# Nothing built names this computer's home folder: the ISO, and the
	# initrd it carries compressed (scripts/check-no-home.py).
	python3 -I scripts/check-no-home.py "$(ISO)" $(BUILD)/initrd.tar
	python3 -I scripts/test-server-mode.py "$(ISO)"
	python3 -I scripts/test-install.py "$(ISO)"
	python3 -I scripts/test-ssd-layout.py "$(ISO)"
	# A newer version over an installed one, from USB and from a signed file:
	# accounts and files stay, and the version before starts again.
	$(MAKE) sdk
	LOADER=sefar BOOT_MENU=none SEFAR_VERSION=0.62.0 $(MAKE) iso MODE=server BOOT_MENU_TIMEOUT=0 ISO=$(BUILD)/update-1.iso
	LOADER=sefar BOOT_MENU=none SEFAR_VERSION=0.63.0 $(MAKE) iso MODE=server BOOT_MENU_TIMEOUT=0 ISO=$(BUILD)/update-2.iso
	python3 -I scripts/test-system-update.py $(BUILD)/update-1.iso $(BUILD)/update-2.iso prepare
	python3 -I scripts/test-system-update.py $(BUILD)/update-1.iso $(BUILD)/update-2.iso usb
	python3 -I scripts/test-system-update.py $(BUILD)/update-1.iso $(BUILD)/update-2.iso file
	$(MAKE) iso MODE=server BOOT_MENU_TIMEOUT=0
	# Sefar Boot from a CD, a USB drive and a FAT disk; its menu and errors.
	python3 -I scripts/test-sefar-boot.py "$(ISO)"
	python3 -I scripts/test-power.py "$(ISO)"
	# Apps built with the SDK folder, outside these sources, run from /disk.
	$(MAKE) sdk
	python3 -I scripts/check-no-home.py $(SDK)
	python3 -I scripts/test-sdk.py "$(ISO)" $(SSDK)
	python3 -I scripts/test-cube.py "$(ISO)" $(SSDK)
	# The same app installed, started and removed on the desktop, by mouse.
	$(MAKE) iso MODE=desktop BOOT_MENU_TIMEOUT=0 ISO=$(BUILD)/app-desktop.iso
	python3 -I scripts/test-app-desktop.py $(BUILD)/app-desktop.iso examples/calculator/out/calculator.sr
	# The basic apps on the same ISO: sizes, saving, clipboard, screenshots, icons.
	python3 -I scripts/test-basic-apps.py $(BUILD)/app-desktop.iso light en
	# The spreadsheet on the same ISO: typed, saved, opened again, a file of
	# LibreOffice changed (sheet-foreign.py makes it, where there is one); and
	# the power that goes while a file is saved.
	$(SSDK) package --offline --key $(BUILD)/notice.key apps/sheet > /dev/null
	python3 -I scripts/test-sheet.py $(BUILD)/app-desktop.iso apps/sheet/out/sheet.sr light ar
	python3 -I scripts/test-save-power.py $(BUILD)/app-desktop.iso apps/sheet/out/sheet.sr
	# Settings > Display on the same ISO: modes, Keep, back after 15 s.
	python3 -I scripts/test-display.py $(BUILD)/app-desktop.iso
	# The sound panel and Settings > Sound on the same ISO, by mouse; heard in a WAV.
	python3 -I scripts/test-sound-ui.py $(BUILD)/app-desktop.iso
	# The boot splash on the same desktop ISO: logo, bar, Esc.
	$(MAKE) iso MODE=desktop BOOT_MENU_TIMEOUT=0 BOOT_DEFAULT=4 ISO=$(BUILD)/verbose.iso
	python3 -I scripts/test-splash.py $(BUILD)/app-desktop.iso $(BUILD)/verbose.iso
	# First run and login, on a desktop ISO that acts as an installed system.
	$(MAKE) iso MODE=desktop BOOT_MENU_TIMEOUT=0 CMDLINE_EXTRA=installed ISO=$(BUILD)/login.iso
	python3 -I scripts/test-login.py $(BUILD)/login.iso examples/calculator/out/calculator.sr
	# The power goes while the lists of people and passwords are written.
	python3 -I scripts/test-accounts-power.py "$(ISO)" $(BUILD)/login.iso
	# Settings: its pages, what they do, and that it is kept.
	python3 -I scripts/make-battery-ssdt.py $(BUILD)/battery-ssdt.aml
	for part in look choose computer typing away; do \
	  python3 -I scripts/test-settings.py $(BUILD)/login.iso $$part || exit 1; \
	done
	$(SSDK) package --offline --key $(BUILD)/notice.key examples/notice > /dev/null
	python3 -I scripts/test-settings.py $(BUILD)/login.iso notices examples/notice/out/notice.sr
	# On the same ISO: a computer without a PS/2 controller, and without a serial port.
	python3 -I scripts/test-no-ps2.py $(BUILD)/login.iso
	# On the same ISO: keyboard and pointer on EHCI, a screen of 2560 x 1600.
	python3 -I scripts/test-old-usb.py $(BUILD)/login.iso
	# On the same ISO: passwords are not copied, pasted or photographed; limits.
	python3 -I scripts/test-app-safety.py $(BUILD)/login.iso examples/calculator/out/calculator.sr
	# On the same ISO: several files selected, copied to a slow USB drive, stopped.
	python3 -I scripts/test-files.py $(BUILD)/login.iso
	# Programs that draw with the card: misuse, a killed program, a silent
	# driver, without and with an IOMMU; then the cube on the desktop.
	SEFAR_TEST_PROGRAMS=1 $(MAKE) iso MODE=server BOOT_MENU_TIMEOUT=0 ISO=$(BUILD)/gpu-programs.iso
	python3 -I scripts/test-gpu-programs.py $(BUILD)/gpu-programs.iso
	python3 -I scripts/test-gpu-programs.py $(BUILD)/gpu-programs.iso vtd
	SEFAR_TEST_PROGRAMS=1 $(MAKE) iso MODE=desktop BOOT_MENU_TIMEOUT=0 CMDLINE_EXTRA="gpu=auto installed" ISO=$(BUILD)/gpu-programs-desktop.iso
	$(SSDK) package --offline --key $(BUILD)/notice.key examples/cube > /dev/null
	python3 -I scripts/test-gpu-cube.py $(BUILD)/gpu-programs-desktop.iso examples/cube/out/cube.sr
	# System Monitor on the desktop: its figures, ending a program, no driver.
	SEFAR_TEST_PROGRAMS=1 $(MAKE) iso MODE=desktop BOOT_MENU_TIMEOUT=0 CMDLINE_EXTRA=installed ISO=$(BUILD)/monitor.iso
	python3 -I scripts/test-monitor.py $(BUILD)/monitor.iso
	python3 -I scripts/test-monitor.py $(BUILD)/monitor.iso ar light 1366x768 virtio
	# Sound, heard through QEMU's WAV file: the HDA driver alone (audio 1),
	# then the audio.sr service mixing two programs and coming back (audio 2).
	$(MAKE) iso MODE=console BOOT_MENU_TIMEOUT=0 CMDLINE_EXTRA=audio-test=kernel ISO=$(BUILD)/audio-kernel.iso
	$(MAKE) iso MODE=console BOOT_MENU_TIMEOUT=0 CMDLINE_EXTRA=audio-test ISO=$(BUILD)/audio.iso
	python3 -I scripts/test-audio.py $(BUILD)/audio-kernel.iso $(BUILD)/audio.iso
	# Native C programs on relibc, Sefar's C library (docs/c1-libc-plan.md).
	./scripts/build-c-tests.sh
	$(MAKE) iso MODE=console BOOT_MENU_TIMEOUT=0 CMDLINE_EXTRA=c-test C_TESTS=1 ISO=$(BUILD)/c.iso
	python3 -I scripts/test-c.py $(BUILD)/c.iso
	$(MAKE) iso MODE=console BOOT_MENU_TIMEOUT=0
	python3 -I scripts/test-usb.py "$(ISO)"
	python3 -I scripts/test-usb-hotplug.py "$(ISO)"
	python3 -I scripts/test-link.py "$(ISO)"
	$(MAKE) iso FEATURES=ktest BOOT_MENU_TIMEOUT=0
	python3 -I scripts/make-battery-ssdt.py $(BUILD)/battery-ssdt.aml
	# 320M: the initrd alone is 102 MB unpacked and 45 MB packed, and with
	# 288M CPython's tests had no memory left.
	for cfg in "320M 2" "4G 4"; do \
	  set -- $$cfg; \
	  ./scripts/make-disk.sh $(TEST_DISK) && \
	  ./scripts/with-net-helper.sh env NET=1 HW=1 TIMEOUT=240 DISK=$(TEST_DISK) ./scripts/test-boot.sh "$(ISO)" -m $$1 -smp $$2 -acpitable file=$(BUILD)/battery-ssdt.aml && \
	  ./scripts/check-disk.sh $(TEST_DISK) || exit 1; \
	done
	# The network tests again with an Intel 82574 (QEMU's e1000e) as the
	# only card: the polled driver carries the whole stack.
	KTEST_ONLY="net:" $(MAKE) iso FEATURES=ktest BOOT_MENU_TIMEOUT=0
	./scripts/make-disk.sh $(TEST_DISK)
	./scripts/with-net-helper.sh env NET=1 NIC_DEVICE=e1000e DISK=$(TEST_DISK) ./scripts/test-boot.sh "$(ISO)" -m 256M -smp 2

lint: syskey
	python3 -I scripts/license-headers.py --check
	cmp kernel/src/drivers/font8x16.bin userspace/gui/fonts/font8x16.bin
	cd $(KERNEL_DIR) && cargo fmt --check && cargo clippy -- -D warnings && cargo clippy --features ktest -- -D warnings
	cd userspace && cargo fmt --check && cargo clippy --release -- -D warnings
	cd crates/aml && cargo fmt --check && cargo clippy --all-targets -- -D warnings
	cd crates/hid && cargo fmt --check && cargo clippy --all-targets -- -D warnings
	cd crates/usb-host && cargo fmt --check && cargo clippy --all-targets -- -D warnings
	cd crates/sefar-3d && cargo fmt --check && cargo clippy --all-targets -- -D warnings
	cd crates/tls && cargo fmt --check && cargo clippy --all-targets -- -D warnings
	cd crates/wifi && cargo fmt --check && cargo clippy --all-targets -- -D warnings
	cd crates/manifest && cargo fmt --check && cargo clippy --all-targets -- -D warnings
	cd apps/sheet/core && cargo fmt --check && cargo clippy --release --all-targets -- -D warnings
	cd crates/sefar-icon && cargo fmt --check && cargo clippy --all-targets -- -D warnings
	cd crates/boot-info && cargo fmt --check && cargo clippy -- -D warnings
	cd crates/system-update && cargo fmt --check && cargo clippy --all-targets -- -D warnings
	cd crates/package && cargo fmt --check && cargo clippy --all-targets -- -D warnings
	cd crates/picture && cargo fmt --check && cargo clippy --all-targets -- -D warnings
	cd crates/vault && cargo fmt --check && cargo clippy --all-targets -- -D warnings
	cd crates/sefar-gpu && cargo fmt --check && cargo clippy --all-targets -- -D warnings
	cd crates/sefar-vk && cargo fmt --check && cargo clippy --all-targets -- -D warnings
	cd boot/sefar-boot && cargo fmt --check && cargo clippy --release -- -D warnings
	cd tools/ssdk && cargo fmt --check && cargo clippy --all-targets -- -D warnings
	$(MAKE) sdk
	$(SSDK) build --offline examples/calculator > /dev/null
	$(SSDK) build --offline examples/cube > /dev/null
	$(SSDK) build --offline examples/notice > /dev/null
	cd examples/calculator && cargo fmt --check && cargo clippy --release -- -D warnings
	cd examples/cube && cargo fmt --check && cargo clippy --release -- -D warnings
	cd examples/notice && cargo fmt --check && cargo clippy --release -- -D warnings

clean:
	cd $(KERNEL_DIR) && cargo clean
	cd userspace && cargo clean
	rm -rf $(BUILD)/iso_root $(ISO)

distclean: clean
	rm -rf $(BUILD)
