// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! display: the display driver and picture, and changing the mode.
//!
//!   display               what /proc/sefar-display says
//!   display mode W H      ask the driver for W x H (root, or the desktop)
//!   display test          verify a small copy from the text console
//!   display accel         inspect the active display and BLT prerequisites
#![no_std]
#![no_main]
extern crate alloc;
use libsefar::{self as os, entry, eprintln, print};
use sefar_gpu::gen7_blt;

entry!(main);

fn inspect_acceleration() {
    let report = os::users::read_file("/proc/sefar-display").unwrap_or_default();
    // The driver's COPY capability and the compositor's kernel engines
    // are independent. Keep the counters visible below long ACPI reports.
    for line in report.lines() {
        if !line.starts_with("acpi-") {
            print!("{}\n", line);
        }
    }
    // What the driver and the kernel said about the card's engine (the log
    // is root's; others get the counters above).
    for line in os::users::read_file("/proc/kmsg")
        .unwrap_or_default()
        .lines()
    {
        if [
            "gpu-manager:",
            "[iommu]",
            "[gfx] no memory",
            "intel-gen",
            "bochsdrv",
        ]
        .iter()
        .any(|p| line.starts_with(p))
        {
            print!("{}\n", line);
        }
    }
    if report.contains("GPU service: registered") {
        print!("Scene: see package completions and hardware mask above\n");
        print!("WebGL renderer: check sefar://gpu in the browser\n");
    } else {
        print!("Scene rendering: software (CPU)\n");
    }
    if let Ok(l) = os::gpu::layout() {
        print!(
            "GPU v2 {}x{} pitch {} available={:#x} active={:#x} (1 scene 2 layer 4 tint 8 page 16 cursor)\n",
            l.width, l.height, l.pitch_bytes, l.available, l.active
        );
    }
    if let Ok(info) = os::gpu::info() {
        let backend = if info.caps & os::gpu::HARDWARE_COPY != 0 {
            "driver reports hardware"
        } else if info.caps & os::gpu::COPY_RECT != 0 {
            "CPU reference"
        } else {
            "unavailable"
        };
        print!(
            "Sefar GPU API v{}: rectangle copy {}\n",
            os::gpu::VERSION,
            backend
        );
    } else {
        print!("Sefar GPU API: no active scanout provider\n");
    }
    let Some((_, vendor, device)) = os::first_display() else {
        print!("No PCI display device detected.\n");
        return;
    };
    print!("PCI display: {:04x}:{:04x}\n", vendor, device);
    if (vendor, device) != (0x8086, 0x0166) {
        return;
    }
    if !report
        .lines()
        .any(|s| s.starts_with("device ") && s.ends_with(" 8086:0166"))
    {
        print!("Gen7 BLT: Intel display driver inactive\n");
        if os::stat("/share/drivers/intel-gen7-gpu.sr").is_ok() {
            print!(
                "Install: app install /share/drivers/intel-gen7-gpu.sr\nThen reboot with the same save disk.\n"
            );
        }
        return;
    }
    let layout = report.lines().find_map(|s| {
        let mut fields = s.strip_prefix("picture ")?.split_whitespace();
        let (w, h) = fields.next()?.split_once('x')?;
        if fields.next()? != "pitch" {
            return None;
        }
        Some((
            w.parse::<u32>().ok()?,
            h.parse::<u32>().ok()?,
            fields.next()?.parse::<u32>().ok()?,
        ))
    });
    // Validate a fill and a one-line scroll on a relative layout, without
    // mapping the card, claiming the driver's BARs or touching live pixels.
    let trial = layout.and_then(|(w, h, pitch)| {
        let size = u64::from(h) * u64::from(pitch);
        let target = gen7_blt::Surface::new(0, w, h, pitch, size)?;
        let full = gen7_blt::Rect { x: 0, y: 0, w, h };
        let fill = target.fill(full, 0)?;
        let scroll = target.copy_from(
            target,
            gen7_blt::Rect {
                y: 1,
                h: h - 1,
                ..full
            },
            0,
            0,
        )?;
        let next = u32::try_from((size + 4095) & !4095).ok()?;
        let back = gen7_blt::Surface::new(next, w, h, pitch, size)?;
        // Two disjoint dirty strips in a simulated back buffer.
        let strips = [
            gen7_blt::Rect { h: 1, ..full },
            gen7_blt::Rect {
                y: h - 1,
                h: 1,
                ..full
            },
        ];
        let ring = next.checked_mul(2)?;
        let mut queue = gen7_blt::Queue::new(ring, ring.checked_add(4096)?)?;
        let mut words = [0; 1024];
        let frame = queue.stage(&mut words, target, back, &strips, 100)?;
        if queue.poll(0, 1) != gen7_blt::Progress::Waiting
            || queue.poll(frame.fence, 2) != gen7_blt::Progress::Idle
        {
            return None;
        }
        Some((size, fill[0], scroll[0], frame))
    });
    if let Some((bytes, fill, copy, dirty)) = trial {
        print!(
            "Gen7 BLT: {} bytes per surface, fill {:#x}, copy {:#x} (dry run only)\n",
            bytes, fill, copy
        );
        print!(
            "Gen7 BLT: two strips, {} bytes, ring tail {}, simulated fence {}, no submission\n",
            dirty.bytes, dirty.tail_bytes, dirty.fence
        );
    } else {
        print!("Gen7 BLT: unsupported or missing scanout layout\n");
    }
}

