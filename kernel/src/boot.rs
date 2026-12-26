// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! What the boot loader tells the kernel: Sefar Boot (`crates/boot-info`,
//! its structure's address in `rdi`), or Limine through its boot protocol
//! (requests written by hand, see Limine PROTOCOL.md).
//!
//! Everything lives in bootloader-reclaimable memory, reached through the
//! HHDM. That memory is never handed to the PMM, so the references stay valid.

use boot_info::{BootInfo, File, Text};
pub use boot_info::{Framebuffer, MemmapEntry, memtype};
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicPtr, Ordering::Relaxed};

/// Sefar Boot's information; null when Limine started the kernel.
static SEFAR: AtomicPtr<BootInfo> = AtomicPtr::new(core::ptr::null_mut());

fn sefar() -> Option<&'static BootInfo> {
    // SAFETY: null, or checked by `adopt`; the memory is never reused.
    unsafe { SEFAR.load(Relaxed).as_ref() }
}

/// Take the information a loader left at `info` (`rdi` at the entry point).
/// Limine enters the kernel with 0 there.
///
/// # Safety
/// `info` must be what the entry point got in `rdi`, unchanged.
pub unsafe fn adopt(info: *const BootInfo) -> Result<(), &'static str> {
    if (info as u64) < boot_info::HHDM {
        return Ok(()); // no address of Sefar Boot's: Limine
    }
    // SAFETY: a direct-map address in `rdi` is Sefar Boot's; its magic
    // number and version come first in every version of the structure.
    let (magic, version, size) = unsafe { ((*info).magic, (*info).version, (*info).size) };
    if magic != boot_info::MAGIC {
        return Err("unknown boot information");
    }
    if version != boot_info::VERSION || size as usize != size_of::<BootInfo>() {
        return Err("Sefar Boot is of another version than this kernel");
    }
    SEFAR.store(info.cast_mut(), Relaxed);
    Ok(())
}

/// Where Sefar Boot read the kernel from ("/boot/a/kernel").
pub fn kernel_path() -> Option<&'static str> {
    sefar().map(|i| text(i.kernel_file.path))
}

/// Was the kernel started by Sefar Boot?
pub fn by_sefar_boot() -> bool {
    sefar().is_some()
}

fn text(t: Text) -> &'static str {
    // SAFETY: Sefar Boot gives `len` readable bytes that stay.
    let b = unsafe { core::slice::from_raw_parts(t.ptr, t.len as usize) };
    core::str::from_utf8(b).unwrap_or("?")
}

fn contents(f: &File) -> &'static [u8] {
    // SAFETY: Sefar Boot gives `size` readable bytes, in memory that is
    // never handed to the PMM.
    unsafe { core::slice::from_raw_parts(f.data, f.size as usize) }
}

const COMMON_MAGIC: [u64; 2] = [0xc7b1dd30df4c8b88, 0x0a82e883a194f07b];

/// A Limine request: `id`, `revision`, then a response pointer the
/// bootloader fills in before jumping to the kernel.
#[repr(C)]
pub struct Request<R> {
    id: [u64; 4],
    revision: u64,
    response: UnsafeCell<*const R>,
}

// SAFETY: the response pointer is written only by the bootloader before
// kernel entry; afterwards it is read-only.
unsafe impl<R> Sync for Request<R> {}

impl<R> Request<R> {
    const fn new(a: u64, b: u64) -> Self {
        Self {
            id: [COMMON_MAGIC[0], COMMON_MAGIC[1], a, b],
            revision: 0,
            response: UnsafeCell::new(core::ptr::null()),
        }
    }

    fn response(&self) -> Option<&'static R> {
        // SAFETY: volatile read because the bootloader wrote it behind the
        // compiler's back; a non-null pointer refers to a valid response in
        // bootloader-reclaimable memory that is never freed.
        unsafe { core::ptr::read_volatile(self.response.get()).as_ref() }
    }
}

#[used]
#[unsafe(link_section = ".limine_requests_start")]
static REQUESTS_START: [u64; 4] = [
    0xf6b8f4b39de7d1ae,
    0xfab91a6940fcb9cf,
    0x785c6ed015d3e316,
    0x181e920a7852b9d9,
];

#[used]
#[unsafe(link_section = ".limine_requests_end")]
static REQUESTS_END: [u64; 2] = [0xadc0e0531bb10d03, 0x9572709f31764c62];

struct BaseRevision(UnsafeCell<[u64; 3]>);
// SAFETY: as for `Request`.
unsafe impl Sync for BaseRevision {}

/// Base revision 3. Limine sets element [2] to 0 if it supports it.
#[used]
#[unsafe(link_section = ".limine_requests")]
static BASE_REVISION: BaseRevision =
    BaseRevision(UnsafeCell::new([0xf9562b2d5c95a6c8, 0x6a7b384944536bdc, 3]));

