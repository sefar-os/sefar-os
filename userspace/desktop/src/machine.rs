// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! What Settings needs to change `system.cfg`: its lines, the addresses in
//! it, and what time it is in a city. Only `core` and `alloc`, so that
//! `scripts/test-machine.sh` tests it on the computer that builds.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// The value of `key`, as the kernel reads it.
pub fn get(text: &str, key: &str) -> Option<String> {
    text.lines()
        .map(|l| l.split('#').next().unwrap_or(""))
        .find_map(|l| {
            let mut w = l.split_whitespace();
            (w.next()? == key).then(|| w.collect::<Vec<_>>().join(" "))
        })
        .filter(|v| !v.is_empty())
}

/// `text` with `key` set to `value`. Every other line stays as it is, and
/// so does what is said after a `#` on this one.
pub fn set(text: &str, key: &str, value: &str) -> String {
    let mut done = false;
    let mut out = String::with_capacity(text.len() + 32);
    for line in text.lines() {
        let (said, note) = match line.split_once('#') {
            Some((a, b)) => (a, Some(b)),
            None => (line, None),
        };
        if done || said.split_whitespace().next() != Some(key) {
            out.push_str(line);
        } else {
            done = true;
            out.push_str(&format!("{key:<12} {value}"));
            if let Some(note) = note {
                out.push_str(&format!("  #{note}"));
            }
        }
        out.push('\n');
    }
    if !done {
        out.push_str(&format!("{key:<12} {value}\n"));
    }
    out
}

/// May a computer have this name? (As in a host name: RFC 1123.)
pub fn name_ok(name: &str) -> bool {
    (1..=32).contains(&name.len())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && !name.starts_with('-')
        && !name.ends_with('-')
}

/// "192.168.1.20" as a number.
pub fn address(text: &str) -> Option<u32> {
    let mut parts = text.trim().split('.');
    let mut all = 0;
    for _ in 0..4 {
        let part = parts.next()?;
        if part.is_empty() || part.len() > 3 || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        all = all << 8 | u32::from(part.parse::<u8>().ok()?);
    }
    parts.next().is_none().then_some(all)
}

/// Which of (address, router, names, mask) cannot be right: its place.
pub fn wrong(all: [&str; 4]) -> Option<usize> {
    // The mask first: the others are judged by it.
    let mask = address(all[3]).filter(|m| *m != 0 && m.leading_ones() + m.trailing_zeros() == 32);
    let Some(mask) = mask.filter(|m| m.leading_ones() <= 30) else {
        return Some(3);
    };
    // One computer's: not this one's own (127), not a group's (224 and up),
    // not the first or the last of its network.
    let one = |a: &u32| !matches!(a >> 24, 0 | 127 | 224..);
    let host = |a: &u32| one(a) && a & !mask != 0 && a & !mask != !mask;
    let Some(me) = address(all[0]).filter(host) else {
        return Some(0);
    };
    let router = address(all[1]).filter(host);
    if !router.is_some_and(|r| r & mask == me & mask && r != me) {
        return Some(1);
    }
    if !address(all[2]).is_some_and(|a| one(&a)) {
        return Some(2);
    }
    None
}

/// When the clocks go an hour forward.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Summer {
    Never,
    /// From the last Sunday of March to the last of October, at 01:00 UTC.
    Europe,
    /// From the second Sunday of March to the first of November, at 02:00.
    America,
    /// From the last Friday of April, 00:00, to the end of the last
    /// Thursday of October.
    Egypt,
}

pub struct City {
    pub en: &'static str,
    pub ar: &'static str,
    /// Minutes ahead of UTC in winter.
    pub ahead: i32,
    pub summer: Summer,
}

const fn city(en: &'static str, ar: &'static str, ahead: i32, summer: Summer) -> City {
    City {
        en,
        ar,
        ahead,
        summer,
    }
}

