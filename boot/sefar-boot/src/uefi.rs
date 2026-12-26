// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The parts of UEFI the loader uses, written by hand from the UEFI
//! specification (2.10). Tables list unused functions as padding; the
//! offsets that matter are checked below.

use alloc::vec::Vec;
use core::alloc::{GlobalAlloc, Layout};
use core::ffi::c_void;
use core::mem::offset_of;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, Ordering::Relaxed};

pub type Handle = *mut c_void;
pub type Status = usize;
pub const ERROR: usize = 1 << 63;
pub const LOAD_ERROR: Status = ERROR | 1;
pub const PAGE: u64 = 4096;
const LOADER_DATA: u32 = 2;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Guid(pub u32, pub u16, pub u16, pub [u8; 8]);

pub const LOADED_IMAGE: Guid = Guid(
    0x5B1B31A1,
    0x9562,
    0x11D2,
    [0x8E, 0x3F, 0x00, 0xA0, 0xC9, 0x69, 0x72, 0x3B],
);
pub const DEVICE_PATH: Guid = Guid(
    0x09576E91,
    0x6D3F,
    0x11D2,
    [0x8E, 0x39, 0x00, 0xA0, 0xC9, 0x69, 0x72, 0x3B],
);
pub const BLOCK_IO: Guid = Guid(
    0x964E5B21,
    0x6459,
    0x11D2,
    [0x8E, 0x39, 0x00, 0xA0, 0xC9, 0x69, 0x72, 0x3B],
);
pub const FILE_SYSTEM: Guid = Guid(
    0x964E5B22,
    0x6459,
    0x11D2,
    [0x8E, 0x39, 0x00, 0xA0, 0xC9, 0x69, 0x72, 0x3B],
);
pub const GRAPHICS: Guid = Guid(
    0x9042A9DE,
    0x23DC,
    0x4A38,
    [0x96, 0xFB, 0x7A, 0xDE, 0xD0, 0x80, 0x51, 0x6A],
);
pub const EDID_ACTIVE: Guid = Guid(
    0xBD8C1056,
    0x9F36,
    0x44EC,
    [0x92, 0xA8, 0xA6, 0x33, 0x7F, 0x81, 0x79, 0x86],
);
pub const EDID_DISCOVERED: Guid = Guid(
    0x1C0C34F6,
    0xD380,
    0x41FA,
    [0xA0, 0x49, 0x8A, 0xD0, 0x6C, 0x1A, 0x66, 0xAA],
);
pub const ACPI_20: Guid = Guid(
    0x8868E871,
    0xE4F1,
    0x11D3,
    [0xBC, 0x22, 0x00, 0x80, 0xC7, 0x3C, 0x88, 0x81],
);
pub const ACPI_10: Guid = Guid(
    0xEB9D2D30,
    0x2D88,
    0x11D3,
    [0x9A, 0x16, 0x00, 0x90, 0x27, 0x3F, 0xC1, 0x4D],
);

#[repr(C)]
pub struct SystemTable {
    _header: [u8; 24],
    _vendor: *const u16,
    _revision: u32,
    _con_in_handle: Handle,
    pub con_in: *mut TextInput,
    _con_out_handle: Handle,
    pub con_out: *mut TextOutput,
    _std_err: [usize; 2],
    _runtime: *mut c_void,
    pub boot: *mut BootServices,
    pub entries: usize,
    pub tables: *const ConfigTable,
}

#[repr(C)]
pub struct ConfigTable {
    pub guid: Guid,
    pub table: u64,
}

