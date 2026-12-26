// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! System time, from the processor's time-stamp counter: what is measured,
//! waited for and shown is one clock. The timer only makes the system look.

use crate::arch::apic::TIMER_HZ;
use core::sync::atomic::{AtomicU64, Ordering};

static TICKS: AtomicU64 = AtomicU64::new(0);

/// Called from the timer interrupt.
pub fn tick() {
    TICKS.fetch_add(1, Ordering::Relaxed); // the clock itself only without a TSC rate
    crate::stalls::clock_tick();
    crate::drivers::usb_hid::tick();
}

/// Microseconds between two ticks.
pub const TICK_US: u64 = 1_000_000 / TIMER_HZ;

/// Whole ticks since boot, whether or not the timer's interrupt came for
/// each of them.
pub fn ticks() -> u64 {
    uptime_us() / TICK_US
}

/// Microseconds since the timer was calibrated, early at boot. Never less
/// than what was told before, should two CPUs' counters differ a little.
pub fn uptime_us() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    match US_PER_CYCLE.load(Ordering::Relaxed) {
        0 => TICKS.load(Ordering::Relaxed) * TICK_US,
        r => {
            let cycles = rdtsc().saturating_sub(CYCLES_AT_BOOT.load(Ordering::Relaxed));
            let now = ((cycles as u128 * r as u128) >> 32) as u64;
            LAST.fetch_max(now, Ordering::Relaxed).max(now)
        }
    }
}

pub fn uptime_ms() -> u64 {
    uptime_us() / 1000
}

/// Block the calling thread for at least `ms` milliseconds.
pub fn sleep_ms(ms: u64) {
    crate::sched::sleep_ticks(ms.div_ceil(1000 / TIMER_HZ));
}

static TSC_PER_US: AtomicU64 = AtomicU64::new(0);
/// Microseconds per cycle, times 2^32; 0 before calibration.
static US_PER_CYCLE: AtomicU64 = AtomicU64::new(0);
static CYCLES_AT_BOOT: AtomicU64 = AtomicU64::new(0);

pub fn rdtsc() -> u64 {
    // SAFETY: RDTSC only reads the time-stamp counter.
    unsafe { core::arch::x86_64::_rdtsc() }
}

/// Record the TSC rate measured during timer calibration.
pub fn set_tsc_rate(cycles: u64, us: u64) {
    TSC_PER_US.store((cycles / us).max(1), Ordering::Relaxed);
    CYCLES_AT_BOOT.store(rdtsc(), Ordering::Relaxed);
    US_PER_CYCLE.store((us << 32) / cycles.max(1), Ordering::Relaxed);
}

/// TSC cycles per microsecond (0 before calibration).
pub fn tsc_per_us() -> u64 {
    TSC_PER_US.load(Ordering::Relaxed)
}

/// Microseconds since boot (TSC based; falls back to ticks).
pub fn now_us() -> u64 {
    match TSC_PER_US.load(Ordering::Relaxed) {
        0 => uptime_ms() * 1000,
        r => rdtsc() / r,
    }
}

// ---------------------------------------------------------------- wall clock

use core::sync::atomic::AtomicI64;

/// Unix time (seconds) when `now_us()` was 0, from the CMOS real-time clock.
/// Unix time at boot, in microseconds.
static BOOT_UNIX: AtomicI64 = AtomicI64::new(0);
/// Local time offset from UTC in seconds (system.cfg `timezone`).
static TZ_OFFSET: AtomicI64 = AtomicI64::new(0);

/// Days since 1970-01-01 for a civil date (proleptic Gregorian).
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// (year, month, day) for days since 1970-01-01.
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + (m <= 2) as i64, m, d)
}

fn cmos(reg: u8) -> u8 {
    use crate::arch::port::{inb, outb};
    // SAFETY: CMOS index/data ports; bit 7 of the index keeps NMIs enabled.
    unsafe {
        outb(0x70, reg & 0x7F);
        inb(0x71)
    }
}

