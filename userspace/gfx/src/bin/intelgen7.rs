// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! intel-gen7: display driver for Intel HD Graphics 4000 (Ivy Bridge,
//! PCI 8086:0166): the firmware's picture, brightness, and drawing with the
//! card's own engines (`gen7.rs`).
//!
//! It takes over the picture the firmware (UEFI GOP) set up and keeps its
//! mode:
//! - It reads which display plane is on, its size, line stride and address,
//!   and tells the kernel where that picture is.
//! - It reads the built-in panel's EDID over GMBUS and logs what the panel
//!   says about itself.
//! - Where the kernel can hold the card to its own memory (VT-d) it tests
//!   the engines and offers what passed. Otherwise the desktop draws by
//!   itself, as with any plain picture.
//!
//! The register offsets come from Intel's public Ivy Bridge documentation
//! (Intel Open Source Graphics PRM, volume 3, display), not from any other
//! driver's code. Installed from a .sr file into /disk/drivers, not part of
//! the system image.
#![no_std]
#![no_main]
extern crate alloc;
use alloc::{string::String, vec::Vec};
use gen7::{
    Engine, Io, Rect, Surface,
    apps::{self, No},
};
use libsefar::{
    self as os, entry, eprintln,
    gpu::card::{self, Done, Frame, Picture, Refusal},
    gpu::driver::{
        Dma, Memory, moved_pointer,
        provider::{self, Job},
    },
    gpu::v2,
};

#[path = "../gen7.rs"]
mod gen7;
#[path = "../gen7_notes.rs"]
mod notes;
#[path = "../gen7_trace.rs"]
mod trace;
/// A build that writes on the screen what it does (`gen7_notes.rs`): with
/// "jobs" only once for each, else every register too.
const NOTES: Option<&str> = option_env!("SEFAR_GEN7_NOTES");
/// Leave a card alone whose job did not end, as the build with notes does,
/// but with nothing on the screen (`Bus::hands_off`).
const LEAVE_IT: bool = option_env!("SEFAR_GEN7_HANDS_OFF").is_some();

entry!(main);

// Pipe source size: (width - 1) << 16 | (height - 1). Pipes A, B, C.
const PIPE_SRC: [u64; 3] = [0x6001C, 0x6101C, 0x6201C];
// Primary planes A, B, C.
const DSP_CNTR: [u64; 3] = [0x70180, 0x71180, 0x72180];
const DSP_LINOFF: [u64; 3] = [0x70184, 0x71184, 0x72184];
const DSP_STRIDE: [u64; 3] = [0x70188, 0x71188, 0x72188];
const DSP_SURF: [u64; 3] = [0x7019C, 0x7119C, 0x7219C];
const DSP_ENABLE: u32 = 1 << 31;
const DSP_TILED: u32 = 1 << 10;
const DSP_FORMAT_SHIFT: u32 = 26;
// Pixel formats with 32 bits a pixel (B, G, R, X/A, 8 bits each).
const FORMAT_XRGB8888: u32 = 0b0110;

// Panel backlight PWM (stage 2). The PCH register holds the PWM period
// (bits 31:16) and the CPU register the duty cycle (bits 15:0): brightness
// is duty / period.
const BLC_PWM_CPU_CTL: u64 = 0x48254;
const BLC_PWM_PCH_CTL2: u64 = 0xC8254;
// Enable registers (bit 31), only read and logged, never changed.
const BLC_PWM_CPU_CTL2: u64 = 0x48250;
const BLC_PWM_PCH_CTL1: u64 = 0xC8250;
/// Lowest brightness accepted (percent): never a black, unusable panel.
const MIN_BRIGHTNESS: u64 = 5;

// GMBUS: the card's I2C controller on the PCH, for EDID.
const GMBUS0: u64 = 0xC5100; // pin pair and rate
const GMBUS1: u64 = 0xC5104; // command
const GMBUS2: u64 = 0xC5108; // status
const GMBUS3: u64 = 0xC510C; // data, 4 bytes
const GMBUS_PIN_PANEL: u32 = 3; // the built-in panel's DDC pins (LVDS)
const GMBUS_PIN_VGA: u32 = 2;
const SW_CLR_INT: u32 = 1 << 31;
const SW_RDY: u32 = 1 << 30;
const CYCLE_INDEX: u32 = 2 << 25;
const CYCLE_STOP: u32 = 4 << 25;
const HW_RDY: u32 = 1 << 11;
const NAK: u32 = 1 << 10;
const ACTIVE: u32 = 1 << 9;
const EDID_ADDR: u32 = 0x50;

struct Card {
    regs: u64,
    regs_size: u64,
}

impl Card {
    fn rd(&self, r: u64) -> u32 {
        assert!(r + 4 <= self.regs_size);
        // SAFETY: BAR 0 (registers) is mapped uncached by the kernel for
        // this program, and `r` is inside it.
        unsafe { core::ptr::read_volatile((self.regs + r) as *const u32) }
    }
    fn wr(&self, r: u64, v: u32) {
        assert!(r + 4 <= self.regs_size);
        // SAFETY: as in `rd`.
        unsafe { core::ptr::write_volatile((self.regs + r) as *mut u32, v) }
    }

