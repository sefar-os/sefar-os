// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Virtual Memory Manager: 4-level x86-64 page tables.
//!
//! At init we build our own kernel address space instead of keeping
//! Limine's: HHDM (2 MiB pages where aligned) plus the kernel image with
//! per-section permissions (W^X).

use super::{PAGE_SIZE, align_down, align_up, phys_to_virt, pmm};
use crate::arch::regs;
use crate::boot::memtype;
use crate::sync::SpinLock;

pub mod flags {
    pub const PRESENT: u64 = 1;
    pub const WRITABLE: u64 = 1 << 1;
    pub const USER: u64 = 1 << 2;
    pub const WRITE_THROUGH: u64 = 1 << 3;
    pub const CACHE_DISABLE: u64 = 1 << 4;
    pub const HUGE: u64 = 1 << 7;
    /// OS-available bit: the frame is not owned by this mapping (device
    /// memory such as the framebuffer) and must not be freed with it.
    pub const NOT_OWNED: u64 = 1 << 9;
    /// x86-64 software bit above the physical address, preserved by mprotect.
    pub const READ_ONLY_VIEW: u64 = 1 << 52;
    /// OS-available bit: a private page shared after `fork`; the first
    /// write copies it (copy-on-write). Such a page is mapped read-only.
    pub const COW: u64 = 1 << 10;
    /// In an entry that is *not present*: a page promised to the program
    /// but not given yet. The entry keeps the page's other flags; the first
    /// access maps a zeroed frame with them (`fault_in`), as Linux maps
    /// anonymous memory on first touch.
    pub const LAZY: u64 = 1 << 11;
    /// Software bit, only in the region for compiled code (`JIT_BASE`): the
    /// page is read and run in the ordinary view, read and written in the
    /// writing view, and never both in one of them.
    pub const JIT: u64 = 1 << 53;
    pub const NO_EXECUTE: u64 = 1 << 63;
}
use flags::*;

const ADDR_MASK: u64 = 0x000f_ffff_ffff_f000;
// Non-present ELF data page. Address bits hold a byte offset
// into the image pinned by this address space, never a physical frame.
const IMAGE_DATA: u64 = 1 << 54;
const HUGE_SIZE: u64 = 2 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum MapError {
    AlreadyMapped,
    OutOfMemory,
    HugePageInTheWay,
}

/// A top-level page table (PML4) identified by its physical address.
pub struct AddressSpace {
    // Released after Drop dismantles every borrowed executable mapping.
    pub(crate) program: Option<alloc::sync::Arc<crate::fs::demand::Image>>,
    pml4: u64,
    /// Window `[floor, top)` below the mapped user stack that is mapped on
    /// first touch (the stack grows down into it); empty for none.
    stack: (u64, u64),
    /// The top-level table of the writing view of a program that compiles
    /// code while it runs (0: none). It is the same address space except for
    /// the region at `JIT_BASE`: what may be run in the ordinary view may be
    /// written in this one instead. Each thread is in one of the two.
    twin: u64,
}

/// Where a program that may compile keeps the compiled code: one entry of
/// the top-level table (512 GiB), so that the two views share the rest.
pub const JIT_BASE: u64 = 0x3000_0000_0000;
pub const JIT_SIZE: u64 = 1 << 39;
const _: () = assert!(JIT_BASE.is_multiple_of(JIT_SIZE));

fn in_jit(virt: u64) -> bool {
    (JIT_BASE..JIT_BASE + JIT_SIZE).contains(&virt)
}

/// Whether a page with the flags `fl` at `virt` allows a user access, in the
/// writing view or in the ordinary one.
pub fn allows(virt: u64, fl: u64, write: bool, exec: bool, writing: bool) -> bool {
    fl & USER != 0
        && (!write || fl & WRITABLE != 0 || (writing && fl & JIT != 0))
        && (!exec || (fl & NO_EXECUTE == 0 && !(writing && in_jit(virt))))
}

pub static KERNEL_SPACE: SpinLock<AddressSpace> = SpinLock::new(AddressSpace {
    program: None,
    pml4: 0,
    stack: (0, 0),
    twin: 0,
});
static KERNEL_PML4: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// End of the user half of the address space (exclusive).
pub const USER_END: u64 = 0x0000_8000_0000_0000;

