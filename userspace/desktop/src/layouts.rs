// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! What a French keyboard (AZERTY) types. The kernel says which key of a US
//! keyboard was pressed, by the sign it has there; this gives the sign on
//! the same key here. Only `core`, checked on the computer that builds
//! (scripts/test-machine.sh).

// As `libsefar` has them (checked in main.rs).
pub const SHIFT: i32 = 2;
pub const CTRL: i32 = 4;
pub const ALTGR: i32 = 16;
pub const CAPS: i32 = 32;
pub const EXTRA: i32 = 20;
pub const CTRL_BASE: i32 = 100;
pub const CTRL_ONE: i32 = 128;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Out {
    /// The key means what it did.
    Same,
    /// Nothing: an accent that waits for its letter, or an empty place.
    Nothing,
    One(char),
    /// An accent that found no letter, then what was typed.
    Two(char, char),
    /// Ctrl and a letter.
    Code(i32),
}

/// The signs of a US keyboard, without Shift and with it.
const US: (&str, &str) = ("`1234567890-=[]\\;',./", "~!@#$%^&*()_+{}|:\"<>?");

/// A key by its US sign: alone, with Shift, with AltGr. The accents that
/// wait for a letter are `^` and `¨` on the key `[`.
#[rustfmt::skip]
const KEYS: &[(char, char, char, Option<char>)] = &[
    ('`', '²', '²', None),
    ('1', '&', '1', None),
    ('2', 'é', '2', Some('~')),
    ('3', '"', '3', Some('#')),
    ('4', '\'', '4', Some('{')),
    ('5', '(', '5', Some('[')),
    ('6', '-', '6', Some('|')),
    ('7', 'è', '7', Some('`')),
    ('8', '_', '8', Some('\\')),
    ('9', 'ç', '9', Some('^')),
    ('0', 'à', '0', Some('@')),
    ('-', ')', '°', Some(']')),
    ('=', '=', '+', Some('}')),
    ('[', '^', '¨', None),
    (']', '$', '£', Some('¤')),
    (';', 'm', 'M', None),
    ('\'', 'ù', '%', None),
    ('\\', '*', 'µ', None),
    ('m', ',', '?', None),
    (',', ';', '.', None),
    ('.', ':', '/', None),
    ('/', '!', '§', None),
];

/// The letters that change places.
fn moved(c: char) -> char {
    match c {
        'a' => 'q',
        'q' => 'a',
        'w' => 'z',
        'z' => 'w',
        c => c,
    }
}

/// The sign on a key, for the picture of the keyboard.
pub fn sign(us: char) -> char {
    match KEYS.iter().find(|k| k.0 == us) {
        Some(k) => k.1,
        None => moved(us),
    }
}

fn upper(c: char) -> char {
    match c {
        'é' => 'É',
        'è' => 'È',
        'ç' => 'Ç',
        'à' => 'À',
        'ù' => 'Ù',
        c => c.to_ascii_uppercase(),
    }
}

/// `accent` over `c`, for the letters that have it.
fn accented(accent: char, c: char) -> Option<char> {
    let (from, to) = match accent {
        '^' => ("aeiouAEIOU", "âêîôûÂÊÎÔÛ"),
        _ => ("aeiouyAEIOU", "äëïöüÿÄËÏÖÜ"),
    };
    let n = from.chars().position(|x| x == c)?;
    to.chars().nth(n)
}

