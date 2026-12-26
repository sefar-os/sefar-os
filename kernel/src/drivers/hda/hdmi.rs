// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Optional mirror of the existing HDA stream, never retune the analog DAC.
//! Intel 2806 and 280b, including additional 280b pins. Requires an active video link.
use super::*;
mod cml;
mod packet;

pub(super) fn supported_codec(id: u32) -> bool {
    matches!(id, 0x8086_2806 | 0x8086_280b)
}

#[derive(Default)]
pub(super) struct Mirror {
    pub(super) codec: Option<u32>,
    pub(super) cml: bool,
    pub(super) exclusive: bool,
    mode: Mode,
    monitor: cml::Monitor,
    retry: u8,
    seen: bool,
    active: Option<Path>,
    link: Option<cml::Link>,
    pub(super) status: String,
}

#[derive(Clone, Copy, Default, PartialEq)]
#[repr(u64)]
enum Mode {
    #[default]
    Auto = 3,
    Local = 4,
    Hdmi = 5,
    Mirror = 7,
}

impl Mirror {
    pub(super) fn summary(&self) -> String {
        let mode = match self.mode {
            Mode::Auto => "auto",
            Mode::Local => "speakers",
            Mode::Hdmi => "hdmi",
            Mode::Mirror => "mirror",
        };
        let output = if self.exclusive {
            "HDMI"
        } else if self.active.is_some() {
            "mirror"
        } else {
            "local"
        };
        alloc::format!("\nRouting: {mode} -> {output} HPD={:#x}", self.monitor.raw)
    }
}

// Modes 3..5 select a session preference. 6 polls it from the desktop
// once per second, without restarting a healthy stream.
pub fn output(op: u64) -> KResult<u64> {
    let mut g = HDA.lock();
    let h = g.as_mut().ok_or(Errno::NoDev)?;
    let supported = h.hdmi.codec.is_some();
    let previous = h.hdmi.mode;
    let mode = match op {
        3 => Mode::Auto,
        4 => Mode::Local,
        5 => Mode::Hdmi,
        6 => previous,
        _ => return Err(Errno::Inval),
    };
    let explicit = op != 6;
    if explicit {
        h.hdmi.retry = 0;
        h.hdmi.mode = mode;
    }
    if supported && mode != Mode::Mirror {
        let live = if h.hdmi.cml && mode != Mode::Local {
            h.hdmi.monitor.connected()
        } else {
            None
        };
        let active = h.hdmi.active;
        let present = if mode == Mode::Local {
            false
        } else if h.hdmi.cml {
            live.is_some() || (mode == Mode::Hdmi && (explicit || !h.hdmi.seen))
        } else if let Some(p) = active {
            matches!(h.cmd(p.codec,p.pin,0xf09,0),Ok(v) if v!=u32::MAX && v>>30==3)
        } else {
            true
        };
        let changed_pin = matches!((active,live),(Some(p),Some(n)) if p.pin!=n);
        if !present || changed_pin || (explicit && previous == Mode::Mirror) {
            if active.is_some() || h.hdmi.exclusive {
                h.release_output()?;
                h.hdmi.status = String::from("speakers restored");
            }
            h.hdmi.retry = 0;
        }
        if present && h.hdmi.active.is_none() {
            if h.hdmi.retry > 0 {
                h.hdmi.retry -= 1;
            } else {
                h.hdmi.seen = live.is_some();
                // The HP provides no ELD. Basic PCM is permitted only on
                // a verified HDMI pipe, with live HPD or a manual request.
                let basic = h.hdmi.cml && (live.is_some() || mode == Mode::Hdmi);
                if configure(h, basic).is_ok() {
                    if let Err(e) = h.local_stream(false) {
                        h.hdmi.exclusive = true;
                        h.release_output()?;
                        return Err(e);
                    }
                    h.hdmi.exclusive = true;
                    h.hdmi.status = h
                        .hdmi
                        .status
                        .replace("mirror configured", "output configured");
                } else {
                    h.hdmi.retry = 4;
                }
            }
        }
        if live.is_some() {
            h.hdmi.seen = true;
        }
    }
    Ok(mode as u64 | ((h.hdmi.active.is_some() as u64) << 3) | ((supported as u64) << 4))
}
impl Hda {
    fn local_stream(&mut self, on: bool) -> KResult<()> {
        // The analog converter may still be asleep before first playback.
        // open_path will set its stream tag according to exclusive.
        if self.ring.is_none() {
            return Ok(());
        }
        let p = self.path.ok_or(Errno::NoDev)?;
        let tag = if on { STREAM_TAG << 4 } else { 0 };
        self.cmd(p.codec, p.dac, SET_STREAM, tag)?;
        if self.cmd(p.codec, p.dac, GET_STREAM, 0)? & 255 != tag {
            return Err(Errno::Io);
        }
        Ok(())
    }
    fn release_output(&mut self) -> KResult<()> {
        if self.hdmi.exclusive {
            self.local_stream(true)?;
            self.hdmi.exclusive = false;
        }
        self.disconnect()?;
        self.hdmi.link = None;
        Ok(())
    }
}

