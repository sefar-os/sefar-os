# Security review — M10 (2026-11-15)

Scope: the kernel and system calls after M9, plus the new AI service.

**Method:**
1. Manual review of each syscall path against the threat model in `SECURITY.md`.
2. A new syscall fuzzer (`/bin/fuzz`, 20 000 calls, seeded and reproducible).
3. Sandbox escape tests (`/bin/sbtest`).
4. The full test suite at 128 MiB and 4 GiB.

## Findings

| # | Finding | Severity | Status |
|---|---|---|---|
| 1 | NMIs used the current stack. An NMI right after `sysret` restores the user RSP would run on the user stack. | High (real hardware) | **Fixed:** NMI on a dedicated IST stack, with a self-NMI test |
| 2 | Any process could allocate all physical memory with `mmap_anon` and starve the kernel (heap and page tables). | Medium (DoS) | **Fixed:** 8 MiB reserve check |
| 3 | No least privilege: every process could write anywhere, open sockets, spawn and take the screen. | Medium | **Fixed:** kernel sandbox (capabilities and write roots), inherited and narrow-only |
| 4 | The first sandbox version checked `open` but not `unlink`/`mkdir`, so a sandboxed process could delete files outside its area. Found by `sbtest`. | High (bypass) | **Fixed** before release; covered by the test |
| 5 | Fuzzing found no kernel crash, hang or leak in 20 000 calls. A first "crash" turned out to be the fuzzer blocking itself on its own full pipe (correct Unix semantics). | — | Documented; `pipe` excluded from the random set |
| 6 | There was no audit trail for sensitive actions. | Low | **Added:** kernel audit log (`audit` syscall, ring and `/disk/audit.log`) |

## Metrics
- `unsafe` sites: 160 in 8 160 lines of kernel code (19.6 per KLOC). The densest files are `arch/x86_64/port.rs` and `arch/x86_64/mod.rs` (register and port access), then the drivers.
- Tests: 72 kernel tests plus host-side checks for the disk image, audit log and forwarded port.

## Recommended next steps
Randomised TCP initial sequence numbers (needs an entropy source such as RDRAND); a longer fuzzing campaign with several seeds in CI; a review of every `unsafe` block by a second person; and a test run on real hardware.
