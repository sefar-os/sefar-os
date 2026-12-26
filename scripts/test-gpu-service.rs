// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Software-only service for QEMU std VGA. Inject exactly one invalid
//! readback. The lab runner checks that presentation continues after it.
#![no_std]
#![no_main]
extern crate alloc;
use libsefar::{
    self as os, entry, eprintln,
    gpu::driver::{
        self,
        provider::{self, Job},
    },
};
entry!(main);

fn main(_: &[&str]) -> i32 {
    let Some((bdf, 0x1234, 0x1111)) = os::first_display() else {
        return 1;
    };
    if os::gfx_claim(bdf).is_err() {
        return 1;
    }
    let (Ok((fb, bytes)), Ok((regs, size))) = (os::gfx_map_bar(0, true), os::gfx_map_bar(2, false))
    else {
        return 1;
    };
    if size < 0x510 {
        return 1;
    }
    // SAFETY: checked DISPI registers 1,2,6 in BAR2.
    let get = |i: u64| unsafe { ((regs + 0x500 + 2 * i) as *const u16).read_volatile() as u64 };
    let (w, h) = (get(1), get(2));
    let pitch = get(6).max(w) * 4;
    if pitch * h > bytes || w == 0 || h == 0 {
        return 1;
    }
    // At 1280x800 these offers cumulatively exceed the 64 MiB budget.
    // Successful final registration requires actual release of retired banks.
    for _ in 0..9 {
        let Ok(old) = os::gfx_set_scanout(0, 0, w as u32, h as u32, pitch) else {
            return 1;
        };
        if os::gpu::register(old, 0).is_err() {
            return 1;
        }
        let Ok(previous) = driver::register_provider(old, provider::ALL, 0) else {
            eprintln!("fixture: ERROR retired bank leak");
            return 1;
        };
        drop(previous);
    }
    eprintln!("fixture: retired nine generations");
    let Ok(g) = os::gfx_set_scanout(0, 0, w as u32, h as u32, pitch) else {
        return 1;
    };
    // SAFETY: BAR0 is the std VGA framebuffer, checked above.
    let mut linear = unsafe { driver::Linear::new(fb, bytes) };
    linear.register(g, w, h, pitch);
    let register = |generation| driver::register_provider(generation, provider::ALL, 0);
    if register(g + 1).is_ok() {
        return 1;
    }
    let Ok(banks) = register(g) else {
        eprintln!("fixture: registration failed");
        return 1;
    };
    if register(g).is_ok() || [banks.scene(), banks.layer(), banks.tile()].contains(&0) {
        return 1;
    }
    eprintln!("fixture: stale and duplicate registration rejected");
    let (mut prev, mut reply, mut seen, mut fills) = (0, 0, 0, 0);
    while let Ok([id, op, a, b]) = os::gfx_next(prev, reply) {
        prev = id;
        reply = 1;
        if op == os::gpu::DRIVER_COPY {
            reply = linear.copy(a, b);
            continue;
        }
        let Some(job) = Job::decode(op, a, b, w, h) else {
            continue;
        };
        let bit = provider::feature(op).unwrap();
        if seen & bit == 0 {
            eprintln!("fixture: received {bit}");
            seen |= bit;
        }
        let at = |base, x: u32, y: u32, pitch: u64| {
            (base + u64::from(y) * pitch + u64::from(x) * 4) as *mut u32
        };
        // SAFETY: checked rectangles are within the spec's disjoint banks
        // and the bounded framebuffer. The client waits until our reply.
        unsafe {
            match job {
                Job::Present { x, y, w: dw, h: dh } => {
                    for dy in y..y + dh {
                        core::ptr::copy_nonoverlapping(
                            at(banks.scene(), x, dy, w * 4),
                            at(fb, x, dy, pitch),
                            dw as usize,
                        );
                    }
                    core::arch::x86_64::_mm_sfence();
                    if fills == 3 {
                        eprintln!("fixture: presentation survived bad page");
                        fills = 4;
                    }
                }
                Job::Compose(r) => {
                    for dy in 0..r.height {
                        let src = at(banks.layer(), r.src.0.into(), (r.src.1 + dy).into(), w * 4);
                        let dst = at(banks.scene(), r.dst.0.into(), (r.dst.1 + dy).into(), w * 4);
                        core::ptr::copy_nonoverlapping(src, dst, r.width as usize);
                    }
                }
                Job::Blend {
                    rect: [x, y, dw, dh],
                    color,
                } => {
                    let alpha = color >> 24;
                    for dy in y..y + dh {
                        for dx in x..x + dw {
                            let ptr = at(banks.scene(), dx, dy, w * 4);
                            let old = ptr.read();
                            let mix = |shift: u32| {
                                ((((color >> shift) & 255) * alpha
                                    + ((old >> shift) & 255) * (255 - alpha)
                                    + 127)
                                    / 255)
                                    << shift
                            };
                            ptr.write(0xff000000 | mix(16) | mix(8) | mix(0));
                        }
                    }
                }
                Job::Fill {
                    w: dw,
                    h: dh,
                    color,
                } => {
                    fills += 1;
                    if fills > 3 {
                        eprintln!("fixture: ERROR page still enabled");
                        return 1;
                    }
                    for dy in 0..dh {
                        for dx in 0..dw {
                            at(banks.tile(), dx, dy, provider::TILE_PITCH).write(color);
                        }
                    }
                    if fills == 3 {
                        at(banks.tile(), dw - 1, dh - 1, provider::TILE_PITCH).write(!color);
                        eprintln!("fixture: invalid last pixel");
                    }
                }
            }
        }
        reply = 0;
    }
    1
}
