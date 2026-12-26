// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! httpd: a small static web server.
//!
//! `httpd [PORT] [ROOT]` listens (default port 80; ROOT defaults to
//! /disk/www if it exists, else /etc/www). Each connection is handed to a
//! separate worker process (`httpd --worker ROOT`) on stdin/stdout, inetd
//! style, so slow clients never block others and a crashing worker cannot
//! take the server down.
//!
//! Least privilege: the listener keeps only NET + SPAWN; workers keep
//! nothing (they read files and use the socket they inherited).
//!
//! Supports GET and HEAD, files, directory listings, `/status` (JSON).
#![no_std]
#![no_main]

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;
use alloc::{format, vec};
use libsefar::net::Ipv4;
use libsefar::{self as os, cap, entry, o};

entry!(main);

const MAX_WORKERS: usize = 16;
const MAX_REQUEST: usize = 8192;

fn main(args: &[&str]) -> i32 {
    if args.get(1) == Some(&"--worker") {
        return worker(args.get(2).copied().unwrap_or("/etc/www"));
    }
    let port: u16 = args.get(1).and_then(|p| p.parse().ok()).unwrap_or(80);
    let root = match args.get(2) {
        Some(r) => String::from(*r),
        None if os::stat("/disk/www").is_ok_and(|s| s.kind == 2) => "/disk/www".into(),
        None => "/etc/www".into(),
    };
    if os::netinfo().up == 0 {
        os::eprintln!("httpd: no network device; not serving");
        return 0; // not a failure: init will not restart it
    }
    if os::sandbox(cap::NET | cap::SPAWN, &[]).is_err() {
        os::eprintln!("httpd: cannot enter sandbox");
        return 1;
    }
    let listener = match os::socket(os::SOCK_TCP).and_then(|l| os::listen(l, port).map(|_| l)) {
        Ok(l) => l,
        Err(e) => {
            os::eprintln!("httpd: cannot listen on port {}: {}", port, e);
            return 1;
        }
    };
    os::eprintln!("httpd: serving {} on port {}", root, port);
    let mut workers: Vec<u64> = Vec::new();
    loop {
        let (conn, ip, peer_port) = match os::accept(listener) {
            Ok(c) => c,
            Err(e) => {
                os::eprintln!("httpd: accept: {}", e);
                os::sleep_ms(100);
                continue;
            }
        };
        workers.retain(|&pid| matches!(os::try_wait(pid), Ok(None)));
        if workers.len() >= MAX_WORKERS {
            let _ = os::write(conn, b"HTTP/1.0 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            let _ = os::close(conn);
            continue;
        }
        match os::spawn("/bin/httpd", &["httpd", "--worker", &root], conn, conn) {
            Ok(pid) => workers.push(pid),
            Err(e) => os::eprintln!("httpd: worker for {}:{}: {}", Ipv4(ip), peer_port, e),
        }
        let _ = os::close(conn); // the worker holds its own reference
    }
}

// ---------------------------------------------------------------- worker

fn worker(root: &str) -> i32 {
    // Drop every capability: the worker only reads files and talks on the
    // socket it inherited as fd 0/1.
    if os::sandbox(0, &[]).is_err() {
        return 1;
    }
    let mut req = Vec::new();
    let mut buf = [0u8; 1024];
    while !req.windows(4).any(|w| w == b"\r\n\r\n") {
        match os::read(0, &mut buf) {
            Ok(0) | Err(_) => return 0,
            Ok(n) => req.extend_from_slice(&buf[..n]),
        }
        if req.len() > MAX_REQUEST {
            return respond(431, "text/plain", b"request header too large\n", false);
        }
    }
    let text = String::from_utf8_lossy(&req);
    let line = text.lines().next().unwrap_or("");
    let mut parts = line.split(' ');
    let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or("/"));
    let head = method == "HEAD";
    if method != "GET" && !head {
        return respond(
            405,
            "text/plain",
            b"only GET and HEAD are supported\n",
            head,
        );
    }
    let path = match url_path(target) {
        Some(p) => p,
        None => return respond(400, "text/plain", b"bad request path\n", head),
    };
    let code = serve(root, &path, head);
    os::eprintln!("httpd: {} {} -> {}", method, path, code);
    0
}

