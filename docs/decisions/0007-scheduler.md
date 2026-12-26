# ADR 0007 Preemptive round-robin scheduler with one global lock

**Status:** Accepted (2026-11-14)

- Threads are boxed in a `BTreeMap` behind one `SpinLock`, with a FIFO ready queue. Each tick of the 100 Hz timer preempts the running thread, so the time slice is 10 ms.
- `context_switch` saves only the callee-saved registers. When a switch happens inside the timer handler, the interrupted state is already on that thread's stack.
- Switches run with interrupts off, and the scheduler lock is released before the stack swap.
- A dedicated idle thread runs `sti; hlt` and is never queued.
- A thread that exits is reaped by a later `schedule` call, because a thread cannot free the stack it is running on.
- Kernel stacks are 32 KiB, with an unmapped guard region below. An overflow faults and escalates to the double-fault IST stack.

**Revisit for SMP:** move to per-CPU run queues and the current thread in GS, and give `join` a wait queue instead of the yield loop.
