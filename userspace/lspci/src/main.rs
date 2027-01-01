// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! lspci: the PCI devices found at boot, with what they are.
//!
//!   lspci        one line per device
//!   lspci -n     ids only
#![no_std]
#![no_main]
extern crate alloc;
use libsefar::{self as os, entry, println};

entry!(main);

fn class(c: u8, s: u8) -> &'static str {
    match (c, s) {
        (0x01, 0x01) => "IDE controller",
        (0x01, 0x06) => "SATA controller",
        (0x01, 0x08) => "NVMe controller",
        (0x01, _) => "storage controller",
        (0x02, 0x00) => "Ethernet controller",
        (0x02, 0x80) => "network controller (Wi-Fi)",
        (0x02, _) => "network controller",
        (0x03, 0x00) => "VGA graphics",
        (0x03, _) => "graphics",
        (0x04, 0x03) => "audio (HD Audio)",
        (0x04, _) => "multimedia",
        (0x05, _) => "memory controller",
        (0x06, 0x00) => "host bridge",
        (0x06, 0x01) => "ISA bridge",
        (0x06, 0x04) => "PCI bridge",
        (0x06, _) => "bridge",
        (0x07, _) => "communication controller",
        (0x08, _) => "system peripheral",
        (0x09, _) => "input device",
        (0x0c, 0x03) => "USB controller",
        (0x0c, 0x05) => "SMBus",
        (0x0c, _) => "serial bus",
        (0x0d, _) => "wireless controller",
        (0x10, _) => "encryption controller",
        (0x11, _) => "signal processing",
        _ => "other",
    }
}

fn vendor(v: u16) -> &'static str {
    match v {
        0x8086 => "Intel",
        0x1022 => "AMD",
        0x1002 => "AMD/ATI",
        0x10de => "NVIDIA",
        0x10ec => "Realtek",
        0x14e4 => "Broadcom",
        0x168c => "Atheros/Qualcomm",
        0x14c3 => "MediaTek",
        0x1814 => "Ralink",
        0x1b4b => "Marvell",
        0x144d => "Samsung",
        0x1969 => "Qualcomm Atheros",
        0x1af4 => "virtio",
        0x1b36 => "QEMU",
        0x1234 => "QEMU",
        0x15ad => "VMware",
        0x80ee => "VirtualBox",
        _ => "",
    }
}

/// A few devices known by name (the test laptop's and common ones).
fn model(v: u16, d: u16) -> &'static str {
    match (v, d) {
        (0x8086, 0x088e | 0x088f) => "Centrino Advanced-N 6235",
        (0x8086, 0x0166) => "HD Graphics 4000",
        (0x8086, 0x1e20) => "7 Series HD Audio",
        (0x8086, 0x1e31) => "7 Series xHCI USB 3.0",
        (0x8086, 0x10d3) => "82574L Gigabit",
        (0x8086, 0x15b8 | 0x15bc | 0x15be | 0x15d7 | 0x15e3) => "Ethernet I219",
        (0x10ec, 0x8168) => "RTL8111/8168 Gigabit",
        (0x10ec, 0x8139) => "RTL8139",
        _ => "",
    }
}

fn main(args: &[&str]) -> i32 {
    let numeric = args.contains(&"-n");
    let list = match os::try_pci_list() {
        Ok(list) => list,
        Err(e) => {
            os::eprintln!("lspci: {}", e);
            return 1;
        }
    };
    for line in list.lines() {
        let f: alloc::vec::Vec<&str> = line.split_whitespace().collect();
        if f.len() < 4 {
            continue;
        }
        if numeric {
            println!("{}", line);
            continue;
        }
        let (vid, did) = f[1].split_once(':').unwrap_or(("", ""));
        let v = u16::from_str_radix(vid, 16).unwrap_or(0);
        let d = u16::from_str_radix(did, 16).unwrap_or(0);
        let c = u8::from_str_radix(f[2], 16).unwrap_or(0xff);
        let s = u8::from_str_radix(f[3], 16).unwrap_or(0);
        println!(
            "{} {}: {} {} [{}]",
            f[0],
            class(c, s),
            vendor(v),
            model(v, d),
            f[1]
        );
    }
    0
}
