// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Updating an installed Sefar OS (docs/system-update-plan.md): a new
//! kernel and initrd on the boot partition; the partitions with accounts,
//! settings and files are not touched.
//!
//! The boot partition keeps two versions, in `/boot/a` and `/boot/b`. An
//! update is written into the folder that is not in use, read back from the
//! disk and checked, and only then made the one that starts, by one rename
//! (`swap`). Until then the computer starts as before; afterwards the
//! version before stays as the menu's `previous` entry.
//!
//! Two ways lead here: `from_usb`, a system started from a USB drive that
//! updates the disk in this computer, and `from_file`, the running system
//! with an `.update` file signed with the system's key. On a boot partition
//! too small for two versions (256 MiB, installed before 0.62.0) only the
//! first is possible, and writes the new one in the old one's place: if it
//! is broken off, the USB drive is still there to do it again.

use crate::drivers::block::{self, BlockDevice};
use crate::errno::{Errno, KResult};
use crate::fs::fat::Fat;
use crate::fs::file::{FileObj, FileRef, flags};
use crate::fs::{FileSystem, Kind};
use crate::install::{self, DiskInfo};
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};
use sefar_system_update::{self as format, Hash, Manifest, Sha256, Version, menu};

const CONF: &str = "boot/sefar/boot.conf";
const NEXT_CONF: &str = "boot/sefar/boot.new";
const LOADER: &str = "EFI/BOOT/BOOTX64.EFI";
/// Where a version can be; "boot" on disks installed before 0.62.0.
const PLACES: [&str; 3] = ["boot/a", "boot/b", "boot"];
/// The files of a version in its folder.
const FILES: [&str; 3] = ["kernel", "initrd.tar.gz", "initrd.tar"];
/// Left free besides the files: directories, the menu, a second loader.
const SPARE: u64 = 4 << 20;
/// Largest menu accepted.
const MAX_MENU: u64 = 64 << 10;

/// What the person is asked to approve.
pub struct Request<'a> {
    pub disk: &'a str,
    /// The version there now, if it says so.
    pub old: Option<Version>,
    pub new: Option<Version>,
    /// The old version stays on the disk.
    pub keeps: bool,
}

type Approve<'a> = &'a mut dyn FnMut(&Request) -> KResult<bool>;
type Progress<'a> = &'a mut dyn FnMut(&str);

/// Of this running system.
pub fn version() -> Option<Version> {
    format::version_of(&crate::fs::read_file("/share/install/version").ok()?)
}

/// One update at a time.
struct Turn;
static BUSY: AtomicBool = AtomicBool::new(false);

impl Turn {
    fn take() -> KResult<Turn> {
        match BUSY.swap(true, Ordering::Acquire) {
            false => Ok(Turn),
            true => Err(Errno::Busy),
        }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        BUSY.store(false, Ordering::Release);
    }
}

/// Put this running system, started from a USB drive or a CD, on disk
/// `index`, which has an earlier Sefar OS.
pub fn from_usb(index: usize, sectors: u64, approve: Approve, progress: Progress) -> KResult<()> {
    let _turn = Turn::take()?;
    let dev = block::devices().get(index).cloned().ok_or(Errno::NoDev)?;
    let info: &DiskInfo = &install::disks()[index];
    if dev.sectors() != sectors {
        return Err(Errno::Inval); // the list changed: not the disk asked for
    }
    if info.read_only {
        return Err(Errno::RoFs);
    }
    if info.boot || info.raid {
        return Err(Errno::Busy);
    }
    if !info.earlier {
        return Err(Errno::NoDev);
    }
    let payload = install::current_payload()?;
    let menu = crate::fs::read_file("/share/install/boot.conf").map_err(|_| Errno::NoSys)?;
    let menu = String::from_utf8(menu).map_err(|_| Errno::Inval)?;
    let base = install::boot_partition(&*dev).ok_or(Errno::NoDev)?;
    let file = |name: &str| {
        let mut all = payload.files.iter();
        all.find(|f| f.0.rsplit('/').next() == Some(name))
    };
    let parts: Vec<(&str, &[u8])> = FILES
        .iter()
        .filter_map(|n| Some((*n, &*file(n)?.1)))
        .collect();
    let disk = Disk {
        dev,
        base,
        name: &info.name,
    };
    disk.switch(
        version(),
        parts.iter().map(|p| p.1.len() as u64).sum(),
        None,
        &mut |boot, dir| {
            for (name, data) in &parts {
                install::write_file(boot, &alloc::format!("{dir}/{name}"), data)?;
            }
            Ok(menu.clone())
        },
        &mut |dir| {
            for (name, data) in &parts {
                let path = alloc::format!("{dir}/{name}");
                if install::differs(&disk.dev, disk.base, &path, data)?.is_some() {
                    return Ok(false);
                }
            }
            Ok(true)
        },
        approve,
        progress,
    )?;
    // The loader last: an older one starts the new menu too.
    let loader = &file("BOOTX64.EFI").ok_or(Errno::NoEnt)?.1;
    if install::differs(&disk.dev, disk.base, LOADER, loader)?.is_some() {
        progress("writing the boot loader");
        disk.swap("EFI/BOOT/BOOTX64.NEW", LOADER, loader)?;
    }
    let boot = disk.mount()?;
    let _ = remove(&boot, "boot/limine/limine.conf");
    let _ = remove(&boot, "boot/limine");
    let _ = disk.dev.flush();
    progress("done");
    Ok(())
}

