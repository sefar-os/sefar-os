# ADR 0008 User mode, syscalls and user memory access

**Status:** Accepted (2026-11-15)

- **Shared kernel half:** all 256 kernel-half PML4 entries are allocated at boot (1 MiB). A user PML4 copies them, so new kernel mappings such as heap growth or new stacks appear in every address space without any synchronisation.
- **Entry:** `syscall`/`sysret`, with `swapgs` only long enough to switch to the per-CPU kernel stack. FMASK clears IF, TF and DF. The dispatcher refuses a non-canonical return RIP to avoid the sysret #GP issue.
- **User memory:** the kernel never dereferences a user pointer. Each range is checked against the current process's page tables (user half, no wrap-around, present, USER, plus WRITABLE for writes) and then copied through the HHDM. This makes SMAP safe to enable, and it is enabled when the CPU supports it, together with SMEP.
- **Isolation:** an exception with CPL 3 in CS kills the current process only.
- **Temporary:** the test programs are flat, position-independent code blobs. M6 replaces them with an ELF loader.

**Known gap:** between `pop rsp` and `sysretq`, the kernel briefly runs on the user stack with IF=0. An NMI in that window would use the user stack. NMIs need an IST stack before running on real hardware.
