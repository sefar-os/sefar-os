// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Installing Sefar OS on a disk: a GPT with an EFI System Partition (the
//! boot partition: the loader, the kernel and the initrd, laid out as on the
//! ISO), a FAT32 partition named SEFAR for settings and saved files
//! (`/disk`), and an ext2 partition labelled SEFAR-DATA for Unix files
//! (`/data`: owners, modes, links) taking the rest of the disk.
//!
//! The whole disk is erased. User space reaches this only through two
//! system calls (`disk_list`, `install`); there is no way to write raw
//! sectors, and installing needs an unsandboxed root process. The disk is
//! named by its index *and* its size, so a change in the device list cannot
//! redirect the write.

use crate::drivers::block::{self, BlockDevice, SECTOR};
use crate::errno::{Errno, KResult};
use crate::fs::fat::{self, BASIC_DATA_TYPE, ESP_TYPE, Fat};
use crate::fs::{FileSystem, file};
use alloc::borrow::Cow;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use sefar_system_update::menu;

/// Boot partition size on a small disk (256 MiB): one version of the
/// system. From `BIG` on it is 1 GiB, room for two (update.rs).
pub const ESP_SECTORS: u64 = 256 * 2048;
const BIG_ESP_SECTORS: u64 = 1024 * 2048;
const BIG: u64 = 8 * 1024 * 2048;
/// Where partitions start (1 MiB).
const ALIGN: u64 = 2048;
/// Smallest disk accepted: boot partition plus 64 MiB for saved files and
/// 64 MiB for the ext2 volume.
pub const MIN_SECTORS: u64 = ALIGN + ESP_SECTORS + 2 * 64 * 2048 + 34;
/// The FAT32 save partition: a quarter of what follows the boot partition,
/// between 64 and 512 MiB; the ext2 volume gets the rest.
const SAVE_MIN: u64 = 64 * 2048;
const SAVE_MAX: u64 = 512 * 2048;
/// GPT "Linux file system" partition type (the ext2 volume).
const LINUX_FS_TYPE: [u8; 16] = fat::guid(
    0x0FC63DAF,
    0x8483,
    0x4772,
    [0x8E, 0x79, 0x3D, 0x69, 0xD8, 0x47, 0x7D, 0xE4],
);
/// ext2 with 4 KiB blocks counts them in 32 bits: at most 16 TiB (more of
/// a larger disk stays unused).
const MAX_EXT2_SECTORS: u64 = (u32::MAX as u64) * 8;

pub struct DiskInfo {
    pub name: String,
    pub sectors: u64,
    pub read_only: bool,
    /// It holds the volume mounted at /disk.
    pub in_use: bool,
    /// It already has a partition table (MBR or GPT).
    pub partitioned: bool,
    /// The running system was started from it.
    pub boot: bool,
    /// It holds an earlier Sefar OS install (or an install that stopped
    /// half-way): the partition layout `install` makes. Such a disk may be
    /// installed over even while it holds /disk (not when the system
    /// started from it).
    pub earlier: bool,
    /// It is a member of an Intel RST (firmware RAID) array: installing on
    /// it alone would break the array, so it is refused.
    pub raid: bool,
}

/// Intel RST (Matrix Storage Manager) metadata starts with this text, in
/// the second sector from the end of each member disk.
const IMSM_SIGNATURE: &[u8] = b"Intel Raid ISM Cfg Sig. ";

/// Is `d` a member of an Intel RST array? Its metadata block is read only.
pub fn is_raid_member(d: &dyn BlockDevice) -> bool {
    let mut s = [0u8; SECTOR];
    d.sectors() >= 2 && d.read(d.sectors() - 2, &mut s).is_ok() && s.starts_with(IMSM_SIGNATURE)
}

/// Does `d` have the layout `install` makes: GPT, an EFI System Partition
/// first and a partition named SEFAR second?
fn is_earlier_install(d: &dyn BlockDevice) -> bool {
    boot_partition(d).is_some()
}

/// Where the boot partition of an earlier install starts.
pub fn boot_partition(d: &dyn BlockDevice) -> Option<u64> {
    let mut h = [0u8; SECTOR];
    if d.read(1, &mut h).is_err() || &h[0..8] != b"EFI PART" {
        return None;
    }
    let table = u64::from_le_bytes(h[72..80].try_into().unwrap());
    let size = u32::from_le_bytes(h[84..88].try_into().unwrap()) as usize;
    let mut t = [0u8; SECTOR];
    if size != 128 || table >= d.sectors() || d.read(table, &mut t).is_err() {
        return None;
    }
    let ours = t[0..16] == ESP_TYPE && fat::is_save_name(&t[128 + 56..256]);
    ours.then(|| u64::from_le_bytes(t[32..40].try_into().unwrap()))
}

