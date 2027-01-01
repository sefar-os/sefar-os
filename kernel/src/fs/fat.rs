// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! FAT32 file system (read/write).
//!
//! Supported: FAT32 superfloppy or the first FAT32 MBR partition; long
//! file names (VFAT), read and written (all-lowercase 8.3 names keep their
//! case via the NT case bits); grow, truncate, append, delete, rename and
//! move. Open files follow their file when it is renamed; an open file
//! whose file is deleted stops working, rather than read or write clusters
//! that may already be another file's. The free clusters are counted once
//! and then kept in memory (FSInfo's count is marked unknown at mount,
//! which is valid).
//!
//! The disk is untrusted: geometry is validated and cluster chains are
//! bounded so a corrupt FAT cannot hang the kernel.

use super::file::{FileObj, FileRef, flags};
use super::{FileSystem, Kind};
use crate::drivers::block::{BlockDevice, SECTOR};
use crate::errno::{Errno, KResult};
use crate::sync::Mutex;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};

const ATTR_RO: u8 = 0x01;
const ATTR_VOLUME: u8 = 0x08;
const ATTR_DIR: u8 = 0x10;
const ATTR_ARCHIVE: u8 = 0x20;
const ATTR_LFN: u8 = 0x0F;
const MAX_DIR_SECTORS: usize = 65_536 / (SECTOR / 32);
const MAX_LFN_SLOTS: usize = 255usize.div_ceil(13);
const EOC: u32 = 0x0FFF_FFF8;
/// Sectors kept in the cache (2 MiB).
const CACHE_SECTORS: usize = 4096;
/// Sectors read at once on a miss (32 KiB): files are mostly read in order.
const READ_AHEAD: u64 = 64;

/// Sectors written at once at most (64 KiB, one USB command).
const WRITE_RUN: usize = 128;

/// Device writes issued by all FAT volumes (a test counts them).
pub static DEV_WRITES: AtomicU64 = AtomicU64::new(0);
/// Device reads issued by all FAT volumes (for the cache benchmark).
pub static DEV_READS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
/// Test switch: read one sector per miss, as before (for the benchmark).
pub static NO_READ_AHEAD: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

type Sector = [u8; SECTOR];

/// Location of a 32-byte directory entry: (sector, byte offset).
type Slot = (u64, usize);

/// A slot as one number (a sector holds 16 entries), for the table of open
/// files.
fn slot_code(s: Slot) -> u64 {
    s.0 * 16 + s.1 as u64 / 32
}

fn code_slot(c: u64) -> Slot {
    (c / 16, (c % 16) as usize * 32)
}

/// Set in an open file's code once its entry is deleted: it then refuses
/// to read or write, since its clusters may already be another file's.
const GONE: u64 = 1 << 63;

#[derive(Debug, Clone)]
struct Entry {
    name: String,
    attr: u8,
    first: u32,
    size: u32,
    /// `None` for the root directory.
    slot: Option<Slot>,
    lfn_slots: Vec<Slot>,
}

impl Entry {
    fn is_dir(&self) -> bool {
        self.attr & ATTR_DIR != 0
    }
}

struct Inner {
    dev: Arc<dyn BlockDevice>,
    base: u64,
    spc: u64,
    fat_start: u64,
    fat_sectors: u64,
    nfats: u64,
    data_start: u64,
    root: u32,
    clusters: u32,
    read_only: bool,
    cache: Cache,
    free_hint: u32,
    /// Sectors in the volume (read-ahead stops here).
    total: u64,
    /// Free clusters: counted on first use, then kept by `alloc` and
    /// `free_chain`.
    free: Option<u32>,
    /// Open files, by the code of their directory entry's slot: `rename`
    /// moves them to the new entry; deleting marks them `GONE`.
    open: BTreeMap<u64, Vec<Weak<AtomicU64>>>,
}

/// Write-through sector cache with least-recently-used eviction.
struct Cache {
    /// lba -> (data, last use)
    map: BTreeMap<u64, (Sector, u64)>,
    /// last use -> lba (oldest first)
    age: BTreeMap<u64, u64>,
    clock: u64,
}

impl Cache {
    fn new() -> Cache {
        Cache {
            map: BTreeMap::new(),
            age: BTreeMap::new(),
            clock: 0,
        }
    }

    fn get(&mut self, lba: u64) -> Option<Sector> {
        let (s, used) = self.map.get_mut(&lba)?;
        self.age.remove(used);
        self.clock += 1;
        *used = self.clock;
        self.age.insert(self.clock, lba);
        Some(*s)
    }

    fn put(&mut self, lba: u64, s: &Sector) {
        if let Some((_, used)) = self.map.remove(&lba) {
            self.age.remove(&used);
        } else if self.map.len() >= CACHE_SECTORS
            && let Some((_, old)) = self.age.pop_first()
        {
            self.map.remove(&old);
        }
        self.clock += 1;
        self.map.insert(lba, (*s, self.clock));
        self.age.insert(self.clock, lba);
    }

    fn forget(&mut self, lba: u64) {
        if let Some((_, used)) = self.map.remove(&lba) {
            self.age.remove(&used);
        }
    }
}

pub struct Fat {
    inner: Mutex<Inner>,
}

fn le16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}

impl Inner {
    fn read(&mut self, lba: u64) -> KResult<Sector> {
        if let Some(s) = self.cache.get(lba) {
            return Ok(s);
        }
        // Miss: read this sector and the following ones in one request,
        // stopping before the next sector that is already cached (no need
        // to read it again).
        let mut n = if NO_READ_AHEAD.load(core::sync::atomic::Ordering::Relaxed) {
            1
        } else {
            READ_AHEAD.min(self.total.saturating_sub(lba)).max(1)
        };
        if let Some((&next, _)) = self.cache.map.range(lba + 1..lba + n).next() {
            n = next - lba;
        }
        let mut buf = alloc::vec![0u8; n as usize * SECTOR];
        DEV_READS.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        self.dev
            .read(self.base + lba, &mut buf)
            .map_err(|_| Errno::Io)?;
        for (i, chunk) in buf.as_chunks::<SECTOR>().0.iter().enumerate().rev() {
            self.cache.put(lba + i as u64, chunk);
        }
        Ok(buf[..SECTOR].try_into().unwrap())
    }

    /// Write-through: the disk is always up to date.
    fn write(&mut self, lba: u64, s: &Sector) -> KResult<()> {
        self.write_run(lba, s)
    }

    /// Write sectors that follow each other in one request.
    fn write_run(&mut self, lba: u64, data: &[u8]) -> KResult<()> {
        if self.read_only {
            return Err(Errno::RoFs);
        }
        DEV_WRITES.fetch_add(1, Ordering::Relaxed);
        let done = self.dev.write(self.base + lba, data);
        for (at, s) in (lba..).zip(data.as_chunks::<SECTOR>().0) {
            match done {
                Ok(()) => self.cache.put(at, s),
                // Some of them may be on the disk: read them again.
                Err(_) => self.cache.forget(at),
            }
        }
        done.map_err(|_| Errno::Io)
    }

    fn valid(&self, c: u32) -> bool {
        (2..self.clusters + 2).contains(&c)
    }

    fn cluster_lba(&self, c: u32) -> u64 {
        self.data_start + (c as u64 - 2) * self.spc
    }

    fn fat_set(&mut self, c: u32, v: u32) -> KResult<()> {
        self.fat_set_all(&[(c, v)])
    }

    /// Set FAT entries (cluster, value) in this order. Neighbours in the
    /// list that are in the same sector of the FAT are one write.
    fn fat_set_all(&mut self, list: &[(u32, u32)]) -> KResult<()> {
        const PER: u32 = SECTOR as u32 / 4;
        for part in list.chunk_by(|a, b| a.0 / PER == b.0 / PER) {
            for f in 0..self.nfats {
                let lba = self.fat_start + f * self.fat_sectors + (part[0].0 / PER) as u64;
                let mut s = self.read(lba)?;
                for &(c, v) in part {
                    let o = (c % PER) as usize * 4;
                    let v = (le32(&s, o) & 0xF000_0000) | (v & 0x0FFF_FFFF);
                    s[o..o + 4].copy_from_slice(&v.to_le_bytes());
                }
                self.write(lba, &s)?;
            }
        }
        Ok(())
    }

    /// The FAT entry of `c`, for walks through many: `held` is the sector
    /// of the FAT looked at last.
    fn fat_walk(&mut self, held: &mut Option<(u32, Sector)>, c: u32) -> KResult<u32> {
        const PER: u32 = SECTOR as u32 / 4;
        let s = match held {
            Some((at, s)) if *at == c / PER => s,
            _ => {
                let s = self.read(self.fat_start + (c / PER) as u64)?;
                &held.insert((c / PER, s)).1
            }
        };
        Ok(le32(s, (c % PER) as usize * 4) & 0x0FFF_FFFF)
    }