    /// Set the panel backlight to `pct` percent of its PWM period.
    fn set_brightness(&self, pct: u64) -> Result<(), &'static str> {
        let period = u64::from(self.rd(BLC_PWM_PCH_CTL2) >> 16);
        if period == 0 {
            return Err("no backlight PWM period set by the firmware");
        }
        let pct = pct.clamp(MIN_BRIGHTNESS, 100);
        let duty = (period * pct / 100).max(1) as u32;
        // Which PWM drives the panel differs between laptops: the duty goes
        // into both the CPU's and the PCH's register (each keeps its other
        // bits), so whichever one is on follows.
        let cpu = self.rd(BLC_PWM_CPU_CTL);
        let pch = self.rd(BLC_PWM_PCH_CTL2);
        self.wr(BLC_PWM_CPU_CTL, (cpu & !0xFFFF) | duty);
        self.wr(BLC_PWM_PCH_CTL2, (pch & !0xFFFF) | duty);
        eprintln!(
            "intel-gen7: brightness {}%: duty {} of {} (was cpu {} pch {}; \
             cpu_ctl2 {:#x} pch_ctl1 {:#x})",
            pct,
            duty,
            period,
            cpu & 0xFFFF,
            pch & 0xFFFF,
            self.rd(BLC_PWM_CPU_CTL2),
            self.rd(BLC_PWM_PCH_CTL1)
        );
        Ok(())
    }

    /// Wait until GMBUS2 has any of `bits` set; false on a NAK or after
    /// about 50 ms.
    fn gmbus_wait(&self, bits: u32) -> bool {
        for _ in 0..50 {
            let s = self.rd(GMBUS2);
            if s & NAK != 0 {
                return false;
            }
            if s & bits != 0 {
                return true;
            }
            os::sleep_ms(1);
        }
        false
    }

    /// Read the 128-byte EDID block over the given pin pair. Only reads:
    /// an index write of 0 then 128 bytes, as I2C address 0x50.
    fn edid(&self, pin: u32) -> Option<[u8; 128]> {
        self.wr(GMBUS0, pin); // 100 kHz
        self.wr(
            GMBUS1,
            SW_RDY | CYCLE_INDEX | CYCLE_STOP | (128 << 16) | (EDID_ADDR << 1) | 1,
        );
        let mut out = [0u8; 128];
        let mut ok = true;
        for chunk in out.chunks_mut(4) {
            if !self.gmbus_wait(HW_RDY) {
                ok = false;
                break;
            }
            let v = self.rd(GMBUS3).to_le_bytes();
            chunk.copy_from_slice(&v[..chunk.len()]);
        }
        if ok {
            for _ in 0..50 {
                if self.rd(GMBUS2) & ACTIVE == 0 {
                    break;
                }
                os::sleep_ms(1);
            }
        } else {
            // Clear the error and let the bus go.
            self.wr(GMBUS1, SW_CLR_INT);
            self.wr(GMBUS1, 0);
        }
        self.wr(GMBUS0, 0);
        let header = [0u8, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0];
        let sum = out.iter().fold(0u8, |a, &b| a.wrapping_add(b));
        (ok && out[..8] == header && sum == 0).then_some(out)
    }
}

/// What the panel says about itself: maker, name, size, native mode.
fn describe_edid(e: &[u8; 128]) -> String {
    let id = u16::from_be_bytes([e[8], e[9]]);
    let letter = |s: u16| (b'A' - 1 + ((id >> s) & 0x1F) as u8) as char;
    let maker: String = [letter(10), letter(5), letter(0)].iter().collect();
    let mut name = String::new();
    for d in 0..4 {
        let b = &e[54 + d * 18..72 + d * 18];
        if b[0] == 0 && b[1] == 0 && (b[3] == 0xFC || b[3] == 0xFE) {
            let t: String = b[5..]
                .iter()
                .take_while(|&&c| c != b'\n' && c != 0)
                .map(|&c| {
                    if c.is_ascii_graphic() || c == b' ' {
                        c as char
                    } else {
                        '?'
                    }
                })
                .collect();
            if !t.trim().is_empty() {
                if !name.is_empty() {
                    name.push_str(" / ");
                }
                name.push_str(t.trim());
            }
        }
    }
    let t = &e[54..72];
    let clock_khz = u32::from(u16::from_le_bytes([t[0], t[1]])) * 10;
    let w = u32::from(t[2]) | (u32::from(t[4] >> 4) << 8);
    let h = u32::from(t[5]) | (u32::from(t[7] >> 4) << 8);
    let htotal = w + (u32::from(t[3]) | (u32::from(t[4] & 0xF) << 8));
    let vtotal = h + (u32::from(t[6]) | (u32::from(t[7] & 0xF) << 8));
    let hz = (clock_khz * 1000).checked_div(htotal * vtotal).unwrap_or(0);
    alloc::format!(
        "{} {}, {}x{} cm, native {}x{} @ {} Hz",
        maker,
        if name.is_empty() { "(no name)" } else { &name },
        e[21],
        e[22],
        w,
        h,
        hz
    )
}

