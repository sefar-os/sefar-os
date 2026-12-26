# Running Linux programs

Since 0.14.0 Open OS runs **static x86-64 Linux programs** unchanged. The kernel reads each program's ELF file:
- with the ELF note `OpenOS` (every program built with libopen): Open OS system calls;
- without it: the **Linux** system-call numbers and structure layouts.

Both kinds use the same kernel objects, so the **sandbox, file permissions and audit log apply to Linux programs too**. A Linux program in a sandbox without `FS_WRITE` cannot create files, exactly like a native one.

## Build a C program
On macOS with Zig (`brew install zig`):
```bash
zig cc -target x86_64-linux-musl -static -O2 -s -fno-pie -no-pie -o hello hello.c
```
On Linux with musl (`apt install musl-tools`):
```bash
musl-gcc -static -O2 -s -fno-pie -no-pie -o hello hello.c
```
Put it in `userspace/linux/` and `make iso` builds it into `/bin`, or copy it to the FAT32 disk and run it from there.

## Programs that run today
| Program | Version | Built from | Checked by |
|---|---|---|---|
| `linux-hello` | ours | `userspace/linux/linux-hello.c` | kernel test (also sandboxed) |
| `lua` | Lua 5.4.7 | unmodified upstream source | kernel test: closures, strings, GC, `io` and `os` |
| `sqlite3` | SQLite 3.46.1 shell | unmodified amalgamation | kernel test on `/tmp` and on the FAT32 disk; the host's `sqlite3` then reads the database from the disk image |
| `busybox` | BusyBox 1.36.1 | unmodified upstream source (`scripts/build-busybox.sh`) | kernel test: its shell runs a script with pipes, a nested shell, `grep`, `sed`, `awk`, `find`, `sort`; tried by hand: interactive `sh` and `vi` on the text console |
| `nginx` | nginx 1.26.2 | unmodified C sources (`scripts/build-nginx.sh`; configure adapted for a cross build) | kernel test: serves `/share/www` on port 8088 over loopback (200, 404, access log) |
| `micropython` | MicroPython 1.24.1 (Unix port) | unmodified upstream source (`scripts/build-micropython.sh`) | kernel test: a script with JSON, files, classes and a TCP socket to the test host |
| `python3` | CPython 3.12.14 | unmodified upstream source (`scripts/build-cpython.sh`): one static program, every extension module built in; standard library as compiled `.pyc` in `/lib/python312.zip` | kernel test: stdlib (json, re, dataclasses, decimal, datetime), Arabic text, pathlib/shutil, a 16 MiB file, threads, `subprocess`, sockets, `asyncio`, `http.server` with `urllib` |
| `linux-dyn` | ours | `userspace/linux-dyn/` (PIE, with `libgreet.so` and `libplug.so` in `/lib`) | kernel test: dynamic loading, a library linked at start-up (functions, variables, thread-local storage), `dlopen`/`dlsym` |
| Django | 5.2.19 (with asgiref 3.13.0, sqlparse 0.6.1) | unmodified wheels (`scripts/build-django.sh`) in `/lib/python3.12/site-packages`; demo site in `/share/django-demo` | kernel test: `migrate`, `runserver`, a page from the ORM and a template, Arabic text, JSON, the admin login page, 404 |
| `linux-net` | ours | `userspace/linux/linux-net.c` | kernel test: TCP between processes, non-blocking accept, poll, UDP, socketpair, refused connections, the host |
| `linux-proc` | ours | `userspace/linux/linux-proc.c` | kernel test: fork, copy-on-write, pipes, execve, signals, kill, threads, poll, chdir |

