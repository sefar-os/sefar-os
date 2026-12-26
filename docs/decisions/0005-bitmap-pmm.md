# ADR 0005 Bitmap PMM, own page tables, free-list heap

**Status:** Accepted (2026-11-14)

- **PMM:** one bit per 4 KiB frame (128 KiB of bitmap per 4 GiB of RAM). It is simple and easy to verify, but allocation is O(n). We will evaluate a buddy allocator once benchmarks exist.
- **Reclaimable memory:** bootloader-reclaimable memory is kept reserved because it holds Limine responses and the boot stack. Reclaiming it is possible once those are copied out.
- **VMM:** the kernel builds its own PML4 at boot rather than editing Limine's. The HHDM uses 2 MiB pages where aligned; reserved regions are never mapped.
- **Heap:** first-fit free list, sorted and coalescing, growing on demand to 256 MiB at `0xffff_c000_0000_0000`.
- **Lock order:** heap -> vmm -> pmm.