#[rustfmt::skip]
pub const CITIES: [City; 21] = [
    city("Algiers", "الجزائر", 60, Summer::Never),
    city("Tunis", "تونس", 60, Summer::Never),
    city("Tripoli", "طرابلس", 120, Summer::Never),
    city("Cairo", "القاهرة", 120, Summer::Egypt),
    city("Khartoum", "الخرطوم", 120, Summer::Never),
    city("Mecca", "مكة المكرمة", 180, Summer::Never),
    city("Baghdad", "بغداد", 180, Summer::Never),
    city("Amman", "عمّان", 180, Summer::Never),
    city("Dubai", "دبي", 240, Summer::Never),
    city("Istanbul", "إسطنبول", 180, Summer::Never),
    city("Paris", "باريس", 60, Summer::Europe),
    city("Berlin", "برلين", 60, Summer::Europe),
    city("Madrid", "مدريد", 60, Summer::Europe),
    city("London", "لندن", 0, Summer::Europe),
    city("Dakar", "داكار", 0, Summer::Never),
    city("New York", "نيويورك", -300, Summer::America),
    city("Moscow", "موسكو", 180, Summer::Never),
    city("New Delhi", "نيودلهي", 330, Summer::Never),
    city("Beijing", "بكين", 480, Summer::Never),
    city("Tokyo", "طوكيو", 540, Summer::Never),
    city("UTC", "UTC", 0, Summer::Never),
];

/// Days from 1970-01-01 to a date.
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// The last `weekday` (0: Sunday) on or before day `day`.
fn before(day: i64, weekday: i64) -> i64 {
    day - (day + 4 - weekday).rem_euclid(7)
}

impl City {
    /// Minutes ahead of UTC at the Unix time `now`.
    pub fn minutes(&self, now: i64) -> i32 {
        let ahead = i64::from(self.ahead) * 60;
        let mut y = 1970 + now.div_euclid(31_556_952);
        // The estimate can be a day off at the turn of the year.
        if (now + ahead).div_euclid(86_400) >= days(y + 1, 1, 1) {
            y += 1;
        }
        let at = |day: i64, seconds: i64| day * 86_400 + seconds;
        let (from, until) = match self.summer {
            Summer::Never => return self.ahead,
            Summer::Europe => (
                at(before(days(y, 3, 31), 0), 3600),
                at(before(days(y, 10, 31), 0), 3600),
            ),
            Summer::America => (
                at(before(days(y, 3, 14), 0), 7200 - ahead),
                // 02:00 by the summer's clock.
                at(before(days(y, 11, 7), 0), 3600 - ahead),
            ),
            Summer::Egypt => (
                at(before(days(y, 4, 30), 5), -ahead),
                at(before(days(y, 10, 31), 4) + 1, -ahead - 3600),
            ),
        };
        self.ahead + if (from..until).contains(&now) { 60 } else { 0 }
    }
}

