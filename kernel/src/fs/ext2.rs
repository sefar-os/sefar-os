// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! ext2, written from the published layout (no code copied): the Unix
//! file system Linux programs expect, with symbolic and hard links, owners,
//! modes and case-sensitive names, which FAT32 cannot hold. Phase F stores
//! Debian's files on it.
//!
//! What is supported: revision 0 and 1 volumes with 1, 2 or 4 KiB blocks,
//! typed directory entries, sparse superblock backups and large files.
//! Volumes using anything else that changes the layout (extents, 64-bit,
//! journals needing recovery, ...) are refused; features that only add
//! checks are accepted read-only. Hashed directories are read as plain
//! ones (they are, underneath), and the hash flag is dropped from any
//! directory we change, which keeps the volume valid.
//!
//! Changes are kept in memory (a write-back cache) and written in one
//! pass, in block order with neighbours merged into one command: every few
//! seconds (`start_flusher`), when too much is waiting, on `fsync`/`sync`,
//! and before the system turns off or the volume is unmounted. A disk that
//! moves a head (a hard disk) is spared the seek of every small write.
//!
//! What a crash costs: the disk only changes during a write pass, so a
//! crash between passes loses the changes since the last one (up to a few
//! seconds) and leaves the volume as it was after that pass: whole and
//! consistent. A crash during a pass can leave it half updated; the
//! superblock is marked "not clean" while a pass runs, so the next mount
//! says so. ext2 has no journal (as on Linux). Free counts are kept exact.
//! The drive is told to write its own cache to the medium (ATA FLUSH
//! CACHE EXT, NVMe Flush) before and after the clean mark of each pass.

use super::file::{FileObj, FileRef, flags};
use super::{FileSystem, Kind};
use crate::drivers::block::{BlockDevice, SECTOR};
use crate::errno::{Errno, KResult};
use crate::sync::Mutex;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;

const MAGIC: u16 = 0xEF53;
const ROOT: u32 = 2;
const S_IFMT: u16 = 0xF000;
const S_IFDIR: u16 = 0x4000;
const S_IFREG: u16 = 0x8000;
const S_IFLNK: u16 = 0xA000;
const S_IFSOCK: u16 = 0xC000;
const INDEX_FL: u32 = 0x1000;
const INCOMPAT_FILETYPE: u32 = 0x2;
const RO_SPARSE: u32 = 0x1;
const RO_LARGE_FILE: u32 = 0x2;
/// Group descriptors carry flags and a checksum (ext4's `uninit_bg`): a
/// group nothing was put in yet has no bitmaps and no inode table on the
/// disk, so formatting a large disk does not visit its groups.
const RO_GDT_CSUM: u32 = 0x10;
/// Descriptor flags (at `BG_FLAGS`): the inode bitmap and table, and the
/// block bitmap, were never written; the inode table is zeroed.
const INODE_UNINIT: u16 = 1;
const BLOCK_UNINIT: u16 = 2;
const INODE_ZEROED: u16 = 4;
const BG_FLAGS: usize = 18;
/// Inodes at the end of the table that were never used.
const BG_UNUSED: usize = 28;
const BG_CSUM: usize = 30;
const MAX_NAME: usize = 255;
/// Blocks one read-ahead fetches at most (128 KiB with 4 KiB blocks).
const READ_AHEAD_MAX: u32 = 32;

/// Memory for each volume's cache: a 32nd of the RAM, from 1 to 64 MiB
/// (the kernel heap is 256 MiB at most).
fn cache_bytes() -> usize {
    let ram = crate::memory::pmm::stats().total_pages as usize * crate::memory::PAGE_SIZE as usize;
    (ram / 32).clamp(1 << 20, 64 << 20)
}
/// Changed blocks waiting at most: a quarter of the cache, at most 16 MiB,
/// so one pass on a hard disk takes about a second.
fn dirty_bytes() -> usize {
    (cache_bytes() / 4).min(16 << 20)
}
/// Bytes written under one hold of the volume lock (by the flusher, or
/// by a writer making room), so other programs wait at most for that.
const FLUSH_PIECE: usize = 1 << 20;
/// Bytes read under one hold of the volume lock at most.
const READ_PIECE: usize = 64 * 1024;
/// Neighbouring blocks merged into one disk command at most.
const MAX_RUN_BYTES: usize = 256 * 1024;

/// A block in the cache.
struct Cached {
    data: Vec<u8>,
    /// Changed in memory, not yet on the disk.
    dirty: bool,
    /// When last used (key in `Inner::lru`).
    used: u64,
}

fn le16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn put16(b: &mut [u8], o: usize, v: u16) {
    b[o..o + 2].copy_from_slice(&v.to_le_bytes());
}
fn put32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes());
}

/// Disk traffic of every ext2 volume, for `/proc/sefar-disks`: how many
/// commands the disk was given, and how many sectors they moved.
pub mod stats {
    use core::sync::atomic::{AtomicU64, Ordering::Relaxed};
    pub static READS: AtomicU64 = AtomicU64::new(0);
    pub static READ_SECTORS: AtomicU64 = AtomicU64::new(0);
    pub static WRITES: AtomicU64 = AtomicU64::new(0);
    pub static WRITE_SECTORS: AtomicU64 = AtomicU64::new(0);
    /// `fsync`/`fdatasync`/`sync` calls from programs.
    pub static SYNCS: AtomicU64 = AtomicU64::new(0);
    /// Write passes that had changed blocks to write.
    pub static PASSES: AtomicU64 = AtomicU64::new(0);
    /// Longest a caller held a volume lock, and longest one waited for it
    /// (microseconds).
    pub static HOLD_MAX_US: AtomicU64 = AtomicU64::new(0);
    pub static WAIT_MAX_US: AtomicU64 = AtomicU64::new(0);
    /// The same, with where and by which process (/proc/sefar-locks).
    pub static HOLD: crate::stalls::ByProcess = crate::stalls::ByProcess::new();
    pub static WAIT: crate::stalls::ByProcess = crate::stalls::ByProcess::new();

    pub fn read(sectors: u64) {
        READS.fetch_add(1, Relaxed);
        READ_SECTORS.fetch_add(sectors, Relaxed);
    }
    pub fn write(sectors: u64) {
        WRITES.fetch_add(1, Relaxed);
        WRITE_SECTORS.fetch_add(sectors, Relaxed);
    }

    pub fn report() -> alloc::string::String {
        alloc::format!(
            "ext2: disk reads {} ({} KiB), disk writes {} ({} KiB), write passes {}, syncs asked {}\n\
             ext2: volume lock held at most {} ms, waited for at most {} ms\n",
            READS.load(Relaxed),
            READ_SECTORS.load(Relaxed) / 2,
            WRITES.load(Relaxed),
            WRITE_SECTORS.load(Relaxed) / 2,
            PASSES.load(Relaxed),
            SYNCS.load(Relaxed),
            HOLD_MAX_US.load(Relaxed) / 1000,
            WAIT_MAX_US.load(Relaxed) / 1000,
        )
    }
}

/// The checksum of group `g`'s descriptor (CRC-16, reflected 0x8005, over
/// the volume's UUID, the group's number and the descriptor before it).
fn gd_csum(uuid: &[u8], g: u32, desc: &[u8]) -> u16 {
    let mut crc = 0xffffu16;
    for b in uuid.iter().chain(&g.to_le_bytes()).chain(&desc[..BG_CSUM]) {
        crc ^= *b as u16;
        for _ in 0..8 {
            crc = crc >> 1 ^ if crc & 1 != 0 { 0xa001 } else { 0 };
        }
    }
    crc
}

/// Does group `g` begin with a copy of the superblock and descriptors
/// (with `RO_SPARSE`: groups 0, 1 and the powers of 3, 5 and 7)?
fn sparse_super(g: u32) -> bool {
    g <= 1
        || [3u32, 5, 7].iter().any(|&p| {
            let mut x = g;
            while x.is_multiple_of(p) {
                x /= p;
            }
            x == 1
        })
}

fn now() -> u32 {
    crate::time::unix_now().0.max(0) as u32
}

/// An inode as stored (its first 128 bytes).
#[derive(Clone)]
struct Inode {
    raw: [u8; 128],
}

impl Inode {
    fn mode(&self) -> u16 {
        le16(&self.raw, 0)
    }
    fn uid(&self) -> u32 {
        le16(&self.raw, 2) as u32 | (le16(&self.raw, 120) as u32) << 16
    }
    fn set_uid(&mut self, uid: u32) {
        put16(&mut self.raw, 2, uid as u16);
        put16(&mut self.raw, 120, (uid >> 16) as u16);
    }
    fn kind(&self) -> u16 {
        self.mode() & S_IFMT
    }
    fn size(&self) -> u64 {
        let hi = if self.kind() == S_IFREG {
            le32(&self.raw, 108) as u64
        } else {
            0
        };
        le32(&self.raw, 4) as u64 | hi << 32
    }
    fn set_size(&mut self, s: u64) {
        put32(&mut self.raw, 4, s as u32);
        if self.kind() == S_IFREG {
            put32(&mut self.raw, 108, (s >> 32) as u32);
        }
    }
    fn links(&self) -> u16 {
        le16(&self.raw, 26)
    }
    fn set_links(&mut self, n: u16) {
        put16(&mut self.raw, 26, n);
    }
    fn block(&self, i: usize) -> u32 {
        le32(&self.raw, 40 + i * 4)
    }
    fn set_block(&mut self, i: usize, b: u32) {
        put32(&mut self.raw, 40 + i * 4, b);
    }
    fn sectors(&self) -> u32 {
        le32(&self.raw, 28)
    }
    fn add_sectors(&mut self, d: i64) {
        let v = (self.sectors() as i64 + d).max(0) as u32;
        put32(&mut self.raw, 28, v);
    }
    fn flags(&self) -> u32 {
        le32(&self.raw, 32)
    }
    /// A symbolic link whose target sits in the block array.
    fn fast_link(&self) -> bool {
        self.kind() == S_IFLNK && self.sectors() == 0 && self.size() < 60
    }
    fn touch(&mut self) {
        let t = now();
        put32(&mut self.raw, 12, t); // ctime
        put32(&mut self.raw, 16, t); // mtime
    }
}

fn kind_of(mode: u16) -> Kind {
    match mode & S_IFMT {
        S_IFDIR => Kind::Dir,
        S_IFLNK => Kind::Symlink,
        S_IFSOCK => Kind::Socket,
        _ => Kind::File,
    }
}

/// Directory entry type codes (`FILETYPE` feature).
fn dirent_type(mode: u16) -> u8 {
    match mode & S_IFMT {
        S_IFREG => 1,
        S_IFDIR => 2,
        S_IFLNK => 7,
        S_IFSOCK => 6,
        _ => 0,
    }
}

struct Inner {
    dev: Arc<dyn BlockDevice>,
    /// First sector of the volume.
    base: u64,
    bs: usize,
    first_data: u32,
    blocks: u32,
    inodes: u32,
    bpg: u32,
    ipg: u32,
    inode_size: usize,
    groups: u32,
    /// The superblock (1024 bytes) and group descriptors, as on disk.
    sb: Vec<u8>,
    gdt: Vec<u8>,
    read_only: bool,
    /// Read-ahead (Linux `mm/readahead.c`, simplified): the block after
    /// the last one read from the disk, and how many blocks the next read
    /// in order fetches at once (1 until reads come in order; doubles up
    /// to `READ_AHEAD_MAX`).
    ra_next: u32,
    ra_window: u32,
    cache: BTreeMap<u32, Cached>,
    /// The cached blocks by last use, oldest first: (use stamp, block).
    lru: BTreeMap<u64, u32>,
    clock: u64,
    /// Blocks of the cache at most, and changed ones at most.
    cap: usize,
    max_dirty: usize,
    /// Changed blocks in the cache.
    dirty: usize,
    /// The superblock (free counts, times) changed since the last pass.
    sb_dirty: bool,
    /// The superblock on the disk says "not clean" (a pass is under way).
    unclean_on_disk: bool,
    /// Unmounted for good (its disk may be erased): nothing more is
    /// written, and changes still waiting are dropped.
    dead: bool,
    /// Tests: the group new blocks and inodes go to.
    #[cfg(feature = "ktest")]
    aim: Option<u32>,
}

