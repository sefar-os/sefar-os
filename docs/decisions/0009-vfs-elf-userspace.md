# ADR 0009 VFS, initrd, ELF loader and user-space runtime

**Status:** Accepted (2026-11-15)

- **One in-memory node type** backs `/` (initrd, read-only), `/tmp` (writable) and `/dev`. This is simpler than a mount table plus file-system traits while there is only one storage type. FAT32 (M7) will add a node or file-system trait behind the same path API (`lookup`, `create_file`, `mkdir`, `unlink`) and the `FileObj` trait used by file descriptors.
- **initrd** is a ustar archive loaded by Limine as a module. Header checksums are verified, and links and metadata entries are ignored.
- **File descriptors** are per-process `Arc<dyn FileObj>`: regular files, console, null and pipe ends. Closing the last write end signals EOF. `exit` closes descriptors right away so readers do not wait for reaping.
- **Blocking** (console, pipes) polls with `sleep_ticks(1)`. That gives up to 10 ms of latency, which is fine for an MVP. Wait queues come with SMP or performance work.
- **ELF:** static `ET_EXEC` only. Untrusted fields are bounds-checked, W+X is rejected, and segments are copied through the HHDM. There is no dynamic linking.
- **User runtime (`libopen`):** `_start`, syscall wrappers, `print!` and a 512 KiB `.bss` heap (there is no `brk`/`mmap` yet). Programs are a separate cargo workspace built with `--release`.
- **Shell:** builtins, `/bin` lookup, `|`, `<`, `>`, `>>`, quotes and a working directory. The working directory is resolved in the shell; the kernel only takes absolute paths.
