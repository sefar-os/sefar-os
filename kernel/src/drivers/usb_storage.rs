// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! USB mass storage: bulk-only transport (BOT) with SCSI commands.
//!
//! Each command is a 31-byte Command Block Wrapper on bulk OUT, an optional
//! data stage, then a 13-byte Command Status Wrapper on bulk IN. Data goes
//! through a 64 KiB bounce buffer. The xHCI driver owns the rings; we take
//! its lock for one whole command.

use super::block::{BlockDevice, SECTOR};
use super::xhci::{HC, SHORT_US};
use crate::errno::{Errno, KResult};
use crate::memory::{PAGE_SIZE, phys_to_virt, pmm};
use crate::sync::Mutex;
use alloc::string::String;
use alloc::sync::Arc;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

const BOUNCE_PAGES: u64 = 16;
const MAX_SECTORS: usize = (BOUNCE_PAGES * PAGE_SIZE) as usize / SECTOR;
const CBW_SIG: u32 = 0x4342_5355; // "USBC"
const CSW_SIG: u32 = 0x5342_5355; // "USBS"
const READ: u8 = 0x28; // READ (10)
const WRITE: u8 = 0x2A; // WRITE (10)
const SAVE: u8 = 0x35; // SYNCHRONIZE CACHE (10)
/// Reading, writing and saving may take so long, in microseconds: a full
/// stick stops for seconds while it makes room.
const LONG_US: u64 = 30_000_000;

struct Bufs {
    data: u64, // bounce buffer (phys)
    cmd: u64,  // CBW at +0, CSW at +512 (phys)
    tag: u32,
}

pub struct UsbDisk {
    idx: usize,
    name: String,
    sectors: u64,
    bufs: Mutex<Bufs>,
    /// Tick of the last write the drive was not asked to save yet (0: none).
    unsaved: AtomicU64,
    /// It does not know the command.
    cannot_save: AtomicBool,
}

impl UsbDisk {
    /// Run one SCSI command; `len` bytes of data in the bounce buffer
    /// (`input` = from the device).
    fn scsi(&self, b: &mut Bufs, cb: &[u8], input: bool, len: usize) -> KResult<()> {
        b.tag = b.tag.wrapping_add(1);
        let mut cbw = [0u8; 31];
        cbw[0..4].copy_from_slice(&CBW_SIG.to_le_bytes());
        cbw[4..8].copy_from_slice(&b.tag.to_le_bytes());
        cbw[8..12].copy_from_slice(&(len as u32).to_le_bytes());
        cbw[12] = if input { 0x80 } else { 0 };
        cbw[14] = cb.len() as u8;
        cbw[15..15 + cb.len()].copy_from_slice(cb);
        let cmd = phys_to_virt(b.cmd) as *mut u8;
        // SAFETY: the command page is ours, used only under `bufs`.
        unsafe {
            core::ptr::copy_nonoverlapping(cbw.as_ptr(), cmd, 31);
            core::ptr::write_bytes(cmd.add(512), 0, 13);
        }
        let long = matches!(cb[0], READ | WRITE | SAVE);
        let limit = if long { LONG_US } else { SHORT_US };
        let mut g = HC.lock();
        let hc = g.as_mut().ok_or(Errno::Io)?;
        let mut talk = || {
            hc.bulk(self.idx, false, b.cmd, 31, limit)?;
            let mut got = len;
            if len > 0 {
                got = hc.bulk(self.idx, input, b.data, len, limit)?;
            }
            hc.bulk(self.idx, true, b.cmd + 512, 13, limit)?;
            Ok(got)
        };
        let done: KResult<usize> = talk();
        if done.is_err() && long {
            // Its answer may still come and pass for the next command's:
            // nothing more is said to it, and nobody waits for it again.
            if let Some(s) = hc.storage.get_mut(self.idx)
                && !s.gone
            {
                s.gone = true;
                crate::kprintln!(
                    "[usb] {}: no answer to command {:#04x}: not used until it is plugged in again",
                    self.name,
                    cb[0]
                );
            }
        }
        drop(g);
        let got = done?;
        let mut csw = [0u8; 13];
        // SAFETY: as above; the controller finished writing the CSW.
        unsafe { core::ptr::copy_nonoverlapping(cmd.add(512), csw.as_mut_ptr(), 13) };
        let sig = u32::from_le_bytes([csw[0], csw[1], csw[2], csw[3]]);
        let tag = u32::from_le_bytes([csw[4], csw[5], csw[6], csw[7]]);
        let residue = u32::from_le_bytes([csw[8], csw[9], csw[10], csw[11]]);
        if sig != CSW_SIG || tag != b.tag || csw[12] != 0 {
            crate::kprintln!(
                "[usb] {}: command {:#04x} failed (CSW sig {:#x} tag {}/{} status {})",
                self.name,
                cb[0],
                sig,
                tag,
                b.tag,
                csw[12]
            );
            return Err(Errno::Io);
        }
        if got != len || residue != 0 {
            crate::kprintln!(
                "[usb] {}: command {:#04x}: {} of {} bytes (residue {})",
                self.name,
                cb[0],
                got,
                len,
                residue
            );
            return Err(Errno::Io);
        }
        Ok(())
    }