#[repr(C)]
pub struct TextInput {
    _reset: usize,
    pub read_key: unsafe extern "efiapi" fn(*mut TextInput, *mut Key) -> Status,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Key {
    pub scan: u16,
    pub unicode: u16,
}

#[repr(C)]
pub struct TextOutput {
    _reset: usize,
    pub output: unsafe extern "efiapi" fn(*mut TextOutput, *const u16) -> Status,
}

#[repr(C)]
pub struct BootServices {
    _header: [u8; 24],
    _tpl: [usize; 2],
    allocate_pages: unsafe extern "efiapi" fn(u32, u32, usize, *mut u64) -> Status,
    free_pages: unsafe extern "efiapi" fn(u64, usize) -> Status,
    get_memory_map:
        unsafe extern "efiapi" fn(*mut usize, *mut u8, *mut usize, *mut usize, *mut u32) -> Status,
    allocate_pool: unsafe extern "efiapi" fn(u32, usize, *mut *mut u8) -> Status,
    free_pool: unsafe extern "efiapi" fn(*mut u8) -> Status,
    _events: [usize; 6],
    _install: [usize; 3],
    handle_protocol: unsafe extern "efiapi" fn(Handle, *const Guid, *mut *mut c_void) -> Status,
    _notify: [usize; 2],
    locate_handle:
        unsafe extern "efiapi" fn(u32, *const Guid, *mut c_void, *mut usize, *mut Handle) -> Status,
    _images: [usize; 6],
    exit_boot_services: unsafe extern "efiapi" fn(Handle, usize) -> Status,
    _monotonic: usize,
    stall: unsafe extern "efiapi" fn(usize) -> Status,
    set_watchdog: unsafe extern "efiapi" fn(usize, u64, usize, *const u16) -> Status,
}

const _: () = {
    assert!(offset_of!(SystemTable, con_in) == 48);
    assert!(offset_of!(SystemTable, con_out) == 64);
    assert!(offset_of!(SystemTable, boot) == 96);
    assert!(offset_of!(SystemTable, tables) == 112);
    assert!(offset_of!(BootServices, allocate_pages) == 40);
    assert!(offset_of!(BootServices, get_memory_map) == 56);
    assert!(offset_of!(BootServices, handle_protocol) == 152);
    assert!(offset_of!(BootServices, locate_handle) == 176);
    assert!(offset_of!(BootServices, exit_boot_services) == 232);
    assert!(offset_of!(BootServices, stall) == 248);
    assert!(offset_of!(BootServices, set_watchdog) == 256);
    assert!(offset_of!(BlockMedia, last_block) == 24);
    assert!(offset_of!(GraphicsMode, base) == 24);
};

#[repr(C)]
pub struct LoadedImage {
    _revision: u32,
    _parent: Handle,
    _system: *mut SystemTable,
    pub device: Handle,
}

#[repr(C)]
pub struct BlockIo {
    _revision: u64,
    pub media: *const BlockMedia,
    _reset: usize,
    pub read: unsafe extern "efiapi" fn(*mut BlockIo, u32, u64, usize, *mut u8) -> Status,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct BlockMedia {
    pub id: u32,
    pub removable: bool,
    pub present: bool,
    pub partition: bool,
    pub read_only: bool,
    pub write_caching: bool,
    pub block_size: u32,
    pub io_align: u32,
    pub last_block: u64,
}

#[repr(C)]
pub struct FileSystem {
    _revision: u64,
    pub open_volume: unsafe extern "efiapi" fn(*mut FileSystem, *mut *mut File) -> Status,
}

#[repr(C)]
pub struct File {
    _revision: u64,
    pub open: unsafe extern "efiapi" fn(*mut File, *mut *mut File, *const u16, u64, u64) -> Status,
    pub close: unsafe extern "efiapi" fn(*mut File) -> Status,
    _delete: usize,
    pub read: unsafe extern "efiapi" fn(*mut File, *mut usize, *mut u8) -> Status,
    _write: usize,
    pub get_position: unsafe extern "efiapi" fn(*mut File, *mut u64) -> Status,
    pub set_position: unsafe extern "efiapi" fn(*mut File, u64) -> Status,
}

#[repr(C)]
pub struct Graphics {
    pub query: unsafe extern "efiapi" fn(
        *mut Graphics,
        u32,
        *mut usize,
        *mut *const GraphicsInfo,
    ) -> Status,
    pub set: unsafe extern "efiapi" fn(*mut Graphics, u32) -> Status,
    _blt: usize,
    pub mode: *const GraphicsMode,
}

#[repr(C)]
pub struct GraphicsMode {
    pub count: u32,
    pub current: u32,
    pub info: *const GraphicsInfo,
    _info_size: usize,
    pub base: u64,
    pub size: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct GraphicsInfo {
    _version: u32,
    pub width: u32,
    pub height: u32,
    /// 0 RGB, 1 BGR (a byte each), 2 the masks below, 3 no framebuffer.
    pub format: u32,
    pub masks: [u32; 4],
    pub pixels_per_line: u32,
}

#[repr(C)]
pub struct Edid {
    pub size: u32,
    pub data: *const u8,
}

static SYSTEM: AtomicPtr<SystemTable> = AtomicPtr::new(null_mut());
/// Null once boot services are gone: allocation then fails, and the text
/// console is left alone.
static BOOT: AtomicPtr<BootServices> = AtomicPtr::new(null_mut());

/// # Safety
/// `system` must be the firmware's system table, with boot services running.
pub unsafe fn init(system: *mut SystemTable) {
    SYSTEM.store(system, Relaxed);
    // SAFETY: upheld by the caller.
    unsafe {
        BOOT.store((*system).boot, Relaxed);
        // The firmware restarts the computer after 5 minutes otherwise.
        ((*(*system).boot).set_watchdog)(0, 0, 0, core::ptr::null());
    }
}

pub fn system() -> &'static SystemTable {
    // SAFETY: set by `init` before anything else runs, valid for good.
    unsafe { &*SYSTEM.load(Relaxed) }
}

fn boot() -> Option<&'static BootServices> {
    // SAFETY: null, or the table `init` found, until `exit` clears it.
    unsafe { BOOT.load(Relaxed).as_ref() }
}

fn services() -> &'static BootServices {
    boot().expect("boot services are gone")
}