/// The firmware's picture: plane index, width, height, stride, offset.
fn firmware_picture(card: &Card) -> Option<(usize, u32, u32, u64, u64)> {
    for i in 0..3 {
        let cntr = card.rd(DSP_CNTR[i]);
        if cntr & DSP_ENABLE == 0 {
            continue;
        }
        let src = card.rd(PIPE_SRC[i]);
        let (w, h) = ((src >> 16) + 1, (src & 0xFFFF) + 1);
        let stride = u64::from(card.rd(DSP_STRIDE[i]));
        let surf = u64::from(card.rd(DSP_SURF[i]) & !0xFFF);
        let lin = u64::from(card.rd(DSP_LINOFF[i]));
        let format = (cntr >> DSP_FORMAT_SHIFT) & 0xF;
        eprintln!(
            "intel-gen7: plane {} on: {}x{}, stride {}, surface {:#x} + {:#x}, format {:#x}{}",
            (b'A' + i as u8) as char,
            w,
            h,
            stride,
            surf,
            lin,
            format,
            if cntr & DSP_TILED != 0 { ", tiled" } else { "" }
        );
        if format != FORMAT_XRGB8888 || cntr & DSP_TILED != 0 {
            eprintln!("intel-gen7: not a linear 32-bit picture; leaving it to the firmware");
            return None;
        }
        return Some((i, w, h, stride, surf + lin));
    }
    eprintln!("intel-gen7: no display plane is on");
    None
}

/// The engines' view of the card: its registers, the pages the kernel gave
/// for them, and the banks of the picture.
const BANKS: usize = apps::FIRST_BANK + apps::MOST;

struct Bus {
    regs: u64,
    regs_size: u64,
    memory: Memory,
    /// The pages after those, while the 3D tests run.
    pictures: Option<Memory>,
    /// For programs that draw: their address tables, the work, the depths.
    spaces: Option<Memory>,
    work: Option<Memory>,
    depths: Option<Memory>,
    dma: Option<Dma>,
    /// This driver's addresses of the banks, while there are any, and how
    /// long they are: the desktop's, then the programs'.
    banks: [u64; BANKS],
    room: [u64; BANKS],
    ticks_per_us: u64,
    notes: Option<notes::Notes>,
    /// Once the tests at the start are over: they end engines on purpose.
    trace: Option<trace::Trace>,
    /// When the kernel was last asked for the pointer during a job; `None`:
    /// not to be asked.
    asked: Option<u64>,
}
/// So many microseconds from one time to the next.
const POINTER_US: u64 = 1000;

/// Write back and forget the CPU's copies of `from..to`. The engines read
/// and write memory past the caches.
///
/// # Safety
/// The range is mapped.
unsafe fn flush(from: u64, to: u64) {
    for line in (from & !63..to).step_by(64) {
        // SAFETY: CLFLUSH on mapped memory changes no data.
        unsafe { core::arch::x86_64::_mm_clflush(line as *const u8) };
    }
}
fn fence() {
    // SAFETY: orders the flushes before what follows.
    unsafe { core::arch::x86_64::_mm_mfence() };
}
fn ticks() -> u64 {
    // SAFETY: reads the time-stamp counter.
    unsafe { core::arch::x86_64::_rdtsc() }
}

impl Bus {
    fn word(&self, page: usize, word: usize) -> *mut u32 {
        let (first, memory) = match page {
            apps::DEPTHS.. => (apps::DEPTHS, &self.depths),
            apps::WORK.. => (apps::WORK, &self.work),
            apps::SPACES.. => (apps::SPACES, &self.spaces),
            gen7::PAGES.. => (gen7::PAGES, &self.pictures),
            _ => (0, &Some(self.memory)),
        };
        let page = page - first;
        let at = match memory {
            Some(m) if (page as u64 + 1) * 4096 <= m.bytes => m.at,
            _ => panic!("no such page"),
        };
        assert!(word < 1024);
        (at + (page * 4096 + word * 4) as u64) as *mut u32
    }
    fn bank_word(&self, bank: usize, word: usize) -> *mut u32 {
        assert!((word as u64 + 1) * 4 <= self.room[bank]);
        (self.banks[bank] + word as u64 * 4) as *mut u32
    }
    fn open_bank(&mut self, n: usize, at: u64, bytes: u64) {
        (self.banks[n], self.room[n]) = (at, bytes);
    }
    /// The desktop's.
    fn close_banks(&mut self) {
        (0..apps::FIRST_BANK).for_each(|n| self.open_bank(n, 0, 0));
    }
    fn note(&self, what: u8, r: u32, v: Option<u32>) {
        if let Some(n) = &self.notes {
            n.step(what, r, v, || self.now());
        }
    }
    /// `f` is one job; after it the driver waits for the kernel.
    fn noted<T>(e: &mut Engines, f: impl FnOnce(&mut Engines) -> T) -> T {
        if let Some(n) = &e.bus.notes {
            n.job(e.bus.now());
            e.bus.note(b'C', 0, None);
        }
        if let Some(t) = &e.bus.trace {
            t.before();
        }
        let done = f(e);
        if let Some(t) = &e.bus.trace {
            t.after();
        }
        e.bus.note(b'0', 0, None);
        done
    }
}

