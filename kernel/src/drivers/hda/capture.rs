// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The microphone: one capture stream, 48 kHz 16-bit stereo.
//!
//! Only the sound service reads it (`MIC`), and only for one program at a
//! time, which the person has allowed: the program asks (`ask`), the kernel's
//! consent sheet shows its name, and a yes holds until that program ends.
//! The stream runs only between `start` and `stop`; it also stops when that
//! program or the service ends. What runs is told by the kernel
//! (/proc/sefar-audio), so the desktop's sign does not depend on the program
//! that records.
//!
//! Written from the Intel High Definition Audio specification 1.0a.

use super::*;
use crate::process::Process;

/// The stream tag of the input (the output has `STREAM_TAG`).
const TAG: u32 = 2;
const W_INPUT: u32 = 1;
const GET_PIN_SENSE: u32 = 0xF09;
/// The sound held back: what the card has counted may still be on its way
/// to memory (1 ms).
const HOLD: u64 = PERIOD / 10;

#[derive(Clone, Copy)]
struct Mic {
    codec: u32,
    afg: u32,
    adc: u32,
    pin: u32,
    /// 0 a built-in microphone, 1 a microphone socket, 2 a line input.
    rank: u32,
}

struct Running {
    phys: u64,
    /// Bytes the card has written, and those given to the service.
    captured: u64,
    read: u64,
    last_lpib: u64,
    lost: u64,
    pid: u64,
    name: String,
    mic: Mic,
}

struct State {
    mics: Vec<Mic>,
    looked: bool,
    running: Option<Running>,
}

static STATE: Mutex<State> = Mutex::new(State {
    mics: Vec::new(),
    looked: false,
    running: None,
});
/// Programs the person has allowed, by pid (a pid is never used again).
static ALLOWED: Mutex<Vec<u64>> = Mutex::new(Vec::new());

impl Hda {
    /// Every input pin a converter can be reached from, best first.
    fn find_mics(&mut self, codec: u32) -> Vec<Mic> {
        let mut found = Vec::new();
        let root = self.param(codec, 0, P_NODES);
        let (start, count) = ((root >> 16) & 0xFF, root & 0xFF);
        let Some(afg) =
            (start..start + count).find(|&n| self.param(codec, n, P_FG_TYPE) & 0xFF == 1)
        else {
            return found;
        };
        let nodes = self.param(codec, afg, P_NODES);
        let widgets = ((nodes >> 16) & 0xFF)..((nodes >> 16) & 0xFF) + (nodes & 0xFF);
        let adcs: Vec<u32> = widgets
            .clone()
            .filter(|&n| {
                let caps = self.param(codec, n, P_WIDGET_CAPS);
                // An analog input: a digital one (bit 9) is S/PDIF.
                (caps >> 20) & 0xF == W_INPUT && caps & (1 << 9) == 0
            })
            .collect();
        for pin in widgets {
            if self.widget_type(codec, pin) != W_PIN
                || self.param(codec, pin, P_PIN_CAPS) & (1 << 5) == 0
            {
                continue;
            }
            let Ok(cfg) = self.cmd(codec, pin, GET_CONFIG_DEFAULT, 0) else {
                continue;
            };
            let rank = match ((cfg >> 20) & 0xF, cfg >> 30) {
                (_, 1) => continue, // nothing attached
                (0xA, 2 | 3) => 0,
                (0xA, _) => 1,
                (0x8, _) => 2,
                _ => continue,
            };
            let adc = adcs
                .iter()
                .copied()
                .find(|&a| self.trace(codec, a, pin, 0).is_some());
            if let Some(adc) = adc {
                found.push(Mic {
                    codec,
                    afg,
                    adc,
                    pin,
                    rank,
                });
            }
        }
        found.sort_by_key(|m| m.rank);
        found
    }

