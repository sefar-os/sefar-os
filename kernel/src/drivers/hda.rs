// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Intel High Definition Audio controller (docs/audio-plan.md, audio 1).
//!
//! Written from the Intel HDA specification, revision 1.0a: controller
//! reset, the CORB/RIRB command rings, codec discovery, a path from an
//! output pin back to a converter (DAC), and one output stream fed from a
//! buffer descriptor list. One format only: 48000 Hz, 16 bit, stereo.
//!
//! The kernel does not mix: phase 2 hands this one stream to the audio.sr
//! service. Nothing is played at boot; `audio-test` on the command line
//! plays a 440 Hz tone for one second (scripts/test-audio.py).

pub mod capture;
pub mod hdmi;
use crate::errno::{Errno, KResult};
use crate::memory::{PAGE_SIZE, phys_to_virt, pmm, vmm::map_mmio};
use crate::pci;
use crate::sync::Mutex;
use alloc::string::String;
use alloc::vec::Vec;

pub const RATE: u32 = 48_000;
pub const CHANNELS: u32 = 2;
/// Stream format: 48 kHz base, x1, /1, 16 bits, 2 channels (spec 3.7.1).
const FMT_48K_16_STEREO: u16 = 0x0011;
/// Stream tag used for the output stream (1..15).
const STREAM_TAG: u32 = 1;

// Controller registers (spec 3.3).
const GCAP: u64 = 0x00;
const GCTL: u64 = 0x08;
const STATESTS: u64 = 0x0E;
const INTCTL: u64 = 0x20;
const CORBLBASE: u64 = 0x40;
const CORBUBASE: u64 = 0x44;
const CORBWP: u64 = 0x48;
const CORBRP: u64 = 0x4A;
const CORBCTL: u64 = 0x4C;
const CORBSIZE: u64 = 0x4E;
const RIRBLBASE: u64 = 0x50;
const RIRBUBASE: u64 = 0x54;
const RIRBWP: u64 = 0x58;
const RINTCNT: u64 = 0x5A;
const RIRBCTL: u64 = 0x5C;
const RIRBSTS: u64 = 0x5D;
const RIRBSIZE: u64 = 0x5E;
// Stream descriptor registers, relative to the descriptor (spec 3.3.35).
const SD_CTL: u64 = 0x00;
const SD_STS: u64 = 0x03;
const SD_LPIB: u64 = 0x04;
const SD_CBL: u64 = 0x08;
const SD_LVI: u64 = 0x0C;
const SD_FMT: u64 = 0x12;
const SD_BDPL: u64 = 0x18;
const SD_BDPU: u64 = 0x1C;

// Verbs (spec 7.3).
const GET_PARAM: u32 = 0xF00;
const GET_CONN_LIST: u32 = 0xF02;
const GET_CONFIG_DEFAULT: u32 = 0xF1C;
const SET_CONN_SELECT: u32 = 0x701;
const GET_POWER: u32 = 0xF05;
const GET_STREAM: u32 = 0xF06;
const GET_FORMAT: u32 = 0xA;
const GET_PIN_CTL: u32 = 0xF07;
const GET_EAPD: u32 = 0xF0C;
const GET_AMP: u32 = 0xB;
const SET_POWER: u32 = 0x705;
const SET_STREAM: u32 = 0x706;
const SET_PIN_CTL: u32 = 0x707;
const SET_EAPD: u32 = 0x70C;
const SET_FORMAT: u32 = 0x2; // 4-bit verb, 16-bit payload
const SET_AMP: u32 = 0x3; // 4-bit verb, 16-bit payload
// Parameters.
const P_VENDOR: u32 = 0x00;
const P_NODES: u32 = 0x04;
const P_FG_TYPE: u32 = 0x05;
const P_WIDGET_CAPS: u32 = 0x09;
const P_PIN_CAPS: u32 = 0x0C;
const P_CONN_LEN: u32 = 0x0E;
const P_IN_AMP: u32 = 0x0D;
const P_OUT_AMP: u32 = 0x12;
// Widget types (bits 23:20 of the audio widget capabilities).
const W_OUTPUT: u32 = 0;
const W_MIXER: u32 = 2;
const W_SELECTOR: u32 = 3;
const W_PIN: u32 = 4;

const CORB_ENTRIES: usize = 256;
const ALC269: u32 = 0x10ec_0269;

/// The output path found in a codec.
#[derive(Clone, Copy)]
struct Path {
    codec: u32,
    afg: u32,
    dac: u32,
    pin: u32,
    rank: u32,
}

struct Hda {
    regs: u64,
    /// First output stream descriptor's register offset.
    out_sd: u64,
    corb: u64,
    rirb: u64,
    corb_wp: u16,
    rirb_rp: u16,
    hdmi: hdmi::Mirror,
    /// The codecs that answered, one bit each.
    present: u16,
    path: Option<Path>,
    codec_id: u32,
    /// The running output ring the sound service writes to.
    ring: Option<Ring>,
    start_error: Option<Errno>,
    /// Read once during setup. Reading /proc must not issue codec commands.
    route: String,
    /// One line for the log and /proc: what was found.
    desc: String,
}

