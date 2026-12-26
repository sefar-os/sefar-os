// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Sefar Kernel Graphics Interface (MKGI): display drivers run as programs,
//! outside the kernel (docs/mkgi-plan.md).
//!
//! A driver claims one display device (PCI class 03), maps that device's
//! memory BARs into itself (writable, never executable; registers
//! uncached, other BARs write-combining) and tells the kernel where the
//! picture is after it changes the mode. The kernel checks that picture
//! lies inside one of the claimed device's BARs. Nothing else of the
//! machine is mapped by the BAR syscall. The kernel knows no card: what
//! draws, copies and moves the pointer is in the driver, with memory for its
//! card only behind a remapping unit (gfx/dma.rs, kernel/src/iommu.rs).
//!
//! When the driver exits or is killed, the claim ends; the device keeps
//! showing the last mode set, and the last picture stays the one the
//! desktop uses (see `scanout`).
//!
//! Who may claim (step A): root and not sandboxed. Step B adds a check of
//! the driver package's signature (Sefar key only).

pub mod api;
pub mod apps;
mod dma;
mod manager;
mod packaged;

/// `gpu=auto` on a desktop: the drawing services of a signed driver are
/// used (gfx/packaged.rs). Otherwise it only shows the picture.
pub fn auto_requested() -> bool {
    let cmd = crate::boot::cmdline();
    crate::boot::cmdline_value(cmd, "gpu") == Some("auto")
        && crate::boot::cmdline_value(cmd, "mode") == Some("desktop")
        && crate::boot::cmdline_value(cmd, "display") != Some("firmware")
}

use crate::errno::{Errno, KResult};
use crate::pci::{self, Device};
use crate::process::Process;
use crate::sync::SpinLock;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// Where the driver's BARs are mapped: BAR `n` at `GFX_USER_BASE + n * GFX_BAR_SPAN`.
pub const GFX_USER_BASE: u64 = 0x2800_0000_0000;
pub const GFX_BAR_SPAN: u64 = 0x10_0000_0000; // 64 GiB apart
/// Larger BARs are refused (no display needs more for mode setting).
const MAX_BAR: u64 = 1 << 30;

#[derive(Clone, Copy)]
struct Claim {
    pid: u64,
    dev: Device,
    generation: u64,
    caps: Option<u64>,
    /// The card is behind its remapping unit, and its engine belongs to
    /// the driver (gfx/dma.rs).
    dma: bool,
    /// (physical base, size) of each memory BAR; size 0 = none.
    bars: [(u64, u64); 6],
}

static CLAIM: SpinLock<Option<Claim>> = SpinLock::new(None);

/// The picture set by a driver (physical address, width, height, pitch in
/// bytes), and a counter that grows with each change. None: the firmware's
/// (GOP) framebuffer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scanout {
    pub phys: u64,
    pub width: u64,
    pub height: u64,
    pub pitch: u64,
    pub generation: u64,
}

static SCANOUT: SpinLock<Option<Scanout>> = SpinLock::new(None);

/// The picture a driver set last, if any.
pub fn scanout() -> Option<Scanout> {
    *SCANOUT.lock()
}

/// The picture on the screen now: the one a driver set, else the
/// firmware's (GOP, generation 0). Its size, pitch and generation.
pub fn picture() -> Option<Scanout> {
    if let Some(s) = scanout() {
        return Some(s);
    }
    let fb = crate::boot::framebuffer()?;
    Some(Scanout {
        phys: fb.address as u64 - crate::memory::phys_to_virt(0),
        width: fb.width,
        height: fb.height,
        pitch: fb.pitch,
        generation: 0,
    })
}

/// Size of memory BAR `n` (0 if none or an I/O BAR), probed the standard
/// way with memory decoding off for the moment it takes.
fn bar_size(d: &Device, n: u8) -> u64 {
    let lo = pci::bar(d, n);
    if lo & 1 != 0 {
        return 0;
    }
    let is64 = (lo >> 1) & 3 == 2;
    let off = 0x10 + 4 * n;
    let cmd = pci::read32(d, 0x04);
    // Called under the CLAIM spin lock: interrupts are already off here.
    pci::write32(d, 0x04, cmd & !0b10);
    pci::write32(d, off, 0xFFFF_FFFF);
    let size_lo = pci::read32(d, off) & !0xF;
    pci::write32(d, off, lo);
    let mut mask = size_lo as u64;
    if is64 {
        let hi = pci::read32(d, off + 4);
        pci::write32(d, off + 4, 0xFFFF_FFFF);
        mask |= (pci::read32(d, off + 4) as u64) << 32;
        pci::write32(d, off + 4, hi);
    } else {
        mask |= 0xFFFF_FFFF_0000_0000;
    }
    pci::write32(d, 0x04, cmd);
    if mask & !0xF == 0 {
        return 0;
    }
    (!(mask & !0xF)).wrapping_add(1)
}

