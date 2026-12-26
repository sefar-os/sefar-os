// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Sefar Boot: the UEFI boot loader of Sefar OS.
//!
//! It finds the boot files (`files`), shows the menu, reads the kernel and
//! its modules, takes the machine from the firmware and enters the kernel
//! as `crates/boot-info` describes. Plan: docs/sefar-boot-plan.md.
#![no_std]
#![no_main]
#![deny(clippy::undocumented_unsafe_blocks)]

extern crate alloc;

mod files;
mod log;
mod paging;
mod screen;
mod uefi;

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use boot_info::{BootInfo, HHDM, MemmapEntry, Text, memtype};
use files::Loaded;
use screen::{BACK, COPPER, DIM, Screen, TEXT};
use sefar_boot::config::{self, Config, Entry};
use sefar_boot::{elf, memmap};
use uefi::PAGE;

const STACK: u64 = 64 << 10;

#[unsafe(no_mangle)]
extern "efiapi" fn efi_main(image: uefi::Handle, system: *mut uefi::SystemTable) -> uefi::Status {
    // SAFETY: what the firmware starts this program with.
    unsafe { uefi::init(system) };
    log!("Sefar Boot {}", env!("CARGO_PKG_VERSION"));
    let screen = screen::open();
    let below = screen.as_ref().map_or(0, Screen::start);
    match &screen {
        Some(s) => log!("screen {}x{}", s.width, s.height),
        None => log!("no screen"),
    }
    // Only returns if the system cannot be started.
    let Err(why) = run(image, screen.as_ref(), below);
    log!("cannot start: {why}");
    match &screen {
        Some(s) => {
            let y = below + s.line_height();
            s.line(y, "Sefar OS cannot start", COPPER, BACK);
            s.line(y + s.line_height(), &why, TEXT, BACK);
            let hint = "Press a key to go back to the computer's boot menu";
            s.line(y + 3 * s.line_height(), hint, DIM, BACK);
        }
        None => uefi::print(&format!("Sefar OS cannot start: {why}\n")),
    }
    while uefi::key().is_some() {}
    while uefi::key().is_none() {
        uefi::stall(20_000);
    }
    uefi::LOAD_ERROR
}

enum Never {}