/// Decode %XX, drop the query, normalise. `None` for invalid input.
fn url_path(target: &str) -> Option<String> {
    let raw = target.split(['?', '#']).next()?;
    if !raw.starts_with('/') {
        return None;
    }
    let mut bytes = Vec::new();
    let b = raw.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = core::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            bytes.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            bytes.push(b[i]);
            i += 1;
        }
    }
    let s = String::from_utf8(bytes).ok()?;
    if s.contains('\0') {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    for c in s.split('/') {
        match c {
            "" | "." => {}
            ".." => {
                parts.pop(); // can never climb above the web root
            }
            c => parts.push(c),
        }
    }
    let mut p = format!("/{}", parts.join("/"));
    if s.ends_with('/') && p != "/" {
        p.push('/');
    }
    Some(p)
}

fn serve(root: &str, path: &str, head: bool) -> u16 {
    if path == "/status" {
        let s = os::sysinfo();
        let n = os::netinfo();
        let body = format!(
            "{{\"os\":\"Sefar OS\",\"uptime_ms\":{},\"memory_kib\":{{\"total\":{},\"free\":{}}},\"threads\":{},\"processes\":{},\"net\":{{\"rx_frames\":{},\"tx_frames\":{},\"irqs\":{}}}}}\n",
            s.uptime_ms,
            s.mem_total_kib,
            s.mem_free_kib,
            s.threads,
            s.processes,
            n.rx_frames,
            n.tx_frames,
            n.irqs
        );
        respond(200, "application/json", body.as_bytes(), head);
        return 200;
    }
    // Files under the web root; /etc/ is exposed read-only as a demo of
    // directory listings.
    let fs_path = if path.starts_with("/etc/") || path == "/etc" {
        String::from(path.trim_end_matches('/'))
    } else {
        format!(
            "{}{}",
            root.trim_end_matches('/'),
            path.trim_end_matches('/')
        )
    };
    let st = match os::stat(&fs_path) {
        Ok(st) => st,
        Err(_) => {
            respond(404, "text/html", b"<h1>404 Not Found</h1>\n", head);
            return 404;
        }
    };
    if st.kind == 2 {
        let index = format!("{}/index.html", fs_path);
        if os::stat(&index).is_ok_and(|s| s.kind == 1) {
            return send_file(&index, head);
        }
        let mut html = format!(
            "<!DOCTYPE html><meta charset=utf-8><title>Index of {0}</title><h1>Index of {0}</h1><ul>",
            path
        );
        let base = if path.ends_with('/') {
            String::from(path)
        } else {
            format!("{}/", path)
        };
        for (kind, name) in os::readdir(&fs_path).unwrap_or_default() {
            let slash = if kind == 'd' { "/" } else { "" };
            html.push_str(&format!(
                "<li><a href=\"{0}{1}{2}\">{1}{2}</a></li>",
                base,
                escape(&name),
                slash
            ));
        }
        html.push_str("</ul><p><small>Sefar OS httpd</small></p>\n");
        respond(200, "text/html; charset=utf-8", html.as_bytes(), head);
        return 200;
    }
    if st.kind != 1 {
        respond(403, "text/plain", b"forbidden\n", head);
        return 403;
    }
    send_file(&fs_path, head)
}

fn send_file(path: &str, head: bool) -> u16 {
    let Ok(fd) = os::open(path, o::READ) else {
        respond(403, "text/plain", b"forbidden\n", head);
        return 403;
    };
    let size = os::stat(path).map(|s| s.size).unwrap_or(0);
    let header = format!(
        "HTTP/1.0 200 OK\r\nServer: SefarOS-httpd/0.1\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        mime(path),
        size
    );
    let _ = write_all(header.as_bytes());
    if !head {
        let mut buf = vec![0u8; 8192];
        while let Ok(n) = os::read(fd, &mut buf) {
            if n == 0 || write_all(&buf[..n]).is_err() {
                break;
            }
        }
    }
    let _ = os::close(fd);
    200
}

fn respond(code: u16, ctype: &str, body: &[u8], head: bool) -> i32 {
    let reason = match code {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        431 => "Request Header Fields Too Large",
        _ => "Error",
    };
    let header = format!(
        "HTTP/1.0 {} {}\r\nServer: SefarOS-httpd/0.1\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        code,
        reason,
        ctype,
        body.len()
    );
    let _ = write_all(header.as_bytes());
    if !head {
        let _ = write_all(body);
    }
    0
}

fn write_all(mut d: &[u8]) -> os::Result<()> {
    while !d.is_empty() {
        let n = os::write(1, d)?;
        d = &d[n..];
    }
    Ok(())
}

fn mime(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css",
        "js" => "text/javascript",
        "json" => "application/json",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "svg" => "image/svg+xml",
        "txt" | "log" | "md" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
