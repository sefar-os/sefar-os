// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Host tests: `cargo test` in crates/tls. Known answers are in vectors.rs
//! (generated); these check the rest: round trips and tampering.

use crate::aead::{self, AesGcm, Error};
use alloc::vec::Vec;

/// Used by vectors.rs: encrypting gives `ct` and `tag`, opening gives `pt`
/// back, and any changed byte is refused.
pub fn check_chacha(key: &[u8], nonce: &[u8], aad: &[u8], pt: &[u8], ct: &[u8], tag: &[u8]) {
    let (key, nonce): (&[u8; 32], &[u8; 12]) = (key.try_into().unwrap(), nonce.try_into().unwrap());
    let mut d = pt.to_vec();
    assert_eq!(aead::chacha20_poly1305_seal(key, nonce, aad, &mut d), tag);
    assert_eq!(d, ct);
    aead::chacha20_poly1305_open(key, nonce, aad, &mut d, tag).unwrap();
    assert_eq!(d, pt);
    let mut bad = ct.to_vec();
    if let Some(b) = bad.first_mut() {
        *b ^= 1;
        assert_eq!(
            aead::chacha20_poly1305_open(key, nonce, aad, &mut bad, tag),
            Err(Error::BadTag)
        );
    }
    let mut t = tag.to_vec();
    t[15] ^= 0x80;
    let mut d = ct.to_vec();
    assert_eq!(
        aead::chacha20_poly1305_open(key, nonce, aad, &mut d, &t),
        Err(Error::BadTag)
    );
}

pub fn check_gcm(key: &[u8], nonce: &[u8], aad: &[u8], pt: &[u8], ct: &[u8], tag: &[u8]) {
    let g = AesGcm::new(key).unwrap();
    let nonce: &[u8; 12] = nonce.try_into().unwrap();
    let mut d = pt.to_vec();
    assert_eq!(g.seal(nonce, aad, &mut d), tag);
    assert_eq!(d, ct);
    g.open(nonce, aad, &mut d, tag).unwrap();
    assert_eq!(d, pt);
    let mut a: Vec<u8> = aad.to_vec();
    a.push(0);
    let mut d = ct.to_vec();
    assert_eq!(g.open(nonce, &a, &mut d, tag), Err(Error::BadTag));
}

#[test]
fn aes_key_lengths() {
    assert!(AesGcm::new(&[0; 16]).is_ok());
    assert!(AesGcm::new(&[0; 32]).is_ok());
    assert_eq!(AesGcm::new(&[0; 24]).err(), Some(Error::BadLength));
}

/// The two sides of an exchange agree (any scalar).
#[test]
fn x25519_agreement() {
    use crate::x25519::{public_key, x25519};
    for i in 0..20u8 {
        let a = [i.wrapping_mul(37) ^ 0x55; 32];
        let b = [i.wrapping_mul(91) ^ 0xAA; 32];
        assert_eq!(x25519(&a, &public_key(&b)), x25519(&b, &public_key(&a)));
    }
}

/// ChaCha20-Poly1305 is offered before AES, which here is a table lookup.
#[test]
fn hello_offers_chacha_first() {
    let roots = crate::x509::Roots::default();
    let hello = crate::client::Client::new("example.com", &roots, [7; 64], 0).take_output();
    // Record and message headers, version, random, session id, suites.
    let at = 5 + 4 + 2 + 32 + 1 + 32;
    assert_eq!(hello[at..at + 8], [0, 6, 0x13, 3, 0x13, 1, 0x13, 2]);
}

/// FIPS-197 appendix C, both directions, and a round trip.
#[test]
fn aes_decrypt_fips197() {
    let pt: [u8; 16] = core::array::from_fn(|i| (i as u8) * 0x11);
    for (klen, ct) in [
        (16, "69c4e0d86a7b0430d8cdb78070b4c55a"),
        (32, "8ea2b7ca516745bfeafc49904b496089"),
    ] {
        let key: Vec<u8> = (0..klen as u8).collect();
        let aes = crate::aead::Aes::new(&key).unwrap();
        let mut b = pt;
        aes.encrypt(&mut b);
        assert_eq!(hex_str(&b), ct);
        aes.decrypt(&mut b);
        assert_eq!(b, pt);
    }
    let aes = crate::aead::Aes::new(&[7u8; 16]).unwrap();
    let mut x: [u8; 16] = core::array::from_fn(|i| (i * 37 + 5) as u8);
    let orig = x;
    aes.decrypt(&mut x);
    aes.encrypt(&mut x);
    assert_eq!(x, orig);
}

fn hex_str(b: &[u8]) -> alloc::string::String {
    b.iter().map(|x| alloc::format!("{x:02x}")).collect()
}
