# ADR 0013 AI assistant behind a Permission Gateway and a kernel sandbox

**Status:** Accepted (2026-11-15)

**Context:** the blueprint asks for an optional AI service in user space that never controls the kernel and acts only within its rights (§13, M10 acceptance). A policy check inside the assistant alone is not enough, because a bug or a compromised assistant could call syscalls directly.

**Decision:**
- Add kernel-enforced least privilege (`sandbox` syscall): capability bits plus write roots compared component by component after `.`/`..` are normalised. A process can only narrow its sandbox, never widen it, and children inherit it.
- The assistant sandboxes itself before it handles any request. The gateway in the assistant decides allow, confirm or deny from a read-only policy. The kernel audit log records everything under the process's identity.
- The planner is pluggable: a local rule-based planner (offline, deterministic, testable) or a remote planner over a small text protocol whose output is treated as untrusted.

**Consequences:** the system works with the assistant removed or disabled (tested). A real language model needs a host-side proxy until there is TLS. The sandbox is general: it already confines the fuzzer, and other services can use it.
