# Security

Sefar OS is a research system. It has **not** been audited and must not guard anything of value. This file records the threat model, the controls that exist and are tested, and the known gaps.

## Reporting
Report a vulnerability privately, through GitHub's **Security → Report a vulnerability** on this repository. Do not open a public issue for it. Please give the version or commit, the steps to reproduce it, and what an attacker gains; wait for a fix before you publish details.

## Threat model (blueprint §14)
| Threat | Controls | Tested by |
|---|---|---|
| Malicious user program | Ring 3; separate address spaces; W^X; SMEP/SMAP; NX; faults kill only the process | `user:` tests, `/bin/fault` |
| Bad syscall arguments | Every pointer is checked against the caller's page tables (user half, no wrap, present, USER/WRITABLE) and copied through the HHDM | `user: bad syscall pointers`, fuzzer |
| Random or hostile syscalls | 20 000-call fuzzer with hostile values must not crash or leak | `security: 20000 fuzzed syscalls` |
| Malformed ELF / tar / FAT / packets | Bounds-checked parsers, bounded FAT chains, IP/UDP/TCP checksum and length checks | `elf: malformed images`, FAT and net tests |
| Over-privileged services | Kernel sandbox: capabilities (write, net, spawn, display) and write roots; can only narrow; inherited by children | `security: sandbox` (unit + `sbtest`) |
| Resource exhaustion | 8 MiB kernel memory reserve for user `mmap`; per-process fd limit (1024); bounded pipe/TCP/UDP buffers | fuzzer, `mmap` check |
| AI acting beyond its rights | Permission Gateway + kernel sandbox + kernel-owned audit log (see docs/ai.md) | `ai:` tests |
| NMI at a bad moment (`sysret` window) | NMIs run on their own IST stack | `idt: NMI` |
| Network attackers | Inbound firewall: only listed TCP/UDP ports and (optionally) ping are accepted; dropped packets are counted | `net: firewall` |
| Password guessing / stolen hashes | `login` with PBKDF2-HMAC-SHA256 (200 000 rounds, 16-byte random salt; an older hash is made again when its owner next logs in), constant-time compare, 2 s delay after a failure; hashes in `/disk/shadow`, which only uid 0 can read or write, and which is whole after a power cut | server-mode test, `security: sandbox rules`, `test-accounts-power.py` |
| One user attacking another or the system | Per-process uid (one-way `setuid`); non-root users are confined to `/tmp` and their home; power-off, `/disk/shadow`, `/disk/passwd` and `/disk/system.cfg` are root-only | server-mode test, `sbtest` |
| Memory-corruption exploits | ASLR for the user stack (28 bits) and the anonymous-memory area (20 bits); W^X and NX | `security: ASLR` |
| Runaway or hostile process | `kill` stops it even in a busy loop; sandboxed processes may only kill their descendants; kernel-started processes are immune | `kill:` tests |

## Known gaps (not fixed)
- TCP initial sequence numbers, ephemeral ports and DNS ids come from a ChaCha20 CSPRNG seeded by RDRAND. Without RDRAND the seed is TSC jitter only, which is weak.
- ASLR covers the stack and anonymous memory only: programs are linked at a fixed address (not position-independent) and the kernel is at a fixed address. No stack canaries.
- File owners and permissions are kept in the file system itself on ext2, but in a table of the kernel's (`/disk/perms`) on FAT; files without an entry there belong to root and everyone can read them. The live system, started from USB, has no login: only an installed one has. Services started by init run as root (httpd workers are sandboxed).
- Anyone with the disk can read `SHADOW` (FAT has no protection); the hashes are salted and slow, but weak passwords can still be guessed offline.
- There is no TLB-shootdown interrupt: memory a program gives back is reused only after every CPU has flushed (`kernel/src/memory/tlb.rs`), and until then its other threads may still reach it.
- Some waits still look again at every timer tick instead of being woken. A process can stall itself (for example by writing to a full pipe it reads itself), but it should not stall the kernel.
- The audit log on disk is a normal FAT file: the kernel never lets a sandboxed process write it, but an unsandboxed process can.
- `unsafe` code: 391 sites in about 47 200 kernel lines (`tools/unsafe-report.sh`). Clippy refuses a block without a `// SAFETY:` comment, but nobody independent has reviewed them.
- The security tests run in QEMU. The system has been started on three real computers ([HARDWARE.md](HARDWARE.md)); only the display card is held to its own memory (Intel VT-d, `kernel/src/iommu.rs`): every other device, or a driver in the kernel that programs one wrongly, can reach all memory.
