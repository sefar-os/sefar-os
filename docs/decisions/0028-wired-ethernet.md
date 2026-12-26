# 0028: Wired Ethernet on real computers (Intel and Realtek)

## Status
Accepted (roadmap phase D, step 14; 0.35.0). Checked in QEMU for Intel's
8254x and 82574 only; the I217/I218/I219 and Realtek paths have not run on
hardware yet, so the step is not complete.

## Context
Until now the network worked with VirtIO (virtual machines) and the
classic Intel 8254x, which real computers stopped using around 2010. Nearly
every wired port on a desktop or laptop since then is either an Intel
I217/I218/I219 (the MAC is in the chipset, "PCH LAN") or a Realtek
RTL8111/8168 (or the 100 Mb/s RTL8101/8102).

## Decision
- **How the drivers were written:** by reading how other systems do it,
  OpenBSD's em(4) and re(4) (BSD licence) and Linux's e1000e and r8169
  (GPL), and taking only facts: register offsets, bit values, PCI ids, the
  order of steps, and the known chip problems. No code was copied; Linux's
  code cannot be, under the GPL, in an MIT/Apache project.
- **Both drivers are polled** like the existing e1000 (interrupts can come
  later); legacy (Intel) and C+ (Realtek) descriptors, 64 of 2 KiB each way.
- **Intel: one driver, three families** (`drivers/e1000.rs`), chosen by PCI
  id:
  - classic 8254x, as before;
  - 82574L/LA and 82583V: the same, plus waiting for the EEPROM to be read
    again after reset;
  - PCH LAN (I217, I218, every I219 generation up to Nova Lake): before the
    reset, ask the management engine to take the PHY out of ultra-low-power
    mode (H2ME, then wait for FWSM's "configuration done", 2.5 s at most);
    reset the MAC and, if the engine allows (FWSM.RSPCIPHY), the PHY with
    it, without reading the device straight after (that can hang it); wait
    for LAN_INIT_DONE; set the chipset bits Linux sets (CTRL_EXT, TXDCTL,
    TARC0/1); on the first I219 generation, the transmit arbitration fix of
    Intel's specification update (IOSFPC, TARC0). The address is the one the
    hardware loads into RAL0/RAH0 at reset.
- **Realtek** (`drivers/rtl8168.rs`): 10ec:8168, 8161, 8162, 8167, 8169,
  8136. Reset (100 x 100 us), the address from IDR0-5, then in OpenBSD's
  order: unlock configuration, C+ mode, maximum frame size, no early
  transmit, ring addresses, receiver un-gated on 8168g and later
  (RXDV_GATED), transmit and receive on, configuration, lock. The chip
  version (TxConfig bits 30-20) is logged with its name.
- **Choice of card:** VirtIO first, then Intel, then Realtek. `link()` on
  every driver reports the cable state (Intel STATUS.LU, Realtek PHYstatus).

## Not done (known gaps)
- I219 left transmitting by the firmware (for example after network boot)
  may need its descriptor rings flushed before the reset; the flag that
  says so was not confirmed from a primary source, so it is not done.
- Leaving low-power mode without the management engine (through the PHY's
  own registers); an address that is only in the chipset's flash: the card
  is then reported as failed.
- 82574's GCR bit 22 (an erratum setting in Linux): not confirmed, not set.
- Realtek: the per-chip PHY settings and firmware that Linux loads. Most
  chips get a link without them; some may not. The 2.5 Gb/s RTL8125 family
  differs and is not handled.

## Tests
- Kernel tests with QEMU's `e1000` and `e1000e` cards next to VirtIO: link
  up and an ARP reply from the gateway on each.
- Every network test (DHCP, ping, UDP, 100 KiB TCP, HTTP, a server reached
  from the host) with the 82574 as the only card.
- Nothing for Realtek or PCH in QEMU (it emulates neither); the step is
  complete when both have carried traffic on real computers.