`scripts/fetch-ports.sh` downloads the sources (pinned SHA-256) into `build/ports`; `make iso` builds them. Try them in the shell:
```
open-os:/$ lua -e "print(('hi'):rep(3))"
open-os:/$ sqlite3 /disk/notes.db
open-os:/$ nginx                 # http://<guest>:8088/ (config: /etc/nginx/nginx.conf)
open-os:/$ micropython
open-os:/$ python3 -c "import sys; print(sys.version)"
open-os:/$ python3 /share/django-demo/manage.py migrate
open-os:/$ python3 /share/django-demo/manage.py runserver 0.0.0.0:8000 --noreload
open-os:/$ busybox sh
/ # ls /bin | grep -c .
/ # vi /tmp/note.txt
```
CPython has `zlib` and `sqlite3` built in (zlib 1.3.1 and SQLite 3.46.1, from source). It leaves out the modules that need libraries Open OS does not ship: `bz2`, `lzma`, `ssl` and the OpenSSL part of `hashlib` (md5, sha1, sha2, sha3 and blake2 are built in, but not `pbkdf2_hmac` or `scrypt`, so Django cannot hash passwords yet), `ctypes`, `curses`, `readline`, `dbm`, `tkinter`. Building it needs Python 3.12 on the build machine (`python3.12` on `PATH`, or `PYTHON312=`).

BusyBox's shell runs its own tools directly (`ls`, `grep`, `vi`, ...): it is built with `FEATURE_SH_STANDALONE` and re-executes `/bin/busybox` (there is no `/proc/self/exe`).

## Supported system calls
| Area | System calls |
|---|---|
| Files | `read` `write` `readv` `writev` `pread64` `pwrite64` `open` `openat` `close` `lseek` `stat` `lstat` `fstat` `newfstatat` `access` `faccessat` `mkdir` `mkdirat` `unlink` `unlinkat` `rmdir` `truncate` `ftruncate` `fsync` `fdatasync` `getdents64` `fcntl` (flags, `F_DUPFD`; record locks always granted) `ioctl` (TIOCGWINSZ, TCGETS on the console only) `fchmod` `fchown` (accepted) |
| Descriptors | `dup` `dup2` `dup3` `pipe` `pipe2` |
| Memory | `brk` `mmap` (anonymous, or a private copy of part of a file; `MAP_FIXED` inside the mmap area; `PROT_EXEC` without `PROT_WRITE`) `munmap` `mremap` `mprotect` `madvise` (accepted) |
| Threads, TLS | `arch_prctl` (FS base) `set_tid_address` `gettid` `set_robust_list` `sched_yield` `sched_getaffinity` |
| Process | `fork` `vfork` `clone` (processes and threads) `execve` `wait4` `exit` `exit_group` `getpid` `getppid` `getuid` `geteuid` `getgid` `getegid` `setuid` `setgid` (to the same id) `umask` `setpgid` `getpgid` `getpgrp` `setsid` `getsid` `prctl` (accepted) |
| Signals | `kill` `tkill` `tgkill` `rt_sigaction` `rt_sigprocmask` `rt_sigreturn` `rt_sigsuspend` `pause` `sigaltstack` (none) |
| Waiting | `futex` (wait, wake) `poll` `ppoll` `select` `pselect6` `epoll_create` `epoll_create1` `epoll_ctl` `epoll_wait` `epoll_pwait` `epoll_pwait2` (level-triggered; `EPOLLONESHOT`) |
| Sockets | `socket` (IPv4 TCP and UDP, `SOCK_NONBLOCK`, `SOCK_CLOEXEC`) `bind` `listen` (again: allowed) `accept` `accept4` `connect` (`EINPROGRESS` when non-blocking) `getsockname` `getpeername` `sendto` `recvfrom` `sendmsg` `recvmsg` `shutdown` (accepted) `setsockopt` (accepted) `getsockopt` (`SO_ERROR`, `SO_TYPE`, buffer sizes) `socketpair` (Unix stream, answers the socket calls; non-blocking) `sendfile` |
| Limits | `getrlimit` `setrlimit` (accepted) `prlimit64` |
| Time | `clock_gettime` `clock_getres` (1 µs) `gettimeofday` `time` `nanosleep` |
| Terminal | `ioctl` on the console: `TCGETS`/`TCSETS*` (line mode with echo, or raw keys with arrow-key escape codes), `TIOCGWINSZ` (the real screen size), `TIOCGPGRP`/`TIOCSPGRP`, `FIONREAD` |
| Other | `uname` (reports `Linux`, version `Open OS …`) `getrandom` `getcwd` `chdir` `sysinfo` `times` `getrusage` (zeros) `chmod` `fchmodat` `fchdir` |

