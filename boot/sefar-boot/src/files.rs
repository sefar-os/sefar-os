// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Finding the boot files: on the FAT partition the loader itself came from
//! (an installed disk), else on the ISO 9660 file system of the whole disk
//! that partition is on (a CD, or a USB drive written from the ISO).

use crate::uefi::{self, BlockIo, BlockMedia, File, FileSystem, Handle, LoadedImage, PAGE};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr::null_mut;
use sefar_boot::disk::{self, Disk};
use sefar_boot::iso9660::Iso;

pub const CONFIG: &str = "/boot/sefar/boot.conf";
/// The menu an update was about to put in its place (kernel/src/update.rs):
/// read when the other is missing or damaged.
pub const NEXT_CONFIG: &str = "/boot/sefar/boot.new";
/// One read of the firmware's.
const CHUNK: usize = 1 << 20;

/// A file in memory, in pages of its own.
#[derive(Clone, Copy)]
pub struct Loaded {
    pub phys: u64,
    pub size: u64,
}

impl Loaded {
    pub fn bytes(&self) -> &'static [u8] {
        // SAFETY: pages allocated for this file, never freed or changed.
        unsafe { core::slice::from_raw_parts(self.phys as *const u8, self.size as usize) }
    }
}

pub enum Source {
    Fat(*mut File),
    Iso(Iso, BlockDisk),
}

pub struct Boot {
    pub source: Source,
    /// The whole disk's MBR signature and GPT disk GUID; zero for a CD.
    pub identity: (u32, [u8; 16]),
}

pub fn find(image: Handle) -> Result<Boot, String> {
    let loaded = uefi::protocol::<LoadedImage>(image, &uefi::LOADED_IMAGE)
        .ok_or("the firmware does not say where this program came from")?;
    // SAFETY: the protocol of this running image.
    let device = unsafe { (*loaded).device };
    let mut whole = whole_disk(device);
    if let Some(root) = fat_root(device)
        && let Some(f) = open_fat(root, CONFIG).or_else(|| open_fat(root, NEXT_CONFIG))
    {
        close(f);
        crate::log!("boot files: the FAT partition of this program");
        return Ok(Boot {
            identity: whole.as_mut().map(BlockDisk::identity).unwrap_or_default(),
            source: Source::Fat(root),
        });
    }
    if let Some(mut d) = whole
        && let Some(iso) = with_config(&mut d)
    {
        return Ok(from_iso(iso, d));
    }
    // A firmware whose device paths do not lead there: any disk with our
    // menu, if there is only one.
    let mut found: Vec<(Iso, BlockDisk)> = uefi::handles(&uefi::BLOCK_IO)
        .into_iter()
        .filter_map(BlockDisk::open)
        .filter(|d| !d.media.partition)
        .filter_map(|mut d| with_config(&mut d).map(|iso| (iso, d)))
        .collect();
    crate::log!("boot files: searched every disk, {} found", found.len());
    match (found.pop(), found.is_empty()) {
        (Some((iso, d)), true) => Ok(from_iso(iso, d)),
        (None, _) => Err(format!("{CONFIG} is not on the boot disk")),
        _ => Err(format!("{CONFIG} is on several disks")),
    }
}

fn with_config(d: &mut BlockDisk) -> Option<Iso> {
    let iso = Iso::open(d).ok()?;
    iso.find(d, CONFIG).ok()?.map(|_| iso)
}

fn from_iso(iso: Iso, mut d: BlockDisk) -> Boot {
    crate::log!(
        "boot files: ISO 9660, sectors of {} bytes",
        d.media.block_size
    );
    Boot {
        identity: d.identity(),
        source: Source::Iso(iso, d),
    }
}

impl Boot {
    /// Read a whole file. `progress` is told the bytes read so far.
    pub fn read(&mut self, path: &str, progress: &mut dyn FnMut(u64)) -> Result<Loaded, String> {
        let size = self.size(path)?;
        self.read_all(path, size, progress)
    }