/// Update the disk this system started from with the `.update` file `f`.
pub fn from_file(f: &FileRef, approve: Approve, progress: Progress) -> KResult<()> {
    let _turn = Turn::take()?;
    let info = install::disks().into_iter().find(|d| d.boot && d.earlier);
    let info = info.ok_or(Errno::NoDev)?;
    let dev = block::devices()
        .into_iter()
        .find(|d| d.name() == info.name)
        .ok_or(Errno::NoDev)?;
    let base = install::boot_partition(&*dev).ok_or(Errno::NoDev)?;
    let m = read_head(f, crate::gfx::SYSTEM_KEY)?;
    if m.loader != boot_info::VERSION {
        return Err(Errno::NoSys); // the loader has to change with it: from USB
    }
    if version().is_some_and(|v| m.version <= v) {
        return Err(Errno::Exist);
    }
    let started = crate::boot::kernel_path().ok_or(Errno::NoSys)?;
    let running = started.trim_start_matches('/').rsplit_once('/');
    let disk = Disk {
        dev,
        base,
        name: &info.name,
    };
    disk.apply(f, &m, running.ok_or(Errno::NoSys)?.0, approve, progress)?;
    progress("done");
    Ok(())
}

/// The description of the `.update` file `f`, which must be signed by `key`
/// and as long as it says.
fn read_head(f: &FileRef, key: &[u8; 32]) -> KResult<Manifest> {
    let size = match f.stat() {
        Some((Kind::File, size)) => size,
        _ => return Err(Errno::Inval),
    };
    f.seek(0, 0)?;
    let mut head = alloc::vec![0u8; size.min(format::HEAD as u64) as usize];
    read_exact(&**f, &mut head)?;
    let m = format::open(&head, key).map_err(|e| match e {
        format::Error::BadSignature => Errno::Acces,
        _ => Errno::Inval,
    })?;
    (m.total() == size).then_some(m).ok_or(Errno::Inval)
}

/// Copy the files of `f` into `dir`; their menu, which stays in memory.
fn unpack(f: &FileRef, m: &Manifest, boot: &Arc<Fat>, dir: &str) -> KResult<String> {
    f.seek(m.start as i64, 0)?;
    let mut text = Vec::new();
    let mut buf = alloc::vec![0u8; 1 << 20];
    for (i, want) in m.files.iter().enumerate() {
        let out = match i {
            0 if want.size > MAX_MENU => return Err(Errno::Inval),
            0 => None,
            _ => {
                let path = alloc::format!("{dir}/{}", want.name);
                install::write_file(boot, &path, &[])?;
                Some(boot.open(&parts(&path), flags::WRITE)?)
            }
        };
        let mut h = Sha256::new();
        let mut left = want.size;
        while left > 0 {
            let b = &mut buf[..left.min(1 << 20) as usize];
            read_exact(&**f, b)?;
            h.update(b);
            match &out {
                Some(o) => write_all(&**o, b)?,
                None => text.extend_from_slice(b),
            }
            left -= b.len() as u64;
        }
        // Changed since it was signed. What is on the disk is checked again.
        if format::digest(h) != want.sha256 {
            return Err(Errno::Inval);
        }
    }
    String::from_utf8(text).map_err(|_| Errno::Inval)
}

