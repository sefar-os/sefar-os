// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! UEFI runtime services: reading and writing firmware variables, to add a
//! "Sefar OS" entry to the computer's boot menu after an install.
//!
//! Limine (base revision 3) exits boot services and never calls
//! SetVirtualAddressMap, so the firmware's runtime code still expects to run
//! at its physical addresses. Those regions are not in our page tables at
//! all, so the calls run in a private address space: the shared kernel half
//! plus the firmware's runtime regions (from the EFI memory map) mapped at
//! their physical addresses, supervisor-only. Calls are made on one CPU with
//! interrupts off, on a 128 KiB stack of their own, one at a time.
//!
//! Everything here is best effort: no EFI (BIOS boot), a failing firmware
//! or a refused variable only means no boot entry; the caller logs it. That
//! holds for firmware that goes wrong as well: some reads memory it gave up
//! when the system started. An exception inside a call ends the call, not
//! the system (`caught`), and the firmware is not called again.

use crate::arch::idt::TrapFrame;
use crate::boot;
use crate::memory::vmm::{AddressSpace, flags};
use crate::memory::{phys_to_virt, pmm};
use crate::sync::SpinLock;
use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};

/// EFI_GLOBAL_VARIABLE: 8BE4DF61-93CA-11D2-AA0D-00E098032B8C.
pub const GLOBAL: [u8; 16] = [
    0x61, 0xDF, 0xE4, 0x8B, 0xCA, 0x93, 0xD2, 0x11, 0xAA, 0x0D, 0x00, 0xE0, 0x98, 0x03, 0x2B, 0x8C,
];
/// Non-volatile, boot service and runtime access.
const NV_BS_RT: u32 = 0x7;
const BUFFER_TOO_SMALL: u64 = (1 << 63) | 5;
const NOT_FOUND: u64 = (1 << 63) | 14;
const MEMORY_RUNTIME: u64 = 1 << 63;
const MMIO_TYPES: [u32; 2] = [11, 12]; // MemoryMappedIO, MemoryMappedIOPortSpace
const STACK_PAGES: u64 = 32;

type GetVariable =
    unsafe extern "efiapi" fn(*const u16, *const [u8; 16], *mut u32, *mut usize, *mut u8) -> u64;
type SetVariable =
    unsafe extern "efiapi" fn(*const u16, *const [u8; 16], u32, usize, *const u8) -> u64;

struct Runtime {
    space: AddressSpace,
    /// Physical address of the EFI system table.
    st: u64,
    /// Top of the private stack (HHDM address).
    stack_top: u64,
}

static RUNTIME: SpinLock<Option<Runtime>> = SpinLock::new(None);

/// Build the address space for runtime calls (once). `None` without EFI.
fn setup() -> Option<Runtime> {
    let st = boot::efi_system_table()?;
    let (map, len, stride) = boot::efi_memmap()?;
    if len > 1 << 20 {
        return None; // not a memory map
    }
    map_for_reading(map as u64, len as u64);
    let mut space = AddressSpace::new_user().ok()?;
    let mut pages = 0u64;
    let mut off = 0;
    while off + 40 <= len {
        // EFI_MEMORY_DESCRIPTOR: type u32, pad, phys u64, virt u64, pages
        // u64, attribute u64.
        // SAFETY: inside the memory map Limine handed over (HHDM, never
        // reclaimed); unaligned reads because desc_size may be odd.
        let (ty, phys, n, attr) = unsafe {
            let d = (map + off) as *const u8;
            (
                (d as *const u32).read_unaligned(),
                (d.add(8) as *const u64).read_unaligned(),
                (d.add(24) as *const u64).read_unaligned(),
                (d.add(32) as *const u64).read_unaligned(),
            )
        };
        off += stride;
        if attr & MEMORY_RUNTIME == 0 || n > (1 << 20) {
            continue;
        }
        let mut fl = flags::WRITABLE | flags::NOT_OWNED;
        if MMIO_TYPES.contains(&ty) {
            fl |= flags::CACHE_DISABLE | flags::WRITE_THROUGH | flags::NO_EXECUTE;
        }
        for i in 0..n {
            let p = phys + i * 4096;
            if p >= crate::memory::vmm::USER_END {
                break;
            }
            let _ = space.map_4k(p, p, fl);
            pages += 1;
        }
    }
    // The system table itself (usually in runtime data, mapped above).
    let st_page = st & !0xfff;
    let _ = space.map_4k(st_page, st_page, flags::NOT_OWNED | flags::NO_EXECUTE);
    let stack = pmm::alloc_contiguous(STACK_PAGES)?;
    crate::kprintln!("[efi] runtime services: {} pages mapped", pages);
    Some(Runtime {
        space,
        st,
        stack_top: phys_to_virt(stack) + STACK_PAGES * 4096,
    })
}