// ---- responses ----

#[repr(C)]
pub struct BootloaderInfo {
    _revision: u64,
    name: *const u8,
    version: *const u8,
}

#[repr(C)]
pub struct Hhdm {
    _revision: u64,
    pub offset: u64,
}

#[repr(C)]
pub struct MemmapResponse {
    _revision: u64,
    count: u64,
    entries: *const *const MemmapEntry,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ExecutableAddress {
    _revision: u64,
    pub physical_base: u64,
    pub virtual_base: u64,
}

#[repr(C)]
pub struct Rsdp {
    _revision: u64,
    pub address: u64,
}

#[repr(C)]
pub struct FramebufferResponse {
    _revision: u64,
    count: u64,
    framebuffers: *const *const Framebuffer,
}

#[repr(C)]
pub struct ModuleResponse {
    _revision: u64,
    count: u64,
    modules: *const *const LimineFile,
}

#[repr(C)]
pub struct LimineFile {
    _revision: u64,
    pub address: *const u8,
    pub size: u64,
    pub path: *const u8,
    _string: *const u8,
    /// 0 generic disk, 1 optical (CD), 2 network.
    pub media_type: u32,
    _unused: u32,
    _tftp_ip: u32,
    _tftp_port: u32,
    _partition_index: u32,
    /// The disk it was loaded from: its MBR signature, or its GPT disk
    /// GUID (in on-disk byte order); zero when unknown.
    pub mbr_disk_id: u32,
    pub gpt_disk_uuid: [u8; 16],
    _gpt_part_uuid: [u8; 16],
    _part_uuid: [u8; 16],
}

#[repr(C)]
pub struct CmdlineResponse {
    _revision: u64,
    cmdline: *const u8,
}

/// Limine MP request: like `Request`, plus a flags word (bit 0 = x2APIC).
#[repr(C)]
pub struct MpRequest {
    id: [u64; 4],
    revision: u64,
    response: UnsafeCell<*const MpResponse>,
    flags: u64,
}
// SAFETY: as for `Request`.
unsafe impl Sync for MpRequest {}

#[repr(C)]
pub struct MpResponse {
    _revision: u64,
    _flags: u32,
    pub bsp_lapic_id: u32,
    pub cpu_count: u64,
    pub cpus: *const *mut MpInfo,
}

#[repr(C)]
pub struct MpInfo {
    pub processor_id: u32,
    pub lapic_id: u32,
    _reserved: u64,
    /// Writing a function address here starts the CPU at that function.
    pub goto_address: core::sync::atomic::AtomicU64,
    pub extra_argument: u64,
}

#[used]
#[unsafe(link_section = ".limine_requests")]
static MP: MpRequest = MpRequest {
    id: [
        COMMON_MAGIC[0],
        COMMON_MAGIC[1],
        0x95a67b819a1b857e,
        0xa0b61b723b6a73e0,
    ],
    revision: 0,
    response: UnsafeCell::new(core::ptr::null()),
    flags: 0,
};

/// The CPUs Limine found (application processors are parked in Limine).
pub fn mp() -> Option<&'static MpResponse> {
    // SAFETY: volatile read of the pointer the bootloader filled in; it
    // points to a response in bootloader-reclaimable memory.
    unsafe { core::ptr::read_volatile(MP.response.get()).as_ref() }
}

// ---- requests ----

#[used]
#[unsafe(link_section = ".limine_requests")]
static CMDLINE: Request<CmdlineResponse> = Request::new(0x4b161536e598651e, 0xb390ad4a2f1f303a);

#[used]
#[unsafe(link_section = ".limine_requests")]
static MODULES: Request<ModuleResponse> = Request::new(0x3e7e279702be32af, 0xca1c4f3bd1280cee);

#[used]
#[unsafe(link_section = ".limine_requests")]
static FRAMEBUFFER: Request<FramebufferResponse> =
    Request::new(0x9d5827dcd881dd75, 0xa3148604f6fab11b);

#[used]
#[unsafe(link_section = ".limine_requests")]
static RSDP: Request<Rsdp> = Request::new(0xc5e77b6b397e7b43, 0x27637845accdcf3c);

#[used]
#[unsafe(link_section = ".limine_requests")]
static BOOTLOADER_INFO: Request<BootloaderInfo> =
    Request::new(0xf55038d8e2a1202f, 0x279426fcf5f59740);

#[used]
#[unsafe(link_section = ".limine_requests")]
static HHDM: Request<Hhdm> = Request::new(0x48dcf1cb8ad2b852, 0x63984e959a98244b);

