// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! init: first user process and minimal service manager.
//!
//! 1. Shows /etc/motd.
//! 2. Starts the services listed in /etc/services. A service that exits
//!    with an error is restarted after a growing delay (1, 2, 4, 8, 16 s),
//!    at most 5 times; exit code 0 means "done" and is not restarted.
//! 3. Runs the session for the boot mode (`--mode=` from the kernel
//!    command line, chosen in the boot menu):
//!    - desktop: /bin/desktop, falling back to the text shell (/bin/sh)
//!      when there is no screen or the user leaves the desktop;
//!    - console: the text shell only;
//!    - server:  services only, plus a shell on the console (which also
//!      reads the serial port, so it works headless).
#![no_std]
#![no_main]

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;
use libsefar::{
    self as os, INHERIT, close, entry, eprintln, o, open, print, read, spawn, try_wait,
};

entry!(main);

const MAX_RESTARTS: u32 = 5;

struct Service {
    name: String,
    path: String,
    args: Vec<String>,
    pid: Option<u64>,
    restarts: u32,
    /// Uptime (ms) at which to restart a failed service.
    restart_at: Option<u64>,
    /// How many restarts it gets.
    max_restarts: u32,
    /// A display driver's package: started by the kernel after it checks
    /// the signature and the card (`driver_start`), not spawned.
    driver: bool,
}

impl Service {
    fn start(&mut self) {
        let mut argv: Vec<&str> = alloc::vec![self.name.as_str()];
        argv.extend(self.args.iter().map(|a| a.as_str()));
        let started = if self.driver {
            os::driver_start(&self.path, "")
        } else {
            spawn(&self.path, &argv, INHERIT, INHERIT)
        };
        match started {
            Ok(pid) => {
                self.pid = Some(pid);
                eprintln!("init: started {} (pid {})", self.name, pid);
            }
            Err(e) => eprintln!("init: cannot start {}: {}", self.name, e),
        }
    }
}

mod gpu_manager;

fn read_bytes(path: &str) -> Option<Vec<u8>> {
    let fd = open(path, o::READ).ok()?;
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    while let Ok(n) = read(fd, &mut buf) {
        if n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n]);
    }
    let _ = close(fd);
    Some(out)
}

fn read_file(path: &str) -> Option<String> {
    let fd = open(path, o::READ).ok()?;
    let mut out = Vec::new();
    let mut buf = [0u8; 1024];
    while let Ok(n) = read(fd, &mut buf) {
        if n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n]);
    }
    let _ = close(fd);
    Some(String::from_utf8_lossy(&out).into_owned())
}

/// First start of an installed system whose save partition carries
/// Firefox's packages (/disk/repo, copied from the USB drive by `install`):
/// install them with apt, on this console, before the session starts.
fn firefox_first_boot() {
    const REPO: &str = "file:///disk/repo";
    if os::stat("/disk/repo/dists").is_err() || os::stat("/data/sys/usr").is_err() {
        return;
    }
    let installed = read_file("/var/lib/sefar-apt/installed")
        .or_else(|| read_file("/var/lib/openos-apt/installed")) // old name
        .unwrap_or_default();
    if installed
        .lines()
        .any(|l| l.split_whitespace().next() == Some("firefox-esr"))
    {
        return;
    }
    os::splash(u64::MAX); // this prints for minutes: show the text log
    print!(
        "\nInstalling Firefox from this disk (no network needed); this takes a few minutes...\n"
    );
    let run = |argv: &[&str]| {
        spawn("/bin/apt", argv, INHERIT, INHERIT)
            .ok()
            .and_then(|pid| os::wait(pid).ok())
            == Some(0)
    };
    if run(&["apt", "--repo", REPO, "update"])
        && run(&["apt", "--repo", REPO, "install", "firefox-esr"])
    {
        print!("Firefox is installed. Start it with: firefox-esr\n\n");
    } else {
        print!(
            "Firefox could not be installed (see above). Try again: apt --repo {} install firefox-esr\n\n",
            REPO
        );
    }
}