/// Is `d` the disk the kernel was loaded from? Compares the loader's record of
/// that disk with the disk's GPT GUID (or, without a GPT, its MBR
/// signature).
fn is_boot_disk(d: &dyn BlockDevice, s0: &[u8; SECTOR]) -> bool {
    let Some((mbr_id, gpt_id)) = crate::boot::boot_disk_id() else {
        return false;
    };
    let mut h = [0u8; SECTOR];
    if d.read(1, &mut h).is_ok() && &h[0..8] == b"EFI PART" {
        return gpt_id != [0; 16] && h[56..72] == gpt_id;
    }
    mbr_id != 0 && s0[440..444] == mbr_id.to_le_bytes()
}

/// Report the boot disk (if it is one we know) in the boot log.
/// Is `dev` the disk the system started from?
pub fn is_boot_device(dev: &dyn BlockDevice) -> bool {
    let mut s0 = [0u8; SECTOR];
    dev.read(0, &mut s0).is_ok() && s0[510] == 0x55 && s0[511] == 0xAA && is_boot_disk(dev, &s0)
}

pub fn log_boot_disk() {
    match disks().iter().find(|d| d.boot) {
        Some(d) => crate::kprintln!("[install] boot disk: {}", d.name),
        None => crate::kprintln!("[install] boot disk: none (CD, network or not found)"),
    }
}

/// The disks the system knows, in the order `install` takes them.
pub fn disks() -> Vec<DiskInfo> {
    let mounted = crate::fs::disk_device();
    let data = crate::fs::data_device();
    block::devices()
        .iter()
        .map(|d| {
            let mut s0 = [0u8; SECTOR];
            let partitioned = d.read(0, &mut s0).is_ok() && s0[510] == 0x55 && s0[511] == 0xAA;
            DiskInfo {
                name: d.name().into(),
                sectors: d.sectors(),
                read_only: d.read_only(),
                in_use: mounted.as_deref() == Some(d.name()) || data.as_deref() == Some(d.name()),
                partitioned,
                boot: partitioned && is_boot_disk(&**d, &s0),
                earlier: partitioned && is_earlier_install(&**d),
                raid: is_raid_member(&**d),
            }
        })
        .collect()
}

