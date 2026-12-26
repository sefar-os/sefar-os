// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Each person has one random key. It is kept only wrapped (AES-256-GCM)
//! with a key made from their login password, so the disk alone does not
//! give it, nor does the password's hash in /disk/shadow (another salt).
//! Programs get a key of their own made from it, never the key itself.
//!
//! No I/O, no clock and no random numbers here: the desktop gives them
//! (userspace/desktop/src/vault.rs).
#![no_std]

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;
use tls::aead::AesGcm;
use tls::hmac::hmac;
use tls::sha2::Sha256;

pub const KEY: usize = 32;
const TAG: usize = 16;
/// Fewer rounds than this in the file are refused, more too: a damaged
/// file must not hold the login for hours.
pub const ROUNDS: core::ops::RangeInclusive<u32> = 100_000..=10_000_000;

/// A key that is wiped when it is let go.
pub struct Key([u8; KEY]);

impl Key {
    pub fn new(k: [u8; KEY]) -> Key {
        Key(k)
    }

    pub fn bytes(&self) -> &[u8; KEY] {
        &self.0
    }

    /// The key of one program: it tells nothing about this one or about
    /// another program's.
    pub fn for_program(&self, id: &str) -> Key {
        let mut what = Vec::from(&b"sefar program key 1\0"[..]);
        what.extend_from_slice(id.as_bytes());
        let mut k = [0; KEY];
        k.copy_from_slice(&hmac::<Sha256>(&self.0, &what));
        Key(k)
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        for b in &mut self.0 {
            // SAFETY: a byte of our own array; volatile, so that it is not
            // left out as a write nobody reads.
            unsafe { core::ptr::write_volatile(b, 0) };
        }
    }
}

/// One line of the vault: `name:rounds:salt:nonce:sealed`, in hex.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub rounds: u32,
    pub salt: [u8; 16],
    nonce: [u8; 12],
    sealed: [u8; KEY + TAG],
}

/// What the seal also covers: an entry moved to another name, or with
/// other rounds, does not open.
fn about(name: &str, rounds: u32) -> String {
    alloc::format!("sefar vault 1:{name}:{rounds}")
}

impl Entry {
    /// Wrap `key` for `name`. `from_password`: PBKDF2-HMAC-SHA256 of the
    /// password with `salt` and `rounds`. `salt` and `nonce` are new ones.
    pub fn seal(
        name: &str,
        rounds: u32,
        salt: [u8; 16],
        nonce: [u8; 12],
        from_password: &Key,
        key: &Key,
    ) -> Option<Entry> {
        let mut sealed = [0; KEY + TAG];
        let (body, tag) = sealed.split_at_mut(KEY);
        body.copy_from_slice(key.bytes());
        let t = AesGcm::new(from_password.bytes()).ok()?.seal(
            &nonce,
            about(name, rounds).as_bytes(),
            body,
        );
        tag.copy_from_slice(&t);
        Some(Entry {
            name: name.into(),
            rounds,
            salt,
            nonce,
            sealed,
        })
    }

    /// The key, if `from_password` is right.
    pub fn open(&self, from_password: &Key) -> Option<Key> {
        let mut k = Key([0; KEY]);
        let (body, tag) = self.sealed.split_at(KEY);
        k.0.copy_from_slice(body);
        AesGcm::new(from_password.bytes())
            .ok()?
            .open(
                &self.nonce,
                about(&self.name, self.rounds).as_bytes(),
                &mut k.0,
                tag,
            )
            .ok()?;
        Some(k)
    }

    pub fn line(&self) -> String {
        alloc::format!(
            "{}:{}:{}:{}:{}\n",
            self.name,
            self.rounds,
            hex(&self.salt),
            hex(&self.nonce),
            hex(&self.sealed)
        )
    }

    fn parse(line: &str) -> Option<Entry> {
        let mut f = line.trim().split(':');
        let e = Entry {
            name: f.next().filter(|n| !n.is_empty())?.into(),
            rounds: f.next()?.parse().ok().filter(|r| ROUNDS.contains(r))?,
            salt: unhex(f.next()?)?,
            nonce: unhex(f.next()?)?,
            sealed: unhex(f.next()?)?,
        };
        f.next().is_none().then_some(e)
    }
}

/// The entries of the vault's text; lines that are not entries are left out.
pub fn parse(text: &str) -> Vec<Entry> {
    text.lines().filter_map(Entry::parse).collect()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| alloc::format!("{x:02x}")).collect()
}

fn unhex<const N: usize>(s: &str) -> Option<[u8; N]> {
    let s = s.as_bytes();
    if s.len() != N * 2 {
        return None;
    }
    let digit = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let mut out = [0; N];
    for (o, p) in out.iter_mut().zip(s.as_chunks::<2>().0) {
        *o = digit(p[0])? << 4 | digit(p[1])?;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry() -> (Entry, Key) {
        let kek = Key::new([7; KEY]);
        let e = Entry::seal("mimi", 200_000, [1; 16], [2; 12], &kek, &Key::new([9; KEY]));
        (e.unwrap(), kek)
    }

    #[test]
    fn opens_with_the_right_password_only() {
        let (e, kek) = entry();
        assert_eq!(e.open(&kek).unwrap().bytes(), &[9; KEY]);
        assert!(e.open(&Key::new([8; KEY])).is_none());
    }

    #[test]
    fn a_line_goes_there_and_back() {
        let (e, _) = entry();
        assert_eq!(parse(&e.line()), core::slice::from_ref(&e));
        assert!(!e.line().contains(&hex(&[9; KEY])));
    }

    #[test]
    fn a_changed_line_does_not_open() {
        let (e, kek) = entry();
        for changed in [
            e.line().replace("mimi", "sara"),
            e.line().replace("200000", "200001"),
            e.line().replacen(&hex(&[2; 12]), &hex(&[3; 12]), 1),
        ] {
            assert_ne!(changed, e.line());
            assert!(parse(&changed)[0].open(&kek).is_none(), "{changed}");
        }
        let mut bad = e.clone();
        for i in 0..bad.sealed.len() {
            bad.sealed[i] ^= 1;
            assert!(bad.open(&kek).is_none(), "byte {i}");
            bad.sealed[i] ^= 1;
        }
    }

    #[test]
    fn junk_is_left_out() {
        let (e, _) = entry();
        let l = e.line();
        let short = &l[..l.len() - 3];
        let few = l.replace("200000", "1");
        let many = l.replace("200000", "4000000000");
        let text = alloc::format!("\n#\n:::::\n{short}\n{few}{many}{}:x\n{l}", l.trim());
        assert_eq!(parse(&text), [e]);
        assert!(parse("é:200000:é:é:é").is_empty());
    }

    #[test]
    fn programs_have_different_keys() {
        let k = Key::new([9; KEY]);
        let a = k.for_program("org.sefar.browser");
        assert_eq!(a.bytes(), k.for_program("org.sefar.browser").bytes());
        assert_ne!(a.bytes(), k.for_program("org.sefar.other").bytes());
        assert_ne!(a.bytes(), k.bytes());
    }
}
