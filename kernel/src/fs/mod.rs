// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Virtual file system.
//!
//! MVP: one in-memory node type backs everything: the read-only tree
//! unpacked from the initrd, the writable `/tmp` (tmpfs) and the device
//! nodes in `/dev`. Disk file systems (FAT32, M7) will plug in behind the
//! same path and file-object API.
//!
//! Lock order: node locks -> heap.

pub(crate) mod demand;
pub mod ext2;
pub mod fat;
pub mod file;
pub mod inflate;
pub mod perm;
pub mod proc;
pub mod shmfs;
pub mod tar;
pub mod union;

use crate::errno::{Errno, KResult};
use crate::sync::SpinLock;
use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;

pub const MAX_PATH: usize = 4096;
pub const MAX_NAME: usize = 255;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Device {
    Console,
    Null,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    File,
    Dir,
    Device(Device),
    /// A symbolic link: its target is the node's data. Only the in-memory
    /// tree has them; `resolve` follows them, nothing else does.
    Symlink,
    /// A named Unix socket (`bind`): only a name to `connect` to; the
    /// listening socket is found through `crate::syscall::unix`.
    Socket,
}

impl Kind {
    /// Numeric kind for `stat`: 1 file, 2 directory, 3 device.
    pub fn code(self) -> u64 {
        match self {
            Kind::File => 1,
            Kind::Dir => 2,
            Kind::Device(_) => 3,
            Kind::Symlink => 4,
            Kind::Socket => 5,
        }
    }
}

pub struct Node {
    pub kind: Kind,
    /// Files: contents may change. Directories: entries may be added/removed.
    pub writable: bool,
    pub(crate) data: SpinLock<Vec<u8>>,
    // Immutable boot executables and resources live for the entire boot. No mutable
    // Vec alias survives once the buffer is exposed to user page tables.
    program: Option<demand::Program>,
    resident: Option<&'static [u8]>,
    children: SpinLock<BTreeMap<String, Arc<Node>>>,
    /// How many names it has (hard links): Linux `st_nlink`.
    names: core::sync::atomic::AtomicU32,
}

impl Node {
    pub fn new(kind: Kind, writable: bool, data: Vec<u8>) -> Arc<Self> {
        Arc::new(Self {
            kind,
            writable,
            data: SpinLock::new(data),
            program: None,
            resident: None,
            children: SpinLock::new(BTreeMap::new()),
            names: core::sync::atomic::AtomicU32::new(1),
        })
    }

    /// A file of the image whose pages many processes may map.
    pub(crate) fn shared(data: Vec<u8>) -> Arc<Self> {
        let mut node = Self::new(Kind::File, false, Vec::new());
        Arc::get_mut(&mut node).unwrap().resident = Some(data.leak());
        node
    }

    fn load_program(&self) -> KResult<Option<Arc<demand::Image>>> {
        self.program.as_ref().map(demand::Program::load).transpose()
    }
    fn data_len(&self) -> u64 {
        if let Some(program) = &self.program {
            return program.size as u64;
        }
        self.resident
            .map_or_else(|| self.data.lock().len(), |d| d.len()) as u64
    }

    pub fn size(&self) -> u64 {
        match self.kind {
            Kind::File => self.data_len(),
            Kind::Dir => self.children.lock().len() as u64,
            Kind::Device(_) | Kind::Socket => 0,
            Kind::Symlink => self.data.lock().len() as u64,
        }
    }

    pub fn child(&self, name: &str) -> Option<Arc<Node>> {
        self.children.lock().get(name).cloned()
    }

    /// Insert without permission checks (used while building the tree).
    pub(crate) fn insert(&self, name: &str, node: Arc<Node>) {
        self.children.lock().insert(name.to_string(), node);
    }

    pub fn entries(&self) -> KResult<Vec<(String, Kind)>> {
        if self.kind != Kind::Dir {
            return Err(Errno::NotDir);
        }
        Ok(self
            .children
            .lock()
            .iter()
            .map(|(n, c)| (n.clone(), c.kind))
            .collect())
    }
}

static ROOT: SpinLock<Option<Arc<Node>>> = SpinLock::new(None);