pub struct Ext2 {
    inner: Mutex<Inner>,
}

/// The volume lock, timed: how long callers waited for it and held it
/// (`/proc/sefar-disks`), to find what stalls other programs.
struct Locked<'a> {
    g: crate::sync::MutexGuard<'a, Inner>,
    since: u64,
    at: &'static core::panic::Location<'static>,
}

impl core::ops::Deref for Locked<'_> {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.g
    }
}
impl core::ops::DerefMut for Locked<'_> {
    fn deref_mut(&mut self) -> &mut Inner {
        &mut self.g
    }
}
impl Drop for Locked<'_> {
    fn drop(&mut self) {
        let held = crate::time::now_us().saturating_sub(self.since);
        stats::HOLD_MAX_US.fetch_max(held, core::sync::atomic::Ordering::Relaxed);
        stats::HOLD.note(held, self.at);
    }
}

/// The last user of a volume is gone: write what still waits, or it
/// would be lost (a volume of a retired device has nothing waiting).
impl Drop for Ext2 {
    fn drop(&mut self) {
        if let Err(e) = self.inner.lock().flush() {
            crate::kprintln!("[ext2] writing changes on unmount failed: {:?}", e);
        }
    }
}

impl Ext2 {
    /// The volume lock; the caller's line is kept for /proc/sefar-locks.
    #[track_caller]
    fn lock(&self) -> Locked<'_> {
        let at = core::panic::Location::caller();
        let t = crate::time::now_us();
        let g = self.inner.lock();
        let since = crate::time::now_us();
        let waited = since.saturating_sub(t);
        stats::WAIT_MAX_US.fetch_max(waited, core::sync::atomic::Ordering::Relaxed);
        stats::WAIT.note(waited, at);
        Locked { g, since, at }
    }
}

impl Inner {
    fn read_block(&mut self, b: u32) -> KResult<Vec<u8>> {
        if b == 0 || b >= self.blocks {
            crate::kprintln!("[ext2] block {} is outside the volume: damaged pointer", b);
            return Err(Errno::Io); // a corrupt pointer
        }
        if self.cache.contains_key(&b) {
            self.touch(b);
            return Ok(self.cache[&b].data.clone());
        }
        // Reads in order fetch the blocks after this one too, in one
        // command: on a spinning disk one long read costs little more
        // than one block. Blocks already cached (perhaps changed) end it.
        self.ra_window = if b == self.ra_next {
            (self.ra_window * 2).min(READ_AHEAD_MAX)
        } else {
            1
        };
        let mut n = 1;
        while n < self.ra_window
            && b + n < self.blocks
            && !self.cache.contains_key(&(b + n))
            && (n as usize) < self.cap / 4
        {
            n += 1;
        }
        let spb = (self.bs / SECTOR) as u64;
        let mut all = vec![0u8; self.bs * n as usize];
        self.dev.read(self.base + b as u64 * spb, &mut all)?;
        stats::read(spb * n as u64);
        crate::perf::EXT2_READS.inc();
        crate::perf::EXT2_READ_BLOCKS.add(n as u64);
        self.ra_next = b + n;
        let buf = all[..self.bs].to_vec();
        for k in 1..n {
            let at = k as usize * self.bs;
            self.insert(b + k, all[at..at + self.bs].to_vec(), false)?;
        }
        self.insert(b, buf.clone(), false)?;
        Ok(buf)
    }

    /// Mark `b` as just used.
    fn touch(&mut self, b: u32) {
        self.clock += 1;
        let c = self.cache.get_mut(&b).unwrap();
        self.lru.remove(&c.used);
        c.used = self.clock;
        self.lru.insert(self.clock, b);
    }

    /// Put `b` in the cache (replacing what is there), making room first.
    fn insert(&mut self, b: u32, data: Vec<u8>, dirty: bool) -> KResult<()> {
        if let Some(c) = self.cache.get_mut(&b) {
            c.data = data;
            if dirty && !c.dirty {
                c.dirty = true;
                self.dirty += 1;
            }
            self.touch(b);
            return Ok(());
        }
        if self.cache.len() >= self.cap {
            self.evict()?;
        }
        self.clock += 1;
        self.cache.insert(
            b,
            Cached {
                data,
                dirty,
                used: self.clock,
            },
        );
        self.lru.insert(self.clock, b);
        self.dirty += dirty as usize;
        Ok(())
    }

    /// Drop the least recently used unchanged block (after a write pass
    /// if every block is changed).
    fn evict(&mut self) -> KResult<()> {
        // Changed blocks cannot go yet: they move to the end of the line, so
        // that the next call does not walk past the same ones again.
        let mut victim = None;
        for _ in 0..self.lru.len() {
            let Some(b) = self.lru.values().next().copied() else {
                break;
            };
            if !self.cache[&b].dirty {
                victim = Some(b);
                break;
            }
            self.touch(b);
        }
        let victim = match victim {
            Some(b) => b,
            None => {
                self.flush_some(FLUSH_PIECE)?;
                self.lru
                    .values()
                    .copied()
                    .find(|b| !self.cache[b].dirty)
                    .ok_or(Errno::Io)?
            }
        };
        self.forget(victim);
        Ok(())
    }

    /// Drop `b` from the cache, changed or not (a freed block: what it
    /// held no longer matters).
    fn forget(&mut self, b: u32) {
        if let Some(c) = self.cache.remove(&b) {
            self.lru.remove(&c.used);
            self.dirty -= c.dirty as usize;
        }
    }

    fn write_block(&mut self, b: u32, data: &[u8]) -> KResult<()> {
        if self.read_only {
            return Err(Errno::RoFs);
        }
        if self.dead {
            return Err(Errno::Io);
        }
        if b == 0 || b >= self.blocks || data.len() != self.bs {
            crate::kprintln!("[ext2] write to block {} refused (outside the volume)", b);
            return Err(Errno::Io);
        }
        self.insert(b, data.to_vec(), true)?;
        if self.dirty >= self.max_dirty {
            // Make room with one piece; the flusher writes the rest.
            self.flush_some(FLUSH_PIECE)?;
        }
        Ok(())
    }

    /// The superblock is written at the end of the next pass.
    fn write_sb(&mut self) -> KResult<()> {
        if self.dead {
            return Err(Errno::Io);
        }
        self.sb_dirty = true;
        Ok(())
    }

    fn put_sb(&mut self) -> KResult<()> {
        self.dev.write(self.base + 2, &self.sb)?;
        stats::write(2);
        Ok(())
    }

    /// Write every changed block, then the superblock (under the lock the
    /// whole time: the paths that call this hold it already).
    fn flush(&mut self) -> KResult<()> {
        while !self.flush_some(usize::MAX)? {}
        Ok(())
    }

    /// Write up to `limit` bytes of changed blocks, in block order with
    /// neighbours merged into one command. True once nothing waits (the
    /// superblock is then written, marked clean). While blocks are going
    /// out the superblock on the disk says "not clean", so a crash in the
    /// middle is seen at the next mount. A block stays changed if its
    /// write fails.
    fn flush_some(&mut self, limit: usize) -> KResult<bool> {
        if self.dead || self.read_only || self.dirty == 0 && !self.sb_dirty {
            return Ok(true);
        }
        let take = (limit / self.bs).max(1);
        let changed: Vec<u32> = self
            .cache
            .iter()
            .filter(|(_, c)| c.dirty)
            .map(|(&b, _)| b)
            .take(take)
            .collect();
        if !changed.is_empty() && !self.unclean_on_disk {
            let state = le16(&self.sb, 58);
            put16(&mut self.sb, 58, state & !1);
            self.put_sb()?;
            // On the medium before any block of the pass.
            self.dev.flush()?;
            self.unclean_on_disk = true;
            stats::PASSES.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        }
        let spb = (self.bs / SECTOR) as u64;
        let per_run = (MAX_RUN_BYTES / self.bs).max(1);
        let mut i = 0;
        let mut buf = Vec::with_capacity(per_run.min(changed.len()) * self.bs);
        while i < changed.len() {
            let first = changed[i];
            let mut n = 1;
            while i + n < changed.len() && n < per_run && changed[i + n] == first + n as u32 {
                n += 1;
            }
            buf.clear();
            for b in &changed[i..i + n] {
                buf.extend_from_slice(&self.cache[b].data);
            }
            if let Err(e) = self.dev.write(self.base + first as u64 * spb, &buf) {
                crate::kprintln!(
                    "[ext2] writing blocks {}..{} failed: {:?}",
                    first,
                    first + n as u32,
                    e
                );
                return Err(e);
            }
            stats::write(n as u64 * spb);
            for b in &changed[i..i + n] {
                self.cache.get_mut(b).unwrap().dirty = false;
            }
            self.dirty -= n;
            i += n;
        }
        if self.dirty > 0 {
            return Ok(false);
        }
        // Every block on the medium before the clean mark, and the mark
        // itself, so a power cut right after a pass loses nothing.
        self.dev.flush()?;
        put32(&mut self.sb, 44, now()); // write time
        let state = le16(&self.sb, 58);
        put16(&mut self.sb, 58, state | 1);
        self.put_sb()?;
        self.dev.flush()?;
        self.unclean_on_disk = false;
        self.sb_dirty = false;
        Ok(true)
    }

    fn gdt_block(&self) -> u32 {
        self.first_data + 1
    }

    fn has_super(&self, g: u32) -> bool {
        le32(&self.sb, 100) & RO_SPARSE == 0 || sparse_super(g)
    }

    /// The bitmaps of group `g` while nothing but its own tables is in it.
    fn fresh_maps(&self, g: u32) -> (Vec<u8>, Vec<u8>) {
        let mut map = vec![0u8; self.bs];
        let mut imap = vec![0u8; self.bs];
        let start = self.first_data + g * self.bpg;
        let count = self.bpg.min(self.blocks - start);
        let mut used = |b: u32| {
            if b >= start && b < start + count {
                let i = b - start;
                map[i as usize / 8] |= 1 << (i % 8);
            }
        };
        if self.has_super(g) {
            // The superblock, the descriptors and the blocks kept for more.
            let gdt = (self.groups as usize * 32).div_ceil(self.bs) as u32;
            (start..start + 1 + gdt + le16(&self.sb, 206) as u32).for_each(&mut used);
        }
        used(self.gd(g, 0));
        used(self.gd(g, 4));
        (self.gd(g, 8)..self.gd(g, 8) + self.table_blocks()).for_each(&mut used);
        for i in count as usize..self.bs * 8 {
            map[i / 8] |= 1 << (i % 8);
        }
        for i in self.ipg as usize..self.bs * 8 {
            imap[i / 8] |= 1 << (i % 8);
        }
        (map, imap)
    }

    /// Blocks of one group's inode table.
    fn table_blocks(&self) -> u32 {
        (self.ipg as usize * self.inode_size).div_ceil(self.bs) as u32
    }