/// Physical address of the kernel PML4 (CR3 for kernel threads).
pub fn kernel_pml4() -> u64 {
    KERNEL_PML4.load(core::sync::atomic::Ordering::Relaxed)
}

type Table = [u64; 512];

fn table(phys: u64) -> &'static mut Table {
    // SAFETY: `phys` is a page-table frame owned by the VMM and mapped by the
    // HHDM; callers hold the address-space lock, so access is exclusive.
    unsafe { &mut *(phys_to_virt(phys) as *mut Table) }
}

fn index(virt: u64, level: u32) -> usize {
    ((virt >> (12 + 9 * (level - 1))) & 0x1ff) as usize
}

impl AddressSpace {
    /// Allocate an empty address space.
    pub fn new() -> Result<Self, MapError> {
        Ok(Self {
            program: None,
            pml4: pmm::alloc_zeroed().ok_or(MapError::OutOfMemory)?,
            stack: (0, 0),
            twin: 0,
        })
    }

    #[allow(dead_code)] // used from M5 (per-process address spaces)
    /// New user address space sharing the kernel half (PML4 256..512).
    /// Those entries are pre-allocated at boot, so later kernel mappings
    /// are visible in every address space.
    pub fn new_user() -> Result<Self, MapError> {
        let space = Self::new()?;
        let k = table(kernel_pml4());
        table(space.pml4)[256..].copy_from_slice(&k[256..]);
        Ok(space)
    }

    pub fn pml4_phys(&self) -> u64 {
        self.pml4
    }

    /// The writing view's top-level table, made at the first call.
    pub fn make_twin(&mut self) -> Result<u64, MapError> {
        if self.twin == 0 {
            let slot = index(JIT_BASE, 4);
            if table(self.pml4)[slot] != 0 {
                return Err(MapError::AlreadyMapped);
            }
            let twin = pmm::alloc_zeroed().ok_or(MapError::OutOfMemory)?;
            table(twin).copy_from_slice(table(self.pml4));
            self.twin = twin;
        }
        Ok(self.twin)
    }

    /// Is this CPU in the writing view of this space?
    pub fn writing(&self) -> bool {
        self.twin != 0 && regs::read_cr3() & ADDR_MASK == self.twin
    }

    /// Bring the writing view's entry for `virt` in line with the ordinary
    /// one's, after any change to it.
    fn mirror(&mut self, virt: u64) {
        if self.twin == 0 || !in_jit(virt) {
            return;
        }
        let e = Self::leaf_in(self.pml4, virt).map_or(0, |e| *e);
        if let Some(w) = Self::leaf_in(self.twin, virt) {
            *w = if e & PRESENT == 0 {
                0
            } else if e & JIT != 0 {
                (e & !JIT) | WRITABLE | NO_EXECUTE | NOT_OWNED
            } else {
                e | NO_EXECUTE | NOT_OWNED
            };
            regs::invlpg(virt);
        }
    }