#[used]
#[unsafe(link_section = ".limine_requests")]
static MEMMAP: Request<MemmapResponse> = Request::new(0x67cf3d9d378a806f, 0xe304acdfc50c3c62);

#[repr(C)]
pub struct ExecutableFileResponse {
    _revision: u64,
    file: *const LimineFile,
}

/// The kernel's own file, as loaded (the installer copies it to a disk).
#[used]
#[unsafe(link_section = ".limine_requests")]
static EXECUTABLE_FILE: Request<ExecutableFileResponse> =
    Request::new(0xad97e90e83f1ed67, 0x31eb5d1c5ff23b69);

#[used]
#[unsafe(link_section = ".limine_requests")]
static EXECUTABLE_ADDRESS: Request<ExecutableAddress> =
    Request::new(0x71ba76863cc55f63, 0xb2644a48c516a487);

#[repr(C)]
pub struct EfiSystemTable {
    _revision: u64,
    address: u64,
}

#[used]
#[unsafe(link_section = ".limine_requests")]
static EFI_SYSTEM_TABLE: Request<EfiSystemTable> =
    Request::new(0x5ceba5163eaaf6d6, 0x0a6981610cf65fcc);

#[repr(C)]
pub struct EfiMemmap {
    _revision: u64,
    memmap: u64,
    size: u64,
    desc_size: u64,
    _desc_version: u64,
}

#[used]
#[unsafe(link_section = ".limine_requests")]
static EFI_MEMMAP: Request<EfiMemmap> = Request::new(0x7df62a431d6872d5, 0xa4fcdfb3e57306c8);

// ---- accessors ----

/// Physical address of the EFI system table (base revision 3 passes it
/// physical); `None` when not started by UEFI.
pub fn efi_system_table() -> Option<u64> {
    if let Some(i) = sefar() {
        return Some(i.efi_system_table).filter(|a| *a != 0);
    }
    let a = EFI_SYSTEM_TABLE.response()?.address;
    let hhdm = hhdm_offset()?;
    Some(if a >= hhdm { a - hhdm } else { a }).filter(|a| *a != 0)
}

/// The firmware's memory map as the loader kept it: (HHDM address, bytes,
/// descriptor size).
pub fn efi_memmap() -> Option<(usize, usize, usize)> {
    if let Some(i) = sefar() {
        let (at, size, stride) = (i.efi_memmap, i.efi_memmap_size, i.efi_desc_size);
        return Some((at as usize, size as usize, stride as usize));
    }
    let r = EFI_MEMMAP.response()?;
    (r.desc_size >= 40).then_some((r.memmap as usize, r.size as usize, r.desc_size as usize))
}

/// Is there a loader the kernel understands?
pub fn supported() -> bool {
    if by_sefar_boot() {
        return true;
    }
    // SAFETY: volatile read of a value the bootloader may have changed.
    unsafe { core::ptr::read_volatile(&(*BASE_REVISION.0.get())[2]) == 0 }
}

/// Returns (name, version) of the bootloader, if it answered.
pub fn bootloader_info() -> Option<(&'static str, &'static str)> {
    if let Some(i) = sefar() {
        return Some(("Sefar Boot", text(i.loader_version)));
    }
    let r = BOOTLOADER_INFO.response()?;
    // SAFETY: Limine guarantees valid NUL-terminated strings in mapped memory.
    unsafe { Some((cstr(r.name), cstr(r.version))) }
}

pub fn hhdm_offset() -> Option<u64> {
    if by_sefar_boot() {
        return Some(boot_info::HHDM);
    }
    HHDM.response().map(|r| r.offset)
}

/// Physical address of the ACPI RSDP (base revision 3 passes it physical).
pub fn rsdp_phys() -> Option<u64> {
    if let Some(i) = sefar() {
        return Some(i.rsdp).filter(|a| *a != 0);
    }
    let a = RSDP.response()?.address;
    let hhdm = hhdm_offset()?;
    Some(if a >= hhdm { a - hhdm } else { a })
}

/// Kernel command line from the boot menu entry (empty if none).
#[cfg_attr(feature = "ktest", allow(dead_code))]
pub fn cmdline() -> &'static str {
    if let Some(i) = sefar() {
        return text(i.cmdline);
    }
    match CMDLINE.response() {
        // SAFETY: Limine provides a valid NUL-terminated string.
        Some(r) if !r.cmdline.is_null() => unsafe { cstr(r.cmdline) },
        _ => "",
    }
}

/// Low memory Sefar Boot kept for starting the other CPUs.
pub fn ap_pages() -> Option<u64> {
    sefar().map(|i| i.ap_pages).filter(|a| *a != 0)
}

/// Does the kernel start the other CPUs itself (always after Sefar Boot;
/// `smp=native` after Limine), or does it use the ones Limine parked?
pub fn native_smp() -> bool {
    by_sefar_boot() || cmdline_value(cmdline(), "smp") == Some("native")
}