impl Io for Bus {
    fn reg(&self, r: u32) -> u32 {
        assert!(u64::from(r) + 4 <= self.regs_size && r % 4 == 0);
        self.note(b'R', r, None);
        // SAFETY: BAR 0 is mapped uncached for this program, `r` inside it.
        unsafe { core::ptr::read_volatile((self.regs + u64::from(r)) as *const u32) }
    }
    fn write(&mut self, r: u32, v: u32) {
        assert!(u64::from(r) + 4 <= self.regs_size && r % 4 == 0);
        self.note(b'W', r, Some(v));
        // SAFETY: as in `reg`.
        unsafe { core::ptr::write_volatile((self.regs + u64::from(r)) as *mut u32, v) }
    }
    fn now(&self) -> u64 {
        ticks() / self.ticks_per_us
    }
    fn meanwhile(&mut self) {
        let now = self.now();
        if self.asked.is_none_or(|t| now.wrapping_sub(t) < POINTER_US) {
            return;
        }
        self.asked = Some(now);
        if let Some((x, y)) = moved_pointer()
            && gen7::move_pointer(self, x, y).is_err()
        {
            // The next move comes as an order, whose answer says so.
            self.asked = None;
        }
    }
    // The screen first: it is what is left of a computer that stops.
    fn failed(&self, engine: &'static str, why: &'static str) {
        if let Some(n) = &self.notes {
            n.failed(engine, why);
        }
        if self.hands_off()
            && let Some(t) = &self.trace
        {
            t.hush();
        }
    }
    /// Only in a build that asks for it or writes on the screen, and only
    /// after the tests at the start, which hang the engines on purpose: does
    /// the computer live on if nothing is done? (docs/gpu-3d-plan.md,
    /// "تجمّد")
    fn hands_off(&self) -> bool {
        self.notes.is_some() || LEAVE_IT && self.trace.is_some()
    }
    fn found(&self, what: gen7::Found, v: u32) {
        if let Some(n) = &self.notes {
            n.found(what as usize, v);
        }
    }
    fn tell(&self, step: gen7::Step, what: core::fmt::Arguments) {
        if let Some(n) = &self.notes {
            n.about_to(step as u32);
        }
        if let Some(t) = &self.trace {
            t.tell(what, self.now());
        }
    }
    fn store(&mut self, page: usize, word: usize, v: u32) {
        // SAFETY: a word of our own pages (`word` checks).
        unsafe { self.word(page, word).write_volatile(v) }
    }
    fn load(&self, page: usize, word: usize) -> u32 {
        let at = self.word(page, word);
        // SAFETY: as in `store`; the flush drops an old copy.
        unsafe {
            flush(at as u64, at as u64 + 4);
            fence();
            at.read_volatile()
        }
    }
    fn publish(&mut self, page: usize, words: usize) {
        assert!((1..=1024).contains(&words));
        let at = self.word(page, 0) as u64;
        // SAFETY: inside one of our pages.
        unsafe { flush(at, at + words as u64 * 4) };
        fence();
    }
    fn flush(&mut self, bank: usize, pitch: u32, r: Rect) {
        let base = self.banks[bank];
        if base == 0 {
            return;
        }
        self.note(b'C', 0, None);
        for y in r.y..r.y + r.h {
            let line = base + u64::from(y) * u64::from(pitch) + u64::from(r.x) * 4;
            // SAFETY: the engine checked `r` against the bank's size.
            unsafe { flush(line, line + u64::from(r.w) * 4) };
        }
        fence();
    }
    fn poke(&mut self, bank: usize, word: usize, v: u32) {
        // SAFETY: a word of the bank (`bank_word` checks).
        unsafe { self.bank_word(bank, word).write_volatile(v) }
    }
    fn peek(&self, bank: usize, word: usize) -> u32 {
        // SAFETY: as in `poke`.
        unsafe { self.bank_word(bank, word).read_volatile() }
    }
    fn depths(&mut self, pages: usize) -> Option<u32> {
        // Once, for the largest: other programs' tables lead there too.
        if self.depths.is_none() {
            let most = apps::MOST_DEPTHS as u64 * 4096;
            self.depths = self.dma?.alloc(most).ok();
        }
        self.depths.filter(|m| pages as u64 * 4096 <= m.bytes)?;
        u32::try_from(self.depths?.card).ok()
    }
}