    /// Cluster chain starting at `first` (empty for 0). Bounded.
    fn chain(&mut self, first: u32) -> KResult<Vec<u32>> {
        self.bounded_chain(first, self.clusters as usize)
    }

    fn bounded_chain(&mut self, first: u32, limit: usize) -> KResult<Vec<u32>> {
        let (mut out, mut held) = (Vec::new(), None);
        let mut c = first;
        while c != 0 && c < EOC {
            if !self.valid(c) || out.len() >= self.clusters as usize {
                return Err(Errno::Io); // corrupt chain or loop
            }
            if out.len() >= limit {
                return Err(Errno::TooBig);
            }
            out.try_reserve(1).map_err(|_| Errno::NoMem)?;
            out.push(c);
            c = self.fat_walk(&mut held, c)?;
        }
        Ok(out)
    }

    /// `n` free clusters, not taken yet. What is in them is of deleted
    /// files: write over all of it before `link`.
    fn find_free(&mut self, n: usize) -> KResult<Vec<u32>> {
        if self.read_only {
            return Err(Errno::RoFs);
        }
        let (mut out, mut held) = (Vec::new(), None);
        for i in 0..self.clusters {
            if out.len() == n {
                break;
            }
            let c = 2 + (self.free_hint - 2 + i) % self.clusters;
            if self.fat_walk(&mut held, c)? == 0 {
                out.push(c);
            }
        }
        if out.len() < n {
            return Err(Errno::NoSpc);
        }
        Ok(out)
    }

    /// Append the clusters `new` to the chain that ends in `prev` (`None`:
    /// they are a chain of their own). The last is written first, and
    /// `prev` at the end: a chain cut short by a drive pulled out never
    /// leads to a cluster that is still free.
    fn link(&mut self, prev: Option<u32>, new: &[u32]) -> KResult<()> {
        let Some((&first, &last)) = new.first().zip(new.last()) else {
            return Ok(());
        };
        let mut list = alloc::vec![(last, 0x0FFF_FFFF)];
        list.extend(new.windows(2).rev().map(|w| (w[0], w[1])));
        list.extend(prev.map(|p| (p, first)));
        let kept = self.free.take(); // counted again if this fails
        self.fat_set_all(&list)?;
        self.free = kept.map(|f| f.saturating_sub(new.len() as u32));
        self.free_hint = last;
        Ok(())
    }

    /// Allocate a zeroed cluster and append it after `prev` (if any).
    fn alloc(&mut self, prev: Option<u32>) -> KResult<u32> {
        let new = self.find_free(1)?;
        let zero = alloc::vec![0u8; self.spc as usize * SECTOR];
        self.write_run(self.cluster_lba(new[0]), &zero)?;
        self.link(prev, &new)?;
        Ok(new[0])
    }

    fn free_chain(&mut self, first: u32) -> KResult<()> {
        let list: Vec<_> = self.chain(first)?.into_iter().map(|c| (c, 0)).collect();
        let kept = self.free.take();
        self.fat_set_all(&list)?;
        self.free = kept.map(|f| (f + list.len() as u32).min(self.clusters));
        Ok(())
    }

    /// Write `data` at `pos` of a file of `size` bytes in the clusters
    /// `chain`, of which those from `old` on were just found free. From the
    /// end of the file to `pos`, and after the data to the end of the new
    /// clusters, zeros are written: never what a deleted file left there.
    /// Sectors that follow each other on the disk are one write.
    fn put(&mut self, chain: &[u32], old: usize, size: u64, pos: u64, data: &[u8]) -> KResult<()> {
        const S: u64 = SECTOR as u64;
        let end = pos + data.len() as u64;
        // A damaged volume may say more than the clusters hold.
        let size = size.min(old as u64 * self.spc * S);
        let to = if chain.len() > old {
            chain.len() as u64 * self.spc
        } else {
            end.div_ceil(S)
        };
        let mut n = pos.min(size) / S;
        while n < to {
            let at = |i: &Inner, n: u64| i.cluster_lba(chain[(n / i.spc) as usize]) + n % i.spc;
            let lba = at(self, n);
            let mut run = 1;
            while run < WRITE_RUN as u64 && n + run < to && at(self, n + run) == lba + run {
                run += 1;
            }
            let mut buf = alloc::vec![0u8; run as usize * SECTOR];
            // The file's own bytes around the data, in its first and last
            // sector.
            for k in [n, n + run - 1] {
                let from = k * S;
                let own = size.saturating_sub(from).min(S) as usize;
                if own > 0 && (from < pos || from + own as u64 > end) {
                    let s = self.read(lba + (k - n))?;
                    let o = ((k - n) * S) as usize;
                    buf[o..o + own].copy_from_slice(&s[..own]);
                }
            }
            let (from, till) = (pos.max(n * S), end.min((n + run) * S));
            if from < till {
                buf[(from - n * S) as usize..(till - n * S) as usize]
                    .copy_from_slice(&data[(from - pos) as usize..(till - pos) as usize]);
            }
            self.write_run(lba, &buf)?;
            n += run;
        }
        Ok(())
    }

    /// Free clusters. The first call reads the whole FAT straight from the
    /// device, 32 KiB at a time: through the cache it would push out what
    /// is in use, and the cache writes through, so the device is current.
    fn free_clusters(&mut self) -> KResult<u32> {
        if let Some(n) = self.free {
            return Ok(n);
        }
        let entries = self.clusters as u64 + 2;
        let sectors = (entries * 4).div_ceil(SECTOR as u64);
        let mut buf = alloc::vec![0u8; READ_AHEAD as usize * SECTOR];
        let (mut free, mut at) = (0u32, 0u64);
        while at < sectors {
            let n = (sectors - at).min(READ_AHEAD);
            let part = &mut buf[..n as usize * SECTOR];
            self.dev
                .read(self.base + self.fat_start + at, part)
                .map_err(|_| Errno::Io)?;
            for (i, e) in part.as_chunks::<4>().0.iter().enumerate() {
                let c = at * (SECTOR as u64 / 4) + i as u64;
                if (2..entries).contains(&c) && u32::from_le_bytes(*e) & 0x0FFF_FFFF == 0 {
                    free += 1;
                }
            }
            at += n;
        }
        self.free = Some(free);
        Ok(free)
    }

    /// A place for a newly opened file whose entry is at `slot`.
    fn place(&mut self, slot: Slot) -> Arc<AtomicU64> {
        if self.open.len() > 256 {
            self.open.retain(|_, l| {
                l.retain(|w| w.strong_count() > 0);
                !l.is_empty()
            });
        }
        let p = Arc::new(AtomicU64::new(slot_code(slot)));
        let list = self.open.entry(slot_code(slot)).or_default();
        list.retain(|w| w.strong_count() > 0);
        list.push(Arc::downgrade(&p));
        p
    }

    /// The entry at `from` moved to `to`, or was deleted (`None`): its open
    /// files follow it, or stop working.
    fn relocate(&mut self, from: Slot, to: Option<Slot>) {
        let Some(mut list) = self.open.remove(&slot_code(from)) else {
            return;
        };
        list.retain(|w| w.strong_count() > 0);
        let code = to.map_or(slot_code(from) | GONE, slot_code);
        for p in list.iter().filter_map(Weak::upgrade) {
            p.store(code, Ordering::Relaxed);
        }
        if let Some(to) = to
            && !list.is_empty()
        {
            self.open.entry(slot_code(to)).or_default().extend(list);
        }
    }

    /// Mark directory entries free.
    fn mark_deleted(&mut self, slots: &[Slot]) -> KResult<()> {
        for slot in slots {
            let mut s = self.read(slot.0)?;
            s[slot.1] = 0xE5;
            self.write(slot.0, &s)?;
        }
        Ok(())
    }

    /// Point the `..` entry of directory `dir` at `parent`, its new folder
    /// (written 0 for the root, as on every FAT32 volume). A directory
    /// without one in its usual place is left as it is.
    fn set_dotdot(&mut self, dir: u32, parent: u32) -> KResult<()> {
        let parent = if parent == self.root { 0 } else { parent };
        let lba = self.cluster_lba(dir);
        let mut s = self.read(lba)?;
        if &s[32..43] != b"..         " {
            return Ok(());
        }
        s[52..54].copy_from_slice(&((parent >> 16) as u16).to_le_bytes());
        s[58..60].copy_from_slice(&(parent as u16).to_le_bytes());
        self.write(lba, &s)
    }

    /// All sectors of a directory, in order.
    fn dir_sectors(&mut self, first: u32) -> KResult<Vec<u64>> {
        let mut out = Vec::new();
        // Bound the chain itself before expanding clusters into sectors.
        let chain = self.bounded_chain(first, MAX_DIR_SECTORS / self.spc as usize)?;
        out.try_reserve_exact(chain.len() * self.spc as usize)
            .map_err(|_| Errno::NoMem)?;
        for c in chain {
            let lba = self.cluster_lba(c);
            out.extend(lba..lba + self.spc);
        }
        Ok(out)
    }