/// A mounted file system. Paths are given relative to the mount point.
pub trait FileSystem: Send + Sync {
    fn stat(&self, path: &[&str]) -> KResult<(Kind, u64)>;
    fn readdir(&self, path: &[&str]) -> KResult<Vec<(String, Kind)>>;
    fn open(&self, path: &[&str], flags: u64) -> KResult<file::FileRef>;
    fn mkdir(&self, path: &[&str]) -> KResult<()>;
    fn unlink(&self, path: &[&str]) -> KResult<()>;
    fn program_node(&self, _path: &[&str]) -> Option<Arc<Node>> {
        None
    }
    /// The bytes of an image file that shows through this file system.
    fn resident(&self, _path: &[&str]) -> Option<&'static [u8]> {
        None
    }
    /// A number for the file at `path`, unique within this file system
    /// while the file exists (Linux `st_ino`).
    fn ino(&self, _path: &[&str]) -> KResult<u64> {
        Ok(0)
    }
    /// (device, inode) of `path` when this file system holds files of
    /// others (the union): must match what those files' open objects say.
    fn id(&self, _path: &[&str]) -> Option<KResult<(u64, u64)>> {
        None
    }
    /// Files of it are open (asked before a drive is let go).
    fn busy(&self) -> bool {
        false
    }
    /// A number for this file system (Linux `st_dev`), the same one its
    /// open files report; 0 = let the mount table pick one.
    fn dev(&self) -> u64 {
        0
    }
    /// The target of the symbolic link at `path` (`EINVAL`: not a link).
    fn readlink(&self, _path: &[&str]) -> KResult<String> {
        Err(Errno::Inval)
    }
    /// Unix file systems (ext2) also have these; FAT has not (it renames).
    fn symlink(&self, _target: &str, _path: &[&str]) -> KResult<()> {
        Err(Errno::Perm)
    }
    fn link(&self, _old: &[&str], _new: &[&str]) -> KResult<()> {
        Err(Errno::Perm)
    }
    /// Both paths inside this file system.
    fn rename(&self, _old: &[&str], _new: &[&str]) -> KResult<()> {
        Err(Errno::XDev)
    }
    fn mksock(&self, _path: &[&str]) -> KResult<()> {
        Err(Errno::Perm)
    }
    fn link_count(&self, _path: &[&str]) -> u64 {
        1
    }
    /// Owner and permission bits kept by the file system itself (ext2's
    /// inodes); `None`: it has no place for them (FAT, memory), so the
    /// permission table decides.
    fn owner(&self, _path: &[&str]) -> Option<KResult<(u32, u16)>> {
        None
    }
    fn set_owner(&self, _path: &[&str], _uid: u32, _mode: u16) -> KResult<()> {
        Err(Errno::Perm)
    }
    /// The size of a block, the blocks in all and those free (`statfs`,
    /// the desktop's storage bar); `None`: not counted here.
    fn space(&self) -> Option<(u64, u64, u64)> {
        None
    }
}

/// Block size, blocks and free blocks of the file system holding `path`
/// (`None`: it does not count them, as the memory tree).
pub fn space(path: &str) -> Option<(u64, u64, u64)> {
    let comps = components(path).ok()?;
    let (fs, _) = mounted(&comps)?;
    fs.space()
}

/// Owner and mode of `path` from its file system, if that keeps them.
pub(crate) fn fs_owner(path: &str) -> Option<KResult<(u32, u16)>> {
    let comps = components(path).ok()?;
    let (fs, rest) = mounted(&comps)?;
    fs.owner(&rest)
}

/// Set them there; `None`: the file system does not keep them.
pub(crate) fn fs_set_owner(path: &str, uid: u32, mode: u16) -> Option<KResult<()>> {
    let comps = components(path).ok()?;
    let (fs, rest) = mounted(&comps)?;
    let _ = fs.owner(&rest)?; // keeps them, or None
    Some(fs.set_owner(&rest, uid, mode))
}

type SameMount<'a> = (Arc<dyn FileSystem>, Vec<&'a str>, Vec<&'a str>);