/// Time-stamp ticks in a microsecond.
fn tick_rate() -> Option<u64> {
    let us = || {
        let (s, us, _) = os::clock();
        s * 1_000_000 + i64::from(us)
    };
    let (t, from) = (ticks(), us());
    os::sleep_ms(30);
    let (t, us) = (ticks().wrapping_sub(t), us() - from);
    // The clock may have been set meanwhile: then no engine this time.
    let rate = t / u64::try_from(us).ok().filter(|&us| us != 0)?;
    ((10_000..1_000_000).contains(&us) && (100..=10_000).contains(&rate)).then_some(rate)
}

struct Engines {
    bus: Bus,
    engine: Engine,
    dma: Dma,
    /// Jobs the card did for this picture.
    jobs: u64,
    /// A program's order.
    order: Vec<u32>,
}

impl Engines {
    fn start(card: &Card, offset: u64, len: u64) -> Result<Self, &'static str> {
        let cpu = core::arch::x86_64::__cpuid(1);
        if cpu.edx & (1 << 19) == 0 || (cpu.ebx >> 8) & 255 != 8 {
            return Err("the CPU cannot flush its caches by line");
        }
        let kept = Dma::look().map_err(|_| "the kernel cannot hold the card to its own memory")?;
        for (a, b) in &kept {
            eprintln!(
                "intel-gen7: the firmware keeps {:#x}-{:#x} for the card",
                a, b
            );
        }
        let mut bus = Bus {
            regs: card.regs,
            regs_size: card.regs_size,
            memory: Memory {
                at: 0,
                card: 0,
                bytes: 0,
            },
            pictures: None,
            spaces: None,
            work: None,
            depths: None,
            dma: None,
            banks: [0; BANKS],
            room: [0; BANKS],
            ticks_per_us: tick_rate().ok_or("no steady clock")?,
            notes: None,
            trace: None,
            asked: None,
        };
        let (offset, len) = (
            u32::try_from(offset).map_err(|_| "picture too far")?,
            u32::try_from(len).map_err(|_| "picture too large")?,
        );
        gen7::hide_pointer(&mut bus);
        let after = gen7::picture_is_kept(&bus, &kept, offset, len)?;
        if after != 0 {
            eprintln!(
                "intel-gen7: {} of the 128 pages after the picture are not kept",
                after
            );
        }
        eprintln!(
            "intel-gen7: the picture lies in the card's reserved memory; asking for the engine"
        );
        let dma = Dma::open().map_err(|_| "the kernel did not take the card")?;
        let memory = dma
            .alloc(gen7::PAGES as u64 * 4096)
            .map_err(|_| "no memory for the engines")?;
        bus.memory = memory;
        bus.dma = Some(dma);
        let mut engine = Engine::start(&mut bus, memory.card)?;
        try_3d(&mut bus, &mut engine, &dma);
        measure(&mut bus, &mut engine, &dma);
        // Last: what was logged so far stays, whatever happens here.
        engine.try_endless(&mut bus, &mut say);
        try_private(&mut bus, &mut engine, &dma);
        try_apps(&mut bus, &mut engine, &dma);
        if !engine.works() {
            return Err("an engine got stuck");
        }
        engine.draw_pointer(&mut bus, |x, y| {
            match sefar_icon::CURSOR.get(y).and_then(|row| row.get(x)) {
                Some(b'#') => 0xff06_0a10,
                Some(b'o') => 0xffff_ffff,
                _ => 0,
            }
        });
        Ok(Self {
            bus,
            engine,
            dma,
            jobs: 0,
            order: Vec::new(),
        })
    }

    fn program(&mut self, who: u64, memory: Memory, words: usize) -> Result<(), Refusal> {
        if !self.engine.takes_programs() {
            return Err(Refusal::Never("the card draws for no programs"));
        }
        if words > sefar_3d::wire::MOST_WORDS || words as u64 > memory.bytes / 4 {
            return Err(Refusal::This("an order this long"));
        }
        if self.engine.bank_of(who).is_none() {
            let bank = self
                .engine
                .admit(&mut self.bus, who, memory.card, memory.bytes)
                .map_err(Refusal::Never)?;
            self.bus.open_bank(bank, memory.at, memory.bytes);
        }
        // The program may change its words at any time: from here on only
        // this copy counts.
        self.order.clear();
        let from = memory.at as *const u32;
        // SAFETY: inside the program's memory, which stays mapped until
        // `program_gone`.
        self.order
            .extend((0..words).map(|n| unsafe { from.add(n).read_volatile() }));
        let done = self.engine.draw_order(&mut self.bus, who, &self.order);
        done.map_err(|no| match no {
            No::This(why) => Refusal::This(why),
            No::Never(why) => Refusal::Never(why),
        })
    }

    /// Where the time of the desktop's jobs went.
    fn report(&self) {
        let kinds = [
            "to the screen",
            "from windows",
            "tints and fills",
            "for programs",
        ];
        for (what, spent) in kinds.iter().zip(&self.engine.spent) {
            if spent.jobs != 0 {
                eprintln!("intel-gen7: {}: {}", what, spent);
            }
        }
    }

    fn attach(&mut self, f: &Frame) -> Done {
        let at = [f.banks.scene(), f.banks.layer(), f.banks.tile()];
        for (n, (at, bytes)) in at.into_iter().zip(f.banks.sizes()).enumerate() {
            if bytes == 0 {
                continue;
            }
            let card = self
                .dma
                .bank(f.generation, n as u64)
                .map_err(|_| "the kernel gave no bank")?;
            self.engine.attach(&mut self.bus, n, card, bytes)?;
            self.bus.open_bank(n, at, bytes);
        }
        Ok(())
    }
}