    fn read_dir(&mut self, first: u32) -> KResult<Vec<Entry>> {
        let mut out = Vec::new();
        let mut lfn: Vec<(u8, [u16; 13])> = Vec::new();
        let mut lfn_slots = Vec::new();
        for lba in self.dir_sectors(first)? {
            let s = self.read(lba)?;
            for off in (0..SECTOR).step_by(32) {
                let e = &s[off..off + 32];
                match e[0] {
                    0x00 => return Ok(out),
                    0xE5 => {
                        lfn.clear();
                        lfn_slots.clear();
                        continue;
                    }
                    _ => {}
                }
                let attr = e[11];
                if attr & 0x3F == ATTR_LFN {
                    if lfn.len() >= MAX_LFN_SLOTS {
                        return Err(Errno::Io);
                    }
                    let mut chars = [0u16; 13];
                    for (i, o) in [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30]
                        .iter()
                        .enumerate()
                    {
                        chars[i] = le16(e, *o);
                    }
                    lfn.push((e[13], chars));
                    lfn_slots.push((lba, off));
                    continue;
                }
                let sfn: [u8; 11] = e[0..11].try_into().unwrap();
                let long = take_lfn(&mut lfn, &sfn);
                let slots = core::mem::take(&mut lfn_slots);
                if attr & ATTR_VOLUME != 0 {
                    continue;
                }
                let name = long.unwrap_or_else(|| short_name(&sfn, e[12]));
                out.try_reserve(1).map_err(|_| Errno::NoMem)?;
                out.push(Entry {
                    name,
                    attr,
                    first: (le16(e, 20) as u32) << 16 | le16(e, 26) as u32,
                    size: le32(e, 28),
                    slot: Some((lba, off)),
                    lfn_slots: slots,
                });
            }
        }
        Ok(out)
    }

    fn root_entry(&self) -> Entry {
        Entry {
            name: String::new(),
            attr: ATTR_DIR,
            first: self.root,
            size: 0,
            slot: None,
            lfn_slots: Vec::new(),
        }
    }

    fn find(&mut self, dir: u32, name: &str) -> KResult<Entry> {
        self.read_dir(dir)?
            .into_iter()
            .find(|e| e.name.eq_ignore_ascii_case(name) && e.name != "." && e.name != "..")
            .ok_or(Errno::NoEnt)
    }

    fn resolve(&mut self, path: &[&str]) -> KResult<Entry> {
        let mut cur = self.root_entry();
        for c in path {
            if !cur.is_dir() {
                return Err(Errno::NotDir);
            }
            let dir = if cur.first == 0 { self.root } else { cur.first };
            cur = self.find(dir, c)?;
        }
        Ok(cur)
    }

    fn dir_cluster(&self, e: &Entry) -> u32 {
        if e.first == 0 { self.root } else { e.first }
    }

    /// Write `raws` into consecutive free slots of directory `dir`
    /// (growing it if needed); returns their slots in order. A long name
    /// needs its LFN entries directly before the short entry.
    fn add_entries(&mut self, dir: u32, raws: &[[u8; 32]]) -> KResult<Vec<Slot>> {
        loop {
            let mut run: Vec<Slot> = Vec::new();
            for lba in self.dir_sectors(dir)? {
                let s = self.read(lba)?;
                for off in (0..SECTOR).step_by(32) {
                    if s[off] == 0x00 || s[off] == 0xE5 {
                        run.push((lba, off));
                        if run.len() == raws.len() {
                            for (slot, raw) in run.iter().zip(raws) {
                                let mut s = self.read(slot.0)?;
                                s[slot.1..slot.1 + 32].copy_from_slice(raw);
                                self.write(slot.0, &s)?;
                            }
                            return Ok(run);
                        }
                    } else {
                        run.clear();
                    }
                }
            }
            // No room: append a zeroed cluster and try again.
            let limit = MAX_DIR_SECTORS / self.spc as usize;
            let chain = self.bounded_chain(dir, limit)?;
            if chain.len() == limit {
                return Err(Errno::NoSpc);
            }
            let last = *chain.last().ok_or(Errno::Io)?;
            self.alloc(Some(last))?;
        }
    }

    /// The raw 8.3 names in directory `dir` (to pick a unique one).
    fn short_names(&mut self, dir: u32) -> KResult<Vec<[u8; 11]>> {
        let mut out = Vec::new();
        for lba in self.dir_sectors(dir)? {
            let s = self.read(lba)?;
            for off in (0..SECTOR).step_by(32) {
                match s[off] {
                    0x00 => return Ok(out),
                    0xE5 => {}
                    _ if s[off + 11] & 0x3F != ATTR_LFN => {
                        out.push(s[off..off + 11].try_into().unwrap())
                    }
                    _ => {}
                }
            }
        }
        Ok(out)
    }

    fn update_entry(&mut self, slot: Slot, first: u32, size: u32) -> KResult<()> {
        let mut s = self.read(slot.0)?;
        let e = &mut s[slot.1..slot.1 + 32];
        e[20..22].copy_from_slice(&((first >> 16) as u16).to_le_bytes());
        e[26..28].copy_from_slice(&(first as u16).to_le_bytes());
        e[28..32].copy_from_slice(&size.to_le_bytes());
        let (time, date) = crate::time::dos_now(); // last modification
        e[22..24].copy_from_slice(&time.to_le_bytes());
        e[24..26].copy_from_slice(&date.to_le_bytes());
        e[18..20].copy_from_slice(&date.to_le_bytes());
        self.write(slot.0, &s)
    }

    fn create(&mut self, path: &[&str], dir_entry: bool) -> KResult<Entry> {
        let (name, parent_path) = path.split_last().ok_or(Errno::Exist)?;
        let parent = self.resolve(parent_path)?;
        if !parent.is_dir() {
            return Err(Errno::NotDir);
        }
        let pdir = self.dir_cluster(&parent);
        match self.find(pdir, name) {
            Ok(_) => return Err(Errno::Exist),
            Err(Errno::NoEnt) => {}
            Err(e) => return Err(e),
        }
        // A plain 8.3 name, or a long (VFAT) name with a generated 8.3 alias.
        let (sfn, case, long) = self.short_name_for(pdir, name, None)?;
        let first = if dir_entry { self.alloc(None)? } else { 0 };
        let attr = if dir_entry { ATTR_DIR } else { ATTR_ARCHIVE };
        let mut raws = if long {
            lfn_entries(name, &sfn)
        } else {
            Vec::new()
        };
        raws.push(raw_entry(&sfn, attr, case, first, 0));
        let mut slots = self.add_entries(pdir, &raws)?;
        let slot = slots.pop().ok_or(Errno::Io)?;
        if dir_entry {
            let parent_ref = if pdir == self.root { 0 } else { pdir };
            let lba = self.cluster_lba(first);
            let mut s = self.read(lba)?;
            s[0..32].copy_from_slice(&raw_entry(b".          ", ATTR_DIR, 0, first, 0));
            s[32..64].copy_from_slice(&raw_entry(b"..         ", ATTR_DIR, 0, parent_ref, 0));
            self.write(lba, &s)?;
        }
        Ok(Entry {
            name: String::from(*name),
            attr,
            first,
            size: 0,
            slot: Some(slot),
            lfn_slots: slots,
        })
    }

    fn remove(&mut self, path: &[&str]) -> KResult<()> {
        if path.is_empty() {
            return Err(Errno::Inval);
        }
        let e = self.resolve(path)?;
        if e.is_dir()
            && self
                .read_dir(e.first)?
                .iter()
                .any(|c| c.name != "." && c.name != "..")
        {
            return Err(Errno::NotEmpty);
        }
        if e.attr & ATTR_RO != 0 {
            return Err(Errno::RoFs);
        }
        // The entry first: cut off between the two, clusters stay taken by
        // nothing. The other way round another file would get them while
        // this one still names them.
        // Its 8.3 name before the long one, or the file would stay under it.
        let mut slots = Vec::from_iter(e.slot);
        slots.extend(&e.lfn_slots);
        self.mark_deleted(&slots)?;
        if let Some(slot) = e.slot {
            self.relocate(slot, None);
        }
        self.free_chain(e.first)
    }

    /// The 8.3 name for `name` in directory `dir`, its NT case bits, and
    /// whether a long (VFAT) name goes with it. An 8.3 name that another
    /// entry already has (as the alias of its long name) gets an alias too.
    /// `own`: the 8.3 name of the entry being renamed in this same
    /// directory, which it may keep.
    fn short_name_for(
        &mut self,
        dir: u32,
        name: &str,
        own: Option<[u8; 11]>,
    ) -> KResult<([u8; 11], u8, bool)> {
        let taken = self.short_names(dir)?;
        match make_sfn(name) {
            Ok((sfn, case)) if own == Some(sfn) || !taken.contains(&sfn) => Ok((sfn, case, false)),
            Ok(_) => Ok((alias_sfn(name, &taken)?, 0, true)),
            Err(_) if valid_long_name(name) => Ok((alias_sfn(name, &taken)?, 0, true)),
            Err(e) => Err(e),
        }
    }