    /// The microphone to use now: one plugged into a socket, else the
    /// built-in one, else a line input.
    fn pick_mic(&mut self, mics: &[Mic]) -> Option<Mic> {
        for m in mics.iter().filter(|m| m.rank == 1) {
            let senses = self.param(m.codec, m.pin, P_PIN_CAPS) & (1 << 2) != 0;
            if senses
                && self
                    .cmd(m.codec, m.pin, GET_PIN_SENSE, 0)
                    .is_ok_and(|s| s & (1 << 31) != 0)
            {
                return Some(*m);
            }
        }
        mics.first().copied()
    }

    /// The step of an input amplifier that adds `db` decibels.
    fn boost(&mut self, m: &Mic, nid: u32, wcaps: u32, db: u32) -> u32 {
        let from = if wcaps & (1 << 3) != 0 { nid } else { m.afg };
        let caps = self.param(m.codec, from, P_IN_AMP);
        let (zero, last, size) = (caps & 0x7F, (caps >> 8) & 0x7F, ((caps >> 16) & 0x7F) + 1);
        (zero + db * 4 / size).min(last.max(zero))
    }

    fn open_mic(&mut self, m: Mic) -> KResult<()> {
        let c = m.codec;
        self.power_up(c, m.afg)?;
        let hops = self.trace(c, m.adc, m.pin, 0).ok_or(Errno::NoDev)?;
        for &(nid, idx) in &hops {
            let wcaps = self.cmd(c, nid, GET_PARAM, P_WIDGET_CAPS)?;
            if wcaps & (1 << 10) != 0 {
                self.power_up(c, nid)?;
            }
            let mixer = self.widget_type(c, nid) == W_MIXER;
            if wcaps & (1 << 1) != 0 {
                let g = self.amp_gain(c, m.afg, nid, wcaps, true);
                // A mixer hears only this input: the others are muted.
                if mixer {
                    for i in 0..self.connections(c, nid).len() as u32 {
                        self.cmd(c, nid, SET_AMP, 0x7080 | (i << 8))?;
                    }
                }
                self.cmd(c, nid, SET_AMP, 0x7000 | (idx << 8) | g)?;
            }
            if wcaps & (1 << 2) != 0 {
                let g = self.amp_gain(c, m.afg, nid, wcaps, false);
                self.cmd(c, nid, SET_AMP, 0xB000 | g)?;
            }
            if !mixer {
                self.cmd(c, nid, SET_CONN_SELECT, idx)?;
            }
        }
        let wcaps = self.cmd(c, m.pin, GET_PARAM, P_WIDGET_CAPS)?;
        if wcaps & (1 << 10) != 0 {
            self.power_up(c, m.pin)?;
        }
        if wcaps & (1 << 1) != 0 {
            let g = if m.rank == 2 {
                self.amp_gain(c, m.afg, m.pin, wcaps, true)
            } else {
                self.boost(&m, m.pin, wcaps, 20)
            };
            self.cmd(c, m.pin, SET_AMP, 0x7000 | g)?;
        }
        // The voltage an analog microphone needs, if the pin gives one.
        let vref = (self.param(c, m.pin, P_PIN_CAPS) >> 8) & 0xFF;
        let vref = match vref {
            _ if m.rank == 2 => 0,
            v if v & (1 << 4) != 0 => 4, // 80 %
            v if v & (1 << 1) != 0 => 1, // 50 %
            _ => 0,
        };
        self.cmd(c, m.pin, SET_PIN_CTL, 0x20 | vref)?;
        self.cmd(c, m.adc, SET_FORMAT, FMT_48K_16_STEREO as u32)?;
        self.cmd(c, m.adc, SET_STREAM, TAG << 4)?;
        Ok(())
    }

    fn close_mic(&mut self, m: Mic) {
        let _ = self.cmd(m.codec, m.adc, SET_STREAM, 0);
        let _ = self.cmd(m.codec, m.pin, SET_PIN_CTL, 0);
    }
}

