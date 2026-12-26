// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! `install`: put Sefar OS on a disk of this computer, so it starts without
//! the USB drive or ISO. The whole disk is erased: a boot partition (Sefar Boot,
//! the kernel, the system image), a save partition (SEFAR, `/disk` on
//! the next start) and an ext2 data partition (SEFAR-DATA, `/data`).
//!
//!   install                 list the disks
//!   install DISK            install on DISK (asks you to confirm)
//!   install --yes DISK      no questions (for scripts and tests)
//!   install --update DISK   put this version on a disk that has an earlier
//!                           Sefar OS; its accounts and files stay
//!   install --file FILE     update the running system from FILE, an
//!                           .update file signed by Sefar OS
//!
//! With `--yes` these two ask nothing either; the kernel still asks at the
//! screen when a desktop runs.
//!
//! Root only; the kernel refuses agents and sandboxed programs, the disk
//! the running system saves to, and read-only disks.
#![no_std]
#![no_main]
extern crate alloc;
use alloc::string::String;
use libsefar::{self as os, entry, eprintln, print, println, users};

entry!(main);

fn size(sectors: u64) -> String {
    let mib = sectors / 2048;
    if mib >= 10 * 1024 {
        alloc::format!("{} GiB", mib / 1024)
    } else {
        alloc::format!("{} MiB", mib)
    }
}

fn list(disks: &[os::Disk]) {
    println!("Disks:");
    for d in disks {
        let mut notes = alloc::vec::Vec::new();
        if d.boot {
            notes.push("the system started from it, cannot be used");
        } else if d.raid {
            notes.push("part of a RAID array (Intel RST), cannot be used");
        } else if d.in_use && d.earlier {
            notes.push("an earlier Sefar OS install, holds /disk: its saved files will be erased");
        } else if d.in_use {
            notes.push("holds /disk, cannot be used");
        }
        if d.read_only {
            notes.push("read-only");
        }
        if d.partitioned {
            notes.push("has partitions: they will be erased");
        }
        if d.earlier && !d.boot {
            notes.push("can be updated instead (install --update)");
        }
        println!(
            "  {:<8} {:>9}  {}",
            d.name,
            size(d.sectors),
            notes.join(", ")
        );
    }
}

/// Why an update did not happen: the exit code, which the desktop's window
/// puts in words (userspace/desktop/src/installer.rs), and a text.
fn refused(e: os::Errno) -> (i32, &'static str) {
    match e.0 {
        13 /* Acces */ => (11, "the file is not signed by Sefar OS, or was changed"),
        22 /* Inval */ => (12, "the file is damaged, or is not an update"),
        17 /* Exist */ => (13, "the version there is the same or newer"),
        28 /* NoSpc */ => (14, "the boot partition is too small for two versions: update from the USB drive"),
        19 /* NoDev */ => (15, "this system did not start from a disk it is installed on"),
        1 /* Perm */ => (16, "not allowed"),
        38 /* NoSys */ => (17, "this update needs a newer boot loader: update from the USB drive"),
        16 /* Busy */ => (18, "another update is running, or the disk is in use"),
        _ => (1, "the disk could not be written"),
    }
}

fn asked(yes: bool, question: &str) -> bool {
    if yes {
        return true;
    }
    print!("{} Type yes: ", question);
    let ok = users::read_line(true).as_deref().map(str::trim) == Some("yes");
    if !ok {
        println!("Not confirmed; nothing was changed.");
    }
    ok
}

fn finish(r: os::Result<()>) -> i32 {
    match r {
        Ok(()) => {
            println!("Done. The new version starts when you restart.");
            0
        }
        Err(e) => {
            let (code, why) = refused(e);
            eprintln!("install: {}", why);
            code
        }
    }
}

fn update_from(path: &str, yes: bool) -> i32 {
    let fd = match os::open(path, os::o::READ) {
        Ok(fd) => fd,
        Err(e) => {
            eprintln!("install: {}: {}", path, e);
            return 12;
        }
    };
    if !asked(yes, "Update this system? Its accounts and files stay.") {
        return 1;
    }
    println!("Updating...");
    finish(os::system_update(fd))
}

fn main(args: &[&str]) -> i32 {
    let mut yes = false;
    let mut update = false;
    let mut file = None;
    let mut target = None;
    let mut args = args.iter().skip(1);
    while let Some(a) = args.next() {
        match *a {
            "--yes" => yes = true,
            "--update" => update = true,
            "--file" => file = args.next(),
            "-h" | "--help" => {
                println!(
                    "usage: install [--yes] [--update] [DISK]   (without DISK: list the disks)"
                );
                println!("       install [--yes] --file FILE.update");
                return 0;
            }
            d => target = Some(d),
        }
    }
    if let Some(path) = file {
        return update_from(path, yes);
    }
    let disks = match os::disk_list() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("install: cannot list disks: {}", e);
            return 1;
        }
    };
    let Some(name) = target else {
        list(&disks);
        println!("Run `install DISK` to install Sefar OS there (the disk is erased).");
        return 0;
    };
    let Some(d) = disks.iter().find(|d| d.name == name) else {
        eprintln!("install: no disk named {}", name);
        list(&disks);
        return 2;
    };
    if os::getuid() != 0 {
        eprintln!("install: only root can install");
        return 1;
    }
    if !d.installable() {
        eprintln!(
            "install: {} cannot be used ({})",
            d.name,
            if d.boot {
                "the system started from it"
            } else if d.raid {
                "it is part of a RAID array: installing would break the array"
            } else if d.in_use {
                "it holds /disk"
            } else {
                "read-only"
            }
        );
        return 1;
    }
    if update {
        if !d.earlier {
            eprintln!("install: {} has no Sefar OS to update", d.name);
            return 15;
        }
        let question = alloc::format!(
            "Update Sefar OS on {} ({})? Its accounts and files stay.",
            d.name,
            size(d.sectors)
        );
        if !asked(yes, &question) {
            return 1;
        }
        println!("Updating...");
        return finish(os::update_disk(d.index, d.sectors));
    }
    println!(
        "Install Sefar OS on {} ({}). EVERYTHING on this disk will be erased.",
        d.name,
        size(d.sectors)
    );
    if !yes {
        print!("Type the disk's name to confirm: ");
        if users::read_line(true).as_deref().map(str::trim) != Some(d.name.as_str()) {
            println!("Not confirmed; nothing was changed.");
            return 1;
        }
        print!("Erase {} and install? Type yes: ", d.name);
        if users::read_line(true).as_deref().map(str::trim) != Some("yes") {
            println!("Not confirmed; nothing was changed.");
            return 1;
        }
    }
    println!("Installing (this takes a while)...");
    match os::install(d.index, d.sectors, true) {
        Ok(()) => {
            println!("Done. Sefar OS is installed on {}.", d.name);
            println!(
                "Remove the USB drive or ISO and restart. If the computer still starts another system, choose this disk in its boot menu (often F12), and turn Secure Boot off."
            );
            0
        }
        Err(e) => {
            eprintln!("install: {}", e);
            1
        }
    }
}