    /// Before the first use of group `g`: what formatting left out. It goes
    /// to the disk itself, before the descriptor says it is there; a crash
    /// in between leaves the group as it was, never used.
    fn prepare(&mut self, g: u32) -> KResult<()> {
        let flags = self.gd16(g, BG_FLAGS);
        let unused = (self.gd16(g, BG_UNUSED) as u32).min(self.ipg);
        // Linux may have used a group and not zeroed the rest of its table.
        let half = flags & (INODE_UNINIT | INODE_ZEROED) == 0 && unused != 0;
        if flags & (INODE_UNINIT | BLOCK_UNINIT) == 0 && !half {
            return Ok(());
        }
        if self.read_only {
            return Err(Errno::RoFs);
        }
        if self.dead {
            return Err(Errno::Io);
        }
        let (map, imap) = self.fresh_maps(g);
        let mut parts = Vec::new();
        if flags & BLOCK_UNINIT != 0 {
            parts.push((self.gd(g, 0), map));
        }
        if flags & INODE_UNINIT != 0 {
            parts.push((self.gd(g, 4), imap));
            let table = vec![0u8; self.table_blocks() as usize * self.bs];
            parts.push((self.gd(g, 8), table));
        }
        if half {
            let at = (self.ipg - unused) as usize * self.inode_size;
            let (first, off) = (at / self.bs, at % self.bs);
            // The block with used inodes too: as it is now, then zeros.
            let b = self.gd(g, 8) + first as u32;
            let mut table = self.read_block(b)?;
            table[off..].fill(0);
            self.write_block(b, &table)?;
            table.resize((self.table_blocks() as usize - first) * self.bs, 0);
            parts.push((b, table));
        }
        let spb = (self.bs / SECTOR) as u64;
        for (at, data) in &parts {
            self.dev.write(self.base + *at as u64 * spb, data)?;
            stats::write((data.len() / SECTOR) as u64);
            // Reading ahead may have brought in what was there before.
            for b in 0..(data.len() / self.bs) as u32 {
                self.forget(at + b);
            }
        }
        self.dev.flush()?;
        let flags = flags & !(INODE_UNINIT | BLOCK_UNINIT) | INODE_ZEROED;
        self.set_gd16(g, BG_FLAGS, flags);
        self.set_gd16(g, BG_UNUSED, 0);
        self.write_gdt(g)
    }

    /// Group `g`'s block bitmap (`off` 0) or inode bitmap (4) from the disk.
    fn bitmap(&mut self, g: u32, off: usize) -> KResult<Vec<u8>> {
        let missing = if off == 0 { BLOCK_UNINIT } else { INODE_UNINIT };
        if self.gd16(g, BG_FLAGS) & missing != 0 {
            crate::kprintln!("[ext2] group {} was never used: the volume is damaged", g);
            return Err(Errno::Io);
        }
        self.read_block(self.gd(g, off))
    }

    /// The group an allocation starts looking in (tests aim it).
    fn first_group(&self, near: u32) -> u32 {
        #[cfg(feature = "ktest")]
        if let Some(g) = self.aim {
            return g;
        }
        near
    }

    fn write_gdt(&mut self, group: u32) -> KResult<()> {
        if le32(&self.sb, 100) & RO_GDT_CSUM != 0 {
            let d = group as usize * 32;
            let c = gd_csum(&self.sb[104..120], group, &self.gdt[d..d + 32]);
            self.set_gd16(group, BG_CSUM, c);
        }
        // Only the block holding this group's descriptor.
        let per = (self.bs / 32) as u32;
        let i = group / per;
        let start = (i as usize) * self.bs;
        let mut blk = vec![0u8; self.bs];
        let end = (start + self.bs).min(self.gdt.len());
        blk[..end - start].copy_from_slice(&self.gdt[start..end]);
        self.write_block(self.gdt_block() + i, &blk)
    }

    fn gd(&self, g: u32, off: usize) -> u32 {
        le32(&self.gdt, g as usize * 32 + off)
    }
    fn gd16(&self, g: u32, off: usize) -> u16 {
        le16(&self.gdt, g as usize * 32 + off)
    }
    fn set_gd16(&mut self, g: u32, off: usize, v: u16) {
        put16(&mut self.gdt, g as usize * 32 + off, v);
    }

    // ---- Inodes ----

    fn inode_place(&self, ino: u32) -> KResult<(u32, usize)> {
        if ino == 0 || ino > self.inodes {
            return Err(Errno::Io);
        }
        let g = (ino - 1) / self.ipg;
        if self.gd16(g, BG_FLAGS) & INODE_UNINIT != 0 {
            crate::kprintln!("[ext2] inode {} was never made: the volume is damaged", ino);
            return Err(Errno::Io);
        }
        let idx = ((ino - 1) % self.ipg) as usize;
        let table = self.gd(g, 8);
        let byte = idx * self.inode_size;
        Ok((table + (byte / self.bs) as u32, byte % self.bs))
    }

    fn inode(&mut self, ino: u32) -> KResult<Inode> {
        let (b, off) = self.inode_place(ino)?;
        let blk = self.read_block(b)?;
        let mut raw = [0u8; 128];
        raw.copy_from_slice(&blk[off..off + 128]);
        Ok(Inode { raw })
    }

    fn put_inode(&mut self, ino: u32, n: &Inode) -> KResult<()> {
        // Every change of a file passes here: cached pages of it go.
        crate::memory::pagecache::invalidate(ino as u64);
        let (b, off) = self.inode_place(ino)?;
        let mut blk = self.read_block(b)?;
        blk[off..off + 128].copy_from_slice(&n.raw);
        self.write_block(b, &blk)
    }

    // ---- Allocation ----

    /// A free block, near `goal` when possible; marked used and zeroed.
    fn alloc_block(&mut self, goal: u32) -> KResult<u32> {
        if le32(&self.sb, 12) == 0 {
            return Err(Errno::NoSpc);
        }
        let near = goal.saturating_sub(self.first_data) / self.bpg;
        let start = self.first_group(near);
        for k in 0..self.groups {
            let g = (start + k) % self.groups;
            if self.gd16(g, 12) == 0 {
                continue;
            }
            self.prepare(g)?;
            let bm = self.gd(g, 0);
            let mut map = self.read_block(bm)?;
            let count = self.bpg.min(self.blocks - self.first_data - g * self.bpg);
            // From the goal on (where the file's last block is), then from
            // the group's start; full bytes are passed over.
            let from = if g == near {
                goal.saturating_sub(self.first_data) % self.bpg
            } else {
                0
            };
            let free = |from: u32, to: u32| {
                let mut i = from;
                while i < to {
                    let byte = map[i as usize / 8];
                    if i % 8 == 0 && byte == 0xff {
                        i += 8;
                    } else if byte & (1 << (i % 8)) == 0 {
                        return Some(i);
                    } else {
                        i += 1;
                    }
                }
                None
            };
            if let Some(i) = free(from, count).or_else(|| free(0, from.min(count))) {
                map[i as usize / 8] |= 1 << (i % 8);
                let b = self.first_data + g * self.bpg + i;
                self.write_block(b, &vec![0u8; self.bs])?;
                self.write_block(bm, &map)?;
                let f = self.gd16(g, 12) - 1;
                self.set_gd16(g, 12, f);
                self.write_gdt(g)?;
                let v = le32(&self.sb, 12) - 1;
                put32(&mut self.sb, 12, v);
                self.write_sb()?;
                return Ok(b);
            }
        }
        Err(Errno::NoSpc)
    }

    fn free_block(&mut self, b: u32) -> KResult<()> {
        if b < self.first_data || b >= self.blocks {
            return Err(Errno::Io);
        }
        let g = (b - self.first_data) / self.bpg;
        let i = (b - self.first_data) % self.bpg;
        let bm = self.gd(g, 0);
        let mut map = self.bitmap(g, 0)?;
        if map[i as usize / 8] & (1 << (i % 8)) == 0 {
            crate::kprintln!(
                "[ext2] freeing block {}, already free: the volume is damaged",
                b
            );
            return Err(Errno::Io); // already free: the volume is damaged
        }
        map[i as usize / 8] &= !(1 << (i % 8));
        self.write_block(bm, &map)?;
        let f = self.gd16(g, 12) + 1;
        self.set_gd16(g, 12, f);
        self.write_gdt(g)?;
        let v = le32(&self.sb, 12) + 1;
        put32(&mut self.sb, 12, v);
        self.forget(b);
        self.write_sb()
    }

    fn alloc_inode(&mut self, dir: bool, near: u32) -> KResult<u32> {
        if le32(&self.sb, 16) == 0 {
            return Err(Errno::NoSpc);
        }
        let first = if le32(&self.sb, 76) >= 1 {
            le32(&self.sb, 84)
        } else {
            11
        };
        let start = self.first_group((near.max(1) - 1) / self.ipg);
        for k in 0..self.groups {
            let g = (start + k) % self.groups;
            if self.gd16(g, 14) == 0 {
                continue;
            }
            self.prepare(g)?;
            let bm = self.gd(g, 4);
            let mut map = self.read_block(bm)?;
            let found = (0..self.ipg).find(|&i| {
                g * self.ipg + i + 1 >= first && map[i as usize / 8] & (1 << (i % 8)) == 0
            });
            if let Some(i) = found {
                map[i as usize / 8] |= 1 << (i % 8);
                self.write_block(bm, &map)?;
                let f = self.gd16(g, 14) - 1;
                self.set_gd16(g, 14, f);
                if dir {
                    let d = self.gd16(g, 16) + 1;
                    self.set_gd16(g, 16, d);
                }
                self.write_gdt(g)?;
                let v = le32(&self.sb, 16) - 1;
                put32(&mut self.sb, 16, v);
                self.write_sb()?;
                return Ok(g * self.ipg + i + 1);
            }
        }
        Err(Errno::NoSpc)
    }

    fn free_inode(&mut self, ino: u32, dir: bool) -> KResult<()> {
        crate::memory::pagecache::invalidate(ino as u64);
        let g = (ino - 1) / self.ipg;
        let i = (ino - 1) % self.ipg;
        let bm = self.gd(g, 4);
        let mut map = self.bitmap(g, 4)?;
        map[i as usize / 8] &= !(1 << (i % 8));
        self.write_block(bm, &map)?;
        let f = self.gd16(g, 14) + 1;
        self.set_gd16(g, 14, f);
        if dir {
            let d = self.gd16(g, 16).saturating_sub(1);
            self.set_gd16(g, 16, d);
        }
        self.write_gdt(g)?;
        let v = le32(&self.sb, 16) + 1;
        put32(&mut self.sb, 16, v);
        self.write_sb()
    }

    // ---- Block maps ----

    fn ptrs(&self) -> u32 {
        (self.bs / 4) as u32
    }

    /// The disk block holding block `n` of the file (0 = a hole). With
    /// `alloc`, missing blocks (and the pointer blocks on the way) are
    /// allocated, and `node` (to be stored by the caller) is updated.
    fn bmap(&mut self, ino: u32, node: &mut Inode, n: u32, alloc: bool) -> KResult<u32> {
        let p = self.ptrs();
        // Path: index in the inode's array, then in each pointer block.
        let (slot, path): (usize, Vec<u32>) = if n < 12 {
            (n as usize, Vec::new())
        } else if n - 12 < p {
            (12, vec![n - 12])
        } else if n - 12 - p < p * p {
            let m = n - 12 - p;
            (13, vec![m / p, m % p])
        } else {
            let m = n - 12 - p - p * p;
            if m / (p * p) >= p {
                return Err(Errno::TooBig);
            }
            (14, vec![m / (p * p), (m / p) % p, m % p])
        };
        let goal = node.block(0).max(self.gd((ino - 1) / self.ipg, 8));
        let spb = (self.bs / 512) as i64;
        let mut cur = node.block(slot);
        if cur == 0 {
            if !alloc {
                return Ok(0);
            }
            cur = self.alloc_block(goal)?;
            node.set_block(slot, cur);
            node.add_sectors(spb);
        }
        for idx in path {
            let mut blk = self.read_block(cur)?;
            let mut next = le32(&blk, idx as usize * 4);
            if next == 0 {
                if !alloc {
                    return Ok(0);
                }
                next = self.alloc_block(cur)?;
                put32(&mut blk, idx as usize * 4, next);
                self.write_block(cur, &blk)?;
                node.add_sectors(spb);
            }
            cur = next;
        }
        Ok(cur)
    }

