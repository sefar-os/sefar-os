// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Optional compositor service for signed display packages. Share ordinary
//! zeroed CPU pages, never device addresses, register access or DMA rights.
//! All commands are decoded here before the driver can receive them.
use super::{Scanout, manager::Provider};
use crate::{
    errno::{Errno, KResult},
    fs::file::FileObj,
    memory::{phys_to_virt, vmm},
    process::Process,
    shm::Shm,
    sync::{Mutex, SpinLock},
    syscall::user,
};
use alloc::{
    format,
    string::String,
    sync::{Arc, Weak},
    vec::Vec,
};
use sefar_gpu::{self as gpu, provider as rpc, v2::*};

pub(super) const PROVIDER: Provider = Provider {
    matches: |_| super::auto_requested(),
    configure: |c, pic| {
        let old = STATE.lock().replace(Service {
            driver: c.pid,
            pic,
            banks: None,
            available: 0,
            hardware: 0,
            completed: 0,
            owner: None,
            layer: false,
            tint: false,
            counts: [0; 4],
            failures: 0,
            renew: false,
            pointer: Pointer::default(),
        });
        drop(old);
    },
    retire: || {
        let old = STATE.lock().take();
        if let Some(s) = old.as_ref().filter(|s| s.banks.is_some()) {
            let [present, layer, tint, page] = s.counts;
            crate::kprintln!(
                "[gpu-manager] generation {} ended: present={present} layer={layer} tint={tint} page={page} failures={}",
                s.pic.generation,
                s.failures
            );
        }
        // The card first, then the pages.
        crate::iommu::take_banks();
        drop(old);
    },
    features: |g| {
        STATE
            .lock()
            .as_ref()
            .filter(|s| s.pic.generation == g)
            .map_or((0, 0), |s| {
                let pointer = s.pointer.owner.map_or(0, |_| CURSOR);
                (s.available, (s.completed | pointer) & s.available)
            })
    },
    command,
    fill,
    move_to,
    release: |pid| {
        // A second desktop must never alias the old owner's mutable banks.
        let ended = STATE
            .lock()
            .as_mut()
            .filter(|s| s.owner == Some(pid) || s.pointer.owner == Some(pid))
            .map(|s| {
                s.owner = None;
                s.pointer = Pointer::default();
                s.available = 0;
                s.renew = true;
            })
            .is_some();
        // Not under STATE: a sleeping driver checks it under the scheduler.
        if ended {
            super::TO_DRIVER.wake_all();
        }
    },
    report,
};

type Banks = [Option<Arc<Shm>>; 3];
struct Service {
    driver: u64,
    pic: Scanout,
    banks: Option<Banks>,
    available: u64,
    hardware: u64,
    completed: u64,
    owner: Option<u64>,
    layer: bool,
    tint: bool,
    counts: [u64; 4],
    failures: u64,
    /// The owner is gone: the driver is to publish the picture again.
    renew: bool,
    pointer: Pointer,
}

/// The card's own pointer. Moves come faster than anything needs them, so
/// only the newest waits for the driver.
#[derive(Default)]
struct Pointer {
    owner: Option<u64>,
    at: (u64, u64),
    waiting: bool,
    /// The last order given to the driver.
    id: u64,
    moves: u64,
}
static STATE: SpinLock<Option<Service>> = SpinLock::new(None);
// Only clients take this mutex. The driver, mode changes and retirement
// never need it to answer an outstanding RPC.
static SUBMIT: Mutex<()> = Mutex::new(());
// Charge old banks until the final mapping disappears, including after
// driver crashes. Weak references do not themselves retain any frames.
static ALLOCATIONS: Mutex<Vec<(Weak<Shm>, u64)>> = Mutex::new(Vec::new());