Unsupported calls return `ENOSYS`, and the first use of each is logged:
```
[linux] prog (pid 12): unsupported system call 57
```

## Dynamic linking
Programs linked against shared libraries work: the kernel loads a position-independent program (ET_DYN) at a random address, loads the interpreter it names (`PT_INTERP`, musl's `/lib/ld-musl-x86_64.so.1`) at another, and starts the interpreter with `AT_BASE`, `AT_PHDR` and `AT_ENTRY` in the auxiliary vector. The loader then maps the libraries from `/lib` itself, with `mmap` of files and `mprotect`. Build them like this:
```
zig cc -target x86_64-linux-musl -shared -fPIC -o libx.so x.c
zig cc -target x86_64-linux-musl -dynamic -fPIE -pie -o prog prog.c -L. -lx
```
(`musl-gcc` on Linux links dynamically by default.) `stat` reports a device and inode number per file, which the loader uses to tell libraries apart.

## How processes work
- **`fork` is copy-on-write.** Pages are shared read-only and copied on the first write (by the page-fault handler, and by the kernel when it writes to user memory). `CLONE_VM` without `CLONE_THREAD` (musl's `vfork` and `posix_spawn`) is a copy-on-write `fork` too: the child only runs until `execve`.
- **Signals** are delivered when a thread returns from a system call; blocking calls return `EINTR` when one is pending. The frame on the user stack is Open OS's own (return address, `siginfo`, saved registers and SSE state); handlers get the signal, the `siginfo` and that state. Ctrl+C sends SIGINT; writing to a pipe without readers raises SIGPIPE. Stop signals are ignored (no job control yet).
- **The stack grows on demand** up to 8 MiB (`RLIMIT_STACK`), as on Linux: 64 KiB are mapped at start, and pages below are mapped when first touched (by the program, or by the kernel writing to user memory).
- **`munmap` with other threads running** unmaps at once and frees the frames once every CPU has flushed its TLB (at its next scheduler pass, within about 10 ms), since there is no TLB-shootdown interrupt yet.
- **Loopback always works:** without a network card the stack runs for 127.0.0.1 only, and other addresses are unreachable. `/etc/hosts` names `localhost`.
- **Debugging a port:** build with `LINUX_TRACE=<program name>` to log every system call of that program (number, arguments, result), and with `KTEST_ONLY=<text>` to run only the kernel tests whose name contains it:
  ```
  KTEST_ONLY=CPython LINUX_TRACE=python3 make iso FEATURES=ktest BOOT_MENU_TIMEOUT=0
  ```
- **The screen console** understands the ANSI codes full-screen programs use (cursor position and moves, clear screen and line, reverse video) and shows a cursor.

## Limits (to be lifted in later steps of roadmap phase 5)
- IPv4 only; no IPv6, no Unix-domain sockets other than `socketpair`, edge-triggered `epoll` behaves as level-triggered, no `MSG_PEEK`, no TLS.
- `O_NONBLOCK` affects sockets and socket pairs only (pipes and files always block).
- `fork` from a process with several running threads: the other threads' CPUs may keep stale writable mappings for a moment (no TLB shootdown yet).
- No symbolic links, no `rename` (`mv` copies, then deletes), no `/proc`.
- W^X: memory is never writable and executable at once (`mmap`/`mprotect` with both return `EACCES`), so programs that generate code at run time (JIT compilers) do not work. `MAP_FIXED` works only inside the process's mmap area (`MAP_FIXED_NOREPLACE` behaves like `MAP_FIXED`). File mappings are private copies: writes do not reach the file.
- POSIX record locks (`fcntl F_SETLK`) always succeed.
- Group ids are always 0; permissions have only an owner and "others".