/// The file system holding both `a` and `b` and the paths inside it, if
/// one mounted file system holds both.
fn same_mount<'a>(a: &[&'a str], b: &[&'a str]) -> Option<SameMount<'a>> {
    let (fa, ra) = mounted(a)?;
    let (fb, rb) = mounted(b)?;
    Arc::ptr_eq(&fa, &fb).then_some((fa, ra, rb))
}

/// Device numbers for `st_dev`: the in-memory tree, then mounted file
/// systems in mount order.
pub const DEV_MEMORY: u64 = 1;

/// (device, inode) identifying the file at `path`, as `stat` reports it.
/// Programs compare these to tell files apart (musl's dynamic loader does,
/// to avoid loading a library twice).
pub fn file_id(path: &str) -> KResult<(u64, u64)> {
    let comps = components(path)?;
    let found = MOUNTS
        .lock()
        .iter()
        .enumerate()
        .filter(|(_, (mp, _))| {
            comps.len() >= mp.len() && comps.iter().zip(mp).all(|(a, b)| *a == b.as_str())
        })
        .max_by_key(|(_, (mp, _))| mp.len())
        .map(|(i, (mp, fs))| (i as u64, mp.len(), fs.clone()));
    if let Some((idx, depth, fs)) = found {
        if let Some(id) = fs.id(&comps[depth..]) {
            return id;
        }
        let dev = match fs.dev() {
            0 => DEV_MEMORY + 1 + idx,
            d => d,
        };
        return Ok((dev, fs.ino(&comps[depth..])?));
    }
    Ok((DEV_MEMORY, node_id(&lookup(path)?)))
}

/// Inode number of an in-memory node: its address, which no other live
/// node shares.
/// (device, inode) of `path` inside `fs` (its own device number).
pub fn mounted_id(fs: &dyn FileSystem, path: &[&str]) -> KResult<(u64, u64)> {
    Ok((fs.dev(), fs.ino(path)?))
}

pub fn node_id(n: &Arc<Node>) -> u64 {
    Arc::as_ptr(n) as u64
}

type MountTable = Vec<(Vec<String>, Arc<dyn FileSystem>)>;
static MOUNTS: SpinLock<MountTable> = SpinLock::new(Vec::new());

/// Remove the mounts whose path matches `gone`. They are dropped after
/// the table's lock is released: dropping the last handle on an ext2
/// volume writes its waiting changes, which must not happen under a
/// spinlock.
fn unmount_where(gone: impl Fn(&[String]) -> bool) {
    let removed: MountTable = {
        let mut m = MOUNTS.lock();
        let (out, keep): (MountTable, MountTable) = m.drain(..).partition(|(c, _)| gone(c));
        *m = keep;
        out
    };
    drop(removed);
}

/// Mount `fs` at an existing, empty directory of the in-memory tree.
pub fn mount(path: &str, fs: Arc<dyn FileSystem>) -> KResult<()> {
    let comps: Vec<String> = components(path)?.into_iter().map(String::from).collect();
    let (dir, name) = parent_of(path)?;
    // An existing directory stays, to show again once unmounted (the
    // system directories under a package overlay).
    if !dir.child(&name).is_some_and(|n| n.kind == Kind::Dir) {
        dir.insert(&name, Node::new(Kind::Dir, false, Vec::new()));
    }
    MOUNTS.lock().push((comps, fs));
    Ok(())
}

/// The file system responsible for `path` and the path inside it.
fn mounted<'a>(comps: &[&'a str]) -> Option<(Arc<dyn FileSystem>, Vec<&'a str>)> {
    let mounts = MOUNTS.lock();
    mounts
        .iter()
        .filter(|(m, _)| m.len() <= comps.len() && m.iter().zip(comps).all(|(a, b)| a == b))
        .max_by_key(|(m, _)| m.len())
        .map(|(m, fs)| (fs.clone(), comps[m.len()..].to_vec()))
}

// ---- path API used by system calls (dispatches to mounts) ----

pub fn stat(path: &str) -> KResult<(Kind, u64)> {
    let comps = components(path)?;
    if let Some((fs, rest)) = mounted(&comps) {
        return fs.stat(&rest);
    }
    let n = lookup(path)?;
    Ok((n.kind, n.size()))
}

pub fn readdir(path: &str) -> KResult<Vec<(String, Kind)>> {
    let comps = components(path)?;
    if let Some((fs, rest)) = mounted(&comps) {
        return fs.readdir(&rest);
    }
    lookup(path)?.entries()
}

pub fn make_dir(path: &str) -> KResult<()> {
    let comps = components(path)?;
    if let Some((fs, rest)) = mounted(&comps) {
        return if rest.is_empty() {
            Err(Errno::Exist)
        } else {
            fs.mkdir(&rest)
        };
    }
    mkdir(path)
}

pub fn remove(path: &str) -> KResult<()> {
    let comps = components(path)?;
    if let Some((fs, rest)) = mounted(&comps) {
        return if rest.is_empty() {
            Err(Errno::Inval)
        } else {
            fs.unlink(&rest)
        };
    }
    unlink(path)
}

/// Only a file from the immutable boot tree can provide permanent pages.
/// A mount over that path answers for itself: on an installed system every
/// system directory has the packages' directory laid over it.
pub(crate) fn resident_image(path: &str) -> Option<&'static [u8]> {
    let comps = components(path).ok()?;
    if let Some((fs, rest)) = mounted(&comps) {
        return fs.resident(&rest);
    }
    walk(&comps).ok()?.resident
}

pub(crate) fn demand_image(path: &str) -> KResult<Option<Arc<demand::Image>>> {
    let comps = components(path)?;
    let node = if let Some((fs, rest)) = mounted(&comps) {
        fs.program_node(&rest)
    } else {
        walk(&comps).ok()
    };
    match node {
        Some(n) => n.load_program(),
        None => Ok(None),
    }
}

/// Whole file contents (used to load programs).
pub fn read_file(path: &str) -> KResult<Vec<u8>> {
    let (kind, size) = stat(path)?;
    if kind != Kind::File {
        return Err(Errno::NoExec);
    }
    let f = file::open(path, file::flags::READ)?;
    // A file larger than the free memory is an error, not a panic.
    let mut data = Vec::new();
    data.try_reserve_exact(size as usize)
        .map_err(|_| Errno::NoMem)?;
    data.resize(size as usize, 0);
    let mut got = 0;
    while got < data.len() {
        let n = f.read(&mut data[got..])?;
        if n == 0 {
            break;
        }
        got += n;
    }
    data.truncate(got);
    Ok(data)
}

/// Name of the block device whose volume is mounted at /disk.
static DISK_DEVICE: SpinLock<Option<String>> = SpinLock::new(None);
/// The device /data (ext2) was mounted from.
static DATA_DEVICE: SpinLock<Option<String>> = SpinLock::new(None);

/// The device /data was mounted from.
pub fn data_device() -> Option<String> {
    DATA_DEVICE.lock().clone()
}

