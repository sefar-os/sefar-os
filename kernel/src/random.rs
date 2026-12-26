// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Kernel random number generator: ChaCha20 (RFC 8439) in "fast key
//! erasure" mode, seeded from the CPU's hardware generator (RDSEED /
//! RDRAND) and timing jitter.
//!
//! Every request generates a block, hands out its tail and immediately
//! replaces the key with the block's first 32 bytes, so a later compromise
//! of the state does not reveal earlier outputs. Hardware entropy is mixed
//! in again periodically.

use crate::sync::SpinLock;
use core::sync::atomic::{AtomicBool, Ordering};

/// The ChaCha20 block function (RFC 8439 section 2.3).
pub fn chacha20_block(key: &[u32; 8], counter: u32, nonce: &[u32; 3]) -> [u32; 16] {
    let mut s = [0u32; 16];
    s[0..4].copy_from_slice(&[0x6170_7865, 0x3320_646e, 0x7962_2d32, 0x6b20_6574]);
    s[4..12].copy_from_slice(key);
    s[12] = counter;
    s[13..16].copy_from_slice(nonce);
    let mut w = s;
    fn qr(w: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
        w[a] = w[a].wrapping_add(w[b]);
        w[d] = (w[d] ^ w[a]).rotate_left(16);
        w[c] = w[c].wrapping_add(w[d]);
        w[b] = (w[b] ^ w[c]).rotate_left(12);
        w[a] = w[a].wrapping_add(w[b]);
        w[d] = (w[d] ^ w[a]).rotate_left(8);
        w[c] = w[c].wrapping_add(w[d]);
        w[b] = (w[b] ^ w[c]).rotate_left(7);
    }
    for _ in 0..10 {
        qr(&mut w, 0, 4, 8, 12);
        qr(&mut w, 1, 5, 9, 13);
        qr(&mut w, 2, 6, 10, 14);
        qr(&mut w, 3, 7, 11, 15);
        qr(&mut w, 0, 5, 10, 15);
        qr(&mut w, 1, 6, 11, 12);
        qr(&mut w, 2, 7, 8, 13);
        qr(&mut w, 3, 4, 9, 14);
    }
    for i in 0..16 {
        w[i] = w[i].wrapping_add(s[i]);
    }
    w
}

struct Rng {
    key: [u32; 8],
    counter: u32,
    requests: u32,
}

static RNG: SpinLock<Rng> = SpinLock::new(Rng {
    key: [0; 8],
    counter: 0,
    requests: 0,
});
static HW: AtomicBool = AtomicBool::new(false);

/// One 64-bit value from RDSEED/RDRAND, if the CPU has them.
fn hw_random() -> Option<u64> {
    if !HW.load(Ordering::Relaxed) {
        return None;
    }
    for _ in 0..10 {
        let (v, ok): (u64, u8);
        // SAFETY: RDRAND only writes the destination register and CF;
        // availability was checked with CPUID in `init`.
        unsafe {
            core::arch::asm!("rdrand {}", "setc {}", out(reg) v, out(reg_byte) ok, options(nomem, nostack))
        };
        if ok == 1 {
            return Some(v);
        }
    }
    None
}

/// Mix 32 bytes of fresh input into the key (key = ChaCha(key ^ input)).
fn mix(r: &mut Rng, input: [u64; 4]) {
    for (i, v) in input.iter().enumerate() {
        r.key[2 * i] ^= *v as u32;
        r.key[2 * i + 1] ^= (*v >> 32) as u32;
    }
    let b = chacha20_block(&r.key, 0, &[0x5EED, 0, 0]);
    r.key.copy_from_slice(&b[..8]);
}

fn gather() -> [u64; 4] {
    let mut out = [0u64; 4];
    for o in out.iter_mut() {
        // Hardware entropy where available; TSC jitter always mixed in.
        let t = crate::time::rdtsc();
        *o = hw_random().unwrap_or(0) ^ t.rotate_left(17) ^ t.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        core::hint::spin_loop();
    }
    out
}

/// Detect RDRAND and seed the generator.
pub fn init() {
    let ecx = core::arch::x86_64::__cpuid(1).ecx;
    HW.store(ecx & (1 << 30) != 0, Ordering::Relaxed);
    let mut r = RNG.lock();
    for _ in 0..4 {
        let g = gather();
        mix(&mut r, g);
    }
    drop(r);
    crate::kprintln!(
        "[random] ChaCha20 generator seeded from {}",
        if HW.load(Ordering::Relaxed) {
            "RDRAND + TSC"
        } else {
            "TSC jitter only (weak: no RDRAND)"
        }
    );
}

#[cfg_attr(not(feature = "ktest"), allow(dead_code))]
pub fn hardware_backed() -> bool {
    HW.load(Ordering::Relaxed)
}

/// Fill `buf` with random bytes.
pub fn fill(buf: &mut [u8]) {
    let mut r = RNG.lock();
    r.requests = r.requests.wrapping_add(1);
    if r.requests % 64 == 0 {
        let g = gather();
        mix(&mut r, g); // periodic reseed
    }
    for chunk in buf.chunks_mut(32) {
        r.counter = r.counter.wrapping_add(1);
        let b = chacha20_block(&r.key, r.counter, &[0, 0, 0]);
        r.key.copy_from_slice(&b[..8]); // fast key erasure
        let bytes: [u8; 32] = core::array::from_fn(|i| (b[8 + i / 4] >> (8 * (i % 4))) as u8);
        chunk.copy_from_slice(&bytes[..chunk.len()]);
    }
}

pub fn u32() -> u32 {
    let mut b = [0u8; 4];
    fill(&mut b);
    u32::from_le_bytes(b)
}

#[cfg_attr(not(feature = "ktest"), allow(dead_code))]
pub fn u64() -> u64 {
    let mut b = [0u8; 8];
    fill(&mut b);
    u64::from_le_bytes(b)
}