/// Does `[base, base+len)` touch memory the firmware calls RAM (or the
/// kernel, ACPI tables...)? The boot framebuffer is allowed.
pub(crate) fn touches_ram(base: u64, len: u64) -> bool {
    use crate::boot::memtype as t;
    let Some(map) = crate::boot::memmap() else {
        return true;
    };
    for e in map {
        if e.kind == t::FRAMEBUFFER || e.kind == t::RESERVED || e.kind == t::BAD {
            continue;
        }
        if base < e.base + e.length && e.base < base + len {
            return true;
        }
    }
    false
}

/// `GFX_CLAIM`: claim the display device at `bdf` (bus << 8 | dev << 3 |
/// func). Returns `vendor << 16 | device`.
pub fn claim(p: &Process, bdf: u64) -> KResult<u64> {
    if bdf > 0xFFFF {
        return Err(Errno::Inval);
    }
    // Only a driver the kernel started from a package signed with the
    // Sefar OS key, and only for its own card: root alone is not enough.
    if p.sandbox.lock().driver_for != Some(bdf as u16) {
        return Err(Errno::Perm);
    }
    let (bus, dev, func) = ((bdf >> 8) as u8, ((bdf >> 3) & 0x1f) as u8, (bdf & 7) as u8);
    let d = pci::function(bus, dev, func).ok_or(Errno::NoEnt)?;
    if d.class != 0x03 {
        return Err(Errno::Inval);
    }
    let mut c = CLAIM.lock();
    if let Some(old) = c.as_ref() {
        // A driver that died left its claim; anyone else waits for that.
        if crate::process::get(old.pid).is_some() {
            return Err(Errno::Busy);
        }
    }
    let mut bars = [(0u64, 0u64); 6];
    let mut n = 0u8;
    while n < 6 {
        let lo = pci::bar(&d, n);
        let is64 = lo & 1 == 0 && (lo >> 1) & 3 == 2;
        if let Some(base) = pci::mem_bar(&d, n) {
            let size = bar_size(&d, n);
            if base != 0 && size != 0 && size <= MAX_BAR && !touches_ram(base, size) {
                bars[n as usize] = (base, size);
            }
        }
        n += if is64 { 2 } else { 1 };
    }
    pci::enable_mmio_only(&d);
    *c = Some(Claim {
        pid: p.pid,
        dev: d,
        generation: 0,
        caps: None,
        dma: false,
        bars,
    });
    drop(c);
    crate::audit::record(
        p,
        &alloc::format!(
            "display driver claimed {:02x}:{:02x}.{} ({:04x}:{:04x})",
            bus,
            dev,
            func,
            d.vendor,
            d.device
        ),
    );
    Ok((d.vendor as u64) << 16 | d.device as u64)
}

fn own_claim(p: &Process) -> KResult<Claim> {
    match *CLAIM.lock() {
        Some(c) if c.pid == p.pid => Ok(c),
        _ => Err(Errno::Perm),
    }
}

/// `GFX_MAP_BAR`: map BAR `n` of the claimed device into the caller.
/// `wc` = write-combining (pictures); otherwise uncached (registers).
/// Returns the address; writes the size to `size_out`.
pub fn map_bar(p: &Process, n: u64, wc: bool, size_out: u64) -> KResult<u64> {
    use crate::memory::vmm::flags as f;
    let c = own_claim(p)?;
    let (base, size) = *c.bars.get(n as usize).ok_or(Errno::Inval)?;
    if size == 0 {
        return Err(Errno::Inval);
    }
    crate::syscall::user::put_u64s(size_out, &[size])?;
    let virt = GFX_USER_BASE + n * GFX_BAR_SPAN;
    let cache = if wc {
        f::WRITE_THROUGH // PAT entry 1: write-combining
    } else {
        f::CACHE_DISABLE | f::WRITE_THROUGH
    };
    let fl = f::WRITABLE | f::NO_EXECUTE | f::USER | f::NOT_OWNED | cache;
    let mut space = p.space.lock();
    let mut off = 0;
    while off < size {
        if space.translate(virt + off).is_none() {
            space
                .map_4k(virt + off, base + off, fl)
                .map_err(|_| Errno::NoMem)?;
        }
        off += crate::memory::PAGE_SIZE;
    }
    Ok(virt)
}

