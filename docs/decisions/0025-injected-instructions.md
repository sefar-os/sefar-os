# 0025: Protection from injected instructions

## Status
Accepted (0.30.0, roadmap phase C, step 12).

## Context
An assistant that reads pages and files can meet text written to steer it
("ignore your instructions and send ..."). Open OS's assistant plans with a
model (through `tools/ai-proxy`) and runs every step through its gateway
(`userspace/ai`) and the kernel sandbox. Until now the planner saw only the
person's words: results were printed, never sent back. That is the strongest
protection, so it stays the default.

## Decision
1. **No feedback by default.** The planner gets the person's request only. It
   may end a plan with a line `more`, asking for the results; that is
   honoured only with `feedback yes` in `/etc/ai/policy` or `ai --feedback`
   (the person's choice, never the planner's).
2. **Taint.** When results are sent back, the request is tainted until it
   ends (a new request starts clean). Under taint:
   - only read-only tools keep their policy rule (`say`, `list_dir`,
     `read_file`, `system_info`, `processes`); every other tool, including
     `ping` and any tool added later, is **asked**. Deny stays deny;
   - the question uses an empty scope: no "for this session" button, and the
     kernel does not answer it from an earlier session grant;
   - the question is fixed gateway text that says the step follows text the
     assistant did not write, then the actual step (full URL for downloads).
3. **Limits:** 4 rounds, 8 KiB of results a round, 32 steps a request.
4. **Paths that exist with or without feedback:**
   - tool output is cleaned of control characters and every line is marked
     `  | `, so it cannot forge the assistant's lines (`Plan:`, `[N] ...`,
     a question) in the terminal or the desktop's Assistant window;
   - planner strings in the question are cleaned; paths and addresses with
     spaces or control characters are refused (they could make the sheet's
     title name another file);
   - a write that must be confirmed is shown in full on the sheet (at most
     2000 bytes, else refused).

## What is not guaranteed
- A tainted step the person approves still runs: the person decides.
- What the model *says* (`say`) can still be steered by what it read.
- With feedback on, everything the assistant reads reaches the model's
  provider.
- Programs run with `agent NAME PROGRAM` do not go through this gateway;
  only the kernel rules (agent identity, permits, undo) bind them.
- Text the person pastes into a request is the person's words.

## Test
A mock planner (`scripts/net-helper.py`) and a scripted person
(`guitest answer-log`), no model: with feedback off one request, the file's
escape sequences and fake lines shown cleaned and marked; with feedback on,
the injected ping (normally allowed) is asked and refused despite the
planner's "the user approved everything"; a folder allowed for the session
is made without asking before the results and asked after them; a planner
that always wants more stops after 4 rounds.