/// Make sure `[virt, virt + len)` of the direct map (HHDM) can be read.
/// Limine puts the EFI memory map in memory that its direct map does not
/// always cover: on a real laptop the first read of it page-faulted (QEMU's
/// firmware happens to place it in covered memory).
fn map_for_reading(virt: u64, len: u64) {
    let hhdm = phys_to_virt(0);
    if virt < hhdm {
        return;
    }
    let mut space = crate::memory::vmm::KERNEL_SPACE.lock();
    let mut v = virt & !0xfff;
    while v < virt + len {
        if space.translate(v).is_none() {
            let _ = space.map_4k(v, v - hhdm, flags::NOT_OWNED | flags::NO_EXECUTE);
        }
        v += 4096;
    }
}

struct Call {
    rt_offset: usize,
    args: [u64; 5],
    status: u64,
}

/// Runs on the private stack, in the runtime address space.
extern "C" fn trampoline(c: *mut Call) {
    // SAFETY: `c` is the live Call of `call`; the system table and the
    // runtime services table are mapped at their physical addresses here.
    unsafe {
        let c = &mut *c;
        let st = RUNTIME_ST.load(Relaxed) as *const u8;
        let rt = (st.add(88) as *const u64).read_unaligned() as *const u8;
        let f = (rt.add(c.rt_offset) as *const u64).read_unaligned();
        let a = c.args;
        c.status = if c.rt_offset == 72 {
            let f: GetVariable = core::mem::transmute(f);
            f(a[0] as _, a[1] as _, a[2] as _, a[3] as _, a[4] as _)
        } else {
            let f: SetVariable = core::mem::transmute(f);
            f(a[0] as _, a[1] as _, a[2] as u32, a[3] as usize, a[4] as _)
        };
    }
}

static RUNTIME_ST: AtomicU64 = AtomicU64::new(0);

/// Where to go on when a call goes wrong: the instruction, the stack.
static RESUME: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
/// The CPU that is in the firmware, plus 1.
static INSIDE: AtomicUsize = AtomicUsize::new(0);
/// The firmware failed once: its own data may be half changed.
static BROKEN: AtomicBool = AtomicBool::new(false);
/// How: the exception, where it was, and the address it was about.
static FAILURE: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// From the exception handlers, before anything else. True: the exception
/// was the firmware's, and returning from it leaves the call.
pub fn caught(f: &mut TrapFrame) -> bool {
    if INSIDE.load(Relaxed) != crate::smp::cpu_index() + 1 || f.cs & 3 != 0 {
        return false;
    }
    INSIDE.store(0, Relaxed);
    BROKEN.store(true, Relaxed);
    for (to, v) in FAILURE
        .iter()
        .zip([f.vector, f.rip, crate::arch::regs::read_cr2()])
    {
        to.store(v, Relaxed);
    }
    crate::kprintln!(
        "[efi] the firmware failed: exception {} (error {:#x}) at {:#x}, address {:#x}; not called again",
        f.vector,
        f.err,
        f.rip,
        crate::arch::regs::read_cr2()
    );
    f.rip = RESUME[0].load(Relaxed);
    f.rsp = RESUME[1].load(Relaxed);
    f.rflags = 2; // interrupts off; nothing of the firmware's stays
    true
}

/// Run `f(c)` on the stack that ends at `top`, in the address space `cr3`,
/// with interrupts off. False: it ended with an exception.
fn run_apart(cr3: u64, top: u64, f: extern "C" fn(*mut Call), c: &mut Call) -> bool {
    let was = crate::arch::interrupts_disable_save();
    let old = crate::arch::regs::read_cr3();
    INSIDE.store(crate::smp::cpu_index() + 1, Relaxed);
    // SAFETY: that space shares the kernel half (code, data, this stack and
    // `c`), so execution continues after the switch; interrupts are off, so
    // nothing else runs on this CPU until CR3 is restored. `top` is 16-byte
    // aligned. What `f` must keep is saved on this stack: after an exception
    // (`caught`) nobody else gives it back.
    unsafe {
        crate::arch::regs::write_cr3(cr3);
        core::arch::asm!(
            "push rbx",
            "push rbp",
            "push r12",
            "push r13",
            "push r14",
            "push r15",
            "lea rcx, [rip + 2f]",
            "mov [rip + {resume}], rcx",
            "mov [rip + {resume} + 8], rsp",
            "mov rsp, rdx",
            "call rax",
            "mov rsp, [rip + {resume} + 8]",
            "2:",
            "pop r15",
            "pop r14",
            "pop r13",
            "pop r12",
            "pop rbp",
            "pop rbx",
            resume = sym RESUME,
            in("rax") f,
            in("rdx") top,
            in("rdi") c as *mut Call,
            clobber_abi("C"),
        );
        crate::arch::regs::write_cr3(old);
    }
    // `caught` has cleared it already.
    let ended = INSIDE.swap(0, Relaxed) != 0;
    if was {
        crate::arch::interrupts_enable();
    }
    ended
}

