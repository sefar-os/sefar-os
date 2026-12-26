// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! http URL: fetch a page with HTTP/1.0 GET and print the body.
//!
//! https:// URLs use TLS 1.3 (crates/tls). The server's certificate must
//! lead to a root in /etc/ssl/cert.pem (Mozilla's list, from curl.se) or in
//! a file given with --cacert; there is no option to skip the check.
#![no_std]
#![no_main]
extern crate alloc;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use libsefar::net::{TcpStream, host_port, resolve};
use libsefar::users::read_file;
use libsefar::{self as os, entry};
use tls::client::{Client, Error as TlsError};
use tls::x509::Roots;

entry!(main);

const SYSTEM_ROOTS: &str = "/etc/ssl/cert.pem";

/// A connection, plain or encrypted.
enum Conn<'v> {
    Plain(TcpStream),
    /// The bool: the server closed without TLS close_notify.
    Tls(TcpStream, alloc::boxed::Box<Client<'v>>, bool),
}

fn tls_msg(e: TlsError) -> String {
    match e {
        TlsError::Certificate(why) => format!("certificate refused: {why}"),
        TlsError::BadSignature => "the server's signature does not verify".into(),
        TlsError::BadFinished | TlsError::BadRecord => "the connection was tampered with".into(),
        TlsError::Alert(a) => format!("the server ended the connection (TLS alert {a})"),
        TlsError::Truncated => "the connection was cut off before the end".into(),
        TlsError::Protocol(p) => format!("TLS: {p}"),
        TlsError::Closed => "the connection is closed".into(),
    }
}

impl Conn<'_> {
    fn send_raw(s: &TcpStream, d: &[u8]) -> Result<(), String> {
        if d.is_empty() {
            return Ok(());
        }
        s.write_all(d).map_err(|e| e.to_string())
    }

    fn write_all(&mut self, d: &[u8]) -> Result<(), String> {
        match self {
            Conn::Plain(s) => Self::send_raw(s, d),
            Conn::Tls(s, c, _) => {
                c.write(d).map_err(tls_msg)?;
                Self::send_raw(s, &c.take_output())
            }
        }
    }

    /// The next piece of the response; empty at the end.
    fn recv(&mut self, buf: &mut [u8]) -> Result<Vec<u8>, String> {
        match self {
            Conn::Plain(s) => {
                let n = os::read(s.0, buf).map_err(|e| e.to_string())?;
                Ok(buf[..n].to_vec())
            }
            Conn::Tls(s, c, cut) => loop {
                if c.is_closed() {
                    return Ok(Vec::new());
                }
                let n = os::read(s.0, buf).map_err(|e| e.to_string())?;
                if n == 0 {
                    // Decided by the caller: fine only if the whole
                    // body (Content-Length) arrived.
                    *cut = c.eof().is_err();
                    return Ok(Vec::new());
                }
                let r = c.read(&buf[..n]);
                Self::send_raw(s, &c.take_output())?;
                r.map_err(tls_msg)?;
                let p = c.take_plaintext();
                if !p.is_empty() {
                    return Ok(p);
                }
            },
        }
    }

    /// Run the TLS handshake to the end.
    fn handshake(&mut self) -> Result<(), String> {
        let Conn::Tls(s, c, _) = self else {
            return Ok(());
        };
        let mut buf = [0u8; 4096];
        Self::send_raw(s, &c.take_output())?;
        while !c.is_connected() {
            let n = os::read(s.0, &mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                return Err("the server closed the connection during the handshake".into());
            }
            let r = c.read(&buf[..n]);
            Self::send_raw(s, &c.take_output())?;
            r.map_err(tls_msg)?;
        }
        Ok(())
    }
}

