// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! GPU v1/v2. A registration belongs to one claimed device and scanout generation.
use super::{CLAIM, ask_driver, scanout};
use crate::{
    errno::{Errno, KResult},
    process::Process,
};
use sefar_gpu as gpu;

pub fn call(p: &Process, version: u64, cmd: u64, generation: u64, a: u64, b: u64) -> KResult<u64> {
    if version != gpu::VERSION && version != gpu::v2::VERSION {
        return Err(Errno::OpNotSupp);
    }
    match cmd {
        gpu::INFO => {
            if generation != 0 || b != 0 {
                return Err(Errno::Inval);
            }
            let info: [u64; gpu::INFO_WORDS] = {
                let g = CLAIM.lock();
                let c = g.as_ref().ok_or(Errno::NoDev)?;
                let pic = scanout()
                    .filter(|x| x.generation == c.generation)
                    .ok_or(Errno::NoDev)?;
                [
                    version,
                    c.generation,
                    c.caps.unwrap_or_default(),
                    (u64::from(c.dev.vendor) << 16) | u64::from(c.dev.device),
                    pic.width,
                    pic.height,
                    pic.pitch,
                ]
            };
            if version == gpu::v2::VERSION {
                let mut words = [0; gpu::v2::INFO_WORDS];
                words[..info.len()].copy_from_slice(&info);
                let (available, active) = super::manager::features(info[1]);
                words[7] = available;
                words[8] = active;
                gpu::v2::Layout::decode(words).ok_or(Errno::Inval)?;
                crate::syscall::user::put_u64s(a, &words)?;
            } else {
                crate::syscall::user::put_u64s(a, &info)?;
            }
            Ok(0)
        }
        gpu::PAGE_FILL => {
            if !super::auto_requested() || p.is_linux() {
                return Err(Errno::OpNotSupp);
            }
            super::manager::page_fill(p, generation, a, b)
        }
        gpu::provider::REGISTER if version == gpu::v2::VERSION => {
            super::packaged::register(p, generation, a, b)
        }
        gpu::provider::DMA_OPEN
        | gpu::provider::DMA_ALLOC
        | gpu::provider::DMA_FREE
        | gpu::provider::DMA_BANK
            if version == gpu::v2::VERSION =>
        {
            super::dma::call(p, cmd, generation, a, b)
        }
        gpu::apps::OPEN..=gpu::apps::POINTER if version == gpu::v2::VERSION && generation == 0 => {
            super::apps::call(p, cmd, a, b)
        }
        gpu::REGISTER => {
            let mut g = CLAIM.lock();
            let c = g.as_mut().filter(|c| c.pid == p.pid).ok_or(Errno::Perm)?;
            if generation == 0 || c.generation != generation || b != 0 || !gpu::valid_caps(a) {
                return Err(Errno::Inval);
            }
            if c.caps.is_some() {
                return Err(Errno::Busy);
            }
            c.caps = Some(a);
            Ok(0)
        }
        gpu::START_TINT
        | gpu::TINT_SCENE
        | gpu::END_TINT
        | gpu::MAP_SCENE
        | gpu::PRESENT_SCENE
        | gpu::MAP_LAYER
        | gpu::COMPOSE_LAYER => {
            if !super::auto_requested() {
                return Err(Errno::OpNotSupp);
            }
            (super::manager::current()?.command)(p, cmd, generation, a, b)
        }
        gpu::COPY => {
            if crate::input::owner() != p.pid {
                return Err(Errno::Perm);
            }
            ask_driver(p, gpu::DRIVER_COPY, a, b, Some(generation))
        }
        _ => Err(Errno::OpNotSupp),
    }
}

pub(super) fn validate(c: super::Claim, generation: u64, points: u64, extent: u64) -> KResult<()> {
    if c.generation != generation || generation == 0 {
        return Err(Errno::Again);
    }
    if c.caps.unwrap_or_default() & gpu::COPY_RECT == 0 {
        return Err(Errno::OpNotSupp);
    }
    let pic = scanout()
        .filter(|x| x.generation == generation)
        .ok_or(Errno::Again)?;
    gpu::CopyRect::decode(points, extent, pic.width, pic.height).ok_or(Errno::Inval)?;
    Ok(())
}
