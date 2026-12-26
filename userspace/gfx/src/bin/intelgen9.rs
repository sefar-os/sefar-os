// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! intel-gen9: display driver for Intel UHD Graphics 630 (Comet Lake
//! desktop, PCI 8086:9BC8), docs/intel-gen9-plan.md.
//!
//! - It takes over the picture the firmware (UEFI GOP) set up and tells the
//!   kernel where it is.
//! - It reads the monitor's EDID over GMBUS and logs what the monitor says
//!   about itself.
//! - It offers smaller sizes, enlarged to the monitor by the card
//!   (`gen9/screen.rs`).
//! - Where the kernel can hold the card to its own memory (VT-d) it tests
//!   the card's engines and offers copies (`gen9/copy.rs`), tints
//!   (`gen9/draw.rs`) and the display's own pointer (`gen9/pointer.rs`). Otherwise the desktop draws
//!   by itself, as with any plain picture.
//!
//! The register offsets and fields come from Intel's public Kaby Lake
//! documentation (Intel Open Source Graphics PRM, January 2017). Comet Lake
//! uses the Kaby Lake display engine. Nothing is taken from any other
//! driver's code. Installed from a .sr file into /disk/drivers, not part of
//! the system image.
#![no_std]
#![no_main]
extern crate alloc;
use alloc::{string::String, vec::Vec};
use gen9::{
    Io, Rect,
    copy::{self, Engine, Surface},
    pointer,
    screen::Screen,
};
use libsefar::{
    self as os, entry, eprintln,
    gpu::card::{self, Done, Frame, Picture},
    gpu::driver::{Dma, Memory, provider::Job},
    gpu::v2,
};

#[path = "../gen9.rs"]
mod gen9;

entry!(main);

const DEVICE: u16 = 0x9BC8;
const PIPES: [char; 3] = ['A', 'B', 'C'];

// Vol 2c: TRANS_DDI_FUNC_CTL for transcoders A, B, C and EDP.
const TRANS_DDI_FUNC_CTL: [(u64, &str); 4] = [
    (0x60400, "A"),
    (0x61400, "B"),
    (0x62400, "C"),
    (0x6F400, "EDP"),
];
const DDI_FUNC_ENABLE: u32 = 1 << 31;
// Vol 2c: DDI_BUF_CTL_A..E, 0x100 apart. Bit 31 buffer enable.
const DDI_BUF_CTL: u64 = 0x64000;

// Vol 2c: GMBUS, the display's I2C controller on the PCH, for EDID.
const GMBUS0: u64 = 0xC5100; // bits 2:0 pin pair, bits 10:8 rate (0 = 100 kHz)
const GMBUS1: u64 = 0xC5104; // command
const GMBUS2: u64 = 0xC5108; // status
const GMBUS3: u64 = 0xC510C; // data, 4 bytes
const SW_CLR_INT: u32 = 1 << 31;
const SW_RDY: u32 = 1 << 30;
const CYCLE_INDEX_STOP: u32 = 0b111 << 25; // bits 27:25: Index, Stop
const HW_RDY: u32 = 1 << 11;
const NAK: u32 = 1 << 10;
const ACTIVE: u32 = 1 << 9;
const EDID_ADDR: u32 = 0x50;
/// GMBUS0 pin pairs in the Kaby Lake document: 101b DDI B, 100b DDI C,
/// 110b DDI D.
const PINS_KBL: [(u32, char); 3] = [(5, 'B'), (4, 'C'), (6, 'D')];
/// Tried only when none of the documented pairs answers: the Comet Lake
/// desktop PCH is newer than the document, and these values are reserved
/// there. Reading EDID only; logged as a guess.
const PINS_GUESS: [u32; 3] = [1, 2, 3];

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

    /// Read the 128-byte EDID block over pin pair `pin`: index 0, then
    /// 128 bytes from I2C address 0x50. Only reads from the monitor.
    fn edid(&self, pin: u32) -> Option<[u8; 128]> {
        self.wr(GMBUS0, pin); // 100 kHz
        self.wr(
            GMBUS1,
            SW_RDY | CYCLE_INDEX_STOP | (128 << 16) | (EDID_ADDR << 1) | 1,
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

/// What the monitor says about itself: maker, name, size, native mode.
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
        "{} {}, {}x{} cm, native {}x{} @ {} Hz, pixel clock {} kHz, {} extension block(s)",
        maker,
        if name.is_empty() { "(no name)" } else { &name },
        e[21],
        e[22],
        w,
        h,
        hz,
        clock_khz,
        e[126]
    )
}