pub(super) fn register(p: &Process, g: u64, offer: u64, out: u64) -> KResult<u64> {
    let claim = super::own_claim(p)?;
    if claim.generation != g || g == 0 || claim.caps.is_none() {
        return Err(Errno::Again);
    }
    let (mask, hw) = (offer & 0xffff_ffff, offer >> 32);
    rpc::offer(mask, hw).ok_or(Errno::Inval)?;
    user::check_range(out, 24, true)?;
    let mut allocations = ALLOCATIONS.lock();
    let pic = {
        let guard = STATE.lock();
        let s = guard
            .as_ref()
            .filter(|s| s.driver == p.pid && s.pic.generation == g)
            .ok_or(Errno::OpNotSupp)?;
        if s.banks.is_some() {
            return Err(Errno::Busy);
        }
        s.pic
    };
    let sizes = rpc::banks(pic.width, pic.height, mask).ok_or(Errno::NoMem)?;
    allocations.retain(|(bank, _)| bank.strong_count() != 0);
    let used = allocations.iter().map(|(_, n)| *n).sum::<u64>();
    if sizes.iter().sum::<u64>() + used > rpc::MAX_BYTES {
        return Err(Errno::NoMem);
    }
    let mut banks: Banks = [None, None, None];
    let mut addresses = [0; 3];
    for (i, n) in sizes.into_iter().enumerate() {
        if n == 0 {
            continue;
        }
        let fd = crate::shm::memfd();
        fd.truncate(n)?;
        let bank = fd.shm().ok_or(Errno::NoMem)?;
        allocations.push((Arc::downgrade(&bank), n));
        banks[i] = Some(bank);
    }
    let install = || -> KResult<u64> {
        for (i, bank) in banks.iter().enumerate() {
            if let Some(bank) = bank {
                addresses[i] = p.mmap_file(bank.clone())?.0;
            }
        }
        user::put_u64s(out, &addresses)?;
        let mut guard = STATE.lock();
        let s = guard
            .as_mut()
            .filter(|s| s.driver == p.pid && s.pic == pic && s.banks.is_none())
            .ok_or(Errno::Again)?;
        s.banks = Some(banks);
        s.available = mask;
        s.hardware = hw;
        Ok(0)
    };
    let result = install();
    if result.is_err() {
        for (addr, size) in addresses.into_iter().zip(sizes) {
            if addr != 0 {
                let _ = p.munmap(addr, size);
            }
        }
    } else {
        crate::kprintln!(
            "[gpu-manager] package pid {} generation {} services {:#x} hardware {:#x}",
            p.pid,
            g,
            mask,
            hw
        );
        crate::input::push_display(g);
    }
    result
}

/// Bank `n` (scene, layer, tile) of the driver's picture `g`.
pub(super) fn bank(pid: u64, g: u64, n: u64) -> Option<Arc<Shm>> {
    let guard = STATE.lock();
    let s = guard
        .as_ref()
        .filter(|s| s.driver == pid && s.pic.generation == g)?;
    s.banks.as_ref()?.get(n as usize)?.clone()
}

/// Does driver `pid` have to publish its picture again?
pub(super) fn renew_wanted(pid: u64) -> bool {
    STATE
        .lock()
        .as_ref()
        .is_some_and(|s| s.driver == pid && s.renew)
}

/// Take that order (once). Nobody waits for its answer: the next picture
/// brings a new generation, and the desktop hears of it as of any other.
pub(super) fn take_renew(pid: u64) -> bool {
    STATE
        .lock()
        .as_mut()
        .filter(|s| s.driver == pid)
        .is_some_and(|s| core::mem::take(&mut s.renew))
}

fn move_to(pid: u64, x: u64, y: u64) -> KResult<u64> {
    {
        let mut guard = STATE.lock();
        let s = guard
            .as_mut()
            .filter(|s| s.available & CURSOR != 0)
            .ok_or(Errno::NoDev)?;
        let at = (x.min(s.pic.width - 1), y.min(s.pic.height - 1));
        if s.pointer.owner == Some(pid) && s.pointer.at == at {
            return Ok(0);
        }
        s.pointer.owner = Some(pid);
        s.pointer.at = at;
        s.pointer.waiting = true;
    }
    super::TO_DRIVER.wake_all();
    Ok(0)
}

pub(super) fn pointer_waits(pid: u64) -> bool {
    STATE
        .lock()
        .as_ref()
        .is_some_and(|s| s.driver == pid && s.pointer.waiting)
}

/// The newest position for driver `pid`, as order `id`.
pub(super) fn take_pointer(pid: u64, id: u64) -> Option<(u64, u64)> {
    let mut guard = STATE.lock();
    let s = guard
        .as_mut()
        .filter(|s| s.driver == pid && s.pointer.waiting)?;
    s.pointer.waiting = false;
    s.pointer.id = id;
    s.pointer.moves += 1;
    Some(s.pointer.at)
}