/// A key of the kernel (its sign, its code, what is held) on this keyboard.
/// `dead`: the accent waiting for a letter.
pub fn french(a: u32, code: i32, held: i32, dead: &mut Option<char>) -> Out {
    if (CTRL_BASE..CTRL_BASE + 26).contains(&code) {
        let c = moved(char::from(b'a' + (code - CTRL_BASE) as u8));
        return if c == 'm' {
            Out::One(',')
        } else {
            Out::Code(CTRL_BASE + (c as i32 - 'a' as i32))
        };
    }
    // Ctrl and the key of 6, where the minus is: smaller, in the browser.
    if code == CTRL_ONE + 5 {
        return Out::One('-');
    }
    let Some(c) = char::from_u32(a).filter(|c| *c >= ' ' && a != 0) else {
        // Backspace takes the accent back; anything else forgets it.
        let had = dead.take().is_some();
        return if had && a == 8 {
            Out::Nothing
        } else {
            Out::Same
        };
    };
    let (ctrl, altgr) = (held & CTRL != 0, held & ALTGR != 0);
    let shifted = US.1.chars().position(|x| x == c);
    let shift = if c.is_ascii_alphabetic() {
        held & SHIFT != 0
    } else {
        shifted.is_some()
    };
    let caps = held & CAPS != 0;
    let us = match shifted {
        Some(n) => US.0.chars().nth(n).unwrap_or(c),
        None => c.to_ascii_lowercase(),
    };
    let out = if code == EXTRA {
        c
    } else if c == ' ' {
        ' '
    } else if altgr {
        let third = KEYS.iter().find(|k| k.0 == us).and_then(|k| k.3);
        match third.or((us == 'e').then_some('€')) {
            Some(c) => c,
            None => return Out::Nothing,
        }
    } else if let Some(k) = KEYS.iter().find(|k| k.0 == us) {
        if ctrl && us == ';' {
            return Out::Code(CTRL_BASE + 12);
        }
        if ctrl && us == '0' {
            return Out::One('0');
        }
        if us == '[' && !ctrl {
            let accent = if shift { k.2 } else { k.1 };
            return match dead.take() {
                Some(d) if d == accent => Out::One(accent),
                Some(d) => {
                    *dead = Some(accent);
                    Out::One(d)
                }
                None => {
                    *dead = Some(accent);
                    Out::Nothing
                }
            };
        }
        match (us == ';', shift, caps) {
            (true, s, c) => {
                if s != c {
                    'M'
                } else {
                    'm'
                }
            }
            (_, true, _) => k.2,
            (_, _, true) if !k.1.is_ascii() => upper(k.1),
            _ => k.1,
        }
    } else {
        let c = moved(us);
        if shift != caps { upper(c) } else { c }
    };
    match dead.take() {
        None => Out::One(out),
        Some(d) if out == ' ' => Out::One(d),
        Some(d) => accented(d, out).map_or(Out::Two(d, out), Out::One),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Type keys: (US sign, held).
    fn typed(keys: &[(char, i32)]) -> String {
        let (mut dead, mut t) = (None, String::new());
        for &(c, held) in keys {
            match french(c as u32, 0, held, &mut dead) {
                Out::One(c) => t.push(c),
                Out::Two(a, b) => t.extend([a, b]),
                Out::Nothing => {}
                o => panic!("{o:?}"),
            }
        }
        t
    }
    fn plain(t: &str) -> String {
        typed(&t.chars().map(|c| (c, 0)).collect::<Vec<_>>())
    }

    #[test]
    fn the_rows_of_an_azerty_keyboard() {
        assert_eq!(plain("`1234567890-="), "²&é\"'(-è_çà)=");
        assert_eq!(plain("qwertyuiop"), "azertyuiop");
        assert_eq!(plain("asdfghjkl;'\\"), "qsdfghjklmù*");
        assert_eq!(plain("zxcvbnm,./"), "wxcvbn,;:!");
        let shift = |t: &str| typed(&t.chars().map(|c| (c, SHIFT)).collect::<Vec<_>>());
        assert_eq!(shift("~!@#$%^&*()_+"), "²1234567890°+");
        assert_eq!(shift("QWERTYUIOP}"), "AZERTYUIOP£");
        assert_eq!(shift("ASDFGHJKL:\"|"), "QSDFGHJKLM%µ");
        assert_eq!(shift("ZXCVBNM<>?"), "WXCVBN?./§");
        let gr = |t: &str| typed(&t.chars().map(|c| (c, ALTGR | 8)).collect::<Vec<_>>());
        assert_eq!(gr("234567890-=e]"), "~#{[|`\\^@]}€¤");
        assert_eq!(gr("q1"), "");
    }

    #[test]
    fn every_sign_a_password_or_a_program_needs_can_be_typed() {
        let mut all = Vec::new();
        for us in (' '..='~').chain([]) {
            let shift = us.is_ascii_uppercase() || US.1.contains(us);
            for gr in [0, ALTGR] {
                let held = if shift { SHIFT } else { gr };
                if let Out::One(c) = french(us as u32, 0, held, &mut None) {
                    all.push(c);
                }
            }
        }
        for (c, code) in [('<', EXTRA), ('>', EXTRA)] {
            if let Out::One(c) = french(c as u32, code, 0, &mut None) {
                all.push(c);
            }
        }
        for c in ' '..='~' {
            assert!(all.contains(&c), "{c}");
        }
    }

    #[test]
    fn caps_lock_and_accents() {
        assert_eq!(typed(&[('Q', CAPS), (';', CAPS), ('2', CAPS)]), "AMÉ");
        assert_eq!(typed(&[('q', CAPS | SHIFT), (':', CAPS | SHIFT)]), "am");
        assert_eq!(plain("[e[i[ [["), "êî^^");
        assert_eq!(typed(&[('{', SHIFT), ('e', 0)]), "ë");
        assert_eq!(plain("[r"), "^r");
        let mut dead = Some('^');
        assert_eq!(french(8, 2, 0, &mut dead), Out::Nothing);
        assert_eq!(dead, None);
        assert_eq!(french(8, 2, 0, &mut dead), Out::Same);
        assert_eq!(french('\n' as u32, 1, 0, &mut dead), Out::Same);
    }

    #[test]
    fn ctrl_goes_by_the_letter_on_the_key() {
        let code = |c: char| CTRL_BASE + c as i32 - 'a' as i32;
        let ctrl = |c: char| french(0, code(c), CTRL, &mut None);
        assert_eq!(ctrl('q'), Out::Code(code('a')));
        assert_eq!(ctrl('w'), Out::Code(code('z')));
        assert_eq!(ctrl('c'), Out::Code(code('c')));
        assert_eq!(ctrl('m'), Out::One(','));
        assert_eq!(french(';' as u32, 0, CTRL, &mut None), Out::Code(code('m')));
        assert_eq!(french(0, CTRL_ONE + 5, CTRL, &mut None), Out::One('-'));
        assert_eq!(french(0, CTRL_ONE, CTRL, &mut None), Out::Same);
        assert_eq!(french('0' as u32, 0, CTRL, &mut None), Out::One('0'));
    }
}
