// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! nc HOST PORT [TEXT]: connect, send TEXT (plus newline), print the reply.
//! nc -l PORT: accept one connection and echo everything back.
#![no_std]
#![no_main]
extern crate alloc;
use alloc::vec::Vec;
use libsefar::net::{Ipv4, TcpStream, resolve};
use libsefar::{self as os, entry, print, println};

entry!(main);

fn main(args: &[&str]) -> i32 {
    match args {
        [_, "-l", port] => serve(port.parse().unwrap_or(0)),
        [_, host, port, text @ ..] => client(host, port.parse().unwrap_or(0), text),
        _ => {
            os::eprintln!("usage: nc HOST PORT [TEXT]  |  nc -l PORT");
            2
        }
    }
}

/// Send TEXT, then print the reply until the peer closes the connection
/// or stays silent for 2 seconds.
fn client(host: &str, port: u16, text: &[&str]) -> i32 {
    let r = (|| {
        let s = TcpStream::connect(resolve(host)?, port)?;
        if !text.is_empty() {
            let mut msg = text.join(" ");
            msg.push('\n');
            s.write_all(msg.as_bytes())?;
        }
        let mut out = Vec::new();
        let mut buf = [0u8; 2048];
        let mut quiet = 0;
        while quiet < 200 {
            if os::fd_ready(s.0) {
                let n = os::read(s.0, &mut buf)?;
                if n == 0 {
                    break;
                }
                out.extend_from_slice(&buf[..n]);
                quiet = 0;
            } else {
                os::sleep_ms(10);
                quiet += 1;
            }
        }
        Ok::<_, os::Errno>(out)
    })();
    match r {
        Ok(out) => {
            print!("{}", alloc::string::String::from_utf8_lossy(&out));
            0
        }
        Err(e) => {
            os::eprintln!("nc: {}:{}: {}", host, port, e);
            1
        }
    }
}

fn serve(port: u16) -> i32 {
    let r = (|| {
        let l = os::socket(os::SOCK_TCP)?;
        os::listen(l, port)?;
        println!("nc: listening on port {}", port);
        let (c, ip, p) = os::accept(l)?;
        println!("nc: connection from {}:{}", Ipv4(ip), p);
        let s = TcpStream(c);
        let mut buf = [0u8; 1024];
        let mut total = 0;
        loop {
            let n = os::read(s.0, &mut buf)?;
            if n == 0 {
                break;
            }
            total += n;
            s.write_all(&buf[..n])?;
        }
        let _ = os::close(l);
        Ok::<_, os::Errno>(total)
    })();
    match r {
        Ok(n) => {
            println!("nc: echoed {} bytes", n);
            0
        }
        Err(e) => {
            os::eprintln!("nc: {}", e);
            1
        }
    }
}