    /// Move the entry at `old` to `new` (paths inside this volume). An
    /// entry already at `new` is replaced (`replace`). Otherwise the new
    /// entry is written before the old one is deleted, so a crash between
    /// the two leaves both names, never neither.
    fn rename(&mut self, old: &[&str], new: &[&str]) -> KResult<()> {
        if self.read_only {
            return Err(Errno::RoFs);
        }
        // The root is the mount point: it neither moves nor is replaced.
        let (Some((_, old_dir)), Some((&name, new_dir))) = (old.split_last(), new.split_last())
        else {
            return Err(Errno::Busy);
        };
        let e = self.resolve(old)?;
        let src = e.slot.ok_or(Errno::Busy)?;
        let from_entry = self.resolve(old_dir)?;
        let from = self.dir_cluster(&from_entry);
        // The new folder. A folder cannot go inside itself: none on the way
        // may be the one that moves (compared by cluster, since names
        // compare without case).
        let mut parent = self.root_entry();
        for c in new_dir {
            if !parent.is_dir() {
                return Err(Errno::NotDir);
            }
            let d = self.dir_cluster(&parent);
            parent = self.find(d, c)?;
            if e.is_dir() && parent.first == e.first {
                return Err(Errno::Inval);
            }
        }
        if !parent.is_dir() {
            return Err(Errno::NotDir);
        }
        let to = self.dir_cluster(&parent);
        match self.find(to, name) {
            // The entry itself (names compare without case): under the same
            // name there is nothing to do; another case of it is a new name
            // for it, made below.
            Ok(t) if t.slot == Some(src) => {
                if t.name == name {
                    return Ok(());
                }
            }
            Ok(t) => return self.replace(&e, &t, from != to, to),
            Err(Errno::NoEnt) => {}
            Err(x) => return Err(x),
        }
        let raw = self.read(src.0)?;
        let own: [u8; 11] = raw[src.1..src.1 + 11].try_into().unwrap();
        let (sfn, case, long) = self.short_name_for(to, name, (from == to).then_some(own))?;
        if from == to && sfn == own && !long {
            // The same 8.3 name in the same folder: only its case bits
            // change, and a long name the entry had goes.
            let mut s = raw;
            s[src.1 + 12] = case;
            self.write(src.0, &s)?;
            return self.mark_deleted(&e.lfn_slots);
        }
        // The old entry with the new name: attributes, times, clusters and
        // size stay.
        let mut entry: [u8; 32] = raw[src.1..src.1 + 32].try_into().unwrap();
        entry[0..11].copy_from_slice(&sfn);
        entry[12] = case;
        let mut raws = if long {
            lfn_entries(name, &sfn)
        } else {
            Vec::new()
        };
        raws.push(entry);
        let dst = *self.add_entries(to, &raws)?.last().ok_or(Errno::Io)?;
        if e.is_dir() && from != to {
            self.set_dotdot(e.first, to)?;
        }
        let mut gone = e.lfn_slots.clone();
        gone.push(src);
        self.mark_deleted(&gone)?;
        self.relocate(src, Some(dst));
        Ok(())
    }

    /// `rename` over `t`, which is in the way: `t`'s short entry takes
    /// `e`'s attributes, times, clusters and size (keeping `t`'s name),
    /// then `t`'s old clusters are freed and `e`'s entries deleted. The
    /// write that makes the move comes first and needs no new space, so
    /// nothing is lost if a later step fails.
    fn replace(&mut self, e: &Entry, t: &Entry, moved: bool, to: u32) -> KResult<()> {
        match (e.is_dir(), t.is_dir()) {
            (true, false) => return Err(Errno::NotDir),
            (false, true) => return Err(Errno::IsDir),
            (true, true)
                if self
                    .read_dir(t.first)?
                    .iter()
                    .any(|c| c.name != "." && c.name != "..") =>
            {
                return Err(Errno::NotEmpty);
            }
            _ => {}
        }
        if t.attr & ATTR_RO != 0 {
            return Err(Errno::RoFs); // as deleting it would be
        }
        let (src, dst) = (e.slot.ok_or(Errno::Busy)?, t.slot.ok_or(Errno::Busy)?);
        let from = self.read(src.0)?;
        let mut s = self.read(dst.0)?;
        // Everything but the name (bytes 0-10) and its case bits (12).
        s[dst.1 + 11] = from[src.1 + 11];
        s[dst.1 + 13..dst.1 + 32].copy_from_slice(&from[src.1 + 13..src.1 + 32]);
        self.write(dst.0, &s)?;
        if e.is_dir() && moved {
            self.set_dotdot(e.first, to)?;
        }
        // Open files of the replaced file stop working, as when deleted.
        self.relocate(dst, None);
        if t.first != e.first {
            self.free_chain(t.first)?;
        }
        let mut gone = e.lfn_slots.clone();
        gone.push(src);
        self.mark_deleted(&gone)?;
        self.relocate(src, Some(dst));
        Ok(())
    }
}

/// Collect a long name if the LFN entries match this short entry.
fn take_lfn(lfn: &mut Vec<(u8, [u16; 13])>, sfn: &[u8; 11]) -> Option<String> {
    if lfn.is_empty() {
        return None;
    }
    let sum = sfn
        .iter()
        .fold(0u8, |s, &b| s.rotate_right(1).wrapping_add(b));
    let parts = core::mem::take(lfn);
    let mut units = Vec::new();
    for (_, chars) in parts.iter().rev() {
        units.extend(chars.iter().copied().take_while(|&c| c != 0 && c != 0xFFFF));
    }
    // Every LFN part carries the checksum at byte 13; we stored it in .0.
    if parts.iter().any(|(ck, _)| *ck != sum) {
        return None;
    }
    String::from_utf16(&units).ok()
}

fn short_name(sfn: &[u8; 11], case: u8) -> String {
    let mut base: String = sfn[0..8]
        .iter()
        .map(|&b| b as char)
        .collect::<String>()
        .trim_end()
        .into();
    let mut ext: String = sfn[8..11]
        .iter()
        .map(|&b| b as char)
        .collect::<String>()
        .trim_end()
        .into();
    if base.starts_with('\u{5}') {
        base.replace_range(0..1, "\u{E5}");
    }
    if case & 0x08 != 0 {
        base = base.to_lowercase();
    }
    if case & 0x10 != 0 {
        ext = ext.to_lowercase();
    }
    if ext.is_empty() {
        base
    } else {
        alloc::format!("{}.{}", base, ext)
    }
}

/// 8.3 name for `name`, plus NT case bits. Mixed case or long names are
/// rejected here; `create` then stores them as a long (VFAT) name.
fn make_sfn(name: &str) -> KResult<([u8; 11], u8)> {
    if name == "." || name == ".." {
        return Err(Errno::Inval);
    }
    let (base, ext) = match name.rfind('.') {
        Some(0) => return Err(Errno::Inval),
        Some(i) => (&name[..i], &name[i + 1..]),
        None => (name, ""),
    };
    let ok = |s: &str| {
        s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || SFN_EXTRA.contains(&b))
    };
    if base.is_empty() || base.len() > 8 || ext.len() > 3 || !ok(base) || !ok(ext) {
        return Err(Errno::NameTooLong);
    }
    let mut case = 0;
    for (part, bit) in [(base, 0x08), (ext, 0x10)] {
        let lower = part.bytes().any(|b| b.is_ascii_lowercase());
        let upper = part.bytes().any(|b| b.is_ascii_uppercase());
        if lower && upper {
            return Err(Errno::NameTooLong); // would need a long-name entry
        }
        if lower {
            case |= bit;
        }
    }
    let mut sfn = [b' '; 11];
    for (i, b) in base.bytes().enumerate() {
        sfn[i] = b.to_ascii_uppercase();
    }
    for (i, b) in ext.bytes().enumerate() {
        sfn[8 + i] = b.to_ascii_uppercase();
    }
    if sfn[0] == 0xE5 {
        sfn[0] = 0x05;
    }
    Ok((sfn, case))
}

fn raw_entry(sfn: &[u8; 11], attr: u8, case: u8, first: u32, size: u32) -> [u8; 32] {
    let mut e = [0u8; 32];
    e[0..11].copy_from_slice(sfn);
    e[11] = attr;
    e[12] = case;
    let (time, date) = crate::time::dos_now();
    e[14..16].copy_from_slice(&time.to_le_bytes()); // created
    e[16..18].copy_from_slice(&date.to_le_bytes());
    e[18..20].copy_from_slice(&date.to_le_bytes()); // accessed
    e[20..22].copy_from_slice(&((first >> 16) as u16).to_le_bytes());
    e[22..24].copy_from_slice(&time.to_le_bytes()); // modified
    e[24..26].copy_from_slice(&date.to_le_bytes());
    e[26..28].copy_from_slice(&(first as u16).to_le_bytes());
    e[28..32].copy_from_slice(&size.to_le_bytes());
    e
}