/// Unmount /data (its disk is about to be erased).
pub fn unmount_data() {
    // The system directories laid over from it go with it.
    // Written and retired first: files still open on it then fail
    // instead of writing to a disk that may be about to be erased.
    let dev = DATA_DEVICE.lock().take();
    if let Some(d) = &dev {
        ext2::retire_device(d);
    }
    unmount_where(|c| c.len() == 1 && (c[0] == "data" || OVERLAID.contains(&c[0].as_str())));
    if let Some(d) = dev {
        crate::kprintln!("[vfs] {} unmounted from /data", d);
    }
}

/// The device backing /disk (the installer never writes to it).
pub fn disk_device() -> Option<String> {
    DISK_DEVICE.lock().clone()
}

/// Stop using the volume at /disk (the installer is about to erase its
/// disk). Files still open on it keep working on the old volume object;
/// new paths under /disk find an empty directory.
pub fn unmount_disk() {
    unmount_where(|c| c.len() == 1 && c[0] == "disk");
    if let Some(d) = DISK_DEVICE.lock().take() {
        crate::kprintln!("[vfs] {} unmounted from /disk", d);
    }
}

/// Removable drives mounted under /media: (name there, device).
static MEDIA: SpinLock<Vec<(String, Arc<dyn crate::drivers::block::BlockDevice>)>> =
    SpinLock::new(Vec::new());
/// Set once /disk has been chosen at start: drives found before then are
/// mounted by `mount_disks`, later ones as they are plugged in.
static MEDIA_READY: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// A name for /media from a volume label: letters, digits, '-' and '_'
/// (others become '_'); empty, or taken, gives the device name.
fn media_name(label: &str, dev: &str, taken: &[String]) -> String {
    let n: String = label
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if n.is_empty() || n.chars().all(|c| c == '_') || taken.contains(&n) {
        dev.into()
    } else {
        n
    }
}

/// Mount a USB drive's FAT32 volume at /media/<label>, writable by root
/// (writes go straight to the drive; wait for a copy to finish before
/// pulling it out).
pub fn mount_removable(dev: Arc<dyn crate::drivers::block::BlockDevice>) {
    use core::sync::atomic::Ordering;
    if !MEDIA_READY.load(Ordering::Acquire) || !dev.name().starts_with("usb") {
        return;
    }
    if disk_device().as_deref() == Some(dev.name()) {
        return;
    }
    // Its own files first; else its Sefar OS save partition (an install
    // USB drive while another disk is /disk: its packages, its reports).
    let found = fat::Fat::mount_other(dev.clone())
        .or_else(|_| fat::Fat::mount(dev.clone()).map(|fs| (fs, String::from("SEFAR"))));
    let (fs, label) = match found {
        Ok(v) => v,
        Err(e) => {
            crate::kprintln!("[vfs] {}: no FAT32 volume to show ({:?})", dev.name(), e);
            return;
        }
    };
    let root = root();
    if root.child("media").is_none() {
        root.insert("media", Node::new(Kind::Dir, false, Vec::new()));
    }
    let mut media = MEDIA.lock();
    let taken: Vec<String> = media.iter().map(|(n, _)| n.clone()).collect();
    let name = media_name(&label, dev.name(), &taken);
    let path = alloc::format!("/media/{}", name);
    if mount(&path, Arc::new(fs)).is_ok() {
        // Reading its top folder shows the volume is readable.
        let n = {
            drop(media);
            let n = readdir(&path).map_or(0, |v| v.len());
            media = MEDIA.lock();
            n
        };
        crate::kprintln!("[vfs] {} mounted at {}: {} entries", dev.name(), path, n);
        media.push((name, dev));
    }
}

/// Unmount drives that were pulled out.
pub fn sweep_removed() {
    // Asking a drive waits for the command it is busy with, up to seconds:
    // not under the list's lock, which has this CPU's interrupts off.
    let mut gone: Vec<_> = MEDIA.lock().clone();
    gone.retain(|(_, d)| !d.present());
    if gone.is_empty() {
        return;
    }
    // Only these: others may have been plugged in meanwhile.
    let left = |d: &Arc<dyn crate::drivers::block::BlockDevice>| {
        !gone.iter().any(|(_, g)| Arc::ptr_eq(g, d))
    };
    MEDIA.lock().retain(|(_, d)| left(d));
    for (name, _) in gone {
        unmount_where(|c| c.len() == 2 && c[0] == "media" && c[1] == name);
        if let Some(m) = root().child("media") {
            m.children.lock().remove(&name);
        }
        crate::kprintln!("[vfs] /media/{} unmounted (drive removed)", name);
    }
}