    /// Free every block of the file from block `from` on.
    fn free_from(&mut self, node: &mut Inode, from: u32) -> KResult<()> {
        let p = self.ptrs();
        let spb = (self.bs / 512) as i64;
        for i in (from as usize)..12 {
            let b = node.block(i);
            if b != 0 {
                self.free_block(b)?;
                node.set_block(i, 0);
                node.add_sectors(-spb);
            }
        }
        // Indirect levels: (slot, depth, first file block it covers).
        let levels = [
            (12usize, 1u32, 12u32),
            (13, 2, 12 + p),
            (14, 3, 12 + p + p * p),
        ];
        for (slot, depth, first) in levels {
            let b = node.block(slot);
            if b == 0 {
                continue;
            }
            let keep_from = from.saturating_sub(first);
            if self.free_tree(b, depth, keep_from, node)? {
                node.set_block(slot, 0);
            }
        }
        Ok(())
    }

    /// Free the part of the pointer tree at `b` (of `depth`) covering file
    /// blocks `keep_from..` (relative); true if `b` itself was freed.
    fn free_tree(&mut self, b: u32, depth: u32, keep_from: u32, node: &mut Inode) -> KResult<bool> {
        let p = self.ptrs();
        let span = p.pow(depth - 1); // file blocks under each pointer
        let spb = (self.bs / 512) as i64;
        let mut blk = self.read_block(b)?;
        let mut changed = false;
        for i in 0..p {
            let child = le32(&blk, i as usize * 4);
            if child == 0 {
                continue;
            }
            let lo = i * span;
            if lo + span <= keep_from {
                continue; // all of it stays
            }
            let freed = if depth == 1 {
                self.free_block(child)?;
                node.add_sectors(-spb);
                true
            } else {
                self.free_tree(child, depth - 1, keep_from.saturating_sub(lo), node)?
            };
            if freed {
                put32(&mut blk, i as usize * 4, 0);
                changed = true;
            }
        }
        if blk.iter().all(|&x| x == 0) {
            self.free_block(b)?;
            node.add_sectors(-spb);
            return Ok(true);
        }
        if changed {
            self.write_block(b, &blk)?;
        }
        Ok(false)
    }

    // ---- File contents ----

    fn read_at(&mut self, ino: u32, node: &mut Inode, pos: u64, buf: &mut [u8]) -> KResult<usize> {
        let size = node.size();
        let n = buf.len().min(size.saturating_sub(pos) as usize);
        let mut done = 0;
        while done < n {
            let at = pos + done as u64;
            let bn = (at / self.bs as u64) as u32;
            let off = (at % self.bs as u64) as usize;
            let take = (self.bs - off).min(n - done);
            let b = self.bmap(ino, node, bn, false)?;
            if b == 0 {
                buf[done..done + take].fill(0);
            } else {
                let blk = self.read_block(b)?;
                buf[done..done + take].copy_from_slice(&blk[off..off + take]);
            }
            done += take;
        }
        Ok(n)
    }

    fn write_at(&mut self, ino: u32, node: &mut Inode, pos: u64, data: &[u8]) -> KResult<usize> {
        let mut done = 0;
        let mut result = Ok(());
        while done < data.len() {
            let at = pos + done as u64;
            let bn = u32::try_from(at / self.bs as u64).map_err(|_| Errno::TooBig)?;
            let off = (at % self.bs as u64) as usize;
            let take = (self.bs - off).min(data.len() - done);
            let b = match self.bmap(ino, node, bn, true) {
                Ok(b) => b,
                Err(e) => {
                    result = Err(e);
                    break;
                }
            };
            let mut blk = if take == self.bs {
                vec![0u8; self.bs]
            } else {
                self.read_block(b)?
            };
            blk[off..off + take].copy_from_slice(&data[done..done + take]);
            self.write_block(b, &blk)?;
            done += take;
        }
        if pos + done as u64 > node.size() {
            node.set_size(pos + done as u64);
        }
        node.touch();
        self.put_inode(ino, node)?;
        match result {
            Err(e) if done == 0 => Err(e),
            _ => Ok(done),
        }
    }

    fn truncate(&mut self, ino: u32, len: u64) -> KResult<()> {
        let mut node = self.inode(ino)?;
        if node.kind() != S_IFREG {
            return Err(Errno::Inval);
        }
        let old = node.size();
        if len < old {
            let keep = len.div_ceil(self.bs as u64) as u32;
            // Zero the tail of the last kept block (it may grow again).
            if !len.is_multiple_of(self.bs as u64) {
                let b = self.bmap(ino, &mut node, keep - 1, false)?;
                if b != 0 {
                    let mut blk = self.read_block(b)?;
                    blk[(len % self.bs as u64) as usize..].fill(0);
                    self.write_block(b, &blk)?;
                }
            }
            node.set_size(len);
            node.touch();
            self.put_inode(ino, &node)?;
            self.free_from(&mut node, keep)?;
        } else {
            node.set_size(len); // the rest is a hole, read as zeros
            node.touch();
        }
        self.put_inode(ino, &node)
    }

    // ---- Directories ----

    /// Every entry of directory `ino`: (name, inode, its block, offset).
    fn entries(&mut self, ino: u32) -> KResult<Vec<(String, u32, u32, usize)>> {
        let mut node = self.inode(ino)?;
        if node.kind() != S_IFDIR {
            return Err(Errno::NotDir);
        }
        let nblocks = node.size().div_ceil(self.bs as u64) as u32;
        let mut out = Vec::new();
        for bn in 0..nblocks {
            let b = self.bmap(ino, &mut node, bn, false)?;
            if b == 0 {
                continue;
            }
            let blk = self.read_block(b)?;
            let mut off = 0;
            while off + 8 <= self.bs {
                let rec = le16(&blk, off + 4) as usize;
                let len = blk[off + 6] as usize;
                if rec < 8 || off + rec > self.bs || 8 + len > rec {
                    return Err(Errno::Io); // damaged directory
                }
                let child = le32(&blk, off);
                if child != 0 {
                    let name = String::from_utf8_lossy(&blk[off + 8..off + 8 + len]).into_owned();
                    out.push((name, child, b, off));
                }
                off += rec;
            }
        }
        Ok(out)
    }

    fn find(&mut self, dir: u32, name: &str) -> KResult<u32> {
        self.entries(dir)?
            .into_iter()
            .find(|e| e.0 == name)
            .map(|e| e.1)
            .ok_or(Errno::NoEnt)
    }

    /// Walk `path` from the root (links are not followed here: paths come
    /// resolved by the caller, and a link on the way is `ELOOP`).
    fn walk(&mut self, path: &[&str]) -> KResult<u32> {
        let mut ino = ROOT;
        for c in path {
            let n = self.inode(ino)?;
            match n.kind() {
                S_IFDIR => {}
                S_IFLNK => return Err(Errno::Loop),
                _ => return Err(Errno::NotDir),
            }
            ino = self.find(ino, c)?;
        }
        Ok(ino)
    }

    fn parent(&mut self, path: &[&str]) -> KResult<(u32, String)> {
        let (last, dirs) = path.split_last().ok_or(Errno::Exist)?;
        if last.len() > MAX_NAME || last.is_empty() || last.contains('/') {
            return Err(Errno::NameTooLong);
        }
        let d = self.walk(dirs)?;
        if self.inode(d)?.kind() != S_IFDIR {
            return Err(Errno::NotDir);
        }
        Ok((d, String::from(*last)))
    }

    /// Drop the hash index flag of a directory about to change.
    fn unindex(&mut self, dir: u32, node: &mut Inode) -> KResult<()> {
        if node.flags() & INDEX_FL != 0 {
            let v = node.flags() & !INDEX_FL;
            put32(&mut node.raw, 32, v);
            self.put_inode(dir, node)?;
        }
        Ok(())
    }

    fn add_entry(&mut self, dir: u32, name: &str, child: u32, mode: u16) -> KResult<()> {
        let mut node = self.inode(dir)?;
        self.unindex(dir, &mut node)?;
        let need = (8 + name.len() + 3) & !3;
        let write = |blk: &mut [u8], off: usize, rec: usize| {
            put32(blk, off, child);
            put16(blk, off + 4, rec as u16);
            blk[off + 6] = name.len() as u8;
            blk[off + 7] = dirent_type(mode);
            blk[off + 8..off + 8 + name.len()].copy_from_slice(name.as_bytes());
        };
        let nblocks = node.size().div_ceil(self.bs as u64) as u32;
        for bn in 0..nblocks {
            let b = self.bmap(dir, &mut node, bn, false)?;
            if b == 0 {
                continue;
            }
            let mut blk = self.read_block(b)?;
            let mut off = 0;
            while off + 8 <= self.bs {
                let rec = le16(&blk, off + 4) as usize;
                if rec < 8 || off + rec > self.bs {
                    return Err(Errno::Io);
                }
                let used = if le32(&blk, off) == 0 {
                    0
                } else {
                    (8 + blk[off + 6] as usize + 3) & !3
                };
                if rec - used >= need {
                    if used == 0 {
                        write(&mut blk, off, rec);
                    } else {
                        put16(&mut blk, off + 4, used as u16);
                        write(&mut blk, off + used, rec - used);
                    }
                    self.write_block(b, &blk)?;
                    node.touch();
                    return self.put_inode(dir, &node);
                }
                off += rec;
            }
        }
        // A new block at the end.
        let b = self.bmap(dir, &mut node, nblocks, true)?;
        let mut blk = vec![0u8; self.bs];
        write(&mut blk, 0, self.bs);
        self.write_block(b, &blk)?;
        node.set_size((nblocks as u64 + 1) * self.bs as u64);
        node.touch();
        self.put_inode(dir, &node)
    }

    fn remove_entry(&mut self, dir: u32, name: &str) -> KResult<u32> {
        let mut node = self.inode(dir)?;
        self.unindex(dir, &mut node)?;
        let (_, child, b, off) = self
            .entries(dir)?
            .into_iter()
            .find(|e| e.0 == name)
            .ok_or(Errno::NoEnt)?;
        let mut blk = self.read_block(b)?;
        // Merge into the entry before it in the block, or clear it.
        let mut prev = None;
        let mut o = 0;
        while o < off {
            prev = Some(o);
            o += le16(&blk, o + 4) as usize;
        }
        let rec = le16(&blk, off + 4);
        match prev {
            Some(p) => {
                let r = le16(&blk, p + 4) + rec;
                put16(&mut blk, p + 4, r);
            }
            None => put32(&mut blk, off, 0),
        }
        self.write_block(b, &blk)?;
        node.touch();
        self.put_inode(dir, &node)?;
        Ok(child)
    }

    fn set_dotdot(&mut self, dir: u32, parent: u32) -> KResult<()> {
        let mut node = self.inode(dir)?;
        let b = self.bmap(dir, &mut node, 0, false)?;
        let mut blk = self.read_block(b)?;
        let off = le16(&blk, 4) as usize; // after "."
        put32(&mut blk, off, parent);
        self.write_block(b, &blk)
    }