    /// Walk down to the table at `target_level` (1 = PT), creating tables,
    /// in both views.
    fn walk_create(
        &mut self,
        virt: u64,
        target_level: u32,
        user: bool,
    ) -> Result<&'static mut Table, MapError> {
        let t = Self::walk_from(self.pml4, virt, target_level, user)?;
        if self.twin != 0 {
            if in_jit(virt) {
                Self::walk_from(self.twin, virt, target_level, user)?;
            } else {
                let i = index(virt, 4);
                table(self.twin)[i] = table(self.pml4)[i];
            }
        }
        Ok(t)
    }

    fn walk_from(
        root: u64,
        virt: u64,
        target_level: u32,
        user: bool,
    ) -> Result<&'static mut Table, MapError> {
        let mut t = table(root);
        for level in (target_level + 1..=4).rev() {
            let e = &mut t[index(virt, level)];
            if *e & PRESENT == 0 {
                let frame = pmm::alloc_zeroed().ok_or(MapError::OutOfMemory)?;
                *e = frame | PRESENT | WRITABLE;
            } else if *e & HUGE != 0 {
                return Err(MapError::HugePageInTheWay);
            }
            if user {
                *e |= USER;
            }
            t = table(*e & ADDR_MASK);
        }
        Ok(t)
    }

    pub fn map_4k(&mut self, virt: u64, phys: u64, flags: u64) -> Result<(), MapError> {
        let pt = self.walk_create(virt, 1, flags & USER != 0)?;
        let e = &mut pt[index(virt, 1)];
        if *e & PRESENT != 0 {
            return Err(MapError::AlreadyMapped);
        }
        *e = (phys & ADDR_MASK) | flags | PRESENT;
        self.mirror(virt);
        Ok(())
    }

    pub fn map_2m(&mut self, virt: u64, phys: u64, flags: u64) -> Result<(), MapError> {
        let pd = self.walk_create(virt, 2, flags & USER != 0)?;
        let e = &mut pd[index(virt, 2)];
        if *e & PRESENT != 0 {
            return Err(MapError::AlreadyMapped);
        }
        *e = (phys & ADDR_MASK) | flags | PRESENT | HUGE;
        Ok(())
    }

    /// The leaf (4 KiB level) entry for `virt`, if its page table exists.
    fn leaf(&self, virt: u64) -> Option<&'static mut u64> {
        Self::leaf_in(self.pml4, virt)
    }

    fn leaf_in(root: u64, virt: u64) -> Option<&'static mut u64> {
        let mut t = table(root);
        for level in (2..=4).rev() {
            let e = t[index(virt, level)];
            if e & PRESENT == 0 || e & HUGE != 0 {
                return None;
            }
            t = table(e & ADDR_MASK);
        }
        Some(&mut t[index(virt, 1)])
    }

    /// Promise a zeroed page at `virt` with `flags`, given on first touch.
    pub fn map_lazy(&mut self, virt: u64, flags: u64) -> Result<(), MapError> {
        let pt = self.walk_create(virt, 1, flags & USER != 0)?;
        let e = &mut pt[index(virt, 1)];
        if *e & PRESENT != 0 {
            return Err(MapError::AlreadyMapped);
        }
        *e = (flags & !(ADDR_MASK | PRESENT)) | LAZY;
        Ok(())
    }

    pub(crate) fn promise_image(
        &mut self,
        virt: u64,
        offset: u64,
        flags: u64,
    ) -> Result<(), MapError> {
        debug_assert_eq!(offset & ADDR_MASK, offset);
        self.map_lazy(virt, flags)?;
        *self.leaf(virt).unwrap() |= IMAGE_DATA | offset;
        Ok(())
    }

    /// Move the whole promise, including any file offset, before
    /// dropping its original slot. Keep the old entry on allocation failure.
    pub(crate) fn move_promise(&mut self, old: u64, new: u64) -> Result<(), MapError> {
        let entry = *self.leaf(old).unwrap();
        debug_assert_eq!(entry & (PRESENT | LAZY), LAZY);
        self.map_lazy(new, entry)?;
        *self.leaf(new).unwrap() = entry;
        self.unmap_4k(old);
        Ok(())
    }

    /// The flags of a promised page at `virt` (None: not a promised page).
    pub fn lazy_flags(&self, virt: u64) -> Option<u64> {
        let e = *self.leaf(virt)?;
        (e & PRESENT == 0 && e & LAZY != 0).then_some(e & !(LAZY | IMAGE_DATA | ADDR_MASK))
    }

    /// Populate a promised anonymous or private ELF page on first access. Ok(false) if it
    /// is not a promised page.
    pub fn fault_in(&mut self, virt: u64) -> Result<bool, MapError> {
        let Some(e) = self.leaf(virt) else {
            return Ok(false);
        };
        if *e & PRESENT != 0 || *e & LAZY == 0 {
            return Ok(false);
        }
        let frame = if *e & IMAGE_DATA != 0 {
            let at = (*e & ADDR_MASK) as usize;
            let shared = *e & READ_ONLY_VIEW != 0;
            if shared && *e & (WRITABLE | COW | NOT_OWNED) != NOT_OWNED
                || !shared && *e & NOT_OWNED != 0
            {
                return Err(MapError::AlreadyMapped);
            }
            self.program
                .as_ref()
                .and_then(|p| p.frame(at, shared).ok())
                .ok_or(MapError::OutOfMemory)?
        } else {
            pmm::alloc_zeroed().ok_or(MapError::OutOfMemory)?
        };
        *e = frame | (*e & !(ADDR_MASK | LAZY | IMAGE_DATA)) | PRESENT;
        regs::invlpg(virt);
        self.mirror(virt);
        crate::perf::LAZY_FAULTS.inc();
        Ok(true)
    }

    /// Remove a 4 KiB mapping and return the physical frame it pointed to.
    /// The frame is not freed. A promised page is just forgotten (None).
    pub fn unmap_4k(&mut self, virt: u64) -> Option<u64> {
        let e = self.leaf(virt)?;
        if *e & PRESENT == 0 {
            *e = 0;
            return None;
        }
        let phys = *e & ADDR_MASK;
        *e = 0;
        regs::invlpg(virt);
        self.mirror(virt);
        Some(phys)
    }

    /// Change the flags of the 4 KiB page at `virt` to `f(old flags)` (the
    /// frame stays). Returns false if nothing is mapped there.
    pub fn update_flags(&mut self, virt: u64, f: impl FnOnce(u64) -> u64) -> bool {
        let Some(e) = self.leaf(virt) else {
            return false;
        };
        if *e & PRESENT == 0 {
            if *e & LAZY == 0 {
                return false;
            }
            // A promised page keeps its promise with the new flags.
            let backing = *e & (IMAGE_DATA | ADDR_MASK);
            *e = (f(*e & !(LAZY | IMAGE_DATA | ADDR_MASK)) & !(ADDR_MASK | PRESENT))
                | LAZY
                | backing;
            return true;
        }
        *e = (*e & ADDR_MASK) | (f(*e & !ADDR_MASK) & !ADDR_MASK) | PRESENT;
        regs::invlpg(virt);
        self.mirror(virt);
        true
    }

    /// Translate a virtual address to (physical address, leaf entry flags).
    pub fn translate(&self, virt: u64) -> Option<(u64, u64)> {
        let mut t = table(self.pml4);
        for level in (1..=4).rev() {
            let e = t[index(virt, level)];
            if e & PRESENT == 0 {
                return None;
            }
            if level == 1 || e & HUGE != 0 {
                let page = 1u64 << (12 + 9 * (level - 1));
                return Some((
                    (e & ADDR_MASK & !(page - 1)) | (virt & (page - 1)),
                    e & !ADDR_MASK,
                ));
            }
            t = table(e & ADDR_MASK);
        }
        None
    }

    /// The pages of `[start, end)` that have a page table, mapped or not.
    /// What has none is passed over whole, 2 MiB to 512 GiB at a time: a
    /// program may give back terabytes it never touched, and whoever walks
    /// them holds the lock of this address space with interrupts off.
    pub fn used(&self, start: u64, end: u64) -> impl Iterator<Item = u64> + use<> {
        let root = self.pml4;
        let mut at = start;
        core::iter::from_fn(move || {
            // Within one page table, the first page told about them all.
            if at == start || at.is_multiple_of(HUGE_SIZE) {
                at = Self::next_table(root, at, end);
            }
            let page = at;
            at = at.saturating_add(PAGE_SIZE);
            (page < end).then_some(page)
        })
    }

    /// `at`, or the first address after it with a page table (or a huge
    /// page); `end` or more if there is none before it.
    fn next_table(root: u64, mut at: u64, end: u64) -> u64 {
        'next: while at < end {
            let mut t = table(root);
            for level in (2..=4).rev() {
                let e = t[index(at, level)];
                if e & PRESENT == 0 {
                    let size = 1u64 << (12 + 9 * (level - 1));
                    at = align_down(at, size).saturating_add(size);
                    continue 'next;
                }
                if e & HUGE != 0 {
                    break;
                }
                t = table(e & ADDR_MASK);
            }
            break;
        }
        at
    }

    /// Map `[phys, phys+len)` at `phys + offset`, using 2 MiB pages where possible.
    fn map_range(&mut self, phys: u64, len: u64, offset: u64, flags: u64) -> Result<(), MapError> {
        let mut p = align_down(phys, PAGE_SIZE);
        let end = align_up(phys + len, PAGE_SIZE);
        while p < end {
            if p.is_multiple_of(HUGE_SIZE) && p + HUGE_SIZE <= end {
                self.map_2m(p + offset, p, flags)?;
                p += HUGE_SIZE;
            } else {
                match self.map_4k(p + offset, p, flags) {
                    Ok(()) | Err(MapError::AlreadyMapped) => {}
                    Err(e) => return Err(e),
                }
                p += PAGE_SIZE;
            }
        }
        Ok(())
    }
}