fn run(image: uefi::Handle, screen: Option<&Screen>, below: i32) -> Result<Never, String> {
    check_cpu()?;
    let mut boot = files::find(image)?;
    let config = read_config(&mut boot)?;
    let first = menu(&config, screen, below);
    let (i, (kernel, modules, cmdline)) = match start(&mut boot, &config, first, screen, below) {
        Ok(f) => f,
        // An update that went wrong: the version before it.
        Err(why) => {
            let p = config.previous(first).ok_or(why.as_str())?;
            log!("{why}: starting the previous version");
            if let Some(s) = screen {
                let y = below + 3 * s.line_height();
                s.line(y, "Starting the previous version", COPPER, BACK);
            }
            (
                p,
                load(&mut boot, &config.entries[p], false, &[], screen, below)
                    .map_err(|_| why)?
                    .ok_or("")?,
            )
        }
    };
    let entry = &config.entries[i];
    let parsed = elf::parse(kernel.bytes())?;
    let base = uefi::allocate_pages(parsed.size / PAGE).ok_or("not enough memory")?;
    let mut tables = paging::Tables::new().ok_or("not enough memory")?;
    for s in &parsed.segments {
        let at = base + (s.virt - parsed.base);
        let from = &kernel.bytes()[s.offset..s.offset + s.file_size];
        // SAFETY: inside the pages allocated for the image (`parse` checked
        // the segment); the rest of it is already zero.
        unsafe { core::ptr::copy_nonoverlapping(from.as_ptr(), at as *mut u8, from.len()) };
        let len = s.mem_size.next_multiple_of(PAGE);
        tables
            .map_kernel(s.virt, at, len, s.write, s.execute)
            .ok_or("not enough memory")?;
    }

    // What the kernel's memory map says about our own memory.
    let mut ours = alloc::vec![
        region(base, parsed.size, memtype::EXECUTABLE_AND_MODULES),
        region(kernel.phys, kernel.size, memtype::EXECUTABLE_AND_MODULES),
    ];
    for (_, m) in &modules {
        ours.push(region(m.phys, m.size, memtype::EXECUTABLE_AND_MODULES));
    }
    if let Some(s) = screen {
        ours.push(region(s.phys(), s.bytes(), memtype::FRAMEBUFFER));
    }

    let file = |path: &str, f: &Loaded| boot_info::File {
        path: text_for_kernel(path),
        data: (f.phys + HHDM) as *const u8,
        size: f.size,
    };
    let modules: Vec<_> = modules.iter().map(|(p, m)| file(p, m)).collect();
    let mut map = uefi::Map::new();
    let mut memmap = Vec::with_capacity(map.capacity() + 2 * ours.len() + 8);
    let info = Box::leak(Box::new(BootInfo {
        magic: boot_info::MAGIC,
        version: boot_info::VERSION,
        size: size_of::<BootInfo>() as u32,
        loader_version: text_for_kernel(env!("CARGO_PKG_VERSION")),
        cmdline: text_for_kernel(cmdline),
        kernel_file: file(&entry.kernel, &kernel),
        kernel_phys: base,
        kernel_virt: parsed.base,
        module_count: modules.len() as u64,
        modules: for_kernel(modules.leak().as_ptr()),
        memmap: core::ptr::null(),
        memmap_count: 0,
        framebuffer: screen.map_or(NO_SCREEN, Screen::for_kernel),
        rsdp: table(&uefi::ACPI_20).or(table(&uefi::ACPI_10)).unwrap_or(0),
        efi_system_table: uefi::system() as *const _ as u64,
        efi_memmap: 0,
        efi_memmap_size: 0,
        efi_desc_size: 0,
        mbr_disk_id: boot.identity.0,
        _pad: 0,
        gpt_disk_guid: boot.identity.1,
        ap_pages: uefi::allocate_below(0xA0000, boot_info::AP_PAGES).unwrap_or(0),
    }));
    let stack = uefi::allocate_pages(STACK / PAGE).ok_or("not enough memory")?;

    // Map all RAM. Allocating the tables changes the map while it is read,
    // but only between kinds that are all mapped.
    if !map.read() {
        return Err("the firmware gives no memory map".into());
    }
    for (_, first, pages) in map.regions().filter(|r| memmap::mapped(r.0)) {
        tables
            .map_ram(first, pages * PAGE)
            .ok_or("not enough memory")?;
    }
    if let Some(f) = ours.iter().find(|r| r.kind == memtype::FRAMEBUFFER) {
        tables
            .map_ram(f.base, f.length)
            .ok_or("not enough memory")?;
    }
    tables.finish();

    log!("leaving the firmware");
    if !uefi::exit(image, &mut map) {
        return Err("the firmware does not let go of the computer".into());
    }
    // From here on nothing allocates, and an error can only be logged.
    if !memmap::build(&mut memmap, map.regions(), &ours) {
        log!("the memory map is too long");
        halt();
    }
    info.memmap_count = memmap.len() as u64;
    info.memmap = for_kernel(memmap.leak().as_ptr());
    info.efi_memmap = map.address() + HHDM;
    info.efi_memmap_size = map.size as u64;
    info.efi_desc_size = map.stride as u64;
    core::mem::forget(map);
    let info = for_kernel(info as *const BootInfo) as u64;
    // SAFETY: the tables map this code, the stack and the kernel.
    unsafe { enter(tables.top, stack + STACK + HHDM, parsed.entry, info) }
}

/// The menu, or the one an update was putting in its place.
fn read_config(boot: &mut files::Boot) -> Result<Config, String> {
    let mut read = |path| {
        let f = boot.read(path, &mut |_| {})?;
        let text = str::from_utf8(f.bytes()).map_err(|_| "the boot menu is not text")?;
        Ok::<_, String>(config::parse(text)?)
    };
    read(files::CONFIG).or_else(|why| {
        let next = read(files::NEXT_CONFIG).map_err(|_| why.clone())?;
        log!("{why}: using {}", files::NEXT_CONFIG);
        Ok(next)
    })
}

/// At least this long, in ms, the space bar is waited for.
const SPACE_MS: u64 = 1500;

type Files<'a> = (Loaded, Vec<(String, Loaded)>, &'a str);

/// Read the files of entry `i`, or of what is chosen instead of it after
/// the space bar; the entry they belong to.
fn start<'a>(
    boot: &mut files::Boot,
    config: &'a Config,
    i: usize,
    screen: Option<&Screen>,
    below: i32,
) -> Result<(usize, Files<'a>), String> {
    let choices = config.choices(i);
    if let Some(f) = load(boot, &config.entries[i], false, &choices, screen, below)? {
        return Ok((i, f));
    }
    // The second choice at first: Space, then Enter, starts the system
    // without a display driver.
    let names: Vec<&str> = choices.iter().map(|c| c.name.as_str()).collect();
    let c = &choices[choose(&names, 1, 0, screen, below)];
    let f = load(boot, &config.entries[c.entry], c.space, &[], screen, below)?;
    Ok((c.entry, f.ok_or("nothing to start")?))
}

