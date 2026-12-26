# Security review 2: roadmap 2, phase 2 (2026-11-16)

Scope: what changed since the M10 review. That means the real network (DHCP, a configuration file), randomness, and this phase's firewall, users, login and ASLR.

**Method:**
1. Manual review of the new syscall and file paths against `SECURITY.md`.
2. Official test vectors for every crypto primitive.
3. End-to-end tests over the serial console: a real login, a second user, and the actions that user must be denied.
4. The full test suite at 128 MiB and 4 GiB with 2 and 4 CPUs.

## Findings

| # | Finding | Severity | Status |
|---|---|---|---|
| 1 | Every listening port was reachable from the network, including test and debug listeners. | Medium | **Fixed:** inbound firewall with an allow list in `system.cfg`; unlisted SYNs are dropped without an RST, so a port scan learns nothing |
| 2 | Anyone at the console got a root shell; there were no users. | High (server) | **Fixed:** `login`, PBKDF2 password hashes, per-process uid; no shell before login in console and server mode |
| 3 | The first version of the root-only file check compared names exactly, but FAT is case-insensitive: `/disk/SHADOW` would have bypassed it. Found during this review. | High (bypass) | **Fixed** before release: case-insensitive comparison after path normalisation; unit test with `SHADOW`, `./x/../shadow` and `System.CFG`, plus the server test |
| 4 | `spawn` could open a root-only file as a program image. It leaked nothing (the ELF check fails), but it was a read path without the check. | Low | **Fixed:** `spawn` applies the same read check as `open` |
| 5 | The user stack and the mmap area were at the same address in every process, so exploit addresses were known in advance. | Medium | **Fixed:** ASLR for both (28 and 20 bits of entropy); test across three runs |
| 6 | Password guessing at the console had no cost. | Low | **Mitigated:** 2 s delay after each failure, logged to the audit log; the same PBKDF2 work for unknown user names (no user-name oracle by timing) |
| 7 | "unrestricted" (all capabilities, no write roots) was the only test for admin rights, so a non-root user with an unconfined sandbox would have counted as admin. | Medium | **Fixed:** `is_admin` now also needs uid 0 (power, kill) |

## Remaining risks (accepted for now)
- **Program images are not position-independent:** code and data are at fixed addresses, so ASLR does not cover them yet. A PIE build of user space is the next step.
- **No file owners or permissions** apart from the three root-only files (roadmap phase 4).
- **Offline attacks:** the FAT disk is readable by anyone who holds it. PBKDF2 with 20 000 rounds is low by current guidance (OWASP suggests 600 000) but was chosen for speed under emulation. The round count is stored per hash, so it can be raised without a migration.
- **No login in desktop mode**, and init's services run as root.
- **No setuid programs:** only root can change passwords.

## Metrics
- Tests: 89 kernel tests, 22 server-mode checks, 7 USB checks, and host checks of the disk (no plaintext password in `SHADOW`).
- New `unsafe`: none in this phase (firewall, uid, ASLR and crypto are safe Rust).