const INSTALL_BATCH: usize = 128 * 1024;

impl Fat {
    /// Private, freshly formatted installer volume only. False leaves the
    /// empty file untouched so the regular allocator can handle fragmentation.
    pub(crate) fn install_contiguous(&self, path: &[&str], data: &[u8]) -> KResult<bool> {
        let mut i = self.inner.lock();
        if i.fat_sectors > 8192 || data.len() < 64 * 1024 {
            return Ok(false);
        }
        let e = i.resolve(path)?;
        if i.read_only || e.is_dir() || e.attr & ATTR_RO != 0 || e.first != 0 || e.size != 0 {
            return Err(Errno::Inval);
        }
        let slot = e.slot.ok_or(Errno::IsDir)?;
        let size = u32::try_from(data.len()).map_err(|_| Errno::NoSpc)?;
        let spc = i.spc;
        let count = size.div_ceil(spc as u32 * SECTOR as u32);
        // A fresh volume normally has a long free prefix. Read only the
        // sectors through the chosen run, including both partial sectors.
        let limit = i.fat_sectors as usize * SECTOR;
        if limit / 4 < i.clusters as usize + 2 {
            return Err(Errno::Io);
        }
        let mut table = Vec::new();
        let mut run = 0;
        let mut last = 2;
        while last < i.clusters + 2 {
            let off = last as usize * 4;
            if off == table.len() || table.is_empty() {
                let old = table.len();
                let end = (old + INSTALL_BATCH).min(limit);
                table
                    .try_reserve_exact(end - old)
                    .map_err(|_| Errno::NoMem)?;
                table.resize(end, 0);
                i.dev.read(
                    i.base + i.fat_start + (old / SECTOR) as u64,
                    &mut table[old..],
                )?;
            }
            run = if le32(&table, off) & 0x0fff_ffff == 0 {
                run + 1
            } else {
                0
            };
            if run == count {
                break;
            }
            last += 1;
        }
        if run != count {
            return Ok(false);
        }
        let first = last + 1 - count;
        if i.cluster_lba(last) + spc > i.total {
            return Err(Errno::Io);
        }

        // Invalidate write-through cache before bypassing it. Publish the
        // directory entry only after the data and both FAT copies are written.
        i.cache = Cache::new();
        let write = |mut sector: u64, bytes: &[u8]| -> KResult<()> {
            for buf in bytes.chunks(INSTALL_BATCH) {
                i.dev.write(i.base + sector, buf)?;
                sector += (buf.len() / SECTOR) as u64;
            }
            Ok(())
        };
        let (whole, tail) = data.split_at(data.len() / SECTOR * SECTOR);
        write(i.cluster_lba(first), whole)?;
        if !tail.is_empty() {
            let mut buf = [0u8; SECTOR];
            buf[..tail.len()].copy_from_slice(tail);
            write(i.cluster_lba(first) + (whole.len() / SECTOR) as u64, &buf)?;
        }
        for c in first..=last {
            let off = c as usize * 4;
            let next = if c == last { 0x0fff_ffff } else { c + 1 };
            let v = (le32(&table, off) & 0xf000_0000) | next;
            table[off..off + 4].copy_from_slice(&v.to_le_bytes());
        }
        let start = first as usize * 4 / SECTOR;
        let end = last as usize * 4 / SECTOR + 1;
        for k in 0..i.nfats {
            write(
                i.fat_start + k * i.fat_sectors + start as u64,
                &table[start * SECTOR..end * SECTOR],
            )?;
        }
        i.free_hint = if i.valid(last + 1) { last + 1 } else { 2 };
        i.free = i.free.map(|n| n.saturating_sub(count));
        i.update_entry(slot, first, size)?;
        Ok(true)
    }

    /// Called on a fresh mount after flushing. Walk the actual chain once,
    /// merging only adjacent clusters, including on the fragmented fallback.
    pub(crate) fn install_diff(&self, path: &[&str], want: &[u8]) -> KResult<Option<usize>> {
        let (mut at, mut differs) = (0, None);
        let size = self.read_from_disk(path, &mut |b| {
            let w = &want[at.min(want.len())..want.len().min(at + b.len())];
            if differs.is_none() && b[..w.len()] != *w {
                differs = (0..w.len()).find(|&j| b[j] != w[j]).map(|j| at + j);
            }
            at += b.len();
        })?;
        let limit = want.len().min(size as usize);
        Ok(differs.or((want.len() as u64 != size).then_some(limit)))
    }

    /// Hand a file to `each`, piece by piece, read from the disk and not
    /// from what is remembered of it (on a fresh mount, after flushing).
    /// Its size.
    pub(crate) fn read_from_disk(
        &self,
        path: &[&str],
        each: &mut dyn FnMut(&[u8]),
    ) -> KResult<u64> {
        let mut i = self.inner.lock();
        let e = i.resolve(path)?;
        let bytes = i.spc as usize * SECTOR;
        let chain = i.chain(e.first)?;
        if e.is_dir() || chain.len() != (e.size as usize).div_ceil(bytes) || bytes > INSTALL_BATCH {
            return Err(Errno::Io);
        }
        let mut buf = alloc::vec![0u8; INSTALL_BATCH];
        let mut k = 0;
        let limit = e.size as usize;
        while k * bytes < limit {
            let mut n = 1;
            while n < INSTALL_BATCH / bytes
                && k + n < chain.len()
                && chain[k + n] == chain[k] + n as u32
            {
                n += 1;
            }
            let lba = i.cluster_lba(chain[k]);
            if lba + n as u64 * i.spc > i.total {
                return Err(Errno::Io);
            }
            i.dev.read(i.base + lba, &mut buf[..n * bytes])?;
            each(&buf[..(limit - k * bytes).min(n * bytes)]);
            k += n;
        }
        Ok(e.size as u64)
    }

    /// Mount Sefar OS's save volume from `dev`: the whole disk, or the first
    /// FAT32 MBR or GPT partition (GPT lets `/disk` sit next to the boot
    /// partitions of a USB drive written from the ISO) whose volume label
    /// is SEFAR. Other FAT32 volumes (a laptop's recovery partition, a
    /// camera card) are never mounted: Sefar OS writes its own files there.
    pub fn mount(dev: Arc<dyn BlockDevice>) -> KResult<Arc<Fat>> {
        let mut s0 = [0u8; SECTOR];
        dev.read(0, &mut s0)?;
        let mut err = Errno::Inval;
        for base in candidates(&*dev, &s0)? {
            let mut b = [0u8; SECTOR];
            dev.read(base, &mut b)?;
            if !is_save_label(&b[71..82]) {
                // Only "none found" if nothing went wrong on the way: a
                // save volume that failed to mount keeps its own error.
                if err == Errno::Inval {
                    err = Errno::NoEnt;
                }
                continue;
            }
            match Self::mount_at(dev.clone(), base) {
                Ok(fs) => return Ok(fs),
                Err(e) => {
                    crate::kprintln!(
                        "[fat] {}: save volume at sector {} not mounted ({:?})",
                        dev.name(),
                        base,
                        e
                    );
                    err = if e == Errno::Inval { Errno::Io } else { e };
                }
            }
        }
        Err(err)
    }

    /// Mount the first FAT32 volume on `dev` that is not an Sefar OS save
    /// volume (a USB drive's own files), with its label (may be empty).
    pub fn mount_other(dev: Arc<dyn BlockDevice>) -> KResult<(Arc<Fat>, String)> {
        let mut s0 = [0u8; SECTOR];
        dev.read(0, &mut s0)?;
        let mut err = Errno::Inval;
        for base in candidates(&*dev, &s0)? {
            let mut b = [0u8; SECTOR];
            dev.read(base, &mut b)?;
            if is_save_label(&b[71..82]) {
                continue;
            }
            let label: String = b[71..82]
                .iter()
                .map(|&c| c as char)
                .collect::<String>()
                .trim()
                .into();
            match Self::mount_at(dev.clone(), base) {
                Ok(fs) => return Ok((fs, label)),
                Err(e) => err = e,
            }
        }
        Err(err)
    }