/// Value of `key=value` on the kernel command line.
pub fn cmdline_value(cmdline: &'static str, key: &str) -> Option<&'static str> {
    cmdline
        .split_whitespace()
        .find_map(|w| w.strip_prefix(key)?.strip_prefix('='))
}

/// Boot modules as (path, contents). Contents live in executable-and-modules
/// memory, which is never handed to the PMM.
pub fn modules() -> impl Iterator<Item = (&'static str, &'static [u8])> {
    let ours: &[File] = match sefar() {
        // SAFETY: Sefar Boot gives `module_count` files at `modules`.
        Some(i) => unsafe { core::slice::from_raw_parts(i.modules, i.module_count as usize) },
        None => &[],
    };
    let list: &[*const LimineFile] = match MODULES.response() {
        // SAFETY: Limine provides `count` valid module pointers.
        Some(r) => unsafe { core::slice::from_raw_parts(r.modules, r.count as usize) },
        None => &[],
    };
    let ours = ours.iter().map(|f| (text(f.path), contents(f)));
    ours.chain(list.iter().map(|&m| {
        // SAFETY: each module is a valid file description with a
        // NUL-terminated path and `size` readable bytes.
        unsafe {
            (
                cstr((*m).path),
                core::slice::from_raw_parts((*m).address, (*m).size as usize),
            )
        }
    }))
}

/// The kernel file the loader read (its exact bytes), if it said.
pub fn executable_file() -> Option<&'static [u8]> {
    if let Some(i) = sefar() {
        return Some(contents(&i.kernel_file));
    }
    let r = EXECUTABLE_FILE.response()?;
    // SAFETY: Limine provides a valid file description with `size`
    // readable bytes, in memory that is never handed to the PMM.
    unsafe {
        let f = r.file.as_ref()?;
        Some(core::slice::from_raw_parts(f.address, f.size as usize))
    }
}

/// The disk the kernel was loaded from: (MBR signature, GPT disk GUID),
/// or `None` if it came from a CD, the network, or the loader did not say.
pub fn boot_disk_id() -> Option<(u32, [u8; 16])> {
    if let Some(i) = sefar() {
        let id = (i.mbr_disk_id, i.gpt_disk_guid);
        return Some(id).filter(|id| *id != (0, [0; 16]));
    }
    let r = EXECUTABLE_FILE.response()?;
    // SAFETY: as in `executable_file`.
    let f = unsafe { r.file.as_ref()? };
    if f.media_type != 0 || (f.mbr_disk_id == 0 && f.gpt_disk_uuid == [0; 16]) {
        return None;
    }
    Some((f.mbr_disk_id, f.gpt_disk_uuid))
}

/// The screen the loader set up, if any.
pub fn framebuffer() -> Option<&'static Framebuffer> {
    if let Some(i) = sefar() {
        return Some(&i.framebuffer).filter(|f| !f.address.is_null());
    }
    let r = FRAMEBUFFER.response()?;
    if r.count == 0 {
        return None;
    }
    // SAFETY: Limine provides `count` valid framebuffer pointers.
    unsafe { (*r.framebuffers).as_ref() }
}

pub fn executable_address() -> Option<ExecutableAddress> {
    if let Some(i) = sefar() {
        return Some(ExecutableAddress {
            _revision: 0,
            physical_base: i.kernel_phys,
            virtual_base: i.kernel_virt,
        });
    }
    EXECUTABLE_ADDRESS.response().copied()
}

/// Iterate over the physical memory map (sorted by base, non-overlapping).
pub fn memmap() -> Option<impl Iterator<Item = MemmapEntry>> {
    let ours: &[MemmapEntry] = match sefar() {
        // SAFETY: Sefar Boot gives `memmap_count` entries at `memmap`.
        Some(i) => unsafe { core::slice::from_raw_parts(i.memmap, i.memmap_count as usize) },
        None => &[],
    };
    let limine: &[*const MemmapEntry] = match MEMMAP.response() {
        // SAFETY: Limine provides `count` valid entry pointers.
        Some(r) => unsafe { core::slice::from_raw_parts(r.entries, r.count as usize) },
        None if ours.is_empty() => return None,
        None => &[],
    };
    // SAFETY: every pointer in the array refers to a valid entry.
    let limine = limine.iter().map(|&e| unsafe { *e });
    Some(ours.iter().copied().chain(limine))
}

/// # Safety
/// `p` must point to a valid NUL-terminated string with 'static life.
unsafe fn cstr(p: *const u8) -> &'static str {
    // SAFETY: upheld by caller.
    unsafe { core::ffi::CStr::from_ptr(p.cast()).to_str().unwrap_or("?") }
}
