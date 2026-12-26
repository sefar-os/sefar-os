# 0034: Symbolic links, hard links and rename; F and I together

## Status
Accepted (0.46.0). QEMU only. First slice of roadmap step 22.

## Context
On 5 December 2026 the person decided that phases F (Linux programs from
Debian: glibc, `/proc`, `apt`) and I (graphical Linux programs: Wayland,
Firefox) go ahead of the rest of E (signed audit log, SSH, signed
updates, text browser), and that the two are worked on together. Both are
many releases. Debian's files, dpkg and every glibc program assume
symbolic links, hard links and an atomic `rename`; Open OS had none.

## Decision
- **Symbolic links live in the in-memory tree** (`/tmp`, and the tree a
  Debian system will be unpacked into once it has a disk home; see below).
  A link is a node whose data is its target.
- **One place follows them: `fs::resolve`.** Every path a program gives
  (Linux calls through `cpath`/`at_path`, Open OS calls through
  `native_path`) is resolved to the real path *before* the sandbox,
  permission, secrets and undo checks, so a link can never lead a program
  somewhere it could not name directly (a link to `/disk/secrets/wifi` is
  `/disk/secrets/wifi`). `..` after a link goes up from its target. At most
  40 links per path (`ELOOP`).
- **Nothing else follows links.** `lookup` refuses a link met on the way
  (`ELOOP`) instead of following it unchecked, so a link swapped in after
  the check cannot redirect the call. Opening a link itself (`O_NOFOLLOW`)
  is `ELOOP`.
- **Hard links** share the node; the new name gets the file's owner and
  mode (a link must not make a private file readable). The caller must be
  able to read and write the file.
- **`rename`** moves entries within the memory tree, replacing a file or
  an empty directory, never a directory into itself. Owners and modes move
  with the name. Across file systems it stays `EXDEV` (programs copy).
- `stat` vs `lstat`, `AT_SYMLINK_NOFOLLOW`, `AT_EMPTY_PATH` (glibc's
  `fstat`), `readlink`, `symlink(at)`, `link(at)`, `rename(at|at2)` with
  `RENAME_NOREPLACE`, and `st_nlink` are implemented.

## Not yet (and why it matters)
- **The disk is FAT32**: no links, no case-sensitive names, no `:` in
  names (dpkg's database uses `libc6:amd64.list`). A Debian tree cannot live
  on it. F needs a Unix-native volume on the disk (an ext2-family file
  system written from scratch, or our own); its file-system calls will
  implement the same operations. Step 22 is not done before that.
- `/proc` and `/sys` (with the rule that a sandboxed process sees nothing
  of other processes) are the next part of step 22.
- **Phase I's first kernel needs**, found while surveying: `AF_UNIX`
  sockets exist only as pairs (no `bind`/`connect` to a path), there is no
  descriptor passing (`SCM_RIGHTS`) and no `memfd_create`. A Wayland client
  needs all three; they come next on the I side, before glibc.
- glibc itself (step 23) will be driven by running Debian's real `bash`
  and fixing the calls it fails on, in order; that needs Debian's packages
  downloaded, which the person approves first.

## Addendum (0.48.0): pseudo-terminals

Linux programs that edit lines (bash's readline) need a terminal of their own, not pipes. `kernel/src/pty.rs` gives each Terminal window a master/slave pair with the line discipline in the kernel (line mode, echo, erase/kill/EOF, `ISIG`, `ONLCR`) and its own termios, window size and foreground group; `ioctl` reaches it through either end. A native syscall (`PTY`, 66) opens a pair, resizes it, switches raw mode and names the process whose children Ctrl+C stops (Open OS programs set no process group). Open OS's own line editor turns raw mode on only while it reads, so it never doubles the kernel's echo. `/dev/ptmx` is left for later: nothing that runs today opens a terminal itself.

## Addendum (0.49.0): Unix sockets and passing descriptors

A Wayland program connects to the compositor through a named Unix socket and hands it shared memory (`memfd_create`) as an open descriptor (`SCM_RIGHTS`). Names are nodes of kind `Socket` in the memory tree, so the existing rules apply unchanged: creating one is a write to its directory, connecting one is a write to the name, both after links are resolved. Linux's abstract names live outside the file system; the sandbox could not see them, so they are refused. Unix sockets do not need the network capability. A descriptor received is one the sender could already use, as on Linux; a socket passed over itself is not collected (Linux has a garbage collector for that), so in-flight descriptors are capped per connection (1024) to bound the leak.

## Addendum (0.50.0): /proc and /sys

`/proc` and `/sys` are mounted file systems (`kernel/src/fs/proc.rs`) whose files are built when opened from the kernel's state. Linux shows every process to everyone; here a sandboxed process sees only itself and its descendants, so an agent cannot learn what else runs on the machine. Private details (descriptors, working directory, program path, memory map) follow Linux: own user or root. Mounted file systems may now report symbolic links (`readlink` in the `FileSystem` trait), and `resolve` follows them before any check, so `/proc/self/cwd` leads to a path that is checked like any other.

## Addendum (0.52.0): ext2 for the Unix files

FAT32 cannot hold Debian (no links, no owners or modes, case-insensitive names), so phase F adds ext2, written from the published on-disk layout. ext2 rather than ext4: no journal and no extents keeps the driver small enough to check by reading, and Linux itself mounts it. Every change is written through immediately in an order that never leaves an entry pointing at a free block; the cost is speed, accepted for now. Without e2fsck on the build host, the tests carry their own checker (`Ext2::check`) that verifies what e2fsck's first passes do, and run it after every kind of change, on images made by e2fsprogs' `mke2fs` and by Open OS. The volume is found by its label (`OPENOS-DATA`) and mounted at `/data`; the installer making it is the next step.