    fn init(idx: usize) -> KResult<UsbDisk> {
        let mut d = UsbDisk {
            idx,
            name: alloc::format!("usb{}", idx),
            sectors: 0,
            bufs: Mutex::new(Bufs {
                data: pmm::alloc_contiguous(BOUNCE_PAGES).ok_or(Errno::NoMem)?,
                cmd: pmm::alloc_zeroed().ok_or(Errno::NoMem)?,
                tag: 0,
            }),
            unsaved: AtomicU64::new(0),
            cannot_save: AtomicBool::new(false),
        };
        let mut b = d.bufs.lock();
        // TEST UNIT READY until the drive has spun up; REQUEST SENSE clears
        // the "unit attention" a fresh drive reports first.
        let mut ready = false;
        for _ in 0..10 {
            if d.scsi(&mut b, &[0x00, 0, 0, 0, 0, 0], false, 0).is_ok() {
                ready = true;
                break;
            }
            let _ = d.scsi(&mut b, &[0x03, 0, 0, 0, 18, 0], true, 18);
        }
        if !ready {
            return Err(Errno::Io);
        }
        // READ CAPACITY (10): last LBA and block size, big-endian.
        d.scsi(&mut b, &[0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0], true, 8)?;
        let data = phys_to_virt(b.data) as *const u8;
        let mut cap = [0u8; 8];
        // SAFETY: the device wrote 8 bytes into our bounce buffer.
        unsafe { core::ptr::copy_nonoverlapping(data, cap.as_mut_ptr(), 8) };
        let last = u32::from_be_bytes([cap[0], cap[1], cap[2], cap[3]]);
        let block = u32::from_be_bytes([cap[4], cap[5], cap[6], cap[7]]);
        if block as usize != SECTOR {
            crate::kprintln!("[usb] {}: {}-byte blocks not supported", d.name, block);
            return Err(Errno::Inval);
        }
        drop(b);
        d.sectors = last as u64 + 1; // up to 2 TiB with READ (10)
        Ok(d)
    }