    fn read_all(
        &mut self,
        path: &str,
        size: u64,
        progress: &mut dyn FnMut(u64),
    ) -> Result<Loaded, String> {
        let fail = |e: &str| format!("{path}: {e}");
        if size == 0 {
            return Err(fail("the file is empty"));
        }
        let phys = uefi::allocate_pages(size.div_ceil(PAGE))
            .ok_or_else(|| fail("not enough memory for the file"))?;
        // SAFETY: just allocated, ours alone.
        let buf = unsafe { core::slice::from_raw_parts_mut(phys as *mut u8, size as usize) };
        let mut done = 0u64;
        match &mut self.source {
            Source::Fat(root) => {
                let f = open_fat(*root, path).ok_or_else(|| fail("not found"))?;
                for part in buf.chunks_mut(CHUNK) {
                    let mut at = 0;
                    while at < part.len() {
                        let mut n = part.len() - at;
                        // SAFETY: `n` bytes of `part` from `at` are ours.
                        let s = unsafe { ((*f).read)(f, &mut n, part[at..].as_mut_ptr()) };
                        if s != 0 || n == 0 {
                            close(f);
                            return Err(fail(&format!("read error {s:#x}")));
                        }
                        at += n;
                    }
                    done += part.len() as u64;
                    progress(done);
                }
                close(f);
            }
            Source::Iso(iso, d) => {
                let e = iso.find(d, path).map_err(fail)?;
                let start = e.ok_or_else(|| fail("not found"))?.offset;
                for part in buf.chunks_mut(CHUNK) {
                    d.read(start + done, part).map_err(fail)?;
                    done += part.len() as u64;
                    progress(done);
                }
            }
        }
        Ok(Loaded { phys, size })
    }

    /// Give back the memory of a file read and not needed.
    pub fn forget(&mut self, f: Loaded) {
        uefi::free_pages(f.phys, f.size.div_ceil(PAGE));
    }

    pub fn size(&mut self, path: &str) -> Result<u64, String> {
        let size = match &mut self.source {
            Source::Fat(root) => open_fat(*root, path).and_then(|f| {
                let mut size = 0;
                // SAFETY: an open file; the largest position means its end.
                let s =
                    unsafe { ((*f).set_position)(f, u64::MAX) | ((*f).get_position)(f, &mut size) };
                close(f);
                (s == 0).then_some(size)
            }),
            Source::Iso(iso, d) => iso
                .find(d, path)
                .map_err(|e| format!("{path}: {e}"))?
                .map(|e| e.size as u64),
        };
        size.ok_or_else(|| format!("{path}: not found on the boot disk"))
    }
}

fn fat_root(device: Handle) -> Option<*mut File> {
    let fs = uefi::protocol::<FileSystem>(device, &uefi::FILE_SYSTEM)?;
    let mut root = null_mut();
    // SAFETY: the firmware's protocol; `root` is a valid place.
    (unsafe { ((*fs).open_volume)(fs, &mut root) } == 0).then_some(root)
}

fn open_fat(root: *mut File, path: &str) -> Option<*mut File> {
    let name: Vec<u16> = path
        .encode_utf16()
        .map(|c| if c == b'/' as u16 { b'\\' as u16 } else { c })
        .chain([0])
        .collect();
    let mut f = null_mut();
    // SAFETY: an open volume and a NUL-terminated name; 1 is "read".
    (unsafe { ((*root).open)(root, &mut f, name.as_ptr(), 1, 0) } == 0).then_some(f)
}

fn close(f: *mut File) {
    // SAFETY: a file `open_fat` opened, not used afterwards.
    unsafe { ((*f).close)(f) };
}

/// A disk read through the firmware's Block I/O.
pub struct BlockDisk {
    io: *mut BlockIo,
    pub media: BlockMedia,
    /// `BOUNCE` bytes, for reads that are not whole aligned sectors.
    bounce: u64,
}

const BOUNCE: usize = 64 << 10;