struct Pool;

#[global_allocator]
static POOL: Pool = Pool;

// SAFETY: AllocatePool gives distinct blocks aligned to 8 bytes; larger
// alignments keep the block's own address just before the memory returned.
unsafe impl GlobalAlloc for Pool {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let Some(b) = boot() else {
            return null_mut();
        };
        let extra = if l.align() > 8 { l.align() + 8 } else { 0 };
        let mut p = null_mut();
        // SAFETY: `p` is a valid place for the result.
        if unsafe { (b.allocate_pool)(LOADER_DATA, l.size() + extra, &mut p) } != 0 {
            return null_mut();
        }
        if extra == 0 {
            return p;
        }
        // SAFETY: `extra` leaves room for the pointer and the alignment.
        unsafe {
            let at = p.add(8);
            let at = at.add(at.align_offset(l.align()));
            at.cast::<*mut u8>().sub(1).write(p);
            at
        }
    }

    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        let Some(b) = boot() else {
            return;
        };
        // SAFETY: `p` came from `alloc` with the same layout.
        unsafe {
            let block = if l.align() > 8 {
                p.cast::<*mut u8>().sub(1).read()
            } else {
                p
            };
            (b.free_pool)(block);
        }
    }
}

/// Whole pages of loader memory, zeroed; their physical address.
pub fn allocate_pages(pages: u64) -> Option<u64> {
    allocate(0, 0, pages) // AllocateAnyPages
}

/// Give back pages of `allocate_pages`; nothing may use them any more.
pub fn free_pages(at: u64, pages: u64) {
    // SAFETY: the caller's own pages, as it says.
    unsafe { (services().free_pages)(at, pages as usize) };
}

/// The same as `allocate_pages`, all below the address `end`.
pub fn allocate_below(end: u64, pages: u64) -> Option<u64> {
    allocate(1, end - 1, pages) // AllocateMaxAddress
}

fn allocate(how: u32, mut at: u64, pages: u64) -> Option<u64> {
    // SAFETY: the pages returned are ours alone, and the firmware runs with
    // memory mapped at its physical addresses.
    unsafe {
        if (services().allocate_pages)(how, LOADER_DATA, pages as usize, &mut at) != 0 {
            return None;
        }
        core::ptr::write_bytes(at as *mut u8, 0, (pages * PAGE) as usize);
    }
    Some(at)
}

pub fn protocol<T>(handle: Handle, guid: &Guid) -> Option<*mut T> {
    let mut p = null_mut();
    // SAFETY: `handle` came from the firmware; `p` is a valid place.
    let s = unsafe { (services().handle_protocol)(handle, guid, &mut p) };
    (s == 0 && !p.is_null()).then_some(p.cast())
}

