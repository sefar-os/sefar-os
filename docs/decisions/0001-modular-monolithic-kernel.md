# ADR 0001 Modular Monolithic kernel

**Status:** Accepted (2026-11-14)

Kernel services run in ring 0, split into compile-time modules. Simpler and faster for MVP; driver faults can crash the kernel, mitigated by using QEMU devices first.
