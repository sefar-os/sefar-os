# 0032: The assistant calls the model's API directly

## Status
Accepted (roadmap phase E, step 18; 0.42.0). Tested in QEMU against a
stand-in for DeepSeek's API over https. Not yet tried against DeepSeek
itself from the system (that needs the person's own key), so the step is
not complete.

## Context
Without TLS, the assistant reached a language model through a proxy on a
trusted machine (tools/ai-proxy), which held the API key. With TLS (ADR
0031) the system can call the provider itself. The person chose DeepSeek
and to enter the key in Settings.

The danger is the key: the assistant reads files and runs programs for a
model, and text from elsewhere can steer the model (ADR 0025). The policy
lets it read anywhere (`read_roots /`), so a key in an ordinary file could
be read by a planned step and sent out.

## Decision
- **Where the key lives:** `/disk/secrets/ai.key`, written by Settings ›
  Assistant (typed into a field that shows only dots; mode 0600 in a 0700
  folder; the typed text is zeroed after saving). Remove deletes it.
- **The kernel hides `/disk/secrets`** from every sandboxed process: no
  open, stat, list, create, rename or delete, by any spelling (case,
  `..`). Unsandboxed programs of the person (Settings, a shell) may use it.
  The assistant reads the key at start-up, before it becomes the
  `assistant` agent and enters its sandbox; after that neither its tools
  nor the programs it runs can reach the file, whatever the model plans.
- **Choosing the planner:** `ai.backend` in system.cfg or `--backend`
  wins; otherwise a saved key means DeepSeek; otherwise the built-in
  planner. `ai.endpoint` (default `https://api.deepseek.com`) and
  `ai.cacert` (extra roots) exist for tests; system.cfg is root-only.
- **The call:** `POST /chat/completions` over TLS 1.3 with certificate
  checking (the Mozilla roots), model `deepseek-flash`, JSON output, the
  same system prompt as the proxy. The JSON plan becomes protocol lines
  and goes through the same parser, gateway, approvals and sandbox as a
  proxy's reply; unknown tools are dropped. No feedback rounds yet.
- The key is sent only to the endpoint, in the Authorization header, over
  a verified connection.

## Consequences
- No proxy needed. The person's requests (and, with feedback on, what the
  assistant reads) go to DeepSeek under DeepSeek's terms.
- Anything running unsandboxed as the person can read the key, as with
  any credential file; agents cannot.
- The proxy stays for Claude and for machines without a key.