/// The disk being updated.
struct Disk<'a> {
    dev: Arc<dyn BlockDevice>,
    /// Where its boot partition starts.
    base: u64,
    name: &'a str,
}

impl Disk<'_> {
    /// Fresh from the disk: nothing remembered of what was written.
    fn mount(&self) -> KResult<Arc<Fat>> {
        Fat::mount_at(self.dev.clone(), self.base)
    }

    /// Update from the `.update` file `f`, whose head is `m`, while the
    /// version in the folder `running` runs.
    fn apply(
        &self,
        f: &FileRef,
        m: &Manifest,
        running: &str,
        approve: Approve,
        progress: Progress,
    ) -> KResult<()> {
        self.switch(
            Some(m.version),
            m.files.iter().map(|f| f.size).sum(),
            Some(running),
            &mut |boot, dir| unpack(f, m, boot, dir),
            &mut |dir| {
                let boot = self.mount()?;
                for want in &m.files[1..] {
                    let mut h = Sha256::new();
                    let path = alloc::format!("{dir}/{}", want.name);
                    let size = boot.read_from_disk(&parts(&path), &mut |b| h.update(b))?;
                    if size != want.size || format::digest(h) != want.sha256 {
                        return Ok(false);
                    }
                }
                Ok(true)
            },
            approve,
            progress,
        )
    }

    /// Write version `new` (`need` bytes) with `write`, which gets its
    /// folder and gives its menu; have `check` read it back; make it the
    /// one that starts. `running`: the folder this system started from, if
    /// it is on this disk; then the version there is never given up.
    #[allow(clippy::too_many_arguments)]
    fn switch(
        &self,
        new: Option<Version>,
        need: u64,
        running: Option<&str>,
        write: &mut dyn FnMut(&Arc<Fat>, &str) -> KResult<String>,
        check: &mut dyn FnMut(&str) -> KResult<bool>,
        approve: Approve,
        progress: Progress,
    ) -> KResult<()> {
        let boot = self.mount()?;
        // An update broken off in the wrong moment leaves only the second.
        let now = [CONF, NEXT_CONF]
            .iter()
            .filter_map(|c| read_text(&boot, c))
            .find(|t| menu::entry(t, None).is_some());
        let now = now.unwrap_or_default();
        let old = match running {
            Some(dir) => Some(menu::entry(&now, Some(dir)).ok_or(Errno::NoSys)?),
            None => menu::entry(&now, None),
        };
        // An older system does not come back over a newer one unasked.
        if old.as_ref().and_then(|o| o.version) > new && new.is_some() {
            return Err(Errno::Exist);
        }
        let has_kernel = |dir: &str| size(&boot, &alloc::format!("{dir}/kernel")) > 0;
        let old = old.filter(|o| has_kernel(o.dir));
        // Everything but the old version may go; all of it, if it must.
        let old_dir = old.as_ref().map(|o| o.dir);
        let used = |dir: &str| -> u64 {
            let files = FILES.iter();
            files
                .map(|f| size(&boot, &alloc::format!("{dir}/{f}")))
                .sum()
        };
        let (cluster, _, free) = boot.space().ok_or(Errno::Io)?;
        let free = cluster * free;
        let others = PLACES.iter().filter(|p| Some(**p) != old_dir);
        let room = free + others.clone().map(|p| used(p)).sum::<u64>();
        let keeps = old_dir.is_some() && room >= need + SPARE;
        if !keeps
            && (running.is_some()
                || free + PLACES.iter().map(|p| used(p)).sum::<u64>() < need + SPARE)
        {
            return Err(Errno::NoSpc);
        }
        let asked = Request {
            disk: self.name,
            old: old.as_ref().and_then(|o| o.version),
            new,
            keeps,
        };
        if !approve(&asked)? {
            return Err(Errno::Perm);
        }

        let dir = match old_dir {
            Some("boot/a") => "boot/b",
            _ => "boot/a",
        };
        // Nothing in the menu may lead to a folder that is being written.
        if let (true, Some(o)) = (keeps, &old)
            && others
                .clone()
                .any(|p| now.contains(&alloc::format!("/{p}/kernel")))
        {
            self.swap(NEXT_CONF, CONF, menu::only(o).as_bytes())?;
        }
        progress("removing the version before the last");
        let boot = self.mount()?;
        for p in PLACES.iter().filter(|p| !keeps || Some(**p) != old_dir) {
            for f in FILES {
                match remove(&boot, &alloc::format!("{p}/{f}")) {
                    Ok(()) | Err(Errno::NoEnt | Errno::NotDir) => {}
                    Err(e) => return Err(e),
                }
            }
        }
        // As at an install: written once more if it does not read back.
        for again in [false, true] {
            progress("writing the new version");
            let text = write(&self.mount()?, dir)?;
            let _ = self.dev.flush();
            progress("checking the new version");
            if check(dir)? {
                let text = menu::place(&text, dir, new);
                let text = match &old {
                    Some(o) if keeps => menu::with_previous(&text, o),
                    _ => text,
                };
                // It must lead where the files are.
                if menu::entry(&text, None).is_none_or(|e| e.dir != dir) {
                    return Err(Errno::Inval);
                }
                progress("switching to the new version");
                return self.swap(NEXT_CONF, CONF, text.as_bytes());
            }
            crate::kprintln!("[update] {}: not written right (again: {})", dir, again);
        }
        Err(Errno::Io)
    }

    /// Put `data` in `path`: written beside it as `temp`, checked, then
    /// renamed over it, so that `path` is always whole.
    fn swap(&self, temp: &str, path: &str, data: &[u8]) -> KResult<()> {
        install::write_file(&self.mount()?, temp, data)?;
        let _ = self.dev.flush();
        if install::differs(&self.dev, self.base, temp, data)?.is_some() {
            return Err(Errno::Io);
        }
        self.mount()?.rename(&parts(temp), &parts(path))?;
        let _ = self.dev.flush();
        match install::differs(&self.dev, self.base, path, data)? {
            None => Ok(()),
            Some(_) => Err(Errno::Io),
        }
    }
}