/// What the firmware left in the registers of each plane that is on.
fn describe_planes(card: &Card) {
    for (i, name) in PIPES.iter().enumerate() {
        let at = 0x1000 * i as u64;
        let ps = 0x68100 + 0x800 * i as u64;
        let ctl = card.rd(0x70180 + at);
        if ctl >> 31 == 0 {
            continue;
        }
        eprintln!(
            "intel-gen9: pipe {} plane 1 on: ctl {:#010x}, source {:#x}, size {:#x} at {:#x}, \
             stride {:#x}, surface {:#x} + {:#x}, scaler {:#x} {:#x} {:#x}",
            name,
            ctl,
            card.rd(0x6001C + at),
            card.rd(0x70190 + at),
            card.rd(0x7018C + at),
            card.rd(0x70188 + at),
            card.rd(0x7019C + at),
            card.rd(0x701A4 + at),
            card.rd(ps + 0x80),
            card.rd(ps + 0x70),
            card.rd(ps + 0x74)
        );
    }
}

/// Log every enabled transcoder and its DDI port; return the port letter
/// and mode (bits 26:24) of the one feeding `pipe` (transcoders A/B/C feed
/// pipes A/B/C; EDP names its pipe in bits 14:12).
fn outputs(card: &Card, pipe: usize) -> Option<(char, u32)> {
    let mut found = None;
    for (n, &(reg, name)) in TRANS_DDI_FUNC_CTL.iter().enumerate() {
        let ctl = card.rd(reg);
        if ctl & DDI_FUNC_ENABLE == 0 {
            continue;
        }
        let port = (ctl >> 28) & 0b111;
        let letter = match port {
            1 => 'B',
            2 => 'C',
            3 => 'D',
            4 => 'E',
            _ => '?',
        };
        let mode = match (ctl >> 24) & 0b111 {
            0 => "HDMI",
            1 => "DVI",
            2 => "DisplayPort",
            3 => "DisplayPort MST",
            _ => "reserved",
        };
        let bpc = match (ctl >> 20) & 0b111 {
            0 => "8",
            1 => "10",
            2 => "6",
            3 => "12",
            _ => "?",
        };
        let feeds = if n < 3 {
            n
        } else {
            match (ctl >> 12) & 0b111 {
                0 => 0,
                5 => 1,
                6 => 2,
                _ => 9,
            }
        };
        let buf = if port <= 4 {
            card.rd(DDI_BUF_CTL + 0x100 * u64::from(port))
        } else {
            0
        };
        eprintln!(
            "intel-gen9: transcoder {} on: ctl {:#010x}, DDI {} as {}, {} bpc, pipe {}, \
             DDI buffer {:#010x} ({})",
            name,
            ctl,
            letter,
            mode,
            bpc,
            PIPES.get(feeds).copied().unwrap_or('?'),
            buf,
            if buf >> 31 != 0 { "on" } else { "off" }
        );
        if feeds == pipe && found.is_none() {
            found = Some((letter, (ctl >> 24) & 0b111));
        }
    }
    if found.is_none() {
        eprintln!("intel-gen9: no transcoder feeds pipe {}", PIPES[pipe]);
    }
    found
}

