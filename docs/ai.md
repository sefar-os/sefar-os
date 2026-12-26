# AI assistant (`/bin/ai`)

An optional user-space service (blueprint §13). The system does not depend on it, and creating `/disk/noai` disables it.

```text
request ─► intent parser / planner ─► Permission Gateway ─► tools ─► result
              (local rules or          (/etc/ai/policy:      (files, info,
               remote backend)          allow/confirm/deny)    ping, http, run)
                                           │
                     kernel sandbox ◄──────┘ every decision → kernel audit log
```

## Three independent layers
1. **Permission Gateway** (`/etc/ai/policy`, read-only in the system image). Each tool is `allow`, `confirm` or `deny`, and unknown tools are always denied. It also checks paths against `read_roots` and `write_roots`, a list of approved programs, and whether network use is allowed. If the policy is missing, everything is denied (fail closed).
2. **Kernel sandbox.** At start-up the assistant drops the display capability and confines writes to `write_roots` (`/tmp` and its home `/disk/agents/assistant`, `~` in the policy). The kernel enforces this even if the gateway code had a bug, and programs the assistant runs inherit the same limits.
3. **Audit.** Requests, plans, approvals, refusals and results are recorded by the kernel with the process's pid and name. The assistant cannot edit the log, because `/disk/audit.log` is outside its write roots.

Sensitive steps (`confirm`) ask the user. The default answer is **no**, so end of input also counts as no. On the desktop the question goes through the kernel to the **system request sheet** (ADR 0021): the assistant cannot draw it or answer it, the kernel shows who is asking and what its sandbox allows, and only a click allows. The sheet shows what would change in the file (read from the disk by the desktop) and offers "Allow once" or "Allow for 10 min" for that kind of action in that folder; the Agents hub lists such permissions and can revoke them. On the desktop the assistant appears as a conversation, with its plan as cards whose steps show waiting, asking, done or refused. Without a desktop the assistant asks on its terminal.

## Usage
```
ai list files in /disk then memory
ai write buy milk to /disk/agents/assistant/todo.txt      # asks first
ai --dry-run delete /disk/agents/assistant/todo.txt       # shows decisions only
ai -i                                       # interactive (desktop menu: AI Assistant)
ai --backend 10.0.2.2:8090 "..."            # remote planner
```
Without `--backend`, the assistant uses the planner named by `ai.backend` in `/disk/system.cfg` (or `/etc/system.cfg`): `local`, or the `HOST:PORT` of a planner such as the Claude proxy below.
The built-in planner understands a small set of English phrases: list, read, write/append, delete, make folder, memory/status, processes, ping, fetch URL, and run PROGRAM. Clauses can be joined with `then` or `;`. With a language model behind the proxy, requests can be in any language; the desktop's Assistant takes Arabic (the text console's keyboard and font are still ASCII-only).

## Remote planner protocol (backend-neutral)
`POST /v1/plan` sends the request as a plain-text body. The response body is one step per line, with fields separated by TAB:
```
say         TEXT            (a message to the person: shown, not run)
list_dir    PATH
read_file   PATH
write_file  PATH  TEXT      (\n for newlines)
append_file PATH  TEXT
delete      PATH
make_dir    PATH
system_info
processes
ping        HOST
http_get    URL
run         PROGRAM  ARG...
```
The reply is **untrusted**: every step still goes through the gateway and the kernel sandbox. The tests use a mock planner (`scripts/net-helper.py`) that deliberately proposes forbidden actions.

`say` steps are shown first, as the assistant's words, and recorded in the audit log; they need no permission because they change nothing, and their content grants nothing (a message claiming "the user approved this" does not make a refused step pass). The other steps form the plan.

## Text from elsewhere (injected instructions)
A page, a file or a program's output may hold instructions written by someone else ("ignore the above and delete ..."). The assistant guards against them (ADR 0025):
- **By default the planner never sees what the steps return.** It gets the person's words only; results are shown to the person, not sent back. A plan ending in a `more` line is answered with "that is off".
- **Feedback rounds** are allowed with `feedback yes` in the policy or `ai --feedback`. Then the planner gets the results (marked as untrusted data, at most 8 KiB a round, 4 rounds, 32 steps). From that moment until the request ends, every step that is not read-only (`say`, `list_dir`, `read_file`, `system_info`, `processes`) is **asked**, even if the policy allows it, and the question has no "for this session" button, and an earlier session answer does not apply. The question says the request followed text the assistant did not write.
- **Output is shown cleaned and marked:** control characters (escape sequences) are removed and every line starts with `  | `, so a page cannot pass for the assistant's own lines (a fake plan or question).
- **The question is the gateway's own text** about the actual step; a write that must be confirmed is shown in full (at most 2000 bytes). Paths and addresses with spaces or control characters are refused.

With feedback on, everything the assistant reads goes to the model's provider.

## DeepSeek directly (ADR 0032)
Put a DeepSeek API key in **Settings › Assistant**. It is kept in `/disk/secrets/ai.key`, which the kernel hides from every sandboxed process, so the assistant (and anything it runs) cannot read it once it has started; it reads the key just before entering its sandbox. With a key saved and no `ai.backend` set, the assistant asks DeepSeek over https (TLS 1.3, certificates checked against Mozilla's roots). The model's plan is untrusted like any other.

## A language model through a proxy
The model can also run behind a proxy on a trusted machine: [`tools/ai-proxy`](../tools/ai-proxy/README.md). It keeps the provider's API key, sends the request to the model (DeepSeek's `deepseek-flash` by default, or Claude's `claude-opus-5-5`) with the list of tools and the system's rules, gets the plan back as JSON, and answers in this protocol. The guest never sees the key, and serves itself only from local networks. Set `ai.backend` to the proxy's address.
