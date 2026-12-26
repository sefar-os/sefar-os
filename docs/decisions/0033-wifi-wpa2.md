# 0033: Wi-Fi with WPA2, driver and station written from scratch

## Status
Accepted (roadmap step 30, brought forward; 0.44.0). Untested on hardware
beyond the first part: on the test laptop (Intel Centrino Advanced-N 6235,
PCI 8086:088e) the card woke, its address was read and Intel's init
firmware answered "alive" (0.43.0 + step 1). Calibration, the main
firmware, scanning, joining and WPA2 have not yet run on the card. QEMU
cannot emulate any Wi-Fi card.

## Context
The test laptop's only network besides a cable is Wi-Fi. The person asked
for all of it at once: calibration, the main firmware, scanning, joining
and WPA2. Every try on the laptop costs a USB write and a photo, so as
little as possible should depend on the laptop.

## Decision
- **Two parts.** `crates/wifi` (no_std, sans-I/O, like `crates/tls`) holds
  everything that is not hardware: reading beacons, building
  authentication and association frames, the WPA2-PSK 4-way and group-key
  handshakes, CCMP, and Ethernet <-> 802.11 conversion. It is tested on the
  Mac against frames made by `scripts/make-wifi-vectors.py`, which plays
  the access point from Python's hashlib/hmac and the host's OpenSSL
  (AES key wrap, AES-CCM), plus published vectors (FIPS-197, RFC 3394,
  RFC 3610) and malformed-frame tests. The kernel driver
  (`drivers/iwn.rs`) only moves frames, commands and firmware.
- **Driver:** written from scratch for Intel's "DVM" cards (1000/5000/6000
  series), with OpenBSD's iwn(4) (ISC) as a reference for the start-up
  order and register values; no code copied. Polled, no interrupts.
  Intel's firmware (`iwlwifi-6000g2b-6.ucode`, unmodified, with its
  licence) is built into the kernel. Order: init firmware, calibration
  results kept, main firmware, results sent back, Bluetooth coexistence,
  station mode. The firmware error record is logged if it crashes.
- **Scope for now:** 2.4 GHz only (channels 1-13), 802.11b/g rates (no
  802.11n, no WMM/QoS, no aggregation), WPA2-Personal with AES-CCMP for
  both pairwise and group keys. Refused, with the reason given: WPA3/SAE,
  802.1X (enterprise), TKIP (including mixed WPA/WPA2 group ciphers),
  networks that require management-frame protection, WEP and open
  networks (not joined: traffic would be readable by anyone nearby).
  Hidden networks are not listed.
- **CCMP in software** for every frame. The reference offloads only
  unicast and still needs software for group frames; doing both in one
  place keeps the card's key commands off the untested path. Replayed or
  altered frames are dropped; unencrypted data after the keys are set is
  refused. The AP's RSN element in message 3 must match its beacon
  (downgrade check).
- **The password is never stored.** `wifi connect` derives the 256-bit
  key (PBKDF2 with the network name, as WPA2 defines) and keeps only that,
  in `/disk/secrets/wifi` (mode 0600), which the kernel hides from
  sandboxed processes. Keys never appear in logs.
- **System call `WIFI`:** status and the network list for unsandboxed
  programs only (nearby networks reveal where the machine is); connecting
  and disconnecting for the administrator, recorded in the audit log.
- **Cable or Wi-Fi:** one network device switches between them, the cable
  winning when it has a link. A new network (other card, or another Wi-Fi
  connection) gets a new DHCP address. Without a Wi-Fi card nothing
  changes (what the QEMU tests cover).

## Consequences
- Joining a WPA2 home network should work on the laptop; what fails will
  show in `wifi` (the log) or as `[wifi]` lines at boot.
- Speeds are 802.11g's (54 Mbit/s at most). 802.11n, 5 GHz, power saving,
  roaming and other Intel families (the newer "MVM" cards need a different
  driver) are later steps.
- A rate-adaptation algorithm is left to the firmware's retry table.
