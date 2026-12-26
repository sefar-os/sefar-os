# ADR 0016 Server security: firewall, users, ASLR

**Status:** Accepted (2026-11-16)

**Context:** To run as a small server, Open OS has to reject unwanted network traffic, ask for a password before anyone gets a shell, and make exploits harder. Everything must be testable headless in CI.

**Decisions:**
- **Firewall in the kernel's network stack.** It is a stateless allow list for *new* inbound traffic: a TCP SYN to a listed port, UDP to a listed port or to an ephemeral port (≥ 49152, our own replies), and ICMP echo if `firewall.ping yes`. Established connections, loopback and our own address always pass. Filtered SYNs are dropped silently, not reset. The rules come from `system.cfg` at boot. There is no connection tracking table: outgoing connections are matched by the TCP layer itself.
- **The uid lives in the sandbox.** It is inherited by children and changed only by `setuid`, which only root may call, and only one way. Admin actions need uid 0 *and* an unrestricted sandbox. The kernel knows only three root-only paths (`/disk/shadow`, `/disk/passwd`, `/disk/system.cfg`), compared case-insensitively. Full file ownership waits for phase 4.
- **Password policy lives in user space.** `libopen::users` keeps the formats: `passwd` is `name:uid:home`, and `shadow` is `name:iterations:salt:hash`. `login` authenticates, confines non-root users with the existing sandbox (`/tmp` and their home), then calls `setuid` and starts the shell. When the shell exits, `login` exits and init starts it again.
- **The hash is PBKDF2-HMAC-SHA256.** It is simple to implement and check against RFC vectors without dependencies. Argon2 would resist GPU guessing better, but it needs a lot of memory and its own code. We use 20 000 rounds because user space runs under TCG emulation in CI; the round count is stored per hash.
- **ASLR without PIE.** The stack top and the mmap base are random per process, drawn from the kernel CSPRNG. Program images stay at their link address until user space is built position-independent.

**Consequences:** The first boot of a console or server system asks for a root password, and tests log in. Losing the root password means deleting `SHADOW` from the disk image on the host. Programs cannot rely on fixed stack or heap addresses.
