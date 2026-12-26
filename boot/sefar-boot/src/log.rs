// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The log goes to the first serial port, as the kernel's does.

use core::arch::asm;
use core::fmt::{self, Write};

pub struct Serial;

impl Write for Serial {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for b in s.bytes() {
            if b == b'\n' {
                send(b'\r');
            }
            send(b);
        }
        Ok(())
    }
}

fn send(b: u8) {
    // SAFETY: COM1's line status and data registers; where there is no such
    // port the status reads as ready, and the wait is bounded anyway.
    unsafe {
        for _ in 0..100_000 {
            let status: u8;
            asm!("in al, dx", in("dx") 0x3FDu16, out("al") status, options(nomem, nostack));
            if status & 0x20 != 0 {
                break;
            }
        }
        asm!("out dx, al", in("dx") 0x3F8u16, in("al") b, options(nomem, nostack));
    }
}

#[macro_export]
macro_rules! log {
    ($($t:tt)*) => {{
        use core::fmt::Write;
        let _ = writeln!($crate::log::Serial, "[sefar-boot] {}", format_args!($($t)*));
    }};
}