/// The first input stream's registers; none when the card has no input.
fn in_sd(h: &Hda) -> Option<u64> {
    (h.out_sd > 0x80).then_some(0x80)
}

fn look(h: &mut Hda, s: &mut State) {
    if s.looked {
        return;
    }
    s.looked = true;
    if in_sd(h).is_none() {
        return;
    }
    for c in 0..15u32 {
        if h.present & (1 << c) != 0 && h.hdmi.codec != Some(c) {
            let mut m = h.find_mics(c);
            s.mics.append(&mut m);
        }
    }
    s.mics.sort_by_key(|m| m.rank);
}

/// Has the card an input?
pub fn exists() -> bool {
    let mut g = HDA.lock();
    let Some(h) = g.as_mut() else { return false };
    let mut s = STATE.lock();
    look(h, &mut s);
    !s.mics.is_empty()
}

/// A program asks the person for the microphone. `why` is the program's own
/// words (the site that wants it). True: allowed until the program ends.
pub fn ask(p: &Process, why: &str) -> KResult<bool> {
    // An agent works without the person watching: it never listens. Nor
    // does a process that was stripped of its rights.
    let (uid, caps) = {
        let s = p.sandbox.lock();
        (s.uid, s.caps)
    };
    if crate::agents::is_agent(uid) || caps == 0 {
        crate::audit::record(p, "microphone: refused (not for this kind of program)");
        return Err(Errno::Perm);
    }
    if !exists() {
        return Err(Errno::NoDev);
    }
    if allowed(p.pid) {
        return Ok(true);
    }
    let text = "Listen to the microphone, until this program is closed?";
    let yes = crate::consent::ask(p, text, why, "")? != crate::consent::REFUSED;
    if yes {
        ALLOWED.lock().push(p.pid);
    }
    Ok(yes)
}

pub fn allowed(pid: u64) -> bool {
    ALLOWED.lock().contains(&pid)
}

/// The sound service starts recording for the program `pid`.
pub fn start(pid: u64) -> KResult<()> {
    let p = crate::process::get(pid).ok_or(Errno::Srch)?;
    if !allowed(pid) {
        return Err(Errno::Perm);
    }
    let mut g = HDA.lock();
    let h = g.as_mut().ok_or(Errno::NoDev)?;
    let mut s = STATE.lock();
    if s.running.is_some() {
        return Err(Errno::Busy);
    }
    look(h, &mut s);
    let sd = in_sd(h).ok_or(Errno::NoDev)?;
    let mic = h.pick_mic(&s.mics).ok_or(Errno::NoDev)?;
    h.open_mic(mic)?;
    let pages = RING.div_ceil(PAGE_SIZE);
    let phys = pmm::alloc_contiguous(pages + 1).ok_or(Errno::NoMem)?;
    // SAFETY: freshly allocated, contiguous, reachable through the HHDM.
    unsafe { core::ptr::write_bytes(phys_to_virt(phys) as *mut u8, 0, RING as usize) };
    let entries: Vec<(u64, u64)> = (0..PERIODS).map(|i| (phys + i * PERIOD, PERIOD)).collect();
    let r = Running {
        phys,
        captured: 0,
        read: 0,
        last_lpib: 0,
        lost: 0,
        pid,
        name: p.name(),
        mic,
    };
    if let Err(e) = h.run_stream(sd, TAG, phys + pages * PAGE_SIZE, &entries) {
        finish(h, r);
        return Err(e);
    }
    crate::audit::record(&p, "microphone: recording");
    s.running = Some(r);
    Ok(())
}

fn finish(h: &mut Hda, r: Running) {
    h.stop_stream(0x80, TAG);
    h.close_mic(r.mic);
    // The sound does not stay in memory that others get.
    for i in 0..=RING.div_ceil(PAGE_SIZE) {
        let f = r.phys + i * PAGE_SIZE;
        // SAFETY: our own page; the card's stream has stopped.
        unsafe { core::ptr::write_bytes(phys_to_virt(f) as *mut u8, 0, PAGE_SIZE as usize) };
        pmm::free_frame(f);
    }
}