impl Drop for AddressSpace {
    /// Free every user-half page table and mapped frame, then the PML4.
    /// The shared kernel half is left alone.
    fn drop(&mut self) {
        assert!(
            self.pml4 != 0 && self.pml4 != kernel_pml4(),
            "dropping the kernel address space"
        );
        fn free_level(phys: u64, level: u32) {
            if level > 1 {
                for &e in table(phys).iter() {
                    if e & PRESENT != 0 && e & HUGE == 0 {
                        free_level(e & ADDR_MASK, level - 1);
                    }
                }
            } else {
                for &e in table(phys).iter() {
                    if e & PRESENT != 0 && e & NOT_OWNED == 0 {
                        pmm::free_frame(e & ADDR_MASK);
                    }
                }
            }
            pmm::free_frame(phys);
        }
        for &e in table(self.pml4)[..256].iter() {
            if e & PRESENT != 0 {
                free_level(e & ADDR_MASK, 3);
            }
        }
        pmm::free_frame(self.pml4);
        if self.twin != 0 {
            // Its own tables only: the frames were the ordinary view's.
            let e = table(self.twin)[index(JIT_BASE, 4)];
            if e & PRESENT != 0 {
                free_level(e & ADDR_MASK, 3);
            }
            pmm::free_frame(self.twin);
        }
    }
}

