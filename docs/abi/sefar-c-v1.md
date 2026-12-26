# Sefar C ABI v1 on x86-64

## Selection and compatibility

The native executable has a PT_NOTE entry with name `Sefar\0` (7 bytes),
type 1 and a little-endian 32-bit descriptor of 1. Both libsefar and the
Sefar relibc crt0 emit this note. An unsupported descriptor returns
`ENOEXEC`. The ELF OSABI byte alone does not choose the decoder.
The note is a calling convention marker. It grants no permissions.

An unmarked executable enters the Linux compatibility decoder on the
normal kernel. The `native-only` kernel rejects it at image load.
The native decoder never adds or subtracts a Linux syscall offset.
Rebuild early C binaries that used the experimental 1000-offset interface.
Keep existing v1 numbers stable and allocate new numbers for new operations.
A future incompatible layout needs a distinct ELF version and loader support.

## Registers and numbers

Use the x86-64 `syscall` instruction with the number in RAX and up to six
arguments in RDI, RSI, RDX, R10, R8 and R9, in order. RCX and R11 are
clobbered. RAX returns the result or a negated errno. The relibc C
`syscall()` wrapper translates errors to -1 and sets thread-local errno.
Undefined numbers
return `-ENOSYS`. The Sefar PAL translates errors for C library callers.

