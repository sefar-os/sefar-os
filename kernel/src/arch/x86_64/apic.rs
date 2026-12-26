// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Local APIC (per-CPU interrupt controller + timer) and IOAPIC (routes
//! device IRQs to CPUs).

use crate::acpi::Madt;
use crate::kprintln;
use crate::memory::vmm::map_mmio;
use crate::smp::MAX_CPUS;
use crate::time::TICK_US;
use core::sync::atomic::{AtomicU64, Ordering};

pub const VECTOR_TIMER: u8 = 0x20;
pub const VECTOR_KEYBOARD: u8 = 0x21;
pub const VECTOR_MOUSE: u8 = 0x2C;
pub const VECTOR_NET: u8 = 0x30;
pub const VECTOR_DISK: u8 = 0x31;
pub const VECTOR_SERIAL: u8 = 0x24;
pub const VECTOR_SCI: u8 = 0x29;
/// Sent to an idle CPU so it runs a thread made ready elsewhere at once.
pub const VECTOR_RESCHED: u8 = 0x40;
pub const VECTOR_SPURIOUS: u8 = 0xFF;

pub const TIMER_HZ: u64 = 100;

const REG_ID: u64 = 0x20;
const REG_EOI: u64 = 0xB0;
const REG_SPURIOUS: u64 = 0xF0;
const REG_LVT_TIMER: u64 = 0x320;
const REG_TIMER_INITIAL: u64 = 0x380;
const REG_TIMER_CURRENT: u64 = 0x390;
const REG_TIMER_DIVIDE: u64 = 0x3E0;

static LAPIC_BASE: AtomicU64 = AtomicU64::new(0);
static IOAPIC_BASE: AtomicU64 = AtomicU64::new(0);
static IOAPIC_GSI_BASE: AtomicU64 = AtomicU64::new(0);
static TIMER_TICKS_PER_10MS: AtomicU64 = AtomicU64::new(0);
static TIMER_INITIAL: AtomicU64 = AtomicU64::new(0);

fn lapic_write(reg: u64, v: u32) {
    // SAFETY: LAPIC_BASE is the mapped LAPIC MMIO window; `reg` is a valid
    // register offset. Volatile, 32-bit access as required by the SDM.
    unsafe { core::ptr::write_volatile((LAPIC_BASE.load(Ordering::Relaxed) + reg) as *mut u32, v) };
}

fn lapic_read(reg: u64) -> u32 {
    // SAFETY: as for `lapic_write`.
    unsafe { core::ptr::read_volatile((LAPIC_BASE.load(Ordering::Relaxed) + reg) as *const u32) }
}

fn ioapic_write(reg: u32, v: u32) {
    let base = IOAPIC_BASE.load(Ordering::Relaxed);
    // SAFETY: IOREGSEL (base) / IOWIN (base + 0x10) of the mapped IOAPIC.
    // Callers hold interrupts off (init only), so the pair is not split.
    unsafe {
        core::ptr::write_volatile(base as *mut u32, reg);
        core::ptr::write_volatile((base + 0x10) as *mut u32, v);
    }
}

fn ioapic_mask_all() {
    // SAFETY: as in `ioapic_write`; register 1 is the version, with the
    // number of the last pin in bits 16 to 23.
    let last = unsafe {
        let base = IOAPIC_BASE.load(Ordering::Relaxed);
        core::ptr::write_volatile(base as *mut u32, 1);
        core::ptr::read_volatile((base + 0x10) as *const u32) >> 16 & 0xFF
    };
    for pin in 0..=last {
        ioapic_write(0x10 + 2 * pin, 1 << 16);
    }
}

/// Signal end-of-interrupt to the local APIC.
pub fn eoi() {
    lapic_write(REG_EOI, 0);
}

pub fn lapic_id() -> u8 {
    (lapic_read(REG_ID) >> 24) as u8
}

pub fn init(madt: &Madt) {
    if madt.has_8259 {
        super::pic::disable();
    }
    LAPIC_BASE.store(map_mmio(madt.lapic_address, 0x1000), Ordering::Relaxed);
    // Software-enable the LAPIC with the spurious vector.
    lapic_write(REG_SPURIOUS, 0x100 | VECTOR_SPURIOUS as u32);

    let io = madt.io_apics.first().expect("no IOAPIC in MADT");
    IOAPIC_BASE.store(map_mmio(io.address, 0x1000), Ordering::Relaxed);
    IOAPIC_GSI_BASE.store(io.gsi_base as u64, Ordering::Relaxed);
    // Sefar Boot leaves the firmware's routes as they are (Limine masks
    // them): no device may interrupt with the firmware's vectors.
    if crate::boot::by_sefar_boot() {
        ioapic_mask_all();
    }
    kprintln!(
        "[apic] LAPIC id {} enabled, IOAPIC {} at {:#x}",
        lapic_id(),
        io.id,
        io.address
    );
}