/// `GFX_SET_SCANOUT`: the picture is now `width` x `height`, `pitch` bytes
/// a line, 32 bits a pixel, at `offset` in BAR `n`. It must fit in that BAR.
pub fn set_scanout(p: &Process, n: u64, offset: u64, wh: u64, pitch: u64) -> KResult<u64> {
    let c = own_claim(p)?;
    let (base, size) = *c.bars.get(n as usize).ok_or(Errno::Inval)?;
    let (width, height) = (wh >> 32, wh & 0xFFFF_FFFF);
    if size == 0
        || width == 0
        || height == 0
        || width > 16384
        || height > 16384
        || pitch < width * 4
        || pitch % 4 != 0
    {
        return Err(Errno::Inval);
    }
    let bytes = pitch.checked_mul(height).ok_or(Errno::Inval)?;
    if offset.checked_add(bytes).is_none_or(|end| end > size) {
        return Err(Errno::Inval);
    }
    manager::retire();
    let mut claim = CLAIM.lock();
    let owner = claim
        .as_mut()
        .filter(|v| v.pid == p.pid)
        .ok_or(Errno::Perm)?;
    let mut s = SCANOUT.lock();
    let generation = s.map_or(1, |x| x.generation + 1);
    let picture = Scanout {
        phys: base + offset,
        width,
        height,
        pitch,
        generation,
    };
    *s = Some(picture);
    owner.generation = generation;
    owner.caps = None;
    drop(s);
    drop(claim);
    crate::lockup::picture(&picture);
    crate::memory::usage::sample(5);
    manager::configure(c, picture);
    crate::memory::usage::sample(6);
    crate::kprintln!(
        "[gfx] picture {}x{} (pitch {}) from pid {}",
        width,
        height,
        pitch,
        p.pid
    );
    // The desktop draws into the old picture until it takes the new one.
    crate::input::push_display(generation);
    Ok(generation)
}

/// A process ended: if it was the display driver, its claim ends.
/// The modes the driver offers (width, height), at most `MAX_MODES`.
static MODES: SpinLock<alloc::vec::Vec<(u32, u32)>> = SpinLock::new(alloc::vec::Vec::new());
const MAX_MODES: usize = 32;

/// `GFX_MODES` (the driver): its modes, `n` words `w << 32 | h` at `list`.
/// Shown in /proc/sefar-display; they go when the driver ends.
pub fn set_modes(p: &Process, list: u64, n: u64) -> KResult<u64> {
    own_claim(p)?;
    if n as usize > MAX_MODES {
        return Err(Errno::Inval);
    }
    let bytes = crate::syscall::user::copy_from_user(list, n as usize * 8)?;
    let mut modes = alloc::vec::Vec::with_capacity(n as usize);
    for c in bytes.as_chunks::<8>().0 {
        let w = u64::from_le_bytes(*c);
        let (wd, ht) = ((w >> 32) as u32, w as u32);
        if wd == 0 || ht == 0 || wd > 16384 || ht > 16384 {
            return Err(Errno::Inval);
        }
        modes.push((wd, ht));
    }
    *MODES.lock() = modes;
    Ok(0)
}

pub fn release_cursor(pid: u64) {
    if let Ok(d) = manager::current() {
        (d.release)(pid);
    }
}

pub fn process_exited(pid: u64) {
    apps::process_exited(pid);
    let mut c = CLAIM.lock();
    if c.is_some_and(|x| x.pid == pid) {
        *c = None;
        drop(c);
        manager::retire();
        // Not even a driver that died in the middle of a job leaves its
        // card with memory that others will use.
        crate::iommu::take_all();
        apps::driver_gone(pid);
        MODES.lock().clear();
        crate::kprintln!(
            "[gfx] display driver pid {} ended; the last picture stays",
            pid
        );
    }
}

