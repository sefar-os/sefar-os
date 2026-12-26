// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Kernel providers are selected only after a signed display claim.
//! No lock on the registry is held while invoking a provider.
use super::{Claim, Scanout};
use crate::{
    errno::{Errno, KResult},
    process::Process,
    sync::SpinLock,
};
use alloc::string::String;

pub(super) struct Provider {
    pub matches: fn(Claim) -> bool,
    pub configure: fn(Claim, Scanout),
    pub retire: fn(),
    pub features: fn(u64) -> (u64, u64),
    pub command: fn(&Process, u64, u64, u64, u64) -> KResult<u64>,
    pub fill: fn(&Process, u64, u64, u64) -> KResult<u64>,
    pub move_to: fn(u64, u64, u64) -> KResult<u64>,
    pub release: fn(u64),
    pub report: fn() -> String,
}
static PROVIDERS: &[Provider] = &[super::packaged::PROVIDER];
static CURRENT: SpinLock<Option<(u64, &'static Provider)>> = SpinLock::new(None);

pub(super) fn configure(c: Claim, pic: Scanout) {
    if let Some(driver) = PROVIDERS.iter().find(|d| (d.matches)(c)) {
        (driver.configure)(c, pic);
        *CURRENT.lock() = Some((pic.generation, driver));
    }
}
pub(super) fn current() -> KResult<&'static Provider> {
    let (_, driver) = (*CURRENT.lock()).ok_or(Errno::NoDev)?;
    Ok(driver)
}
pub(super) fn features(generation: u64) -> (u64, u64) {
    let selected = *CURRENT.lock();
    match selected {
        Some((g, d)) if g == generation => (d.features)(g),
        _ => (0, 0),
    }
}
pub(super) fn retire() {
    let selected = CURRENT.lock().take();
    if let Some((_, d)) = selected {
        (d.retire)();
    }
}

static FILLS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
pub(super) fn page_fill(p: &Process, address: u64, layout: u64, color: u64) -> KResult<u64> {
    FILLS.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
    (current()?.fill)(p, address, layout, color)
}
pub(super) fn requests() -> u64 {
    FILLS.load(core::sync::atomic::Ordering::Relaxed)
}
