# Open OS System Call ABI v0 (unstable)

**Status:** unstable. It may change without notice until v1. Any change must be recorded here.

## Convention (x86-64)
| Item | Register |
|---|---|
| Instruction | `syscall` |
| Number | `rax` |
| Arguments 1–6 | `rdi`, `rsi`, `rdx`, `r10`, `r8`, `r9` |
| Return | `rax`; values `-4095..-1` are `-errno` |
| Clobbered | `rcx`, `r11` (by the CPU); all other registers preserved |

## Memory layout (per process)
| Range | Use |
|---|---|
| `0x0000_0000_0000_0000` page | never mapped |
| `0x0000_0000_0040_0000` | program image (read + execute) |
| `0x0000_7fff_fffe_f000 – 0x0000_7fff_ffff_f000` | stack, 64 KiB (read + write, NX) |
| `>= 0x0000_8000_0000_0000` | kernel; any access faults |

## Calls implemented
Paths are absolute UTF-8 strings passed as (pointer, length), at most 4096 bytes. Each component is at most 255 bytes, and `.` and `..` are resolved.

| # | Name | Arguments | Returns | Notes |
|---|---|---|---|---|
| 0 | `exit` | `code: i64` | does not return | closes all descriptors |
| 1 | `write` | `fd, buf, len` | bytes written | at most 64 KiB per call; may block on a full pipe |
| 2 | `read` | `fd, buf, len` | bytes read; 0 = end of file | console and pipes block; Ctrl+D on the console = EOF |
| 3 | `open` | `path, len, flags` | fd | flags: 1 READ, 2 WRITE, 4 CREATE, 8 TRUNCATE, 16 APPEND |
| 4 | `close` | `fd` | 0 | |
| 5 | `yield` | none | 0 | |
| 6 | `sleep_ms` | `ms` | 0 | clamped to 1 hour |
| 7 | `spawn` | `path, len, args, args_len, stdin, stdout` | pid | args: NUL-separated bytes (argv[0] first); stdin/stdout: a caller fd, or `u64::MAX` to inherit 0/1; stderr is always inherited |
| 8 | `wait` | `pid, *code` | 0 | direct children only (otherwise ECHILD). Writes an i64 exit code if `code` is non-null |
| 9 | `stat` | `path, len, *out` | 0 | out = `{kind: u64 (1 file, 2 dir, 3 device), size: u64}` |
| 10 | `readdir` | `path, len, buf, buf_len` | bytes | one line per entry: a kind char (`d`/`f`/`c`) followed by the name; `ERANGE` if the buffer is too small |
| 11 | `pipe` | `*fds` | 0 | writes `[read_fd, write_fd]` as two u64 |
| 12 | `getpid` | none | pid | |
| 13 | `sysinfo` | `*out` | 0 | 7 × u64: uptime_ms, mem_total_kib, mem_free_kib, kernel_heap_used, threads, processes, cpus |
| 14 | `unlink` | `path, len` | 0 | file or empty directory |
| 15 | `mkdir` | `path, len` | 0 | |
| 16 | `ps` | `buf, len` | bytes | thread table as text, EPERM in a sandbox |
| 17 | `fb_acquire` | `*out` | 0 | maps the framebuffer at `0x2000_0000_0000` and grabs input; out = 8 × u64: addr, width, height, pitch, bpp, red/green/blue shift; `EBUSY` if already owned |
| 18 | `input_poll` | `buf, max` | count | non-blocking; 16-byte events `{kind u32, a u32, b i32, c i32}`. Key (kind 1): a = char, b = key code (1 enter, 2 backspace, 3 tab, 4 esc, 5–8 arrows, 11 home, 12 end, 13 delete, 14–15 page up and down, 19 print screen, 100+n Ctrl+letter), c = 1 and what was held (`HELD_*` in `libsefar::sys`). Mouse (kind 2): a = buttons (bits 0–2), bit 7 (`MOUSE_OWN_PIXELS`: a tablet went from one place on the screen to another, b and c count its own pixels) and, from bit 8, what was held on the keyboard (`HELD_*`), b = dx, c = dy (down positive) |
| 19 | `mmap_anon` | `bytes` | address | zeroed read/write memory in `0x1000_0000_0000..+1 GiB` |
| 20 | `fd_ready` | `fd` | 0/1 | 1 if `read` would not block |
| 21 | `fb_release` | none | 0 | give the screen and input back to the text console (also done at exit) |
| 22 | `dup2` | `old, new` | new | `new` < 64 |

