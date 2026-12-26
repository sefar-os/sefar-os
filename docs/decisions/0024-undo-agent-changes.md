# 0024: Undo an agent's changes to files

## Status
Accepted (0.29.0, roadmap phase C, step 11).

## Context
An agent (ADR 0022) with permits (ADR 0023) can change files the person
cares about. Mistakes should be easy to take back, by the person, without
trusting the agent to report what it did.

## Decision
The kernel keeps a **journal of what was there before** each agent's first
change of each path (`kernel/src/undo.rs`):

- **Where it is recorded:** in the three functions every native and Linux
  call goes through to change a file: opening for writing (which covers
  `write`, `writev`, append, `truncate` and `ftruncate` on that fd),
  deleting (`unlink`, `rmdir`), making a folder; and in `chmod`. Rename is
  not supported by the kernel (callers copy). Files mapped into memory are
  copies and are never written back.
- **What is kept:** the file's contents, owner and mode; a folder's owner
  and mode; or "nothing was there". The key is the normalised path, the
  same as for permissions (case-insensitive on `/disk`), so `C.TXT` and
  `w/../w/c.txt` are the same entry.
- **First change wins:** later changes of the same path by the same agent
  add nothing; rewriting a file a thousand times costs one copy.
- **Limits, failing closed:** 2 MiB per file, 16 MiB per agent, 64 MiB in
  all. A change whose earlier state does not fit is **refused** (and
  audited), not let through unrecorded: otherwise an agent could fill the
  journal and then destroy a file for good. Nothing is ever dropped from the
  journal to make room.
- **Later edits are not clobbered:** when anyone else (the person, root,
  another agent) later changes a path in an agent's journal, the entry is
  marked; undo leaves that path as it is and says so.
- **Only the person undoes:** listing and undoing (syscalls 59 and 60) need
  the display owner, and are refused to agents. Without a desktop (server
  mode) there is no undo. The desktop's Agents panel lists the agents with
  changes and asks for a second click before undoing.
- **Undo ends the agent's programs first**, so a file it still has open
  cannot be written after it is put back. Then the entries are applied
  newest first (a folder's files before the folder), and the audit log
  records how many were put back and how many kept.
- **Keeping changes** (0.30.1): the person can instead keep an agent's
  changes (syscall 61, "Keep" in the Agents panel): the journal forgets
  them, so they can no longer be undone and the agent's limit is free again.
- **Unreadable by agents:** the journal is kernel memory, not a file.

## What cannot be undone
- Anything sent over the network, and programs that were started.
- Changes to a path someone else changed later (kept, and listed).
- Changes through a file opened before the program became an agent.
- Everything after a restart: the journal is in memory only.
- A folder the agent made in which someone else then put files.

## Consequences
- Tested with a hostile agent and a scripted person (no model): overwrite
  300 times, mode change, delete, delete and remake, append, other
  spellings of a name, a new folder with a file, BusyBox (Linux calls), an
  over-limit change refused, the agent cannot list or undo, no undo without
  the screen, a file kept open across the undo, a file the person edited
  afterwards kept, owners and modes restored, another agent's journal
  untouched.