fn parts(path: &str) -> Vec<&str> {
    path.split('/').collect()
}

fn size(boot: &Arc<Fat>, path: &str) -> u64 {
    match boot.stat(&parts(path)) {
        Ok((Kind::File, n)) => n,
        _ => 0,
    }
}

fn remove(boot: &Arc<Fat>, path: &str) -> KResult<()> {
    boot.unlink(&parts(path))
}

fn read_text(boot: &Arc<Fat>, path: &str) -> Option<String> {
    let n = size(boot, path);
    if n == 0 || n > MAX_MENU {
        return None;
    }
    let mut b = alloc::vec![0u8; n as usize];
    read_exact(&*boot.open(&parts(path), flags::READ).ok()?, &mut b).ok()?;
    String::from_utf8(b).ok()
}

fn read_exact(f: &dyn FileObj, mut b: &mut [u8]) -> KResult<()> {
    while !b.is_empty() {
        let n = f.read(b)?;
        if n == 0 {
            return Err(Errno::Inval); // it became shorter
        }
        b = &mut b[n..];
    }
    Ok(())
}

fn write_all(f: &dyn FileObj, mut b: &[u8]) -> KResult<()> {
    while !b.is_empty() {
        b = &b[f.write(b)?..];
    }
    Ok(())
}

/// In QEMU (`make test`): updates of a disk in memory, with the power cut
/// after every number of sectors written.
#[cfg(feature = "ktest")]
pub mod test {
    use super::*;
    use crate::drivers::block::SECTOR;
    use crate::sync::SpinLock;
    use alloc::boxed::Box;
    use alloc::collections::BTreeMap;
    use core::sync::atomic::AtomicU64;

    const SEED: [u8; 32] = [9; 32];
    const BASE: u64 = 2048;
    /// 40 MiB.
    const VOLUME: u64 = 40 * 2048;
    const MENU: &str = "timeout: 0\ndefault_entry: 1\n\n/Sefar OS Desktop\n    path: boot():/boot/kernel\n    module_path: boot():/boot/initrd.tar.gz\n    cmdline: mode=desktop installed\n";

    type Sectors = BTreeMap<u64, Box<[u8; SECTOR]>>;