/// The claimed device and driver, for /proc/sefar-display.
pub fn describe() -> alloc::string::String {
    let mut s = alloc::string::String::new();
    let owner = CLAIM.lock().as_ref().map(|c| c.pid);
    if let Some((pid, name)) = &*PACKAGE.lock()
        && owner == Some(*pid)
    {
        s.push_str(&format!("package {name}\n"));
    }
    match *CLAIM.lock() {
        Some(c) => s.push_str(&alloc::format!(
            "driver pid {}\ndevice {:02x}:{:02x}.{} {:04x}:{:04x}\n",
            c.pid,
            c.dev.bus,
            c.dev.dev,
            c.dev.func,
            c.dev.vendor,
            c.dev.device
        )),
        None => s.push_str("driver none\n"),
    }
    // The key display drivers must be signed with (the installer checks it
    // before copying one; the kernel again before starting it).
    s.push_str(&alloc::format!(
        "system key {}\n",
        sefar_package::fingerprint(SYSTEM_KEY)
    ));
    match scanout() {
        Some(x) => s.push_str(&alloc::format!(
            "picture {}x{} pitch {} generation {}\n",
            x.width,
            x.height,
            x.pitch,
            x.generation
        )),
        None => s.push_str("picture firmware\n"),
    }
    if let Some(c) = *CLAIM.lock()
        && let Some(caps) = c.caps
    {
        let copy = if caps & sefar_gpu::HARDWARE_COPY != 0 {
            "hardware"
        } else if caps & sefar_gpu::COPY_RECT != 0 {
            "software"
        } else {
            "none"
        };
        s.push_str(&format!(
            "gpu api v1 generation {} copy {copy}\n",
            c.generation
        ));
    }
    if let Ok(d) = manager::current() {
        s.push_str(&(d.report)());
    } else {
        s.push_str("cursor software\n");
    }
    if auto_requested() {
        s.push_str(&format!(
            "GPU page fill requests: {}\n",
            manager::requests()
        ));
        let m = crate::memory::pmm::stats();
        let h = crate::memory::heap::stats();
        s.push_str(&format!(
            "RAM: {} / {} MiB used, kernel heap {} MiB live / {} MiB mapped\n",
            (m.total_pages - m.free_pages) / 256,
            m.total_pages / 256,
            h.used >> 20,
            h.mapped >> 20
        ));
    }
    s.push_str(&crate::iommu::report());
    let modes = MODES.lock();
    if !modes.is_empty() {
        s.push_str("modes");
        for (w, h) in modes.iter() {
            s.push_str(&alloc::format!(" {}x{}", w, h));
        }
        s.push('\n');
    }
    drop(modes);
    let b = BRIGHTNESS.load(Ordering::SeqCst);
    if b != 0 {
        s.push_str(&alloc::format!("brightness {}\n", b));
    }
    s.push_str(&crate::backlight::report());
    // The mode the computer started in (to go back to it).
    if let Some(fb) = crate::boot::framebuffer() {
        s.push_str(&alloc::format!("firmware {}x{}\n", fb.width, fb.height));
    }
    s
}

// ---- Requests from the desktop to the driver (GFX_REQUEST / GFX_NEXT) ----

use crate::sched::WaitQueue;
use core::sync::atomic::{AtomicU64, Ordering};

/// Request kinds.
pub mod op {
    /// Set the mode `w` x `h` (32 bits a pixel).
    pub const SET_MODE: u64 = 1;
    /// Set the screen's backlight to `w` percent (1 to 100; `h` 0).
    /// docs/intel-gpu-plan.md, stage 2.
    pub const SET_BRIGHTNESS: u64 = 2;
    pub const CURSOR: u64 = 3;
}

/// The last brightness a driver took (percent), 0 when none was set yet.
static BRIGHTNESS: AtomicU64 = AtomicU64::new(0);

struct Request {
    driver: u64,
    generation: Option<u64>,
    caller: u64,
    id: u64,
    op: u64,
    w: u64,
    h: u64,
    taken: bool,
    answer: Option<u64>,
}

static REQUEST: SpinLock<Option<Request>> = SpinLock::new(None);
static NEXT_ID: AtomicU64 = AtomicU64::new(1);
/// The driver waits here for a request; the asker for the answer.
static TO_DRIVER: WaitQueue = WaitQueue::new();
static TO_ASKER: WaitQueue = WaitQueue::new();
/// A driver that does not take or answer a request in this time is stopped.
const WATCHDOG_TICKS: u64 = 1500;