/// The monitor's EDID over GMBUS (HDMI and DVI only: DisplayPort carries
/// it over AUX, not in stage 1). First the pin pair of the active port,
/// then the other documented pairs, then the guesses.
fn read_edid(card: &Card, output: Option<(char, u32)>) {
    if output.is_some_and(|(_, mode)| mode >= 2) {
        eprintln!("intel-gen9: DisplayPort: its EDID comes over AUX, not in stage 1");
        return;
    }
    let port = output.map(|(p, _)| p);
    let mut order: [u32; 6] = [0; 6];
    let mut n = 0;
    for &(pin, p) in PINS_KBL.iter() {
        if Some(p) == port {
            order[n] = pin;
            n += 1;
        }
    }
    for &(pin, p) in PINS_KBL.iter() {
        if Some(p) != port {
            order[n] = pin;
            n += 1;
        }
    }
    for &pin in PINS_GUESS.iter() {
        order[n] = pin;
        n += 1;
    }
    for (k, &pin) in order.iter().enumerate() {
        let guess = k >= PINS_KBL.len();
        match card.edid(pin) {
            Some(e) => {
                eprintln!(
                    "intel-gen9: EDID on GMBUS pin pair {}{}: {}",
                    pin,
                    if guess {
                        " (not in the Kaby Lake document)"
                    } else {
                        ""
                    },
                    describe_edid(&e)
                );
                return;
            }
            None => eprintln!(
                "intel-gen9: no EDID on GMBUS pin pair {} (status {:#x})",
                pin,
                card.rd(GMBUS2)
            ),
        }
    }
    eprintln!("intel-gen9: no EDID answered on any pin pair");
}

/// What `gen9` sees of the card: its registers, the pages the kernel gave
/// for the blitter, and the banks of the picture.
struct Bus {
    regs: u64,
    regs_size: u64,
    memory: Memory,
    /// This driver's addresses of the banks, while there are any.
    banks: [u64; copy::BANKS],
    ticks_per_us: u64,
}

/// The address table starts 8 MiB into BAR 0 (volume 5, GTTMMADR).
const TABLE: u64 = 8 << 20;

/// Write back and forget the CPU's copies of `from..to`.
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
        assert!(self.memory.at != 0 && page < copy::PAGES && word < 1024);
        (self.memory.at + (page * 4096 + word * 4) as u64) as *mut u32
    }
    fn slot(&self, page: u32) -> *mut u64 {
        let at = TABLE + u64::from(page) * 8;
        assert!(at + 8 <= self.regs_size);
        (self.regs + at) as *mut u64
    }
}