    /// Mount the FAT32 volume that starts at sector `base` of `dev`.
    pub(crate) fn mount_at(dev: Arc<dyn BlockDevice>, base: u64) -> KResult<Arc<Fat>> {
        let is_bpb = |s: &Sector| {
            le16(s, 11) == 512 && le16(s, 510) == 0xAA55 && le16(s, 22) == 0 && le32(s, 36) != 0
        };
        let mut b = [0u8; SECTOR];
        dev.read(base, &mut b)?;
        if !is_bpb(&b) || le16(&b, 17) != 0 {
            return Err(Errno::Inval);
        }
        let spc = b[13] as u64;
        let reserved = le16(&b, 14) as u64;
        let nfats = b[16] as u64;
        let total = if le16(&b, 19) != 0 {
            le16(&b, 19) as u64
        } else {
            le32(&b, 32) as u64
        };
        let fat_sectors = le32(&b, 36) as u64;
        let root = le32(&b, 44);
        if !spc.is_power_of_two() || spc > 128 || reserved == 0 || !(1..=2).contains(&nfats) {
            return Err(Errno::Inval);
        }
        let data_start = reserved + nfats * fat_sectors;
        if total <= data_start || base + total > dev.sectors() {
            return Err(Errno::Inval);
        }
        let clusters = ((total - data_start) / spc).min(fat_sectors * 128 - 2) as u32;
        if clusters < 65525 || !(2..clusters + 2).contains(&root) {
            return Err(Errno::Inval); // not FAT32
        }
        let read_only = dev.read_only();
        let mut inner = Inner {
            dev,
            base,
            spc,
            fat_start: reserved,
            fat_sectors,
            nfats,
            data_start,
            root,
            clusters,
            read_only,
            cache: Cache::new(),
            free_hint: 2,
            total,
            free: None,
            open: BTreeMap::new(),
        };
        // FSInfo: mark the free count / next-free hint unknown, since we do
        // not maintain them.
        let fsinfo = le16(&b, 48) as u64;
        if !read_only && fsinfo != 0 && fsinfo < reserved {
            let mut f = inner.read(fsinfo)?;
            if le32(&f, 0) == 0x4161_5252 && le32(&f, 484) == 0x6141_7272 {
                f[488..496].copy_from_slice(&[0xFF; 8]);
                inner.write(fsinfo, &f)?;
            }
        }
        crate::kprintln!(
            "[fat] FAT32: {} clusters of {} bytes, {} MiB{}",
            clusters,
            spc * SECTOR as u64,
            clusters as u64 * spc / 2048,
            if read_only { ", read-only" } else { "" }
        );
        Ok(Arc::new(Fat {
            inner: Mutex::new(inner),
        }))
    }
}

fn kind_of(e: &Entry) -> Kind {
    if e.is_dir() { Kind::Dir } else { Kind::File }
}

impl FileSystem for Arc<Fat> {
    fn stat(&self, path: &[&str]) -> KResult<(Kind, u64)> {
        let e = self.inner.lock().resolve(path)?;
        Ok((kind_of(&e), e.size as u64))
    }

    fn dev(&self) -> u64 {
        fat_dev(self)
    }

    /// The place of the directory entry on disk (the root: 1).
    fn ino(&self, path: &[&str]) -> KResult<u64> {
        let e = self.inner.lock().resolve(path)?;
        Ok(e.slot.map_or(1, slot_ino))
    }

    fn readdir(&self, path: &[&str]) -> KResult<Vec<(String, Kind)>> {
        let mut i = self.inner.lock();
        let e = i.resolve(path)?;
        if !e.is_dir() {
            return Err(Errno::NotDir);
        }
        let dir = i.dir_cluster(&e);
        Ok(i.read_dir(dir)?
            .into_iter()
            .filter(|c| c.name != "." && c.name != "..")
            .map(|c| (c.name.clone(), kind_of(&c)))
            .collect())
    }

    fn open(&self, path: &[&str], fl: u64) -> KResult<FileRef> {
        let write = fl & flags::WRITE != 0;
        let mut i = self.inner.lock();
        if write && i.read_only {
            return Err(Errno::RoFs);
        }
        let e = match i.resolve(path) {
            Ok(e) => e,
            Err(Errno::NoEnt) if fl & flags::CREATE != 0 => i.create(path, false)?,
            Err(e) => return Err(e),
        };
        if e.is_dir() && write {
            return Err(Errno::IsDir);
        }
        if write && e.attr & ATTR_RO != 0 {
            return Err(Errno::RoFs);
        }
        let slot = e.slot.ok_or(Errno::IsDir)?;
        if write && fl & flags::TRUNCATE != 0 && (e.first != 0 || e.size != 0) {
            i.update_entry(slot, 0, 0)?; // first, as in `remove`
            i.free_chain(e.first)?;
        }
        let place = i.place(slot);
        drop(i);
        Ok(Arc::new(FatFile {
            fs: self.clone(),
            place,
            is_dir: e.is_dir(),
            pos: Mutex::new(0),
            readable: fl & flags::READ != 0,
            writable: write,
            append: fl & flags::APPEND != 0,
        }))
    }

    fn mkdir(&self, path: &[&str]) -> KResult<()> {
        self.inner.lock().create(path, true).map(|_| ())
    }

    fn unlink(&self, path: &[&str]) -> KResult<()> {
        self.inner.lock().remove(path)
    }

    fn rename(&self, old: &[&str], new: &[&str]) -> KResult<()> {
        self.inner.lock().rename(old, new)
    }

    fn busy(&self) -> bool {
        Arc::strong_count(self) > 1
    }

    fn space(&self) -> Option<(u64, u64, u64)> {
        let mut i = self.inner.lock();
        let free = i.free_clusters().ok()?;
        Some((i.spc * SECTOR as u64, i.clusters as u64, free as u64))
    }
}

/// An open FAT file. First cluster and size are re-read from the directory
/// entry on every call, so several open handles stay consistent; where
/// that entry is may change (`Inner::relocate`).
struct FatFile {
    fs: Arc<Fat>,
    /// The code of its entry's slot, with `GONE` set once it is deleted.
    place: Arc<AtomicU64>,
    is_dir: bool,
    pos: Mutex<u64>,
    readable: bool,
    writable: bool,
    append: bool,
}

/// Device number of a FAT volume: derived from its address in memory, so
/// files opened from it report the same one.
fn fat_dev(fs: &Arc<Fat>) -> u64 {
    0x1000 | (Arc::as_ptr(fs) as u64 >> 4)
}

/// Inode number for a directory entry at `slot` (sector, byte offset).
fn slot_ino(slot: Slot) -> u64 {
    slot_code(slot) + 2
}

impl FatFile {
    /// Its directory entry. Read under the volume's lock, which `rename`
    /// holds while it moves entries.
    fn slot(&self) -> KResult<Slot> {
        match self.place.load(Ordering::Relaxed) {
            c if c & GONE != 0 => Err(Errno::Io),
            c => Ok(code_slot(c)),
        }
    }

    fn meta(&self, i: &mut Inner) -> KResult<(u32, u32)> {
        let slot = self.slot()?;
        let s = i.read(slot.0)?;
        let e = &s[slot.1..slot.1 + 32];
        Ok(((le16(e, 20) as u32) << 16 | le16(e, 26) as u32, le32(e, 28)))
    }
}

impl FileObj for FatFile {
    fn read(&self, buf: &mut [u8]) -> KResult<usize> {
        if !self.readable {
            return Err(Errno::BadF);
        }
        if self.is_dir {
            return Err(Errno::IsDir);
        }
        let mut pos = self.pos.lock();
        let mut i = self.fs.inner.lock();
        let (first, size) = i.meta_of(self)?;
        let n = buf.len().min((size as u64).saturating_sub(*pos) as usize);
        if n == 0 {
            return Ok(0);
        }
        let chain = i.chain(first)?;
        let csize = i.spc * SECTOR as u64;
        let mut done = 0;
        while done < n {
            let p = *pos + done as u64;
            let c = *chain.get((p / csize) as usize).ok_or(Errno::Io)?;
            let lba = i.cluster_lba(c) + (p % csize) / SECTOR as u64;
            let off = (p % SECTOR as u64) as usize;
            let take = (SECTOR - off).min(n - done);
            let s = i.read(lba)?;
            buf[done..done + take].copy_from_slice(&s[off..off + take]);
            done += take;
        }
        *pos += n as u64;
        Ok(n)
    }

    fn write(&self, data: &[u8]) -> KResult<usize> {
        if !self.writable {
            return Err(Errno::BadF);
        }
        if data.is_empty() {
            return Ok(0); // never extends the file, even past the end
        }
        let mut pos = self.pos.lock();
        let mut i = self.fs.inner.lock();
        let (mut first, size) = i.meta_of(self)?;
        if self.append {
            *pos = size as u64;
        }
        let end = pos
            .checked_add(data.len() as u64)
            .filter(|&e| e <= u32::MAX as u64)
            .ok_or(Errno::NoSpc)?;
        // The data first, then the FAT, then the entry: a drive pulled out
        // on the way leaves a file that grows as it was.
        let csize = i.spc * SECTOR as u64;
        let mut chain = i.chain(first)?;
        let old = chain.len();
        let more = (end.div_ceil(csize) as usize).saturating_sub(old);
        chain.extend(i.find_free(more)?);
        i.put(&chain, old, size as u64, *pos, data)?;
        i.link(old.checked_sub(1).map(|k| chain[k]), &chain[old..])?;
        first = chain[0];
        i.update_entry(self.slot()?, first, (size as u64).max(end) as u32)?;
        *pos = end;
        Ok(data.len())
    }