/// The driver could not do order `id`: if that was the pointer, there is
/// none any more, and the next move tells the desktop.
pub(super) fn pointer_failed(pid: u64, id: u64) {
    if let Some(s) = STATE
        .lock()
        .as_mut()
        .filter(|s| s.driver == pid && s.pointer.id == id)
    {
        s.available = rpc::remaining(s.available, CURSOR);
        s.pointer = Pointer::default();
    }
}

fn map(p: &Process, g: u64, layer: bool) -> KResult<u64> {
    let bank = {
        let guard = STATE.lock();
        let s = guard
            .as_ref()
            .filter(|s| s.pic.generation == g)
            .ok_or(Errno::Again)?;
        if layer {
            if s.owner != Some(p.pid) || s.layer || s.available & LAYER == 0 {
                return Err(Errno::Perm);
            }
        } else if s.owner.is_some() || s.available & SCENE == 0 {
            return Err(Errno::Busy);
        }
        s.banks
            .as_ref()
            .and_then(|b| b[layer as usize].clone())
            .ok_or(Errno::NoDev)?
    };
    let (addr, len) = p.mmap_file(bank)?;
    {
        let mut guard = STATE.lock();
        if let Some(s) = guard.as_mut()
            && s.pic.generation == g
            && s.available & SCENE != 0
            && p.pid == crate::input::owner()
        {
            if layer {
                s.layer = true;
            } else {
                s.owner = Some(p.pid);
            }
            drop(guard);
            crate::kprintln!(
                "[gpu-manager] pid {} maps the {} of generation {g}",
                p.pid,
                if layer { "layer" } else { "scene" }
            );
            return Ok(addr);
        }
    }
    let _ = p.munmap(addr, len);
    Err(Errno::Again)
}

fn finish(g: u64, bit: u64, result: KResult<u64>) -> KResult<u64> {
    let mut guard = STATE.lock();
    let s = guard
        .as_mut()
        .filter(|s| {
            s.pic.generation == g
                && s.owner == Some(crate::input::owner())
                && s.available & bit != 0
        })
        .ok_or(Errno::Again)?;
    match result {
        Ok(_) => {
            s.completed |= bit;
            s.counts[bit.trailing_zeros() as usize] += 1;
        }
        Err(Errno::Busy | Errno::Again) => {}
        Err(_) => {
            s.available = rpc::remaining(s.available, bit);
            s.failures += 1;
        }
    }
    result
}

fn command(p: &Process, cmd: u64, g: u64, a: u64, b: u64) -> KResult<u64> {
    if p.pid != crate::input::owner() || p.is_linux() {
        return Err(Errno::Perm);
    }
    let _serial = SUBMIT.lock();
    if p.pid != crate::input::owner() {
        return Err(Errno::Perm);
    }
    if matches!(
        cmd,
        gpu::MAP_SCENE | gpu::MAP_LAYER | gpu::START_TINT | gpu::END_TINT
    ) && (a != 0 || b != 0)
    {
        return Err(Errno::Inval);
    }
    if matches!(cmd, gpu::MAP_SCENE | gpu::MAP_LAYER) {
        return map(p, g, cmd == gpu::MAP_LAYER);
    }
    let (op, bit) = {
        let mut guard = STATE.lock();
        let s = guard
            .as_mut()
            .filter(|s| s.pic.generation == g && s.owner == Some(p.pid))
            .ok_or(Errno::Again)?;
        let op = match cmd {
            gpu::PRESENT_SCENE => rpc::PRESENT,
            gpu::COMPOSE_LAYER if s.layer => rpc::COMPOSE,
            gpu::START_TINT | gpu::END_TINT if s.available & TINT != 0 => {
                s.tint = cmd == gpu::START_TINT;
                return Ok(0);
            }
            gpu::TINT_SCENE if s.tint => rpc::BLEND,
            _ => return Err(Errno::OpNotSupp),
        };
        let bit = rpc::feature(op).ok_or(Errno::Inval)?;
        if s.available & bit == 0 {
            return Err(Errno::OpNotSupp);
        }
        rpc::Job::decode(op, a, b, s.pic.width, s.pic.height).ok_or(Errno::Inval)?;
        (op, bit)
    };
    finish(g, bit, super::ask_driver(p, op, a, b, Some(g)))
}