    fn adjust_links(&mut self, ino: u32, d: i32) -> KResult<()> {
        let mut n = self.inode(ino)?;
        n.set_links((n.links() as i32 + d).max(0) as u16);
        put32(&mut n.raw, 12, now());
        self.put_inode(ino, &n)
    }

    // ---- Creating and removing ----

    fn new_inode(&mut self, parent: u32, mode: u16) -> KResult<(u32, Inode)> {
        let ino = self.alloc_inode(mode & S_IFMT == S_IFDIR, parent)?;
        let mut n = Inode { raw: [0u8; 128] };
        put16(&mut n.raw, 0, mode);
        let t = now();
        for o in [8, 12, 16] {
            put32(&mut n.raw, o, t);
        }
        n.set_links(1);
        if self.inode_size > 128 {
            // Clear the extra space too (no extra fields used).
            let (b, off) = self.inode_place(ino)?;
            let mut blk = self.read_block(b)?;
            blk[off..off + self.inode_size].fill(0);
            self.write_block(b, &blk)?;
        }
        self.put_inode(ino, &n)?;
        Ok((ino, n))
    }

    fn create(&mut self, path: &[&str], mode: u16) -> KResult<u32> {
        let (dir, name) = self.parent(path)?;
        if self.find(dir, &name).is_ok() {
            return Err(Errno::Exist);
        }
        let (ino, mut n) = self.new_inode(dir, mode)?;
        if mode & S_IFMT == S_IFDIR {
            let b = match self.bmap(ino, &mut n, 0, true) {
                Ok(b) => b,
                Err(e) => {
                    self.free_inode(ino, true)?;
                    return Err(e);
                }
            };
            let mut blk = vec![0u8; self.bs];
            put32(&mut blk, 0, ino);
            put16(&mut blk, 4, 12);
            blk[6] = 1;
            blk[7] = 2;
            blk[8] = b'.';
            put32(&mut blk, 12, dir);
            put16(&mut blk, 16, (self.bs - 12) as u16);
            blk[18] = 2;
            blk[19] = 2;
            blk[20..22].copy_from_slice(b"..");
            self.write_block(b, &blk)?;
            n.set_size(self.bs as u64);
            n.set_links(2);
            self.put_inode(ino, &n)?;
        }
        if let Err(e) = self.add_entry(dir, &name, ino, mode) {
            self.release(ino)?;
            return Err(e);
        }
        if mode & S_IFMT == S_IFDIR {
            self.adjust_links(dir, 1)?;
        }
        Ok(ino)
    }

    /// Free an inode and its blocks (no names left).
    fn release(&mut self, ino: u32) -> KResult<()> {
        let mut n = self.inode(ino)?;
        let dir = n.kind() == S_IFDIR;
        if !n.fast_link() {
            self.free_from(&mut n, 0)?;
        }
        n.set_links(0);
        n.set_size(0);
        put32(&mut n.raw, 20, now()); // dtime
        self.put_inode(ino, &n)?;
        self.free_inode(ino, dir)
    }

    fn is_empty_dir(&mut self, ino: u32) -> KResult<bool> {
        Ok(self.entries(ino)?.iter().all(|e| e.0 == "." || e.0 == ".."))
    }

    fn remove(&mut self, path: &[&str]) -> KResult<()> {
        let (dir, name) = self.parent(path)?;
        let ino = self.find(dir, &name)?;
        let n = self.inode(ino)?;
        if n.kind() == S_IFDIR {
            if !self.is_empty_dir(ino)? {
                return Err(Errno::NotEmpty);
            }
            self.remove_entry(dir, &name)?;
            self.adjust_links(dir, -1)?;
            return self.release(ino);
        }
        self.remove_entry(dir, &name)?;
        if n.links() <= 1 {
            // Open handles keep reading what they had cached only; the
            // blocks go now (no orphan list yet).
            self.release(ino)
        } else {
            self.adjust_links(ino, -1)
        }
    }

    fn rename(&mut self, from: &[&str], to: &[&str]) -> KResult<()> {
        let (fdir, fname) = self.parent(from)?;
        let (tdir, tname) = self.parent(to)?;
        let ino = self.find(fdir, &fname)?;
        let node = self.inode(ino)?;
        let is_dir = node.kind() == S_IFDIR;
        if is_dir && to.len() > from.len() && to[..from.len()] == from[..] {
            return Err(Errno::Inval); // into itself
        }
        if let Ok(old) = self.find(tdir, &tname) {
            if old == ino {
                return Ok(());
            }
            let o = self.inode(old)?;
            match (o.kind() == S_IFDIR, is_dir) {
                (true, false) => return Err(Errno::IsDir),
                (false, true) => return Err(Errno::NotDir),
                _ => {}
            }
            self.remove(to)?;
        }
        self.add_entry(tdir, &tname, ino, node.mode())?;
        self.remove_entry(fdir, &fname)?;
        if is_dir && fdir != tdir {
            self.set_dotdot(ino, tdir)?;
            self.adjust_links(fdir, -1)?;
            self.adjust_links(tdir, 1)?;
        }
        Ok(())
    }

    fn symlink(&mut self, target: &str, path: &[&str]) -> KResult<()> {
        let (dir, name) = self.parent(path)?;
        if self.find(dir, &name).is_ok() {
            return Err(Errno::Exist);
        }
        let (ino, mut n) = self.new_inode(dir, S_IFLNK | 0o777)?;
        let t = target.as_bytes();
        if t.len() < 60 {
            n.raw[40..40 + t.len()].copy_from_slice(t);
            n.set_size(t.len() as u64);
            self.put_inode(ino, &n)?;
        } else if let Err(e) = self.write_at(ino, &mut n, 0, t) {
            self.release(ino)?;
            return Err(e);
        }
        if let Err(e) = self.add_entry(dir, &name, ino, S_IFLNK) {
            self.release(ino)?;
            return Err(e);
        }
        Ok(())
    }

    fn readlink(&mut self, path: &[&str]) -> KResult<String> {
        let ino = self.walk_last(path)?;
        let mut n = self.inode(ino)?;
        if n.kind() != S_IFLNK {
            return Err(Errno::Inval);
        }
        let len = n.size() as usize;
        if len > super::MAX_PATH {
            return Err(Errno::Io);
        }
        let bytes = if n.fast_link() {
            n.raw[40..40 + len].to_vec()
        } else {
            let mut b = vec![0u8; len];
            self.read_at(ino, &mut n, 0, &mut b)?;
            b
        };
        String::from_utf8(bytes).map_err(|_| Errno::Inval)
    }

    /// Like `walk`, but the last component may be a link (returned as is).
    fn walk_last(&mut self, path: &[&str]) -> KResult<u32> {
        match path.split_last() {
            None => Ok(ROOT),
            Some((last, dirs)) => {
                let d = self.walk(dirs)?;
                if self.inode(d)?.kind() != S_IFDIR {
                    return Err(Errno::NotDir);
                }
                self.find(d, last)
            }
        }
    }

    fn link(&mut self, old: &[&str], new: &[&str]) -> KResult<()> {
        let ino = self.walk_last(old)?;
        let n = self.inode(ino)?;
        if n.kind() == S_IFDIR {
            return Err(Errno::Perm);
        }
        if n.links() >= 65000 {
            return Err(Errno::Inval);
        }
        let (dir, name) = self.parent(new)?;
        if self.find(dir, &name).is_ok() {
            return Err(Errno::Exist);
        }
        self.add_entry(dir, &name, ino, n.mode())?;
        self.adjust_links(ino, 1)
    }
}

impl Ext2 {
    /// Mount the ext2 volume starting at sector `base` of `dev`.
    pub fn mount_at(dev: Arc<dyn BlockDevice>, base: u64) -> KResult<Arc<Ext2>> {
        let mut sb = vec![0u8; 1024];
        dev.read(base + 2, &mut sb)?;
        if le16(&sb, 56) != MAGIC {
            return Err(Errno::Inval);
        }
        let log = le32(&sb, 24);
        if log > 2 {
            return Err(Errno::Inval);
        }
        let bs = 1024usize << log;
        let inodes = le32(&sb, 0);
        let blocks = le32(&sb, 4);
        let first_data = le32(&sb, 20);
        let bpg = le32(&sb, 32);
        let ipg = le32(&sb, 40);
        let rev = le32(&sb, 76);
        let inode_size = if rev >= 1 {
            le16(&sb, 88) as usize
        } else {
            128
        };
        let (incompat, ro_compat) = if rev >= 1 {
            (le32(&sb, 96), le32(&sb, 100))
        } else {
            (0, 0)
        };
        if bpg == 0
            || ipg == 0
            || bpg > bs as u32 * 8
            || ipg > bs as u32 * 8
            || inode_size < 128
            || !inode_size.is_power_of_two()
            || inode_size > bs
            || blocks <= first_data
            || first_data != (bs == 1024) as u32
            || (blocks as u64) * (bs / SECTOR) as u64 > dev.sectors().saturating_sub(base)
        {
            return Err(Errno::Inval);
        }
        if incompat & !INCOMPAT_FILETYPE != 0 {
            crate::kprintln!("[ext2] features {:#x} not supported: not mounted", incompat);
            return Err(Errno::Inval);
        }
        let groups = (blocks - first_data).div_ceil(bpg);
        if groups as u64 * ipg as u64 != inodes as u64 {
            return Err(Errno::Inval);
        }
        let gdt_blocks = (groups as usize * 32).div_ceil(bs);
        // The primary table follows the superblock in the first group.
        // Budget table storage independently of the declared volume size.
        if gdt_blocks >= bpg as usize
            || gdt_blocks >= (blocks - first_data) as usize
            || gdt_blocks * bs > 16 * 1024 * 1024
        {
            return Err(Errno::Inval);
        }
        let mut gdt = Vec::new();
        gdt.try_reserve_exact(gdt_blocks * bs)
            .map_err(|_| Errno::NoMem)?;
        gdt.resize(gdt_blocks * bs, 0);
        let spb = (bs / SECTOR) as u64;
        dev.read(base + (first_data as u64 + 1) * spb, &mut gdt)?;
        for g in 0..groups as usize {
            for off in [0, 4, 8] {
                let b = le32(&gdt, g * 32 + off);
                if b < first_data || b >= blocks {
                    return Err(Errno::Inval);
                }
            }
        }
        // Not cleanly unmounted, or features that only add checks we do
        // not keep: read-only.
        let clean = le16(&sb, 58) & 1 != 0;
        let mut read_only =
            dev.read_only() || ro_compat & !(RO_SPARSE | RO_LARGE_FILE | RO_GDT_CSUM) != 0;
        if ro_compat & RO_GDT_CSUM != 0 {
            for g in 0..groups {
                let d = &gdt[g as usize * 32..][..32];
                if le16(d, BG_CSUM) != gd_csum(&sb[104..120], g, d) {
                    crate::kprintln!("[ext2] descriptor of group {} is damaged: read-only", g);
                    read_only = true;
                    break;
                }
            }
        } else {
            // Without the feature these bytes mean nothing.
            for g in 0..groups as usize {
                put16(&mut gdt, g * 32 + BG_FLAGS, 0);
                put16(&mut gdt, g * 32 + BG_UNUSED, 0);
            }
        }
        if !clean {
            crate::kprintln!("[ext2] volume was not cleanly unmounted; mounting anyway");
        }
        let fs = Ext2 {
            inner: Mutex::new(Inner {
                dev,
                base,
                bs,
                first_data,
                blocks,
                inodes,
                bpg,
                ipg,
                inode_size,
                groups,
                sb,
                gdt,
                read_only,
                cache: BTreeMap::new(),
                lru: BTreeMap::new(),
                clock: 0,
                ra_next: 0,
                ra_window: 1,
                cap: (cache_bytes() / bs).max(16),
                max_dirty: (dirty_bytes() / bs).max(8),
                dirty: 0,
                sb_dirty: false,
                unclean_on_disk: false,
                dead: false,
                #[cfg(feature = "ktest")]
                aim: None,
            }),
        };
        {
            let mut i = fs.lock();
            if i.inode(ROOT)?.kind() != S_IFDIR {
                return Err(Errno::Inval);
            }
            crate::kprintln!(
                "[ext2] {} blocks of {} bytes, {} inodes, {} free blocks{}",
                blocks,
                bs,
                inodes,
                le32(&i.sb, 12),
                if read_only { ", read-only" } else { "" }
            );
            if !read_only {
                let c = le16(&i.sb, 52); // mount count
                put16(&mut i.sb, 52, c.wrapping_add(1));
                put32(&mut i.sb, 44, now());
                i.write_sb()?;
            }
        }
        Ok(Arc::new(fs))
    }