/// Read the CMOS real-time clock (UTC on QEMU and most firmware setups).
pub fn read_rtc() -> i64 {
    let century_reg = crate::acpi::century_register();
    let read = || {
        while cmos(0x0A) & 0x80 != 0 {} // update in progress
        let century = if century_reg != 0 {
            cmos(century_reg)
        } else {
            0
        };
        [
            cmos(0x00),
            cmos(0x02),
            cmos(0x04),
            cmos(0x07),
            cmos(0x08),
            cmos(0x09),
            century,
        ]
    };
    // Read twice until stable (an update can land between the reads).
    let mut v = read();
    loop {
        let w = read();
        if w == v {
            break;
        }
        v = w;
    }
    let b = cmos(0x0B);
    let bcd = |x: u8| {
        if b & 0x04 == 0 {
            (x & 0x0F) + (x >> 4) * 10
        } else {
            x
        }
    };
    let (sec, min) = (bcd(v[0]) as i64, bcd(v[1]) as i64);
    let mut hour = bcd(v[2] & 0x7F) as i64;
    if b & 0x02 == 0 && v[2] & 0x80 != 0 {
        hour = (hour + 12) % 24; // 12-hour clock, PM
    }
    let (day, month) = (bcd(v[3]) as u32, bcd(v[4]) as u32);
    let year = bcd(v[5]) as i64
        + if v[6] != 0 {
            bcd(v[6]) as i64 * 100
        } else {
            2000
        };
    days_from_civil(year, month, day) * 86_400 + hour * 3600 + min * 60 + sec
}

/// Read the RTC once at boot and the time zone from system.cfg.
pub fn init_wall_clock() {
    let unix = read_rtc();
    BOOT_UNIX.store(unix * 1_000_000 - now_us() as i64, Ordering::Relaxed);
    load_zone();
    let (y, m, d) = civil_from_days(unix.div_euclid(86_400));
    let s = unix.rem_euclid(86_400);
    crate::kprintln!(
        "[time] {:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC (from the RTC)",
        y,
        m,
        d,
        s / 3600,
        s / 60 % 60,
        s % 60
    );
}

/// The time zone in system.cfg, now in use.
pub fn load_zone() {
    let zone = crate::config::get("timezone").and_then(|z| parse_tz(&z));
    TZ_OFFSET.store(zone.unwrap_or(0), Ordering::Relaxed);
}

/// "+01:00" / "-05:30" / "+2" -> seconds.
pub fn parse_tz(s: &str) -> Option<i64> {
    let (sign, rest) = match s.as_bytes().first()? {
        b'+' => (1, &s[1..]),
        b'-' => (-1, &s[1..]),
        _ => (1, s),
    };
    let mut parts = rest.split(':');
    let h: i64 = parts.next()?.parse().ok()?;
    let m: i64 = parts.next().map_or(Some(0), |m| m.parse().ok())?;
    (h <= 14 && m < 60).then_some(sign * (h * 3600 + m * 60))
}

/// Set the wall clock to `secs`.`us` (Unix time, UTC), keeping the
/// monotonic clock as it is.
pub fn set_unix(secs: i64, us: u32) {
    let now = now_us() as i64;
    let target = secs * 1_000_000 + us as i64;
    BOOT_UNIX.store(target - now, Ordering::Relaxed);
    let (y, m, d) = civil_from_days(secs.div_euclid(86_400));
    let s = secs.rem_euclid(86_400);
    crate::kprintln!(
        "[time] {:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC (from the network)",
        y,
        m,
        d,
        s / 3600,
        s / 60 % 60,
        s % 60
    );
}

/// Current Unix time: (seconds, microseconds).
pub fn unix_now() -> (i64, u32) {
    let t = BOOT_UNIX.load(Ordering::Relaxed) + now_us() as i64;
    (t.div_euclid(1_000_000), t.rem_euclid(1_000_000) as u32)
}

pub fn tz_offset() -> i64 {
    TZ_OFFSET.load(Ordering::Relaxed)
}

/// Local time as a FAT (DOS) (time, date) pair.
pub fn dos_now() -> (u16, u16) {
    let local = unix_now().0 + tz_offset();
    let (y, m, d) = civil_from_days(local.div_euclid(86_400));
    let s = local.rem_euclid(86_400);
    let time = (((s / 3600) << 11) | ((s / 60 % 60) << 5) | ((s % 60) / 2)) as u16;
    let date = (((y - 1980).clamp(0, 127) as u32) << 9 | m << 5 | d) as u16;
    (time, date)
}