pub fn select(enable: bool) -> KResult<u64> {
    request(enable, false)
}

pub fn request(enable: bool, basic: bool) -> KResult<u64> {
    let mut g = HDA.lock();
    let h = g.as_mut().ok_or(Errno::NoDev)?;
    h.release_output()?;
    h.hdmi.mode = Mode::Local;
    if !enable {
        h.hdmi.status = String::from("off");
        return Ok(0);
    }
    let pin = configure(h, basic)?;
    h.hdmi.mode = Mode::Mirror;
    Ok(pin)
}

fn configure(h: &mut Hda, basic: bool) -> KResult<u64> {
    h.hdmi.status = String::from("no supported Intel HDMI codec (2806/280b)");
    let c = h.hdmi.codec.ok_or(Errno::NoDev)?;
    if h.path.is_none_or(|p| p.codec == c || p.rank == 3) {
        h.hdmi.status = String::from("no independent analog output to mirror");
        return Err(Errno::NoDev);
    }
    h.hdmi.status = String::from("codec power or enumeration failed");
    let afg = h
        .nodes(c, 0)?
        .find(|&n| h.param(c, n, P_FG_TYPE) & 255 == 1)
        .ok_or(Errno::NoDev)?;
    h.power_up(c, afg)?;
    h.hdmi.status = alloc::format!("codec {c}: no ready HDMI sink");
    // 280b can expose just pin 3 until the extra pin/converter pairs
    // are enabled. Preserve other vendor bits, including the DP mode.
    // Read the node range only after the change. Never touch 2806 here.
    let intel = h.cmd(c, 0, GET_PARAM, P_VENDOR)? == 0x8086_280b;
    if intel {
        const VENDOR_NODE: u32 = 8;
        let old = h.cmd(c, VENDOR_NODE, 0xf81, 0)?;
        let mut now = old;
        if old <= 255 && old & 1 == 0 {
            h.cmd(c, VENDOR_NODE, 0x781, old | 1)?;
            now = h.cmd(c, VENDOR_NODE, 0xf81, 0)?;
        }
        h.hdmi
            .status
            .push_str(&alloc::format!(" pins ctl {old:#x}->{now:#x}"));
    }
    let mut diag = String::new();
    let link = if intel {
        cml::Link::acquire(&mut diag)
    } else {
        None
    };
    h.hdmi.status.push_str(&diag);
    if basic && link.is_none() {
        h.hdmi.status.push_str(" no unique active CML HDMI route");
        return Err(Errno::NoDev);
    }
    let nodes = h.nodes(c, afg)?;
    h.hdmi
        .status
        .push_str(&alloc::format!(" nodes {}..{}", nodes.start, nodes.end - 1));
    'pins: for pin in nodes {
        if link.as_ref().is_some_and(|l| l.pin != pin) {
            continue;
        }
        if h.widget_type(c, pin) != W_PIN || h.param(c, pin, P_PIN_CAPS) & 0x90 != 0x90 {
            continue;
        }
        if h.param(c, pin, P_WIDGET_CAPS) & (1 << 10) != 0 && h.power_up(c, pin).is_err() {
            h.hdmi
                .status
                .push_str(&alloc::format!(" pin {pin} power failed"));
            continue;
        }
        let sense = h.cmd(c, pin, 0xf09, 0)?;
        h.hdmi
            .status
            .push_str(&alloc::format!(" pin {pin} sense={sense:#x}"));
        if sense == u32::MAX {
            h.hdmi.status.push_str(" invalid");
            continue;
        }
        // Basic stereo is explicitly requested and only allowed with a
        // verified active HDMI pipe. Never override an incompatible ELD.
        let basic_pcm = basic && sense >> 30 != 3;
        if !basic_pcm {
            if sense & (1 << 31) == 0 {
                h.hdmi.status.push_str(" disconnected");
                continue;
            }
            if sense & (1 << 30) == 0 {
                h.hdmi.status.push_str(" ELD not ready");
                continue;
            }
            let len = (h.cmd(c, pin, 0xf2e, 8)? & 255) as usize;
            h.hdmi.status.push_str(&alloc::format!(" ELD={len}B"));
            let mut eld = [0u8; 256];
            for (i, b) in eld[..len].iter_mut().enumerate() {
                let data = h.cmd(c, pin, 0xf2f, i as u32)?;
                if data >> 31 == 0 {
                    h.hdmi.status.push_str(&alloc::format!(" invalid byte {i}"));
                    continue 'pins;
                }
                *b = data as u8;
            }
            if !packet::supports(&eld[..len]) {
                h.hdmi.status.push_str(" (ELD lacks HDMI stereo 48k/16)");
                continue;
            }
        }
        let Some((idx, dac)) = h
            .connections(c, pin)
            .into_iter()
            .enumerate()
            .find(|&(_, d)| {
                let caps = h.param(c, d, P_WIDGET_CAPS);
                d != 0 && caps >> 20 & 15 == W_OUTPUT && caps & 0x201 == 0x201
            })
        else {
            h.hdmi.status.push_str(" no stereo DAC");
            continue;
        };
        let path = Path {
            codec: c,
            afg,
            dac,
            pin,
            rank: 3,
        };
        h.hdmi.status = alloc::format!("pin {pin} programming failed");
        h.hdmi.active = Some(path);
        if let Err(e) = h.connect(path, idx as u32, basic_pcm) {
            h.disconnect()?;
            h.hdmi.status = alloc::format!("pin {pin} DAC {dac} configuration failed: {e:?}");
            return Err(e);
        }
        h.hdmi.status = alloc::format!(
            "mirror configured codec {c} converter {dac} -> pin {pin}, stereo 48k/16"
        );
        if basic_pcm {
            h.hdmi.status.push_str(" basic PCM without ELD");
        }
        h.hdmi.status.push_str(&diag);
        h.hdmi.link = link;
        return Ok(pin as u64);
    }
    Err(Errno::NoDev)
}

