# Native Desktop 0.66.2 — on-demand executable loading

The lab image uses the existing UEFI boot path, a single initrd and the existing installer. It keeps the compressed archive in boot memory on USB and disk boots. No second medium, device discovery or live filesystem mount is required. The kernel still accepts ordinary gzip tar and plain tar images.

## Packaging

Set `SEFAR_DEMAND_APPS=1` for scripts/build-iso.sh after staging the native browser desktop with scripts/build-initrd.sh. The default build remains unchanged. The lab image used the previous 0.66.2 lab staging tree with the new desktop and kernel and the existing validated public key. To pack and verify a fresh archive in an unused path, run

```sh
python3 scripts/pack-demand.py build/initrd build/demand-test.tar.gz
python3 scripts/test-demand.py build/demand-test.tar.gz build/initrd
python3 scripts/test-initrd.py
```

The first gzip member is a complete ustar of the always-loaded tree. Six more gzip members carry individual ELF files. Each SF extra field stores the length of compressed body plus trailer, the decoded size and a restricted basename under /bin. Header CRC, sizes, duplicate checks and the 256-entry limit protect index parsing. Loading validates the member CRC, bytes consumed, size and ELF marker. CRC detects corruption, it does not authenticate a release. Use the original staging tree when repacking. Extracting only the tar and recompressing it would omit all deferred programs.

## Lifetime

Stat and directory listing read metadata only. First open or spawn decodes the whole program, not individual faulted pages. A sleeping mutex serializes misses per file. A weak reference in the VFS permits reuse while descriptors or address spaces hold the bytes. The last reference releases the allocation after the corresponding page tables are torn down. A fork copies the strong reference. Only full aligned immutable executable pages can be shared. Overlay files take precedence. Chromium data files still use the original resource mapping path.

The desktop opens the browser executable on a worker and keeps its descriptor until launch. The event loop remains available during decompression. On the live root desktop, Chromium uses a private temporary folder under /tmp for this boot. The installed user's existing profile path remains in use.

## QEMU observations

Q35, 6 GiB, two vCPUs, UEFI, USB mass storage with snapshot writes. With the same desktop and Terminal open, /proc/sefar-mem showed 401 MiB before the change and 115 MiB after. The initrd stage moved from 344 to 58 MiB. The first new tab used 505 MiB in total. After each of two closes the system showed 137 MiB, including 18 MiB file cache, and zero live deferred executable bytes. The browser had three processes and one decode in the first sample. Reopening after exit requires another decode. The two background opens took approximately 11 and 16 seconds in emulation. These are not physical machine timings.

The console-mode installation fixture used the same kernel and initrd. Its tests covered an empty NVMe disk, refusal of RAID and active save volumes, boot file comparisons, standalone installed desktop boot and reinstall. Physical USB boot, installed browser profile, hardware graphics and network playback still require testing on the target machines.