| 23 | `socket` | `kind` | fd | 1 = TCP, 2 = UDP |
| 24 | `connect` | `fd, ip, port` | 0 | TCP; blocks up to 15 s |
| 25 | `bind` | `fd, port` | port | UDP; 0 = ephemeral |
| 26 | `listen` | `fd, port` | 0 | TCP |
| 27 | `accept` | `fd, *peer` | new fd | blocks; peer = `[ip, port]` as two u64 |
| 28 | `sendto` | `fd, buf, len, ip, port` | bytes | UDP; at most 1472 bytes |
| 29 | `recvfrom` | `fd, buf, len, *addr` | bytes | UDP; blocks |
| 30 | `ping` | `ip, seq, timeout_ms` | rtt µs | ICMP echo; TSC-timed (changed from ms in 0.6) |
| 31 | `netinfo` | `*out` | 0 | 11 × u64: ip, mask, gateway, dns, mac, rx, tx, dropped, up, device interrupts, firewall drops |

| 32 | `sandbox` | `keep_caps, roots, roots_len` | remaining caps | caps: 1 write, 2 net, 4 spawn, 8 display; roots = NUL-separated absolute dirs (0 length = unchanged); narrow-only, inherited by children |
| 33 | `audit` | `msg, len` | 0 | adds a line to the kernel audit log, tagged by the kernel with pid and name (max 512 bytes) |

| 34 | `kill` | `pid, flags` | count | flags 0: kill `pid`; 1: kill all its descendants. The target exits with code -9 at its next syscall return, timer tick in user mode, or blocking wait. Allowed for your own descendants; unrestricted processes may kill any process not started by the kernel. `init` can never be killed |
| 35 | `console_leader` | none | 0 | the unconfined shell on physical stdin claims Ctrl+C while graphical input is free. A live claim returns EBUSY to other processes |

| 36 | `power` | `op` | does not return | 0 = power off (ACPI S5), 1 = restart; unrestricted processes only |

| 37 | `getrandom` | `buf, len` | bytes | up to 4096 bytes from the kernel ChaCha20 CSPRNG (seeded by RDRAND) |
| 38 | `clock` | `*out` | 0 | 3 × u64: Unix seconds, microseconds, local UTC offset in seconds |
| 39 | `getuid` | — | — | the caller's user id (0 = root) |
| 40 | `setuid` | uid | — | 0; `EACCES` unless the caller is root (one-way: nobody becomes root again) |
| 41 | `thread_spawn` | `entry, stack_top` | thread id | a new thread in the caller's address space starts at `entry` with `rsp = stack_top` (both in user space); at most 64 threads per process |
| 42 | `thread_exit` | `code` | does not return | ends the calling thread; when the main thread exits (`exit`), all others are stopped |
| 43 | `thread_join` | `tid` | 0 | waits for a thread of the same process; `ESRCH` for an unknown id or the caller itself |
| 44 | `poll` | `*fds, n, timeout_ms` | bitmask | `fds` is an array of `n` ≤ 64 u64 descriptors; bit *i* set when `fds[i]` is ready to read; 0 after the timeout |
| 45 | `shm_open` | `name, len, size` | fd | opens (or creates, with `size` bytes, max 16 MiB) a named shared-memory object in the calling UID’s namespace. Needs `FS_WRITE`; it lives while any fd or mapping holds it |
| 46 | `mmap_fd` | `fd, *len_out` | address | maps a file: shared memory is mapped shared (writable); other files as a private copy (max 64 MiB). The length is stored at `len_out` if it is not 0 |
| 47 | `chmod` | `path, len, mode` | 0 | set the mode bits (owner `rwx` = bits 8-6, others = bits 2-0; group bits are ignored). Owner or root; needs `FS_WRITE` |
| 48 | `chown` | `path, len, uid` | 0 | give `path` to `uid`; root only |
| 49 | `perm` | `path, len, *out` | 0 | Subject to sandbox read policy. Returns owner uid and mode as two u64 values. Paths without an entry: root, `0755` (directory) or `0644` |
| 50 | `consent_ask` | `text, len, detail, dlen, scope, slen` | 0, 1 or 2 | asks the person at the screen (the desktop's system request sheet); blocks until answered. `detail` (up to 2 KiB, e.g. a file's new content) and `scope` (e.g. `write_file:/disk/agents/assistant`) may be 0. The kernel adds the caller's pid, name, uid and sandbox capabilities. Returns 0 refused (also after 2 minutes, or when the desktop exits), 1 allowed once, 2 allowed for the session: then, for 10 minutes, requests of the same process with the same scope return 2 at once (audited). `ENOENT` when no desktop runs or the caller owns the display itself |
| 51 | `consent_next` | `*buf, len` | bytes | display owner only: the oldest unanswered request as 8 × u64 (id, pid, uid, caps, then the lengths of name, text, detail, scope) followed by those four strings; 0 when none |
| 52 | `consent_reply` | `id, answer` | 0 | display owner only: 0 refuse, 1 allow once, 2 allow for the session (only when the request has a scope) |
| 53 | `audit_read` | `*buf, len` | bytes | display owner or root: the newest kernel audit-log lines that fit (at most 16 KiB) |
| 54 | `consent_grants` | `*buf, len` | bytes | display owner only: session grants in force, one per line: `pid seconds-left scope` |
| 55 | `consent_revoke` | `pid` | 0 | display owner only: withdraw every session grant of `pid` |