impl AddressSpace {
    /// User pages of RAM this space maps (promised ones included), how
    /// many of them the CPU marked accessed (touched through this mapping
    /// since it was made), and how many it has been given.
    /// Device memory (`NOT_OWNED`) is left out.
    pub fn usage(&self) -> (u64, u64, u64) {
        const ACCESSED: u64 = 1 << 5;
        fn walk(phys: u64, level: u32, n: &mut (u64, u64, u64)) {
            for &e in table(phys).iter() {
                if e & PRESENT == 0 {
                    // Promised, not given yet: mapped (Linux VSZ), not touched.
                    if level == 1 && e & LAZY != 0 {
                        n.0 += 1;
                    }
                    continue;
                }
                if level > 1 && e & HUGE == 0 {
                    walk(e & ADDR_MASK, level - 1, n);
                } else if level == 1 && e & NOT_OWNED == 0 {
                    n.0 += 1;
                    n.1 += (e & ACCESSED != 0) as u64;
                    n.2 += 1;
                }
            }
        }
        let mut n = (0, 0, 0);
        for &e in table(self.pml4)[..256].iter() {
            if e & PRESENT != 0 {
                walk(e & ADDR_MASK, 3, &mut n);
            }
        }
        n
    }

    /// A copy of the user half for `fork`: page tables are new, frames are
    /// shared. Private writable pages become read-only copy-on-write in
    /// both spaces; device and shared-memory pages (`NOT_OWNED`) stay
    /// shared and writable. The caller must flush this CPU's TLB (reload
    /// CR3) afterwards, since pages of `self` lost their write permission.
    pub fn fork_user(&mut self) -> Result<AddressSpace, MapError> {
        // A program that compiles cannot fork (only Linux programs fork,
        // and they have no such region).
        if self.twin != 0 {
            return Err(MapError::AlreadyMapped);
        }
        let mut child = AddressSpace::new_user()?;
        child.program = self.program.clone();
        fn copy(src: u64, dst: u64, level: u32) -> Result<(), MapError> {
            let (s, d) = (table(src), table(dst));
            let n = if level == 4 { 256 } else { 512 };
            for i in 0..n {
                let e = s[i];
                if e & PRESENT == 0 {
                    // A page not given yet is promised to the child too.
                    if level == 1 && e & LAZY != 0 {
                        d[i] = e;
                    }
                    continue;
                }
                if level > 1 && e & HUGE == 0 {
                    let frame = pmm::alloc_zeroed().ok_or(MapError::OutOfMemory)?;
                    d[i] = frame | (e & !ADDR_MASK);
                    copy(e & ADDR_MASK, frame, level - 1)?;
                    continue;
                }
                if level > 1 {
                    return Err(MapError::HugePageInTheWay); // no huge user pages
                }
                let phys = e & ADDR_MASK;
                let mut ne = e;
                if e & NOT_OWNED == 0 {
                    pmm::share(phys);
                    if e & (WRITABLE | COW) != 0 {
                        ne = (e & !WRITABLE) | COW;
                        s[i] = ne;
                    }
                }
                d[i] = ne;
            }
            Ok(())
        }
        let mut child = child;
        copy(self.pml4, child.pml4, 4)?;
        child.stack = self.stack;
        Ok(child)
    }

