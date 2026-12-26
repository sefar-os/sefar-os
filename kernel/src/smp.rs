// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Symmetric multiprocessing: start the application processors (APs) and
//! identify which CPU we are running on.
//!
//! Each CPU gets its own GDT/TSS/interrupt stacks, syscall MSRs and
//! per-CPU block, LAPIC timer and idle thread; they all share the IDT,
//! kernel page tables and the scheduler's ready queue.

use crate::arch::apic;
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};

pub const MAX_CPUS: usize = 16;

/// LAPIC id -> CPU index (0 = boot CPU).
static LAPIC_TO_CPU: [AtomicU8; 256] = [const { AtomicU8::new(0) }; 256];
// Set before releasing the first AP. Checking ONLINE here would identify
// an AP that is still starting as CPU 0. A uniprocessor needs no LAPIC read.
static HAS_AP: AtomicBool = AtomicBool::new(false);
static ONLINE: AtomicUsize = AtomicUsize::new(1);
/// CPU index -> LAPIC id, and whether that CPU takes wake-up IPIs yet.
static CPU_TO_LAPIC: [AtomicU8; MAX_CPUS] = [const { AtomicU8::new(0) }; MAX_CPUS];
static CAN_KICK: [AtomicBool; MAX_CPUS] = [const { AtomicBool::new(false) }; MAX_CPUS];

/// Interrupt CPU `cpu` (halted while idle) so it picks a ready thread
/// now instead of at its next timer tick, as Linux's reschedule IPI does.
pub fn kick(cpu: usize) {
    if cpu < MAX_CPUS && CAN_KICK[cpu].load(Ordering::Acquire) {
        apic::send_ipi(
            CPU_TO_LAPIC[cpu].load(Ordering::Relaxed),
            apic::VECTOR_RESCHED,
        );
    }
}

/// Send CPU `cpu` an NMI (`lockup`).
pub fn nmi(cpu: usize) {
    if CAN_KICK[cpu].load(Ordering::Acquire) {
        apic::send_nmi(CPU_TO_LAPIC[cpu].load(Ordering::Relaxed));
    }
}

/// Index of the CPU executing this code (0 before the LAPIC is up).
pub fn cpu_index() -> usize {
    if !HAS_AP.load(Ordering::Relaxed) || !apic::ready() {
        return 0;
    }
    LAPIC_TO_CPU[apic::lapic_id() as usize].load(Ordering::Relaxed) as usize
}

pub fn online() -> usize {
    ONLINE.load(Ordering::SeqCst)
}

/// Start every other CPU and wait until each reports in: ourselves with
/// `smp=native` (`arch::ap`), otherwise the ones Limine parked.
pub fn start_aps(madt: &crate::acpi::Madt) {
    if crate::boot::native_smp() {
        start_native(madt);
    } else {
        start_parked();
    }
    crate::kprintln!("[smp] {} CPU(s) online", online());
}

/// Note CPU `cpu`'s LAPIC id before it runs.
fn register(cpu: usize, lapic: u8) {
    LAPIC_TO_CPU[lapic as usize].store(cpu as u8, Ordering::SeqCst);
    CPU_TO_LAPIC[cpu].store(lapic, Ordering::SeqCst);
}

/// Wait (at most 2 s) until more than `before` CPUs are online.
fn wait_online(before: usize) -> bool {
    for _ in 0..200 {
        if online() > before {
            return true;
        }
        crate::sched::sleep_ticks(1);
    }
    false
}