impl BlockDisk {
    fn open(handle: Handle) -> Option<Self> {
        let io = uefi::protocol::<BlockIo>(handle, &uefi::BLOCK_IO)?;
        // SAFETY: the firmware's protocol and its media description.
        let media = unsafe { *(*io).media };
        let size = media.block_size as usize;
        (media.present && size.is_power_of_two() && (512..=BOUNCE).contains(&size)).then_some(())?;
        Some(Self {
            io,
            media,
            bounce: uefi::allocate_pages(BOUNCE as u64 / PAGE)?,
        })
    }

    /// Whole sectors, into memory the firmware accepts.
    fn sectors(&mut self, lba: u64, to: *mut u8, bytes: usize) -> Result<(), &'static str> {
        let count = (bytes / self.media.block_size as usize) as u64;
        if lba
            .checked_add(count)
            .is_none_or(|e| e > self.media.last_block.saturating_add(1))
        {
            return Err("past the end of the disk");
        }
        // Tried again: a USB drive may fail its first read after it was idle.
        for _ in 0..3 {
            // SAFETY: the caller gives `bytes` bytes at `to`.
            let s = unsafe { ((*self.io).read)(self.io, self.media.id, lba, bytes, to) };
            if s == 0 {
                return Ok(());
            }
        }
        Err("the disk could not be read")
    }

    fn identity(&mut self) -> (u32, [u8; 16]) {
        let mut start = [0u8; 1024];
        // A CD has sectors of 2048 bytes; the partition table in its image
        // is not the disk's.
        if self.media.block_size != 512 || self.read(0, &mut start).is_err() {
            return Default::default();
        }
        disk::identity(&start)
    }
}

impl Disk for BlockDisk {
    fn read(&mut self, mut offset: u64, mut buf: &mut [u8]) -> Result<(), &'static str> {
        let sector = self.media.block_size as usize;
        let align = self.media.io_align.max(1) as usize;
        while !buf.is_empty() {
            let skip = (offset % sector as u64) as usize;
            let lba = offset / sector as u64;
            let whole = buf.len() / sector * sector;
            let n = if skip == 0 && whole > 0 && (buf.as_ptr() as usize).is_multiple_of(align) {
                self.sectors(lba, buf.as_mut_ptr(), whole)?;
                whole
            } else {
                let n = buf.len().min(BOUNCE - skip);
                let from = self.bounce as *mut u8;
                self.sectors(lba, from, (skip + n).next_multiple_of(sector))?;
                // SAFETY: the bounce buffer holds `skip + n` bytes just read.
                buf[..n].copy_from_slice(unsafe { core::slice::from_raw_parts(from.add(skip), n) });
                n
            };
            offset += n as u64;
            buf = &mut buf[n..];
        }
        Ok(())
    }
}

/// The disk (not partition) whose device path the path of `device` starts
/// with: the longest such one.
fn whole_disk(device: Handle) -> Option<BlockDisk> {
    let ours = device_path(device)?;
    uefi::handles(&uefi::BLOCK_IO)
        .into_iter()
        .filter_map(|h| Some((device_path(h)?.len(), h)))
        .filter(|(_, h)| device_path(*h).is_some_and(|p| ours.starts_with(p)))
        .filter_map(|(n, h)| Some((n, BlockDisk::open(h)?)))
        .filter(|(_, d)| !d.media.partition)
        .max_by_key(|(n, _)| *n)
        .map(|(_, d)| d)
}

/// The nodes of a handle's device path, without the end node.
fn device_path(handle: Handle) -> Option<&'static [u8]> {
    let p = uefi::protocol::<u8>(handle, &uefi::DEVICE_PATH)?;
    let mut n = 0;
    // SAFETY: a device path: nodes of (type, subtype, length u16) up to an
    // end node; a length below 4 or a path over 4 KiB is not one.
    unsafe {
        while p.add(n).read() & 0x7F != 0x7F {
            let len = u16::from_le_bytes([p.add(n + 2).read(), p.add(n + 3).read()]) as usize;
            n += len;
            if len < 4 || n > 4096 {
                return None;
            }
        }
        Some(core::slice::from_raw_parts(p, n))
    }
}