pub(super) fn can_fill(g: u64) -> bool {
    STATE.lock().as_ref().is_some_and(|s| {
        s.pic.generation == g && s.available & PAGE != 0 && s.owner == Some(crate::input::owner())
    })
}

fn fill(p: &Process, out: u64, layout: u64, color: u64) -> KResult<u64> {
    let (w, h, stride) = gpu::page_layout(layout, color).ok_or(Errno::Inval)?;
    if out == 0
        || out % 4 != 0
        || out
            .checked_add(stride * (h as u64 - 1) + w as u64 * 4)
            .is_none_or(|end| end > vmm::USER_END)
    {
        return Err(Errno::Fault);
    }
    // A disabled page service must fall back immediately, even while a
    // slow presentation is outstanding. A driver must never await itself.
    if !STATE.lock().as_ref().is_some_and(|s| {
        s.driver != p.pid && s.available & PAGE != 0 && s.owner == Some(crate::input::owner())
    }) {
        return Err(Errno::NoDev);
    }
    let _serial = SUBMIT.lock();
    let (g, tile) = {
        let guard = STATE.lock();
        let s = guard
            .as_ref()
            .filter(|s| {
                s.available & PAGE != 0
                    && s.owner == Some(crate::input::owner())
                    && s.driver != p.pid
            })
            .ok_or(Errno::NoDev)?;
        (
            s.pic.generation,
            s.banks
                .as_ref()
                .and_then(|v| v[2].clone())
                .ok_or(Errno::NoDev)?,
        )
    };
    // Four 1024-byte rows fit a page. No row straddles two frames.
    let row = |y: u32| {
        (phys_to_virt(tile.frames[(y / 4) as usize]) + u64::from(y % 4) * rpc::TILE_PITCH)
            as *mut u32
    };
    // SAFETY: the retained tile has 64 pages and the first word is in bounds.
    unsafe {
        row(0).write_volatile(!color as u32);
    }
    let fixed = (layout & 0xffff_ffff) | (rpc::TILE_PITCH << 32);
    if let Err(e) = super::ask_driver(p, rpc::FILL, fixed, color, Some(g)) {
        return finish(g, PAGE, Err(e));
    }
    // Validate the entire reply before writing any pixels. Copy only the
    // requested constant to prevent a racing writer changing a checked row.
    for y in 0..h {
        let ptr = row(y);
        for x in 0..w as usize {
            // SAFETY: validated dimensions <=256, tile retained through readback.
            if unsafe { ptr.add(x).read_volatile() } != color as u32 {
                return finish(g, PAGE, Err(Errno::Io));
            }
        }
    }
    if !can_fill(g) {
        return Err(Errno::Again);
    }
    if stride == u64::from(w) * 4 {
        user::solid_tile(out, w as usize * h as usize, color as u32)?;
        return finish(g, PAGE, Ok(0));
    }
    let pixels = [color as u32; 256];
    // SAFETY: initialized u32 row, length checked by page_layout.
    let bytes = unsafe { core::slice::from_raw_parts(pixels.as_ptr().cast(), w as usize * 4) };
    for y in 0..u64::from(h) {
        user::copy_to_user(out + y * stride, bytes)?;
    }
    finish(g, PAGE, Ok(0))
}

fn report() -> String {
    let guard = STATE.lock();
    let Some(s) = guard.as_ref().filter(|s| s.banks.is_some()) else {
        return String::from(
            "cursor software\nGPU service: display only (.sr has no registered compositor)\n",
        );
    };
    let pointer = match s.pointer.owner {
        Some(_) => format!("cursor by the card ({} updates)", s.pointer.moves),
        None => String::from("cursor software"),
    };
    let [present, layer, tint, page] = s.counts;
    format!(
        "{pointer}\nGPU service: registered .sr available={:#x} hardware={:#x} completed-hw={:#x}\nGPU done: present={present} layer={layer} tint={tint} page={page} failures={}\n",
        s.available,
        s.hardware,
        s.completed & s.hardware & s.available,
        s.failures
    )
}