impl Io for Bus {
    fn reg(&self, r: u32) -> u32 {
        assert!(u64::from(r) + 4 <= self.regs_size && r.is_multiple_of(4));
        // SAFETY: BAR 0 is mapped uncached for this program, `r` inside it.
        unsafe { core::ptr::read_volatile((self.regs + u64::from(r)) as *const u32) }
    }
    fn write(&mut self, r: u32, v: u32) {
        assert!(u64::from(r) + 4 <= self.regs_size && r.is_multiple_of(4));
        // SAFETY: as in `reg`.
        unsafe { core::ptr::write_volatile((self.regs + u64::from(r)) as *mut u32, v) }
    }
    fn entry(&self, page: u32) -> u64 {
        // SAFETY: `slot` checks that the entry lies inside BAR 0.
        unsafe { self.slot(page).read_volatile() }
    }
    fn set_entry(&mut self, page: u32, v: u64) {
        // SAFETY: as in `entry`.
        unsafe { self.slot(page).write_volatile(v) }
    }
    fn now(&self) -> u64 {
        ticks() / self.ticks_per_us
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
        for y in r.y..r.y + r.h {
            let line = base + u64::from(y) * u64::from(pitch) + u64::from(r.x) * 4;
            // SAFETY: the engine checked `r` against the bank's size.
            unsafe { flush(line, line + u64::from(r.w) * 4) };
        }
        fence();
    }
    fn say(&self, what: core::fmt::Arguments) {
        eprintln!("intel-gen9: {}", what);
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
    // The clock may have been set meanwhile: then nothing is changed.
    let rate = t / u64::try_from(us).ok().filter(|&us| us != 0)?;
    ((10_000..1_000_000).contains(&us) && (100..=10_000).contains(&rate)).then_some(rate)
}

struct Blitter {
    engine: Engine,
    dma: Dma,
    /// Jobs and microseconds of this picture: to the screen, from windows.
    spent: [(u64, u64); 3],
}

impl Blitter {
    /// `len`: the largest picture that `at` will hold.
    fn start(bus: &mut Bus, window: u64, at: u32, len: u32) -> Result<Self, &'static str> {
        let cpu = core::arch::x86_64::__cpuid(1);
        if cpu.edx & (1 << 19) == 0 || (cpu.ebx >> 8) & 255 != 8 {
            return Err("the CPU cannot flush its caches by line");
        }
        copy::look(bus)?;
        let kept = Dma::look().map_err(|_| "the kernel cannot hold the card to its own memory")?;
        for (a, b) in &kept {
            eprintln!(
                "intel-gen9: the firmware keeps {:#x}-{:#x} for the card",
                a, b
            );
        }
        let after = copy::picture_is_kept(bus, &kept, window, at, len)?;
        eprintln!(
            "intel-gen9: the picture lies in the card's reserved memory ({} of {} entries \
             after it do not); asking for the engine",
            after,
            copy::AHEAD
        );
        let dma = Dma::open().map_err(|_| "the kernel did not take the card")?;
        let memory = dma
            .alloc(copy::PAGES as u64 * 4096)
            .map_err(|_| "no memory for the engine")?;
        bus.memory = memory;
        copy::pad(bus, &kept, at, len, memory.card);
        let mut engine = Engine::start(bus, memory.card)?;
        engine.draw_pointer(bus, |x, y| {
            match sefar_icon::CURSOR.get(y).and_then(|row| row.get(x)) {
                Some(b'#') => 0xff06_0a10,
                Some(b'o') => 0xffff_ffff,
                _ => 0,
            }
        });
        Ok(Self {
            engine,
            dma,
            spent: [(0, 0); 3],
        })
    }

    fn attach(&mut self, bus: &mut Bus, f: &Frame) -> Done {
        let at = [f.banks.scene(), f.banks.layer()];
        for (n, (at, bytes)) in at.into_iter().zip(f.banks.sizes()).enumerate() {
            let card = self
                .dma
                .bank(f.generation, n as u64)
                .map_err(|_| "the kernel gave no bank")?;
            self.engine.attach(bus, n, card, bytes)?;
            bus.banks[n] = at;
        }
        Ok(())
    }
}

/// The card, its screen and, if it passed its test, its blitter.
struct Uhd630 {
    bus: Bus,
    screen: Screen,
    /// This driver's address of graphics address 0, and its length.
    window: (u64, u64),
    blitter: Option<Blitter>,
}

impl Uhd630 {
    fn picture(&self) -> Picture {
        let s = &self.screen;
        Picture {
            bar: 2,
            offset: s.at.into(),
            at: self.window.0 + u64::from(s.at),
            room: self.window.1 - u64::from(s.at),
            width: s.size.0,
            height: s.size.1,
            pitch: s.pitch.into(),
        }
    }

