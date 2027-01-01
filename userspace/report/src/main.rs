// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! report: everything needed to see how Sefar OS did on this computer,
//! saved as one text file to take home on a USB drive.
//!
//!   report          writes report-N.txt on the USB drive that is plugged in,
//!                   else in /disk (or /tmp if there is none)
//!   report -        prints it instead
//!
//! The file holds the version, processor, memory, the PCI devices (vendor
//! and device ids), what is mounted, network status and the kernel's
//! log since start. No passwords, keys or file contents. Root only (the
//! kernel's log is root's).
#![no_std]
#![no_main]
extern crate alloc;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use libsefar::users::read_file;
use libsefar::{self as os, entry, eprintln, println};

entry!(main);

fn section(out: &mut String, title: &str, body: &str) {
    out.push_str("==== ");
    out.push_str(title);
    out.push_str(" ====\n");
    out.push_str(body);
    if !body.ends_with('\n') {
        out.push('\n');
    }
    out.push('\n');
}

fn file(path: &str) -> String {
    read_file(path).unwrap_or_else(|| format!("(cannot read {})\n", path))
}

/// Lines of the kernel log that say something went wrong.
fn problems(log: &str) -> String {
    let mut s = String::new();
    for l in log.lines() {
        let low = l.to_ascii_lowercase();
        if [
            "error",
            "fail",
            "timeout",
            "timed out",
            "not found",
            "unsupported",
            "panic",
            "[crash]",
            "killed",
            "[desk]",
        ]
        .iter()
        .any(|w| low.contains(w))
        {
            s.push_str(l);
            s.push('\n');
        }
    }
    if s.is_empty() {
        s.push_str("(none)\n");
    }
    s
}

fn main(args: &[&str]) -> i32 {
    let log = match read_file("/proc/kmsg") {
        Some(l) => l,
        None => {
            eprintln!("report: the kernel's log is for root only (log in as root)");
            return 1;
        }
    };
    let mut out = String::new();
    out.push_str("Sefar OS hardware report\n\n");
    section(&mut out, "version", &file("/proc/version"));
    section(&mut out, "uptime (seconds)", &file("/proc/uptime"));
    section(&mut out, "processor", &file("/proc/cpuinfo"));
    section(&mut out, "memory", &file("/proc/meminfo"));
    section(
        &mut out,
        "PCI devices (slot vendor:device class subclass)",
        &os::try_pci_list().unwrap_or_else(|e| alloc::format!("PCI list unavailable: {e}")),
    );
    section(&mut out, "mounted", &file("/proc/mounts"));
    // Where the system stopped and how memory is used (measured since boot).
    section(&mut out, "stalls", &file("/proc/sefar-locks"));
    section(&mut out, "memory use", &file("/proc/sefar-mem"));
    section(&mut out, "scheduler", &file("/proc/sefar-sched"));
    section(&mut out, "disks", &file("/proc/sefar-disks"));
    section(&mut out, "lines that look like problems", &problems(&log));
    section(&mut out, "kernel log", &log);

    if args.get(1) == Some(&"-") {
        println!("{}", out);
        return 0;
    }
    // A USB drive first: the file is to be taken elsewhere.
    let mut dirs: Vec<String> = os::readdir("/media")
        .unwrap_or_default()
        .into_iter()
        .map(|(_, name)| format!("/media/{}", name))
        .collect();
    dirs.push(String::from("/disk"));
    dirs.push(String::from("/tmp"));
    for dir in dirs.iter().filter(|d| os::stat(d).is_ok()) {
        let path = (1..)
            .map(|n| format!("{}/report-{}.txt", dir, n))
            .find(|p| os::stat(p).is_err())
            .unwrap_or_default();
        if let Err(e) = libsefar::users::write_file(&path, &out) {
            eprintln!("report: cannot write {}: {:?}", path, e);
            continue;
        }
        println!("Saved {} ({} KiB).", path, out.len() / 1024 + 1);
        match dir.as_str() {
            "/tmp" => println!("No save partition (/disk): this copy is lost at shutdown."),
            "/disk" => println!("It is on this computer: no USB drive was found."),
            _ => println!("It is on the USB drive: eject it in Files before taking it out."),
        }
        return 0;
    }
    1
}
