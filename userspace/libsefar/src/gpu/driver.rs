// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Reference CPU backend for disjoint scanout copies. Never advertises
//! hardware acceleration. Drivers with an engine can replace this backend.
use crate::gpu::{self, CopyRect};

pub struct Linear {
    base: u64,
    size: u64,
    width: u64,
    height: u64,
    pitch: u64,
}

impl Linear {
    /// # Safety
    /// The driver owns a readable, writable linear XRGB8888 mapping
    /// at base for size bytes, valid until the next mode change.
    pub unsafe fn new(base: u64, size: u64) -> Self {
        Self {
            base,
            size,
            width: 0,
            height: 0,
            pitch: 0,
        }
    }

    pub fn register(&mut self, generation: u64, width: u64, height: u64, pitch: u64) {
        self.width = 0;
        if self.base == 0
            || (self.base | pitch) & 3 != 0
            || self.base.checked_add(self.size).is_none()
            || !(1..=16384).contains(&width)
            || !(1..=16384).contains(&height)
            || pitch < width * 4
            || height.checked_mul(pitch).is_none_or(|n| n > self.size)
        {
            return;
        }
        // Legacy kernels still get display and brightness via MKGI.
        if gpu::register(generation, gpu::COPY_RECT).is_ok() {
            self.width = width;
            self.height = height;
            self.pitch = pitch;
        }
    }

    pub fn copy(&self, points: u64, extent: u64) -> u64 {
        let Some(r) = CopyRect::decode(points, extent, self.width, self.height) else {
            return 1;
        };
        let row = |(x, y): (u16, u16), dy: u16| {
            self.base + (u64::from(y) + u64::from(dy)) * self.pitch + 4 * u64::from(x)
        };
        for y in 0..r.height {
            let from = row(r.src, y) as *const u32;
            let to = row(r.dst, y) as *mut u32;
            for x in 0..usize::from(r.width) {
                // SAFETY: both rectangles were checked against the registered
                // mapping, whose pitch and total length were validated above.
                unsafe {
                    to.add(x).write_volatile(from.add(x).read_volatile());
                }
            }
        }
        // SAFETY: Sefar x86_64 supports SFENCE. Drain write-combining
        // buffers before acknowledging completion to the compositor.
        unsafe {
            core::arch::x86_64::_mm_sfence();
        }
        0
    }
}

/// Optional RPCs for signed display drivers. Decode the words returned by
/// gfx_next with provider::Job::decode. Reply zero only after completion.
pub use sefar_gpu::provider;

/// Driver-local virtual addresses, never task pointers or DMA addresses.
/// Scene and layer are packed XRGB8888, tile uses provider::TILE_PITCH.
/// An absent bank has address zero. Access the requested region only during
/// its request. Drop the old Banks after a mode change before re-offering.
/// Never manually unmap or remap these addresses while Banks is alive.
#[derive(Debug)]
pub struct Banks {
    addresses: [u64; 3],
    sizes: [u64; 3],
}

impl Banks {
    pub fn scene(&self) -> u64 {
        self.addresses[0]
    }
    pub fn layer(&self) -> u64 {
        self.addresses[1]
    }
    pub fn tile(&self) -> u64 {
        self.addresses[2]
    }
    /// Bytes of each; 0 for one that was not offered.
    pub fn sizes(&self) -> [u64; 3] {
        self.sizes
    }
}

impl Drop for Banks {
    fn drop(&mut self) {
        for (addr, size) in self.addresses.into_iter().zip(self.sizes) {
            if addr != 0 {
                crate::sys::syscall(crate::sys::nr::MUNMAP, [addr, size, 0, 0, 0, 0]);
            }
        }
    }
}

/// Call once after registering COPY capabilities (which may be zero).
/// Use v2 feature bits and only declare hardware after local self-tests.
pub fn register_provider(generation: u64, available: u64, hardware: u64) -> crate::Result<Banks> {
    let offer = provider::offer(available, hardware).ok_or(crate::sys::Errno(22))?;
    let l = super::layout()?;
    if l.generation != generation {
        return Err(crate::sys::Errno(11));
    }
    let sizes =
        provider::banks(l.width as u64, l.height as u64, available).ok_or(crate::sys::Errno(12))?;
    let mut addresses = [0u64; 3];
    super::call(
        provider::REGISTER,
        generation,
        offer,
        addresses.as_mut_ptr() as u64,
    )?;
    Ok(Banks { addresses, sizes })
}

