// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Sefar OS kernel entry point.
#![no_std]
#![no_main]
#![feature(abi_x86_interrupt)]
#![feature(macro_metavar_expr_concat)]
#![deny(clippy::undocumented_unsafe_blocks)]

extern crate alloc;

mod acpi;
mod agents;
#[path = "arch/x86_64/mod.rs"]
mod arch;
mod audit;
mod backlight;
mod boot;
mod config;
mod consent;
mod drivers;
mod efi;
mod elf;
mod errno;
mod fs;
mod gfx;
mod input;
mod install;
mod iommu;
#[cfg(feature = "ktest")]
mod ktest;
mod lockup;
mod memory;
mod net;
mod pci;
mod perf;
mod power;
mod process;
mod pty;
mod qemu;
mod random;
mod sched;
mod serial;
mod shm;
mod smp;
mod stalls;
mod sync;
mod syscall;
mod time;
mod touchpad;
mod undo;
mod update;
mod userprog;

/// Kernel entry, jumped to by Sefar Boot (its information in `rdi`) or by
/// Limine (0 there).
#[unsafe(no_mangle)]
extern "C" fn _start(info: *const boot_info::BootInfo) -> ! {
    serial::Serial::init();
    kprintln!("[boot] Sefar Kernel v{}", env!("CARGO_PKG_VERSION"));

    // SAFETY: `info` is what the entry point got.
    if let Err(why) = unsafe { boot::adopt(info) } {
        kprintln!("[boot] FATAL: {}", why);
        qemu::exit(qemu::ExitCode::Failure);
    }
    if !boot::supported() {
        kprintln!("[boot] FATAL: neither Sefar Boot nor Limine base revision 3");
        qemu::exit(qemu::ExitCode::Failure);
    }
    match boot::bootloader_info() {
        Some((name, ver)) => kprintln!("[boot] bootloader: {} {}", name, ver),
        None => kprintln!("[boot] bootloader info unavailable"),
    }

    // `boot-map`: the memory map, to compare one loader's with another's.
    if boot::cmdline().split_whitespace().any(|w| w == "boot-map") {
        for e in boot::memmap().into_iter().flatten() {
            kprintln!("[map] {:#x} {:#x} {}", e.base, e.length, e.kind);
        }
    }

    arch::init();
    kprintln!("[cpu] GDT, TSS and IDT loaded");
    memory::init();
    memory::usage::sample(0);
    match serial::enable_screen() {
        Some((c, r)) => kprintln!("[fbcon] framebuffer console {}x{} characters", c, r),
        None => kprintln!("[fbcon] no usable framebuffer; serial only"),
    }
    if let Some(p) = gfx::picture() {
        lockup::picture(&p);
    }
    drivers::splash::stage(1);

    let madt = acpi::parse_madt();
    arch::apic::init(&madt);
    if drivers::keyboard::init() {
        arch::apic::route_isa_irq(&madt, 1, arch::apic::VECTOR_KEYBOARD);
        drivers::mouse::init();
        arch::apic::route_isa_irq(&madt, 12, arch::apic::VECTOR_MOUSE);
    } else {
        kprintln!("[ps2] no controller: keyboard and mouse over USB only");
    }
    arch::apic::route_isa_irq(&madt, 4, arch::apic::VECTOR_SERIAL);
    serial::enable_rx_interrupt();
    arch::apic::start_timer();
    random::init();
    arch::syscall::init();
    drivers::splash::stage(2);
    let pci_devs = pci::scan();
    *pci::FOUND.lock() = pci_devs.clone();
    kprintln!("[pci] {} function(s) found", pci_devs.len());
    pci::log_network(&pci_devs);
    drivers::splash::stage(3);
    drivers::virtio_blk::probe(&pci_devs);
    drivers::nvme::probe(&pci_devs);
    drivers::ahci::probe(&pci_devs);
    drivers::ehci::probe(&pci_devs); // first: the firmware may have left it running
    drivers::xhci::probe(&pci_devs); // before mounting: /disk may be USB
    // VirtIO is preferred (interrupt driven); otherwise an Intel card,
    // then a Realtek one.
    let intel = drivers::e1000::probe(&pci_devs);
    let realtek = drivers::rtl8168::probe(&pci_devs);
    let wifi = drivers::iwn::probe(&pci_devs);
    let netdev = drivers::virtio_net::probe(&pci_devs).or(intel).or(realtek);
    drivers::splash::stage(4);
    memory::usage::sample(1);
    fs::init();
    memory::usage::sample(2);
    fs::mount_disks();
    memory::usage::sample(3);
    install::log_boot_disk();
    // Asking the firmware which entry started the system means a call into
    // it on every boot; only with `efi-bootlog` on the command line (tests),
    // so a firmware that misbehaves outside its runtime regions cannot stop
    // a normal boot.
    if boot::cmdline()
        .split_whitespace()
        .any(|w| w == "efi-bootlog")
    {
        efi::log_boot_current();
    }
    drivers::splash::stage(5);
    config::load();
    time::init_wall_clock();
    sched::init();
    // Only now: `sched::init` numbers the threads anew, so one started
    // earlier is lost.
    fs::ext2::start_flusher();
    arch::interrupts_enable();
    drivers::splash::start_thread();
    drivers::splash::stage(6);
    smp::start_aps(&madt);
    // Wi-Fi beside the wired card (its thread needs the scheduler).
    let netdev = net::wifi::setup(wifi, netdev);
    match netdev {
        Some(dev) => net::init(dev),
        None => net::init_loopback_only(),
    }
    drivers::xhci::start(); // usbd: needs the scheduler
    drivers::ehci::start();
    drivers::hda::probe(&pci_devs);
    // `audio-test=kernel`: the driver alone plays a tone (audio 1).
    if boot::cmdline_value(boot::cmdline(), "audio-test") == Some("kernel") {
        drivers::hda::test_tone();
    }
    drivers::splash::stage(7);
    kprintln!("[cpu] interrupts enabled");
    if let Some(sci) = acpi::power_button_init() {
        arch::apic::route_sci(&madt, sci as u8, arch::apic::VECTOR_SCI);
    }
    // Also without the SCI: the battery is read by polling.
    sched::spawn_large("powerd", power_button_thread); // runs AML
    acpi::POWERD.store(true, core::sync::atomic::Ordering::SeqCst);
    sched::spawn_large("aml-load", acpi::load_namespace);

    kprintln!("Sefar OS booted");

    #[cfg(feature = "ktest")]
    ktest::run();
    #[cfg(not(feature = "ktest"))]
    {
        memory::usage::sample(4);
        run_init()
    }
}