/// Let go of the drive at `path` (`/media/NAME`), so it can be pulled out:
/// everything written is on it, and nothing here uses it any more. It
/// comes back when it is plugged in again. `Busy`: a file on it is open.
pub fn eject(path: &str) -> KResult<()> {
    let comps = components(path)?;
    let [top, name] = comps[..] else {
        return Err(Errno::Inval);
    };
    let found = MEDIA.lock().iter().find(|(n, _)| n == name).cloned();
    let (_, dev) = found.filter(|_| top == "media").ok_or(Errno::NoEnt)?;
    // Out of the table first: nobody opens anything on it from here on.
    let at = |c: &[String]| c.len() == 2 && c[0] == "media" && c[1] == name;
    let fs = {
        let mut m = MOUNTS.lock();
        let i = m.iter().position(|(c, _)| at(c)).ok_or(Errno::NoEnt)?;
        if m[i].1.busy() {
            return Err(Errno::Busy);
        }
        m.remove(i)
    };
    // A call that found it just before is still at work: wait for it.
    while Arc::strong_count(&fs.1) > 1 {
        crate::sched::yield_now();
    }
    let saved = if fs.1.busy() {
        Err(Errno::Busy)
    } else {
        dev.flush()
    };
    if let Err(e) = saved {
        MOUNTS.lock().push(fs);
        return Err(e);
    }
    drop(fs);
    MEDIA.lock().retain(|(_, d)| !Arc::ptr_eq(d, &dev));
    if let Some(m) = root().child("media") {
        m.children.lock().remove(name);
    }
    crate::kprintln!("[vfs] /media/{} ejected: it can be pulled out", name);
    Ok(())
}

pub fn mount_disks() {
    mount_save_volume();
    mount_data_volume();
    MEDIA_READY.store(true, core::sync::atomic::Ordering::Release);
    for dev in crate::drivers::block::devices() {
        mount_removable(dev);
    }
}

/// The disks in the order their volumes are taken for /disk and /data: the
/// one the system started from first. With `disk=usb` on the kernel command
/// line a USB drive goes first even if the loader could not say what it
/// started from, so a trial from a USB drive leaves the disks inside the
/// computer alone (docs/sefar-ai-model-plan.md).
fn volume_order() -> Vec<Arc<dyn crate::drivers::block::BlockDevice>> {
    let usb = crate::boot::cmdline_value(crate::boot::cmdline(), "disk") == Some("usb");
    let mut devs = crate::drivers::block::devices();
    devs.sort_by_key(|d| {
        let other = !crate::install::is_boot_device(&**d);
        (usb && !d.name().starts_with("usb"), other)
    });
    devs
}

/// The ext2 volume labelled `SEFAR-DATA`, if a disk has one: mounted at
/// `/data` (Unix files: links, owners, modes; phase F).
fn mount_data_volume() {
    for dev in volume_order() {
        if let Ok(fs) = find_data(&dev) {
            let fs = Arc::new(fs);
            let _ = mount("/data", fs.clone());
            *DATA_DEVICE.lock() = Some(dev.name().into());
            overlay_system(fs);
            crate::kprintln!("[vfs] {} mounted at /data (ext2)", dev.name());
            return;
        }
    }
}

pub const DATA_LABEL: &str = "SEFAR-DATA";
/// The data volume's labels under the system's earlier names (installs
/// made then).
pub const OLD_DATA_LABELS: [&str; 2] = ["MIUX-DATA", "OPENOS-DATA"];

/// The data volume on `dev`, by its new label or its old one.
pub fn find_data(dev: &Arc<dyn crate::drivers::block::BlockDevice>) -> KResult<Arc<ext2::Ext2>> {
    let mut found = ext2::find(dev.clone(), DATA_LABEL);
    for old in OLD_DATA_LABELS {
        found = found.or_else(|_| ext2::find(dev.clone(), old));
    }
    found
}

/// The system directories that packages installed on the data volume add
/// to (under `/data/sys`).
pub const OVERLAID: [&str; 7] = ["usr", "etc", "lib", "var", "bin", "sbin", "lib64"];

/// Lay `/data/sys/usr` (and the others) over the image's directories.
pub fn overlay_system(fs: Arc<dyn FileSystem>) {
    let _ = fs.mkdir(&["sys"]);
    for d in OVERLAID {
        let _ = fs.mkdir(&["sys", d]);
        if !matches!(fs.stat(&["sys", d]), Ok((Kind::Dir, _))) {
            continue;
        }
        let lower = ROOT
            .lock()
            .as_ref()
            .and_then(|r| r.child(d))
            .filter(|n| n.kind == Kind::Dir)
            .unwrap_or_else(|| Node::new(Kind::Dir, false, Vec::new()));
        let u = union::Union::new(lower, fs.clone(), &["sys", d]);
        let _ = mount(&alloc::format!("/{}", d), Arc::new(u));
    }
    crate::kprintln!("[vfs] /data/sys laid over /usr, /etc, /lib, /var, /bin, /sbin and /lib64");
}

fn mount_save_volume() {
    // The drive the system started from comes first: started from a USB
    // drive, its own save partition is /disk, even with other disks inside
    // the computer. (A CD is not a block device here.)
    for dev in volume_order() {
        match fat::Fat::mount(dev.clone()) {
            Ok(fs) => {
                *DISK_DEVICE.lock() = Some(dev.name().into());
                let _ = mount("/disk", Arc::new(fs));
                crate::kprintln!("[vfs] {} mounted at /disk", dev.name());
                perm::load();
                return;
            }
            Err(e) => crate::kprintln!(
                "[vfs] {}: no Sefar OS save volume (FAT32 named SEFAR, MIUX or OPENOS) ({:?})",
                dev.name(),
                e
            ),
        }
    }
}