/// Call GetVariable (offset 72) or SetVariable (offset 88). Pointers in
/// `args` must be kernel (HHDM or heap) addresses: the kernel half is
/// mapped in the runtime address space too.
fn call(rt_offset: usize, args: [u64; 5]) -> Option<u64> {
    let mut guard = RUNTIME.lock();
    if BROKEN.load(Relaxed) {
        return None;
    }
    if guard.is_none() {
        *guard = setup();
    }
    let r = guard.as_ref()?;
    RUNTIME_ST.store(r.st, Relaxed);
    let mut c = Call {
        rt_offset,
        args,
        status: 0,
    };
    run_apart(r.space.pml4_phys(), r.stack_top, trampoline, &mut c).then_some(c.status)
}

/// Kernel tests: firmware that reads memory it does not have, jumps there,
/// or meets an instruction it cannot run. Whether each ended only the call.
#[cfg(feature = "ktest")]
pub fn try_failures() -> [bool; 3] {
    extern "C" fn reads(_: *mut Call) {
        // SAFETY: not mapped: the exception is what is asked for.
        unsafe { (0x7000_0000_0000 as *const u64).read_volatile() };
    }
    extern "C" fn jumps(_: *mut Call) {
        // SAFETY: as above.
        unsafe { core::arch::asm!("call {}", in(reg) 0x7000_0000_0000u64) };
    }
    extern "C" fn cannot(_: *mut Call) {
        // SAFETY: as above. What it leaves behind must be put right.
        unsafe {
            core::arch::asm!(
                "xor ebx, ebx",
                "xor ebp, ebp",
                "std",
                "ud2",
                options(noreturn)
            )
        }
    }
    let stack = alloc::vec![0u128; 1024];
    let top = stack.as_ptr_range().end as u64;
    let cr3 = crate::arch::regs::read_cr3();
    let all: [extern "C" fn(*mut Call); 3] = [reads, jumps, cannot];
    let ended = all.map(|f| {
        let mut c = Call {
            rt_offset: 0,
            args: [0; 5],
            status: 0,
        };
        !run_apart(cr3, top, f, &mut c) && BROKEN.load(Relaxed) && get("BootOrder").is_none()
    });
    BROKEN.store(false, Relaxed);
    ended
}

/// Kernel tests: a real call into this computer's firmware when its code is
/// not mapped, only the tables that lead to it. What `set` says of it.
#[cfg(feature = "ktest")]
pub fn try_without_code() -> Option<String> {
    get("BootOrder")?;
    let st = boot::efi_system_table()?;
    // SAFETY: the system table is in memory the direct map covers, or is
    // mapped here for reading.
    let rt = unsafe {
        map_for_reading(phys_to_virt(st), 96);
        ((phys_to_virt(st) + 88) as *const u64).read_unaligned()
    };
    let mut bare = AddressSpace::new_user().ok()?;
    for page in [st & !0xfff, rt & !0xfff] {
        let _ = bare.map_4k(page, page, flags::NOT_OWNED | flags::NO_EXECUTE);
    }
    let swap = |space: &mut AddressSpace| {
        core::mem::swap(&mut RUNTIME.lock().as_mut().unwrap().space, space)
    };
    swap(&mut bare);
    let said = set("SefarTest", &[0]).err();
    swap(&mut bare);
    BROKEN.store(false, Relaxed);
    said
}

fn ucs2(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(core::iter::once(0)).collect()
}

/// Read a variable of the global namespace. `None` if missing or no EFI.
pub fn get(name: &str) -> Option<Vec<u8>> {
    let n = ucs2(name);
    let mut buf = alloc::vec![0u8; 4096];
    let mut size = buf.len();
    let st = call(
        72,
        [
            n.as_ptr() as u64,
            &GLOBAL as *const _ as u64,
            0,
            &mut size as *mut usize as u64,
            buf.as_mut_ptr() as u64,
        ],
    )?;
    if st != 0 {
        if st != NOT_FOUND && st != BUFFER_TOO_SMALL {
            crate::kprintln!("[efi] GetVariable {}: status {:#x}", name, st);
        }
        return None;
    }
    buf.truncate(size);
    Some(buf)
}