/// Exercise the live driver only from the text console. With a desktop
/// owner FB_ACQUIRE returns EBUSY before any pixels can be touched.
fn test_copy() -> Result<(), &'static str> {
    let info = os::gpu::info().map_err(|_| "no display driver")?;
    if info.caps & os::gpu::COPY_RECT == 0 {
        return Err("driver has no copy operation");
    }
    let fb = os::fb_acquire().map_err(|_| "screen busy, use Sefar OS Console")?;
    let result = (|| {
        if (fb.width, fb.height, fb.pitch) != (info.width, info.height, info.pitch)
            || fb.width < 18
            || fb.height < 8
            || fb.bpp != 32
            || fb.addr & 3 != 0
            || os::gpu::info().map(|i| i.generation) != Ok(info.generation)
        {
            return Err("display changed or unsupported format");
        }
        let mut saved = [[0u32; 18]; 8];
        let mut expected = [[0u32; 18]; 8];
        let at = |x: usize, y: usize| (fb.addr + fb.pitch * y as u64 + x as u64 * 4) as *mut u32;
        // SAFETY: exclusive mapping, layout checked above. Store 8x8
        // source pixels, one guard column, 8x8 target, one guard column.
        unsafe {
            for y in 0..8 {
                for x in 0..18 {
                    saved[y][x] = at(x, y).read_volatile();
                    let pattern = 0x102030 + ((y * 8 + x) as u32) * 0x010101;
                    let value = if x < 8 { pattern } else { 0x8899aa };
                    at(x, y).write_volatile(value);
                    expected[y][x] = if (9..17).contains(&x) {
                        expected[y][x - 9]
                    } else {
                        value
                    };
                }
            }
            core::arch::x86_64::_mm_mfence();
        }
        let done = os::gpu::copy(
            info.generation,
            os::gpu::CopyRect {
                src: (0, 0),
                dst: (9, 0),
                width: 8,
                height: 8,
            },
        );
        let mut valid = true;
        // SAFETY: same mapping. Restore the sample even after a refused request.
        unsafe {
            core::arch::x86_64::_mm_mfence();
            for y in 0..8 {
                for x in 0..18 {
                    valid &= at(x, y).read_volatile() == expected[y][x];
                    at(x, y).write_volatile(saved[y][x]);
                }
            }
            core::arch::x86_64::_mm_sfence();
        }
        done.map_err(|_| "copy refused")?;
        if !valid {
            return Err("copy or guard mismatch");
        }
        Ok(())
    })();
    os::fb_release().map_err(|_| "could not release screen")?;
    result
}

fn snapshot() {
    print!("Sefar trial {} ms\n", os::uptime_ms());
    if let Some(b) = os::battery() {
        print!(
            "battery {}% AC {:?} charging {}\n",
            b.percent, b.ac, b.charging
        );
    }
    if let Some((_, v, d)) = os::first_display() {
        print!("PCI {:04x}:{:04x}\n", v, d);
    }
    for path in [
        "/proc/sefar-display",
        "/proc/sefar-gpu",
        "/proc/sefar-mem",
        "/proc/sefar-sched",
    ] {
        if let Some(text) = os::users::read_file(path) {
            for line in text.lines() {
                if path == "/proc/sefar-gpu"
                    || [
                        "GPU service:",
                        "GPU done:",
                        "GPU page",
                        "cursor ",
                        "physical used",
                        "decode cache:",
                        "cpu ticks:",
                        "solo shortcuts:",
                        "timer interrupts",
                    ]
                    .iter()
                    .any(|s| line.starts_with(s))
                {
                    print!("{}\n", line);
                }
            }
        } else {
            print!("{} unavailable\n", path);
        }
    }
}

fn main(args: &[&str]) -> i32 {
    match args.get(1..) {
        Some(["test"]) => match test_copy() {
            Ok(()) => {
                print!("GPU v1 copy PASS, 64 pixels and guards verified, sample restored\n");
                0
            }
            Err(reason) => {
                eprintln!("display test: {}", reason);
                1
            }
        },
        Some(["sample"]) => {
            snapshot();
            0
        }
        Some(["accel"]) => {
            inspect_acceleration();
            0
        }
        Some(["mode", w, h]) => {
            let (Ok(w), Ok(h)) = (w.parse::<u32>(), h.parse::<u32>()) else {
                eprintln!("display: mode W H (numbers)");
                return 2;
            };
            match os::gfx_set_mode(w, h) {
                Ok(_) => {
                    print!("display: mode {}x{}\n", w, h);
                    0
                }
                Err(e) => {
                    eprintln!("display: {}x{} failed: {}", w, h, e);
                    1
                }
            }
        }
        Some([]) | None => {
            print!(
                "{}",
                os::users::read_file("/proc/sefar-display").unwrap_or_default()
            );
            0
        }
        _ => {
            eprintln!("usage: display [sample | accel | test | mode W H]");
            2
        }
    }
}