    /// The volume label.
    #[cfg_attr(not(feature = "ktest"), allow(dead_code))] // tests now; the installer next
    pub fn label(&self) -> String {
        let i = self.lock();
        let l = &i.sb[120..136];
        let end = l.iter().position(|&c| c == 0).unwrap_or(16);
        String::from_utf8_lossy(&l[..end]).into_owned()
    }

    /// Free blocks and inodes.
    #[cfg_attr(not(feature = "ktest"), allow(dead_code))] // tests now; the installer next
    pub fn free(&self) -> (u32, u32) {
        let i = self.lock();
        (le32(&i.sb, 12), le32(&i.sb, 16))
    }
}

impl FileSystem for Arc<Ext2> {
    fn space(&self) -> Option<(u64, u64, u64)> {
        let i = self.lock();
        let at = |o| u64::from(le32(&i.sb, o));
        Some((1024 << at(24), at(4), at(12)))
    }
    fn stat(&self, path: &[&str]) -> KResult<(Kind, u64)> {
        let mut i = self.lock();
        let ino = i.walk_last(path)?;
        let n = i.inode(ino)?;
        Ok((kind_of(n.mode()), n.size()))
    }

    fn readdir(&self, path: &[&str]) -> KResult<Vec<(String, Kind)>> {
        let mut i = self.lock();
        let ino = i.walk(path)?;
        let entries = i.entries(ino)?;
        let mut out = Vec::new();
        for (name, child, _, _) in entries {
            if name == "." || name == ".." {
                continue;
            }
            let k = kind_of(i.inode(child)?.mode());
            out.push((name, k));
        }
        Ok(out)
    }

    fn open(&self, path: &[&str], fl: u64) -> KResult<FileRef> {
        let write = fl & flags::WRITE != 0;
        let mut i = self.lock();
        if write && i.read_only {
            return Err(Errno::RoFs);
        }
        let ino = match i.walk_last(path) {
            Ok(ino) => ino,
            Err(Errno::NoEnt) if fl & flags::CREATE != 0 => i.create(path, S_IFREG | 0o644)?,
            Err(e) => return Err(e),
        };
        let n = i.inode(ino)?;
        match n.kind() {
            S_IFDIR if write => return Err(Errno::IsDir),
            S_IFLNK => return Err(Errno::Loop),
            S_IFSOCK => return Err(Errno::NxIo),
            _ => {}
        }
        if write && fl & flags::TRUNCATE != 0 && n.kind() == S_IFREG {
            i.truncate(ino, 0)?;
        }
        drop(i);
        Ok(Arc::new(ExtFile {
            fs: self.clone(),
            ino,
            dir: n.kind() == S_IFDIR,
            pos: Mutex::new(0),
            readable: fl & flags::READ != 0,
            writable: write,
            append: fl & flags::APPEND != 0,
        }))
    }

    fn mkdir(&self, path: &[&str]) -> KResult<()> {
        let mut i = self.lock();
        if i.read_only {
            return Err(Errno::RoFs);
        }
        i.create(path, S_IFDIR | 0o755).map(|_| ())
    }

    fn unlink(&self, path: &[&str]) -> KResult<()> {
        let mut i = self.lock();
        if i.read_only {
            return Err(Errno::RoFs);
        }
        i.remove(path)
    }

    fn ino(&self, path: &[&str]) -> KResult<u64> {
        self.lock().walk_last(path).map(|n| n as u64)
    }

    fn dev(&self) -> u64 {
        0x2000 | (Arc::as_ptr(self) as u64 >> 4)
    }

    fn readlink(&self, path: &[&str]) -> KResult<String> {
        self.lock().readlink(path)
    }

    fn symlink(&self, target: &str, path: &[&str]) -> KResult<()> {
        let mut i = self.lock();
        if i.read_only {
            return Err(Errno::RoFs);
        }
        i.symlink(target, path)
    }

    fn link(&self, old: &[&str], new: &[&str]) -> KResult<()> {
        let mut i = self.lock();
        if i.read_only {
            return Err(Errno::RoFs);
        }
        i.link(old, new)
    }

    fn rename(&self, old: &[&str], new: &[&str]) -> KResult<()> {
        let mut i = self.lock();
        if i.read_only {
            return Err(Errno::RoFs);
        }
        if old.is_empty() || new.is_empty() {
            return Err(Errno::Busy);
        }
        i.rename(old, new)
    }

    fn mksock(&self, path: &[&str]) -> KResult<()> {
        let mut i = self.lock();
        if i.read_only {
            return Err(Errno::RoFs);
        }
        i.create(path, S_IFSOCK | 0o755).map(|_| ())
    }

    fn link_count(&self, path: &[&str]) -> u64 {
        let mut i = self.lock();
        i.walk_last(path)
            .and_then(|n| i.inode(n))
            .map_or(1, |n| n.links().max(1) as u64)
    }

    /// The inode's owner (both halves of the 32-bit uid) and its rwx bits.
    fn owner(&self, path: &[&str]) -> Option<KResult<(u32, u16)>> {
        let mut i = self.lock();
        Some(
            i.walk_last(path)
                .and_then(|n| i.inode(n))
                .map(|n| (n.uid(), n.mode() & 0o777)),
        )
    }

    fn set_owner(&self, path: &[&str], uid: u32, mode: u16) -> KResult<()> {
        let mut i = self.lock();
        if i.read_only {
            return Err(Errno::RoFs);
        }
        let ino = i.walk_last(path)?;
        let mut n = i.inode(ino)?;
        n.set_uid(uid);
        let m = n.mode() & !0o777 | mode & 0o777;
        put16(&mut n.raw, 0, m);
        put32(&mut n.raw, 12, now()); // ctime
        i.put_inode(ino, &n)
    }
}

struct ExtFile {
    fs: Arc<Ext2>,
    ino: u32,
    dir: bool,
    pos: Mutex<u64>,
    readable: bool,
    writable: bool,
    append: bool,
}

impl FileObj for ExtFile {
    fn read(&self, buf: &mut [u8]) -> KResult<usize> {
        if !self.readable {
            return Err(Errno::BadF);
        }
        if self.dir {
            return Err(Errno::IsDir);
        }
        // In pieces, letting go of the volume between them: a large read
        // (a library being loaded) from a hard disk would otherwise stop
        // every other program using the volume, the desktop included.
        let mut pos = self.pos.lock();
        let mut done = 0;
        for piece in buf.chunks_mut(READ_PIECE) {
            let mut i = self.fs.lock();
            let mut n = i.inode(self.ino)?;
            let got = i.read_at(self.ino, &mut n, *pos, piece)?;
            drop(i);
            *pos += got as u64;
            done += got;
            if got < piece.len() {
                break;
            }
        }
        Ok(done)
    }

    fn write(&self, data: &[u8]) -> KResult<usize> {
        if !self.writable {
            return Err(Errno::BadF);
        }
        let mut pos = self.pos.lock();
        let mut i = self.fs.lock();
        let mut n = i.inode(self.ino)?;
        if n.links() == 0 {
            return Err(Errno::NoEnt); // removed while open
        }
        if self.append {
            *pos = n.size();
        }
        let done = i.write_at(self.ino, &mut n, *pos, data)?;
        *pos += done as u64;
        Ok(done)
    }

    fn stat(&self) -> Option<(Kind, u64)> {
        let mut i = self.fs.lock();
        let n = i.inode(self.ino).ok()?;
        Some((kind_of(n.mode()), n.size()))
    }

    fn seek(&self, off: i64, whence: u32) -> KResult<u64> {
        let size = self.fs.lock().inode(self.ino)?.size();
        let mut pos = self.pos.lock();
        *pos = super::file::seek_to(*pos, size, off, whence)?;
        Ok(*pos)
    }

    fn truncate(&self, len: u64) -> KResult<()> {
        if !self.writable {
            return Err(Errno::Inval);
        }
        self.fs.lock().truncate(self.ino, len)
    }

    fn file_id(&self) -> Option<(u64, u64)> {
        Some((self.fs.dev(), self.ino as u64))
    }

    fn page_cacheable(&self) -> bool {
        !self.dir
    }

    fn dir_entries(&self) -> Option<Vec<(String, Kind)>> {
        if !self.dir {
            return None;
        }
        let mut i = self.fs.lock();
        let entries = i.entries(self.ino).ok()?;
        let mut out = Vec::new();
        for (name, child, _, _) in entries {
            if name != "." && name != ".." {
                out.push((name, kind_of(i.inode(child).ok()?.mode())));
            }
        }
        Some(out)
    }
}

// ---- Finding and making volumes ----