/// The files that go on the boot partition: (path, contents).
pub struct Payload {
    /// The kernel and the initrd are read where the boot loader put them: a
    /// copy of them may not fit in memory.
    pub files: Vec<(&'static str, Cow<'static, [u8]>)>,
    /// Files for the new save partition: settings carried over from the
    /// running system (the desktop's language).
    pub save_files: Vec<(&'static str, Vec<u8>)>,
    /// A save partition (SEFAR) holding `repo/`: Firefox's packages on the
    /// USB drive, copied to the new save partition.
    pub repo: Option<Arc<Fat>>,
    /// The same packages as a boot module (`repo.pkgs`, a tar archive the
    /// boot loader read through the firmware): preferred, since it needs
    /// no driver for the drive the system started from.
    pub pkgs: Option<&'static [u8]>,
}

/// What this running system booted with: the kernel file, the initrd module
/// as loaded, and the loader's UEFI program and menu from /share/install.
pub fn current_payload() -> KResult<Payload> {
    let kernel = crate::boot::executable_file().ok_or(Errno::NoEnt)?;
    let (name, initrd) = crate::boot::modules()
        .find(|(p, _)| p.ends_with(".tar.gz") || p.ends_with(".tar"))
        .ok_or(Errno::NoEnt)?;
    // The language chosen on the USB drive (desktop.cfg) goes along.
    let save_files = crate::fs::read_file("/disk/desktop.cfg")
        .ok()
        .filter(|d| d.len() < 4096)
        .map(|d| alloc::vec![("desktop.cfg", d)])
        .unwrap_or_default();
    // The menu says which loader the image carries: Sefar Boot or Limine.
    // Sefar Boot's has a folder for each version (update.rs).
    let gz = name.ends_with(".gz");
    let (menu, kernel_path, initrd_path) = match crate::fs::read_file("/share/install/boot.conf") {
        Ok(m) => {
            let m = String::from_utf8(m).map_err(|_| Errno::Inval)?;
            let m = menu::place(&m, "boot/a", crate::update::version());
            let initrd = ["boot/a/initrd.tar", "boot/a/initrd.tar.gz"][gz as usize];
            (
                ("boot/sefar/boot.conf", m.into_bytes()),
                "boot/a/kernel",
                initrd,
            )
        }
        Err(_) => {
            let m = crate::fs::read_file("/share/install/limine.conf")?;
            let initrd = ["boot/initrd.tar", "boot/initrd.tar.gz"][gz as usize];
            (("boot/limine/limine.conf", m), "boot/kernel", initrd)
        }
    };
    Ok(Payload {
        files: alloc::vec![
            (
                "EFI/BOOT/BOOTX64.EFI",
                crate::fs::read_file("/share/install/BOOTX64.EFI")?.into()
            ),
            (menu.0, menu.1.into()),
            (kernel_path, kernel.into()),
            (initrd_path, initrd.into()),
        ],
        save_files,
        repo: None,
        pkgs: crate::boot::modules()
            .find(|(p, _)| p.ends_with("repo.pkgs"))
            .map(|(_, d)| d),
    })
}

/// The SEFAR partition with a `repo/` directory on any disk but `skip`.
/// Not only /disk: on a computer with an earlier install, /disk may be the
/// internal disk's partition rather than the USB drive's.
fn find_repo(skip: &str) -> Option<Arc<Fat>> {
    block::devices()
        .into_iter()
        .filter(|d| d.name() != skip)
        .find_map(|d| {
            let fs = Fat::mount(d.clone()).ok()?;
            fs.readdir(&["repo"]).ok()?;
            crate::kprintln!("[install] packages found on {}", d.name());
            Some(fs)
        })
}

/// Install on disk `index` (from `disks()`), which must have `sectors`
/// sectors. A disk that already has a partition table is erased only with
/// `erase`. After every check, and before anything is written, `approve`
/// is asked (the person at the screen); `false` stops with `Perm`.
/// `progress` is told about each stage.
pub fn install(
    index: usize,
    sectors: u64,
    erase: bool,
    approve: &mut dyn FnMut(&DiskInfo) -> KResult<bool>,
    progress: &mut dyn FnMut(&str),
) -> KResult<()> {
    let dev = block::devices().get(index).cloned().ok_or(Errno::NoDev)?;
    let info = &disks()[index];
    if dev.sectors() != sectors {
        return Err(Errno::Inval); // the list changed: not the disk asked for
    }
    if info.read_only {
        return Err(Errno::RoFs);
    }
    if info.boot || info.in_use && !info.earlier || info.raid {
        return Err(Errno::Busy); // the running system's disk, or an array's
    }
    if sectors < MIN_SECTORS {
        return Err(Errno::NoSpc);
    }
    if info.partitioned && !erase {
        return Err(Errno::Exist);
    }
    let mut payload = current_payload()?;
    if payload.pkgs.is_none() {
        payload.repo = find_repo(dev.name());
    }
    if !approve(info)? {
        return Err(Errno::Perm);
    }
    if info.in_use {
        // An earlier install's save partition, about to be erased.
        if crate::fs::disk_device().as_deref() == Some(dev.name()) {
            crate::fs::unmount_disk();
        }
        if crate::fs::data_device().as_deref() == Some(dev.name()) {
            crate::fs::unmount_data();
        }
    }
    install_to(dev.clone(), &payload, progress)?;
    // Best effort, after everything is written: a boot menu entry, so the
    // computer starts this disk even when another system's entry is first.
    // A failure here leaves a complete install (the disk still starts
    // through the firmware's fallback path, EFI/BOOT/BOOTX64.EFI).
    match boot_entry(&*dev) {
        Ok(n) => {
            crate::kprintln!("[install] UEFI boot entry Boot{:04X} first in BootOrder", n);
            progress(&alloc::format!("boot menu entry Boot{:04X} added", n));
        }
        Err(e) => {
            crate::kprintln!("[install] no UEFI boot entry: {}", e);
            progress(&alloc::format!(
                "no boot menu entry ({}); choose the disk in the boot menu",
                e
            ));
        }
    }
    Ok(())
}

/// Add "Sefar OS" to the firmware's boot menu, pointing at the boot
/// partition just written on `dev`.
fn boot_entry(dev: &dyn BlockDevice) -> Result<u16, String> {
    let mut e = [0u8; SECTOR];
    dev.read(2, &mut e)
        .map_err(|_| String::from("cannot read the new partition table"))?;
    let first = u64::from_le_bytes(e[32..40].try_into().unwrap());
    let last = u64::from_le_bytes(e[40..48].try_into().unwrap());
    if e[0..16] != ESP_TYPE {
        return Err("the boot partition is not where it was written".into());
    }
    let target = crate::efi::Target {
        number: 1,
        first,
        sectors: last - first + 1,
        guid: e[16..32].try_into().unwrap(),
        path: "\\EFI\\BOOT\\BOOTX64.EFI",
    };
    // "Sefar OS" was the system's name until 0.59: reinstalling a machine
    // set up then renames its entry.
    crate::efi::add_boot_entry("Sefar OS", &["Sefar OS", "Sefar OS"], &target)
}

/// Partition, format and fill `dev` (no checks: `install` makes them).
pub fn install_to(
    dev: Arc<dyn BlockDevice>,
    payload: &Payload,
    progress: &mut dyn FnMut(&str),
) -> KResult<()> {
    let started = crate::time::now_us();
    let mut last_stage = started;
    let mut progress = |msg: &str| {
        let now = crate::time::now_us();
        crate::kprintln!(
            "[install] +{} ms (total {} ms) -> {}",
            now.saturating_sub(last_stage) / 1000,
            now.saturating_sub(started) / 1000,
            msg
        );
        last_stage = now;
        progress(msg);
    };
    progress("writing the partition table");
    let (esp, data, unix) = write_gpt(&*dev)?;
    progress("formatting the boot partition");
    fat::format(&*dev, esp.0, esp.1, "SEFAR BOOT")?;
    progress("formatting the save partition");
    fat::format(&*dev, data.0, data.1, "SEFAR")?;
    progress("formatting the data partition (ext2)");
    let mut last = 0;
    crate::fs::ext2::format_with(&*dev, unix.0, unix.1, crate::fs::DATA_LABEL, &mut |pct| {
        if pct >= last + 10 {
            last = pct - pct % 10;
            progress(&alloc::format!(
                "formatting the data partition (ext2): {}%",
                last
            ));
        }
    })?;
    progress("copying the boot files");
    let boot = Fat::mount_at(dev.clone(), esp.0)?;
    for (path, data) in &payload.files {
        write_file(&boot, path, data)?;
    }
    drop(boot);
    let _ = dev.flush();
    // Read them back from the disk (a fresh mount: nothing cached) and
    // compare. On the HP desktop the installed initrd was damaged ("bad
    // stored block", no /bin/init) and the disk would not start; a copy
    // that differs is written again once, then the install fails loudly.
    progress("checking the boot files");
    for (path, data) in &payload.files {
        if let Some(at) = differs(&dev, esp.0, path, data)? {
            crate::kprintln!(
                "[install] {} differs at byte {}: writing it again",
                path,
                at
            );
            progress(&alloc::format!(
                "{} was not written right; writing it again",
                path
            ));
            write_file(&Fat::mount_at(dev.clone(), esp.0)?, path, data)?;
            let _ = dev.flush();
            if let Some(at) = differs(&dev, esp.0, path, data)? {
                crate::kprintln!("[install] {} still differs at byte {}", path, at);
                progress(&alloc::format!(
                    "{} is damaged on the disk (byte {}): the install stopped",
                    path,
                    at
                ));
                return Err(Errno::Io);
            }
        }
    }
    progress("writing the save files");
    let save = Fat::mount_at(dev.clone(), data.0)?;
    write_file(
        &save,
        "README.txt",
        b"Sefar OS save partition. Files here are kept across reboots (/disk).\n",
    )?;
    for (path, data) in &payload.save_files {
        write_file(&save, path, data)?;
    }
    // Packages carried on the USB drive (a signed Debian archive: Firefox
    // and what it needs) go along, so `apt --repo file:///disk/repo
    // install firefox-esr` works without a network.
    if let Some(tar) = payload.pkgs {
        progress("copying the packages (Firefox)");
        for e in crate::fs::tar::entries(tar) {
            let e = e.map_err(|m| {
                crate::kprintln!("[install] package archive: {}", m);
                Errno::Io
            })?;
            let path = e.path.trim_start_matches("./").trim_end_matches('/');
            if e.is_dir || path.is_empty() {
                continue;
            }
            write_file(&save, &alloc::format!("repo/{path}"), e.data)?;
        }
    } else if let Some(src) = &payload.repo {
        progress("copying the packages (Firefox)");
        copy_tree(src, &mut alloc::vec![String::from("repo")], &save)?;
    } else {
        progress("no packages (repo/) found on another disk: Firefox not copied");
    }
    // A real hard disk keeps recent writes in its own cache: written out
    // now, not lost when the machine is switched off right after.
    if dev.flush().is_err() {
        crate::kprintln!(
            "[install] {}: the drive refused to flush its cache",
            dev.name()
        );
    }
    progress("done");
    Ok(())
}

/// Copy the directory `path` of `src` to the same path on `dst`.
fn copy_tree(src: &Arc<Fat>, path: &mut Vec<String>, dst: &Arc<Fat>) -> KResult<()> {
    let names = src.readdir(&path.iter().map(String::as_str).collect::<Vec<_>>())?;
    for (name, kind) in names {
        if name == "." || name == ".." {
            continue;
        }
        path.push(name);
        let comps: Vec<&str> = path.iter().map(String::as_str).collect();
        if matches!(kind, crate::fs::Kind::Dir) {
            copy_tree(src, path, dst)?;
        } else {
            // In 1 MiB pieces: a package can be larger than the kernel heap
            // should hold at once.
            write_file(dst, &comps.join("/"), &[])?;
            let out = dst.open(&comps, file::flags::WRITE | file::flags::TRUNCATE)?;
            let inp = src.open(&comps, file::flags::READ)?;
            let mut buf = alloc::vec![0u8; 1 << 20];
            loop {
                let n = inp.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                let mut done = 0;
                while done < n {
                    done += out.write(&buf[done..n])?;
                }
            }
        }
        path.pop();
    }
    Ok(())
}

/// Write `data` to `path` (directories made as needed) on `fs`.
pub fn write_file(fs: &Arc<Fat>, path: &str, data: &[u8]) -> KResult<()> {
    let comps: Vec<&str> = path.split('/').collect();
    for i in 1..comps.len() {
        match fs.mkdir(&comps[..i]) {
            Ok(()) | Err(Errno::Exist) => {}
            Err(e) => return Err(e),
        }
    }
    use file::flags::{CREATE, TRUNCATE, WRITE};
    let f = fs.open(&comps, WRITE | CREATE | TRUNCATE)?;
    if fs.install_contiguous(&comps, data)? {
        return Ok(());
    }
    for chunk in data.chunks(64 * 1024) {
        let mut done = 0;
        while done < chunk.len() {
            let n = f.write(&chunk[done..])?;
            if n == 0 {
                return Err(Errno::Io);
            }
            done += n;
        }
    }
    Ok(())
}

/// Where the file `path` on the FAT volume at `base` first differs from
/// `want` (its length if one is shorter), or None when it is the same.
pub fn differs(
    dev: &Arc<dyn BlockDevice>,
    base: u64,
    path: &str,
    want: &[u8],
) -> KResult<Option<usize>> {
    let fs = Fat::mount_at(dev.clone(), base)?;
    let comps: Vec<&str> = path.split('/').collect();
    fs.install_diff(&comps, want)
}

/// A random version-4 GUID in on-disk byte order.
fn random_guid() -> [u8; 16] {
    let mut g = [0u8; 16];
    crate::random::fill(&mut g);
    g[7] = (g[7] & 0x0F) | 0x40;
    g[8] = (g[8] & 0x3F) | 0x80;
    g
}

/// A GPT partition entry (128 bytes).
fn entry(ty: &[u8; 16], first: u64, last: u64, name: &str) -> [u8; 128] {
    let mut e = [0u8; 128];
    e[0..16].copy_from_slice(ty);
    e[16..32].copy_from_slice(&random_guid());
    e[32..40].copy_from_slice(&first.to_le_bytes());
    e[40..48].copy_from_slice(&last.to_le_bytes());
    for (i, u) in name.encode_utf16().take(36).enumerate() {
        e[56 + 2 * i..58 + 2 * i].copy_from_slice(&u.to_le_bytes());
    }
    e
}

/// A GPT header at `my`, with the other copy at `alt` and the entries at
/// `entries`.
#[allow(clippy::too_many_arguments)]
fn header(
    my: u64,
    alt: u64,
    first_usable: u64,
    last_usable: u64,
    disk: &[u8; 16],
    entries: u64,
    entries_crc: u32,
) -> [u8; SECTOR] {
    let mut h = [0u8; SECTOR];
    h[0..8].copy_from_slice(b"EFI PART");
    h[8..12].copy_from_slice(&0x0001_0000u32.to_le_bytes());
    h[12..16].copy_from_slice(&92u32.to_le_bytes());
    h[24..32].copy_from_slice(&my.to_le_bytes());
    h[32..40].copy_from_slice(&alt.to_le_bytes());
    h[40..48].copy_from_slice(&first_usable.to_le_bytes());
    h[48..56].copy_from_slice(&last_usable.to_le_bytes());
    h[56..72].copy_from_slice(disk);
    h[72..80].copy_from_slice(&entries.to_le_bytes());
    h[80..84].copy_from_slice(&128u32.to_le_bytes());
    h[84..88].copy_from_slice(&128u32.to_le_bytes());
    h[88..92].copy_from_slice(&entries_crc.to_le_bytes());
    let crc = crate::fs::inflate::crc32(0, &h[..92]);
    h[16..20].copy_from_slice(&crc.to_le_bytes());
    h
}

type Part = (u64, u64);

/// Write a protective MBR and both GPT copies. Returns the boot, save and
/// ext2 partitions as (first sector, sectors).
fn write_gpt(dev: &dyn BlockDevice) -> KResult<(Part, Part, Part)> {
    let n = dev.sectors();
    const TABLE: u64 = 32; // 128 entries of 128 bytes
    let first_usable = 2 + TABLE;
    let last_usable = n - 1 - TABLE - 1;
    let esp = (
        ALIGN,
        if n >= BIG {
            BIG_ESP_SECTORS
        } else {
            ESP_SECTORS
        },
    );
    let data_first = esp.0 + esp.1;
    let end = (last_usable + 1) / ALIGN * ALIGN;
    let rest = end - data_first;
    let save = (rest / 4).clamp(SAVE_MIN, SAVE_MAX) / ALIGN * ALIGN;
    let data = (data_first, save);
    let unix_first = data_first + save;
    let unix = (
        unix_first,
        (end - unix_first).min(MAX_EXT2_SECTORS / ALIGN * ALIGN),
    );
    if unix.1 < SAVE_MIN {
        return Err(Errno::NoSpc);
    }
    let mut table = alloc::vec![0u8; TABLE as usize * SECTOR];
    table[0..128].copy_from_slice(&entry(
        &ESP_TYPE,
        esp.0,
        esp.0 + esp.1 - 1,
        "EFI system partition",
    ));
    table[128..256].copy_from_slice(&entry(
        &BASIC_DATA_TYPE,
        data.0,
        data.0 + data.1 - 1,
        "SEFAR",
    ));
    table[256..384].copy_from_slice(&entry(
        &LINUX_FS_TYPE,
        unix.0,
        unix.0 + unix.1 - 1,
        crate::fs::DATA_LABEL,
    ));
    let crc = crate::fs::inflate::crc32(0, &table);
    let disk = random_guid();
    // Clear the first MiB (old boot code, partition tables, file systems).
    dev.write(0, &alloc::vec![0u8; ALIGN as usize * SECTOR])?;
    let mut mbr = [0u8; SECTOR];
    mbr[446 + 1..446 + 4].copy_from_slice(&[0x00, 0x02, 0x00]); // CHS of LBA 1
    mbr[446 + 4] = 0xEE; // GPT protective
    mbr[446 + 5..446 + 8].copy_from_slice(&[0xFF, 0xFF, 0xFF]);
    mbr[446 + 8..446 + 12].copy_from_slice(&1u32.to_le_bytes());
    mbr[446 + 12..446 + 16].copy_from_slice(&((n - 1).min(0xFFFF_FFFF) as u32).to_le_bytes());
    mbr[510] = 0x55;
    mbr[511] = 0xAA;
    dev.write(0, &mbr)?;
    let backup_entries = n - 1 - TABLE;
    dev.write(2, &table)?;
    dev.write(backup_entries, &table)?;
    dev.write(
        1,
        &header(1, n - 1, first_usable, last_usable, &disk, 2, crc),
    )?;
    dev.write(
        n - 1,
        &header(
            n - 1,
            1,
            first_usable,
            last_usable,
            &disk,
            backup_entries,
            crc,
        ),
    )?;
    Ok((esp, data, unix))
}