static HDA: Mutex<Option<Hda>> = Mutex::new(None);

/// One period: 10 ms of 48 kHz 16-bit stereo (1920 bytes, a multiple of
/// the 128 bytes a descriptor's buffer is aligned to).
pub const PERIOD: u64 = RATE as u64 / 100 * 4;
/// The ring: 8 periods (80 ms), one descriptor each.
const PERIODS: u64 = 8;
const RING: u64 = PERIOD * PERIODS;
/// How far ahead of the card the service may write: 4 periods (40 ms), the
/// most sound that is queued in the kernel (the latency it adds).
pub const LEAD: u64 = PERIOD * 4;

/// The output ring: the card reads it round and round; `written` and
/// `played` count bytes since the ring started.
struct Ring {
    phys: u64,
    written: u64,
    played: u64,
    last_lpib: u64,
    underruns: u64,
    active_frames: u64,
}

fn rd8(r: u64, o: u64) -> u8 {
    // SAFETY: inside the mapped controller register window.
    unsafe { ((r + o) as *const u8).read_volatile() }
}
fn rd16(r: u64, o: u64) -> u16 {
    // SAFETY: as above.
    unsafe { ((r + o) as *const u16).read_volatile() }
}
fn rd32(r: u64, o: u64) -> u32 {
    // SAFETY: as above.
    unsafe { ((r + o) as *const u32).read_volatile() }
}
fn wr8(r: u64, o: u64, v: u8) {
    // SAFETY: as above.
    unsafe { ((r + o) as *mut u8).write_volatile(v) }
}
fn wr16(r: u64, o: u64, v: u16) {
    // SAFETY: as above.
    unsafe { ((r + o) as *mut u16).write_volatile(v) }
}
fn wr32(r: u64, o: u64, v: u32) {
    // SAFETY: as above.
    unsafe { ((r + o) as *mut u32).write_volatile(v) }
}

/// Spin (bounded, by the clock) until `f` is true.
fn wait_us(us: u64, mut f: impl FnMut() -> bool) -> KResult<()> {
    let end = crate::time::now_us() + us;
    loop {
        if f() {
            return Ok(());
        }
        if crate::time::now_us() > end {
            return Err(Errno::Io);
        }
        core::hint::spin_loop();
    }
}

fn delay_us(us: u64) {
    let _ = wait_us(us, || false);
}

impl Hda {
    fn init(dev: &pci::Device) -> KResult<Hda> {
        pci::enable_mmio(dev);
        let bar = pci::mem_bar(dev, 0).ok_or(Errno::Inval)?;
        let regs = map_mmio(bar, 0x4000);
        let gcap = rd16(regs, GCAP);
        let iss = ((gcap >> 8) & 0xF) as u64;
        let oss = ((gcap >> 12) & 0xF) as u64;
        if oss == 0 {
            return Err(Errno::NoDev);
        }
        // Reset: CRST low, then high; codecs announce themselves in
        // STATESTS within 521 us of leaving reset (spec 4.3).
        wr32(regs, GCTL, rd32(regs, GCTL) & !1);
        wait_us(100_000, || rd32(regs, GCTL) & 1 == 0)?;
        delay_us(100);
        wr32(regs, GCTL, rd32(regs, GCTL) | 1);
        wait_us(100_000, || rd32(regs, GCTL) & 1 == 1)?;
        delay_us(1000);
        wr32(regs, INTCTL, 0); // polled
        // Panther Point HDA uses cached system RAM for descriptors and PCM.
        // DEVC.NoSnoop is independent of the RUN bit and LPIB progress.
        let mut info = String::new();
        if (dev.vendor, dev.device) == (0x8086, 0x1e20) {
            const NO_SNOOP: u16 = 1 << 11;
            let ctl = pci::read32(dev, 0x78) as u16;
            if ctl != 0xffff && ctl & NO_SNOOP != 0 {
                pci::write16(dev, 0x78, ctl & !NO_SNOOP);
            }
            let after = pci::read32(dev, 0x78) as u16;
            let ss = pci::read32(dev, 0x2c);
            info = alloc::format!(
                "\nPCH: subsystem {:04x}:{:04x}, DEVC {ctl:04x}->{after:04x}",
                ss & 0xffff,
                ss >> 16
            );
        }
        let headphones = crate::boot::cmdline_value(crate::boot::cmdline(), "audio-output")
            == Some("headphones");
        let mut h = Hda {
            regs,
            out_sd: 0x80 + iss * 0x20,
            corb: 0,
            rirb: 0,
            corb_wp: 0,
            rirb_rp: 0,
            hdmi: hdmi::Mirror::default(),
            present: 0,
            path: None,
            codec_id: 0,
            ring: None,
            start_error: None,
            route: String::new(),
            desc: String::new(),
        };
        h.rings()?;
        let codecs = rd16(regs, STATESTS) & 0x7FFF;
        wr16(regs, STATESTS, codecs); // clear
        h.present = codecs;
        let mut found = Vec::new();
        for c in 0..15u32 {
            if codecs & (1 << c) == 0 {
                continue;
            }
            let Ok(id) = h.cmd(c, 0, GET_PARAM, P_VENDOR) else {
                continue;
            };
            if hdmi::supported_codec(id) {
                h.hdmi.codec = Some(c);
                h.hdmi.cml = id == 0x8086_280b;
            }
            found.push(alloc::format!("{}:{:04x}:{:04x}", c, id >> 16, id & 0xFFFF));
            // Prefer the internal speaker even if an HDMI codec answered first.
            if h.path.is_none_or(|p| p.rank != 0)
                && let Some(candidate) = h.find_path(c, headphones)
                && h.path.is_none_or(|p| candidate.rank < p.rank)
            {
                h.path = Some(candidate);
                h.codec_id = id;
            }
        }
        h.desc = alloc::format!(
            "controller {:04x}:{:04x}, codecs [{}], {}",
            dev.vendor,
            dev.device,
            found.join(" "),
            match h.path {
                Some(p) => alloc::format!(
                    "output: codec {} converter {} -> pin {} ({})",
                    p.codec,
                    p.dac,
                    p.pin,
                    ["speaker", "line out", "headphones", "other"][p.rank as usize]
                ),
                None if headphones => String::from("no headphone output path"),
                None => String::from("no output path"),
            }
        );
        h.desc.push_str(&info);
        Ok(h)
    }