pub fn stop() {
    let mut g = HDA.lock();
    let Some(h) = g.as_mut() else { return };
    let r = STATE.lock().running.take();
    if let Some(r) = r {
        finish(h, r);
    }
}

/// What the microphone heard since the last call, at most `most` bytes
/// (whole frames; empty: nothing new yet).
pub fn read(most: usize) -> KResult<Vec<u8>> {
    let g = HDA.lock();
    let h = g.as_ref().ok_or(Errno::NoDev)?;
    let mut s = STATE.lock();
    let r = s.running.as_mut().ok_or(Errno::Inval)?;
    let lpib = rd32(h.regs, 0x80 + SD_LPIB) as u64 % RING;
    r.captured += (lpib + RING - r.last_lpib) % RING;
    r.last_lpib = lpib;
    let ready = r.captured.saturating_sub(HOLD) & !3;
    // Not read for almost the whole ring: the oldest part is overwritten.
    if ready.saturating_sub(r.read) > RING - PERIOD {
        r.lost += ready - r.read - PERIOD;
        r.read = ready - PERIOD;
    }
    let n = (ready.saturating_sub(r.read) as usize).min(most) & !3;
    let mut out = alloc::vec![0u8; n];
    let at = (r.read % RING) as usize;
    let first = n.min(RING as usize - at);
    let base = phys_to_virt(r.phys) as *const u8;
    // SAFETY: inside the ring, which is ours; the card writes elsewhere in
    // it now.
    unsafe {
        core::ptr::copy_nonoverlapping(base.add(at), out.as_mut_ptr(), first);
        core::ptr::copy_nonoverlapping(base, out.as_mut_ptr().add(first), n - first);
    }
    #[cfg(feature = "mic-tone")]
    tone(&mut out, r.read / 4);
    r.read += n as u64;
    Ok(out)
}

/// For tests in QEMU, whose microphone hears nothing: 440 Hz in its place.
#[cfg(feature = "mic-tone")]
fn tone(out: &mut [u8], first: u64) {
    for (i, f) in out.chunks_exact_mut(4).enumerate() {
        // `sin` is right only in [-pi, pi]: the phase within one period.
        let ph = ((first + i as u64) * 440 % RATE as u64) as f32 / RATE as f32;
        let v = (-sin((ph * 2.0 - 1.0) * core::f32::consts::PI) * 8000.0) as i16;
        f[..2].copy_from_slice(&v.to_le_bytes());
        f[2..].copy_from_slice(&v.to_le_bytes());
    }
}

/// A program ended: its leave ends with it, and so does its recording.
pub fn process_exited(pid: u64) {
    {
        let mut a = ALLOWED.lock();
        if a.is_empty() {
            return;
        }
        a.retain(|&x| x != pid);
    }
    if STATE.lock().running.as_ref().is_some_and(|r| r.pid == pid) {
        stop();
    }
}

/// For /proc/sefar-audio: the desktop's sign reads `recording`.
pub(super) fn describe() -> String {
    let s = STATE.lock();
    match (&s.running, s.mics.first()) {
        (Some(r), _) => alloc::format!(
            "\nmicrophone: recording for {} (pid {}), codec {} pin {} converter {}, {} ms, {} ms lost",
            r.name,
            r.pid,
            r.mic.codec,
            r.mic.pin,
            r.mic.adc,
            r.captured * 10 / PERIOD,
            r.lost * 10 / PERIOD
        ),
        (None, Some(m)) => alloc::format!(
            "\nmicrophone: off (codec {} pin {}, {})",
            m.codec,
            m.pin,
            ["built in", "socket", "line in"][m.rank as usize]
        ),
        (None, None) if s.looked => String::from("\nmicrophone: none"),
        (None, None) => String::new(),
    }
}