/// Sectors where an ext2 volume may start on `dev`: the whole device,
/// Linux MBR partitions (type 0x83) and every GPT partition.
fn starts(dev: &dyn BlockDevice) -> KResult<Vec<u64>> {
    let mut s0 = [0u8; SECTOR];
    dev.read(0, &mut s0)?;
    let mut out = vec![0];
    if le16(&s0, 510) != 0xAA55 {
        return Ok(out);
    }
    let mut gpt = false;
    for i in 0..4 {
        let o = 446 + i * 16;
        match s0[o + 4] {
            0x83 => out.push(le32(&s0, o + 8) as u64),
            0xEE => gpt = true,
            _ => {}
        }
    }
    if !gpt {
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
    for i in 0..count {
        if i % per == 0 {
            dev.read(table + i / per, &mut sec)?;
        }
        let e = &sec[((i % per) * size) as usize..][..size as usize];
        let first = u64::from_le_bytes(e[32..40].try_into().unwrap());
        if !e[0..16].iter().all(|&b| b == 0) && first != 0 && first < dev.sectors() {
            out.push(first);
        }
    }
    Ok(out)
}

/// The ext2 volume labelled `label` on `dev`, mounted.
pub fn find(dev: Arc<dyn BlockDevice>, label: &str) -> KResult<Arc<Ext2>> {
    for base in starts(&*dev)? {
        let mut sb = [0u8; 1024];
        if base + 3 >= dev.sectors() || dev.read(base + 2, &mut sb).is_err() {
            continue;
        }
        if le16(&sb, 56) != MAGIC || &sb[120..120 + label.len()] != label.as_bytes() {
            continue;
        }
        if label.len() < 16 && sb[120 + label.len()] != 0 {
            continue;
        }
        let fs = Ext2::mount_at(dev.clone(), base)?;
        VOLUMES.lock().push(Arc::downgrade(&fs));
        return Ok(fs);
    }
    Err(Errno::NoEnt)
}

/// Every volume mounted, for the write passes.
static VOLUMES: crate::sync::SpinLock<Vec<alloc::sync::Weak<Ext2>>> =
    crate::sync::SpinLock::new(Vec::new());

fn volumes() -> Vec<Arc<Ext2>> {
    let mut v = VOLUMES.lock();
    v.retain(|w| w.strong_count() > 0);
    v.iter().filter_map(|w| w.upgrade()).collect()
}

/// Write what every volume has waiting (`sync`, `fsync`, before power
/// off). The first error is returned; every volume is tried.
pub fn flush_all() -> KResult<()> {
    let mut r = Ok(());
    for v in volumes() {
        if let Err(e) = v.flush() {
            crate::kprintln!("[ext2] writing changes failed: {:?}", e);
            r = r.and(Err(e));
        }
    }
    r
}

/// Unmount for good every volume on device `dev` (its disk is about to be
/// erased): what waits is written first, then nothing more is.
pub fn retire_device(dev: &str) {
    for v in volumes() {
        let mut i = v.lock();
        if i.dev.name() == dev {
            let _ = i.flush();
            i.dead = true;
            i.cache.clear();
            i.lru.clear();
            i.dirty = 0;
        }
    }
}

/// How often waiting changes are written.
const FLUSH_EVERY_MS: u64 = 5000;

/// Start the thread that writes waiting changes every few seconds.
pub fn start_flusher() {
    crate::sched::spawn("ext2-flush", || {
        loop {
            crate::time::sleep_ms(FLUSH_EVERY_MS);
            let _ = flush_all();
        }
    });
}

/// Make an empty ext2 volume of `sectors` sectors at `base` on `dev`
/// (4 KiB blocks, one inode per 16 KiB, revision 1 with 256-byte inodes,
/// typed directory entries, sparse superblock backups), labelled `label`.
#[cfg_attr(not(feature = "ktest"), allow(dead_code))]
pub fn format(dev: &dyn BlockDevice, base: u64, sectors: u64, label: &str) -> KResult<()> {
    format_with(dev, base, sectors, label, &mut |_| {})
}

/// [`format`], telling `progress` how far it is (0 to 100) as it writes
/// the inode tables, the slow part on a large disk.
pub fn format_with(
    dev: &dyn BlockDevice,
    base: u64,
    sectors: u64,
    label: &str,
    progress: &mut dyn FnMut(u32),
) -> KResult<()> {
    format_as(dev, base, sectors, label, progress, true)
}

/// With `lazy`, only the first and the last group are written now, the
/// others when something is first put in them (`Inner::prepare`). Without
/// it every group is written: 1.9 GB on a 500 GB disk, a minute there.
pub fn format_as(
    dev: &dyn BlockDevice,
    base: u64,
    sectors: u64,
    label: &str,
    progress: &mut dyn FnMut(u32),
    lazy: bool,
) -> KResult<()> {
    const BS: usize = 4096;
    const SPB: u64 = (BS / SECTOR) as u64;
    const ISIZE: usize = 256;
    let blocks = (sectors / SPB).min(u32::MAX as u64) as u32;
    if blocks < 64 || label.len() > 16 || dev.read_only() {
        return Err(Errno::Inval);
    }
    let bpg = (BS * 8) as u32;
    let groups = blocks.div_ceil(bpg);
    let ipg = {
        // One inode per 16 KiB on small volumes, per 64 KiB on large ones
        // (still millions of files).
        let ratio = if blocks as u64 * BS as u64 > 8 << 30 {
            65536
        } else {
            16384
        };
        let per = ((bpg.min(blocks) as u64 * BS as u64 / ratio) as u32).clamp(16, (BS * 8) as u32);
        // A whole number of inode table blocks.
        per.div_ceil((BS / ISIZE) as u32) * (BS / ISIZE) as u32
    };
    let itable_blocks = ipg as usize * ISIZE / BS;
    let gdt_blocks = (groups as usize * 32).div_ceil(BS);
    let write = |b: u32, data: &[u8]| dev.write(base + b as u64 * SPB, data);
    let mut gdt = vec![0u8; gdt_blocks * BS];
    let mut free_total = 0u32;
    let mut used_dirs = 0u16;
    // Layout of each group: [super + gdt], block bitmap, inode bitmap, table.
    let mut layout = Vec::new();
    for g in 0..groups {
        let start = g * bpg;
        let count = bpg.min(blocks - start);
        let meta = if sparse_super(g) {
            1 + gdt_blocks as u32
        } else {
            0
        };
        let bb = start + meta;
        let ib = bb + 1;
        let it = ib + 1;
        let overhead = meta + 2 + itable_blocks as u32;
        if overhead + 1 >= count {
            if g == 0 {
                return Err(Errno::Inval);
            }
            // A last group too small to hold its own tables: leave it out.
            break;
        }
        layout.push((start, count, bb, ib, it, overhead));
    }
    let groups = layout.len() as u32;
    let blocks = layout.last().map_or(0, |l| l.0 + l.1);
    let inodes = groups * ipg;
    // Root directory and lost+found take one block each in group 0.
    let root_block = layout[0].2 + 2 + itable_blocks as u32;
    let lf_block = root_block + 1;
    // The two bitmaps immediately precede the zeroed inode table. Reuse
    // one buffer and issue one sequential write per group.
    let mut metadata = vec![0u8; (2 + itable_blocks) * BS];
    // ipg is a multiple of BS / ISIZE (16). Padding is identical in every group.
    metadata[BS + ipg as usize / 8..2 * BS].fill(0xff);
    let mut last_pct = 0u32;
    for (g, &(start, count, bb, ib, it, overhead)) in layout.iter().enumerate() {
        let g = g as u32;
        let mut used = overhead;
        if g == 0 {
            used += 2;
        }
        // Block bitmap: metadata (and the root's blocks) used, padding past
        // the end of the volume set.
        let (map, imap) = metadata[..2 * BS].split_at_mut(BS);
        map.fill(0);
        imap[..ipg as usize / 8].fill(0);
        for i in 0..used {
            map[i as usize / 8] |= 1 << (i % 8);
        }
        for i in count..bpg {
            map[i as usize / 8] |= 1 << (i % 8);
        }
        let iused = if g == 0 { 11 } else { 0 };
        for i in 0..iused {
            imap[i / 8] |= 1 << (i % 8);
        }
        let later = lazy && g != 0 && g + 1 != groups;
        if !later {
            write(bb, &metadata)?;
        }
        let pct = (g + 1) * 100 / layout.len() as u32;
        if pct != last_pct {
            last_pct = pct;
            progress(pct);
        }
        let free = count - used;
        free_total += free;
        let d = g as usize * 32;
        put32(&mut gdt, d, bb);
        put32(&mut gdt, d + 4, ib);
        put32(&mut gdt, d + 8, it);
        put16(&mut gdt, d + 12, free as u16);
        put16(&mut gdt, d + 14, (ipg as usize - iused) as u16);
        if g == 0 {
            used_dirs = 2;
            put16(&mut gdt, d + 16, used_dirs);
        }
        if later {
            put16(&mut gdt, d + BG_FLAGS, INODE_UNINIT | BLOCK_UNINIT);
            put16(&mut gdt, d + BG_UNUSED, ipg as u16);
        } else if lazy {
            put16(&mut gdt, d + BG_FLAGS, INODE_ZEROED);
        }
        let _ = start;
    }
    // Superblock.
    let t = now();
    let mut sb = vec![0u8; 1024];
    put32(&mut sb, 0, inodes);
    put32(&mut sb, 4, blocks);
    put32(&mut sb, 8, blocks / 20); // reserved for root (5%)
    put32(&mut sb, 12, free_total);
    put32(&mut sb, 16, inodes - 11);
    put32(&mut sb, 20, 0); // first data block (4 KiB blocks)
    put32(&mut sb, 24, 2); // log block size
    put32(&mut sb, 28, 2);
    put32(&mut sb, 32, bpg);
    put32(&mut sb, 36, bpg);
    put32(&mut sb, 40, ipg);
    put32(&mut sb, 44, t);
    put32(&mut sb, 48, t);
    put16(&mut sb, 54, 0xFFFF); // no forced checks by mount count
    put16(&mut sb, 56, MAGIC);
    put16(&mut sb, 58, 1); // clean
    put16(&mut sb, 60, 1); // errors: continue
    put32(&mut sb, 64, t); // last check
    put32(&mut sb, 76, 1); // revision 1
    put32(&mut sb, 84, 11); // first inode
    put16(&mut sb, 88, ISIZE as u16);
    put32(&mut sb, 96, INCOMPAT_FILETYPE);
    let csum = if lazy { RO_GDT_CSUM } else { 0 };
    put32(&mut sb, 100, RO_SPARSE | RO_LARGE_FILE | csum);
    let mut uuid = [0u8; 16];
    crate::random::fill(&mut uuid);
    uuid[6] = (uuid[6] & 0x0f) | 0x40;
    uuid[8] = (uuid[8] & 0x3f) | 0x80;
    sb[104..120].copy_from_slice(&uuid);
    sb[120..120 + label.len()].copy_from_slice(label.as_bytes());
    let _ = used_dirs;
    if lazy {
        for g in 0..groups {
            let d = g as usize * 32;
            let c = gd_csum(&uuid, g, &gdt[d..d + 32]);
            put16(&mut gdt, d + BG_CSUM, c);
        }
    }
    // Superblock and descriptors in every group that has a copy.
    for (g, l) in layout.iter().enumerate() {
        if !sparse_super(g as u32) {
            continue;
        }
        let mut first = vec![0u8; BS];
        let mut copy = sb.clone();
        put16(&mut copy, 90, g as u16); // block group of this copy
        if g == 0 {
            first[1024..2048].copy_from_slice(&copy);
        } else {
            first[..1024].copy_from_slice(&copy);
        }
        write(l.0, &first)?;
        write(l.0 + 1, &gdt)?;
    }
    // The root (inode 2) and lost+found (inode 11).
    let mut table0 = vec![0u8; BS];
    let dirent = |blk: &mut [u8], off: usize, ino: u32, rec: usize, name: &[u8]| {
        put32(blk, off, ino);
        put16(blk, off + 4, rec as u16);
        blk[off + 6] = name.len() as u8;
        blk[off + 7] = 2;
        blk[off + 8..off + 8 + name.len()].copy_from_slice(name);
    };
    let mut rootdir = vec![0u8; BS];
    dirent(&mut rootdir, 0, 2, 12, b".");
    dirent(&mut rootdir, 12, 2, 12, b"..");
    dirent(&mut rootdir, 24, 11, BS - 24, b"lost+found");
    write(root_block, &rootdir)?;
    let mut lf = vec![0u8; BS];
    dirent(&mut lf, 0, 11, 12, b".");
    dirent(&mut lf, 12, 2, BS - 12, b"..");
    write(lf_block, &lf)?;
    let mk = |table: &mut [u8], ino: usize, mode: u16, links: u16, block: u32| {
        let o = (ino - 1) * ISIZE;
        let n = &mut table[o..o + 128];
        put16(n, 0, mode);
        put32(n, 4, BS as u32);
        for f in [8, 12, 16] {
            put32(n, f, t);
        }
        put16(n, 26, links);
        put32(n, 28, (BS / 512) as u32);
        put32(n, 40, block);
    };
    mk(&mut table0, 2, S_IFDIR | 0o755, 3, root_block);
    mk(&mut table0, 11, S_IFDIR | 0o700, 2, lf_block);
    write(layout[0].4, &table0)?;
    Ok(())
}

// ---- Checking (the tests' stand-in for e2fsck) ----

#[cfg_attr(not(feature = "ktest"), allow(dead_code))] // tests now; the installer next
impl Inner {
    /// Every block the file uses, pointer blocks included.
    fn all_blocks(&mut self, n: &Inode, out: &mut Vec<u32>) -> KResult<()> {
        if n.fast_link() {
            return Ok(());
        }
        for i in 0..12 {
            if n.block(i) != 0 {
                out.push(n.block(i));
            }
        }
        for (slot, depth) in [(12usize, 1u32), (13, 2), (14, 3)] {
            let b = n.block(slot);
            if b != 0 {
                self.tree_blocks(b, depth, out)?;
            }
        }
        Ok(())
    }

    fn tree_blocks(&mut self, b: u32, depth: u32, out: &mut Vec<u32>) -> KResult<()> {
        out.push(b);
        let blk = self.read_block(b)?;
        for i in 0..self.ptrs() as usize {
            let c = le32(&blk, i * 4);
            if c == 0 {
                continue;
            }
            if depth == 1 {
                out.push(c);
            } else {
                self.tree_blocks(c, depth - 1, out)?;
            }
        }
        Ok(())
    }
}

#[cfg_attr(not(feature = "ktest"), allow(dead_code))] // tests now; the installer next
impl Ext2 {
    /// Write the changes waiting in memory to the disk.
    pub fn flush(&self) -> KResult<()> {
        // A piece at a time, letting go of the volume in between. What
        // was waiting when called is written; changes made meanwhile by
        // others may be left for the next pass (so a busy writer cannot
        // keep an fsync going forever).
        let (bs, waiting) = {
            let i = self.lock();
            (i.bs, i.dirty)
        };
        let pieces = waiting * bs / FLUSH_PIECE + 2;
        for _ in 0..pieces {
            if self.lock().flush_some(FLUSH_PIECE)? {
                return Ok(());
            }
        }
        // Still more: the rest in one go, so all of it is on the disk.
        self.lock().flush()
    }

    /// Run `f` while no write pass can start (tests: copy the disk as a
    /// crash would leave it). Returns the changed blocks waiting.
    #[cfg(feature = "ktest")]
    pub fn frozen<R>(&self, f: impl FnOnce() -> R) -> (R, usize) {
        let i = self.lock();
        (f(), i.dirty)
    }

    /// Tests: new blocks and inodes go to group `g`, if it has room.
    #[cfg(feature = "ktest")]
    pub fn aim(&self, g: Option<u32>) {
        self.lock().aim = g;
    }

    /// Tests: is group `g` in use, and if so are its own blocks marked used
    /// and its inode table free of what was on the disk before?
    #[cfg(feature = "ktest")]
    pub fn group_sound(&self, g: u32) -> (bool, bool) {
        let mut i = self.lock();
        if i.gd16(g, BG_FLAGS) & (INODE_UNINIT | BLOCK_UNINIT) != 0 {
            return (false, true);
        }
        let (fresh, ifresh) = i.fresh_maps(g);
        let (map, imap) = (i.bitmap(g, 0).unwrap(), i.bitmap(g, 4).unwrap());
        let has = |m: &[u8], f: &[u8]| m.iter().zip(f).all(|(m, f)| m & f == *f);
        let mut ok = has(&map, &fresh) && has(&imap, &ifresh);
        let size = i.inode_size;
        for b in i.gd(g, 8)..i.gd(g, 8) + i.table_blocks() {
            let blk = i.read_block(b).unwrap();
            // This system writes only the first 128 bytes of an inode.
            ok &= blk.chunks(size).all(|n| n[128..].iter().all(|&x| x == 0));
        }
        (true, ok)
    }

    /// Tests: prepare every group now. Returns how many were not.
    #[cfg(feature = "ktest")]
    pub fn prepare_all(&self) -> KResult<u32> {
        let mut i = self.lock();
        let mut n = 0;
        for g in 0..i.groups {
            n += (i.gd16(g, BG_FLAGS) & (INODE_UNINIT | BLOCK_UNINIT) != 0) as u32;
            i.prepare(g)?;
        }
        Ok(n)
    }

    /// Check the whole volume as e2fsck would: every block used exactly
    /// once and marked so, every inode reached marked and no other, link
    /// counts, block counts and free counts exact, directories well formed.
    /// Returns a summary, or the first problem found.
    pub fn check(&self) -> Result<String, String> {
        let mut i = self.lock();
        let e = |m: &str| String::from(m);
        let nb = i.blocks as usize;
        let mut owner: Vec<u32> = vec![0; nb]; // inode using it (u32::MAX: metadata)
        let gdt_blocks = (i.groups as usize * 32).div_ceil(i.bs) as u32 + le16(&i.sb, 206) as u32; // reserved descriptor blocks
        let itable = (i.ipg as usize * i.inode_size).div_ceil(i.bs) as u32;
        for g in 0..i.groups {
            let start = i.first_data + g * i.bpg;
            if i.has_super(g) {
                for b in start..start + 1 + gdt_blocks {
                    owner[b as usize] = u32::MAX;
                }
            }
            for b in [i.gd(g, 0), i.gd(g, 4)] {
                owner[b as usize] = u32::MAX;
            }
            for b in i.gd(g, 8)..i.gd(g, 8) + itable {
                owner[b as usize] = u32::MAX;
            }
        }
        // Walk the tree from the root.
        let ni = i.inodes as usize + 1;
        let mut refs: Vec<u32> = vec![0; ni];
        let mut subdirs: Vec<u32> = vec![0; ni];
        let mut seen = vec![false; ni];
        let mut todo = vec![ROOT];
        seen[ROOT as usize] = true;
        refs[ROOT as usize] = 1; // its own ".." in the root counts as a name
        let mut files = 0;
        while let Some(d) = todo.pop() {
            let entries = i
                .entries(d)
                .map_err(|_| alloc::format!("directory {} damaged", d))?;
            let mut has_dot = false;
            for (name, child, _, _) in entries {
                if child as usize >= ni {
                    return Err(alloc::format!("entry {} -> bad inode {}", name, child));
                }
                if name == "." {
                    has_dot = child == d;
                    continue;
                }
                if name == ".." {
                    continue;
                }
                refs[child as usize] += 1;
                let n = i.inode(child).map_err(|_| e("bad inode"))?;
                if i.inode_size > 128 {
                    // The rest of the inode: what was in a table that was
                    // not zeroed shows here.
                    let (b, off) = i.inode_place(child).map_err(|_| e("bad inode"))?;
                    let blk = i.read_block(b).map_err(|_| e("bad inode"))?;
                    let extra = le16(&blk, off + 128) as usize;
                    if extra % 4 != 0 || extra > i.inode_size - 128 {
                        return Err(alloc::format!("inode {}: extra size {}", child, extra));
                    }
                }
                if n.kind() == S_IFDIR {
                    subdirs[d as usize] += 1;
                    if seen[child as usize] {
                        return Err(alloc::format!("directory {} has two names", child));
                    }
                    // Its ".." must point back here.
                    let back = i.find(child, "..").map_err(|_| e("no .."))?;
                    if back != d {
                        return Err(alloc::format!("{}: .. is {} not {}", name, back, d));
                    }
                    todo.push(child);
                }
                if !seen[child as usize] {
                    seen[child as usize] = true;
                    files += 1;
                    let mut bl = Vec::new();
                    i.all_blocks(&n, &mut bl)
                        .map_err(|_| e("bad block pointer"))?;
                    let spb = (i.bs / 512) as u32;
                    if n.sectors() != bl.len() as u32 * spb {
                        return Err(alloc::format!(
                            "inode {}: i_blocks {} but {} blocks",
                            child,
                            n.sectors(),
                            bl.len()
                        ));
                    }
                    for b in bl {
                        if b as usize >= nb || owner[b as usize] != 0 {
                            return Err(alloc::format!("block {} used twice (inode {})", b, child));
                        }
                        owner[b as usize] = child;
                    }
                }
            }
            if !has_dot {
                return Err(alloc::format!("directory {} has no '.'", d));
            }
        }
        // The root's own blocks.
        let root = i.inode(ROOT).map_err(|_| e("root"))?;
        let mut bl = Vec::new();
        i.all_blocks(&root, &mut bl).map_err(|_| e("root blocks"))?;
        for b in bl {
            if owner[b as usize] != 0 {
                return Err(alloc::format!("root block {} used twice", b));
            }
            owner[b as usize] = ROOT;
        }
        // Link counts.
        for ino in 1..ni {
            if !seen[ino] {
                continue;
            }
            let n = i.inode(ino as u32).map_err(|_| e("inode"))?;
            let want = if n.kind() == S_IFDIR {
                2 + subdirs[ino]
            } else {
                refs[ino]
            };
            if n.links() as u32 != want {
                return Err(alloc::format!(
                    "inode {}: {} links, {} expected",
                    ino,
                    n.links(),
                    want
                ));
            }
        }
        // Bitmaps and free counts.
        let first_ino = if le32(&i.sb, 76) >= 1 {
            le32(&i.sb, 84)
        } else {
            11
        };
        let (mut free_b, mut free_i) = (0u32, 0u32);
        for g in 0..i.groups {
            let flags = i.gd16(g, BG_FLAGS);
            if le32(&i.sb, 100) & RO_GDT_CSUM != 0 {
                let d = &i.gdt[g as usize * 32..][..32];
                if le16(d, BG_CSUM) != gd_csum(&i.sb[104..120], g, d) {
                    return Err(alloc::format!("group {}: descriptor checksum wrong", g));
                }
            }
            // A group never used has no bitmaps: as it would begin.
            let (fresh, ifresh) = i.fresh_maps(g);
            let map = if flags & BLOCK_UNINIT != 0 {
                fresh
            } else {
                i.bitmap(g, 0).map_err(|_| e("bitmap"))?
            };
            let count = i.bpg.min(i.blocks - i.first_data - g * i.bpg);
            let mut gf = 0;
            for k in 0..count {
                let b = i.first_data + g * i.bpg + k;
                let set = map[k as usize / 8] & (1 << (k % 8)) != 0;
                let used = owner[b as usize] != 0;
                if set != used {
                    return Err(alloc::format!(
                        "block {}: bitmap says {} but it is {}",
                        b,
                        set,
                        used
                    ));
                }
                gf += !set as u32;
            }
            if i.gd16(g, 12) as u32 != gf {
                return Err(alloc::format!(
                    "group {}: {} free blocks recorded, {} real",
                    g,
                    i.gd16(g, 12),
                    gf
                ));
            }
            free_b += gf;
            let imap = if flags & INODE_UNINIT != 0 {
                ifresh
            } else {
                i.bitmap(g, 4).map_err(|_| e("bitmap"))?
            };
            let mut gi = 0;
            for k in 0..i.ipg {
                let ino = g * i.ipg + k + 1;
                let set = imap[k as usize / 8] & (1 << (k % 8)) != 0;
                let used = ino < first_ino || seen[ino as usize];
                if set != used {
                    return Err(alloc::format!(
                        "inode {}: bitmap says {} but it is {}",
                        ino,
                        set,
                        used
                    ));
                }
                gi += !set as u32;
            }
            if i.gd16(g, 14) as u32 != gi {
                return Err(alloc::format!("group {}: free inode count wrong", g));
            }
            free_i += gi;
        }
        if le32(&i.sb, 12) != free_b || le32(&i.sb, 16) != free_i {
            return Err(alloc::format!(
                "superblock free counts {} / {}, real {} / {}",
                le32(&i.sb, 12),
                le32(&i.sb, 16),
                free_b,
                free_i
            ));
        }
        Ok(alloc::format!(
            "{} files, {} free blocks, {} free inodes",
            files,
            free_b,
            free_i
        ))
    }
}
