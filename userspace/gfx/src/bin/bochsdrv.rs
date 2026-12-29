// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! bochsdrv: the display driver for QEMU's standard card (bochs-display,
//! PCI 1234:1111), a program outside the kernel (docs/mkgi-plan.md).
//!
//! It claims the card through MKGI, maps its picture memory (BAR 0) and its
//! registers (BAR 2), and changes the mode through the VBE "DISPI"
//! registers when the desktop asks. If it dies, the card keeps showing the
//! last mode and the system goes on; init starts it again once.
//!
//! Small on purpose: an example for whoever writes a driver.
#![no_std]
#![no_main]
extern crate alloc;
use alloc::{vec, vec::Vec};
use core::sync::atomic::{AtomicI64, Ordering};
use libsefar::{
    self as os, entry, eprintln,
    gpu::card::{self, Done, Frame, Picture, Refusal},
    gpu::driver::{
        Dma, Memory, moved_pointer,
        provider::{self, Job},
    },
    gpu::v2,
};

entry!(main);

// DISPI registers: 16 bits each, at 0x500 in BAR 2.
const DISPI: u64 = 0x500;
const ID: u64 = 0;
const XRES: u64 = 1;
const YRES: u64 = 2;
const BPP: u64 = 3;
const ENABLE: u64 = 4;
const VIRT_WIDTH: u64 = 6;
const VIRT_HEIGHT: u64 = 7;
const X_OFFSET: u64 = 8;
const Y_OFFSET: u64 = 9;
const ENABLED: u16 = 0x01;
const LINEAR: u16 = 0x40;

/// Built by scripts/test-gpu-pointer.py only.
const TEST_POINTER: bool = option_env!("SEFAR_TEST_POINTER").is_some();

/// Built by scripts/test-gpu-programs.py only: draw for programs, on the CPU.
const TEST_PROGRAMS: bool = option_env!("SEFAR_TEST_PROGRAMS").is_some();
/// Writes the browser's orders into the log, with their vertices, for the
/// test `orders_of_pages` of the driver for real cards. Only orders with
/// programs, sizes or counts not seen yet, and of long lists the beginning:
/// a driver has a second for each order.
const TEST_TOLD: bool = option_env!("SEFAR_TEST_TOLD").is_some();
const TOLD: usize = 768;
fn tell_order(own: &[u32], all: &[u32], seen: &mut Vec<u64>) {
    let some = |what: &str, at: usize, words: &[u32]| {
        eprintln!("@{} {} {}", what, at, words.len());
        let words = match what {
            "m" => &words[..words.len().min(TOLD)],
            _ => words,
        };
        for line in words.chunks(24) {
            let text: alloc::string::String =
                line.iter().map(|v| alloc::format!("{v:x} ")).collect();
            eprintln!("@{}", text);
        }
    };
    let Ok(Some((canvas, works))) = sefar_3d::shared::read(own, all.len()) else {
        return;
    };
    let mut new = works.clone();
    new.retain(|w| {
        let programs = w.programs.iter().flat_map(|p| p.iter());
        let all = programs.chain([&canvas.width, &canvas.height, &w.count]);
        let sum = all.fold(0xcbf2_9ce4_8422_2325u64, |s, &v| {
            (s ^ u64::from(v)).wrapping_mul(0x100_0000_01b3)
        });
        let new = !seen.contains(&sum);
        if new {
            seen.push(sum);
        }
        new
    });
    if new.is_empty() {
        return;
    }
    for w in &new {
        let (at, words) = w.vertices;
        some("m", at, &all[at..at + words]);
        if let Some(at) = w.order {
            some("m", at, &all[at..at + w.count as usize]);
        }
    }
    // A letter with only these.
    let mut letter = sefar_3d::shared::Letter::new(canvas);
    if new.iter().all(|w| letter.add(w).is_ok()) {
        some("o", 0, &letter.words().collect::<Vec<u32>>());
    }
}