fn root() -> Arc<Node> {
    ROOT.lock().clone().expect("VFS not initialised")
}

/// Validate an absolute path and split it into normalised components.
pub fn components(path: &str) -> KResult<Vec<&str>> {
    if path.len() > MAX_PATH {
        return Err(Errno::NameTooLong);
    }
    if !path.starts_with('/') || path.contains('\0') {
        return Err(Errno::Inval);
    }
    let mut out: Vec<&str> = Vec::new();
    for c in path.split('/') {
        match c {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            c if c.len() > MAX_NAME => return Err(Errno::NameTooLong),
            c => out.push(c),
        }
    }
    Ok(out)
}

/// The node at `path` in the memory tree, the last component not
/// followed if it is a symbolic link. Links on the way are not followed
/// either: paths reach here through `resolve`, and a link appearing on
/// the way since then is refused (`Loop`) rather than followed unchecked.
pub fn lookup(path: &str) -> KResult<Arc<Node>> {
    walk(&components(path)?)
}

fn walk(comps: &[&str]) -> KResult<Arc<Node>> {
    let mut node = root();
    for c in comps {
        match node.kind {
            Kind::Dir => {}
            Kind::Symlink => return Err(Errno::Loop),
            _ => return Err(Errno::NotDir),
        }
        node = node.child(c).ok_or(Errno::NoEnt)?;
    }
    Ok(node)
}

/// Links followed while resolving one path, at most (Linux: 40).
const MAX_LINKS: usize = 40;

/// `path` (absolute) with every symbolic link on the way replaced by its
/// target and `.` and `..` applied to the real directories, the last
/// component followed only when `follow_last`. Every permission and
/// sandbox check runs on this result, so a link cannot lead a program
/// somewhere it could not name directly. Inside a mounted file system
/// (which has no links) the rest is only normalised.
pub fn resolve(path: &str, follow_last: bool) -> KResult<String> {
    if path.len() > MAX_PATH {
        return Err(Errno::NameTooLong);
    }
    if !path.starts_with('/') || path.contains('\0') {
        return Err(Errno::Inval);
    }
    // Components still to walk, the next one last.
    let mut todo: Vec<String> = path.split('/').rev().map(String::from).collect();
    let mut done: Vec<String> = Vec::new();
    let mut links = 0;
    while let Some(c) = todo.pop() {
        match c.as_str() {
            "" | "." => continue,
            ".." => {
                done.pop();
                continue;
            }
            c if c.len() > MAX_NAME => return Err(Errno::NameTooLong),
            _ => {}
        }
        done.push(c);
        let last = todo.iter().all(|t| t.is_empty() || t == ".");
        if last && !follow_last {
            continue;
        }
        let refs: Vec<&str> = done.iter().map(|s| s.as_str()).collect();
        let target = if let Some((fs, rest)) = mounted(&refs) {
            // Mounted file systems may have links too (`/proc/self`).
            match fs.readlink(&rest) {
                Ok(t) => t,
                Err(_) => continue,
            }
        } else {
            let Ok(n) = walk(&refs) else {
                continue; // missing (about to be created) or not a directory
            };
            if n.kind != Kind::Symlink {
                continue;
            }
            String::from_utf8(n.data.lock().clone()).map_err(|_| Errno::Inval)?
        };
        links += 1;
        if links > MAX_LINKS {
            return Err(Errno::Loop);
        }
        done.pop();
        if target.starts_with('/') {
            done.clear();
        }
        todo.extend(target.split('/').rev().map(String::from));
        if todo.len() + done.len() > MAX_PATH {
            return Err(Errno::NameTooLong);
        }
    }
    let mut out = String::new();
    for c in &done {
        out.push('/');
        out.push_str(c);
    }
    if out.is_empty() {
        out.push('/');
    }
    if out.len() > MAX_PATH {
        return Err(Errno::NameTooLong);
    }
    Ok(out)
}

/// Make a symbolic link at `path` pointing to `target` (memory tree only).
pub fn symlink(target: &str, path: &str) -> KResult<()> {
    if target.is_empty() || target.len() > MAX_PATH || target.contains('\0') {
        return Err(Errno::Inval);
    }
    if let Some((fs, rest)) = mounted(&components(path)?) {
        return fs.symlink(target, &rest); // FAT has none: EPERM
    }
    let n = create(path, Kind::Symlink)?;
    *n.data.lock() = target.as_bytes().to_vec();
    Ok(())
}

/// Make a socket name at `path` (memory tree only, as for links).
pub fn mksock(path: &str) -> KResult<Option<Arc<Node>>> {
    if let Some((fs, rest)) = mounted(&components(path)?) {
        return fs.mksock(&rest).map(|_| None);
    }
    create(path, Kind::Socket).map(Some)
}