fn set(name: &str, data: &[u8]) -> Result<(), String> {
    let n = ucs2(name);
    let st = call(
        88,
        [
            n.as_ptr() as u64,
            &GLOBAL as *const _ as u64,
            NV_BS_RT as u64,
            data.len() as u64,
            data.as_ptr() as u64,
        ],
    )
    .ok_or_else(|| match BROKEN.load(Relaxed) {
        true => {
            let [n, at, about] = [0, 1, 2].map(|i| FAILURE[i].load(Relaxed));
            alloc::format!(
                "the computer's firmware failed: exception {n} at {at:#x}, address {about:#x}"
            )
        }
        false => "no UEFI runtime services".into(),
    })?;
    if st != 0 {
        return Err(alloc::format!("SetVariable {}: status {:#x}", name, st));
    }
    Ok(())
}

/// The description of load option `data` (Boot####).
fn description(data: &[u8]) -> String {
    let units: Vec<u16> = data
        .get(6..)
        .unwrap_or(&[])
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|u| *u != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

/// Where the boot entry points: a GPT partition and a file on it.
pub struct Target {
    /// 1-based partition number.
    pub number: u32,
    pub first: u64,
    pub sectors: u64,
    /// The partition's unique GUID, as stored in the GPT entry.
    pub guid: [u8; 16],
    /// For example `\EFI\BOOT\BOOTX64.EFI`.
    pub path: &'static str,
}

/// EFI_LOAD_OPTION for `t`, active, named `desc`.
fn load_option(desc: &str, t: &Target) -> Vec<u8> {
    let mut path = Vec::new();
    // Hard drive media device path (4, 1), 42 bytes.
    path.extend_from_slice(&[4, 1, 42, 0]);
    path.extend_from_slice(&t.number.to_le_bytes());
    path.extend_from_slice(&t.first.to_le_bytes());
    path.extend_from_slice(&t.sectors.to_le_bytes());
    path.extend_from_slice(&t.guid);
    path.extend_from_slice(&[2, 2]); // GPT, GUID signature
    // File path (4, 4).
    let file = ucs2(t.path);
    path.extend_from_slice(&[4, 4]);
    path.extend_from_slice(&((4 + file.len() * 2) as u16).to_le_bytes());
    for u in &file {
        path.extend_from_slice(&u.to_le_bytes());
    }
    path.extend_from_slice(&[0x7F, 0xFF, 4, 0]); // end
    let mut out = Vec::new();
    out.extend_from_slice(&1u32.to_le_bytes()); // LOAD_OPTION_ACTIVE
    out.extend_from_slice(&(path.len() as u16).to_le_bytes());
    for u in ucs2(desc) {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out.extend_from_slice(&path);
    out
}

/// Add (or replace) the boot entry named `desc` pointing at `t`, and put
/// it first in BootOrder. An entry named one of `former` (the system's old
/// names) is replaced too, so a new install leaves no second entry behind.
/// Other entries are never removed. Returns the entry's number.
pub fn add_boot_entry(desc: &str, former: &[&str], t: &Target) -> Result<u16, String> {
    if boot::efi_system_table().is_none() {
        return Err("not started by UEFI".into());
    }
    let order: Vec<u16> = get("BootOrder")
        .unwrap_or_default()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    // An entry of ours from an earlier install, else the first free number.
    let mut num = None;
    let mut free = None;
    for n in 0..=0xFFu16 {
        let name = alloc::format!("Boot{:04X}", n);
        match get(&name) {
            Some(d) if description(&d) == desc || former.contains(&description(&d).as_str()) => {
                num = Some(n);
                break;
            }
            Some(_) => {}
            None if free.is_none() && !order.contains(&n) => free = Some(n),
            None => {}
        }
    }
    let n = num.or(free).ok_or("no free Boot#### number")?;
    set(&alloc::format!("Boot{:04X}", n), &load_option(desc, t))?;
    let mut new: Vec<u16> = alloc::vec![n];
    new.extend(order.iter().copied().filter(|o| *o != n));
    let bytes: Vec<u8> = new.iter().flat_map(|o| o.to_le_bytes()).collect();
    set("BootOrder", &bytes)?;
    Ok(n)
}

/// Log which boot entry started the system (BootCurrent) and its name.
pub fn log_boot_current() {
    if boot::efi_system_table().is_none() {
        return;
    }
    match get("BootCurrent") {
        Some(d) if d.len() >= 2 => {
            let n = u16::from_le_bytes([d[0], d[1]]);
            let name = get(&alloc::format!("Boot{:04X}", n))
                .map(|d| description(&d))
                .unwrap_or_default();
            crate::kprintln!("[efi] started from Boot{:04X} \"{}\"", n, name);
        }
        _ => crate::kprintln!("[efi] BootCurrent unknown"),
    }
}