/// Built by scripts/test-gpu-ends.py only: a driver that ends by itself in
/// its 150th drawing job, each time it is started. The first time the test
/// is still clicking: then only jobs after a program's first count.
const TEST_ENDS: bool = option_env!("SEFAR_TEST_ENDS").is_some();

/// For scripts/test-gpu-cube.py pointer: programs' pictures take 200 ms and
/// stay empty, and the pointer is asked for meanwhile.
const TEST_LONG: bool = TEST_POINTER && TEST_PROGRAMS && !TEST_ENDS;

/// After so long no further draw of an order is begun: the kernel stops a
/// driver that keeps the desktop waiting for 500 ms, and on a slow computer
/// a single draw may take a good part of that. The program asks again.
const LATE_US: i64 = 80_000;
/// When the order at hand began, in microseconds.
static BEGAN: AtomicI64 = AtomicI64::new(0);
fn now_us() -> i64 {
    let now = os::clock();
    now.0 * 1_000_000 + i64::from(now.1)
}
/// The driver without a card, for the pictures that stay with a program.
fn stand_in() -> sefar_3d::shared::StandIn {
    let mut by = sefar_3d::shared::StandIn::default();
    by.most = 8;
    // A single one cannot be divided.
    by.longest = 3000;
    let late = || now_us() - BEGAN.load(Ordering::Relaxed) >= LATE_US;
    by.late = Some(alloc::boxed::Box::new(late));
    by
}

struct Bochs {
    ran: u32,
    /// Microseconds spent on programs' orders.
    worked: u64,
    /// Not the driver the system started with.
    again: bool,
    large: u32,
    /// Orders on pictures that stay with their program.
    shared: sefar_3d::shared::StandIn,
    told: Vec<u64>,
    regs: u64,
    fb: u64,
    fb_size: u64,
    /// This card has no engine to use it. Taken where the machine has an
    /// IOMMU, so the tests see the banks given and taken back.
    dma: Option<Dma>,
}

impl Bochs {
    /// The mode the card is in now.
    fn picture(&self) -> Picture {
        let w = u64::from(self.get(XRES));
        Picture {
            bar: 0,
            offset: 0,
            at: self.fb,
            room: self.fb_size,
            width: w as u32,
            height: u32::from(self.get(YRES)),
            pitch: u64::from(self.get(VIRT_WIDTH)).max(w) * 4,
        }
    }

    fn get(&self, r: u64) -> u16 {
        // SAFETY: BAR 2 is mapped by the kernel for this program; the
        // DISPI block is inside it.
        unsafe { core::ptr::read_volatile((self.regs + DISPI + r * 2) as *const u16) }
    }
    fn set(&self, r: u64, v: u16) {
        // SAFETY: as in `get`.
        unsafe { core::ptr::write_volatile((self.regs + DISPI + r * 2) as *mut u16, v) }
    }
}

impl card::Card for Bochs {
    const NAME: &'static str = "bochsdrv";

