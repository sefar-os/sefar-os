// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Host test: copy this file alongside hda/hdmi.rs and hda/hdmi/ in a
//! temporary directory, then run rustc --edition 2024 --test on this file.
#![allow(dead_code)]
extern crate alloc;
mod hdmi;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
static HPD: AtomicU32 = AtomicU32::new(0);
static DISPLAY: AtomicU32 = AtomicU32::new(0);
static AUDIO: AtomicU32 = AtomicU32::new(0x100);
fn rd32(_: u64, offset: u64) -> u32 {
    match offset {
        0xc4000 => HPD.load(SeqCst),
        0x60400 => DISPLAY.load(SeqCst),
        0x61400 | 0x62400 => 0,
        0x650c0 => AUDIO.load(SeqCst),
        _ => panic!("unexpected read"),
    }
}
fn wr32(_: u64, offset: u64, value: u32) {
    assert_eq!(offset, 0x650c0);
    AUDIO.store(value, SeqCst);
}

const P_VENDOR: u32 = 0;
#[derive(Debug, PartialEq)]
enum Errno {
    Inval,
    NoDev,
    Again,
    Io,
}
type KResult<T> = Result<T, Errno>;
#[derive(Clone, Copy, Default)]
struct Path {
    codec: u32,
    afg: u32,
    pin: u32,
    dac: u32,
    rank: u32,
}
const P_FG_TYPE: u32 = 5;
const P_PIN_CAPS: u32 = 12;
const P_WIDGET_CAPS: u32 = 9;
const P_NODES: u32 = 4;
const W_OUTPUT: u32 = 0;
const W_PIN: u32 = 4;
const GET_PARAM: u32 = 0xf00;
const SET_PIN_CTL: u32 = 0x707;
const GET_PIN_CTL: u32 = 0xf07;
const SET_STREAM: u32 = 0x706;
const GET_STREAM: u32 = 0xf06;
const SET_FORMAT: u32 = 2;
const SET_AMP: u32 = 3;
const SET_CONN_SELECT: u32 = 0x701;
const STREAM_TAG: u32 = 1;
const FMT_48K_16_STEREO: u16 = 17;
#[derive(Default)]
struct Hda {
    hdmi: hdmi::Mirror,
    path: Option<Path>,
    sense: u32,
    ring: Option<()>,
    analog: u32,
    vendor: u32,
    ctrl: u32,
    writes: Vec<(u32, u32)>,
}
struct G;
impl G {
    fn lock(&self) -> std::sync::MutexGuard<'static, Option<Hda>> {
        static L: std::sync::Mutex<Option<Hda>> = std::sync::Mutex::new(None);
        L.lock().unwrap()
    }
}
static HDA: G = G;
impl Hda {
    fn power_up(&self, _: u32, _: u32) -> KResult<()> {
        Ok(())
    }
    fn param(&self, _: u32, n: u32, p: u32) -> u32 {
        match p {
            5 => 1,
            12 => 0x94,
            9 if n == 2 => 0x201,
            _ => 0,
        }
    }
    fn connections(&self, _: u32, _: u32) -> Vec<u32> {
        vec![2]
    }
    fn widget_type(&self, _: u32, n: u32) -> u32 {
        if n == 3 || n == 5 || n == 7 { 4 } else { 0 }
    }
    fn cmd(&mut self, c: u32, n: u32, v: u32, a: u32) -> KResult<u32> {
        if c == 0 {
            match v {
                SET_STREAM => self.analog = a,
                GET_STREAM => return Ok(self.analog),
                _ => panic!("unexpected analog command"),
            }
            return Ok(0);
        }
        assert_eq!(c, 2);
        Ok(match v {
            GET_PARAM if a == P_VENDOR => self.vendor,
            0xf81 => {
                assert_eq!(n, 8);
                self.ctrl
            }
            0x781 => {
                assert_eq!(n, 8);
                assert_eq!(a, 3);
                self.ctrl = a;
                0
            }
            GET_PARAM if n == 0 => 0x10001,
            GET_PARAM if self.ctrl == 3 => 0x20006,
            GET_PARAM => 0x20002,
            0xf09 if self.vendor == 0x8086280b && n == 3 => 0,
            0xf09 => self.sense,
            0xf2e => 24,
            0xf2f => {
                0x80000000
                    | match a {
                        0 => 16,
                        2 => 5,
                        5 => 16,
                        20 => 9,
                        21 => 4,
                        22 => 1,
                        _ => 0,
                    }
            }
            GET_PIN_CTL => 64,
            GET_STREAM => 16,
            0xf32 => 0xc0,
            _ => {
                self.writes.push((v, a));
                0
            }
        })
    }
}
#[test]
fn preview() {
    assert!(hdmi::supported_codec(0x8086280b));
    assert!(hdmi::supported_codec(0x80862806));
    assert!(!hdmi::supported_codec(0x10ec0671));
    let mut h = Hda::default();
    h.vendor = 0x80862806;
    h.path = Some(Path {
        rank: 1,
        ..Default::default()
    });
    h.hdmi.codec = Some(2);
    *HDA.lock() = Some(h);
    for s in [0, 0x80000000] {
        HDA.lock().as_mut().unwrap().sense = s;
        assert_eq!(hdmi::select(true), Err(Errno::NoDev));
        assert!(HDA.lock().as_ref().unwrap().writes.is_empty());
    }
    HDA.lock().as_mut().unwrap().sense = 0xc0000000;
    assert_eq!(hdmi::select(true), Ok(3));
    assert_eq!(hdmi::select(false), Ok(0));
    assert!(HDA.lock().as_ref().unwrap().writes.ends_with(&[
        (SET_PIN_CTL, 0),
        (0x732, 0),
        (SET_STREAM, 0)
    ]));

    {
        let mut g = HDA.lock();
        let h = g.as_mut().unwrap();
        h.vendor = 0x8086280b;
        h.ctrl = 2;
    }
    assert_eq!(hdmi::select(true), Ok(5));
    assert_eq!(hdmi::select(false), Ok(0));
    assert_eq!(HDA.lock().as_ref().unwrap().ctrl, 3);

    HDA.lock().as_mut().unwrap().sense = 0;
    assert_eq!(hdmi::request(true, true), Err(Errno::NoDev));
    DISPLAY.store(0x91000000, SeqCst); // DVI
    assert_eq!(hdmi::request(true, true), Err(Errno::NoDev));
    DISPLAY.store(0x90000000, SeqCst);
    assert_eq!(hdmi::select(true), Err(Errno::NoDev));
    assert_eq!(AUDIO.load(SeqCst), 0x100);
    assert_eq!(hdmi::request(true, true), Ok(5));
    assert_eq!(AUDIO.load(SeqCst), 0x104);
    assert_eq!(hdmi::select(false), Ok(0));
    assert_eq!(AUDIO.load(SeqCst), 0x100);
    AUDIO.store(0x104, SeqCst);
    assert_eq!(hdmi::request(true, true), Ok(5));
    assert_eq!(hdmi::select(false), Ok(0));
    assert_eq!(AUDIO.load(SeqCst), 0x104);

    // HP Desktop Pro: DDI D, pin 7, connected with no ELD.
    {
        let mut g = HDA.lock();
        let h = g.as_mut().unwrap();
        h.hdmi.cml = true;
        h.sense = 0x80000000;
        h.ring = Some(());
        h.analog = 16;
    }
    AUDIO.store(0, SeqCst);
    DISPLAY.store(0xb0030000, SeqCst);
    let local = || HDA.lock().as_ref().unwrap().analog;
    assert_eq!(hdmi::output(3), Ok(19));
    HPD.store(1 << 23, SeqCst);
    assert_eq!(hdmi::output(6), Ok(27));
    assert_eq!(local(), 0);
    assert_eq!(AUDIO.load(SeqCst), 4);
    let writes = || HDA.lock().as_ref().unwrap().writes.len();
    let count = writes();
    for _ in 0..5 {
        assert_eq!(hdmi::output(6), Ok(27));
    }
    assert_eq!(writes(), count);
    HPD.store(0, SeqCst);
    assert_eq!(hdmi::output(6), Ok(19));
    assert_eq!(local(), 16);
    assert_eq!(AUDIO.load(SeqCst), 0);
    HPD.store(1 << 23, SeqCst);
    assert_eq!(hdmi::output(6), Ok(27));
    assert_eq!(hdmi::output(4), Ok(20));
    assert_eq!(hdmi::output(6), Ok(20));
    assert_eq!(local(), 16);
    assert_eq!(hdmi::output(5), Ok(29));
    assert_eq!(local(), 0);
    assert_eq!(hdmi::request(true, true), Ok(7));
    assert_eq!(local(), 16);
    assert_eq!(hdmi::output(6), Ok(31));
    assert_eq!(hdmi::output(4), Ok(20));
    assert_eq!(local(), 16);
    HDA.lock().as_mut().unwrap().ring = None;
    assert_eq!(hdmi::output(3), Ok(27));
    assert!(HDA.lock().as_ref().unwrap().hdmi.exclusive);
    assert_eq!(hdmi::output(4), Ok(20));
}