fn start_native(madt: &crate::acpi::Madt) {
    if apic::in_x2apic_mode() {
        crate::kprintln!("[smp] the firmware left x2APIC mode on; 1 CPU");
        return;
    }
    let boot = apic::lapic_id();
    register(0, boot);
    CAN_KICK[0].store(true, Ordering::Release);
    let Some(trampoline) = crate::arch::ap::Trampoline::new() else {
        crate::kprintln!("[smp] no free memory below 640 KiB; 1 CPU");
        return;
    };
    crate::kprintln!(
        "[smp] starting CPUs from the kernel, page {:#x}",
        trampoline.vector()
    );
    let mut next = 1;
    for &lapic in madt.cpus.iter().filter(|&&id| id != boot) {
        if next >= MAX_CPUS {
            crate::kprintln!("[smp] more than {} CPUs; extra ones stay off", MAX_CPUS);
            break;
        }
        if !trampoline.prepare(next as u64, ap_native) {
            crate::kprintln!("[smp] no memory for another CPU's stack");
            break;
        }
        register(next, lapic);
        let before = online();
        HAS_AP.store(true, Ordering::Release);
        // INIT, 10 ms, startup, and a second startup for a CPU that missed
        // the first (one that is running ignores it).
        apic::send_init(lapic);
        crate::sched::sleep_ticks(2);
        apic::send_startup(lapic, trampoline.vector());
        let sent = crate::time::now_us();
        while online() == before && crate::time::now_us() - sent < 300 {
            core::hint::spin_loop();
        }
        if online() == before {
            apic::send_startup(lapic, trampoline.vector());
        }
        if wait_online(before) {
            next += 1;
        } else {
            // Back to waiting, so it cannot wake up later with the next
            // CPU's stack. Its number goes to the next one.
            apic::send_init(lapic);
            crate::sched::sleep_ticks(2);
            crate::kprintln!("[smp] the CPU with LAPIC id {} did not start", lapic);
        }
    }
}

fn start_parked() {
    let Some(mp) = crate::boot::mp() else {
        crate::kprintln!("[smp] no MP information from the bootloader; 1 CPU");
        return;
    };
    // SAFETY: Limine provides `cpu_count` valid CPU descriptors.
    let cpus = unsafe { core::slice::from_raw_parts(mp.cpus, mp.cpu_count as usize) };
    CPU_TO_LAPIC[0].store(mp.bsp_lapic_id as u8, Ordering::SeqCst);
    CAN_KICK[0].store(true, Ordering::Release);
    let mut next = 1;
    for &info in cpus {
        // SAFETY: valid descriptor from the bootloader, ours to modify.
        let info = unsafe { &mut *info };
        if info.lapic_id == mp.bsp_lapic_id {
            continue;
        }
        if next >= MAX_CPUS {
            crate::kprintln!("[smp] more than {} CPUs; extra ones stay parked", MAX_CPUS);
            break;
        }
        register(next, info.lapic_id as u8);
        info.extra_argument = next as u64;
        let before = online();
        HAS_AP.store(true, Ordering::Release);
        info.goto_address.store(
            ap_parked as extern "C" fn(&crate::boot::MpInfo) -> ! as usize as u64,
            Ordering::SeqCst,
        );
        // Wait (bounded) for the CPU to come online before starting the next.
        wait_online(before);
        next += 1;
    }
}

/// A CPU Limine parked arrives here, on Limine's stack and page tables.
extern "C" fn ap_parked(info: &crate::boot::MpInfo) -> ! {
    ap_entry(info.extra_argument as usize)
}

/// A CPU we started arrives here, on its own stack (`arch::ap`).
extern "C" fn ap_native(cpu: usize) -> ! {
    ap_entry(cpu)
}

/// Common start of an application processor (interrupts off, temporary page
/// tables that hold the kernel half).
fn ap_entry(cpu: usize) -> ! {
    crate::arch::gdt::init_cpu(cpu);
    crate::arch::idt::load();
    crate::memory::vmm::enable_cpu_protections();
    crate::arch::enable_sse();
    crate::arch::enable_write_combining();
    // SAFETY: our kernel page tables map the kernel image and the HHDM,
    // which includes this stack (Limine's, or ours from the PMM).
    unsafe { crate::arch::regs::write_cr3(crate::memory::vmm::kernel_pml4()) };
    crate::arch::syscall::init_cpu(cpu);
    apic::init_ap();
    crate::sched::adopt_ap(cpu); // this context becomes the CPU's idle thread
    CAN_KICK[cpu].store(true, Ordering::Release);
    ONLINE.fetch_add(1, Ordering::SeqCst);
    loop {
        // SAFETY: idle: wait for the next interrupt (timer -> scheduler).
        unsafe { core::arch::asm!("sti", "hlt", options(nomem, nostack)) };
    }
}
