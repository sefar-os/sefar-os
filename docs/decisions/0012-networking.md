# ADR 0012 Networking: in-kernel IPv4 stack, polled virtio-net

**Status:** Accepted (2026-11-15)

- **Device:** legacy VirtIO-net (QEMU `disable-legacy=off,romfile=`). The option ROM is disabled because OVMF's iPXE stack used enough of the 128 MiB that Limine could no longer load the kernel. There are 64 RX and 64 TX buffers of 2 KiB in contiguous DMA memory. The device is polled by a `netd` kernel thread every timer tick, so latency has a 10 ms granularity. Moving to interrupts is future work.
- **Stack:** written from scratch.
  - Ethernet and ARP (cache, request and reply).
  - IPv4 without fragments or options, with TTL 64 and DF set.
  - ICMP echo, both answering and pinging.
  - UDP with per-port queues.
  - TCP: active and passive open, in-order receive, go-back-N retransmission with RTO from 500 ms up to 4 s and 8 retries, FIN/RST handling, and peer flow control. The MSS option is sent.
  - Not implemented: out-of-order reassembly, SACK, window scaling, congestion control, IPv6, DHCP.
- **Configuration:** static and matching QEMU user networking: 10.0.2.15/24, gateway 10.0.2.2, DNS 10.0.2.3.
- **Sockets** are file descriptors (`read`/`write`/`close` work), plus syscalls 23–31: socket, connect, bind, listen, accept, sendto, recvfrom, ping and netinfo. DNS and HTTP are user-space code (`libopen::net`, `/bin/host`, `/bin/http`), as the blueprint requires.
- **Locking:** one sleeping `Mutex` around the stack; the device has its own lock. Order: net → device → spin locks.
- **Security notes:** packets are untrusted and every length is checked before use. Initial sequence numbers come from the tick count plus a counter, so they are predictable and fine for a lab, not for an untrusted network. There is no firewall, and ports below 1024 are not restricted.
- **Tests** run against host peers (`scripts/net-helper.py`): UDP and TCP echo, HTTP, a fake DNS server, and a host client that reaches a guest TCP server through a QEMU port forward. They need no internet access.