    fn rw(&self, write: bool, lba: u64, data: &mut [u8]) -> KResult<()> {
        if !data.len().is_multiple_of(SECTOR)
            || lba
                .checked_add((data.len() / SECTOR) as u64)
                .is_none_or(|e| e > self.sectors)
        {
            return Err(Errno::Inval);
        }
        let mut b = self.bufs.lock();
        let bounce = phys_to_virt(b.data) as *mut u8;
        for (i, chunk) in data.chunks_mut(MAX_SECTORS * SECTOR).enumerate() {
            let at = (lba + (i * MAX_SECTORS) as u64) as u32;
            let n = (chunk.len() / SECTOR) as u16;
            if write {
                // SAFETY: bounce buffer owned by this disk, under its lock.
                unsafe { core::ptr::copy_nonoverlapping(chunk.as_ptr(), bounce, chunk.len()) };
            }
            if !write {
                // SAFETY: as above. Zeroed so a read that brings no data
                // cannot pass off an earlier read's sectors as these.
                unsafe { core::ptr::write_bytes(bounce, 0, chunk.len()) };
            }
            let [a0, a1, a2, a3] = at.to_be_bytes();
            let [n0, n1] = n.to_be_bytes();
            let op = if write { WRITE } else { READ };
            if write {
                let now = crate::time::ticks().max(1);
                self.unsaved.store(now, Ordering::Relaxed);
                super::block::UNSAVED.store(true, Ordering::Relaxed);
            }
            self.scsi(
                &mut b,
                &[op, 0, a0, a1, a2, a3, 0, n0, n1, 0],
                !write,
                chunk.len(),
            )?;
            if !write {
                // SAFETY: as above; the transfer is complete.
                unsafe { core::ptr::copy_nonoverlapping(bounce, chunk.as_mut_ptr(), chunk.len()) };
            }
        }
        Ok(())
    }
}

impl BlockDevice for UsbDisk {
    fn name(&self) -> &str {
        &self.name
    }
    fn sectors(&self) -> u64 {
        self.sectors
    }
    fn read_only(&self) -> bool {
        false
    }
    fn read(&self, lba: u64, buf: &mut [u8]) -> KResult<()> {
        super::block::count(false, buf.len());
        self.rw(false, lba, buf)
    }
    fn write(&self, lba: u64, buf: &[u8]) -> KResult<()> {
        super::block::count(true, buf.len());
        let mut tmp = alloc::vec::Vec::from(buf);
        self.rw(true, lba, &mut tmp)
    }
    /// SYNCHRONIZE CACHE for the whole drive. A stick pulled out loses what
    /// it only had in its own memory: often the last sectors written.
    fn flush(&self) -> KResult<()> {
        let mut b = self.bufs.lock();
        if self.unsaved().is_none() {
            return Ok(()); // or somebody else just did it
        }
        if self.cannot_save.load(Ordering::Relaxed) {
            self.unsaved.store(0, Ordering::Relaxed);
            return Ok(());
        }
        // Until it is saved, whoever asks hears that it is not; but it is
        // tried again only after ten seconds.
        let later = crate::time::ticks() + 1000;
        self.unsaved.store(later, Ordering::Relaxed);
        let done = self.scsi(&mut b, &[SAVE, 0, 0, 0, 0, 0, 0, 0, 0, 0], false, 0);
        if done.is_ok() {
            self.unsaved.store(0, Ordering::Relaxed);
        }
        if done.is_ok() || !self.present() {
            return done;
        }
        // It answered no. Why? (REQUEST SENSE; key 5: an unknown command.)
        self.scsi(&mut b, &[0x03, 0, 0, 0, 18, 0], true, 18)?;
        // SAFETY: the drive wrote 18 bytes into our bounce buffer.
        let key = unsafe { (phys_to_virt(b.data) as *const u8).add(2).read() } & 15;
        if key != 5 {
            return Err(Errno::Io);
        }
        self.cannot_save.store(true, Ordering::Relaxed);
        self.unsaved.store(0, Ordering::Relaxed);
        crate::kprintln!("[usb] {}: cannot be asked to save its cache", self.name);
        Ok(())
    }
    fn unsaved(&self) -> Option<u64> {
        Some(self.unsaved.load(Ordering::Relaxed)).filter(|t| *t != 0)
    }
    fn present(&self) -> bool {
        super::xhci::storage_present(self.idx)
    }
}

/// Register storage device `idx` of the xHCI driver as a block device.
/// Must be called without `HC` held.
pub fn register(idx: usize) {
    match UsbDisk::init(idx) {
        Ok(d) => {
            let d: Arc<dyn super::block::BlockDevice> = Arc::new(d);
            super::block::register(d.clone());
            crate::fs::mount_removable(d);
        }
        Err(e) => crate::kprintln!("[usb] storage {}: init failed {:?}", idx, e),
    }
}
