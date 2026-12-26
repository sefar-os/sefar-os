// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The picture the firmware left on the screen, and other sizes for it.
//!
//! The signal to the monitor never changes: clock, timing, port and cable
//! stay as the firmware set them. For a smaller picture the pipe reads a
//! smaller source and the pipe's own scaler enlarges it to the monitor's
//! size, so this works the same over HDMI and DisplayPort. Enlarging needs
//! no more memory bandwidth, buffer or watermark than the firmware's
//! picture (volume 2c, PS_CTRL; volume 12, watermarks).
use super::{Done, Io};

// Volume 2c. One pipe is 0x1000 after the other.
const PIPE_SRCSZ: u32 = 0x6_001c;
const PIPE_FRMCNT: u32 = 0x7_0040;
const CUR_CTL: u32 = 0x7_0080;
const PLANE_CTL: u32 = 0x7_0180;
const PLANE_STRIDE: u32 = 0x7_0188;
const PLANE_POS: u32 = 0x7_018c;
const PLANE_SIZE: u32 = 0x7_0190;
const PLANE_SURF: u32 = 0x7_019c;
const PLANE_OFFSET: u32 = 0x7_01a4;
/// Planes 2 and 3 of a pipe.
const NEXT_PLANE: u32 = 0x100;
// The first scaler of pipe A; pipes are 0x800 apart, scalers 0x100. Pipe C
// has one scaler.
const PS_WIN_POS: u32 = 0x6_8170;
const PS_WIN_SZ: u32 = 0x6_8174;
const PS_CTRL: u32 = 0x6_8180;
const FBC_CTL: u32 = 0x4_3208;

const ON: u32 = 1 << 31;
/// Scale the whole pipe, filter chosen by the card, medium coefficients.
const SCALE: u32 = ON;
/// Frames are at most 1/20 s apart.
const FRAME_US: u64 = 100_000;

/// Sizes offered below the monitor's own. Widths are multiples of 4: the
/// blitter wants lines of a multiple of 16 bytes.
const SIZES: [(u32, u32); 14] = [
    (3840, 2160),
    (2560, 1600),
    (2560, 1440),
    (1920, 1200),
    (1920, 1080),
    (1680, 1050),
    (1600, 900),
    (1440, 900),
    (1280, 1024),
    (1280, 800),
    (1280, 720),
    (1024, 768),
    (800, 600),
    (640, 480),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    pub pipe: u32,
    /// What the monitor gets.
    pub active: (u32, u32),
    /// The picture now.
    pub size: (u32, u32),
    /// Bytes from one line to the next, whatever the size.
    pub pitch: u32,
    /// Where the picture starts in graphics space.
    pub at: u32,
    /// Whether another size can be set, or why not.
    pub scales: Done,
    ctl: u32,
    surface: u32,
}

/// Where on the monitor a picture goes: as large as fits, in the middle,
/// with its own proportions. (x, y, width, height)
fn window((w, h): (u32, u32), (aw, ah): (u32, u32)) -> (u32, u32, u32, u32) {
    let (ww, wh) = if aw * h <= ah * w {
        (aw, (aw * h / w) & !1)
    } else {
        ((ah * w / h) & !1, ah)
    };
    (((aw - ww) / 2) & !1, ((ah - wh) / 2) & !1, ww, wh)
}

/// Timing and configuration registers of the transcoder that feeds the
/// monitor from `pipe`.
fn transcoder(io: &impl Io, pipe: u32) -> Done<(u32, u32)> {
    let on = |r: u32| Some(io.reg(r)).filter(|&v| v != u32::MAX && v & ON != 0);
    let own =
        on(0x6_0400 + pipe * 0x1000).map(|_| (0x6_0000 + pipe * 0x1000, 0x7_0008 + pipe * 0x1000));
    // The EDP transcoder names its pipe in bits 14:12.
    let edp = on(0x6_f400)
        .filter(|v| v >> 12 & 7 == [0, 5, 6][pipe as usize])
        .map(|_| (0x6_f000, 0x7_f008));
    match (own, edp) {
        (Some(t), None) | (None, Some(t)) => Ok(t),
        (None, None) => Err("no transcoder feeds this picture"),
        _ => Err("two transcoders feed this picture"),
    }
}