/// The target of the symbolic link at `path`.
pub fn readlink(path: &str) -> KResult<String> {
    if let Some((fs, rest)) = mounted(&components(path)?) {
        return fs.readlink(&rest);
    }
    let n = lookup(path)?;
    if n.kind != Kind::Symlink {
        return Err(Errno::Inval);
    }
    String::from_utf8(n.data.lock().clone()).map_err(|_| Errno::Inval)
}

/// A second name `new` for the file at `old` (memory tree only).
pub fn link(old: &str, new: &str) -> KResult<()> {
    let (a, b) = (components(old)?, components(new)?);
    if let Some((fs, ra, rb)) = same_mount(&a, &b) {
        return fs.link(&ra, &rb);
    }
    if mounted(&a).is_some() || mounted(&b).is_some() {
        return Err(Errno::XDev);
    }
    let n = lookup(old)?;
    if n.kind == Kind::Dir {
        return Err(Errno::Perm);
    }
    let (dir, name) = parent_of(new)?;
    if !dir.writable {
        return Err(Errno::RoFs);
    }
    let mut children = dir.children.lock();
    if children.contains_key(&name) {
        return Err(Errno::Exist);
    }
    n.names.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
    children.insert(name, n);
    Ok(())
}

/// How many names the node at `path` has (memory tree; 1 elsewhere).
pub fn link_count(path: &str) -> u64 {
    let Ok(c) = components(path) else {
        return 1;
    };
    if let Some((fs, rest)) = mounted(&c) {
        return fs.link_count(&rest);
    }
    lookup(path).map_or(1, |n| {
        n.names.load(core::sync::atomic::Ordering::Relaxed).max(1) as u64
    })
}

/// Move `old` to `new`, replacing a file or an empty directory there. Each
/// file system moves inside itself (the memory tree here); between two of
/// them it is `XDev`, and callers copy.
pub fn rename(old: &str, new: &str) -> KResult<()> {
    let (a, b) = (components(old)?, components(new)?);
    if let Some((fs, ra, rb)) = same_mount(&a, &b) {
        return fs.rename(&ra, &rb);
    }
    if mounted(&a).is_some() || mounted(&b).is_some() {
        return Err(Errno::XDev);
    }
    if a.is_empty() || b.is_empty() {
        return Err(Errno::Busy);
    }
    if a == b {
        lookup(old)?;
        return Ok(());
    }
    // A directory cannot go inside itself.
    if b.len() > a.len() && b[..a.len()] == a[..] {
        return Err(Errno::Inval);
    }
    let (from, from_name) = parent_of(old)?;
    let (to, to_name) = parent_of(new)?;
    if !from.writable || !to.writable {
        return Err(Errno::RoFs);
    }
    let node = from.child(&from_name).ok_or(Errno::NoEnt)?;
    if let Some(there) = to.child(&to_name) {
        match (node.kind == Kind::Dir, there.kind == Kind::Dir) {
            (true, false) => return Err(Errno::NotDir),
            (false, true) => return Err(Errno::IsDir),
            (true, true) if !there.children.lock().is_empty() => {
                return Err(Errno::NotEmpty);
            }
            _ => {}
        }
    }
    // One lock at a time (no lock order between two directories needed).
    from.children.lock().remove(&from_name);
    if let Some(old) = to.children.lock().insert(to_name, node) {
        old.names
            .fetch_sub(1, core::sync::atomic::Ordering::Relaxed);
    }
    Ok(())
}

/// Parent directory and final name of `path` (which must not be `/`).
fn parent_of(path: &str) -> KResult<(Arc<Node>, String)> {
    let mut comps = components(path)?;
    let name = comps.pop().ok_or(Errno::Exist)?.to_string();
    let mut node = root();
    for c in comps {
        if node.kind != Kind::Dir {
            return Err(Errno::NotDir);
        }
        node = node.child(c).ok_or(Errno::NoEnt)?;
    }
    if node.kind != Kind::Dir {
        return Err(Errno::NotDir);
    }
    Ok((node, name))
}

fn create(path: &str, kind: Kind) -> KResult<Arc<Node>> {
    let (dir, name) = parent_of(path)?;
    let mut children = dir.children.lock();
    if children.contains_key(&name) {
        return Err(Errno::Exist);
    }
    if !dir.writable {
        return Err(Errno::RoFs);
    }
    let node = Node::new(kind, true, Vec::new());
    children.insert(name, node.clone());
    Ok(node)
}

/// Open-or-create a regular file.
pub fn create_file(path: &str) -> KResult<Arc<Node>> {
    match lookup(path) {
        Ok(n) if n.kind == Kind::Dir => Err(Errno::IsDir),
        Ok(n) => Ok(n),
        Err(Errno::NoEnt) => create(path, Kind::File),
        Err(e) => Err(e),
    }
}

pub fn mkdir(path: &str) -> KResult<()> {
    create(path, Kind::Dir).map(|_| ())
}