/// Route an ISA IRQ through the IOAPIC to `vector` on this CPU.
pub fn route_isa_irq(madt: &Madt, irq: u8, vector: u8) {
    route(madt.isa_irq(irq), vector);
}

/// Route the ACPI SCI: the MADT's override if there is one, else level
/// triggered and active low, as the ACPI specification says.
pub fn route_sci(madt: &Madt, irq: u8, vector: u8) {
    let o = madt
        .overrides
        .iter()
        .copied()
        .find(|o| o.irq == irq)
        .unwrap_or(crate::acpi::Override {
            irq,
            gsi: irq as u32,
            active_low: true,
            level_triggered: true,
        });
    route(o, vector);
}

fn route(o: crate::acpi::Override, vector: u8) {
    let pin = o.gsi - IOAPIC_GSI_BASE.load(Ordering::Relaxed) as u32;
    let low = vector as u32 | ((o.active_low as u32) << 13) | ((o.level_triggered as u32) << 15);
    ioapic_write(0x10 + 2 * pin + 1, (lapic_id() as u32) << 24);
    ioapic_write(0x10 + 2 * pin, low);
    kprintln!(
        "[apic] ISA IRQ{} -> GSI {} -> vector {:#x}",
        o.irq,
        o.gsi,
        vector
    );
}

/// Calibrate the LAPIC timer against the PIT, then run it periodically.
pub fn start_timer() {
    lapic_write(REG_TIMER_DIVIDE, 0b0011); // divide by 16
    lapic_write(REG_LVT_TIMER, 1 << 16); // masked, one-shot while calibrating
    let mut tsc0 = 0;
    super::pit::wait_ms(10, || {
        lapic_write(REG_TIMER_INITIAL, u32::MAX);
        tsc0 = crate::time::rdtsc();
    });
    let ticks = (u32::MAX - lapic_read(REG_TIMER_CURRENT)) as u64;
    crate::time::set_tsc_rate(crate::time::rdtsc() - tsc0, 10_000);
    NEXT_TICK[0].store(TICK_US, Ordering::Relaxed);
    lapic_write(REG_TIMER_INITIAL, 0);
    TIMER_TICKS_PER_10MS.store(ticks, Ordering::Relaxed);

    let per_tick = ticks * 100 / TIMER_HZ;
    TIMER_INITIAL.store(per_tick, Ordering::Relaxed);
    lapic_write(REG_LVT_TIMER, VECTOR_TIMER as u32 | (1 << 17)); // periodic
    lapic_write(REG_TIMER_INITIAL, per_tick as u32);
    kprintln!(
        "[apic] timer: {} ticks/10ms, periodic {} Hz",
        ticks,
        TIMER_HZ
    );
}

// Every CPU's timer always runs periodically, so that it cannot be left
// without one. For a wait that ends between two ticks its period is made
// shorter; the next interrupt sets it for the next tick again.

/// When each CPU's next tick is due (`uptime_us`); 0 on one that has not had
/// any yet.
static NEXT_TICK: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
/// When each CPU's timer interrupts next.
static NEXT_SHOT: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
/// No CPU is interrupted more often than this, whatever programs ask for.
const LEAST_US: u64 = 250;
/// The two clocks were calibrated together but are not one: a little late
/// rather than a little early, which would need a second interrupt.
const MARGIN_US: u64 = 20;

/// When a timer set at `now` for `at` interrupts.
fn shot(now: u64, at: u64) -> u64 {
    now + (at.saturating_sub(now) + MARGIN_US).clamp(LEAST_US, TICK_US)
}

/// Make CPU `cpu`, this one, take its timer interrupt at `shot`.
fn set_shot(cpu: usize, now: u64, shot: u64) {
    let count = TIMER_TICKS_PER_10MS.load(Ordering::Relaxed) * (shot - now) / 10_000;
    NEXT_SHOT[cpu].store(shot, Ordering::Relaxed);
    lapic_write(REG_TIMER_INITIAL, count.max(1) as u32);
}

/// First thing in CPU `cpu`'s timer interrupt: set the timer for the next
/// tick. True if this interrupt is a tick, false if it only ends a wait.
pub fn timer_fired(cpu: usize) -> bool {
    let now = crate::time::uptime_us();
    let due = NEXT_TICK[cpu].load(Ordering::Relaxed);
    let tick = now >= due;
    let next = if tick {
        // On CPU 0 with the clock's ticks, on the others spread between
        // them. Many threads wake at a tick and run for a moment: a CPU
        // that counts just then would take them for busy.
        let apart = cpu as u64 * TICK_US / crate::smp::online().max(cpu + 1) as u64;
        (now + TICK_US - apart) / TICK_US * TICK_US + apart
    } else {
        due
    };
    NEXT_TICK[cpu].store(next, Ordering::Relaxed);
    set_shot(cpu, now, shot(now, next));
    tick
}