    /// Keeps what is written until the power goes.
    struct Mem {
        data: SpinLock<Sectors>,
        left: AtomicU64,
        /// Flip a bit of the next large write, as a bad cable would.
        spoil: AtomicBool,
    }

    impl BlockDevice for Mem {
        fn name(&self) -> &str {
            "memdisk"
        }
        fn sectors(&self) -> u64 {
            BASE + VOLUME + 4096
        }
        fn read_only(&self) -> bool {
            false
        }
        fn read(&self, lba: u64, buf: &mut [u8]) -> KResult<()> {
            let d = self.data.lock();
            for (i, s) in buf.chunks_mut(SECTOR).enumerate() {
                match d.get(&(lba + i as u64)) {
                    Some(c) => s.copy_from_slice(&c[..]),
                    None => s.fill(0),
                }
            }
            Ok(())
        }
        fn write(&self, lba: u64, buf: &[u8]) -> KResult<()> {
            let end = lba + (buf.len() / SECTOR) as u64;
            assert!(lba >= BASE && end <= BASE + VOLUME, "outside the partition");
            let mut d = self.data.lock();
            for (i, s) in buf.chunks(SECTOR).enumerate() {
                let left = self.left.load(Ordering::Relaxed);
                if left == 0 {
                    return Err(Errno::Io);
                }
                self.left.store(left - 1, Ordering::Relaxed);
                let mut c = Box::new([0; SECTOR]);
                c.copy_from_slice(s);
                if buf.len() > 8 * SECTOR && self.spoil.swap(false, Ordering::Relaxed) {
                    c[100] ^= 4;
                }
                d.insert(lba + i as u64, c);
            }
            Ok(())
        }
    }

    fn disk(data: Sectors, left: u64) -> Arc<Mem> {
        Arc::new(Mem {
            data: SpinLock::new(data),
            left: AtomicU64::new(left),
            spoil: AtomicBool::new(false),
        })
    }

    /// A file in memory.
    struct Bytes(Vec<u8>, SpinLock<u64>);

    impl FileObj for Bytes {
        fn read(&self, buf: &mut [u8]) -> KResult<usize> {
            let mut at = self.1.lock();
            let from = &self.0[*at as usize..];
            let n = from.len().min(buf.len());
            buf[..n].copy_from_slice(&from[..n]);
            *at += n as u64;
            Ok(n)
        }
        fn write(&self, _: &[u8]) -> KResult<usize> {
            Err(Errno::BadF)
        }
        fn stat(&self) -> Option<(Kind, u64)> {
            Some((Kind::File, self.0.len() as u64))
        }
        fn seek(&self, off: i64, whence: u32) -> KResult<u64> {
            let mut at = self.1.lock();
            *at = crate::fs::file::seek_to(*at, self.0.len() as u64, off, whence)?;
            Ok(*at)
        }
    }

    fn v(minor: u16) -> Version {
        Version([0, minor, 0])
    }

    /// The kernel and the initrd of a version.
    fn files(minor: u16) -> [Vec<u8>; 2] {
        let fill = |n: usize| (0..n).map(|i| (i / 7) as u8 ^ minor as u8).collect();
        [fill(70_001), fill(90_000 + minor as usize)]
    }

    fn update(minor: u16) -> Vec<u8> {
        let [kernel, initrd] = files(minor);
        let parts = [MENU.as_bytes(), &kernel, &initrd];
        let sums = parts.map(|p| (p.len() as u64, format::sha256(p)));
        let mut f = format::pack(v(minor), 1, sums, &SEED);
        parts.iter().for_each(|p| f.extend_from_slice(p));
        f
    }

    fn apply(d: &Arc<Mem>, file: Vec<u8>, running: &str) -> KResult<()> {
        let f: FileRef = Arc::new(Bytes(file, SpinLock::new(0)));
        let m = read_head(&f, &tls_key())?;
        on(d).apply(&f, &m, running, &mut |_| Ok(true), &mut |_| {})
    }

    fn tls_key() -> [u8; 32] {
        format::public_key(&SEED)
    }

