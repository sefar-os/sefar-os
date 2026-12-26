// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! NVMe SSD driver (NVM command set), one I/O queue. I/O completions
//! raise an MSI-X interrupt on the disk vector when available.
//!
//! Admin queue: identify namespace 1, create I/O completion + submission
//! queues. Reads and writes go through a one-page bounce buffer (8 sectors
//! per command), so a single PRP entry is always enough.

use super::block::{BlockDevice, SECTOR};
use crate::errno::{Errno, KResult};
use crate::memory::{PAGE_SIZE, phys_to_virt, pmm, vmm::map_mmio};
use crate::pci;
use crate::sync::Mutex;
use alloc::string::String;
use alloc::sync::Arc;

const ADMIN_DEPTH: u16 = 16;
const IO_DEPTH: u16 = 64;
const SECTORS_PER_CMD: usize = (PAGE_SIZE as usize) / SECTOR;

struct Queue {
    id: u16,
    sq: u64, // virtual (HHDM)
    sq_phys: u64,
    cq: u64,
    cq_phys: u64,
    depth: u16,
    tail: u16,
    head: u16,
    phase: bool,
}

impl Queue {
    fn new(id: u16, depth: u16) -> KResult<Queue> {
        let sq_phys =
            pmm::alloc_contiguous((depth as u64 * 64).div_ceil(PAGE_SIZE)).ok_or(Errno::NoMem)?;
        let cq_phys =
            pmm::alloc_contiguous((depth as u64 * 16).div_ceil(PAGE_SIZE)).ok_or(Errno::NoMem)?;
        Ok(Queue {
            id,
            sq: phys_to_virt(sq_phys),
            sq_phys,
            cq: phys_to_virt(cq_phys),
            cq_phys,
            depth,
            tail: 0,
            head: 0,
            phase: true,
        })
    }
}

struct State {
    admin: Queue,
    io: Option<Queue>,
    cid: u16,
    buf: u64, // physical bounce page
}

pub struct Nvme {
    name: String,
    regs: u64,
    dstrd: u64,
    sectors: u64,
    /// I/O completions interrupt (MSI-X vector 0).
    irq: bool,
    st: Mutex<State>,
}

fn rd32(regs: u64, off: u64) -> u32 {
    // SAFETY: inside the mapped controller register window.
    unsafe { ((regs + off) as *const u32).read_volatile() }
}
fn wr32(regs: u64, off: u64, v: u32) {
    // SAFETY: as above.
    unsafe { ((regs + off) as *mut u32).write_volatile(v) }
}
fn wr64(regs: u64, off: u64, v: u64) {
    wr32(regs, off, v as u32);
    wr32(regs, off + 4, (v >> 32) as u32);
}

/// Wait (bounded) until `f` is true.
fn wait_until(mut f: impl FnMut() -> bool) -> KResult<()> {
    for i in 0..2_000_000u32 {
        if f() {
            return Ok(());
        }
        if i % 1024 == 0 {
            core::hint::spin_loop();
        }
    }
    Err(Errno::Io)
}

impl Nvme {
    fn doorbell(&self, q: u16, completion: bool) -> u64 {
        0x1000 + (2 * q as u64 + completion as u64) * (4 << self.dstrd)
    }

