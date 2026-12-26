# ADR 0020 A Linux system-call interface for unmodified programs

**Status:** Accepted (2026-11-22)

**Context:** Roadmap 2, phase 5: run real programs (Lua, SQLite, BusyBox, Python, Nginx) without porting each one. The options were a native libc (a port of a C library to Open OS calls, so every program is rebuilt for Open OS), or Linux compatibility in the kernel (WSL1, gVisor, FreeBSD's Linuxulator), where unmodified Linux binaries run.

**Decisions:**
- **Linux compatibility in the kernel, with static musl binaries first.** No toolchain of our own is needed: `zig cc` or `musl-gcc` build the programs, and anything already built statically for Linux can run.
- **Choose the interface per program from its ELF file.** Open OS programs carry an ELF note `OpenOS` (from libopen's `entry!` macro, in a `PT_NOTE` segment). Every other ELF is a Linux program. The note is positive evidence, so a foreign binary can never claim the native interface by accident, and marking Open OS programs needs no post-processing step.
- **One kernel, two numbering schemes.** `syscall/linux.rs` translates Linux numbers, flags and structure layouts, then calls the same functions as the native interface (`open_path`, `unlink_path`, `sys_read`, ...). The sandbox, permissions and audit are therefore enforced once, in one place, for both. The security model is not duplicated.
- **SSE for user space, saved per thread.** C compilers and musl use SSE. The kernel stays built without SSE, enables it for ring 3 (CR0/CR4), saves each user thread's state with `fxsave` on a switch, and clears the registers when a thread first enters user mode. Without that last step, a new program could read SSE data left by another.
- **Report what is missing.** An unsupported call returns `ENOSYS`, and its first use is logged with the program name. The next program to port then shows which calls it needs.

**Consequences:** `uname` says `Linux`, because many programs check it; its version field says Open OS. The next steps are `lseek`, `getdents64`, `poll`, then `fork`/`execve`/signals (BusyBox), which need copy-on-write address spaces. The native interface and libopen stay as they are.

## Addendum (0.15.0): Lua and SQLite
- **Ported programs are fetched, not vendored.** `scripts/fetch-ports.sh` downloads upstream sources with pinned SHA-256 sums into `build/ports`. They are built unmodified, so a working program shows the compatibility layer works, not a patched program.
- **`munmap` frees frames only in single-threaded processes.** Another CPU running a thread of the same process could still hold the old translation in its TLB, and freeing the frame would hand that memory to someone else. Until there is a TLB shootdown (an inter-processor interrupt), multi-threaded processes keep the frames until exit.
- **Record locks are granted, not enforced.** SQLite asks for POSIX locks. Until there is a lock table, two programs must not write one database at once.

## Addendum (0.18.0): processes and signals
- **`fork` is copy-on-write, implemented once in the memory manager.** Frames mapped by several address spaces carry a reference count (`pmm::share`); `free_frame` drops one owner. Private writable pages become read-only with an OS-defined `COW` bit; a user write fault, or a kernel write through `copy_to_user`, copies the page only while it is still shared.
- **`CLONE_VM` without `CLONE_THREAD` is treated as `fork`.** musl's `vfork` and `posix_spawn` use it, and their children only run until `execve`. Sharing the parent's memory would be faster but needs the parent suspended; copy-on-write is simpler and safe.
- **Signal frames are our own layout.** Only our `rt_sigreturn` reads them, so we save exactly what we restore; handlers that inspect `ucontext` fields would see a different layout (none of the programs ported so far do).
- **Signals are delivered on the way back from a system call.** Blocking calls check for pending signals and return `EINTR`; a program spinning without system calls only notices SIGKILL-like terminations (the timer interrupt ends killed processes).