    /// Change the size. The new picture starts black.
    fn show(&mut self, size: (u32, u32)) -> Done {
        // Its place counts in pixels of the old picture. The next move
        // brings it back.
        pointer::hide(&mut self.bus);
        let (at, pitch) = (
            self.window.0 + u64::from(self.screen.at),
            u64::from(self.screen.pitch),
        );
        self.screen.show(&mut self.bus, size, |_| {
            for y in 0..u64::from(size.1) {
                // SAFETY: `size` is not larger than the picture that `main`
                // checked against the window, with the same line length.
                unsafe { core::ptr::write_bytes((at + y * pitch) as *mut u32, 0, size.0 as usize) };
            }
            // SAFETY: SFENCE drains the write-combining buffers.
            unsafe { core::arch::x86_64::_mm_sfence() };
        })
    }
}

fn surface(p: &Picture) -> Option<Surface> {
    // The banks have lines of `width` pixels, which must suit the blitter
    // too.
    Surface::new(
        u32::try_from(p.offset).ok()?,
        p.width,
        p.height,
        u32::try_from(p.pitch).ok()?,
    )
    .filter(|_| p.width.is_multiple_of(4))
}

impl card::Card for Uhd630 {
    const NAME: &'static str = "intel-gen9";

    fn set_mode(&mut self, w: u64, h: u64) -> Result<Picture, &'static str> {
        let size = (
            u32::try_from(w).map_err(|_| "too wide")?,
            u32::try_from(h).map_err(|_| "too high")?,
        );
        self.show(size)?;
        Ok(self.picture())
    }

    fn services(&mut self, p: &Picture) -> (u64, u64) {
        let offer = match &self.blitter {
            Some(b) if surface(p).is_some() => {
                let tint = if b.engine.draws.is_ok() { v2::TINT } else { 0 };
                v2::SCENE | v2::LAYER | v2::CURSOR | tint
            }
            _ => 0,
        };
        (offer, offer)
    }

    fn attach(&mut self, f: &Frame) -> Done {
        let b = self.blitter.as_mut().ok_or("no engine")?;
        let done = b.attach(&mut self.bus, f);
        if done.is_err() {
            b.engine.detach(&mut self.bus);
            self.bus.banks = [0; copy::BANKS];
        }
        done
    }

    fn pointer(&mut self, x: u32, y: u32) -> Done {
        if self.blitter.is_none() {
            return Err("no pointer");
        }
        pointer::show(&mut self.bus, self.screen.pipe, x, y)
    }

    fn detach(&mut self) {
        pointer::hide(&mut self.bus);
        if let Some(b) = &mut self.blitter {
            b.engine.detach(&mut self.bus);
            self.bus.banks = [0; copy::BANKS];
            let each = |(n, us): (u64, u64)| us.checked_div(n).unwrap_or(0);
            let [screen, layer, tint] = core::mem::take(&mut b.spent);
            eprintln!(
                "intel-gen9: {} copies to the screen ({} us each), {} from windows ({} us), \
                 {} tints ({} us)",
                screen.0,
                each(screen),
                layer.0,
                each(layer),
                tint.0,
                each(tint)
            );
        }
    }

    fn run(&mut self, job: &Job, f: &Frame) -> Done {
        let to = surface(&f.picture).ok_or("picture too large")?;
        let b = self.blitter.as_mut().ok_or("no engine")?;
        let bus = &mut self.bus;
        let start = bus.now();
        let (kind, done) = match *job {
            Job::Present { x, y, w, h } => (0, b.engine.present(bus, to, Rect { x, y, w, h })),
            Job::Compose(c) => {
                let from = Rect {
                    x: c.src.0.into(),
                    y: c.src.1.into(),
                    w: c.width.into(),
                    h: c.height.into(),
                };
                let (x, y) = (c.dst.0.into(), c.dst.1.into());
                (1, b.engine.compose(bus, to, from, x, y))
            }
            Job::Blend {
                rect: [x, y, w, h],
                color,
            } => (2, b.engine.blend(bus, to, Rect { x, y, w, h }, color)),
            // Page tiles are not offered.
            Job::Fill { .. } => return Err("not offered"),
        };
        b.spent[kind].0 += 1;
        b.spent[kind].1 += bus.now().wrapping_sub(start);
        done
    }
}