/// Acts on presses of the power button. With a desktop (a display owner
/// that is not an agent), the press goes to it, which shows the shutdown
/// choices; with none, the system shuts down cleanly. An agent holding the
/// display cannot receive, swallow or fake it.
/// Also runs the firmware's event handlers and reads the battery (every
/// 5 s, or when it says it changed).
fn power_button_thread() {
    // SCI and brightness requests wake this worker. Keep an independent
    // deadline so repeated notifications cannot postpone a battery read.
    let mut next = time::uptime_us() + 5_000_000;
    loop {
        power::wait_for_work(next);
        power::handle_gpes();
        let now = time::uptime_us();
        let due = now >= next;
        if due {
            next = now.saturating_add(5_000_000);
        }
        power::poll_battery(due);
        backlight::run_pending();
        if !acpi::take_press() {
            continue;
        }
        let owner = input::owner();
        let person = owner != 0
            && process::get(owner).is_some_and(|p| !agents::is_agent(p.sandbox.lock().uid));
        if person {
            audit::record_kernel("power button pressed: shown to the desktop");
            input::push_power();
        } else {
            audit::record_kernel(&alloc::format!(
                "power button pressed: shutting down (SCI {} times)",
                acpi::SCI_COUNT.load(core::sync::atomic::Ordering::Relaxed)
            ));
            let _ = fs::ext2::flush_all();
            acpi::shutdown();
        }
    }
}

/// Start /bin/init on the console and keep kmain parked.
#[cfg(not(feature = "ktest"))]
fn run_init() -> ! {
    let mode = boot::cmdline_value(boot::cmdline(), "mode").unwrap_or("desktop");
    let arg = alloc::format!("--mode={}", mode);
    kprintln!(
        "[boot] mode: {} (kernel command line \"{}\")",
        mode,
        boot::cmdline()
    );
    // `installed` on the command line: started from a disk the installer
    // wrote (not the ISO or the USB drive), so the desktop offers no install.
    let installed = boot::cmdline().split_whitespace().any(|w| w == "installed");
    let mut argv: alloc::vec::Vec<&str> = alloc::vec!["init", &arg];
    if installed {
        argv.push("--installed");
    }
    // `display=firmware`: no display driver, the firmware's picture only.
    if boot::cmdline_value(boot::cmdline(), "display") == Some("firmware") {
        argv.push("--display=firmware");
    }
    if gfx::auto_requested() {
        argv.push("--gpu-auto");
    }
    // `audio-test`: init plays two tones through the sound service, stops
    // it and plays again once it is back (scripts/test-audio.py).
    if boot::cmdline()
        .split_whitespace()
        .any(|w| w == "audio-test")
    {
        argv.push("--audio-test");
    }
    // `c-test`: init runs the native C programs built on relibc
    // (docs/c1-libc-plan.md, scripts/test-c.py).
    if boot::cmdline().split_whitespace().any(|w| w == "c-test") {
        argv.push("--c-test");
    }
    let args: &[&str] = &argv;
    match process::spawn_elf("/bin/init", args, process::console_fds()) {
        Ok(p) => {
            kprintln!("[proc] started /bin/init as pid {}", p.pid);
            drivers::splash::stage(8);
            let code = process::wait(&p);
            drivers::splash::show_log();
            kprintln!("[proc] init exited with {}; system halted", code);
        }
        Err(e) => {
            drivers::splash::show_log();
            kprintln!("[proc] cannot start /bin/init: {:?}", e)
        }
    }
    loop {
        time::sleep_ms(1000);
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    lockup::panicked(info);
    drivers::splash::show_log();
    kprintln!("[panic] {}", info);
    qemu::exit(qemu::ExitCode::Failure)
}