    /// Submit one command on `which` queue and wait for its completion.
    /// Returns completion dword 0.
    fn exec(&self, st: &mut State, io: bool, mut cmd: [u32; 16]) -> KResult<u32> {
        st.cid = st.cid.wrapping_add(1);
        cmd[0] |= (st.cid as u32) << 16;
        let regs = self.regs;
        let q = if io {
            st.io.as_mut().ok_or(Errno::Io)?
        } else {
            &mut st.admin
        };
        // SAFETY: the submission slot at `tail` is ours (one command in
        // flight at a time); queue memory is DMA-coherent RAM.
        unsafe {
            let slot = (q.sq + q.tail as u64 * 64) as *mut u32;
            for (i, w) in cmd.iter().enumerate() {
                slot.add(i).write_volatile(*w);
            }
        }
        q.tail = (q.tail + 1) % q.depth;
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        let (qid, head_db_q) = (q.id, q.id);
        let issued = crate::time::now_us();
        wr32(regs, self.doorbell(qid, false), q.tail as u32);
        let entry = q.cq + q.head as u64 * 16;
        let phase = q.phase;
        // SAFETY: completion entries are written by the controller.
        let read = || unsafe { ((entry + 14) as *const u16).read_volatile() };
        super::block::wait_done(io && self.irq, 10_000, || (read() & 1 == 1) == phase)?;
        // NVM command set opcodes: 0 flush, 1 write, 2 read.
        let kind = match cmd[0] & 0xFF {
            0x00 => Some(crate::stalls::Disk::Flush),
            0x01 => Some(crate::stalls::Disk::Write),
            0x02 => Some(crate::stalls::Disk::Read),
            _ => None,
        };
        if let Some(k) = kind.filter(|_| io) {
            crate::stalls::disk(k, crate::time::now_us().saturating_sub(issued));
        }
        let status = read() >> 1;
        // SAFETY: as above.
        let dw0 = unsafe { (entry as *const u32).read_volatile() };
        q.head = (q.head + 1) % q.depth;
        if q.head == 0 {
            q.phase = !q.phase;
        }
        wr32(regs, self.doorbell(head_db_q, true), q.head as u32);
        if status != 0 {
            crate::kprintln!(
                "[nvme] command {:#x} failed: status {:#x}",
                cmd[0] & 0xFF,
                status
            );
            return Err(Errno::Io);
        }
        Ok(dw0)
    }

    fn init(dev: &pci::Device, index: usize) -> KResult<Nvme> {
        pci::enable_mmio(dev);
        let bar = pci::mem_bar(dev, 0).ok_or(Errno::Inval)?;
        let regs = map_mmio(bar, 0x2000);
        let cap = rd32(regs, 0) as u64 | (rd32(regs, 4) as u64) << 32;
        let dstrd = (cap >> 32) & 0xF;
        // Disable, program the admin queue, enable.
        wr32(regs, 0x14, rd32(regs, 0x14) & !1);
        wait_until(|| rd32(regs, 0x1C) & 1 == 0)?;
        let admin = Queue::new(0, ADMIN_DEPTH)?;
        wr32(
            regs,
            0x24,
            ((ADMIN_DEPTH as u32 - 1) << 16) | (ADMIN_DEPTH as u32 - 1),
        );
        wr64(regs, 0x28, admin.sq_phys);
        wr64(regs, 0x30, admin.cq_phys);
        // EN, 64-byte SQ entries (2^6), 16-byte CQ entries (2^4), 4 KiB pages.
        wr32(regs, 0x14, 1 | (6 << 16) | (4 << 20));
        wait_until(|| rd32(regs, 0x1C) & 3 != 0)?;
        if rd32(regs, 0x1C) & 2 != 0 {
            return Err(Errno::Io); // controller fatal status
        }
        let buf = pmm::alloc_zeroed().ok_or(Errno::NoMem)?;
        let irq = pci::enable_msix(dev, crate::arch::apic::VECTOR_DISK);
        let mut nv = Nvme {
            irq,
            name: alloc::format!("nvme{}", index),
            regs,
            dstrd,
            sectors: 0,
            st: Mutex::new(State {
                admin,
                io: None,
                cid: 0,
                buf,
            }),
        };
        let mut st = nv.st.lock();
        // Identify namespace 1 (CNS 0).
        let mut c = [0u32; 16];
        c[0] = 0x06;
        c[1] = 1;
        c[6] = buf as u32;
        c[7] = (buf >> 32) as u32;
        nv.exec(&mut st, false, c)?;
        let id = phys_to_virt(buf);
        // SAFETY: the identify data (4 KiB) was just DMA'd into `buf`.
        let (nsze, lbads) = unsafe {
            let nsze = (id as *const u64).read_volatile();
            let flbas = ((id + 26) as *const u8).read_volatile() & 0xF;
            (
                nsze,
                ((id + 128 + 4 * flbas as u64 + 2) as *const u8).read_volatile(),
            )
        };
        if 1usize << lbads != SECTOR {
            crate::kprintln!(
                "[nvme] {}: {}-byte sectors not supported",
                nv.name,
                1u64 << lbads
            );
            return Err(Errno::Inval);
        }
        // Create I/O completion queue 1 (interrupts on vector 0 if MSI-X
        // is on), then submission queue 1.
        let io = Queue::new(1, IO_DEPTH)?;
        let mut c = [0u32; 16];
        c[0] = 0x05;
        c[6] = io.cq_phys as u32;
        c[7] = (io.cq_phys >> 32) as u32;
        c[10] = ((IO_DEPTH as u32 - 1) << 16) | 1;
        c[11] = 1 | (irq as u32) << 1; // contiguous; IEN, IV = 0
        nv.exec(&mut st, false, c)?;
        let mut c = [0u32; 16];
        c[0] = 0x01;
        c[6] = io.sq_phys as u32;
        c[7] = (io.sq_phys >> 32) as u32;
        c[10] = ((IO_DEPTH as u32 - 1) << 16) | 1;
        c[11] = (1 << 16) | 1; // completion queue 1, contiguous
        nv.exec(&mut st, false, c)?;
        st.io = Some(io);
        drop(st);
        nv.sectors = nsze;
        Ok(nv)
    }