fn main(args: &[&str]) -> i32 {
    let mode = args
        .iter()
        .find_map(|a| a.strip_prefix("--mode="))
        .unwrap_or("desktop");
    if let Some(motd) = read_file("/etc/motd") {
        print!("{}", motd);
    }
    let mut services: Vec<Service> = read_file("/etc/services")
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            Some(Service {
                name: w.next()?.into(),
                path: w.next()?.into(),
                args: w.map(String::from).collect(),
                pid: None,
                restarts: 0,
                restart_at: None,
                max_restarts: MAX_RESTARTS,
                driver: false,
            })
        })
        .collect();
    // The display driver, a program outside the kernel (docs/mkgi-plan.md):
    // started again once if it dies, then left off (the card keeps its
    // last picture). `display=firmware` on the kernel command line: none.
    if mode != "server"
        && !args.contains(&"--display=firmware")
        && let Some((name, path, pid)) = gpu_manager::select(args.contains(&"--gpu-auto"))
    {
        services.push(Service {
            name,
            path,
            args: Vec::new(),
            pid: Some(pid),
            restarts: 0,
            restart_at: None,
            max_restarts: 1,
            driver: true,
        });
    }
    // The sound service (docs/audio-plan.md): signed with the Sefar OS key
    // and started by the kernel after its check, like the display driver;
    // its socket goes in /run/audio. Without a sound card the kernel
    // refuses it and nothing else changes.
    if mode != "server"
        && os::stat("/lib/services/audio.sr").is_ok()
        && read_file("/proc/sefar-audio").is_some_and(|d| d.contains("output: codec"))
    {
        let _ = os::mkdir("/run/audio");
        services.push(Service {
            name: "audio".into(),
            path: "/lib/services/audio.sr".into(),
            args: Vec::new(),
            pid: None,
            restarts: 0,
            restart_at: None,
            max_restarts: MAX_RESTARTS,
            driver: true,
        });
    }
    for s in &mut services {
        if s.pid.is_none() {
            s.start();
        }
    }
    if args.contains(&"--audio-test") {
        let _ = spawn("/bin/play", &["play", "--selftest"], INHERIT, INHERIT);
    }
    // Only the opt-in, diskless developer image runs this fixed expression.
    if option_env!("SEFAR_D8_DEMO") == Some("1") {
        eprintln!("[d8] starting native V8");
        let cmd = [
            "/bin/d8",
            "-e",
            "print('Sefar V8 ' + version() + ' / JS result ' + [10, 20, 12].reduce((a,b) => a+b))",
        ];
        match spawn(cmd[0], &cmd, INHERIT, INHERIT) {
            Ok(pid) => eprintln!("[d8] exit: {:?}", os::wait(pid)),
            Err(e) => eprintln!("[d8] cannot start: {e}"),
        }
    }
    if option_env!("SEFAR_DISPLAY_TEST") == Some("1") {
        match spawn(
            "/bin/wltest",
            &["wltest", "sefar-display"],
            INHERIT,
            INHERIT,
        ) {
            Ok(pid) => eprintln!("[Sefar] display exit {:?}", os::wait(pid)),
            Err(e) => eprintln!("[Sefar] display launch failed {e}"),
        }
    }
    if option_env!("SEFAR_HEADLESS_TEST") == Some("1") {
        let cmd = [
            "/bin/sefar-browser",
            "--dump-dom",
            "--disable-gpu",
            "--in-process-gpu",
            "--js-flags=--jitless",
            "--user-data-dir=/tmp/sefar-browser",
            "file:///bin/sefar-layout.html",
        ];
        eprintln!("[Sefar] starting browser layout test");
        match spawn(cmd[0], &cmd, INHERIT, INHERIT) {
            Ok(pid) => eprintln!("[Sefar] browser exit {:?}", os::wait(pid)),
            Err(e) => eprintln!("[Sefar] browser launch failed {e}"),
        }
    }
    if args.contains(&"--c-test") {
        c_test();
    }
    os::splash(9); // the boot splash's bar: services started

    firefox_first_boot();

    // `login no` in system.cfg starts the shell directly (no password).
    let cfg = read_file("/disk/system.cfg").or_else(|| read_file("/etc/system.cfg"));
    let login = !cfg.unwrap_or_default().lines().any(|l| {
        let mut w = l.split('#').next().unwrap_or("").split_whitespace();
        w.next() == Some("login") && w.next() == Some("no")
    });
    let console: (&str, &str) = if login {
        ("/bin/login", "login")
    } else {
        ("/bin/sh", "sh")
    };
    let mut desktop = mode == "desktop";
    if mode == "server" {
        let n = os::netinfo();
        print!("Server mode: no graphical session. Services:");
        for s in &services {
            print!(" {}", s.name);
        }
        print!("\n");
        if n.up != 0 {
            print!(
                "Network: {} (web: http://{}/ inside the network;",
                libsefar::net::Ipv4(n.ip as u32),
                libsefar::net::Ipv4(n.ip as u32)
            );
            print!(" from the host with `make run MODE=server`: http://localhost:8080/)\n");
        }
        print!("Shell on this console (serial). Ctrl+C stops a command.\n\n");
    } else if mode == "console" {
        print!("Text console mode.\n");
    }
    let mut session = if desktop {
        {
            let installed = args.contains(&"--installed");
            let argv: &[&str] = if installed {
                &["desktop", "--installed"]
            } else {
                &["desktop"]
            };
            spawn("/bin/desktop", argv, INHERIT, INHERIT).ok()
        }
    } else {
        None
    };
    if desktop && session.is_none() {
        desktop = false;
    }
    loop {
        let now = os::sysinfo().uptime_ms;
        for s in &mut services {
            if let Some(at) = s.restart_at
                && now >= at
            {
                s.restart_at = None;
                s.start();
            }
            let Some(pid) = s.pid else { continue };
            if let Ok(Some(code)) = try_wait(pid) {
                s.pid = None;
                if code == 0 {
                    eprintln!("init: {} finished", s.name);
                } else if s.restarts < s.max_restarts {
                    let delay = 1000u64 << s.restarts;
                    s.restarts += 1;
                    eprintln!(
                        "init: {} exited with {}; restarting in {} s ({}/{})",
                        s.name,
                        code,
                        delay / 1000,
                        s.restarts,
                        s.max_restarts
                    );
                    s.restart_at = Some(now + delay);
                } else {
                    eprintln!("init: {} keeps failing; giving up", s.name);
                }
            }
        }
        let finished = match session {
            Some(pid) => match try_wait(pid) {
                Ok(Some(code)) => Some(code),
                Ok(None) => None,
                Err(_) => Some(-1),
            },
            None => Some(-1),
        };
        if let Some(code) = finished {
            if desktop {
                if code == 0 {
                    print!("\nDesktop closed. Text console:\n");
                } else {
                    eprintln!("init: desktop exited with {}; using the text console", code);
                }
                desktop = false;
            } else if session.is_some() && !login {
                eprintln!("init: shell exited with {}; restarting", code);
            }
            os::splash(u64::MAX); // the text console needs the screen
            session = spawn(console.0, &[console.1], INHERIT, INHERIT).ok();
            if session.is_none() {
                eprintln!("init: cannot start {}", console.0);
                os::sleep_ms(1000);
            }
        }
        os::sleep_ms(200);
    }
}

/// `--c-test`: run each native C program in /lib/c-tests (built on relibc,
/// docs/c1-libc-plan.md) and report how it ended (scripts/test-c.py).
fn c_test() {
    const DIR: &str = "/lib/c-tests";
    let mut names: Vec<String> = os::readdir(DIR)
        .unwrap_or_default()
        .into_iter()
        .filter(|(kind, _)| *kind != 'd')
        .map(|(_, name)| name)
        .collect();
    names.sort();
    for name in &names {
        let path = alloc::format!("{DIR}/{name}");
        match spawn(&path, &[name.as_str(), "one", "two"], INHERIT, INHERIT) {
            Ok(pid) => match os::wait(pid) {
                Ok(code) => eprintln!("[c-test] {name} exited {code}"),
                Err(e) => eprintln!("[c-test] {name} wait failed: {e}"),
            },
            Err(e) => eprintln!("[c-test] {name} cannot start: {e}"),
        }
    }
    eprintln!("[c-test] done ({} programs)", names.len());
}