    fn sync(&self) -> KResult<()> {
        // Not under the volume's lock: others may read meanwhile.
        let dev = self.fs.inner.lock().dev.clone();
        match dev.unsaved() {
            Some(_) => dev.flush(),
            None => Ok(()),
        }
    }

    fn file_id(&self) -> Option<(u64, u64)> {
        let c = self.place.load(Ordering::Relaxed) & !GONE;
        Some((fat_dev(&self.fs), slot_ino(code_slot(c))))
    }

    fn stat(&self) -> Option<(Kind, u64)> {
        if self.is_dir {
            return Some((Kind::Dir, 0));
        }
        let mut i = self.fs.inner.lock();
        i.meta_of(self)
            .ok()
            .map(|(_, size)| (Kind::File, size as u64))
    }

    fn seek(&self, off: i64, whence: u32) -> KResult<u64> {
        let size = {
            let mut i = self.fs.inner.lock();
            i.meta_of(self)?.1 as u64
        };
        let mut pos = self.pos.lock();
        *pos = crate::fs::file::seek_to(*pos, size, off, whence)?;
        Ok(*pos)
    }

    fn truncate(&self, len: u64) -> KResult<()> {
        if !self.writable || self.is_dir {
            return Err(Errno::Inval);
        }
        if len > u32::MAX as u64 {
            return Err(Errno::NoSpc);
        }
        let size = {
            let mut i = self.fs.inner.lock();
            i.meta_of(self)?.1 as u64
        };
        if len > size {
            // Grow: write zeros at the end, then restore the position.
            let saved = *self.pos.lock();
            *self.pos.lock() = size;
            let zeros = alloc::vec![0u8; (len - size).min((WRITE_RUN * SECTOR) as u64) as usize];
            let mut left = len - size;
            let r = (|| {
                while left > 0 {
                    let n = left.min(zeros.len() as u64) as usize;
                    self.write(&zeros[..n])?;
                    left -= n as u64;
                }
                Ok(())
            })();
            *self.pos.lock() = saved;
            return r;
        }
        // Shrink: keep the clusters that still hold data, free the rest.
        let mut i = self.fs.inner.lock();
        let (first, _) = i.meta_of(self)?;
        let csize = i.spc * SECTOR as u64;
        let keep = len.div_ceil(csize) as usize;
        let chain = i.chain(first)?;
        let first = if keep == 0 {
            i.update_entry(self.slot()?, 0, 0)?; // first, as in `remove`
            if first != 0 {
                i.free_chain(first)?;
            }
            return Ok(());
        } else {
            if let Some(&next) = chain.get(keep) {
                i.fat_set(chain[keep - 1], 0x0FFF_FFFF)?;
                i.free_chain(next)?;
            }
            first
        };
        i.update_entry(self.slot()?, first, len as u32)
    }
}

impl Inner {
    fn meta_of(&mut self, f: &FatFile) -> KResult<(u32, u32)> {
        f.meta(self)
    }
}

/// Start sectors where a FAT32 volume may begin: sector 0 (no partition
/// table), FAT32 MBR partitions, or every partition of a GPT disk (a
/// protective MBR entry of type 0xEE).
/// GPT partition type of an EFI System Partition (the boot partition): it is
/// never mounted at /disk.
pub(crate) const ESP_TYPE: [u8; 16] = guid(
    0xC12A7328,
    0xF81F,
    0x11D2,
    [0xBA, 0x4B, 0x00, 0xA0, 0xC9, 0x3E, 0xC9, 0x3B],
);
/// GPT "basic data" partition type (FAT volumes such as SEFAR).
pub(crate) const BASIC_DATA_TYPE: [u8; 16] = guid(
    0xEBD0A0A2,
    0xB9E5,
    0x4433,
    [0x87, 0xC0, 0x68, 0xB6, 0xB7, 0x26, 0x99, 0xC7],
);

/// A GUID in its on-disk byte order (the first three fields little endian).
pub(crate) const fn guid(a: u32, b: u16, c: u16, d: [u8; 8]) -> [u8; 16] {
    let a = a.to_le_bytes();
    let b = b.to_le_bytes();
    let c = c.to_le_bytes();
    [
        a[0], a[1], a[2], a[3], b[0], b[1], c[0], c[1], d[0], d[1], d[2], d[3], d[4], d[5], d[6],
        d[7],
    ]
}

/// Is the UTF-16LE GPT partition name `n` equal to `want` (ASCII)?
/// The save volume's FAT label: SEFAR, or MIUX / OPENOS on drives and
/// installs made under the system's earlier names (still found).
pub(crate) fn is_save_label(l: &[u8]) -> bool {
    l == b"SEFAR      " || l == b"MIUX       " || l == b"OPENOS     "
}

/// The save partition's GPT name, new or old (as `is_save_label`).
pub(crate) fn is_save_name(n: &[u8]) -> bool {
    gpt_name_is(n, "SEFAR") || gpt_name_is(n, "MIUX") || gpt_name_is(n, "OPENOS")
}

pub(crate) fn gpt_name_is(n: &[u8], want: &str) -> bool {
    let units: alloc::vec::Vec<u16> = n
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .take_while(|&u| u != 0)
        .collect();
    units.len() == want.len() && units.iter().zip(want.bytes()).all(|(&u, b)| u == b as u16)
}

/// Where a FAT volume may start on `dev`: the whole device, MBR FAT32
/// partitions, and GPT partitions (the one named SEFAR first; EFI System
/// Partitions never, so an installed system's boot partition is not taken
/// for the save partition).
fn candidates(dev: &dyn BlockDevice, s0: &Sector) -> KResult<Vec<u64>> {
    let mut out = alloc::vec![0];
    if le16(s0, 510) != 0xAA55 {
        return Ok(out);
    }
    let entries = (0..4).map(|i| 446 + i * 16);
    for o in entries.clone() {
        if matches!(s0[o + 4], 0x0B | 0x0C) {
            out.push(le32(s0, o + 8) as u64);
        }
    }
    if !entries.into_iter().any(|o| s0[o + 4] == 0xEE) {
        return Ok(out);
    }
    let mut h = [0u8; SECTOR];
    dev.read(1, &mut h)?;
    if &h[0..8] != b"EFI PART" {
        return Ok(out);
    }
    let table = u64::from_le_bytes(h[72..80].try_into().unwrap());
    let count = le32(&h, 80).min(128) as u64;
    let size = le32(&h, 84) as u64;
    if !(128..=SECTOR as u64).contains(&size) || !size.is_power_of_two() {
        return Ok(out);
    }
    let per = SECTOR as u64 / size;
    let mut sec = [0u8; SECTOR];
    let mut named = alloc::vec::Vec::new();
    for i in 0..count {
        if i % per == 0 {
            dev.read(table + i / per, &mut sec)?;
        }
        let e = &sec[((i % per) * size) as usize..][..size as usize];
        let first = u64::from_le_bytes(e[32..40].try_into().unwrap());
        if e[0..16].iter().all(|&b| b == 0) || first == 0 || first >= dev.sectors() {
            continue;
        }
        if e[0..16] == ESP_TYPE {
            continue;
        }
        if is_save_name(&e[56..128]) {
            named.push(first);
        } else {
            out.push(first);
        }
    }
    // SEFAR partitions are tried before the others (the whole device and
    // MBR entries stay first: a GPT disk has neither as a FAT volume).
    let mut all = alloc::vec![out[0]];
    all.extend(named);
    all.extend(&out[1..]);
    Ok(all)
}

