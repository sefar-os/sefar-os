# 0023: Permits for a task, for a limited time

## Status
Accepted (0.28.0, roadmap phase C, step 10).

## Context
An agent (ADR 0022) writes only in its home and, if its policy allows, `/tmp`,
and has no network unless its sandbox has `NET`. A task often needs a little
more for a short while: write in one other folder, or reach one address.
Giving the agent that for good is too much; asking for every file is too
noisy.

## Decision
A **permit** is a right the person gives one agent (its uid) for a limited
time, kept and checked by the kernel:

- `write:PATH[@SECS]`: write, make and delete under `PATH` (the folder and
  what is inside it, not `PATHX`). The root `/` is refused.
- `net:A.B.C.D:PORT[@SECS]`: a socket, and `connect`/`sendto`/`sendmsg` to
  that address and port only. Binding and listening still need `NET`.
- `SECS` defaults to 600 and is at most 3600; 0 is refused.

Rules:
- **Only the person grants.** A permit is asked through the consent sheet
  (`consent_ask`), which only the display owner can answer. With no desktop
  (server mode) the request fails and nothing is granted.
- **Checked at use, with the monotonic clock.** Each write and each network
  call checks the permit's end against `time::ticks()`; an expired permit is
  removed. No timer is needed and the wall clock cannot extend it.
- **Every path is covered:** the sandbox's `check_write` (native and Linux
  calls go through it), native `socket`/`connect`/`sendto`, and Linux
  `socket`/`connect`/`sendto`/`sendmsg`.
- **Files opened while the permit is valid stay usable** after it ends, like
  an fd opened before `chmod`: rights are checked at open. Writing a new file
  or opening again is refused. This is stated, not hidden.
- An existing matching permit answers a new request without asking again.
- The desktop shows a permit on each of the agent's running programs with the
  minutes left; "revoke" on the card withdraws that agent's permits too.
  Grants and the end of a permit are in the audit log.

## Consequences
- Tested with a hostile agent and a scripted answerer (no model): nothing
  before the grant, refusals stick, the folder boundary, the port boundary,
  the whole disk and over an hour refused, everything refused after two
  seconds, and no permit without a desktop.
- Not done: the assistant does not ask for permits yet; the network permit
  takes an IPv4 address, not a name.
