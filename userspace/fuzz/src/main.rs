// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Syscall fuzzer: calls (non-blocking) system calls with random arguments,
//! biased towards hostile values (kernel addresses, huge lengths, unmapped
//! pages, wrap-around). The kernel must answer every call with a result or an
//! error, never crash. Runs itself in a sandbox confined to /tmp/fuzz.
//! Usage: fuzz [ITERATIONS] [SEED]
#![no_std]
#![no_main]
use libsefar::{self as os, cap, entry};

entry!(main);

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn arg(&mut self) -> u64 {
        const SPECIAL: [u64; 14] = [
            0,
            1,
            u64::MAX,
            u64::MAX - 7,
            0xffff_8000_0000_0000,
            0xffff_ffff_8000_0000,
            0x0000_7fff_ffff_f000,
            0x0000_8000_0000_0000,
            0x1000,
            0x40_0000,
            4096,
            65536,
            1 << 40,
            0x7fff_ffff_ffff_ffff,
        ];
        match self.next() % 4 {
            0 => SPECIAL[(self.next() % SPECIAL.len() as u64) as usize],
            1 => self.next() % 64,
            // Valid memory: a scratch buffer, never the heap, stack or other
            // live data (random writes there would crash only us, not
            // the kernel, and hide real bugs).
            // Offsets stay in the first quarter: no kernel write (at most
            // 64 KiB per call) can run past the end of the buffer.
            2 => core::ptr::addr_of!(SCRATCH) as u64 + self.next() % (SCRATCH_LEN as u64 / 4),
            _ => self.next(),
        }
    }
}

/// Syscalls that cannot block forever: write(1), open(3), close(4),
/// yield(5), stat(9), readdir(10), getpid(12), sysinfo(13),
/// unlink(14), mkdir(15), ps(16), input_poll(18), mmap_anon(19),
/// fd_ready(20), fb_release(21), dup2(22), socket(23), bind(25),
/// listen(26), netinfo(31), sandbox(32), audit(33), getuid(39),
/// thread_join(43), unknown numbers.
/// pipe(11) is left out on purpose: random writes into a pipe that only the
/// fuzzer itself reads would fill it, and the next write would then wait
/// forever. That is correct pipe behaviour (Unix does the same), not a bug.
const SCRATCH_LEN: usize = 256 * 1024;
static mut SCRATCH: [u8; SCRATCH_LEN] = [0; SCRATCH_LEN];

const CALLS: [u64; 26] = [
    1, 3, 4, 5, 9, 10, 12, 13, 14, 15, 16, 18, 19, 20, 21, 22, 23, 25, 26, 31, 32, 33, 39, 43, 99,
    9999,
];

fn main(args: &[&str]) -> i32 {
    let iterations: u64 = args.get(1).and_then(|a| a.parse().ok()).unwrap_or(20_000);
    let seed: u64 = args.get(2).and_then(|a| a.parse().ok()).unwrap_or(0x5EED);
    // Random close()/dup2() calls may hit fd 1; keep a protected copy.
    const OUT: u64 = 63;
    let _ = os::dup2(1, OUT);
    let _ = os::mkdir("/tmp/fuzz");
    if os::sandbox(cap::FS_WRITE, &["/tmp/fuzz"]).is_err() {
        return 1;
    }
    let mut rng = Rng(seed | 1);
    let (mut ok, mut err) = (0u64, 0u64);
    for _ in 0..iterations {
        let n = CALLS[(rng.next() % CALLS.len() as u64) as usize];
        let mut a = [
            rng.arg(),
            rng.arg(),
            rng.arg(),
            rng.arg(),
            rng.arg(),
            rng.arg(),
        ];
        if n == 1 && a[0] < 3 {
            a[0] = 99; // don't spam the console (fd 0-2)
        }
        if n == 19 {
            a[0] %= 64 * 1024; // bounded anonymous memory
        }
        if n == 33 {
            continue; // audit spam is not interesting
        }
        if (n == 4 && a[0] == OUT) || (n == 22 && a[1] == OUT) {
            continue; // keep the reporting descriptor
        }
        let r = os::raw_syscall(n, a);
        if (-4095..0).contains(&r) {
            err += 1
        } else {
            ok += 1
        }
    }
    libsefar::_print(
        OUT,
        format_args!(
            "fuzz: {} calls survived ({} ok, {} errors), seed {}\n",
            iterations, ok, err, seed
        ),
    );
    0
}