fn say(line: core::fmt::Arguments) {
    eprintln!("intel-gen7: {}", line);
}

/// Log what the parts of a copy cost, on banks of our own.
fn measure(bus: &mut Bus, engine: &mut Engine, dma: &Dma) {
    let bytes = gen7::speed::BYTES;
    let mut given = [None, None];
    let done = (0..2).try_for_each(|n| {
        let m = dma.alloc(bytes).map_err(|_| "no memory")?;
        given[n] = Some(m);
        bus.open_bank(n, m.at, bytes);
        engine.attach(bus, n, m.card, bytes)
    });
    if let Err(why) = done.and_then(|()| engine.measure(bus, &mut say)) {
        eprintln!("intel-gen7: speed not measured: {}", why);
    }
    engine.detach(bus);
    bus.close_banks();
    // An engine that got stuck may still write there.
    if engine.works() {
        given.into_iter().flatten().for_each(|m| dma.free(m));
    }
}

/// Let the card draw triangles with programs in memory of their own, and
/// log how that went (docs/gpu-3d-plan.md). Nothing depends on it yet.
fn try_3d(bus: &mut Bus, engine: &mut Engine, dma: &Dma) {
    let pages = match dma.alloc(gen7::three::PAGES as u64 * 4096) {
        Ok(m) => m,
        Err(e) => return eprintln!("intel-gen7: 3D not tried, no memory: {}", e),
    };
    let card = pages.card;
    bus.pictures = Some(pages);
    if let Err(why) = engine.try_3d(bus, card, &mut say) {
        eprintln!("intel-gen7: 3D: {}", why);
    }
    // An engine that got stuck may still write there.
    if engine.draws.is_ok()
        && let Some(pages) = bus.pictures.take()
    {
        dma.free(pages);
    }
}

/// See whether programs can be kept in memory of their own, and log it
/// (docs/gpu-3d-plan.md). Nothing depends on it yet.
fn try_private(bus: &mut Bus, engine: &mut Engine, dma: &Dma) {
    if !engine.works() {
        return eprintln!("intel-gen7: private: not tried, an engine got stuck");
    }
    let pages = match dma.alloc(gen7::private::PAGES as u64 * 4096) {
        Ok(m) => m,
        Err(e) => return eprintln!("intel-gen7: private: not tried, no memory: {}", e),
    };
    let card = pages.card;
    // If the 3D tests left their pages there, those stay allocated: the
    // render engine may still write to them.
    bus.pictures = Some(pages);
    if let Err(why) = engine.try_private(bus, card, &mut say) {
        eprintln!("intel-gen7: private: {}", why);
    }
    // An engine that got stuck may still write there.
    if engine.works()
        && let Some(pages) = bus.pictures.take()
    {
        dma.free(pages);
    }
}

/// Draw for two pretended programs the way real ones will have it. Only if
/// that is right does the card draw for programs.
fn try_apps(bus: &mut Bus, engine: &mut Engine, dma: &Dma) {
    if !engine.may_try_apps() {
        return eprintln!("intel-gen7: programs: not tried, not all they need was right");
    }
    let pages = |n: usize| dma.alloc(n as u64 * 4096).ok();
    (bus.spaces, bus.work) = (pages(apps::SPACES_PAGES), pages(apps::WORK_PAGES));
    let tests = apps::TEST_BYTES.map(|bytes| dma.alloc(bytes).ok());
    if let (Some(spaces), Some(work), [Some(a), Some(b), Some(c)]) = (bus.spaces, bus.work, tests) {
        let open = |bus: &mut Bus, bank, which: usize| {
            let m: Memory = [a, b, c][which];
            bus.open_bank(bank, m.at, m.bytes);
        };
        let memory = [spaces.card, work.card];
        match engine.try_apps(bus, memory, [a.card, b.card, c.card], open, &mut say) {
            Ok(true) => {}
            Ok(false) => eprintln!("intel-gen7: programs: the CPU draws for them"),
            Err(why) => eprintln!("intel-gen7: programs: {}", why),
        }
    } else {
        eprintln!("intel-gen7: programs: not tried, no memory");
    }
    (apps::FIRST_BANK..BANKS).for_each(|n| bus.open_bank(n, 0, 0));
    // An engine that got stuck may still write there.
    if engine.works() && engine.draws.is_ok() {
        tests.into_iter().flatten().for_each(|m| dma.free(m));
        if !engine.takes_programs() {
            let given = [bus.spaces.take(), bus.work.take(), bus.depths.take()];
            given.into_iter().flatten().for_each(|m| dma.free(m));
        }
    }
}