/// A thread sleeps until `at`: unless some CPU's timer interrupts by then
/// anyway, this one's will. It is only ever set sooner, never later, or
/// many short waits in a row would put off this CPU's ticks. Interrupts are
/// off and the scheduler is locked. Each timer interrupt asks this again.
pub fn look_at(cpu: usize, now: u64, at: u64) {
    let shot = shot(now, at);
    let next = |s: &AtomicU64| s.load(Ordering::Relaxed);
    let others = NEXT_SHOT.iter().take(crate::smp::online());
    if shot < next(&NEXT_SHOT[cpu]) && !others.map(next).any(|s| s > now && s <= shot) {
        set_shot(cpu, now, shot);
    }
}

/// Send an NMI to this CPU (used by tests).
#[cfg_attr(not(feature = "ktest"), allow(dead_code))]
pub fn self_nmi() {
    // ICR: delivery mode NMI (0b100 << 8), destination shorthand "self".
    lapic_write(0x300, (0b100 << 8) | (0b01 << 18));
}

/// Send an NMI to CPU `lapic`, which takes it with interrupts off too. Waits
/// at most 1 ms for an earlier IPI: this is for a system that has stopped.
/// Interrupts are off here.
pub fn send_nmi(lapic: u8) {
    let start = crate::time::now_us();
    while lapic_read(0x300) & (1 << 12) != 0 && crate::time::now_us() - start < 1000 {
        core::hint::spin_loop();
    }
    lapic_write(0x310, (lapic as u32) << 24);
    lapic_write(0x300, (1 << 14) | (0b100 << 8));
}

/// Interrupt the CPU whose local APIC id is `lapic` with `vector`
/// (fixed delivery, physical destination).
pub fn send_ipi(lapic: u8, vector: u8) {
    // Wait while an earlier IPI from this CPU is still being sent.
    while lapic_read(0x300) & (1 << 12) != 0 {
        core::hint::spin_loop();
    }
    lapic_write(0x310, (lapic as u32) << 24);
    lapic_write(0x300, vector as u32);
}

/// Send `command` (delivery mode, level, vector) to CPU `lapic` and wait
/// until it is accepted. Interrupts are off meanwhile: a handler that sends
/// an IPI of its own must not come between the two register writes.
fn send_command(lapic: u8, command: u32) {
    let was = super::interrupts_disable_save();
    while lapic_read(0x300) & (1 << 12) != 0 {
        core::hint::spin_loop();
    }
    lapic_write(0x310, (lapic as u32) << 24);
    lapic_write(0x300, command);
    while lapic_read(0x300) & (1 << 12) != 0 {
        core::hint::spin_loop();
    }
    if was {
        super::interrupts_enable();
    }
}

/// Reset CPU `lapic`: it then waits for a startup IPI.
pub fn send_init(lapic: u8) {
    send_command(lapic, 0xC500); // INIT, level, assert
    send_command(lapic, 0x8500); // de-assert (ignored by newer CPUs)
}

/// Start CPU `lapic` in real mode at physical address `page` * 4096.
pub fn send_startup(lapic: u8, page: u8) {
    send_command(lapic, 0x4600 | page as u32);
}

/// Did the firmware leave this CPU in x2APIC mode? The registers this
/// module uses do not answer then.
pub fn in_x2apic_mode() -> bool {
    super::regs::rdmsr(0x1B) & (1 << 10) != 0
}

/// MSI message (address, data) that delivers `vector` to this CPU.
pub fn msi_message(vector: u8) -> (u64, u32) {
    (0xFEE0_0000 | (lapic_id() as u64) << 12, vector as u32)
}

/// Bring up this (application) CPU's local APIC and its periodic timer,
/// using the boot CPU's calibration.
pub fn init_ap() {
    lapic_write(REG_SPURIOUS, 0x100 | VECTOR_SPURIOUS as u32);
    lapic_write(REG_TIMER_DIVIDE, 0b0011);
    lapic_write(REG_LVT_TIMER, VECTOR_TIMER as u32 | (1 << 17));
    lapic_write(
        REG_TIMER_INITIAL,
        TIMER_INITIAL.load(Ordering::Relaxed) as u32,
    );
}

/// Has the local APIC been mapped yet (cpu_index is meaningful)?
pub fn ready() -> bool {
    LAPIC_BASE.load(Ordering::Relaxed) != 0
}