fn main(_args: &[&str]) -> i32 {
    let Some((bdf, 0x8086, device)) = os::first_display() else {
        eprintln!("intel-gen9: no Intel display card");
        return 0;
    };
    if device != DEVICE {
        eprintln!(
            "intel-gen9: card 8086:{:04x} is not a UHD Graphics 630 (8086:{:04x})",
            device, DEVICE
        );
        return 0;
    }
    if let Err(e) = os::gfx_claim(bdf) {
        eprintln!("intel-gen9: cannot claim the card: {}", e);
        return 1;
    }
    let (Ok((regs, regs_size)), Ok((fb, aperture))) =
        (os::gfx_map_bar(0, false), os::gfx_map_bar(2, true))
    else {
        eprintln!("intel-gen9: cannot map the card");
        return 1;
    };
    let card = Card { regs, regs_size };
    eprintln!(
        "intel-gen9: UHD Graphics 630 (8086:{:04x}), registers {} KiB, aperture {} MiB",
        DEVICE,
        regs_size >> 10,
        aperture >> 20
    );
    // Registers, then the whole address table.
    if regs_size < 2 * TABLE {
        eprintln!("intel-gen9: the register BAR is too small");
        return 1;
    }
    let rate = tick_rate();
    let mut bus = Bus {
        regs,
        regs_size,
        memory: Memory {
            at: 0,
            card: 0,
            bytes: 0,
        },
        banks: [0; copy::BANKS],
        ticks_per_us: rate.unwrap_or(1000),
    };

    // Before anything else looks at the screen: a pointer of an earlier run
    // of this driver, whose memory is gone.
    if pointer::hide(&mut bus) {
        eprintln!("intel-gen9: took an earlier pointer off the screen");
    }
    describe_planes(&card);
    let mut screen = match Screen::read(&bus) {
        Ok(s) => s,
        Err(why) => {
            eprintln!("intel-gen9: {}; leaving it to the firmware", why);
            return 1;
        }
    };
    let output = outputs(&card, screen.pipe as usize);
    // Room for the largest picture there will be: lines never get longer.
    let len = u64::from(screen.pitch) * u64::from(screen.active.1);
    if u64::from(screen.at) + len > aperture {
        eprintln!("intel-gen9: the picture is outside the aperture; leaving it");
        return 1;
    }
    if rate.is_none() {
        screen.scales = Err("no steady clock");
    }
    if let Err(why) = screen.scales {
        eprintln!("intel-gen9: no other sizes: {}", why);
    }
    read_edid(&card, output);

    let mut card = Uhd630 {
        bus,
        screen,
        window: (fb, aperture),
        blitter: None,
    };
    // A driver that ended may have left a smaller picture.
    if card.screen.size != card.screen.active
        && let Err(why) = card.show(card.screen.active)
    {
        eprintln!(
            "intel-gen9: the monitor's own size does not come back: {}",
            why
        );
    }
    let sizes: Vec<(u32, u32)> = card.screen.sizes().collect();
    let _ = os::gfx_modes(&sizes);
    eprintln!(
        "intel-gen9: driving {}x{} on a {}x{} monitor, {} sizes",
        card.screen.size.0,
        card.screen.size.1,
        card.screen.active.0,
        card.screen.active.1,
        sizes.len()
    );

    let engine = match rate {
        // `len` was checked against the aperture.
        Some(_) => Blitter::start(&mut card.bus, aperture, card.screen.at, len as u32),
        None => Err("no steady clock"),
    };
    match engine {
        Ok(b) => {
            eprintln!(
                "intel-gen9: engine ready: copy test passed; drawing: {}",
                b.engine.draws.err().unwrap_or("test passed")
            );
            card.blitter = Some(b);
        }
        Err(why) => eprintln!("intel-gen9: the CPU draws: {}", why),
    }
    let first = card.picture();
    card::serve(&mut card, first)
}
