# ADR 0019 Long names, read cache, file permissions

**Status:** Accepted (2026-11-22)

**Context:** Roadmap 2, phase 4. FAT32 could read long names but not create them, so most names a person types were refused. Every file read missed the cache one 512-byte sector at a time, and the cache was cleared whole when full. Users were separated only by the sandbox's write roots: any user could read any file except `/disk/shadow`.

**Decisions:**
- **VFAT long names, generated like Windows.** A name that is not a plain 8.3 upper- or lower-case name gets LFN entries plus a unique `BASE~N.EXT` alias. Entries are placed in one run of free slots, and the directory grows if there is none. Lookup stays case-insensitive, as on FAT.
- **LRU sector cache with read-ahead, still write-through.** 4096 sectors (2 MiB). A miss reads up to 64 sectors in one request and stops at the next cached sector. Write-through keeps the disk always current. Write-back and `fsync` wait for OpenFS, which needs a flush command in every driver anyway.
- **Permissions in a VFS-level table, not in FAT.** FAT has no owner field. The kernel keeps `path -> (uid, mode)` for paths that have one and saves the `/disk` part in `/disk/perms` (root-only, plain text). The same rules apply to `/tmp`.
- **Owner and others only, no groups.** Two classes cover the server case (each user, plus root). Group bits in a mode are ignored.
- **Private by default for users, compatible for the rest.** New files and directories of non-root users are `0600` / `0700`, and login makes each home `0700`. Paths without an entry (the initrd, files copied in from the host) stay readable by all, and their writing is decided by the sandbox, so nothing that worked before breaks.

**Consequences:** A user cannot read another user's files. Renaming or copying a file on another OS drops its entry: it then falls back to the defaults (owned by root, readable). This is acceptable for now and is a main reason for OpenFS (`docs/openfs-design.md`), which keeps owner and mode in the inode.