/// The card with the firmware's picture, which it keeps.
struct Kept {
    card: Card,
    picture: Picture,
    engines: Option<Engines>,
}

fn screen(p: &Picture) -> Option<Surface> {
    Surface::new(
        u32::try_from(p.offset).ok()?,
        p.width,
        p.height,
        u32::try_from(p.pitch).ok()?,
    )
}

impl card::Card for Kept {
    const NAME: &'static str = "intel-gen7";

    fn set_mode(&mut self, w: u64, h: u64) -> Result<Picture, &'static str> {
        if (w, h)
            != (
                u64::from(self.picture.width),
                u64::from(self.picture.height),
            )
        {
            return Err("only the firmware's mode so far");
        }
        Ok(self.picture)
    }

    fn set_brightness(&mut self, percent: u64) -> Done {
        self.card.set_brightness(percent)
    }

    fn services(&mut self, p: &Picture) -> (u64, u64) {
        let offer = match &self.engines {
            Some(e) if screen(p).is_some() && e.engine.draws.is_ok() => provider::ALL | v2::CURSOR,
            Some(_) if screen(p).is_some() => v2::SCENE | v2::LAYER | v2::CURSOR,
            _ => 0,
        };
        (offer, offer)
    }

    fn attach(&mut self, f: &Frame) -> Done {
        let e = self.engines.as_mut().ok_or("no engine")?;
        let done = e.attach(f);
        if done.is_err() {
            e.engine.detach(&mut e.bus);
        }
        done
    }

    fn pointer(&mut self, x: u32, y: u32) -> Done {
        let e = self.engines.as_mut().ok_or("no pointer")?;
        let done = Bus::noted(e, |e| gen7::move_pointer(&mut e.bus, x, y));
        e.bus.asked = done.is_ok().then(|| e.bus.now());
        done
    }

    fn takes_programs(&self) -> bool {
        let e = self.engines.as_ref();
        e.is_some_and(|e| e.engine.takes_programs())
    }

    fn program(&mut self, who: u64, memory: Memory, words: usize) -> Result<(), Refusal> {
        let e = self.engines.as_mut().ok_or(Refusal::Never("no engine"))?;
        let done = Bus::noted(e, |e| e.program(who, memory, words));
        if let Err(Refusal::Never(why)) = &done
            && !e.bus.hands_off()
        {
            let more = e.engine.takes_programs();
            e.bus.tell(
                gen7::Step::Over,
                format_args!(
                    "program {who} is told to draw by itself ({why}); others may ask: {more}"
                ),
            );
        }
        done
    }

    fn program_gone(&mut self, who: u64) {
        if let Some(e) = &mut self.engines
            && let Some(bank) = e.engine.bank_of(who)
        {
            e.engine.dismiss(&mut e.bus, who);
            e.bus.open_bank(bank, 0, 0);
        }
    }

    fn worked_us(&self) -> Option<u64> {
        self.engines.as_ref().map(|e| e.engine.worked)
    }

    fn detach(&mut self) {
        if let Some(e) = &mut self.engines {
            gen7::hide_pointer(&mut e.bus);
            e.engine.detach(&mut e.bus);
            e.bus.close_banks();
            e.report();
            (e.engine.spent, e.jobs) = (Default::default(), 0);
        }
    }

    fn run(&mut self, job: &Job, f: &Frame) -> Done {
        let to = screen(&f.picture).ok_or("picture too large")?;
        let e = self.engines.as_mut().ok_or("no engine")?;
        let done = Bus::noted(e, |e| match *job {
            Job::Present { x, y, w, h } => e.engine.present(&mut e.bus, to, Rect { x, y, w, h }),
            Job::Compose(c) => {
                let from = Rect {
                    x: c.src.0.into(),
                    y: c.src.1.into(),
                    w: c.width.into(),
                    h: c.height.into(),
                };
                let (x, y) = (c.dst.0.into(), c.dst.1.into());
                e.engine.compose(&mut e.bus, to, from, x, y)
            }
            Job::Blend {
                rect: [x, y, w, h],
                color,
            } => e.engine.blend(&mut e.bus, to, Rect { x, y, w, h }, color),
            Job::Fill { w, h, color } => {
                let pitch = provider::TILE_PITCH as u32;
                e.engine.fill(&mut e.bus, pitch, w, h, color)
            }
        });
        e.jobs += 1;
        if e.jobs >= 64 && e.jobs.is_power_of_two() {
            e.report();
        }
        match done {
            // The engine got stuck and is right again. This job is done by
            // the CPU, unless it may be half done: tinting twice shows.
            Err(why) if e.engine.works() && !matches!(job, Job::Blend { .. }) => {
                eprintln!("intel-gen7: a job was ended ({}); the CPU does it", why);
                // SAFETY: decoded for this picture; the engine is off.
                unsafe { card::on_cpu(job, f) };
                Ok(())
            }
            done => done,
        }
    }
}