/// Every handle that has the protocol `guid`.
pub fn handles(guid: &Guid) -> Vec<Handle> {
    let mut list: Vec<Handle> = Vec::new();
    for _ in 0..4 {
        let mut size = list.len() * size_of::<Handle>();
        // SAFETY: ByProtocol (2); `list` has room for `size` bytes.
        let s = unsafe {
            (services().locate_handle)(2, guid, null_mut(), &mut size, list.as_mut_ptr())
        };
        let n = size / size_of::<Handle>();
        if s == 0 {
            list.truncate(n);
            return list;
        }
        if n <= list.len() {
            break; // not "buffer too small": there are none
        }
        list.resize(n, null_mut());
    }
    Vec::new()
}

pub fn stall(us: usize) {
    // SAFETY: only waits.
    unsafe { (services().stall)(us) };
}

pub fn key() -> Option<Key> {
    let input = system().con_in;
    if input.is_null() {
        return None;
    }
    let mut k = Key::default();
    // SAFETY: the firmware's console, while boot services run.
    (unsafe { ((*input).read_key)(input, &mut k) } == 0).then_some(k)
}

/// Write to the firmware's text console (while boot services run).
pub fn print(s: &str) {
    let out = system().con_out;
    if boot().is_none() || out.is_null() {
        return;
    }
    let mut buf = [0u16; 2];
    for c in s
        .chars()
        .flat_map(|c| (c == '\n').then_some('\r').into_iter().chain([c]))
    {
        buf[0] = if (c as u32) < 0x10000 {
            c as u16
        } else {
            b'?' as u16
        };
        // SAFETY: a NUL-terminated string of one character.
        unsafe { ((*out).output)(out, buf.as_ptr()) };
    }
}

/// The firmware's memory map.
pub struct Map {
    buf: Vec<u64>,
    pub size: usize,
    pub stride: usize,
    key: usize,
}

impl Map {
    /// Room for the map as it is now and as it may grow.
    pub fn new() -> Self {
        let (mut size, mut key, mut stride, mut version) = (0, 0, 0, 0);
        // SAFETY: a size of 0 only asks for the size needed.
        unsafe {
            (services().get_memory_map)(&mut size, null_mut(), &mut key, &mut stride, &mut version)
        };
        Self {
            buf: alloc::vec![0; size / 8 + 4096],
            size: 0,
            stride: 0,
            key: 0,
        }
    }

    pub fn read(&mut self) -> bool {
        let mut version = 0;
        self.size = self.buf.len() * 8;
        // SAFETY: `buf` has `size` bytes. This call allocates nothing.
        let s = unsafe {
            (services().get_memory_map)(
                &mut self.size,
                self.buf.as_mut_ptr().cast(),
                &mut self.key,
                &mut self.stride,
                &mut version,
            )
        };
        s == 0 && self.stride >= 40
    }

    pub fn address(&self) -> u64 {
        self.buf.as_ptr() as u64
    }

    /// (type, first address, pages) of each region.
    pub fn regions(&self) -> impl Iterator<Item = (u32, u64, u64)> + Clone + '_ {
        // `stride` is a multiple of 8 (the descriptor holds u64s).
        let words = (self.stride / 8).max(5);
        self.buf[..self.size / 8]
            .chunks_exact(words)
            .map(|d| (d[0] as u32, d[1], d[3]))
    }

    /// The most regions the buffer could hold.
    pub fn capacity(&self) -> usize {
        self.buf.len() / 5
    }
}

/// End boot services. `map` then holds the final memory map. After a first
/// failure (the map changed in between) only these two calls are allowed.
pub fn exit(image: Handle, map: &mut Map) -> bool {
    for _ in 0..8 {
        if !map.read() {
            return false;
        }
        // SAFETY: `image` is this program; nothing uses boot services
        // afterwards (BOOT is cleared).
        if unsafe { (services().exit_boot_services)(image, map.key) } == 0 {
            BOOT.store(null_mut(), Relaxed);
            return true;
        }
    }
    false
}