impl Hda {
    fn nodes(&mut self, c: u32, n: u32) -> KResult<core::ops::Range<u32>> {
        let v = self.cmd(c, n, GET_PARAM, P_NODES)?;
        let first = v >> 16 & 255;
        let end = first + (v & 255);
        if first == 0 || end > 128 {
            return Err(Errno::Io);
        }
        Ok(first..end)
    }
    fn disconnect(&mut self) -> KResult<()> {
        if let Some(p) = self.hdmi.active {
            let c = p.codec;
            self.hdmi.status = String::from("disable pending");
            let mute = self.cmd(c, p.pin, SET_PIN_CTL, 0);
            let stop = self.cmd(c, p.pin, 0x732, 0);
            let detach = self.cmd(c, p.dac, SET_STREAM, 0);
            mute?;
            stop?;
            detach?;
            self.hdmi.active = None;
            self.hdmi.status = String::from("mirror disabled");
        }
        Ok(())
    }
    fn connect(&mut self, p: Path, idx: u32, basic_pcm: bool) -> KResult<()> {
        let (c, pin, dac) = (p.codec, p.pin, p.dac);
        for n in [dac, pin] {
            if self.param(c, n, P_WIDGET_CAPS) & (1 << 10) != 0 {
                self.power_up(c, n)?;
            }
        }
        self.cmd(c, pin, SET_PIN_CTL, 0)?;
        self.cmd(c, pin, SET_CONN_SELECT, idx)?;
        self.cmd(c, dac, 0x72d, 1)?; // channels minus one
        self.cmd(c, dac, SET_FORMAT, FMT_48K_16_STEREO as u32)?;
        self.cmd(c, dac, SET_STREAM, STREAM_TAG << 4)?;
        self.cmd(c, dac, 0x70d, 1)?; // enabled, linear PCM
        for slot in 0..8 {
            let channel = if slot < 2 { slot } else { 15 };
            self.cmd(c, pin, 0x734, channel << 4 | slot)?;
        }
        self.cmd(c, pin, 0x730, 0)?;
        self.cmd(c, pin, 0x732, 0)?;
        self.cmd(c, pin, 0x730, 0)?;
        for b in packet::frame() {
            self.cmd(c, pin, 0x731, b as u32)?;
        }
        self.cmd(c, pin, 0x730, 0)?;
        self.cmd(c, pin, 0x732, 0xc0)?; // transmit every frame
        if self.param(c, pin, P_WIDGET_CAPS) & 4 != 0 {
            self.cmd(c, pin, SET_AMP, 0xb000)?;
        }
        self.cmd(c, pin, SET_PIN_CTL, 0x40)?;
        if (!basic_pcm && self.cmd(c, pin, 0xf09, 0)? >> 30 != 3)
            || self.cmd(c, pin, GET_PIN_CTL, 0)? & 64 == 0
            || self.cmd(c, dac, GET_STREAM, 0)? & 255 != STREAM_TAG << 4
            || self.cmd(c, pin, 0xf32, 0)? & 0xc0 != 0xc0
        {
            return Err(Errno::Io);
        }
        Ok(())
    }
}
