# ADR 0021 A trusted consent channel between agents and the person

**Status:** Accepted (2026-11-23)

**Context:** The AI assistant asks before sensitive steps (`confirm` in `/etc/ai/policy`). Until 0.15.0 it printed `Allow? [y/N]` in its own terminal and read the answer from its own input. On the desktop that is weak: the question is drawn by the asking program, so a compromised or malicious agent could print a misleading question, or answer itself.

**Decisions:**
- **The kernel carries the question.** `consent_ask` (50) blocks the caller. The kernel attaches what the program cannot forge: pid, program name, user id and sandbox capabilities. The text stays the program's own words and is shown as such.
- **Only the display owner can see and answer.** `consent_next` (51) and `consent_reply` (52) work only for the process that holds the framebuffer. Sandboxed agents run without the `DISPLAY` capability, so they can never hold it, and a process can never ask itself (`ENOENT`).
- **Refuse by default.** A request is refused when nobody answers within two minutes, when the desktop exits, or when the asking process is killed. On the desktop, Enter and Esc refuse; allowing needs a mouse click, and the button is inactive for the first 0.8 s so a click meant for something else cannot approve a request that just appeared.
- **Everything is audited.** The question, the answer and any refusal by time-out are written to the kernel audit log. `audit_read` (53) lets the desktop (or root) read the newest lines to show them in Activity, the Agents hub and notifications.
- **Text console still works.** Without a desktop, `consent_ask` fails with `ENOENT` and the assistant asks on its terminal as before.

**Consequences:** The desktop must poll `consent_next` (cheap; once per frame). The channel is general: any future agent or service can use it, not only `/bin/ai`.

## Addendum (0.17.0): session grants and previews
- **A grant is kept by the kernel, not by the agent.** A request may name a scope (`tool:place`, e.g. `write_file:/tmp`). Answered "Allow for 10 min", the kernel records (pid, scope, expiry); later requests of that process with that scope are allowed at once and audited as `consent allowed by session grant`. The agent cannot create, extend or widen a grant: it can only ask. Grants end after 10 minutes, when the process exits, or when the person revokes them in the Agents hub (`consent_grants` 54, `consent_revoke` 55).
- **Scopes are directories, not single files,** so "write in /tmp for 10 minutes" means one question instead of many. A request without a scope can only be allowed once.
- **The preview is read by the desktop.** A request may carry details (the new content of a file). The desktop reads the current file from the disk itself and shows the difference (removed lines red, added lines green). What the program claims about the change is never shown as the current state.