/// Take orders of programs from now on, or no more. A kernel that does not
/// know them refuses: then nobody asks.
pub fn serve_programs(on: bool) -> crate::Result<()> {
    super::call(sefar_gpu::apps::SERVE, 0, on.into(), 0)
}
/// The memory of program `who`, once, while its order is in hand. `card` is
/// 0 where the card is not held to its memory.
pub fn program_memory(who: u64) -> crate::Result<Memory> {
    let mut out = [0u64; 3];
    super::call(sefar_gpu::apps::TAKE, 0, who, out.as_mut_ptr() as u64)?;
    let [at, card, bytes] = out;
    Ok(Memory { at, card, bytes })
}
/// For the meter in the desktop's top bar: how many microseconds the card's
/// engines have worked since the driver started.
pub fn report_worked(us: u64) -> crate::Result<()> {
    super::call(sefar_gpu::apps::BUSY, 0, us, 0)
}
/// Where the pointer has moved to since the driver last heard of it. For the
/// middle of a long job: the hand does not wait for the card. A kernel that
/// does not know the call: nowhere.
pub fn moved_pointer() -> Option<(u32, u32)> {
    let at = super::ask(sefar_gpu::apps::POINTER)?;
    (at >> 32 == 1).then_some((at as u32 & 0xffff, at as u32 >> 16))
}

impl Memory {
    /// This driver's mapping ends; the card must be done with it.
    pub fn unmap(self) {
        crate::sys::syscall(crate::sys::nr::MUNMAP, [self.at, self.bytes, 0, 0, 0, 0]);
    }
}

/// Memory this driver's card reads and writes by itself. The kernel gives
/// it only when the card is held to it (VT-d); without it a driver shows
/// the picture and leaves drawing to the CPU.
#[derive(Clone, Copy)]
pub struct Dma(());

/// One allocation: this driver's address and the card's.
#[derive(Clone, Copy, Debug)]
pub struct Memory {
    pub at: u64,
    pub card: u64,
    pub bytes: u64,
}

impl Dma {
    /// Memory the firmware keeps for the card, by physical address (base,
    /// end). After `open` the card reaches only this and what `alloc` and
    /// `bank` give: a driver whose picture lies elsewhere must not open.
    pub fn look() -> crate::Result<alloc::vec::Vec<(u64, u64)>> {
        let mut words = [0u64; provider::DMA_OPEN_WORDS];
        super::call(provider::DMA_OPEN, 0, words.as_mut_ptr() as u64, 0)?;
        let n = (words[0] as usize).min(words.len() / 2);
        Ok(words[1..=2 * n].chunks(2).map(|r| (r[0], r[1])).collect())
    }

    /// Once, after the claim and before the first picture.
    pub fn open() -> crate::Result<Self> {
        super::call(provider::DMA_OPEN, 0, 0, 1)?;
        Ok(Self(()))
    }

    /// Zeroed pages, `bytes` a multiple of 4096. The card sees them in one
    /// piece. They stay until `free` or the end of the driver.
    pub fn alloc(&self, bytes: u64) -> crate::Result<Memory> {
        let mut out = [0u64; 2];
        super::call(provider::DMA_ALLOC, 0, bytes, out.as_mut_ptr() as u64)?;
        Ok(Memory {
            at: out[0],
            card: out[1],
            bytes,
        })
    }

    /// The card must be done with it.
    pub fn free(&self, m: Memory) {
        if super::call(provider::DMA_FREE, 0, m.card, 0).is_ok() {
            crate::sys::syscall(crate::sys::nr::MUNMAP, [m.at, m.bytes, 0, 0, 0, 0]);
        }
    }

    /// Where the card sees bank `n` (0 scene, 1 layer, 2 tile) of the
    /// picture `generation`. Ends with that picture.
    pub fn bank(&self, generation: u64, n: u64) -> crate::Result<u64> {
        let mut card = 0u64;
        super::call(
            provider::DMA_BANK,
            generation,
            n,
            &mut card as *mut u64 as u64,
        )?;
        Ok(card)
    }
}