    /// Let the user stack grow down from `top` to `floor` (both page
    /// aligned): pages there are mapped when first touched.
    pub fn set_stack_window(&mut self, floor: u64, top: u64) {
        self.stack = (floor, top);
    }

    /// The stack's window: (lowest address it may grow to, where the
    /// mapped part at the top starts).
    pub fn stack_window(&self) -> (u64, u64) {
        self.stack
    }

    /// Map a fresh zeroed stack page at `virt` if it lies in the stack
    /// window and nothing is mapped there. Returns whether it did.
    pub fn grow_stack(&mut self, virt: u64) -> Result<bool, MapError> {
        let (floor, top) = self.stack;
        if virt < floor || virt >= top || self.translate(virt).is_some() {
            return Ok(false);
        }
        let frame = pmm::alloc_zeroed().ok_or(MapError::OutOfMemory)?;
        self.map_4k(
            virt & !(PAGE_SIZE - 1),
            frame,
            flags::WRITABLE | flags::NO_EXECUTE | flags::USER,
        )
        .inspect_err(|_| pmm::free_frame(frame))?;
        Ok(true)
    }

    /// Make the copy-on-write page at `virt` private and writable: copy it
    /// if other spaces still share the frame. Returns false if `virt` is
    /// not a copy-on-write page.
    /// Make the private page at `virt` read as zeros (`madvise`
    /// `MADV_DONTNEED` on anonymous memory). A copy-on-write page gets a
    /// frame of its own first, so the process sharing it keeps its data;
    /// pages the mapping does not own (shared memory, devices) and huge
    /// pages are left alone. Missing pages are nothing to do.
    pub fn zero_private(&mut self, virt: u64) -> Result<(), MapError> {
        let leaf = |s: &Self| -> Option<u64> {
            let mut t = table(s.pml4);
            for level in (2..=4).rev() {
                let e = t[index(virt, level)];
                if e & PRESENT == 0 || e & HUGE != 0 {
                    return None;
                }
                t = table(e & ADDR_MASK);
            }
            Some(t[index(virt, 1)])
        };
        let Some(e) = leaf(self) else {
            return Ok(());
        };
        if e & PRESENT == 0 || e & NOT_OWNED != 0 || e & USER == 0 {
            return Ok(());
        }
        if e & COW != 0 {
            self.break_cow(virt)?;
        }
        let Some(e) = leaf(self) else {
            return Ok(());
        };
        // A frame others still share (the page cache's, read-only here):
        // give this space a zeroed one of its own instead of clearing it.
        if pmm::is_shared(e & ADDR_MASK) {
            let fresh = pmm::alloc_zeroed().ok_or(MapError::OutOfMemory)?;
            if let Some(l) = self.leaf(virt) {
                *l = fresh | (*l & !ADDR_MASK);
            }
            regs::invlpg(virt);
            self.mirror(virt);
            pmm::free_frame(e & ADDR_MASK);
            return Ok(());
        }
        // SAFETY: an owned RAM frame of this address space, reachable
        // through the HHDM.
        unsafe {
            core::ptr::write_bytes(
                phys_to_virt(e & ADDR_MASK) as *mut u8,
                0,
                PAGE_SIZE as usize,
            )
        };
        Ok(())
    }