    /// Set up the CORB (commands) and RIRB (responses), 256 entries each.
    fn rings(&mut self) -> KResult<()> {
        let r = self.regs;
        // Stop both DMA engines first.
        wr8(r, CORBCTL, 0);
        wr8(r, RIRBCTL, 0);
        wait_us(10_000, || {
            rd8(r, CORBCTL) & 2 == 0 && rd8(r, RIRBCTL) & 2 == 0
        })?;
        let page = pmm::alloc_zeroed().ok_or(Errno::NoMem)?;
        // CORB: 256 x 4 bytes = 1 KiB; RIRB: 256 x 8 bytes = 2 KiB.
        let (corb, rirb) = (page, page + 1024);
        self.corb = phys_to_virt(corb);
        self.rirb = phys_to_virt(rirb);
        // 256 entries if the controller offers that size (bit 6 of the
        // capability nibble), which every controller seen so far does.
        if rd8(r, CORBSIZE) & 0x40 == 0 || rd8(r, RIRBSIZE) & 0x40 == 0 {
            return Err(Errno::NoDev);
        }
        wr8(r, CORBSIZE, (rd8(r, CORBSIZE) & !3) | 2);
        wr8(r, RIRBSIZE, (rd8(r, RIRBSIZE) & !3) | 2);
        wr32(r, CORBLBASE, corb as u32);
        wr32(r, CORBUBASE, (corb >> 32) as u32);
        wr32(r, RIRBLBASE, rirb as u32);
        wr32(r, RIRBUBASE, (rirb >> 32) as u32);
        // Reset the CORB read pointer: set bit 15, see it set, clear it,
        // see it clear (spec 3.3.21). Some controllers never show the bit
        // set; then waiting for it to read back 0 is enough.
        wr16(r, CORBRP, 1 << 15);
        let _ = wait_us(10_000, || rd16(r, CORBRP) & (1 << 15) != 0);
        wr16(r, CORBRP, 0);
        wait_us(10_000, || rd16(r, CORBRP) & (1 << 15) == 0)?;
        wr16(r, CORBWP, 0);
        wr16(r, RIRBWP, 1 << 15); // reset the RIRB write pointer
        wr16(r, RINTCNT, 1);
        self.corb_wp = 0;
        self.rirb_rp = 0;
        wr8(r, CORBCTL, 2);
        wr8(r, RIRBCTL, 3); // DMA on, response-count flag on (INTCTL keeps it from interrupting)
        wait_us(10_000, || {
            rd8(r, CORBCTL) & 2 != 0 && rd8(r, RIRBCTL) & 2 != 0
        })?;
        Ok(())
    }

    /// Send one verb and wait for its response. `verb` is a 12-bit verb
    /// with an 8-bit payload, or (if < 0x10) a 4-bit verb with a 16-bit one.
    fn cmd(&mut self, codec: u32, nid: u32, verb: u32, payload: u32) -> KResult<u32> {
        let r = self.regs;
        let body = if verb < 0x10 {
            (verb << 16) | (payload & 0xFFFF)
        } else {
            (verb << 8) | (payload & 0xFF)
        };
        let word = (codec << 28) | ((nid & 0x7F) << 20) | body;
        let wp = (self.corb_wp + 1) % CORB_ENTRIES as u16;
        // SAFETY: the CORB page is ours; one command is in flight at a time.
        unsafe { ((self.corb + wp as u64 * 4) as *mut u32).write_volatile(word) };
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        self.corb_wp = wp;
        wr16(r, CORBWP, wp);
        let want = (self.rirb_rp + 1) % CORB_ENTRIES as u16;
        wait_us(50_000, || rd16(r, RIRBWP) & 0xFF == want)?;
        self.rirb_rp = want;
        wr8(r, RIRBSTS, 0x5); // clear response interrupt / overrun
        // SAFETY: the controller wrote this RIRB entry (8 bytes).
        let (resp, ext) = unsafe {
            let e = (self.rirb + want as u64 * 8) as *const u32;
            (e.read_volatile(), e.add(1).read_volatile())
        };
        if ext & (1 << 4) != 0 {
            return Err(Errno::Io); // unsolicited response: not expected (polled, none enabled)
        }
        Ok(resp)
    }