/// Minutes ahead of UTC as system.cfg writes them: "+01:00".
pub fn zone(minutes: i32) -> String {
    let sign = if minutes < 0 { '-' } else { '+' };
    let m = minutes.abs();
    format!("{sign}{:02}:{:02}", m / 60, m % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "# a note\nhostname     sefar\ntimezone     +00:00          # from UTC\n\
                        ai.token     secret\nfirewall.udp_in              # none\n";

    #[test]
    fn only_the_line_asked_for_changes() {
        let new = set(FILE, "timezone", "+01:00");
        assert_eq!(get(&new, "timezone").as_deref(), Some("+01:00"));
        assert!(new.contains("# from UTC"));
        let (a, b): (Vec<_>, Vec<_>) = (FILE.lines().collect(), new.lines().collect());
        assert_eq!(a.len(), b.len());
        assert_eq!(a.iter().zip(&b).filter(|(a, b)| a != b).count(), 1);
        // A key that is not there is added; one with no value gets it.
        let new = set(&new, "time.sync", "no");
        assert_eq!(new.lines().count(), a.len() + 1);
        assert_eq!(get(&new, "time.sync").as_deref(), Some("no"));
        assert_eq!(get(&new, "firewall.udp_in"), None);
        let new = set(&new, "firewall.udp_in", "53");
        assert_eq!(get(&new, "firewall.udp_in").as_deref(), Some("53"));
        // `firewall` is not `firewall.udp_in`, and a commented key is none.
        assert_eq!(get(&new, "firewall"), None);
        assert_eq!(get("#timezone +5", "timezone"), None);
        assert_eq!(set("", "a", "b"), "a            b\n");
        // Nothing in place of a value: as if it was not set.
        assert_eq!(
            get(&set(&new, "firewall.udp_in", ""), "firewall.udp_in"),
            None
        );
    }

    #[test]
    fn names() {
        for good in ["sefar", "Samsung-2", "a"] {
            assert!(name_ok(good), "{good}");
        }
        let long = "a".repeat(33);
        for bad in ["", "-a", "a-", "a b", "حاسوب", "a#b", "a.b", &long] {
            assert!(!name_ok(bad), "{bad}");
        }
    }

    #[test]
    fn addresses() {
        assert_eq!(address("192.168.1.20"), Some(0xc0a8_0114));
        for bad in [
            "",
            "1.2.3",
            "1.2.3.4.5",
            "1.2.3.256",
            "1..2.3",
            "a.b.c.d",
            "+1.2.3.4",
        ] {
            assert_eq!(address(bad), None, "{bad}");
        }
        let ok = ["192.168.1.20", "192.168.1.1", "1.1.1.1", "255.255.255.0"];
        assert_eq!(wrong(ok), None);
        for (n, bad) in [
            (3, "255.0.255.0"),
            (3, "0.0.0.0"),
            (3, "255.255.255.255"),
            (0, "192.168.1.0"),
            (0, "192.168.1.255"),
            (0, "127.0.0.1"),
            (0, "192.168.1.1"), // the router's: said at the router
            (1, "192.168.2.1"),
            (2, "0.0.0.0"),
            (2, "names"),
        ] {
            let mut all = ok;
            all[n] = bad;
            let n = if bad == ok[1] { 1 } else { n };
            assert_eq!(wrong(all), Some(n), "{bad}");
        }
    }

    fn at(name: &str, y: i64, m: i64, d: i64, h: i64, min: i64) -> i32 {
        let c = CITIES.iter().find(|c| c.en == name).unwrap();
        c.minutes(days(y, m, d) * 86_400 + h * 3600 + min * 60)
    }

    #[test]
    fn summer_time() {
        // Times in UTC, a minute before each change and at it.
        for (name, winter, from, until) in [
            ("Paris", 60, (3, 29, 1, 0), (10, 25, 1, 0)),
            ("London", 0, (3, 29, 1, 0), (10, 25, 1, 0)),
            ("New York", -300, (3, 8, 7, 0), (11, 1, 6, 0)),
            ("Cairo", 120, (4, 23, 22, 0), (10, 29, 21, 0)),
        ] {
            for ((m, d, h, min), new, old) in
                [(from, winter + 60, winter), (until, winter, winter + 60)]
            {
                assert_eq!(at(name, 2026, m, d, h, min), new, "{name} {m}");
                assert_eq!(at(name, 2026, m, d, h, min - 1), old, "{name} before {m}");
            }
        }
        // 2027, where the days fall elsewhere.
        assert_eq!(at("Paris", 2027, 3, 28, 0, 59), 60);
        assert_eq!(at("Paris", 2027, 3, 28, 1, 0), 120);
        assert_eq!(at("New York", 2027, 11, 7, 5, 59), -240);
        assert_eq!(at("New York", 2027, 11, 7, 6, 0), -300);
        // None in Algiers, and at the turn of the year nothing is odd.
        for y in 2026..2060 {
            for (m, d, h) in [(1, 1, 0), (12, 31, 23)] {
                for c in &CITIES {
                    assert_eq!(at(c.en, y, m, d, h, 0), c.ahead, "{} {y}", c.en);
                }
            }
            assert_eq!(at("Algiers", y, 7, 1, 12, 0), 60);
            assert_eq!(at("Paris", y, 7, 1, 12, 0), 120);
        }
    }

    #[test]
    fn as_written() {
        assert_eq!(zone(60), "+01:00");
        assert_eq!(zone(-300), "-05:00");
        assert_eq!(zone(330), "+05:30");
        assert_eq!(zone(0), "+00:00");
    }
}