    pub fn break_cow(&mut self, virt: u64) -> Result<bool, MapError> {
        let mut t = table(self.pml4);
        for level in (2..=4).rev() {
            let e = t[index(virt, level)];
            if e & PRESENT == 0 || e & HUGE != 0 {
                return Ok(false);
            }
            t = table(e & ADDR_MASK);
        }
        let e = &mut t[index(virt, 1)];
        if *e & PRESENT != 0 && *e & WRITABLE != 0 && *e & COW == 0 {
            // Another thread of the process broke the copy-on-write (or
            // mprotect made the page writable) after this CPU had cached
            // the read-only entry: the fault is stale, so retry.
            regs::invlpg(virt);
            return Ok(true);
        }
        if *e & PRESENT == 0 || *e & COW == 0 {
            return Ok(false);
        }
        let old = *e & ADDR_MASK;
        let frame = if pmm::is_shared(old) {
            let new = pmm::alloc_frame().ok_or(MapError::OutOfMemory)?;
            // SAFETY: both frames are RAM reachable through the HHDM; `new`
            // is ours alone.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    phys_to_virt(old) as *const u8,
                    phys_to_virt(new) as *mut u8,
                    PAGE_SIZE as usize,
                )
            };
            pmm::free_frame(old); // drops our share
            new
        } else {
            old
        };
        *e = frame | (*e & !ADDR_MASK & !COW) | WRITABLE;
        regs::invlpg(virt);
        self.mirror(virt);
        Ok(true)
    }
}

/// Make `[phys, phys+len)` reachable at its HHDM address and return that
/// virtual address. Already-mapped pages (normal RAM) are left untouched;
/// missing ones (MMIO, firmware-reserved tables) are mapped with `fl`.
pub fn map_phys(phys: u64, len: u64, fl: u64) -> u64 {
    let mut space = KERNEL_SPACE.lock();
    let mut p = align_down(phys, PAGE_SIZE);
    while p < phys + len {
        if space.translate(phys_to_virt(p)).is_none() {
            space
                .map_4k(phys_to_virt(p), p, fl | NO_EXECUTE)
                .expect("map_phys failed");
        }
        p += PAGE_SIZE;
    }
    phys_to_virt(phys)
}

/// Map a device register window: uncached, writable, never executable.
pub fn map_mmio(phys: u64, len: u64) -> u64 {
    map_phys(phys, len, WRITABLE | CACHE_DISABLE | WRITE_THROUGH)
}

unsafe extern "C" {
    static __kernel_start: u8;
    static __text_start: u8;
    static __text_end: u8;
    static __rodata_start: u8;
    static __rodata_end: u8;
    static __data_start: u8;
    static __kernel_end: u8;
}

fn sym(s: &u8) -> u64 {
    s as *const u8 as u64
}

/// Is `v` an address in the kernel's code?
pub fn in_kernel_text(v: u64) -> bool {
    // SAFETY: only the addresses of the linker's symbols are used.
    let (from, to) = unsafe { (sym(&__text_start), sym(&__text_end)) };
    (from..to).contains(&v)
}

/// Per-CPU paging protections: NX pages, write-protect in ring 0, and
/// SMEP/SMAP when available. Every CPU must run this before loading our
/// page tables (which use the NX bit). Returns (smep, smap).
pub fn enable_cpu_protections() -> (bool, bool) {
    // SAFETY: architectural bits that only add checks; CPUID leaf 7 exists
    // on every CPU with long mode and these features.
    unsafe {
        regs::wrmsr(regs::EFER, regs::rdmsr(regs::EFER) | (1 << 11));
        regs::write_cr0(regs::read_cr0() | (1 << 16));
        let f = core::arch::x86_64::__cpuid_count(7, 0).ebx;
        let (smep, smap) = (f & (1 << 7) != 0, f & (1 << 20) != 0);
        let mut cr4 = regs::read_cr4();
        if smep {
            cr4 |= 1 << 20;
        }
        if smap {
            cr4 |= 1 << 21;
        }
        regs::write_cr4(cr4);
        (smep, smap)
    }
}