/// Into the audit log, on the disk at once.
fn put_down(line: &str) {
    os::audit(line);
}

fn main(_args: &[&str]) -> i32 {
    let Some((bdf, 0x8086, device)) = os::first_display() else {
        eprintln!("intel-gen7: no Intel display card");
        return 0;
    };
    if device != 0x0166 {
        eprintln!(
            "intel-gen7: card 8086:{:04x} is not an HD Graphics 4000",
            device
        );
        return 0;
    }
    if let Err(e) = os::gfx_claim(bdf) {
        eprintln!("intel-gen7: cannot claim the card: {}", e);
        return 1;
    }
    let (Ok((regs, regs_size)), Ok((fb, aperture))) =
        (os::gfx_map_bar(0, false), os::gfx_map_bar(2, true))
    else {
        eprintln!("intel-gen7: cannot map the card");
        return 1;
    };
    let card = Card { regs, regs_size };
    eprintln!(
        "intel-gen7: HD Graphics 4000 (8086:0166), registers {} KiB, aperture {} MiB",
        regs_size >> 10,
        aperture >> 20
    );

    let Some((_, w, h, stride, offset)) = firmware_picture(&card) else {
        return 1;
    };
    if offset + stride * u64::from(h) > aperture {
        eprintln!("intel-gen7: the picture is outside the aperture; leaving it");
        return 1;
    }
    let _ = os::gfx_modes(&[(w, h)]);

    let mut found = false;
    for (pin, what) in [(GMBUS_PIN_PANEL, "panel"), (GMBUS_PIN_VGA, "VGA")] {
        if let Some(e) = card.edid(pin) {
            eprintln!("intel-gen7: {} EDID: {}", what, describe_edid(&e));
            found = true;
        }
    }
    if !found {
        eprintln!("intel-gen7: no EDID answered on the panel or VGA pins");
    }
    eprintln!("intel-gen7: driving {}x{}; waiting for requests", w, h);

    // firmware_picture checked a linear XRGB8888
    // picture, and its end was checked against the aperture above.
    let picture = Picture {
        bar: 2,
        offset,
        at: fb + offset,
        room: aperture - offset,
        width: w,
        height: h,
        pitch: stride,
    };
    let engines = Engines::start(&card, offset, stride * u64::from(h));
    match &engines {
        Ok(e) => eprintln!(
            "intel-gen7: engines ready: copy test passed, drawing {}",
            e.engine.draws.err().unwrap_or("test passed")
        ),
        Err(why) => eprintln!("intel-gen7: the CPU draws: {}", why),
    }
    let mut kept = Kept {
        card,
        picture,
        engines: engines.ok(),
    };
    if let Some(how) = NOTES
        && let Some(e) = &mut kept.engines
    {
        let every = how != "jobs";
        // SAFETY: the picture stays mapped; its size was checked above.
        e.bus.notes =
            Some(unsafe { notes::Notes::new(picture.at, (w, h), stride, e.bus.now(), every) });
        let what = if every { "register" } else { "job" };
        eprintln!("intel-gen7: this build writes on the screen what it does, every {what}");
    }
    if let Some(e) = &mut kept.engines {
        e.bus.trace = Some(trace::Trace::new(put_down));
        let from = e.bus.now();
        put_down(&alloc::format!(
            "intel-gen7: engines ready; the card draws: {}; for programs: {}",
            e.engine.draws.err().unwrap_or("yes"),
            if e.engine.takes_programs() {
                "yes"
            } else {
                "NO"
            }
        ));
        let values = e.engine.before.into_iter().zip(e.engine.after);
        for (s, (was, is)) in gen7::SETTINGS.into_iter().zip(values) {
            let how = |v| if s.right(v) { "right" } else { "WRONG" };
            put_down(&alloc::format!(
                "intel-gen7: setting {:#x} was {was:#010x}, {}; is {is:#010x}, {}",
                s.at,
                how(was),
                how(is)
            ));
        }
        put_down(&alloc::format!(
            "intel-gen7: writing that line took {} us",
            e.bus.now().wrapping_sub(from)
        ));
    }
    if kept.engines.is_none() {
        put_down("intel-gen7: the card is NOT used: a test at the start failed");
    }
    libsefar::LAST_WORDS.store(true, core::sync::atomic::Ordering::Relaxed);
    let code = card::serve(&mut kept, picture);
    put_down("intel-gen7: the kernel has no more orders; the driver ends");
    code
}
