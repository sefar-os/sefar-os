# ADR 0006 APIC from the start, PIT only for calibration

**Status:** Accepted (2026-11-14)

The 8259 PIC is remapped to 0xF0–0xFF and fully masked. Device IRQs are routed through the IOAPIC, using MADT overrides for polarity and trigger mode. The timebase is the LAPIC timer at 100 Hz, calibrated once over a 10 ms window with PIT channel 2.

**Why:** SMP and per-CPU timers need the APIC anyway, and the extra code compared with the PIC is small.

**Vectors:** 0x20 timer, 0x21 keyboard, 0xFF spurious (no EOI).