    fn param(&mut self, codec: u32, nid: u32, p: u32) -> u32 {
        self.cmd(codec, nid, GET_PARAM, p).unwrap_or(0)
    }

    /// Node ids connected to `nid`'s input (short-form list only).
    fn connections(&mut self, codec: u32, nid: u32) -> Vec<u32> {
        let len = self.param(codec, nid, P_CONN_LEN);
        if len & 0x80 != 0 {
            return Vec::new(); // long form: not on the codecs we target
        }
        let n = len & 0x7F;
        let mut out = Vec::new();
        let mut i = 0;
        while i < n {
            let v = self.cmd(codec, nid, GET_CONN_LIST, i).unwrap_or(0);
            for k in 0..4 {
                if i + k < n {
                    out.push((v >> (8 * k)) & 0x7F);
                }
            }
            i += 4;
        }
        out
    }

    fn widget_type(&mut self, codec: u32, nid: u32) -> u32 {
        (self.param(codec, nid, P_WIDGET_CAPS) >> 20) & 0xF
    }

    /// From `nid` back to an output converter, through mixers and
    /// selectors; returns the converter and sets each selector on the way.
    fn find_dac(&mut self, codec: u32, nid: u32, depth: u32) -> Option<u32> {
        if depth > 5 {
            return None;
        }
        for c in self.connections(codec, nid) {
            if c == 0 {
                continue;
            }
            let Ok(caps) = self.cmd(codec, c, GET_PARAM, P_WIDGET_CAPS) else {
                continue;
            };
            match (caps >> 20) & 0xf {
                W_OUTPUT => return Some(c),
                W_MIXER | W_SELECTOR => {
                    if let Some(d) = self.find_dac(codec, c, depth + 1) {
                        return Some(d);
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// The first usable output pin of the codec's audio function group,
    /// preferring speaker, then line out, then headphones (by the pin's
    /// default configuration, spec 7.3.3.31).
    fn find_path(&mut self, codec: u32, headphones: bool) -> Option<Path> {
        let root = self.param(codec, 0, P_NODES);
        let (start, count) = ((root >> 16) & 0xFF, root & 0xFF);
        let afg = (start..start + count).find(|&n| self.param(codec, n, P_FG_TYPE) & 0xFF == 1)?;
        self.power_up(codec, afg).ok()?;
        let nodes = self.param(codec, afg, P_NODES);
        let (ws, wc) = ((nodes >> 16) & 0xFF, nodes & 0xFF);
        let mut best: Option<Path> = None;
        for nid in ws..ws + wc {
            if self.widget_type(codec, nid) != W_PIN {
                continue;
            }
            if self.param(codec, nid, P_PIN_CAPS) & (1 << 4) == 0 {
                continue; // not output capable
            }
            let Ok(cfg) = self.cmd(codec, nid, GET_CONFIG_DEFAULT, 0) else {
                continue;
            };
            if cfg >> 30 == 1 {
                continue; // port connectivity: nothing attached
            }
            let rank = match (cfg >> 20) & 0xF {
                1 => 0, // speaker
                0 => 1, // line out
                2 => 2, // headphones
                _ => 3,
            };
            // An explicit headphone diagnostic must not silently fall back
            // to the speaker or to a digital output.
            if headphones && rank != 2 {
                continue;
            }
            if best.is_some_and(|p| p.rank <= rank) {
                continue;
            }
            if let Some(dac) = self.find_dac(codec, nid, 0) {
                best = Some(Path {
                    codec,
                    afg,
                    dac,
                    pin: nid,
                    rank,
                });
            }
        }
        best
    }

    // HDA power state control: a successful Set Power verb is not a D0 acknowledgement.
    // Wait for the actual state before programming the route and amplifiers.
    fn power_up(&mut self, codec: u32, nid: u32) -> KResult<()> {
        self.cmd(codec, nid, SET_POWER, 0)?;
        let deadline = crate::time::now_us() + 100_000;
        loop {
            let state = self.cmd(codec, nid, GET_POWER, 0)?;
            if state & 0x100 != 0 {
                return Err(Errno::Io);
            }
            if state & 0xff == 0 {
                return Ok(());
            }
            if crate::time::now_us() >= deadline {
                crate::kprintln!(
                    "[hda] codec {} node {} D0 timeout ({:#x})",
                    codec,
                    nid,
                    state
                );
                return Err(Errno::TimedOut);
            }
            delay_us(200);
        }
    }

    /// The widgets from `nid` back to `dac`, each with the index of the
    /// connection taken towards the converter (the pin first).
    fn trace(&mut self, codec: u32, nid: u32, dac: u32, depth: u32) -> Option<Vec<(u32, u32)>> {
        if depth > 5 {
            return None;
        }
        for (i, c) in self.connections(codec, nid).into_iter().enumerate() {
            if c == dac {
                return Some(alloc::vec![(nid, i as u32)]);
            }
            if matches!(self.widget_type(codec, c), W_MIXER | W_SELECTOR)
                && let Some(mut rest) = self.trace(codec, c, dac, depth + 1)
            {
                rest.insert(0, (nid, i as u32));
                return Some(rest);
            }
        }
        None
    }

    /// The 0 dB step of a widget's input or output amplifier (its own amp
    /// capabilities if widget caps bit 3, else the function group's).
    fn amp_gain(&mut self, c: u32, afg: u32, nid: u32, wcaps: u32, input: bool) -> u32 {
        let p = if input { P_IN_AMP } else { P_OUT_AMP };
        let caps = if wcaps & (1 << 3) != 0 {
            self.param(c, nid, p)
        } else {
            self.param(c, afg, p)
        };
        caps & 0x7F
    }

    // The ALC269 family shares a PCI codec ID. Only VB uses coefficient
    // 4 bit 11 as the output power gate. Never apply it to VA/VC/VD.
    fn alc269_output(&mut self, c: u32) -> KResult<String> {
        const NODE: u32 = 0x20;
        const INDEX: u32 = 5;
        const READ: u32 = 0xc;
        const WRITE: u32 = 4;
        const POWER: u32 = 1 << 11;
        self.cmd(c, NODE, INDEX, 0)?;
        let rev = self.cmd(c, NODE, READ, 0)?;
        let mut note = alloc::format!("\nALC269: coef0 {rev:04x}");
        if rev <= 0xffff && rev & 0xf0 == 0x10 {
            self.cmd(c, NODE, INDEX, 4)?;
            let old = self.cmd(c, NODE, READ, 0)?;
            if old >= 0xffff {
                return Err(Errno::Io);
            }
            if old & POWER == 0 {
                self.cmd(c, NODE, INDEX, 4)?;
                self.cmd(c, NODE, WRITE, old | POWER)?;
            }
            self.cmd(c, NODE, INDEX, 4)?;
            let new = self.cmd(c, NODE, READ, 0)?;
            note.push_str(&alloc::format!(", VB coef4 {old:04x}->{new:04x}"));
        }
        Ok(note)
    }

    /// Power the path, unmute it at 0 dB, select the connection leading to
    /// the DAC on every node, enable the pin. Real codecs put a mixer
    /// between converter and pin (Realtek ALC269: DAC 0x02 -> mixer 0x0C ->
    /// speaker pin 0x14) whose inputs start muted: every node on the way
    /// is opened, its output amp and the input amp it takes the DAC on.
    fn open_path(&mut self, p: Path) -> KResult<()> {
        self.route.clear();
        let c = p.codec;
        self.power_up(c, p.afg)?;
        let hops = self.trace(c, p.pin, p.dac, 0).ok_or(Errno::NoDev)?;
        let mut codec_note = String::new();
        if self.codec_id == ALC269 && matches!(p.rank, 0 | 2) {
            codec_note = self
                .alc269_output(c)
                .unwrap_or_else(|_| String::from("\nALC269: coefficient unavailable"));
        }
        let wcaps = self.cmd(c, p.dac, GET_PARAM, P_WIDGET_CAPS)?;
        if wcaps & (1 << 10) != 0 {
            self.power_up(c, p.dac)?;
        }
        if wcaps & (1 << 2) != 0 {
            let g = self.amp_gain(c, p.afg, p.dac, wcaps, false);
            self.cmd(c, p.dac, SET_AMP, 0xB000 | g)?; // output, L+R, unmuted
        }
        for &(nid, idx) in &hops {
            let wcaps = self.cmd(c, nid, GET_PARAM, P_WIDGET_CAPS)?;
            if wcaps & (1 << 10) != 0 {
                self.power_up(c, nid)?;
            }
            if wcaps & (1 << 2) != 0 {
                let g = self.amp_gain(c, p.afg, nid, wcaps, false);
                self.cmd(c, nid, SET_AMP, 0xB000 | g)?;
            }
            if wcaps & (1 << 1) != 0 {
                // Input amp: L+R, the connection index, unmuted.
                let g = self.amp_gain(c, p.afg, nid, wcaps, true);
                self.cmd(c, nid, SET_AMP, 0x7000 | (idx << 8) | g)?;
            }
            if self.widget_type(c, nid) != W_MIXER {
                self.cmd(c, nid, SET_CONN_SELECT, idx)?;
            }
        }
        let caps = self.cmd(c, p.pin, GET_PARAM, P_PIN_CAPS)?;
        // A speaker pin can also advertise a low-impedance headphone driver.
        // Enable that extra stage only on an actual headphone route.
        let hp = if p.rank == 2 && caps & (1 << 3) != 0 {
            0x80
        } else {
            0
        };
        self.cmd(c, p.pin, SET_PIN_CTL, 0x40 | hp)?;
        if caps & (1 << 16) != 0 {
            // Preserve balanced mode and left/right swap when enabling the amp.
            let old = self.cmd(c, p.pin, GET_EAPD, 0)?;
            self.cmd(c, p.pin, SET_EAPD, (old & 5) | 2)?;
        }
        self.cmd(c, p.dac, SET_FORMAT, FMT_48K_16_STEREO as u32)?;
        // Keep the local DAC detached if playback starts after HDMI selection.
        let tag = if self.hdmi.exclusive {
            0
        } else {
            STREAM_TAG << 4
        };
        self.cmd(c, p.dac, SET_STREAM, tag)?;
        // A successful command submission doesn't show whether the codec
        // latched the controls. Diagnostic readback must never veto playback.
        self.route = self
            .route_snapshot(p, caps, &hops)
            .unwrap_or_else(|_| String::from("Codec readback unavailable"));
        self.route.push_str(&codec_note);
        Ok(())
    }

    fn route_snapshot(&mut self, p: Path, caps: u32, hops: &[(u32, u32)]) -> KResult<String> {
        use core::fmt::Write;
        let c = p.codec;
        let stream = self.cmd(c, p.dac, GET_STREAM, 0)?;
        let pin = self.cmd(c, p.pin, GET_PIN_CTL, 0)?;
        let mut report = alloc::format!("Codec setup: stream {stream:#04x}, pin ctl {pin:#04x}");
        let fmt = self.cmd(c, p.dac, GET_FORMAT, 0)?;
        let _ = write!(report, ", format {fmt:#06x}");
        if caps & (1 << 16) != 0 {
            let eapd = self.cmd(c, p.pin, GET_EAPD, 0)?;
            let _ = write!(report, ", EAPD {eapd:#04x}");
        }
        for &(nid, idx) in hops.iter().chain(core::iter::once(&(p.dac, 0))) {
            let wc = self.cmd(c, nid, GET_PARAM, P_WIDGET_CAPS)?;
            for (bit, name, arg) in [(2, "out", 0x8000), (1, "in", idx)] {
                if wc & (1 << bit) == 0 || (bit == 1 && nid == p.dac) {
                    continue;
                }
                // GET uses the low nibble for input index, unlike SET.
                let left = self.cmd(c, nid, GET_AMP, arg | 0x2000)?;
                let right = self.cmd(c, nid, GET_AMP, arg)?;
                let _ = write!(report, "  {nid}:{name}={left:02x}/{right:02x}");
            }
        }
        Ok(report)
    }

    /// Fill the descriptor list at `bdl` with `entries` (address, length),
    /// reset the output stream, program it and set it running.
    /// Start the stream whose registers are at `sd`, with the tag `tag`.
    fn run_stream(&mut self, sd: u64, tag: u32, bdl: u64, entries: &[(u64, u64)]) -> KResult<()> {
        let r = self.regs;
        let total: u64 = entries.iter().map(|e| e.1).sum();
        // SAFETY: `bdl` is a page of ours, reachable through the HHDM.
        unsafe {
            core::ptr::write_bytes(phys_to_virt(bdl) as *mut u8, 0, PAGE_SIZE as usize);
            let e = phys_to_virt(bdl) as *mut u32;
            for (i, (a, len)) in entries.iter().enumerate() {
                let d = e.add(i * 4);
                d.write_volatile(*a as u32);
                d.add(1).write_volatile((*a >> 32) as u32);
                d.add(2).write_volatile(*len as u32);
                d.add(3).write_volatile(0);
            }
        }
        // Stream reset (spec 3.3.35): SRST on, seen on, off, seen off.
        wr8(r, sd + SD_CTL, 1);
        wait_us(10_000, || rd8(r, sd + SD_CTL) & 1 == 1)?;
        wr8(r, sd + SD_CTL, 0);
        wait_us(10_000, || rd8(r, sd + SD_CTL) & 1 == 0)?;
        wr32(r, sd + SD_BDPL, bdl as u32);
        wr32(r, sd + SD_BDPU, (bdl >> 32) as u32);
        wr32(r, sd + SD_CBL, total as u32);
        wr16(r, sd + SD_LVI, entries.len() as u16 - 1);
        wr16(r, sd + SD_FMT, FMT_48K_16_STEREO);
        wr8(r, sd + SD_STS, 0x1C); // clear status bits
        // Stream tag in bits 23:20, then RUN; whole-register writes. The
        // status byte above it is write-1-to-clear, so its zeros change
        // nothing.
        wr32(r, sd + SD_CTL, tag << 20);
        wr32(r, sd + SD_CTL, (tag << 20) | 2);
        Ok(())
    }

    fn stop_stream(&mut self, sd: u64, tag: u32) {
        let r = self.regs;
        wr32(r, sd + SD_CTL, tag << 20);
        let _ = wait_us(10_000, || rd8(r, sd + SD_CTL) & 2 == 0);
    }

    /// Play `pcm` (interleaved 16-bit stereo, 48 kHz) once, waiting for it.
    fn play(&mut self, pcm: &[i16]) -> KResult<()> {
        let p = self.path.ok_or(Errno::NoDev)?;
        self.open_path(p)?;
        let r = self.regs;
        let sd = self.out_sd;
        let bytes = pcm.len() as u64 * 2;
        let pages = bytes.div_ceil(PAGE_SIZE);
        let buf = pmm::alloc_contiguous(pages + 1).ok_or(Errno::NoMem)?;
        let bdl = buf + pages * PAGE_SIZE;
        // SAFETY: freshly allocated, contiguous, reachable through the HHDM.
        unsafe {
            let dst = phys_to_virt(buf) as *mut i16;
            core::ptr::copy_nonoverlapping(pcm.as_ptr(), dst, pcm.len());
        }
        // Two descriptors (the minimum), each half of the buffer.
        let half = (bytes / 2) & !127;
        self.run_stream(
            sd,
            STREAM_TAG,
            bdl,
            &[(buf, half), (buf + half, bytes - half)],
        )?;
        let ms = bytes * 1000 / (RATE as u64 * CHANNELS as u64 * 2);
        let start = crate::time::now_us();
        // Sleep may return early (a wakeup): wait by the clock.
        while crate::time::now_us() - start < ms * 1000 {
            crate::time::sleep_ms(10);
        }
        let pos = rd32(r, sd + SD_LPIB);
        self.stop_stream(sd, STREAM_TAG);
        for i in 0..=pages {
            pmm::free_frame(buf + i * PAGE_SIZE);
        }
        crate::kprintln!(
            "[hda] played {} ms (position {} of {} bytes after {} ms)",
            ms,
            pos,
            bytes,
            (crate::time::now_us() - start) / 1000
        );
        Ok(())
    }
}

/// Find the first HDA controller (PCI class 04, subclass 03) and set it up.
/// Silent: nothing is played.
pub fn probe(devs: &[pci::Device]) {
    let Some(d) = devs.iter().find(|d| d.class == 0x04 && d.subclass == 0x03) else {
        return;
    };
    match Hda::init(d) {
        Ok(h) => {
            crate::kprintln!("[hda] {}", h.desc);
            *HDA.lock() = Some(h);
        }
        Err(e) => crate::kprintln!(
            "[hda] {:04x}:{:04x} at {:02x}:{:02x}: init failed {:?}",
            d.vendor,
            d.device,
            d.bus,
            d.dev,
            e
        ),
    }
}

impl Hda {
    /// Start the ring (silence) on the output path.
    fn start_ring(&mut self) -> KResult<()> {
        let p = self.path.ok_or(Errno::NoDev)?;
        self.open_path(p)?;
        let pages = RING.div_ceil(PAGE_SIZE);
        let phys = pmm::alloc_contiguous(pages + 1).ok_or(Errno::NoMem)?;
        // SAFETY: freshly allocated, contiguous, reachable through the HHDM.
        unsafe { core::ptr::write_bytes(phys_to_virt(phys) as *mut u8, 0, RING as usize) };
        let bdl = phys + pages * PAGE_SIZE;
        let entries: Vec<(u64, u64)> = (0..PERIODS).map(|i| (phys + i * PERIOD, PERIOD)).collect();
        self.run_stream(self.out_sd, STREAM_TAG, bdl, &entries)?;
        self.ring = Some(Ring {
            phys,
            written: 0,
            played: 0,
            last_lpib: 0,
            underruns: 0,
            active_frames: 0,
        });
        Ok(())
    }

    /// Count what the card has read since last time (LPIB goes round the
    /// ring; called at least once a ring, 80 ms, while sound is written).
    /// Played bytes are cleared, so a service that stops writing leaves
    /// silence, not its last 80 ms going round.
    fn advance(&mut self) {
        let lpib = rd32(self.regs, self.out_sd + SD_LPIB) as u64 % RING;
        let Some(r) = self.ring.as_mut() else {
            return;
        };
        let delta = (lpib + RING - r.last_lpib) % RING;
        let base = phys_to_virt(r.phys) as *mut u8;
        let from = r.played % RING;
        // SAFETY: inside the ring, which is ours.
        unsafe {
            if from + delta <= RING {
                core::ptr::write_bytes(base.add(from as usize), 0, delta as usize);
            } else {
                core::ptr::write_bytes(base.add(from as usize), 0, (RING - from) as usize);
                core::ptr::write_bytes(base, 0, (from + delta - RING) as usize);
            }
        }
        r.played += delta;
        r.last_lpib = lpib;
        if r.written < r.played {
            // The writer fell behind: what it writes next plays next.
            r.underruns += 1;
            r.written = r.played;
        }
    }
}

/// Is there a sound card the kernel drives, with an output?
pub fn present() -> bool {
    HDA.lock().as_ref().is_some_and(|h| h.path.is_some())
}

/// The sound service's write (`AUDIO_WRITE`): 48 kHz 16-bit stereo. Waits
/// while 40 ms are already queued ahead of the card; returns how many bytes
/// were taken (whole frames).
pub fn write(data: &[u8]) -> KResult<usize> {
    let data = &data[..data.len() & !3];
    let deadline = crate::time::now_us() + 500_000;
    loop {
        {
            let mut g = HDA.lock();
            let h = g.as_mut().ok_or(Errno::NoDev)?;
            if h.ring.is_none() {
                let result = h.start_ring();
                h.start_error = result.err();
                result?;
            }
            h.advance();
            let r = h.ring.as_mut().ok_or(Errno::NoDev)?;
            let room = LEAD.saturating_sub(r.written - r.played);
            if room >= 4 || data.is_empty() {
                let n = (data.len() as u64).min(room) as usize & !3;
                let base = phys_to_virt(r.phys) as *mut u8;
                let at = (r.written % RING) as usize;
                let first = n.min(RING as usize - at);
                // SAFETY: inside the ring; LEAD < RING keeps it clear of
                // the part the card has not read yet.
                unsafe {
                    core::ptr::copy_nonoverlapping(data.as_ptr(), base.add(at), first);
                    core::ptr::copy_nonoverlapping(data[first..].as_ptr(), base, n - first);
                }
                r.active_frames += data[..n]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .filter(|frame| **frame != [0; 4])
                    .count() as u64;
                r.written += n as u64;
                return Ok(n);
            }
        }
        if crate::time::now_us() > deadline {
            return Err(Errno::Again); // the card is not reading
        }
        crate::time::sleep_ms(2);
    }
}

/// The sound service ended: stop the ring (silence until it starts again)
/// and the microphone.
pub fn service_exited() {
    capture::stop();
    if let Some(h) = HDA.lock().as_mut()
        && let Some(r) = h.ring.take()
    {
        h.stop_stream(h.out_sd, STREAM_TAG);
        for i in 0..=RING.div_ceil(PAGE_SIZE) {
            pmm::free_frame(r.phys + i * PAGE_SIZE);
        }
    }
}

/// What was found, for /proc and the report (empty without a controller).
pub fn describe() -> String {
    let g = HDA.lock();
    let Some(h) = g.as_ref() else {
        return String::new();
    };
    let mut report = match &h.ring {
        Some(r) => alloc::format!(
            "{}\nstream: running, 48000 Hz 16 bit stereo, {} ms queued at most, {} ms played, {} underruns\nPCM: {} non-silent frames, DMA position {} bytes, status {:#04x}\n{}",
            h.desc,
            LEAD * 10 / PERIOD,
            r.played * 10 / PERIOD,
            r.underruns,
            r.active_frames,
            rd32(h.regs, h.out_sd + SD_LPIB),
            rd8(h.regs, h.out_sd + SD_STS),
            h.route
        ),
        None => match h.start_error {
            Some(e) => alloc::format!("{}\nstream: stopped (start failed: {:?})", h.desc, e),
            None => alloc::format!("{}\nstream: stopped", h.desc),
        },
    };
    report.push_str(&capture::describe());
    report.push_str(&h.hdmi.summary());
    if !h.hdmi.status.is_empty() {
        report.push_str("\nHDMI: ");
        report.push_str(&h.hdmi.status);
    }
    report
}

/// sin(x) for x in [-pi, pi] (Taylor series to x^11, error < 1e-5).
fn sin(x: f32) -> f32 {
    let x2 = x * x;
    let mut term = x;
    let mut sum = x;
    for n in 1..6 {
        term = -term * x2 / ((2 * n) as f32 * (2 * n + 1) as f32);
        sum += term;
    }
    sum
}

/// `audio-test` on the command line: a 440 Hz tone, one second, at a
/// quarter of full scale (not loud), on the found output.
pub fn test_tone() {
    let mut pcm = Vec::with_capacity(RATE as usize * 2);
    for i in 0..RATE {
        // Phase in [-pi, pi]: 440 whole periods per second.
        let ph = ((i * 440) % RATE) as f32 / RATE as f32;
        let x = (ph * 2.0 - 1.0) * core::f32::consts::PI;
        let s = (-sin(x) * 8192.0) as i16;
        pcm.push(s);
        pcm.push(s);
    }
    let mut g = HDA.lock();
    match g.as_mut() {
        Some(h) => match h.play(&pcm) {
            Ok(()) => crate::kprintln!("[hda] test tone done"),
            Err(e) => crate::kprintln!("[hda] test tone failed {:?}", e),
        },
        None => crate::kprintln!("[hda] test tone: no controller"),
    }
}