pub fn unlink(path: &str) -> KResult<()> {
    let (dir, name) = parent_of(path)?;
    let mut children = dir.children.lock();
    let node = children.get(&name).ok_or(Errno::NoEnt)?;
    if !dir.writable {
        return Err(Errno::RoFs);
    }
    if node.kind == Kind::Dir && !node.children.lock().is_empty() {
        return Err(Errno::NotEmpty);
    }
    if let Some(n) = children.remove(&name) {
        n.names.fetch_sub(1, core::sync::atomic::Ordering::Relaxed);
    }
    Ok(())
}

/// Put one initrd entry into the tree below `root`.
fn add_entry(root: &Arc<Node>, path: &str, is_dir: bool, data: Vec<u8>, link: Option<String>) {
    let comps: Vec<&str> = path
        .split('/')
        .filter(|c| !c.is_empty() && *c != ".")
        .collect();
    let Some((last, dirs)) = comps.split_last() else {
        return;
    };
    let mut dir = root.clone();
    for d in dirs {
        let next = dir.child(d).unwrap_or_else(|| {
            let n = Node::new(Kind::Dir, false, Vec::new());
            dir.insert(d, n.clone());
            n
        });
        dir = next;
    }
    if let Some(target) = link {
        dir.insert(last, Node::new(Kind::Symlink, false, target.into_bytes()));
    } else if is_dir {
        if dir.child(last).is_none() {
            dir.insert(last, Node::new(Kind::Dir, false, Vec::new()));
        }
    } else {
        // Large immutable data files next to the boot executables (ICU,
        // language resources, snapshots) may be mapped by many processes.
        let resource = dirs == ["bin"] && data.len() >= 512 * 1024 && !data.starts_with(b"\x7fELF");
        let file = if resource || (data.len() >= 64 << 20 && data.starts_with(b"\x7fELF")) {
            Node::shared(data)
        } else {
            Node::new(Kind::File, false, data)
        };
        dir.insert(last, file);
    }
}

/// Build the tree: initrd contents (read-only), /tmp (writable), /dev.
/// The initrd is a tar archive, plain (`.tar`) or gzip-compressed
/// (`.tar.gz`, unpacked while it is decompressed, so the uncompressed
/// archive is never in memory as a whole).
pub fn init() {
    let root = Node::new(Kind::Dir, false, Vec::new());
    let mut files = 0;
    let mut bytes = 0;
    for (path, data) in crate::boot::modules() {
        if path.ends_with(".tar.gz") {
            let t = crate::time::now_us();
            let mut stream = tar::Stream::new();
            let mut err = None;
            let r = inflate::member(data, &mut |piece| {
                // Unpacking is most of a boot's splash time: the loading
                // icon's next frame, when it is due (every 64 KiB here).
                crate::drivers::splash::tick();
                stream
                    .feed(piece, &mut |e| {
                        if !e.is_dir {
                            files += 1;
                            bytes += e.data.len();
                        }
                        add_entry(&root, &e.path, e.is_dir, e.data, e.link);
                    })
                    .map_err(|e| {
                        err = Some(e);
                        "tar error"
                    })
            });
            if r.is_ok() && err.is_none() && !stream.finished() {
                err = Some("archive ends early");
            }
            if let (Ok((_, end)), None) = (r, err)
                && let Err(e) = demand::register(&root, &data[end..])
            {
                crate::kprintln!("[vfs] invalid app index: {}", e);
            }
            match (r, err) {
                (_, Some(e)) | (Err(e), None) => crate::kprintln!("[vfs] initrd: {}", e),
                (Ok((n, end)), None) => crate::kprintln!(
                    "[vfs] initrd: {} KiB compressed, {} KiB unpacked in {} ms",
                    end / 1024,
                    n / 1024,
                    (crate::time::now_us() - t) / 1000
                ),
            }
            continue;
        }
        if !path.ends_with(".tar") {
            continue;
        }
        for entry in tar::entries(data) {
            let entry = match entry {
                Ok(e) => e,
                Err(msg) => {
                    crate::kprintln!("[vfs] initrd: {}", msg);
                    break;
                }
            };
            if !entry.is_dir {
                files += 1;
                bytes += entry.data.len();
            }
            add_entry(
                &root,
                &entry.path,
                entry.is_dir,
                entry.data.to_vec(),
                entry.link,
            );
        }
    }
    root.insert("tmp", Node::new(Kind::Dir, true, Vec::new()));
    // Sockets of running services (the desktop's Wayland server).
    root.insert("run", Node::new(Kind::Dir, true, Vec::new()));
    let dev = Node::new(Kind::Dir, false, Vec::new());
    dev.insert(
        "console",
        Node::new(Kind::Device(Device::Console), true, Vec::new()),
    );
    dev.insert(
        "null",
        Node::new(Kind::Device(Device::Null), true, Vec::new()),
    );
    root.insert("dev", dev);
    *ROOT.lock() = Some(root);
    proc::mount();
    crate::kprintln!(
        "[vfs] initrd: {} files, {} KiB; /tmp writable; /dev ready",
        files,
        bytes / 1024
    );
}