    fn on(d: &Arc<Mem>) -> Disk<'static> {
        Disk {
            dev: d.clone(),
            base: BASE,
            name: "memdisk",
        }
    }

    /// The versions the loader could start, first the one it would. Each
    /// must be whole.
    fn starts(d: &Arc<Mem>) -> Vec<(Option<Version>, String)> {
        let boot = on(d).mount().expect("the boot partition mounts");
        let menu = [CONF, NEXT_CONF]
            .iter()
            .filter_map(|c| read_text(&boot, c))
            .find(|t| menu::entry(t, None).is_some())
            .expect("a menu");
        let mut all = Vec::new();
        for p in PLACES {
            let Some(e) = menu::entry(&menu, Some(p)) else {
                continue;
            };
            let minor = e.version.map_or(61, |v| v.0[1]);
            for (name, want) in FILES.iter().zip(files(minor)) {
                let path = alloc::format!("{p}/{name}");
                let bad = install::differs(&on(d).dev, BASE, &path, &want);
                assert_eq!(bad, Ok(None), "{} of {}", path, minor);
            }
            let first = menu::entry(&menu, None).unwrap().dir == p;
            all.insert(if first { 0 } else { all.len() }, (e.version, p.into()));
        }
        all
    }

    /// A disk with version `minor` in `dir` (61: installed before there
    /// were two, without a number).
    fn installed(minor: u16, dir: &str) -> Arc<Mem> {
        let d = disk(BTreeMap::new(), u64::MAX);
        crate::fs::fat::format(&*d, BASE, VOLUME, "SEFAR BOOT").unwrap();
        let boot = on(&d).mount().unwrap();
        for (name, data) in FILES.iter().zip(files(minor)) {
            install::write_file(&boot, &alloc::format!("{dir}/{name}"), &data).unwrap();
        }
        let version = (minor > 61).then(|| v(minor));
        let text = menu::place(MENU, dir, version);
        install::write_file(&boot, CONF, text.as_bytes()).unwrap();
        d
    }

    fn copy(d: &Arc<Mem>, left: u64) -> Arc<Mem> {
        disk(d.data.lock().clone(), left)
    }

    /// Update `d` to `minor` with the power cut after 0, 1, 2… sectors:
    /// whatever was reached, a whole version starts, and the update can be
    /// done again. Returns the updated disk.
    fn cut_everywhere(d: &Arc<Mem>, minor: u16, running: &str) -> Arc<Mem> {
        let before = starts(d);
        let here = |s: &[(Option<Version>, String)]| s.iter().any(|(_, p)| p == running);
        assert!(here(&before));
        let whole = copy(d, u64::MAX);
        apply(&whole, update(minor), running).unwrap();
        let all = u64::MAX - whole.left.load(Ordering::Relaxed);
        let mut n = 0;
        while n < all {
            let cut = copy(d, n);
            assert!(apply(&cut, update(minor), running).is_err(), "cut at {}", n);
            let cut = copy(&cut, u64::MAX); // the power is back
            let s = starts(&cut);
            assert!(s[0].0 == Some(v(minor)) || here(&s), "cut at {}", n);
            // Not after every one: each is a whole update.
            if n % 64 == 0 {
                let (again, from) = (&cut, s[0].1.clone());
                match apply(again, update(minor + 1), &from) {
                    Ok(()) => assert_eq!(starts(again)[0].0, Some(v(minor + 1))),
                    Err(e) => panic!("again after a cut at {}: {:?}", n, e),
                }
            }
            // Every sector of the menus and tables; the files in steps.
            n += if n < 24 || n + 24 > all { 1 } else { 5 };
        }
        whole
    }

    /// From USB where only one version fits: broken off anywhere, doing it
    /// again puts it right.
    fn in_place(d: &Arc<Mem>) {
        let new = files(70);
        let (cluster, _, free) = on(d).mount().unwrap().space().unwrap();
        // More than is free without the version there.
        let need = cluster * free + 200_000 - SPARE;
        let run = |d: &Arc<Mem>| -> KResult<Option<bool>> {
            let mut asked = None;
            on(d).switch(
                Some(v(70)),
                need,
                None,
                &mut |boot, dir| {
                    for (name, data) in FILES.iter().zip(&new) {
                        install::write_file(boot, &alloc::format!("{dir}/{name}"), data)?;
                    }
                    Ok(MENU.into())
                },
                &mut |_| Ok(true),
                &mut |r| {
                    asked = Some(r.keeps);
                    Ok(true)
                },
                &mut |_| {},
            )?;
            Ok(asked)
        };
        let whole = copy(d, u64::MAX);
        assert_eq!(run(&whole), Ok(Some(false)), "it replaces the one there");
        assert_eq!(starts(&whole).len(), 1);
        let all = u64::MAX - whole.left.load(Ordering::Relaxed);
        for n in (0..all).step_by(17) {
            let cut = copy(d, n);
            assert!(run(&cut).is_err(), "in place, cut at {}", n);
            let again = copy(&cut, u64::MAX);
            assert!(run(&again).is_ok(), "again after a cut at {}", n);
            assert_eq!(starts(&again)[0].0, Some(v(70)));
        }
    }

    pub fn update_files() {
        // From the layout with one version, to two, to the other folder.
        let d = installed(61, "boot");
        let names = |d| -> Vec<_> { starts(d).into_iter().map(|s| (s.0, s.1)).collect() };
        let d = cut_everywhere(&d, 62, "boot");
        assert_eq!(
            names(&d),
            [(Some(v(62)), "boot/a".into()), (None, "boot".into())]
        );
        let d = cut_everywhere(&d, 63, "boot/a");
        let both = [
            (Some(v(63)), "boot/b".into()),
            (Some(v(62)), "boot/a".into()),
        ];
        assert_eq!(names(&d), both);
        let boot = on(&d).mount().unwrap();
        assert_eq!(size(&boot, "boot/kernel"), 0, "the first one is gone");
        // While the previous version runs: the newer, given up, goes.
        let d = cut_everywhere(&d, 64, "boot/a");
        let both = [
            (Some(v(64)), "boot/b".into()),
            (Some(v(62)), "boot/a".into()),
        ];
        assert_eq!(names(&d), both);

        in_place(&d);

        // Refused, and nothing on the disk changes.
        let before = d.data.lock().clone();
        let good = update(65);
        let mut bad = good.clone();
        bad[30] ^= 1;
        assert_eq!(apply(&d, bad, "boot/b"), Err(Errno::Acces), "changed");
        let short = good[..good.len() - 1].to_vec();
        assert_eq!(apply(&d, short, "boot/b"), Err(Errno::Inval), "cut short");
        assert_eq!(apply(&d, b"hello".to_vec(), "boot/b"), Err(Errno::Inval));
        assert_eq!(apply(&d, update(63), "boot/b"), Err(Errno::Exist), "older");
        let f: FileRef = Arc::new(Bytes(good.clone(), SpinLock::new(0)));
        assert_eq!(
            read_head(&f, crate::gfx::SYSTEM_KEY).err(),
            Some(Errno::Acces),
            "another key"
        );
        let m = read_head(&f, &tls_key()).unwrap();
        let no = on(&d).apply(&f, &m, "boot/b", &mut |_| Ok(false), &mut |_| {});
        assert_eq!(no, Err(Errno::Perm), "declined");
        let mut never = |_: &Arc<Fat>, _: &str| -> KResult<String> { panic!("written") };
        let big = on(&d).switch(
            Some(v(65)),
            VOLUME * 512,
            Some("boot/b"),
            &mut never,
            &mut |_| Ok(true),
            &mut |_| panic!("asked"),
            &mut |_| {},
        );
        assert_eq!(big, Err(Errno::NoSpc), "no room for two");
        let old = on(&d).switch(
            Some(v(63)),
            1000,
            None,
            &mut never,
            &mut |_| Ok(true),
            &mut |_| panic!("asked"),
            &mut |_| {},
        );
        assert_eq!(old, Err(Errno::Exist), "an older one from USB");
        assert!(*d.data.lock() == before, "nothing changed");

        // A file damaged after the signed head: found before the switch.
        let mut bad = good.clone();
        let last = bad.len() - 1;
        bad[last] ^= 1;
        assert_eq!(apply(&d, bad, "boot/b"), Err(Errno::Inval), "damaged");
        assert_eq!(names(&d), [(Some(v(64)), "boot/b".into())]);
        // Damaged on the way to the disk: written again.
        d.spoil.store(true, Ordering::Relaxed);
        apply(&d, good, "boot/b").unwrap();
        assert!(!d.spoil.load(Ordering::Relaxed));
        assert_eq!(names(&d)[0], (Some(v(65)), "boot/a".into()));
    }
}