    fn rw(&self, write: bool, lba: u64, buf: &mut [u8]) -> KResult<()> {
        if !buf.len().is_multiple_of(SECTOR)
            || lba
                .checked_add((buf.len() / SECTOR) as u64)
                .is_none_or(|e| e > self.sectors)
        {
            return Err(Errno::Inval);
        }
        let mut st = self.st.lock();
        let bounce = phys_to_virt(st.buf) as *mut u8;
        for (i, chunk) in buf.chunks_mut(SECTORS_PER_CMD * SECTOR).enumerate() {
            let slba = lba + (i * SECTORS_PER_CMD) as u64;
            if write {
                // SAFETY: the bounce page is ours while we hold the lock.
                unsafe { core::ptr::copy_nonoverlapping(chunk.as_ptr(), bounce, chunk.len()) };
            }
            let mut c = [0u32; 16];
            c[0] = if write { 0x01 } else { 0x02 };
            c[1] = 1;
            c[6] = st.buf as u32;
            c[7] = (st.buf >> 32) as u32;
            c[10] = slba as u32;
            c[11] = (slba >> 32) as u32;
            c[12] = (chunk.len() / SECTOR - 1) as u32;
            self.exec(&mut st, true, c)?;
            if !write {
                // SAFETY: as above; the controller finished the transfer.
                unsafe { core::ptr::copy_nonoverlapping(bounce, chunk.as_mut_ptr(), chunk.len()) };
            }
        }
        Ok(())
    }
}

impl BlockDevice for Nvme {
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
    /// NVMe Flush (I/O opcode 0) for namespace 1: the drive's volatile
    /// write cache goes to the medium.
    fn flush(&self) -> KResult<()> {
        let mut st = self.st.lock();
        let mut c = [0u32; 16];
        c[1] = 1;
        self.exec(&mut st, true, c).map(|_| ())
    }
}

/// Register every NVMe controller (PCI class 01:08:02).
pub fn probe(devs: &[pci::Device]) {
    let mut n = 0;
    for d in devs
        .iter()
        .filter(|d| d.class == 0x01 && d.subclass == 0x08)
    {
        match Nvme::init(d, n) {
            Ok(nv) => {
                super::block::register(Arc::new(nv));
                n += 1;
            }
            Err(e) => crate::kprintln!(
                "[nvme] controller at {:02x}:{:02x}: init failed {:?}",
                d.bus,
                d.dev,
                e
            ),
        }
    }
}
