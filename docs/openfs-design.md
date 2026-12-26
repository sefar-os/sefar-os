# OpenFS: design study for a journaling file system

**Status:** design only (roadmap 2, phase 4). Not implemented. FAT32 stays the format for `/disk` until OpenFS exists.

## Why a new file system
FAT32 is easy to share with macOS and Windows, but it is a poor fit for a secure server:
- **No crash safety.** A power cut during a write can leave a half-updated FAT and directory. Recovery needs `fsck`, and data can be lost.
- **No owners or modes.** Phase 4 keeps them in a side table (`/disk/perms`). That works, but a file copied or renamed on another OS loses its entry.
- **No checksums.** A flipped bit on the disk goes unnoticed.
- **Limits:** 4 GiB files, no links, slow on large directories (linear search).

## Goals (in order)
1. **Never corrupt metadata on a crash or power loss.** After a reboot the file system is consistent without `fsck`, and every completed `write`+`sync` survives.
2. **Detect corruption:** a checksum on every metadata block, and optionally on data blocks.
3. **Security metadata in the inode:** owner, mode, and later agent identity and capability labels (see VISION.md).
4. **Snapshots:** cheap read-only copies of a directory tree, which the AI-agent track needs for undo.
5. **Simple enough to verify:** a small on-disk format, documented byte by byte, with a host-side checker (`openfs-fsck`) used in CI.

Non-goals: competing with ext4/ZFS on speed, compression, RAID.

## Options considered
| Approach | Crash safety | Snapshots | Complexity |
|---|---|---|---|
| **Metadata journal** (ext3/ext4 style): write changes to a log first, then in place | ✅ metadata | ❌ hard | low |
| **Copy-on-write tree** (ZFS, Btrfs, APFS): never overwrite live blocks; a new root commits a change | ✅ all | ✅ almost free | high |
| **Log-structured** (F2FS, NILFS) | ✅ | ✅ | high, needs cleaning |

**Choice: a metadata journal first, with copy-on-write later for snapshots.** A journal is the smallest step to crash safety and is easy to test. The on-disk format reserves room (a version field and a feature bitmap) to add a COW snapshot area later without reformatting.

## On-disk layout (draft)
Block size 4 KiB. All integers little-endian. Each metadata block ends with a CRC32C.

```
block 0        superblock (magic "OPENFS01", version, features, block count, UUID,
               journal location, root inode, free-block count, CRC)
block 1        backup superblock pointer, reserved
blocks 2..     journal (fixed size, e.g. 8 MiB): a circular log of transactions
then           block bitmap
then           inode table: 256-byte inodes
then           data blocks
```

**Inode (256 bytes):** type, mode (owner/others `rwx`), owner uid, size, times (created, modified, changed), link count, flags, 12 direct block pointers, 1 indirect, 1 double indirect, a 64-byte area for security labels (agent id, capability tags), and a CRC.

**Directories:** blocks of variable-length entries `(inode, name length, type, name)`. Names are UTF-8, up to 255 bytes, case-sensitive. A hashed index is added once directories grow large.

## Journal protocol
A transaction groups every metadata block changed by one operation (for example, a create changes the bitmap, the inode table and the directory).

1. Write a **descriptor block** (transaction id, list of target block numbers) and the new contents of those blocks into the journal.
2. Write a **commit block** with the transaction id and a checksum over the transaction. Flush the disk cache (FLUSH for NVMe/SATA/VirtIO, SYNCHRONIZE CACHE for USB).
3. Write the blocks to their real places (**checkpoint**).
4. Advance the journal tail in the superblock.

**Recovery at mount:** replay every transaction from the tail whose commit block is present and whose checksum matches. Stop at the first incomplete one. Replaying is idempotent, so a crash during recovery is safe.

**Data:** "ordered" mode, as in ext4. Data blocks are written before the commit of the metadata that points to them, so a file never points at garbage.

## What the kernel needs first
- A **flush** command in every block driver (`BlockDevice::flush`).
- A **block cache with dirty tracking** and write-back. Phase 4's cache is write-through.
- `sync` and `fsync` syscalls.

## Testing plan
- **Crash tests:** in QEMU, write in a loop and kill the VM at random moments, hundreds of times. After each kill, boot, mount and run `openfs-fsck`. It must report a consistent file system, and all `fsync`ed data must be present.
- **Fuzzing the mount path** with corrupted images (bad CRCs, out-of-range block numbers). The mount must refuse them, never panic.
- A **host tool** (`mkfs.openfs`, `openfs-fsck`, `openfs-cp`) written in Rust, sharing the format code with the kernel, so images can be built and checked in CI.

## Interop
macOS and Windows cannot read OpenFS. The plan keeps a small FAT32 partition for exchange (configuration, logs to copy off), and OpenFS for the system and user data.

## Estimated size
A journal, inodes, directories, bitmap allocation and recovery: about 3–4k lines in the kernel, plus host tools. That is about the size of one roadmap phase.