    /// Set `w` x `h`, 32 bits a pixel.
    fn set_mode(&mut self, w: u64, h: u64) -> Result<Picture, &'static str> {
        if w < 320 || h < 200 || w > 2560 || h > 1600 || w % 8 != 0 {
            return Err("unsupported size");
        }
        if w * h * 4 > self.fb_size {
            return Err("not enough picture memory");
        }
        self.set(ENABLE, 0);
        self.set(XRES, w as u16);
        self.set(YRES, h as u16);
        self.set(BPP, 32);
        self.set(VIRT_WIDTH, w as u16);
        self.set(VIRT_HEIGHT, h as u16);
        self.set(X_OFFSET, 0);
        self.set(Y_OFFSET, 0);
        self.set(ENABLE, ENABLED | LINEAR);
        if u64::from(self.get(XRES)) != w || u64::from(self.get(YRES)) != h {
            return Err("the card did not take the mode");
        }
        Ok(self.picture())
    }

    /// This card has no engine. It offers every service on the CPU all the
    /// same: it is the card the tests run, and the example to copy.
    fn services(&mut self, _: &Picture) -> (u64, u64) {
        let pointer = if TEST_POINTER { v2::CURSOR } else { 0 };
        (provider::ALL | pointer, pointer)
    }

    /// The card has no pointer; a test build says where it would be.
    fn pointer(&mut self, x: u32, y: u32) -> Done {
        eprintln!("bochsdrv: pointer at {} {}", x, y);
        if (x, y) == (0, 0) && !TEST_PROGRAMS {
            Err("the corner ends the test")
        } else {
            Ok(())
        }
    }

    fn takes_programs(&self) -> bool {
        TEST_PROGRAMS
    }

    fn worked_us(&self) -> Option<u64> {
        TEST_PROGRAMS.then_some(self.worked)
    }

    /// Two sizes are for the tests: a driver that never answers (so it does
    /// to the 60th large picture), and one that takes its time.
    fn program(&mut self, who: u64, memory: Memory, words: usize) -> Result<(), Refusal> {
        if !TEST_PROGRAMS {
            return Err(Refusal::Never("no programs"));
        }
        if words > sefar_3d::wire::MOST_WORDS {
            return Err(Refusal::This("an order this long"));
        }
        if self.dma.is_some() != (memory.card != 0) {
            return Err(Refusal::Never("the card was not given the memory"));
        }
        let from = memory.at as *const u32;
        // SAFETY: inside the program's memory (`serve` checked), which stays
        // mapped until it is gone; the copy is what counts.
        let own: Vec<u32> = (0..words)
            .map(|n| unsafe { from.add(n).read_volatile() })
            .collect();
        let room = memory.bytes as usize / 4;
        if own.first() == Some(&sefar_3d::shared::SHARED) {
            // SAFETY: the program's memory, mapped until it is gone. It waits
            // for this order; only a test's program would write meanwhile.
            let all = unsafe { core::slice::from_raw_parts_mut(memory.at as *mut u32, room) };
            if TEST_TOLD {
                tell_order(&own, all, &mut self.told);
            }
            let start = now_us();
            BEGAN.store(start, Ordering::Relaxed);
            self.shared.run(all, words);
            let us = now_us() - start;
            self.worked += us.clamp(0, 1_000_000) as u64;
            return Ok(());
        }
        let all = sefar_3d::wire::read_all(&own, room).map_err(Refusal::This)?;
        let order = &all[0].0;
        self.large += u32::from(order.width > 400 && !TEST_LONG);
        match order.width {
            w if w == 13 || self.large == 60 => loop {
                os::sleep_ms(1000);
            },
            14 => os::sleep_ms(400),
            // A long job that draws nothing, in which the pointer goes on.
            w if TEST_LONG && w > 200 => {
                for _ in 0..40 {
                    os::sleep_ms(5);
                    if let Some((x, y)) = moved_pointer() {
                        eprintln!("bochsdrv: pointer at {} {} during a job", x, y);
                    }
                }
                return Ok(());
            }
            _ => {}
        }
        let start = os::clock();
        let mut picture = vec![0u32; (order.width * order.height) as usize];
        // SAFETY: `read_all` checked that the picture lies in the memory.
        let there = unsafe { (memory.at as *mut u32).add(order.picture) };
        for (n, v) in picture.iter_mut().enumerate() {
            // SAFETY: as above.
            *v = unsafe { there.add(n).read_volatile() };
        }
        let mut depths = Vec::new();
        for (order, keep) in &all {
            // As the drivers of real cards: the desktop waits meanwhile.
            let now = os::clock();
            let us = (now.0 - start.0) * 1_000_000 + i64::from(now.1) - i64::from(start.1);
            if all.len() > 1 && us > 250_000 {
                return Err(Refusal::This("too much for one order"));
            }
            let texels: Vec<Vec<u32>> = (order.textures.iter())
                .map(|t| {
                    // SAFETY: `read_all` checked that they lie in the memory.
                    let word = |n| unsafe { from.add(t.at + n).read_volatile() };
                    (0..t.words()).map(word).collect()
                })
                .collect();
            let to = &mut picture;
            sefar_3d::wire::by_reference_on(order, to, &texels, &mut depths, *keep)
                .map_err(Refusal::This)?;
        }
        for (n, v) in picture.iter().enumerate() {
            // SAFETY: as above.
            unsafe { there.add(n).write_volatile(*v) };
        }
        let end = os::clock();
        let us = (end.0 - start.0) * 1_000_000 + i64::from(end.1) - i64::from(start.1);
        self.worked += us.clamp(0, 1_000_000) as u64;
        if order.width <= 16 {
            return Ok(()); // thousands of them (`p3test gpu-long`)
        }
        eprintln!(
            "bochsdrv: drew {}x{} for program {} with {} textures, {} uniforms, {} draws",
            order.width,
            order.height,
            who,
            order.textures.len(),
            order.uniforms.len(),
            all.len()
        );
        Ok(())
    }

    fn program_gone(&mut self, who: u64) {
        eprintln!("bochsdrv: program {} is gone", who);
    }

    fn run(&mut self, job: &Job, f: &Frame) -> Done {
        self.ran += u32::from(self.worked > 0 || self.again);
        if TEST_ENDS && self.ran == 150 {
            panic!("the test ends the driver");
        }
        // SAFETY: decoded for this picture (`serve`).
        unsafe { card::on_cpu(job, f) };
        Ok(())
    }

    fn attach(&mut self, f: &Frame) -> Done {
        if let Some(dma) = &self.dma {
            for n in 0..3 {
                dma.bank(f.generation, n)
                    .map_err(|_| "a bank for the card")?;
            }
        }
        Ok(())
    }
}

