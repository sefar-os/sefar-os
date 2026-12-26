# ADR 0022 An identity for each agent

**Status:** Accepted (2026-12-04)

**Context:** roadmap phase C, step 9: the kernel should treat an agent as an entity with its own rights and record, and two agents must not see each other's files. Until now the assistant ran with the identity of whoever started it (usually root, confined by its sandbox), and every agent shared `/disk/ai` and `/tmp`.

**Decision:**
- An agent gets a **user id of its own** (from 100000 up), so the existing ownership rules (ADR 0016) keep agents apart: what an agent creates is private to it (0600 / 0700), in its home or in `/tmp`. All file access already goes through `perm::check` for both the native and the Linux system calls, so no new check per call is needed.
- `agent_begin(name)` (syscall 58) is the only way to become one. A process that is not an agent may call it once; an agent, and every program an agent starts, can never become another (its uid is not root, so `setuid` is refused too). The id belongs to the pair (launching user, name), kept in `/disk/agents.db` (root only), so a user can only ever become their own agents.
- Each agent has a home, `/disk/agents/NAME` (`NAME-uUID` for a non-root user's agent), made by the kernel, 0700. When the caller's writes were confined (a user's session), they become the agent's home and `/tmp`.
- **Deleting a file that has an owner needs that owner** (like the sticky bit on Linux's `/tmp`), so one agent cannot delete another's files in a shared directory. Found by the test below: before this rule, an agent could not read another's file in `/tmp` but could delete it.
- The audit log names the agent on each of its lines (`agent=NAME`).
- The assistant becomes agent `assistant` before entering its sandbox; `~` in `/etc/ai/policy` is its home. `agent NAME PROGRAM ...` runs any program as an agent.

**Tests:** a kernel test runs two agents, `alpha` and `beta`, with `beta` trying every route to `alpha`'s files: read, other case, listing, `/tmp`, delete, write into the home, BusyBox (Linux system calls), and `agent alpha` from inside `beta`. Nothing is read or changed; the refusals are in the audit log.

**Not covered yet:** root and the desktop still see everything (they are the person); agent permissions per task and time (step 10); network access is per capability, not per agent.