**File permissions** (since 0.13.0): `open`, `spawn`, `readdir`, `stat`, `mkdir` and `unlink` also check owner and mode. Every directory on the way needs `x`, reading needs `r`, writing `w`, and creating or deleting needs `w` and `x` on the directory. Root (uid 0) passes every check. Files and directories created by a normal user are `0600` / `0700`. Paths with no entry stay readable by all, and writing them is decided by the sandbox only. Denials return `EACCES`.

IP addresses are host-order u32 values (10.0.2.2 = `0x0A000202`). `read`, `write`, `close` and `fd_ready` work on TCP sockets.

`wait` (8) takes a third argument: when it is non-zero, the call returns `EBUSY` instead of blocking.

## Process start-up
The program is a static ELF64 `ET_EXEC` for x86-64. The kernel rejects W+X segments, segments below `0x10000` or above `0x7000_0000_0000`, overlapping segments, and an entry point outside an executable segment.

At entry, `rsp` points to `argc`, followed by `argv[0..argc]`, NULL, an empty envp (NULL), and auxv `AT_NULL`. fds 0/1/2 are set by the parent; the default is the console.

## Native isolation rules

The PTY creator may nominate itself or a descendant as leader. Without a foreground process group, VINTR and VQUIT signal the leader’s children and their descendants while the leader remains in the creator’s tree. PTYs do not claim the physical console. A foreground group must contain the caller or a descendant. Group signals recheck each recipient against the selecting process.

Confined callers receive EPERM from the native thread, disk and PCI listings. A signed display driver can see its assigned PCI device only. Named shared memory is local to the process UID. A client can still give its window buffers to the compositor by passing file descriptors.

## File system layout (MVP)
| Path | Contents |
|---|---|
| `/bin`, `/etc` | from the initrd, read-only |
| `/tmp` | in-memory, writable, lost at reboot |
| `/disk` | first FAT32 disk, writable, persistent; new names must be 8.3 |
| `/dev/console`, `/dev/null` | devices |

