// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Global Descriptor Table and Task State Segment.
//!
//! Layout (selector order matches what `sysret` expects later in M5):
//! 0x00 null | 0x08 kernel code | 0x10 kernel data | 0x18 user data |
//! 0x20 user code | 0x28 TSS (16 bytes)

use core::arch::asm;
use core::cell::UnsafeCell;
use core::mem::size_of;

pub const KERNEL_CODE: u16 = 0x08;
pub const KERNEL_DATA: u16 = 0x10;
pub const USER_DATA: u16 = 0x18 | 3;
pub const USER_CODE: u16 = 0x20 | 3;
const TSS_SEL: u16 = 0x28;

/// IST slot (1-based in the IDT entry) used for double faults.
pub const DOUBLE_FAULT_IST: u8 = 1;
/// IST slot for NMIs: an NMI can arrive at any instruction, including the
/// moment `sysret` runs on the user stack, so it must never use the current RSP.
pub const NMI_IST: u8 = 2;
const IST_STACK_SIZE: usize = 16 * 1024;

#[repr(C, packed)]
struct Tss {
    _r0: u32,
    rsp: [u64; 3],
    _r1: u64,
    ist: [u64; 7],
    _r2: u64,
    _r3: u16,
    iomap_base: u16,
}

#[repr(C, align(16))]
struct Stack([u8; IST_STACK_SIZE]);

/// Interior-mutable static written once during single-threaded init.
struct InitCell<T>(UnsafeCell<T>);
// SAFETY: entry `cpu` is only mutated by that CPU (in `init_cpu`, before
// it enables interrupts, and for rsp0 during its own context switches).
unsafe impl<T> Sync for InitCell<T> {}

use crate::smp::MAX_CPUS;

// One set per CPU: double-fault and NMI stacks, TSS and GDT.
static DF_STACK: [InitCell<Stack>; MAX_CPUS] =
    [const { InitCell(UnsafeCell::new(Stack([0; IST_STACK_SIZE]))) }; MAX_CPUS];
static NMI_STACK: [InitCell<Stack>; MAX_CPUS] =
    [const { InitCell(UnsafeCell::new(Stack([0; IST_STACK_SIZE]))) }; MAX_CPUS];
static TSS: [InitCell<Tss>; MAX_CPUS] = [const {
    InitCell(UnsafeCell::new(Tss {
        _r0: 0,
        rsp: [0; 3],
        _r1: 0,
        ist: [0; 7],
        _r2: 0,
        _r3: 0,
        iomap_base: size_of::<Tss>() as u16,
    }))
}; MAX_CPUS];
static GDT: [InitCell<[u64; 7]>; MAX_CPUS] = [const {
    InitCell(UnsafeCell::new([
        0,
        0x00af_9a00_0000_ffff, // kernel code: present, ring 0, exec, long mode
        0x00cf_9200_0000_ffff, // kernel data: present, ring 0, writable
        0x00cf_f200_0000_ffff, // user data:   present, ring 3, writable
        0x00af_fa00_0000_ffff, // user code:   present, ring 3, exec, long mode
        0,                     // TSS low  (filled in init)
        0,                     // TSS high (filled in init)
    ]))
}; MAX_CPUS];

#[repr(C, packed)]
pub struct DescriptorPointer {
    pub limit: u16,
    pub base: u64,
}

/// Load the boot CPU's GDT and TSS.
pub fn init() {
    init_cpu(0);
}

/// Load CPU `cpu`'s own GDT and TSS, then reload all segment registers.
pub fn init_cpu(cpu: usize) {
    // SAFETY: called once on the boot CPU with interrupts disabled; nothing
    // else references these statics yet.
    unsafe {
        let stack_top = DF_STACK[cpu].0.get() as u64 + IST_STACK_SIZE as u64;
        (*TSS[cpu].0.get()).ist[(DOUBLE_FAULT_IST - 1) as usize] = stack_top;
        let nmi_top = NMI_STACK[cpu].0.get() as u64 + IST_STACK_SIZE as u64;
        (*TSS[cpu].0.get()).ist[(NMI_IST - 1) as usize] = nmi_top;

        let base = TSS[cpu].0.get() as u64;
        let limit = (size_of::<Tss>() - 1) as u64;
        let gdt = &mut *GDT[cpu].0.get();
        gdt[5] = (limit & 0xffff)
            | ((base & 0xff_ffff) << 16)
            | (0x89 << 40) // present, type = 64-bit available TSS
            | (((limit >> 16) & 0xf) << 48)
            | (((base >> 24) & 0xff) << 56);
        gdt[6] = base >> 32;

        let ptr = DescriptorPointer {
            limit: (size_of::<[u64; 7]>() - 1) as u16,
            base: GDT[cpu].0.get() as u64,
        };
        asm!("lgdt [{}]", in(reg) &ptr, options(readonly, nostack, preserves_flags));

        // Reload CS with a far return, then the data segments and TR.
        asm!(
            "push {code}",
            "lea {tmp}, [rip + 2f]",
            "push {tmp}",
            "retfq",
            "2:",
            "mov ds, {data:x}",
            "mov es, {data:x}",
            "mov ss, {data:x}",
            "xor {tmp:e}, {tmp:e}",
            "mov fs, {tmp:x}",
            "mov gs, {tmp:x}",
            "ltr {tss:x}",
            code = in(reg) KERNEL_CODE as u64,
            data = in(reg) KERNEL_DATA as u64,
            tss = in(reg) TSS_SEL as u64,
            tmp = lateout(reg) _,
        );
    }
}

/// Stack the CPU switches to when an interrupt arrives in ring 3.
pub fn set_kernel_stack(top: u64) {
    let cpu = crate::smp::cpu_index();
    // SAFETY: single CPU; called with interrupts disabled during a context
    // switch. The CPU only reads `rsp[0]` on a ring-3 -> ring-0 transition.
    unsafe { core::ptr::write_unaligned(core::ptr::addr_of_mut!((*TSS[cpu].0.get()).rsp[0]), top) };
}
