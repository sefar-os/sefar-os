#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Write a small SSDT that gives QEMU a battery, an AC adapter, a
control-method power button device, a lid, and an I2C touchpad on a controller
that is not there (to check how touchpads are found).

QEMU has no battery; with `-acpitable file=<this table>` the kernel's AML
interpreter finds one, as on a laptop. The AML is assembled here by hand
(no iasl needed). Equivalent ASL:

    DefinitionBlock ("", "SSDT", 2, "SEFAR", "BATTERY", 1) {
      Scope (\\_SB) {
        Device (BAT0) {
          Name (_HID, EisaId ("PNP0C0A"))
          Name (_UID, 1)
          Method (_STA) { Return (0x1F) }
          Method (_BIF) { Return (Package () { 1, 5000, 4800, 1, 11100,
              240, 120, 10, 10, "TEST", "1", "LION", "OPEN OS" }) }
          Method (_BST) { Return (Package () { 1, 1200, 3600, 11100 }) }
        }
        Device (ADP0) {
          Name (_HID, "ACPI0003")
          Method (_PSR) { Return (Zero) }
        }
        Device (PWRB) { Name (_HID, EisaId ("PNP0C0C")) }
        // A lid, closed while COM2's scratch register (0x2FF) holds 1: with
        // `-device isa-serial,iobase=0x2f8,irq=3` the monitor's
        // `o /b 0x2ff 1` closes it and `o /b 0x2ff 0` opens it.
        Device (LID0) {
          Name (_HID, EisaId ("PNP0C0D"))
          OperationRegion (LIDR, SystemIO, 0x2FF, 1)
          Field (LIDR, ByteAcc, NoLock, Preserve) { LIDB, 8 }
          Method (_LID) { Return (LNot (LEqual (LIDB, 1))) }
        }
        // An I2C controller and a touchpad on it, to check how they are
        // found; the controller's memory has no DesignWare behind it.
        Device (I2C9) {
          Name (_HID, "AMDI0010")
          Name (_CRS, ResourceTemplate () {
            Memory32Fixed (ReadWrite, 0xFEB00000, 0x1000) })
        }
        Device (TPD0) {
          Name (_HID, "OPEN0001")
          Name (_CID, "PNP0C50")
          Name (_CRS, ResourceTemplate () {
            I2cSerialBusV2 (0x2C, ControllerInitiated, 400000,
                AddressingMode7Bit, "\\_SB.I2C9") })
          Method (_DSM, 4) { Return (0x20) }
        }
      }
    }

Discharging, 3600 of 4800 mWh: the top bar shows 75%.

usage: make-battery-ssdt.py OUT
"""
import struct
import sys


def pkglen(n):
    """PkgLength for `n` bytes that follow it."""
    if n + 1 < 0x40:
        return bytes([n + 1])
    t = n + 2
    if t < 0x1000:
        return bytes([0x40 | (t & 0xF), t >> 4])
    t = n + 3
    return bytes([0x80 | (t & 0xF), (t >> 4) & 0xFF, t >> 12])


def pkg(op, body):
    return op + pkglen(len(body)) + body


def integer(v):
    if v == 0:
        return b"\x00"
    if v == 1:
        return b"\x01"
    if v < 0x100:
        return b"\x0a" + bytes([v])
    if v < 0x10000:
        return b"\x0b" + struct.pack("<H", v)
    return b"\x0c" + struct.pack("<I", v)


def string(s):
    return b"\x0d" + s.encode() + b"\x00"


def package(items):
    body = bytes([len(items)]) + b"".join(items)
    return pkg(b"\x12", body)


def name(n, v):
    return b"\x08" + n + v


def method(n, body):
    return pkg(b"\x14", n + b"\x00" + body)


def device(n, body):
    return pkg(b"\x5b\x82", n + body)


def eisaid(s):
    c = [ord(x) - 0x40 for x in s[:3]]
    v = (c[0] << 26) | (c[1] << 21) | (c[2] << 16) | int(s[3:], 16)
    return integer(struct.unpack(">I", struct.pack("<I", v))[0])


bif = [integer(x) for x in (1, 5000, 4800, 1, 11100, 240, 120, 10, 10)]
bif += [string(x) for x in ("TEST", "1", "LION", "OPEN OS")]
bat = device(
    b"BAT0",
    name(b"_HID", eisaid("PNP0C0A"))
    + name(b"_UID", integer(1))
    + method(b"_STA", b"\xa4" + integer(0x1F))
    + method(b"_BIF", b"\xa4" + package(bif))
    + method(b"_BST", b"\xa4" + package([integer(x) for x in (1, 1200, 3600, 11100)])),
)
adp = device(
    b"ADP0",
    name(b"_HID", string("ACPI0003")) + method(b"_PSR", b"\xa4\x00"),
)
pwrb = device(b"PWRB", name(b"_HID", eisaid("PNP0C0C")))

lid = device(
    b"LID0",
    name(b"_HID", eisaid("PNP0C0D"))
    + b"\x5b\x80LIDR\x01" + integer(0x2FF) + integer(1)
    + pkg(b"\x5b\x81", b"LIDR\x01" + b"LIDB\x08")
    + method(b"_LID", b"\xa4\x92\x93LIDB\x01"),
)


def buffer(data):
    return pkg(b"\x11", integer(len(data)) + data)


mem = b"\x86\x09\x00\x01" + struct.pack("<II", 0xFEB00000, 0x1000)
i2c9 = device(
    b"I2C9",
    name(b"_HID", string("AMDI0010")) + name(b"_CRS", buffer(mem + b"\x79\x00")),
)
src = b"\\_SB.I2C9\x00"
body = bytes([2, 0, 1, 2, 0, 0, 1, 6, 0]) + struct.pack("<IH", 400000, 0x2C) + src
serial = b"\x8e" + struct.pack("<H", len(body)) + body
tpd0 = device(
    b"TPD0",
    name(b"_HID", string("OPEN0001"))
    + name(b"_CID", string("PNP0C50"))
    + name(b"_CRS", buffer(serial + b"\x79\x00"))
    + pkg(b"\x14", b"_DSM" + b"\x04" + b"\xa4" + integer(0x20)),
)
aml = pkg(b"\x10", b"\\_SB_" + bat + adp + pwrb + lid + i2c9 + tpd0)

hdr = bytearray(36)
hdr[0:4] = b"SSDT"
hdr[8] = 2
hdr[10:16] = b"SEFAR "
hdr[16:24] = b"BATTERY "
struct.pack_into("<I", hdr, 24, 1)
hdr[28:32] = b"OPEN"
struct.pack_into("<I", hdr, 32, 1)
table = hdr + aml
struct.pack_into("<I", table, 4, len(table))
table[9] = (-sum(table)) & 0xFF
with open(sys.argv[1], "wb") as f:
    f.write(table)