pub fn init() {
    // Enable no-execute pages (EFER.NXE) and write-protect in ring 0 (CR0.WP).
    // SAFETY: both bits are architectural on x86-64 and only add checks.
    unsafe {
        regs::wrmsr(regs::EFER, regs::rdmsr(regs::EFER) | (1 << 11));
        regs::write_cr0(regs::read_cr0() | (1 << 16));
    }

    let hhdm = phys_to_virt(0);
    let exe =
        crate::boot::executable_address().expect("Limine executable address response missing");
    let mut space = AddressSpace::new().expect("out of memory for PML4");

    // 1. Direct map of all RAM-like regions (never MMIO "reserved").
    for e in crate::boot::memmap().expect("memmap") {
        let wanted = matches!(
            e.kind,
            memtype::USABLE
                | memtype::ACPI_RECLAIMABLE
                | memtype::ACPI_NVS
                | memtype::BOOTLOADER_RECLAIMABLE
                | memtype::EXECUTABLE_AND_MODULES
                | memtype::FRAMEBUFFER
        );
        if wanted {
            space
                .map_range(e.base, e.length, hhdm, WRITABLE | NO_EXECUTE)
                .expect("HHDM mapping failed");
        }
    }

    // 2. Kernel image with W^X section permissions.
    // SAFETY: linker-script symbols; only their addresses are used.
    let (ks, ts, te, rs, re, ds, ke) = unsafe {
        (
            sym(&__kernel_start),
            sym(&__text_start),
            sym(&__text_end),
            sym(&__rodata_start),
            sym(&__rodata_end),
            sym(&__data_start),
            sym(&__kernel_end),
        )
    };
    let sections = [
        (ks, ts, WRITABLE | NO_EXECUTE), // Limine requests (written by bootloader)
        (ts, te, 0),                     // .text: read + execute
        (rs, re, NO_EXECUTE),            // .rodata: read only
        (ds, ke, WRITABLE | NO_EXECUTE), // .data + .bss
    ];
    for (start, end, fl) in sections {
        let mut v = align_down(start, PAGE_SIZE);
        while v < align_up(end, PAGE_SIZE) {
            let p = v - exe.virtual_base + exe.physical_base;
            space.map_4k(v, p, fl).expect("kernel mapping failed");
            v += PAGE_SIZE;
        }
    }

    // 3. Pre-allocate the kernel half so user address spaces can share it.
    for e in table(space.pml4)[256..].iter_mut() {
        if *e & PRESENT == 0 {
            *e = pmm::alloc_zeroed().expect("out of memory for kernel PDPTs") | PRESENT | WRITABLE;
        }
    }
    KERNEL_PML4.store(space.pml4, core::sync::atomic::Ordering::Relaxed);

    // 4. SMEP/SMAP: the kernel may never execute or touch user pages
    //    directly (user copies go through the HHDM instead).
    // SAFETY: CPUID leaf 7 exists on every CPU that supports long mode
    // with the features we check; setting CR4 bits only adds checks.
    unsafe {
        let f = core::arch::x86_64::__cpuid_count(7, 0).ebx;
        let mut cr4 = regs::read_cr4();
        if f & (1 << 7) != 0 {
            cr4 |= 1 << 20;
        }
        if f & (1 << 20) != 0 {
            cr4 |= 1 << 21;
        }
        regs::write_cr4(cr4);
        crate::kprintln!(
            "[vmm] SMEP {}, SMAP {}",
            if f & (1 << 7) != 0 {
                "on"
            } else {
                "unsupported"
            },
            if f & (1 << 20) != 0 {
                "on"
            } else {
                "unsupported"
            }
        );
    }

    let old = regs::read_cr3();
    // SAFETY: the new tables map the kernel image, all of HHDM (where the
    // boot stack, Limine responses and PMM bitmap live) and nothing else is
    // needed by code running after the switch.
    unsafe { regs::write_cr3(space.pml4) };
    crate::kprintln!(
        "[vmm] switched CR3 {:#x} -> {:#x} (W^X kernel, NX enabled)",
        old & ADDR_MASK,
        space.pml4
    );
    // The placeholder (pml4 = 0) must not run Drop: it owns nothing.
    core::mem::forget(core::mem::replace(&mut *KERNEL_SPACE.lock(), space));
}