impl Screen {
    /// Read what is on the screen. An error: not a picture this driver
    /// can take over. Only reads.
    pub fn read(io: &impl Io) -> Done<Self> {
        let pipe = (0..3)
            .find(|p| {
                let v = io.reg(PLANE_CTL + p * 0x1000);
                v != u32::MAX && v & ON != 0
            })
            .ok_or("no primary plane is on")?;
        let at = pipe * 0x1000;
        let ctl = io.reg(PLANE_CTL + at);
        // Bits 27:24 format, 20 colour order, 12:10 tiling, 1:0 rotation.
        if ctl >> 24 & 15 != 4 || ctl & (1 << 20 | 7 << 10 | 3) != 0 {
            return Err("not a linear, unrotated XRGB8888 picture");
        }
        let v = io.reg(PIPE_SRCSZ + at);
        let source = ((v >> 16 & 0x1fff) + 1, (v & 0xfff) + 1);
        let v = io.reg(PLANE_SIZE + at);
        let size = ((v & 0x1fff) + 1, (v >> 16 & 0xfff) + 1);
        let pitch = (io.reg(PLANE_STRIDE + at) & 0x3ff) * 64;
        if io.reg(PLANE_POS + at) != 0 || size != source || pitch < size.0 * 4 {
            return Err("the picture does not fill its pipe");
        }
        let surface = io.reg(PLANE_SURF + at);
        let v = io.reg(PLANE_OFFSET + at);
        let start = (v >> 16 & 0x1fff) * pitch + (v & 0x1fff) * 4;
        let mut s = Self {
            pipe,
            active: size,
            size,
            pitch,
            at: (surface & !0xfff)
                .checked_add(start)
                .ok_or("the picture lies outside graphics space")?,
            scales: Err("not looked at"),
            ctl,
            surface,
        };
        match s.monitor(io) {
            Ok(active) => (s.active, s.scales) = (active, Ok(())),
            Err(why) => s.scales = Err(why),
        }
        Ok(s)
    }

    fn scaler(&self) -> u32 {
        self.pipe * 0x800
    }

    /// The monitor's size, if this driver can scale to it. A scaler that
    /// is on must be the work of an earlier run of this driver: then the
    /// lines are still as long as the monitor is wide.
    fn monitor(&self, io: &impl Io) -> Done<(u32, u32)> {
        let at = self.pipe * 0x1000;
        let (timing, conf) = transcoder(io, self.pipe)?;
        if io.reg(conf) & ON == 0 || io.reg(conf) >> 21 & 3 != 0 {
            return Err("the signal is interlaced or off");
        }
        let v = [io.reg(timing), io.reg(timing + 0xc)];
        let active = ((v[0] & 0x1fff) + 1, (v[1] & 0xfff) + 1);
        if !(640..=4096).contains(&active.0) || !(480..=4096).contains(&active.1) {
            return Err("a monitor size the scaler cannot fill");
        }
        if (1..3).any(|n| io.reg(PLANE_CTL + at + n * NEXT_PLANE) & ON != 0)
            || io.reg(CUR_CTL + at) & 0x3f != 0
        {
            return Err("the firmware uses a pointer or an overlay");
        }
        if io.reg(FBC_CTL) & ON != 0 {
            return Err("the picture is compressed");
        }
        let ps = self.scaler();
        if self.pipe < 2 && io.reg(PS_CTRL + ps + 0x100) & ON != 0 {
            return Err("the second scaler is in use");
        }
        if io.reg(PS_CTRL + ps) & ON == 0 {
            return if self.size == active {
                Ok(active)
            } else {
                Err("the picture is not as large as the signal")
            };
        }
        let (x, y, w, h) = window(self.size, active);
        if io.reg(PS_CTRL + ps) != SCALE
            || io.reg(PS_WIN_POS + ps) != x << 16 | y
            || io.reg(PS_WIN_SZ + ps) != w << 16 | h
            || self.size.0 > active.0
            || self.size.1 > active.1
            || self.pitch < active.0 * 4
        {
            return Err("the firmware scales the picture itself");
        }
        Ok(active)
    }

