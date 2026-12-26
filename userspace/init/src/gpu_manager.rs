// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Match manifests against the primary PCI display. Only the kernel may
//! authorize and start the selected signed package. Firmware is the fallback.
use super::{String, Vec, eprintln, os, read_bytes};
pub(super) fn select(auto: bool) -> Option<(String, String, u64)> {
    let (_, vendor, device) = os::first_display()?;
    let dirs: &[&str] = if auto {
        &["/disk/drivers", "/lib/drivers", "/share/drivers"]
    } else {
        &["/lib/drivers", "/disk/drivers"]
    };
    let mut found: Vec<([u32; 3], String)> = Vec::new();
    for dir in dirs {
        let mut names: Vec<String> = os::readdir(dir)
            .unwrap_or_default()
            .into_iter()
            .filter(|(k, n)| *k != 'd' && n.ends_with(".sr"))
            .map(|(_, n)| n)
            .collect();
        names.sort();
        for n in names {
            let path = alloc::format!("{dir}/{n}");
            let Some(data) = read_bytes(&path) else {
                continue;
            };
            let Ok(pkg) = sefar_package::open(&data) else {
                continue;
            };
            if let Ok(m) = sefar_manifest::parse(pkg.manifest)
                && m.kind == sefar_manifest::Kind::DisplayDriver
                && m.devices().contains(&(vendor, device))
            {
                found.push((version(m.version), path));
            }
        }
    }
    // The newest first: a driver left on the disk by an older system does
    // not hide the one this system brings. Equal ones keep their order.
    if auto {
        found.sort_by_key(|(v, _)| core::cmp::Reverse(*v));
    }
    for (_, path) in found {
        let Some(data) = read_bytes(&path) else {
            continue;
        };
        let Ok(pkg) = sefar_package::open(&data) else {
            continue;
        };
        let Ok(m) = sefar_manifest::parse(pkg.manifest) else {
            continue;
        };
        // A valid package signature alone does not establish system
        // trust. Keep searching if the kernel rejects this candidate.
        match os::driver_start(&path, "") {
            Ok(pid) => {
                if auto {
                    eprintln!(
                        "gpu-manager: {vendor:04x}:{device:04x} selected {path} {}",
                        m.version
                    );
                }
                eprintln!("init: started {} (pid {})", m.id, pid);
                return Some((m.id.into(), path, pid));
            }
            Err(e) => eprintln!("gpu-manager: skipped {path} ({e})"),
        }
    }
    eprintln!("init: no display driver for the card {vendor:04x}:{device:04x}");
    None
}

/// "1.2.3" as numbers; anything missing or odd counts as 0.
fn version(v: &str) -> [u32; 3] {
    let mut parts = v.split('.').map(|p| p.parse().unwrap_or(0));
    [(); 3].map(|()| parts.next().unwrap_or(0))
}