## Errors
| errno | Name | When |
|---|---|---|
| 2 | `ENOENT` | path does not exist |
| 8 | `ENOEXEC` | not a valid executable |
| 3 | `ESRCH` | no such process |
| 4 | `EINTR` | the caller was killed during a blocking call |
| 9 | `EBADF` | unknown fd, or wrong direction (writing a read end) |
| 10 | `ECHILD` | `wait` on an unknown pid |
| 12 | `ENOMEM` | out of memory |
| 16 | `EBUSY` | screen already owned; `wait` with no-hang on a running process |
| 13 | `EACCES` | refused by the sandbox |
| 14 | `EFAULT` | the buffer is outside user space, wraps around, is not mapped, or is not writable for `read` |
| 17 | `EEXIST` | already exists |
| 20 | `ENOTDIR` / 21 `EISDIR` | wrong node kind |
| 22 | `EINVAL` | bad flags, relative path, invalid UTF-8 |
| 5 | `EIO` | disk error or corrupt file system |
| 24 | `EMFILE` | more than 64 open descriptors |
| 28 | `ENOSPC` | disk full, or file larger than 4 GiB |
| 30 | `EROFS` | write to the initrd |
| 32 | `EPIPE` | write to a pipe with no readers |
| 34 | `ERANGE` | buffer too small |
| 36 | `ENAMETOOLONG` | path or name too long; on FAT, also a non-8.3 or mixed-case name |
| 38 | `ENOSYS` | unknown syscall number |
| 39 | `ENOTEMPTY` | removing a non-empty directory |
| 88 | `ENOTSOCK` | socket call on a non-socket fd |
| 98 | `EADDRINUSE` | port taken |
| 101 | `ENETUNREACH` | no network device |
| 104 | `ECONNRESET` | peer reset the connection |
| 106 | `EISCONN` / 107 `ENOTCONN` | wrong socket state |
| 110 | `ETIMEDOUT` | no answer (connect, ping, retransmissions) |
| 111 | `ECONNREFUSED` | nothing listening |
| 113 | `EHOSTUNREACH` | no ARP reply from the next hop |

## Faults
A CPU exception in ring 3 kills only the faulting process. Its exit code becomes `-1000 - vector`, for example `-1014` for a page fault and `-1013` for a general protection fault.

## Installing and updating the system
| Nr | Name | Arguments | Returns | Notes |
|---|---|---|---|---|
| 57 | `install` | `disk, sectors, flags` | 0 | administrators' unrestricted programs only. Flag bit 1 (value 2): update the Sefar OS on that disk to the running system's version, from USB; the accounts, settings and files stay. Without it the disk is erased and installed anew |
| 90 | `system_update` | `fd` | 0 | the same programs only: update the running system from an open `.update` file (`crates/system-update`), signed with the system's key |

Both ask in the desktop's system request sheet, when a desktop runs, and are
written to the audit log. The program that owns the screen may not call them.
Errors of an update: `EACCES` not signed with the system's key, or its
description was changed; `EINVAL` a file in it is damaged; `EEXIST` the same or
a newer version is there; `ENOSPC` the boot partition holds one version only
(update from USB); `ENODEV` no Sefar OS there; `EPERM` refused; `ENOSYS` it
needs a newer boot loader (update from USB); `EBUSY` another one is running.
Nothing starts differently until the new version is written and read back.

## Calls described in another document
| Nr | Name | Arguments | Returns | Notes |
|---|---|---|---|---|
| 82 | `arch_prctl` | `0x1002, address` or `0x1003, &u64` | 0 | sets or reads the thread pointer of C programs: `docs/abi/sefar-c-v1.md` |
| 83 | `futex` | as Linux's | as Linux's | waiting on a word of memory, for C programs: `docs/abi/sefar-c-v1.md` |
| 84 | `spawn_fds` | a program and (parent fd, child fd) pairs | pid | starts a program with exactly these files open: `docs/abi/sefar-c-v1.md` |
| 85 | `spawn_worker` | as `spawn_fds` | pid | the same, with every capability dropped first and only the program's own files to read: the processes that show web pages |
| 86 | `gpu` | `version, operation, …` | depends on the operation | the graphics interface: `docs/abi/sefar-gpu-v1.md` |
| 88 | `jit_view` | `0` run it, `1` write it, `2` may I? | 0 or 1 | how this thread sees the process's region for compiled code; never both ways at once: `docs/abi/sefar-c-v1.md` |

## Native C extensions

Calls 82 through 85 and the separately numbered C extensions are documented
in [Sefar C ABI v1](sefar-c-v1.md). The ELF note version is independent
of this document's revision. The kernel rejects unknown OpenOS versions.

## Linux programs
An ELF program without the `OpenOS` note (see below) uses the Linux x86-64 system-call numbers and structure layouts instead of this table. The supported calls are listed in `docs/linux-compat.md`. Open OS programs are marked by an ELF note in a `PT_NOTE` segment: name `OpenOS`, type 1, a 4-byte descriptor holding the ABI version (1). libopen's `entry!` macro adds it.