The [number table](../../ports/relibc/overlay/sefar-sc/src/abi.rs) is the
normative source for the kernel, sefar-sc and generated `sys/syscall.h`.
The kernel checks the core entries against [libsefar's ABI](syscalls-v0.md)
at compile time. Do not mix generated headers from different sysroots.

| Range | Contract |
| --- | --- |
| 0–81 | Existing core ABI including write 1, read 2, spawn 7 and getpid 12 |
| 67 | UNIX, a core call; operation 5 (socket) returns the pid of the process that made the connection |
| 82 | ARCH_PRCTL with operation 0x1002 to set the user FS base or 0x1003 to read it into a u64 |
| 83 | FUTEX with address, operation, value, timeout, second address and comparison value, subject to the supported operations |
| 84 | SPAWN_FDS with path, path length, arguments, argument length, descriptor pair array and pair count |
| 85 | SPAWN_WORKER with the SPAWN_FDS argument format and no implicit file descriptors |
| 86 | [GPU v1](sefar-gpu-v1.md) with version, operation, scanout generation, a, b, zero |
| 87 | AUDIO_HDMI, the sound output (administrator or the display owner) |
| 88 | JIT_VIEW with operation: 0 this thread may run compiled code, 1 this thread may write it, 2 may this process compile (1 or 0) |
| 89 | MIC with operation: 0 ask the person (text, length), 1 is there an input; for the sound service only: 2 start for a pid, 3 read (buffer, length), 4 stop |
| 256–295 | File and directory operations, descriptor management and pipes |
| 296–306 | Polling, select, epoll and eventfd |
| 307–311 | Clocks and sleep |
| 312–332 | Identity, resource limits, threads, exit and signals |
| 333–347 | Sockets and message passing |
| 348–352 | Virtual memory and memory-backed files |
| 353–357 | CPU affinity query, filesystem statistics, resource usage and wait4 |

## Structures, lifetime and access

Use the headers in `build/sefar-sysroot/include` generated from the pinned
[relibc port](../../ports/relibc/0001-sefar.patch). The model is little-endian
LP64. A pointer, long, size_t and off_t are 8 bytes. An int and fd are
4 bytes. A timespec has signed 64-bit seconds followed by signed 64-bit
nanoseconds. A utsname has six 65-byte fields. The native sysname is
`Sefar`. The Linux decoder preserves `Linux`. The POSIX extensions retain
compatible x86-64 argument order, flags, errno values and structure layouts
where the two decoders share implementations. This includes signal frames,
stat and socket control messages. Core operations keep their own signatures.

The kernel validates user buffers and applies the calling process's file
roots, user identity and capabilities. Native clone requires CLONE_VM and
CLONE_THREAD. Native signal calls address the caller or its own threads.
The separate core kill operation retains its authorization checks.
Spawn requires the SPAWN capability. The current PAL accepts default
spawn options, inherited standard streams and up to 64 arguments in 4096 bytes
including NUL terminators. Custom environments, file actions and attributes
are unsupported. No renderer sandbox is provided by this interface alone.

The native SPAWN call takes a UTF-8 path and byte length, a NUL-separated
argument buffer and byte length, then the parent's input and output descriptor
numbers. The child receives these as descriptors 0 and 1 and inherits stderr.
An input socket can bootstrap SCM_RIGHTS transfers to the new process.
MSG_CMSG_CLOEXEC sets FD_CLOEXEC (1) on received descriptors. This is the
flag used by F_GETFD and F_SETFD. O_CLOEXEC (0x80000) is an open flag.

SPAWN_FDS uses the same path, argument format and permission checks as SPAWN.
Each pair consists of two little-endian u32 values, parent source followed by
child destination. At most 1024 pairs are accepted. Duplicate destinations and
destinations above 1023 fail with EINVAL. Closed sources fail with EBADF.
Sources are resolved simultaneously. Unmapped standard streams retain their
original slots, including closed slots. All other unmapped slots are closed.

SPAWN_WORKER applies the existing capability restriction with a zero mask
before scheduling the new process. All descriptors, including standard
streams, require explicit mappings. It retains the child's user identity and
access through explicitly supplied handles. It may open for reading only
`/bin`, `/usr/share`, `/etc/localtime`, `/proc/meminfo`, `/dev/null`,
`/dev/zero` and `/dev/urandom`: not the person's files.

The top bit of SPAWN_WORKER's pair count lets the child compile code (below).
Bit 62 lets it use the graphics card (`docs/abi/sefar-gpu-v1.md`); both
together are refused.
The permission is not inherited by the child's own children.

The Chromium content launcher requests SPAWN_WORKER for child processes.
The C header exposes core call 34 as __NR_terminate(pid, flags). With flags
zero it marks the target for termination and wakes its threads. A restricted
worker cannot terminate its parent. The parent still needs to wait for the
child to collect its status. Chromium uses this operation in Process::Terminate.

For TCP, recvfrom and recvmsg with MSG_PEEK inspect queued data without
advancing the receive queue. An idle nonblocking connection returns EAGAIN.
The kernel reports the resolved path captured at open time for a process's
own directory and O_PATH descriptors in /proc/self/fd. This supports
relibc realpath. Renaming a file does not update an existing path snapshot.

Writable and executable page permissions cannot be combined, with one
exception that keeps the rule for every thread. A process allowed to compile
may mmap with the flag `MAP_JIT` (0x40000000, anonymous, not at a fixed
address). The kernel chooses the address in a region of its own. Pages there
may be given read, write and execute permission together, but a thread sees
them either as executable (the ordinary view) or as writable, and changes its
view with JIT_VIEW. No thread can do both at once. The kernel itself never
writes there for a system call. Other processes get EPERM.

Native
mprotect also rejects executable access to provider-owned buffers.
Memory, file and socket services are shared in
[the POSIX dispatcher](../../kernel/src/syscall/posix.rs). A number in the
table does not imply support for every flag, protocol or optional operation.

## Main thread stack bounds

Native x86-64 ELF startup provides two optional auxiliary vector entries.
`0x53460001` is the inclusive low address of the main thread stack range
and `0x53460002` is the exclusive high address. The range includes room
for stack growth. It does not describe committed pages. The C runtime
checks that the initial stack pointer is inside this interval before using
it for the main pthread. Older kernels may omit both entries. Linux ABI
startup is unchanged.

## Event and local socket interfaces

On x86-64, calls 302–304 use a 12-byte packed epoll record. The event
mask occupies bytes 0–3 and the opaque 64-bit value occupies bytes 4–11.
The C ABI retains its naturally aligned 16-byte struct. The Sefar PAL
packs individual inputs and expands output arrays in reverse order.
Call 306 creates an event counter with nonblocking, close-on-exec and
semaphore flags available through `<sys/eventfd.h>`.

For connected local sockets, `getsockopt(SOL_SOCKET, SO_PEERCRED)`
returns three 32-bit fields in order (PID, effective UID, effective GID).
The GID is zero under the current single-group model. Socket pairs capture
credentials at creation. Named connections use the listener and connecting
process credentials at listen and connect time. Descriptor passing does
not change those credentials. The copy is bounded by the caller's length.

## Mapping a shared region read-only

For a nonempty anonymous memory file, the Sefar extension
`fcntl(fd, 0x5346, 0)` returns a close-on-exec, mapping-only descriptor
for the current frames. The recipient may query its size and map the
shared pages read-only. The original writable mapping can still update
the contents. The view cannot resize the file or gain write or execute
permission through mmap or mprotect. Its lifetime is independent of the
original descriptor. The native runtime test checks visibility and both
write rejection paths.

The browser creates the backing file with call 352 and sizes it with
ftruncate. Regular temporary files use private mappings and cannot
substitute for this shared memory transport.
