// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! TLS 1.3 for Sefar OS, written from scratch (ADR 0031): the cryptography
//! first (this part), then the handshake and records, then certificates.
//!
//! no_std + alloc, tested on the host (`cargo test`) against known answers
//! from independent implementations (scripts/make-tls-vectors.py).

#![no_std]
extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod aead;
pub mod bignum;
pub mod client;
pub mod der;
pub mod ecdsa;
pub mod ed25519;
pub mod hmac;
pub mod rsa;
pub mod sha2;
pub mod x25519;
pub mod x509;

#[cfg(test)]
mod interop;
#[cfg(test)]
mod pki_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod vectors;