/// Read the kernel and the modules of `entry`, showing how far it is; with
/// its `space_cmdline` if `space`. None, with nothing read, when the space
/// bar is pressed meanwhile and there are `choices`.
fn load<'a>(
    boot: &mut files::Boot,
    entry: &'a Entry,
    space: bool,
    choices: &[config::Choice],
    screen: Option<&Screen>,
    below: i32,
) -> Result<Option<Files<'a>>, String> {
    log!("starting \"{}\"", entry.name);
    let mut total = boot.size(&entry.kernel)?;
    for m in &entry.modules {
        total += boot.size(m)?;
    }
    let ticks_per_ms = {
        let t = tsc();
        uefi::stall(10_000);
        ((tsc() - t) / 10).max(1)
    };
    let started = tsc();
    let (mut before, mut shown) = (0, u64::MAX);
    let mut pressed = false;
    let mut look = || {
        if !choices.is_empty() && !pressed {
            pressed = core::iter::from_fn(uefi::key).any(|k| k.unicode == 32);
        }
        pressed
    };
    let mut read: Vec<(String, Loaded)> = Vec::new();
    for path in core::iter::once(&entry.kernel).chain(&entry.modules) {
        let f = boot.read(path, &mut |done| {
            look();
            let percent = (before + done) * 100 / total.max(1);
            if let Some(s) = screen
                && percent != shown
            {
                shown = percent;
                let y = below + s.line_height();
                s.line(y, &format!("Loading {percent}%"), DIM, BACK);
            }
        })?;
        before += f.size;
        read.push((path.clone(), f));
        if look() {
            break;
        }
    }
    log!(
        "read {} KiB in {} ms",
        before / 1024,
        (tsc() - started) / ticks_per_ms
    );
    while !choices.is_empty() && !look() && (tsc() - started) / ticks_per_ms < SPACE_MS {
        uefi::stall(20_000);
    }
    if look() {
        log!("space bar: choosing");
        for (_, f) in read {
            boot.forget(f);
        }
        return Ok(None);
    }
    let kernel = read.remove(0).1;
    // A kernel that is damaged is found here, while another can be read.
    elf::parse(kernel.bytes())?;
    let cmdline = entry.space_cmdline.as_ref().filter(|_| space);
    Ok(Some((kernel, read, cmdline.unwrap_or(&entry.cmdline))))
}

/// Show the menu until a choice is made or its time is over; the index of
/// the entry to start.
fn menu(config: &Config, screen: Option<&Screen>, below: i32) -> usize {
    if config.timeout == 0 {
        return config.default;
    }
    let names: Vec<&str> = config.entries.iter().map(|e| e.name.as_str()).collect();
    choose(&names, config.default, config.timeout, screen, below)
}

/// Let the person choose one of `names`; `chosen` is marked at first, and
/// taken after `seconds` without a key (0: waits for as long as it takes).
fn choose(
    names: &[&str],
    mut chosen: usize,
    seconds: u32,
    screen: Option<&Screen>,
    below: i32,
) -> usize {
    let Some(s) = screen else {
        return chosen;
    };
    while uefi::key().is_some() {}
    let step = s.line_height();
    let top = below + step;
    // The hint takes one line, with an empty one before it.
    let fit = ((s.height - top) / step - 3).max(1) as usize;
    let mut left = (seconds > 0).then_some(seconds as usize * 50); // in 20 ms
    let mut drawn = None;
    let choice = loop {
        let first = chosen.saturating_sub(fit - 1);
        let rows = names.iter().enumerate().skip(first).take(fit);
        if drawn.map(|d: (usize, _)| d.0) != Some(chosen) {
            for (row, (i, e)) in rows.enumerate() {
                let y = top + row as i32 * step;
                if i == chosen {
                    s.line(y, e, BACK, COPPER);
                } else {
                    s.line(y, e, TEXT, BACK);
                }
            }
        }
        let seconds = left.map(|l| l.div_ceil(50));
        if drawn != Some((chosen, seconds)) {
            let y = top + (names.len().min(fit) as i32 + 1) * step;
            let hint = match seconds {
                Some(n) => format!("Up, Down: choose    Enter: start    Starting in {n} s"),
                None => String::from("Up, Down: choose    Enter: start"),
            };
            s.line(y, &hint, DIM, BACK);
            drawn = Some((chosen, seconds));
        }
        if let Some(k) = uefi::key() {
            left = None;
            let last = names.len() - 1;
            match (k.scan, k.unicode) {
                (1, _) => chosen = chosen.checked_sub(1).unwrap_or(last),
                (2, _) => chosen = if chosen == last { 0 } else { chosen + 1 },
                (_, 13) => break chosen,
                _ => {}
            }
            continue;
        }
        uefi::stall(20_000);
        match &mut left {
            Some(0) => break chosen,
            Some(l) => *l -= 1,
            None => {}
        }
    };
    s.fill(0, below, s.width, s.height - below, BACK);
    choice
}

