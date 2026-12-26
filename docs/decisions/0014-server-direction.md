# ADR 0014 Server direction: httpd, service manager, interrupt-driven network

**Status:** Accepted (2026-11-15)

**Context:** the project is positioning Open OS as a small, auditable appliance server (plus education and research). That calls for a real network service, supervision of services, and network latency that is not tied to the 10 ms tick.

**Decisions:**
- **`/bin/httpd`** follows the inetd model: the listener accepts a connection and spawns a worker process with the connection as stdin/stdout. Workers are isolated from each other and run with no capabilities; the listener keeps NET + SPAWN. It serves GET/HEAD for static files, directory listings and `/status` (JSON). The web root is `/disk/www` if present, otherwise `/etc/www`. Up to 16 concurrent workers, then 503.
- **`init` service manager:** reads `/etc/services`, starts each entry, and restarts it if it exits (at most 5 times). The session (desktop, falling back to the shell) is supervised the same way.
- **Loopback:** packets to 10.0.2.15 or 127.0.0.0/8 are queued and handled in the next poll.
- **Network interrupts:** MSI-X (PCI capability 0x11) routes the virtio-net RX queue to vector 0x30. The handler wakes `netd` and reschedules at once.
- **Wait queues** (`sched::WaitQueue`): register and sleep with interrupts off, so no wake-up is lost. Blocking socket calls wait for network events instead of sleeping for 10 ms.
- **Timing:** a TSC microsecond clock, calibrated against the PIT. `ping` now returns µs (ABI v0 change).

**Measurements** (QEMU TCG on Apple Silicon, release kernel, `scripts/bench-http.py`):

| | polling every 10 ms | MSI-X + wait queues |
|---|---|---|
| one request from the host (median) | 18.7 ms | **2.9 ms** |
| 8 parallel clients | 204 req/s | **264 req/s** |

Correction: the first version of this ADR reported gains measured while `netd` was still polling, because the change that makes it wait on the interrupt queue had not been applied. The table above is measured with the fix (commit after 0f4fd21).

A request over loopback takes about 30 ms with the debug kernel. Most of it is the per-request worker spawn, the price of process isolation. A pre-forked worker pool would remove it if latency matters.

**Not done:** TX completion interrupts (TX is still reclaimed synchronously), interrupts for virtio-blk, `poll`/`epoll` for event-driven single-process servers, and a `kill` syscall (a test server cannot be stopped).