fn main(args: &[&str]) -> i32 {
    let mut url = None;
    let mut extra_ca = None;
    let mut it = args.iter().skip(1);
    while let Some(a) = it.next() {
        match *a {
            "--cacert" => extra_ca = it.next().copied(),
            _ => url = Some(*a),
        }
    }
    let Some(url) = url else {
        os::eprintln!("usage: http [--cacert FILE.pem] http[s]://HOST[:PORT]/PATH");
        return 2;
    };
    let (secure, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        os::eprintln!("http: the URL must start with http:// or https://");
        return 2;
    };
    let (hostport, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let Some((host, port)) = host_port(hostport, if secure { 443 } else { 80 }) else {
        os::eprintln!("http: bad port");
        return 2;
    };

    // The roots, read only for https.
    let mut roots = Roots::default();
    if secure {
        if let Some(pem) = read_file(SYSTEM_ROOTS)
            && let Err(e) = roots.add_pem(&pem)
        {
            os::eprintln!("http: {SYSTEM_ROOTS}: {e}");
            return 1;
        }
        if let Some(f) = extra_ca {
            match read_file(f).map(|pem| roots.add_pem(&pem)) {
                Some(Ok(_)) => {}
                Some(Err(e)) => {
                    os::eprintln!("http: {f}: {e}");
                    return 1;
                }
                None => {
                    os::eprintln!("http: cannot read {f}");
                    return 1;
                }
            }
        }
        if roots.is_empty() {
            os::eprintln!("http: no trusted root certificates ({SYSTEM_ROOTS} is missing)");
            return 1;
        }
    }

    // Stream the response: headers are parsed, the body goes straight to
    // stdout (no buffering, so large downloads fit in a small heap).
    let r = (|| {
        let ip = resolve(&host).map_err(|e| e.to_string())?;
        let s = TcpStream::connect(ip, port).map_err(|e| e.to_string())?;
        let mut conn = if secure {
            let mut random = [0u8; 64];
            os::getrandom(&mut random);
            let now = os::clock().0.max(0) as u64;
            Conn::Tls(
                s,
                alloc::boxed::Box::new(Client::new(&host, &roots, random, now)),
                false,
            )
        } else {
            Conn::Plain(s)
        };
        conn.handshake()?;
        let req = format!(
            "GET {} HTTP/1.0\r\nHost: {}\r\nUser-Agent: SefarOS-http/0.2\r\nConnection: close\r\n\r\n",
            path, host
        );
        conn.write_all(req.as_bytes())?;
        let mut head: Vec<u8> = Vec::new();
        let mut buf = [0u8; 4096];
        let mut status = String::new();
        let mut in_body = false;
        let mut length: Option<usize> = None;
        let mut got = 0usize;
        loop {
            let piece = conn.recv(&mut buf)?;
            if piece.is_empty() {
                break;
            }
            let mut chunk = &piece[..];
            if !in_body {
                let before = head.len();
                head.extend_from_slice(chunk);
                let Some(i) = head.windows(4).position(|w| w == b"\r\n\r\n") else {
                    if head.len() > 16 * 1024 {
                        return Err("response headers too long".to_string());
                    }
                    continue;
                };
                status = String::from(
                    core::str::from_utf8(&head[..i])
                        .unwrap_or("")
                        .lines()
                        .next()
                        .unwrap_or(""),
                );
                os::eprintln!("{}", status);
                length = core::str::from_utf8(&head[..i])
                    .unwrap_or("")
                    .lines()
                    .find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        if k.eq_ignore_ascii_case("content-length") {
                            v.trim().parse().ok()
                        } else {
                            None
                        }
                    });
                chunk = &piece[i + 4 - before..];
                in_body = true;
            }
            got += chunk.len();
            let mut c = chunk;
            while !c.is_empty() {
                let w = os::write(1, c).map_err(|e| e.to_string())?;
                c = &c[w..];
            }
        }
        // A TLS connection that ended without close_notify may have been
        // cut short by someone on the path: accept it only when the
        // announced length arrived.
        if let Conn::Tls(_, _, true) = conn
            && length != Some(got)
        {
            return Err(tls_msg(TlsError::Truncated));
        }
        Ok::<_, String>(status)
    })();
    match r {
        Ok(status) if status.split(' ').nth(1) == Some("200") => 0,
        Ok(_) => 1,
        Err(e) => {
            os::eprintln!("http: {}: {}", url, e);
            1
        }
    }
}
