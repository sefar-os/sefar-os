// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The Arabic keyboard layout, for the desktop and its Wayland server.

/// The Arabic (101) keyboard: what each key of a US keyboard types.
/// Harakat on the shifted letter row are left out (the font does not draw
/// them); those keys type nothing different from English then.
pub fn key(c: char) -> Option<&'static str> {
    Some(match c {
        '`' => "ذ",
        'q' => "ض",
        'w' => "ص",
        'e' => "ث",
        'r' => "ق",
        't' => "ف",
        'y' => "غ",
        'u' => "ع",
        'i' => "ه",
        'o' => "خ",
        'p' => "ح",
        '[' => "ج",
        ']' => "د",
        'a' => "ش",
        's' => "س",
        'd' => "ي",
        'f' => "ب",
        'g' => "ل",
        'h' => "ا",
        'j' => "ت",
        'k' => "ن",
        'l' => "م",
        ';' => "ك",
        '\'' => "ط",
        'z' => "ئ",
        'x' => "ء",
        'c' => "ؤ",
        'v' => "ر",
        'b' => "لا",
        'n' => "ى",
        'm' => "ة",
        ',' => "و",
        '.' => "ز",
        '/' => "ظ",
        'T' => "لإ",
        'Y' => "إ",
        'P' => "؛",
        'G' => "لأ",
        'H' => "أ",
        'J' => "ـ",
        'K' => "،",
        'B' => "لآ",
        'N' => "آ",
        '?' => "؟",
        _ => return None,
    })
}

/// The US key that types `letter` on the Arabic keyboard.
pub fn key_of(letter: char) -> Option<char> {
    let mut text = [0u8; 4];
    let text: &str = letter.encode_utf8(&mut text);
    ('!'..='~').find(|&c| key(c) == Some(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_and_their_keys_agree() {
        for c in '!'..='~' {
            // Two letters from one key (lam-alef) are typed one by one.
            if let Some(t) = key(c)
                && t.chars().count() == 1
            {
                assert_eq!(key_of(t.chars().next().unwrap()), Some(c));
            }
        }
        assert_eq!(key_of('\u{644}'), Some('g'));
        assert_eq!(key_of('x'), None);
    }
}