fn main(_args: &[&str]) -> i32 {
    let Some((bdf, 0x1234, 0x1111)) = os::first_display() else {
        eprintln!("bochsdrv: no QEMU standard display card");
        return 0;
    };
    if let Err(e) = os::gfx_claim(bdf) {
        eprintln!("bochsdrv: cannot claim the card: {}", e);
        return 1;
    }
    let (Ok((fb, fb_size)), Ok((regs, _))) = (os::gfx_map_bar(0, true), os::gfx_map_bar(2, false))
    else {
        eprintln!("bochsdrv: cannot map the card");
        return 1;
    };
    let mut card = Bochs {
        ran: 0,
        worked: 0,
        shared: stand_in(),
        told: Vec::new(),
        again: os::uptime_ms() > 20_000,
        large: 0,
        regs,
        fb,
        fb_size,
        dma: Dma::open().ok(),
    };
    let id = card.get(ID);
    if !(0xB0C0..=0xB0CF).contains(&id) {
        eprintln!("bochsdrv: unknown DISPI version {:#x}", id);
        return 1;
    }
    // What Settings > Display offers: common sizes that fit the card.
    let modes: alloc::vec::Vec<(u32, u32)> = [
        (800, 600),
        (1024, 768),
        (1280, 720),
        (1280, 800),
        (1366, 768),
        (1440, 900),
        (1600, 900),
        (1920, 1080),
    ]
    .into_iter()
    .filter(|&(mw, mh)| mw % 8 == 0 && u64::from(mw) * u64::from(mh) * 4 <= fb_size)
    .collect();
    let _ = os::gfx_modes(&modes);
    // The firmware's mode stays as it is; the kernel learns where it is.
    let now = card.picture();
    eprintln!(
        "bochsdrv: card {:#x}, {} MiB, mode {}x{}; waiting for requests",
        id,
        fb_size >> 20,
        now.width,
        now.height
    );
    card::serve(&mut card, now)
}