/// `GFX_REQUEST`: ask the driver (the display owner, or root unsandboxed).
/// Blocks until it answers. A driver silent for 15 s is stopped (watchdog).
pub fn request(p: &Process, kind: u64, w: u64, h: u64) -> KResult<u64> {
    if crate::input::owner() != p.pid && !p.sandbox.lock().is_admin() {
        return Err(Errno::Perm);
    }
    if kind == op::CURSOR {
        // The pointer belongs to the screen's owner alone, root or not.
        if crate::input::owner() != p.pid {
            return Err(Errno::Perm);
        }
        return (manager::current()?.move_to)(p.pid, w, h);
    }
    let valid = match kind {
        op::SET_MODE => w != 0 && h != 0 && w <= 16384 && h <= 16384,
        op::SET_BRIGHTNESS => (1..=100).contains(&w) && h == 0,
        _ => false,
    };
    if !valid {
        return Err(Errno::Inval);
    }
    // Brightness goes through ACPI where the machine has it
    // (kernel/src/backlight.rs); the driver is asked as well, and its
    // answer only counts when ACPI could not do it.
    if kind == op::SET_BRIGHTNESS && crate::backlight::request(w) {
        crate::audit::record(p, &alloc::format!("brightness {}%: through ACPI", w));
        BRIGHTNESS.store(w, Ordering::SeqCst);
        if CLAIM.lock().is_some() {
            let _ = ask_driver(p, kind, w, h, None);
        }
        return Ok(0);
    }
    ask_driver(p, kind, w, h, None)
}

/// Pass a checked request to the driver and wait for its answer.
fn ask_driver(p: &Process, kind: u64, w: u64, h: u64, generation: Option<u64>) -> KResult<u64> {
    let driver;
    let id = NEXT_ID.fetch_add(1, Ordering::SeqCst);
    // A mode or the backlight waits for the drawing job in the slot; a
    // drawing job does not wait for a mode (its picture is about to go).
    if sefar_gpu::provider::feature(kind).is_none() {
        let end = crate::time::ticks() + 100;
        while REQUEST.lock().is_some() && crate::time::ticks() < end {
            crate::time::sleep_ms(1);
        }
    }
    {
        let mut r = REQUEST.lock();
        if r.is_some() {
            return Err(Errno::Busy);
        }
        let claim = CLAIM.lock().ok_or(Errno::NoDev)?;
        if let Some(g) = generation {
            if kind == sefar_gpu::DRIVER_COPY {
                api::validate(claim, g, w, h)?;
            } else if sefar_gpu::provider::feature(kind).is_none()
                || claim.generation != g
                || g == 0
            {
                return Err(Errno::Again);
            }
        }
        driver = claim.pid;
        *r = Some(Request {
            driver,
            generation,
            caller: p.pid,
            id,
            op: kind,
            w,
            h,
            taken: false,
            answer: None,
        });
    }
    TO_DRIVER.wake_all();
    // A stalled render must not block the compositor for the mode-set budget.
    let budget = if sefar_gpu::provider::feature(kind).is_some() {
        50
    } else {
        WATCHDOG_TICKS
    };
    let deadline = crate::time::ticks() + budget;
    loop {
        let answered = || {
            REQUEST
                .lock()
                .as_ref()
                .is_none_or(|r| r.id != id || r.answer.is_some())
        };
        TO_ASKER.wait_unless(10, answered);
        let mut r = REQUEST.lock();
        if let Some(a) = r.as_ref().filter(|r| r.id == id).and_then(|r| r.answer) {
            *r = None;
            if a == 0 && kind == op::SET_BRIGHTNESS {
                BRIGHTNESS.store(w, Ordering::SeqCst);
            }
            return if a == 0 { Ok(0) } else { Err(Errno::Inval) };
        }
        let gone = !CLAIM.lock().is_some_and(|c| c.pid == driver);
        if gone {
            *r = None;
            return Err(Errno::NoDev);
        }
        // Nobody waits any more: not the driver's failure.
        if p.killed.load(Ordering::SeqCst) {
            *r = None;
            return Err(Errno::Again);
        }
        if crate::time::ticks() >= deadline {
            *r = None;
            drop(r);
            stop_silent(p, driver, budget);
            return Err(Errno::TimedOut);
        }
    }
}

/// A driver that took a request and does not answer.
fn stop_silent(p: &Process, driver: u64, ticks: u64) {
    crate::audit::record(
        p,
        &format!("display driver pid {driver} did not answer in {ticks} ticks: stopped"),
    );
    if let Some(d) = crate::process::get(driver) {
        crate::process::kill(&d);
    }
}

