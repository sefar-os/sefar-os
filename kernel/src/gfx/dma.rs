// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Memory a display driver's card may read and write by itself. The driver
//! gets the address its card sees, never a physical one, and only when the
//! card is behind a remapping unit (kernel/src/iommu.rs).
use super::{CLAIM, own_claim, packaged};
use crate::{
    errno::{Errno, KResult},
    fs::file::FileObj,
    iommu,
    process::Process,
    syscall::user,
};
use sefar_gpu::provider::{self, MAX_BYTES};

pub(super) fn call(p: &Process, cmd: u64, generation: u64, a: u64, b: u64) -> KResult<u64> {
    let claim = own_claim(p)?;
    if cmd == provider::DMA_OPEN {
        if generation != 0 || (a == 0) != (b == 1) || b > 1 {
            return Err(Errno::Inval);
        }
        // Before the first picture: the provider is chosen with it.
        if claim.generation != 0 {
            return Err(Errno::Busy);
        }
        let refused = |why| {
            crate::kprintln!("[gfx] no memory for the card's engine: {why}");
            Errno::NoDev
        };
        if b == 0 {
            // Look first: nothing changes yet.
            user::check_range(a, provider::DMA_OPEN_WORDS * 8, true)?;
            let kept = iommu::look(&claim.dev).map_err(refused)?;
            let mut words = [0u64; provider::DMA_OPEN_WORDS];
            if kept.len() * 2 >= words.len() {
                return Err(Errno::NoMem);
            }
            words[0] = kept.len() as u64;
            for (i, (base, end)) in kept.into_iter().enumerate() {
                words[1 + 2 * i] = base;
                words[2 + 2 * i] = end;
            }
            user::put_u64s(a, &words)?;
            return Ok(0);
        }
        // `gpu-engine=look`: a first start on an unknown computer reports
        // what it would do and leaves everything as it is.
        if crate::boot::cmdline_value(crate::boot::cmdline(), "gpu-engine") == Some("look") {
            return Err(refused("only looking (gpu-engine=look)"));
        }
        iommu::open(&claim.dev).map_err(refused)?;
        if let Some(c) = CLAIM.lock().as_mut().filter(|c| c.pid == p.pid) {
            c.dma = true;
        }
        return Ok(0);
    }
    if !claim.dma {
        return Err(Errno::Perm);
    }
    match cmd {
        provider::DMA_ALLOC => {
            if generation != 0 || a == 0 || a > MAX_BYTES || a % 4096 != 0 {
                return Err(Errno::Inval);
            }
            user::check_range(b, 16, true)?;
            if iommu::held() + a > MAX_BYTES {
                return Err(Errno::NoMem);
            }
            let fd = crate::shm::memfd();
            fd.truncate(a)?;
            let pages = fd.shm().ok_or(Errno::NoMem)?;
            let (at, len) = p.mmap_file(pages.clone())?;
            match iommu::give(&claim.dev, pages, iommu::Kind::Own) {
                Ok(card) => {
                    user::put_u64s(b, &[at, card])?;
                    Ok(0)
                }
                Err(why) => {
                    let _ = p.munmap(at, len);
                    crate::kprintln!("[gfx] card memory refused: {why}");
                    Err(Errno::NoMem)
                }
            }
        }
        provider::DMA_FREE => {
            if generation != 0 || b != 0 || !iommu::take(&claim.dev, a, iommu::Kind::Own) {
                return Err(Errno::Inval);
            }
            Ok(0)
        }
        provider::DMA_BANK => {
            user::check_range(b, 8, true)?;
            let pages = packaged::bank(p.pid, generation, a).ok_or(Errno::Again)?;
            let card =
                iommu::give(&claim.dev, pages, iommu::Kind::Bank).map_err(|_| Errno::NoMem)?;
            user::put_u64s(b, &[card])?;
            Ok(0)
        }
        _ => Err(Errno::OpNotSupp),
    }
}