/// A report of what `dev` holds, for /proc/sefar-disks: the partition
/// table, each place a FAT32 volume could start, its label, whether it
/// mounts, and whether it has `repo/` (Firefox's packages).
pub fn diagnose(dev: Arc<dyn BlockDevice>) -> alloc::string::String {
    use alloc::format;
    let mut out = format!(
        "{}: {} sectors{}\n",
        dev.name(),
        dev.sectors(),
        if dev.read_only() { ", read-only" } else { "" }
    );
    let mut s0 = [0u8; SECTOR];
    if let Err(e) = dev.read(0, &mut s0) {
        return out + &format!("  cannot read sector 0: {:?}\n", e);
    }
    let types: alloc::vec::Vec<u8> = (0..4).map(|i| s0[446 + i * 16 + 4]).collect();
    out += &format!(
        "  sector 0: signature {:#06x}, MBR types {:02x?}, starts {:02x?}\n",
        le16(&s0, 510),
        types,
        &s0[..8]
    );
    let mut h = [0u8; SECTOR];
    match dev.read(1, &mut h) {
        Ok(()) => {
            out += &format!(
                "  sector 1: {}\n",
                if &h[0..8] == b"EFI PART" {
                    "GPT header"
                } else {
                    "no GPT header"
                }
            )
        }
        Err(e) => out += &format!("  cannot read sector 1: {:?}\n", e),
    }
    let cands = match candidates(&*dev, &s0) {
        Ok(c) => c,
        Err(e) => return out + &format!("  cannot read the partition table: {:?}\n", e),
    };
    for base in cands {
        let mut b = [0u8; SECTOR];
        if let Err(e) = dev.read(base, &mut b) {
            out += &format!("  at sector {}: cannot read: {:?}\n", base, e);
            continue;
        }
        let label = alloc::string::String::from_utf8_lossy(&b[71..82]).into_owned();
        out += &format!(
            "  at sector {}: label {:?}, bytes/sector {}, sig {:#06x}: ",
            base,
            label.trim_end(),
            le16(&b, 11),
            le16(&b, 510)
        );
        match Fat::mount_at(dev.clone(), base) {
            Ok(fs) => {
                out += "FAT32 mounts";
                out += match fs.readdir(&["repo"]) {
                    Ok(_) => ", repo/ found\n",
                    Err(_) => ", no repo/\n",
                };
            }
            Err(e) => out += &format!("does not mount ({:?})\n", e),
        }
    }
    out
}

/// Make an empty FAT32 volume of `total` sectors at sector `base` of `dev`,
/// with volume label `label` (up to 11 characters). Clusters are sized to
/// the volume (512 bytes for small ones up to 32 KiB for large ones).
pub fn format(dev: &dyn BlockDevice, base: u64, total: u64, label: &str) -> KResult<()> {
    const RESERVED: u64 = 32;
    const NFATS: u64 = 2;
    let spc: u64 = match total {
        t if t <= 532_480 => 1,    // up to 260 MiB
        t if t <= 16_777_216 => 8, // up to 8 GiB
        t if t <= 33_554_432 => 16,
        t if t <= 67_108_864 => 32,
        _ => 64,
    };
    // Each FAT sector maps 128 clusters.
    let fat_sectors = (total - RESERVED).div_ceil(128 * spc + NFATS);
    let clusters = (total - RESERVED - NFATS * fat_sectors) / spc;
    if !(65525..0x0FFF_FFF5).contains(&clusters) {
        return Err(Errno::Inval); // too small (or too large) for FAT32
    }
    let mut b = [0u8; SECTOR];
    b[0..3].copy_from_slice(&[0xEB, 0x58, 0x90]);
    b[3..11].copy_from_slice(b"SEFAR   ");
    b[11..13].copy_from_slice(&512u16.to_le_bytes());
    b[13] = spc as u8;
    b[14..16].copy_from_slice(&(RESERVED as u16).to_le_bytes());
    b[16] = NFATS as u8;
    b[21] = 0xF8; // fixed disk
    b[24..26].copy_from_slice(&63u16.to_le_bytes()); // sectors per track
    b[26..28].copy_from_slice(&255u16.to_le_bytes()); // heads
    b[28..32].copy_from_slice(&(base as u32).to_le_bytes()); // hidden sectors
    b[32..36].copy_from_slice(&(total as u32).to_le_bytes());
    b[36..40].copy_from_slice(&(fat_sectors as u32).to_le_bytes());
    b[44..48].copy_from_slice(&2u32.to_le_bytes()); // root directory cluster
    b[48..50].copy_from_slice(&1u16.to_le_bytes()); // FSInfo sector
    b[50..52].copy_from_slice(&6u16.to_le_bytes()); // backup boot sector
    b[64] = 0x80;
    b[66] = 0x29;
    b[67..71].copy_from_slice(&crate::random::u32().to_le_bytes()); // volume id
    let mut name = [b' '; 11];
    for (d, s) in name.iter_mut().zip(label.bytes().take(11)) {
        *d = s.to_ascii_uppercase();
    }
    b[71..82].copy_from_slice(&name);
    b[82..90].copy_from_slice(b"FAT32   ");
    b[510] = 0x55;
    b[511] = 0xAA;
    let mut fsinfo = [0u8; SECTOR];
    fsinfo[0..4].copy_from_slice(&0x4161_5252u32.to_le_bytes());
    fsinfo[484..488].copy_from_slice(&0x6141_7272u32.to_le_bytes());
    fsinfo[488..496].copy_from_slice(&[0xFF; 8]); // free count, next free: unknown
    fsinfo[508..512].copy_from_slice(&0xAA55_0000u32.to_le_bytes());
    // Reserved area and both FATs start out zero, written in large pieces.
    let zero = alloc::vec![0u8; 256 * SECTOR];
    let mut lba = base;
    let end = base + RESERVED + NFATS * fat_sectors;
    while lba < end {
        let n = (end - lba).min(256);
        dev.write(lba, &zero[..n as usize * SECTOR])?;
        lba += n;
    }
    for at in [0, 6] {
        dev.write(base + at, &b)?;
        dev.write(base + at + 1, &fsinfo)?;
    }
    // FAT entries 0 and 1 (media and end markers) and 2 (the root directory,
    // one cluster, end of chain), in each FAT.
    let mut f = [0u8; SECTOR];
    f[0..4].copy_from_slice(&0x0FFF_FFF8u32.to_le_bytes());
    f[4..8].copy_from_slice(&0x0FFF_FFFFu32.to_le_bytes());
    f[8..12].copy_from_slice(&0x0FFF_FFFFu32.to_le_bytes());
    for k in 0..NFATS {
        dev.write(base + RESERVED + k * fat_sectors, &f)?;
    }
    // The root directory's cluster, empty.
    let data = base + RESERVED + NFATS * fat_sectors;
    dev.write(data, &zero[..spc as usize * SECTOR])?;
    Ok(())
}

/// Characters FAT allows in short names (besides letters and digits).
const SFN_EXTRA: &[u8] = b"_-~!#$%&'(){}^@`";

/// Can `name` be stored as a long (VFAT) name?
fn valid_long_name(name: &str) -> bool {
    name != "."
        && name != ".."
        && name.encode_utf16().count() <= 255
        && !name.ends_with(['.', ' '])
        && !name
            .chars()
            .any(|c| (c as u32) < 0x20 || "\"*/:<>?\\|".contains(c))
}

/// A unique 8.3 alias for a long name, like Windows: `MYNOTE~1.TXT`.
fn alias_sfn(name: &str, taken: &[[u8; 11]]) -> KResult<[u8; 11]> {
    let clean = |s: &str| -> Vec<u8> {
        s.bytes()
            .filter(|&b| b != b' ' && b != b'.')
            .map(|b| {
                let b = b.to_ascii_uppercase();
                if b.is_ascii_alphanumeric() || SFN_EXTRA.contains(&b) {
                    b
                } else {
                    b'_'
                }
            })
            .collect()
    };
    let (base, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (clean(&name[..i]), clean(&name[i + 1..])),
        _ => (clean(name), Vec::new()),
    };
    for n in 1..1_000_000u32 {
        let tail = alloc::format!("~{}", n);
        let keep = (8 - tail.len()).min(base.len());
        let mut sfn = [b' '; 11];
        sfn[..keep].copy_from_slice(&base[..keep]);
        sfn[keep..keep + tail.len()].copy_from_slice(tail.as_bytes());
        for (i, &b) in ext.iter().take(3).enumerate() {
            sfn[8 + i] = b;
        }
        if !taken.contains(&sfn) {
            return Ok(sfn);
        }
    }
    Err(Errno::Exist)
}

/// The LFN entries for `name`, in on-disk order (last part first).
fn lfn_entries(name: &str, sfn: &[u8; 11]) -> Vec<[u8; 32]> {
    let units: Vec<u16> = name.encode_utf16().collect();
    let sum = sfn
        .iter()
        .fold(0u8, |s, &b| s.rotate_right(1).wrapping_add(b));
    let parts = units.len().div_ceil(13);
    let mut out = Vec::new();
    for k in (1..=parts).rev() {
        let mut e = [0u8; 32];
        e[0] = k as u8 | if k == parts { 0x40 } else { 0 };
        e[11] = ATTR_LFN;
        e[13] = sum;
        for (i, o) in [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30]
            .iter()
            .enumerate()
        {
            // After the name: one 0x0000 terminator, then 0xFFFF padding.
            let at = (k - 1) * 13 + i;
            let c = match at.cmp(&units.len()) {
                core::cmp::Ordering::Less => units[at],
                core::cmp::Ordering::Equal => 0,
                core::cmp::Ordering::Greater => 0xFFFF,
            };
            e[*o..*o + 2].copy_from_slice(&c.to_le_bytes());
        }
        out.push(e);
    }
    out
}