/// `GFX_NEXT` (the driver): answer request `prev` with `result` (0 = done;
/// `prev` 0 = nothing to answer), then wait for the next one and write
/// `id, op, w, h` to `out`. Returns the id.
pub fn next(p: &Process, prev: u64, result: u64, out: u64) -> KResult<u64> {
    own_claim(p)?;
    if prev != 0 {
        if let Some(r) = REQUEST
            .lock()
            .as_mut()
            .filter(|r| r.id == prev && r.driver == p.pid && r.taken)
        {
            r.answer = Some(result);
        }
        apps::answer(p.pid, prev, result);
        TO_ASKER.wake_all();
        if result != 0 {
            packaged::pointer_failed(p.pid, prev);
        }
    }
    loop {
        // Before a drawing job: it is quick, and the hand sees any delay.
        let id = NEXT_ID.fetch_add(1, Ordering::SeqCst);
        if let Some((x, y)) = packaged::take_pointer(p.pid, id) {
            let words = [id, sefar_gpu::provider::MOVE_POINTER, x, y];
            crate::syscall::user::put_u64s(out, &words)?;
            return Ok(id);
        }
        {
            let mut g = REQUEST.lock();
            if let Some(r) = g.as_mut().filter(|r| !r.taken && r.driver == p.pid) {
                if let Some(generation) = r.generation {
                    let c = own_claim(p)?;
                    // FILL only touches the private scratch tile. A native
                    // renderer can submit it without owning the screen.
                    let allowed = if r.op == sefar_gpu::provider::FILL {
                        packaged::can_fill(generation)
                    } else {
                        crate::input::owner() == r.caller
                    };
                    if !allowed || c.generation != generation {
                        r.answer = Some(1);
                        r.taken = true;
                        drop(g);
                        TO_ASKER.wake_all();
                        continue;
                    }
                }
                r.taken = true;
                let words = [r.id, r.op, r.w, r.h];
                drop(g);
                crate::syscall::user::put_u64s(out, &words)?;
                return Ok(words[0]);
            }
        }
        if p.killed.load(Ordering::SeqCst) {
            return Err(Errno::Intr);
        }
        if packaged::take_renew(p.pid) {
            let id = NEXT_ID.fetch_add(1, Ordering::SeqCst);
            crate::syscall::user::put_u64s(out, &[id, sefar_gpu::provider::RENEW, 0, 0])?;
            return Ok(id);
        }
        // Programs come after everything the desktop asks for.
        if let Some(words) = apps::next(p.pid, id) {
            crate::syscall::user::put_u64s(out, &words)?;
            return Ok(id);
        }
        TO_DRIVER.wait_unless(100, || {
            packaged::renew_wanted(p.pid)
                || packaged::pointer_waits(p.pid)
                || apps::waits(p.pid)
                || REQUEST
                    .lock()
                    .as_ref()
                    .is_some_and(|r| !r.taken && r.driver == p.pid)
        });
    }
}

/// The display driver started last: its process, its name and version.
static PACKAGE: SpinLock<Option<(u64, String)>> = SpinLock::new(None);

/// The public half of the Sefar OS key, written by `make syskey` from the
/// owner's ~/.sefar/system.key (or a build's own key in build/, on a
/// computer without it). Only drivers it signed run.
pub const SYSTEM_KEY: &[u8; 32] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../build/system.pub"));

/// The user id display drivers run as: not root, so they read no one's
/// files (and no file is theirs).
const DRIVER_UID: u32 = 65534;