    /// Every size `show` accepts, the monitor's own first.
    pub fn sizes(&self) -> impl Iterator<Item = (u32, u32)> {
        let (active, scales) = (self.active, self.scales.is_ok());
        let smaller = move |&(w, h): &(u32, u32)| {
            scales && w <= active.0 && h <= active.1 && (w, h) != active
        };
        core::iter::once(active).chain(SIZES.into_iter().filter(smaller))
    }

    /// Show a `size` picture, enlarged to the monitor. `clear` runs while
    /// the screen is black. After an error the old picture is back.
    pub fn show<D: Io>(
        &mut self,
        io: &mut D,
        size: (u32, u32),
        clear: impl FnOnce(&mut D),
    ) -> Done {
        if size == self.size {
            return Ok(());
        }
        self.scales?;
        if !self.sizes().any(|s| s == size) {
            return Err("not one of the sizes offered");
        }
        // No frames: nothing was touched yet, and nothing will be.
        self.frame(io)?;
        if let Err(why) = self.program(io, size, false, clear) {
            // Whatever the card does now, the old values are written.
            if self.program(io, self.size, true, |_| ()).is_err() {
                self.scales = Err("an earlier change went wrong");
            }
            return Err(why);
        }
        self.size = size;
        Ok(())
    }

    /// Wait for the next frame: what was armed before this call counts
    /// from then on.
    fn frame(&self, io: &impl Io) -> Done {
        let r = PIPE_FRMCNT + self.pipe * 0x1000;
        let (count, start) = (io.reg(r), io.now());
        while io.reg(r) == count {
            if io.now().wrapping_sub(start) >= FRAME_US {
                return Err("the screen shows no new frames");
            }
            core::hint::spin_loop();
        }
        Ok(())
    }

    /// The card does not change plane, pipe and scaler in one frame, so
    /// the plane is off in between: off, then pipe and scaler, then on.
    /// `restore` goes on whatever happens.
    fn program<D: Io>(
        &self,
        io: &mut D,
        (w, h): (u32, u32),
        restore: bool,
        clear: impl FnOnce(&mut D),
    ) -> Done {
        let (at, ps) = (self.pipe * 0x1000, self.scaler());
        let frame = |io: &D| {
            self.frame(io).or(if restore {
                Ok(())
            } else {
                Err("the screen shows no new frames")
            })
        };
        io.write(PLANE_CTL + at, self.ctl & !ON);
        io.write(PLANE_SURF + at, self.surface);
        frame(io)?;
        clear(io);
        frame(io)?;
        let (ctrl, pos, win) = if (w, h) == self.active {
            (0, 0, 0)
        } else {
            let (x, y, ww, wh) = window((w, h), self.active);
            (SCALE, x << 16 | y, ww << 16 | wh)
        };
        let source = (w - 1) << 16 | (h - 1);
        // The window's size comes last: it arms the other two.
        let pipe = [
            (PIPE_SRCSZ + at, source),
            (PS_CTRL + ps, ctrl),
            (PS_WIN_POS + ps, pos),
            (PS_WIN_SZ + ps, win),
        ];
        pipe.iter().for_each(|&(r, v)| io.write(r, v));
        frame(io)?;
        if !restore && pipe.iter().any(|&(r, v)| io.reg(r) != v) {
            return Err("the scaler did not take its values");
        }
        let size = (h - 1) << 16 | (w - 1);
        io.write(PLANE_SIZE + at, size);
        io.write(PLANE_CTL + at, self.ctl);
        io.write(PLANE_SURF + at, self.surface);
        self.frame(io)?;
        if io.reg(PLANE_SIZE + at) != size
            || io.reg(PLANE_CTL + at) & ON == 0
            || pipe.iter().any(|&(r, v)| io.reg(r) != v)
        {
            return Err("the picture did not take its size");
        }
        Ok(())
    }
}
