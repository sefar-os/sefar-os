// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Certificates and signatures against the host's OpenSSL: it makes a
//! root, an intermediate and server certificates at test time; the code
//! must accept them and refuse altered or wrong ones.

use crate::client::Verifier;
use crate::ecdsa::{self, Curve};
use crate::rsa::{HashAlg, PublicKey};
use crate::x509::{Cert, Key, Roots, name_matches, parse_spki};
use alloc::string::String;
use alloc::vec::Vec;
use std::path::{Path, PathBuf};
use std::process::Command;

fn openssl() -> Option<&'static str> {
    ["/opt/homebrew/bin/openssl", "/usr/local/bin/openssl"]
        .into_iter()
        .find(|p| Path::new(p).exists())
}

fn run(dir: &Path, args: &[&str]) {
    let o = Command::new(openssl().unwrap())
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "openssl {:?}: {}",
        args,
        String::from_utf8_lossy(&o.stderr)
    );
}

fn read(dir: &Path, f: &str) -> Vec<u8> {
    std::fs::read(dir.join(f)).unwrap()
}

/// root (P-384) -> intermediate (RSA 2048, signed ECDSA-SHA384)
/// -> server certificates: ec.crt (P-256, signed RSA-SHA256) and
/// rsa.crt (RSA, signed RSA-PSS-SHA256), for test.local and *.wild.test.
pub(crate) fn pki(tag: &str) -> Option<PathBuf> {
    openssl()?;
    let dir = std::env::temp_dir().join(std::format!("sefar-pki-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("ca.ext"),
        "basicConstraints=critical,CA:TRUE\nkeyUsage=critical,keyCertSign,cRLSign\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("leaf.ext"),
        "basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature\nextendedKeyUsage=serverAuth\nsubjectAltName=DNS:test.local,DNS:*.wild.test,IP:127.0.0.1\n",
    )
    .unwrap();
    let d = &dir;
    run(
        d,
        &[
            "req",
            "-x509",
            "-newkey",
            "ec",
            "-pkeyopt",
            "ec_paramgen_curve:P-384",
            "-nodes",
            "-keyout",
            "root.key",
            "-out",
            "root.pem",
            "-days",
            "2",
            "-subj",
            "/CN=Sefar OS Test Root",
            "-sha384",
            "-addext",
            "basicConstraints=critical,CA:TRUE",
            "-addext",
            "keyUsage=critical,keyCertSign",
        ],
    );
    run(
        d,
        &[
            "req",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-keyout",
            "int.key",
            "-out",
            "int.csr",
            "-subj",
            "/CN=Sefar OS Test Intermediate",
        ],
    );
    run(
        d,
        &[
            "x509", "-req", "-in", "int.csr", "-CA", "root.pem", "-CAkey", "root.key", "-out",
            "int.pem", "-days", "2", "-sha384", "-extfile", "ca.ext",
        ],
    );
    run(
        d,
        &[
            "req",
            "-newkey",
            "ec",
            "-pkeyopt",
            "ec_paramgen_curve:P-256",
            "-nodes",
            "-keyout",
            "ec.key",
            "-out",
            "ec.csr",
            "-subj",
            "/CN=test.local",
        ],
    );
    run(
        d,
        &[
            "x509", "-req", "-in", "ec.csr", "-CA", "int.pem", "-CAkey", "int.key", "-out",
            "ec.pem", "-days", "2", "-sha256", "-extfile", "leaf.ext",
        ],
    );
    run(
        d,
        &[
            "req",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-keyout",
            "rsa.key",
            "-out",
            "rsa.csr",
            "-subj",
            "/CN=test.local",
        ],
    );
    run(
        d,
        &[
            "x509",
            "-req",
            "-in",
            "rsa.csr",
            "-CA",
            "int.pem",
            "-CAkey",
            "int.key",
            "-out",
            "rsa.pem",
            "-days",
            "2",
            "-sha256",
            "-sigopt",
            "rsa_padding_mode:pss",
            "-sigopt",
            "rsa_pss_saltlen:32",
            "-extfile",
            "leaf.ext",
        ],
    );
    for f in ["root", "int", "ec", "rsa"] {
        run(
            d,
            &[
                "x509",
                "-in",
                &std::format!("{f}.pem"),
                "-outform",
                "DER",
                "-out",
                &std::format!("{f}.der"),
            ],
        );
    }
    // The chain file s_server sends after its own certificate.
    std::fs::write(dir.join("chain.pem"), read(d, "int.pem")).unwrap();
    Some(dir)
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

pub(crate) fn roots(dir: &Path) -> Roots {
    let mut r = Roots::default();
    assert_eq!(
        r.add_pem(core::str::from_utf8(&read(dir, "root.pem")).unwrap())
            .unwrap(),
        1
    );
    r
}

#[test]
fn generators_on_their_curves() {
    assert!(ecdsa::generator_on_curve(Curve::P256));
    assert!(ecdsa::generator_on_curve(Curve::P384));
}

#[test]
fn chains_from_openssl() {
    let Some(dir) = pki("chain") else { return };
    let roots = roots(&dir);
    let (int, ec, rsa) = (
        read(&dir, "int.der"),
        read(&dir, "ec.der"),
        read(&dir, "rsa.der"),
    );
    let t = now();
    for leaf in [&ec, &rsa] {
        let chain = std::vec![leaf.clone(), int.clone()];
        assert!(
            roots.verify_chain(&chain, "test.local", t).is_ok(),
            "{:?}",
            roots.verify_chain(&chain, "test.local", t)
        );
        assert!(roots.verify_chain(&chain, "TEST.local.", t).is_ok());
        assert!(roots.verify_chain(&chain, "a.wild.test", t).is_ok());
        assert!(roots.verify_chain(&chain, "127.0.0.1", t).is_ok());
        for bad in ["other.local", "wild.test", "a.b.wild.test", "127.0.0.2", ""] {
            assert!(
                roots.verify_chain(&chain, bad, t).is_err(),
                "accepted {bad}"
            );
        }
        // Out of date: before it was made, and long after.
        assert!(
            roots
                .verify_chain(&chain, "test.local", t - 86400 * 400)
                .is_err()
        );
        assert!(
            roots
                .verify_chain(&chain, "test.local", t + 86400 * 400)
                .is_err()
        );
        // Without the intermediate there is no path.
        assert!(
            roots
                .verify_chain(&std::vec![leaf.clone()], "test.local", t)
                .is_err()
        );
        // Any flipped bit in the signed part or the signature breaks it.
        let c = Cert::parse(leaf).unwrap();
        let tbs_at = c.tbs.as_ptr() as usize - leaf.as_ptr() as usize;
        for at in [tbs_at + 20, tbs_at + c.tbs.len() / 2, leaf.len() - 5] {
            let mut bad = leaf.clone();
            bad[at] ^= 1;
            let chain = std::vec![bad, int.clone()];
            assert!(
                roots.verify_chain(&chain, "test.local", t).is_err(),
                "byte {at} flipped"
            );
        }
    }
    // An empty store trusts nothing; a leaf cannot stand in as a root.
    let chain = std::vec![ec.clone(), int.clone()];
    assert!(
        Roots::default()
            .verify_chain(&chain, "test.local", t)
            .is_err()
    );
    let mut wrong = Roots::default();
    wrong.add_der(&rsa).unwrap();
    assert!(wrong.verify_chain(&chain, "test.local", t).is_err());
    // The intermediate is not a server certificate.
    assert!(
        roots
            .verify_chain(&std::vec![int.clone()], "test.local", t)
            .is_err()
    );
    let c = Cert::parse(&ec).unwrap();
    assert!(name_matches(&c, "x.wild.test"));
}

#[test]
fn signatures_from_openssl() {
    let Some(dir) = pki("sig") else { return };
    let msg = b"signed by openssl dgst";
    std::fs::write(dir.join("msg"), msg).unwrap();
    let d = &dir;
    // RSA PKCS#1 and PSS with each hash; ECDSA P-256/P-384.
    for (h, alg) in [
        ("sha256", HashAlg::Sha256),
        ("sha384", HashAlg::Sha384),
        ("sha512", HashAlg::Sha512),
    ] {
        run(
            d,
            &[
                "dgst",
                &std::format!("-{h}"),
                "-sign",
                "rsa.key",
                "-out",
                "s1",
                "msg",
            ],
        );
        run(
            d,
            &[
                "dgst",
                &std::format!("-{h}"),
                "-sign",
                "rsa.key",
                "-sigopt",
                "rsa_padding_mode:pss",
                "-sigopt",
                "rsa_pss_saltlen:digest",
                "-out",
                "s2",
                "msg",
            ],
        );
        let rsa = read(d, "rsa.der");
        let c = Cert::parse(&rsa).unwrap();
        let Some(Key::Rsa(k)) = parse_spki(c.spki) else {
            panic!()
        };
        let (s1, s2) = (read(d, "s1"), read(d, "s2"));
        assert!(k.verify_pkcs1(alg, msg, &s1), "pkcs1 {h}");
        assert!(
            k.verify_pss(alg, msg, &s2, Some(alg.output_len())),
            "pss {h}"
        );
        assert!(k.verify_pss(alg, msg, &s2, None));
        assert!(!k.verify_pkcs1(alg, b"other", &s1));
        assert!(!k.verify_pss(alg, b"other", &s2, None));
        assert!(!k.verify_pss(alg, msg, &s1, None));
        assert!(!k.verify_pkcs1(alg, msg, &s2));
        let mut bad = s1.clone();
        bad[100] ^= 4;
        assert!(!k.verify_pkcs1(alg, msg, &bad));
        // Every key the tests made signs with its own curve.
        for (key, cert, curve) in [
            ("ec.key", "ec.der", Curve::P256),
            ("root.key", "root.der", Curve::P384),
        ] {
            run(
                d,
                &[
                    "dgst",
                    &std::format!("-{h}"),
                    "-sign",
                    key,
                    "-out",
                    "s3",
                    "msg",
                ],
            );
            let cd = read(d, cert);
            let c = Cert::parse(&cd).unwrap();
            let Some(Key::Ec(cv, point)) = parse_spki(c.spki) else {
                panic!()
            };
            assert_eq!(cv, curve);
            let s3 = read(d, "s3");
            assert!(
                ecdsa::verify(curve, point, &alg.digest(msg), &s3),
                "ecdsa {curve:?} {h}"
            );
            assert!(!ecdsa::verify(curve, point, &alg.digest(b"other"), &s3));
        }
    }
    // A too-small RSA key is refused even with a valid signature.
    run(d, &["genrsa", "-out", "small.key", "1024"]);
    run(
        d,
        &[
            "rsa",
            "-in",
            "small.key",
            "-pubout",
            "-outform",
            "DER",
            "-out",
            "small.spki",
        ],
    );
    run(
        d,
        &["dgst", "-sha256", "-sign", "small.key", "-out", "s4", "msg"],
    );
    let spki = read(d, "small.spki");
    let Some(Key::Rsa(k)) = parse_spki(&spki) else {
        panic!()
    };
    assert!(!k.verify_pkcs1(HashAlg::Sha256, msg, &read(d, "s4")));
    let _ = PublicKey { n: &[], e: &[] };
}

/// Every root in the shipped Mozilla list (assets/ca/cacert.pem) reads.
#[test]
fn shipped_roots_all_read() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/ca/cacert.pem");
    let pem = std::fs::read_to_string(path).unwrap();
    let mut r = Roots::default();
    let n = r.add_pem(&pem).unwrap();
    assert_eq!(n, pem.matches("BEGIN CERTIFICATE").count());
    assert!(n > 100, "{n} roots");
    // The test root made by these tests is never in it.
    assert!(!pem.contains("Sefar OS Test"));
}