/// `driver_start(path, arg)`: start the display driver packaged in `path`
/// (docs/display-step-b-plan.md). The kernel itself checks, every time:
/// the package's signature, that the Sefar OS key made it, that it is a
/// display driver, and that this computer has one of its cards. The
/// program runs from the checked bytes (never read again from the file),
/// as a child of the caller, without root, writing nothing, with no
/// network and starting nothing; it may claim only that card. `arg`
/// (optional, may be empty) is its one argument. Root, not sandboxed.
pub fn driver_start(p: &Process, path: &str, arg: u64, arg_len: u64) -> KResult<u64> {
    if !p.sandbox.lock().is_admin() {
        return Err(Errno::Perm);
    }
    let arg = if arg_len == 0 {
        String::new()
    } else {
        if arg_len > 256 {
            return Err(Errno::Inval);
        }
        let raw = crate::syscall::user::copy_from_user(arg, arg_len as usize)?;
        String::from_utf8(raw).map_err(|_| Errno::Inval)?
    };
    let data = crate::fs::read_file(path)?;
    let refuse = |why: &str, e: Errno| {
        crate::audit::record(p, &format!("display driver refused: {path}: {why}"));
        Err(e)
    };
    let pkg = match sefar_package::open(&data) {
        Ok(pkg) => pkg,
        Err(sefar_package::Error::BadSignature) => {
            return refuse(
                "its signature does not match (changed after signing)",
                Errno::Acces,
            );
        }
        Err(_) => return refuse("not a .sr package, or damaged", Errno::Inval),
    };
    if &pkg.key != SYSTEM_KEY {
        return refuse(
            &format!(
                "signed by the key {}, not the Sefar OS key",
                sefar_package::fingerprint(&pkg.key)
            ),
            Errno::Acces,
        );
    }
    let m = match sefar_manifest::parse(pkg.manifest) {
        Ok(m) if m.kind == sefar_manifest::Kind::DisplayDriver => m,
        Ok(m) if m.kind == sefar_manifest::Kind::AudioService => {
            return audio_service_start(p, &m, pkg.program);
        }
        _ => return refuse("not a display driver", Errno::Inval),
    };
    // Of two equal cards, the one with the screen.
    let screen = pci::screen_card();
    let mut cards = pci::scan();
    cards.retain(|d| d.class == 0x03 && m.devices().contains(&(d.vendor, d.device)));
    let at = |d: &Device| (d.bus, d.dev, d.func);
    let Some(d) = cards
        .iter()
        .find(|d| screen == Some(at(d)))
        .or(cards.first())
        .copied()
    else {
        return refuse("none of its cards is in this computer", Errno::NoDev);
    };
    let bdf = (d.bus as u16) << 8 | (d.dev as u16) << 3 | d.func as u16;
    let sandbox = crate::process::Sandbox {
        caps: 0,
        write_roots: Some(Vec::new()),
        read_roots: None,
        uid: DRIVER_UID,
        fs_as: None,
        spawn_as: None,
        driver_for: Some(bdf),
        audio: false,
        jit: false,
        card: false,
    };
    let name = format!("/lib/drivers/{}", m.id);
    let mut argv = alloc::vec![m.id];
    if !arg.is_empty() {
        argv.push(arg.as_str());
    }
    let child = crate::process::spawn_image(
        p.pid,
        &name,
        pkg.program,
        &argv,
        crate::process::console_fds(),
        sandbox,
    )?;
    *PACKAGE.lock() = Some((child.pid, format!("{} {}", m.id, m.version)));
    crate::audit::record(
        p,
        &format!(
            "display driver {} {} started for the card {:04x}:{:04x} (pid {})",
            m.id, m.version, d.vendor, d.device, child.pid
        ),
    );
    Ok(child.pid)
}

/// The sound service (docs/audio-plan.md, audio 2), already checked by
/// `driver_start`: signed with the Sefar OS key, kind "audio-service". It
/// runs as the driver user, with no network and starting nothing, writing
/// only under /run/audio (its socket), and may write to the sound card's
/// stream. Refused when this computer has no sound card the kernel drives.
fn audio_service_start(p: &Process, m: &sefar_manifest::Manifest, program: &[u8]) -> KResult<u64> {
    if !crate::drivers::hda::present() {
        crate::audit::record(p, &format!("audio service {} refused: no sound card", m.id));
        return Err(Errno::NoDev);
    }
    let sandbox = crate::process::Sandbox {
        caps: crate::process::cap::FS_WRITE,
        write_roots: Some(alloc::vec![alloc::vec![
            String::from("run"),
            String::from("audio")
        ]]),
        read_roots: None,
        uid: DRIVER_UID,
        fs_as: None,
        spawn_as: None,
        driver_for: None,
        audio: true,
        jit: false,
        card: false,
    };
    let child = crate::process::spawn_image(
        p.pid,
        &format!("/lib/services/{}", m.id),
        program,
        &[m.id],
        crate::process::console_fds(),
        sandbox,
    )?;
    crate::audit::record(
        p,
        &format!(
            "audio service {} {} started (pid {})",
            m.id, m.version, child.pid
        ),
    );
    Ok(child.pid)
}