const NO_SCREEN: boot_info::Framebuffer = boot_info::Framebuffer {
    address: core::ptr::null_mut(),
    width: 0,
    height: 0,
    pitch: 0,
    bpp: 0,
    memory_model: 0,
    red_mask_size: 0,
    red_mask_shift: 0,
    green_mask_size: 0,
    green_mask_shift: 0,
    blue_mask_size: 0,
    blue_mask_shift: 0,
};

/// Whole pages around `[base, base + size)`.
fn region(base: u64, size: u64, kind: u64) -> MemmapEntry {
    let start = base / PAGE * PAGE;
    MemmapEntry {
        base: start,
        length: (base + size).next_multiple_of(PAGE) - start,
        kind,
    }
}

/// The address the kernel sees `p` at.
fn for_kernel<T>(p: *const T) -> *const T {
    (p as u64 + HHDM) as *const T
}

/// A copy of `s` that stays.
fn text_for_kernel(s: &str) -> Text {
    let s = String::from(s).leak();
    Text {
        ptr: for_kernel(s.as_ptr()),
        len: s.len() as u64,
    }
}

/// The physical address of a firmware table.
fn table(guid: &uefi::Guid) -> Option<u64> {
    let st = uefi::system();
    // SAFETY: the system table's list of `entries` tables.
    let list = unsafe { core::slice::from_raw_parts(st.tables, st.entries) };
    list.iter().find(|t| t.guid == *guid).map(|t| t.table)
}

fn check_cpu() -> Result<(), String> {
    let cr4: u64;
    // SAFETY: only reads a register.
    unsafe { core::arch::asm!("mov {}, cr4", out(reg) cr4, options(nomem, nostack)) };
    if cr4 & 1 << 12 != 0 {
        return Err("the firmware uses 5-level paging, which is not supported yet".into());
    }
    if core::arch::x86_64::__cpuid(0x8000_0001).edx & 1 << 20 == 0 {
        return Err("this processor has no NX bit (or the firmware turned it off)".into());
    }
    Ok(())
}

fn tsc() -> u64 {
    // SAFETY: every x86-64 processor has it.
    unsafe { core::arch::x86_64::_rdtsc() }
}

/// Switch to `tables` and `stack` and jump to the kernel.
///
/// # Safety
/// Boot services must be over, and `tables` must map this code where it
/// runs, the stack and the entry point.
unsafe fn enter(tables: u64, stack: u64, entry: u64, info: u64) -> ! {
    // SAFETY: upheld by the caller. EFER.NXE goes on before the tables that
    // use the NX bit. CR4: control-flow enforcement, process context ids and
    // global pages go off, so nothing of the firmware's stays in the TLB.
    unsafe {
        core::arch::asm!(
            "cli",
            "cld",
            "mov ecx, 0xC0000080",
            "rdmsr",
            "or eax, 0x800",
            "wrmsr",
            "mov rax, cr4",
            "and rax, r11",
            "mov cr4, rax",
            "mov cr3, r8",
            "mov rsp, r9",
            "xor ebp, ebp",
            "push 0", // no return address
            "jmp r10",
            // Named registers: the code above overwrites rax, rcx and rdx.
            in("r8") tables,
            in("r9") stack,
            in("r10") entry,
            in("r11") !(1u64 << 23 | 1 << 17 | 1 << 7),
            in("rdi") info,
            options(noreturn)
        )
    }
}

fn halt() -> ! {
    loop {
        // SAFETY: stops this processor.
        unsafe { core::arch::asm!("cli", "hlt", options(nomem, nostack)) };
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    log!("{info}");
    uefi::print("Sefar Boot stopped: an internal error\n");
    halt()
}
