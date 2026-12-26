// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The client against a real server: the host's `openssl s_server` with a
//! throwaway certificate made for the test. The verifier here accepts any
//! certificate; it exists only in tests (part 3 brings the real one).

use crate::client::{Client, Error, Suite, Verifier};
use alloc::string::String;
use alloc::vec::Vec;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct TrustAll;
impl Verifier for TrustAll {
    fn verify_chain(&self, certs: &[Vec<u8>], _: &str, _: u64) -> Result<Vec<u8>, String> {
        Ok(certs[0].clone())
    }
    fn verify_signature(&self, _: &[u8], _: u16, _: &[u8], _: &[u8]) -> bool {
        true
    }
}

struct Refuse;
impl Verifier for Refuse {
    fn verify_chain(&self, _: &[Vec<u8>], _: &str, _: u64) -> Result<Vec<u8>, String> {
        Err("not trusted".into())
    }
    fn verify_signature(&self, _: &[u8], _: u16, _: &[u8], _: &[u8]) -> bool {
        false
    }
}

fn openssl() -> Option<&'static str> {
    [
        "/opt/homebrew/bin/openssl",
        "/usr/local/bin/openssl",
        "/usr/bin/openssl",
    ]
    .into_iter()
    .find(|p| std::path::Path::new(p).exists())
}

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Start s_server with `key_args` (the key type) and `suite`; return it and its port.
fn server(tag: &str, key_args: &[&str], suite: &str) -> Option<(Server, u16)> {
    let ossl = openssl()?;
    let dir = std::env::temp_dir().join(std::format!("sefar-tls-{}-{}", std::process::id(), tag));
    std::fs::create_dir_all(&dir).unwrap();
    let (key, cert) = (dir.join("key.pem"), dir.join("cert.pem"));
    let mut args = std::vec![
        "req",
        "-x509",
        "-nodes",
        "-days",
        "1",
        "-subj",
        "/CN=test.local"
    ];
    args.extend_from_slice(key_args);
    let ok = Command::new(ossl)
        .args(&args)
        .arg("-keyout")
        .arg(&key)
        .arg("-out")
        .arg(&cert)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .success();
    assert!(ok, "openssl req failed");
    for _ in 0..20 {
        let port = 20000 + (std::process::id() as u16 % 20000) + (rand_u16() % 5000);
        let child = Command::new(ossl)
            .args([
                "s_server",
                "-quiet",
                "-tls1_3",
                "-www",
                "-ciphersuites",
                suite,
                "-accept",
            ])
            .arg(std::format!("{port}"))
            .arg("-key")
            .arg(&key)
            .arg("-cert")
            .arg(&cert)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let s = Server(child);
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(3) {
            if TcpStream::connect(("127.0.0.1", port)).is_ok() {
                return Some((s, port));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    panic!("s_server did not start");
}

fn rand_u16() -> u16 {
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap();
    (t.subsec_nanos() ^ (t.subsec_nanos() >> 16)) as u16
}

fn random64() -> [u8; 64] {
    let mut r = [0u8; 64];
    std::fs::File::open("/dev/urandom")
        .unwrap()
        .read_exact(&mut r)
        .unwrap();
    r
}

/// Handshake, send a GET, read the response until the server closes.
fn fetch(port: u16, v: &dyn Verifier) -> Result<(Client<'_>, Vec<u8>), Error> {
    let mut sock = TcpStream::connect(("127.0.0.1", port)).unwrap();
    sock.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut c = Client::new("test.local", v, random64(), 0);
    let mut buf = [0u8; 4096];
    let mut sent = false;
    let mut body = Vec::new();
    loop {
        let out = c.take_output();
        if !out.is_empty() {
            sock.write_all(&out).unwrap();
        }
        if c.is_connected() && !sent {
            c.write(b"GET / HTTP/1.0\r\n\r\n")?;
            sock.write_all(&c.take_output()).unwrap();
            sent = true;
        }
        let n = sock.read(&mut buf).unwrap_or_default();
        if n == 0 {
            body.extend(c.take_plaintext());
            c.eof()?;
            return Ok((c, body));
        }
        c.read(&buf[..n])?;
        body.extend(c.take_plaintext());
        if c.is_closed() {
            return Ok((c, body));
        }
    }
}

fn check(tag: &str, key: &[&str], suite_name: &str, suite: Suite) {
    let Some((_srv, port)) = server(tag, key, suite_name) else {
        std::eprintln!("no openssl: skipped");
        return;
    };
    let (c, body) = fetch(port, &TrustAll).unwrap();
    assert_eq!(c.suite(), Some(suite));
    assert!(!c.certificates().is_empty());
    let text = String::from_utf8_lossy(&body);
    assert!(text.starts_with("HTTP/1.0 200"), "got: {text:.200}");
    assert!(text.contains(suite_name), "s_server reports the suite");
}

const EC: &[&str] = &["-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256"];
const RSA: &[&str] = &["-newkey", "rsa:2048"];

#[test]
fn openssl_aes128() {
    check("a128", EC, "TLS_AES_128_GCM_SHA256", Suite::Aes128Gcm);
}

#[test]
fn openssl_aes256() {
    check("a256", RSA, "TLS_AES_256_GCM_SHA384", Suite::Aes256Gcm);
}

#[test]
fn openssl_chacha() {
    check(
        "chacha",
        EC,
        "TLS_CHACHA20_POLY1305_SHA256",
        Suite::Chacha20,
    );
}

#[test]
fn refused_certificate_stops_the_handshake() {
    let Some((_srv, port)) = server("refuse", EC, "TLS_AES_128_GCM_SHA256") else {
        return;
    };
    match fetch(port, &Refuse) {
        Err(Error::Certificate(_)) => {}
        Err(e) => panic!("wrong error {e:?}"),
        Ok(_) => panic!("connected with a refused certificate"),
    }
}

/// s_server with a certificate from `pki_tests::pki` (and its chain).
fn pki_server(dir: &std::path::Path, leaf: &str, extra: &[&str]) -> (Server, u16) {
    for _ in 0..20 {
        let port = 20000 + (rand_u16() % 30000);
        let child = Command::new(openssl().unwrap())
            .current_dir(dir)
            .args(["s_server", "-quiet", "-tls1_3", "-www", "-accept"])
            .arg(std::format!("{port}"))
            .args([
                "-key",
                &std::format!("{leaf}.key"),
                "-cert",
                &std::format!("{leaf}.pem"),
                "-cert_chain",
                "chain.pem",
            ])
            .args(extra)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let s = Server(child);
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(3) {
            if TcpStream::connect(("127.0.0.1", port)).is_ok() {
                return (s, port);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    panic!("s_server did not start");
}

fn fetch_as(port: u16, v: &dyn Verifier, name: &str) -> Result<Vec<u8>, Error> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let mut sock = TcpStream::connect(("127.0.0.1", port)).unwrap();
    sock.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut c = Client::new(name, v, random64(), now);
    let (mut buf, mut sent, mut body) = ([0u8; 4096], false, Vec::new());
    loop {
        sock.write_all(&c.take_output()).unwrap();
        if c.is_connected() && !sent {
            c.write(b"GET / HTTP/1.0\r\n\r\n")?;
            sock.write_all(&c.take_output()).unwrap();
            sent = true;
        }
        let n = sock.read(&mut buf).unwrap_or_default();
        if n == 0 {
            c.eof()?;
            return Ok(body);
        }
        c.read(&buf[..n])?;
        body.extend(c.take_plaintext());
        if c.is_closed() {
            return Ok(body);
        }
    }
}

#[test]
fn real_verification_ecdsa_and_rsa_pss() {
    let Some(dir) = crate::pki_tests::pki("hs") else {
        return;
    };
    let roots = crate::pki_tests::roots(&dir);
    // ECDSA P-256 CertificateVerify, and RSA-PSS (sha256 and sha384).
    for (leaf, extra) in [
        ("ec", &[][..]),
        ("rsa", &["-sigalgs", "rsa_pss_rsae_sha256"][..]),
        ("rsa", &["-sigalgs", "rsa_pss_rsae_sha384"][..]),
    ] {
        let (_srv, port) = pki_server(&dir, leaf, extra);
        let body = fetch_as(port, &roots, "test.local").unwrap();
        assert!(
            String::from_utf8_lossy(&body).starts_with("HTTP/1.0 200"),
            "{leaf} {extra:?}"
        );
        // The wrong name is refused during the handshake.
        match fetch_as(port, &roots, "example.com") {
            Err(Error::Certificate(_)) => {}
            r => panic!("{leaf}: {r:?}"),
        }
    }
    // A store without the test root refuses the server.
    let (_srv, port) = pki_server(&dir, "ec", &[]);
    assert!(matches!(
        fetch_as(port, &crate::x509::Roots::default(), "test.local"),
        Err(Error::Certificate(_))
    ));
}

/// Real sites with the shipped Mozilla roots (needs the internet):
/// cargo test real_sites -- --ignored --nocapture
#[test]
#[ignore]
fn real_sites() {
    use std::net::ToSocketAddrs;
    let pem = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/ca/cacert.pem"),
    )
    .unwrap();
    let mut roots = crate::x509::Roots::default();
    roots.add_pem(&pem).unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    for host in [
        "example.com",
        "www.google.com",
        "github.com",
        "api.deepseek.com",
        "www.wikipedia.org",
        "curl.se",
        "deb.debian.org",
        "security.debian.org",
        "cloudflare.com",
        "expired.badssl.com",
        "wrong.host.badssl.com",
        "self-signed.badssl.com",
    ] {
        let Some(addr) = (host, 443)
            .to_socket_addrs()
            .ok()
            .and_then(|mut a| a.next())
        else {
            std::println!("{host:28} (cannot resolve from here)");
            continue;
        };
        let Ok(mut sock) = TcpStream::connect_timeout(&addr, Duration::from_secs(5)) else {
            std::println!("{host:28} (cannot connect from here)");
            continue;
        };
        sock.set_read_timeout(Some(Duration::from_secs(8))).unwrap();
        let mut c = Client::new(host, &roots, random64(), now);
        let mut buf = [0u8; 8192];
        let mut res: Result<(), Error> = Ok(());
        while !c.is_connected() {
            sock.write_all(&c.take_output()).unwrap();
            let n = sock.read(&mut buf).unwrap_or_default();
            if n == 0 {
                res = Err(Error::Truncated);
                break;
            }
            if let Err(e) = c.read(&buf[..n]) {
                res = Err(e);
                break;
            }
        }
        let status = if res.is_ok() {
            c.write(
                std::format!("HEAD / HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n")
                    .as_bytes(),
            )
            .unwrap();
            sock.write_all(&c.take_output()).unwrap();
            let mut text = Vec::new();
            while text.len() < 20 {
                let n = sock.read(&mut buf).unwrap_or_default();
                if n == 0 || c.read(&buf[..n]).is_err() {
                    break;
                }
                sock.write_all(&c.take_output()).unwrap();
                text.extend(c.take_plaintext());
            }
            String::from_utf8_lossy(&text)
                .lines()
                .next()
                .unwrap_or("")
                .into()
        } else {
            String::new()
        };
        std::println!("{host:28} {:?} {:?} {status}", c.suite(), res);
    }
}
