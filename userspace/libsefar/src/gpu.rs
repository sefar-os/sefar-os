// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Sefar GPU v1/v2 clients and driver registration.
use crate::sys::{Errno, Result, nr, syscall};
use sefar_gpu as abi;
pub mod app;
pub mod card;
pub mod driver;
pub use sefar_gpu::{COPY_RECT, CopyRect, DRIVER_COPY, HARDWARE_COPY, VERSION};

#[derive(Clone, Copy, Debug)]
pub struct Info {
    pub generation: u64,
    pub caps: u64,
    pub vendor: u16,
    pub device: u16,
    pub width: u64,
    pub height: u64,
    pub pitch: u64,
}

fn call(op: u64, generation: u64, a: u64, b: u64) -> Result<()> {
    match syscall(nr::GPU, [abi::v2::VERSION, op, generation, a, b, 0]) {
        0 => Ok(()),
        e => Err(Errno(-e)),
    }
}

/// The same without arguments, for an answer that is a number.
fn ask(op: u64) -> Option<u64> {
    u64::try_from(syscall(nr::GPU, [abi::v2::VERSION, op, 0, 0, 0, 0])).ok()
}

pub fn info() -> Result<Info> {
    let mut words = [0u64; abi::INFO_WORDS];
    let rc = syscall(
        nr::GPU,
        [VERSION, abi::INFO, 0, words.as_mut_ptr() as u64, 0, 0],
    );
    if rc != 0 {
        return Err(Errno(-rc));
    }
    let [version, generation, caps, pci, width, height, pitch] = words;
    if version != VERSION || !abi::valid_caps(caps) {
        return Err(Errno(95));
    }
    Ok(Info {
        generation,
        caps,
        vendor: (pci >> 16) as u16,
        device: pci as u16,
        width,
        height,
        pitch,
    })
}

/// Called by the signed display driver once per successful gfx_set_scanout.
pub fn register(generation: u64, caps: u64) -> Result<()> {
    call(abi::REGISTER, generation, caps, 0)
}

/// Display owner only. Synchronous. On EAGAIN reacquire the screen.
pub fn copy(generation: u64, rect: CopyRect) -> Result<()> {
    let (points, extent) = rect.encode();
    call(abi::COPY, generation, points, extent)
}

pub use abi::v2;
pub fn layout() -> Result<v2::Layout> {
    let mut words = [0; v2::INFO_WORDS];
    call(abi::INFO, 0, words.as_mut_ptr() as u64, 0)?;
    v2::Layout::decode(words).ok_or(Errno(95))
}

/// Map once per generation. Only use dimensions fetched from the kernel.
fn bank(op: u64, l: v2::Layout) -> Result<&'static mut [u32]> {
    let addr = syscall(nr::GPU, [v2::VERSION, op, l.generation, 0, 0, 0]);
    if addr <= 0 {
        return Err(Errno(-addr));
    }
    // SAFETY: successful MAP grants this owner a unique packed XRGB bank
    // pinned for the life of the mapping, including on provider retirement.
    Ok(unsafe { core::slice::from_raw_parts_mut(addr as *mut u32, l.pixels()) })
}

pub fn map_scene(w: i32, h: i32) -> Result<(v2::Layout, &'static mut [u32])> {
    let l = layout()?;
    if (w, h) != (l.width, l.height) || l.available & v2::SCENE == 0 {
        return Err(Errno(95));
    }
    Ok((l, bank(abi::MAP_SCENE, l)?))
}

pub fn map_layer(expected: v2::Layout) -> Result<&'static mut [u32]> {
    let l = layout()?;
    if l.generation != expected.generation
        || (l.width, l.height) != (expected.width, expected.height)
        || l.available & v2::LAYER == 0
    {
        return Err(Errno(95));
    }
    bank(abi::MAP_LAYER, l)
}

/// Wait for the display engine before touching the damaged pixels again.
pub fn present_scene(g: u64, x: u32, y: u32, w: u32, h: u32) -> Result<()> {
    call(
        abi::PRESENT_SCENE,
        g,
        (x as u64) << 32 | y as u64,
        (w as u64) << 32 | h as u64,
    )
}

/// Synchronous transfer from the window cache to the owner's mapped scene.
///
/// # Safety
/// The caller owns both buffers exclusively until the fence completes.
pub unsafe fn compose_layer(generation: u64, rect: CopyRect) -> Result<()> {
    let (points, extent) = rect.encode();
    call(abi::COMPOSE_LAYER, generation, points, extent)
}

pub fn start_tint(generation: u64) -> Result<()> {
    call(abi::START_TINT, generation, 0, 0)
}

pub fn end_tint(generation: u64) -> Result<()> {
    call(abi::END_TINT, generation, 0, 0)
}

/// # Safety
/// The caller must own the mapped scene exclusively until completion.
pub unsafe fn tint_scene(generation: u64, rect: [u16; 4], argb: u32) -> Result<()> {
    let bits = rect
        .iter()
        .enumerate()
        .fold(0u64, |acc, (i, &v)| acc | (u64::from(v) << (i * 16)));
    call(abi::TINT_SCENE, generation, bits, u64::from(argb))
}
