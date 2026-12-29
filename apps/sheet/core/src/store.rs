// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Everything written in the book, kept once: texts, formulas and looks are
//! known by a number. Many small pieces of memory are slow to give back
//! (`libsefar`'s heap keeps them in one list), so all texts share one.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

/// Finds what is stored by its hash: open addressing, numbers from 1.
#[derive(Default)]
pub struct Index {
    slots: Vec<u32>,
    used: usize,
}

impl Index {
    /// The number for `hash` that `same` accepts.
    pub fn find(&self, hash: u64, mut same: impl FnMut(u32) -> bool) -> Option<u32> {
        let mask = self.slots.len().wrapping_sub(1);
        if self.slots.is_empty() {
            return None;
        }
        let mut i = hash as usize & mask;
        while self.slots[i] != 0 {
            if same(self.slots[i]) {
                return Some(self.slots[i]);
            }
            i = (i + 1) & mask;
        }
        None
    }

    /// Add `id`; `hash_of` gives the hash of any number, for growing.
    pub fn add(&mut self, id: u32, hash_of: impl Fn(u32) -> u64) {
        if (self.used + 1) * 4 > self.slots.len() * 3 {
            let old = core::mem::take(&mut self.slots);
            self.slots = vec![0; (old.len() * 2).max(64)];
            for id in old.into_iter().filter(|id| *id != 0) {
                self.put(id, hash_of(id));
            }
        }
        self.put(id, hash_of(id));
        self.used += 1;
    }

    fn put(&mut self, id: u32, hash: u64) {
        let mask = self.slots.len() - 1;
        let mut i = hash as usize & mask;
        while self.slots[i] != 0 {
            i = (i + 1) & mask;
        }
        self.slots[i] = id;
    }

    pub fn clear(&mut self) {
        self.slots.clear();
        self.used = 0;
    }
}

pub fn hash(bytes: &[u8]) -> u64 {
    // Eight bytes at a time, then mixed.
    let mut h = 0x9e37_79b9_7f4a_7c15u64 ^ bytes.len() as u64;
    for c in bytes.chunks(8) {
        let mut b = [0; 8];
        b[..c.len()].copy_from_slice(c);
        h = mix(h, u64::from_le_bytes(b));
    }
    h ^ h >> 32
}

pub fn mix(h: u64, v: u64) -> u64 {
    let h = (h ^ v).wrapping_mul(0xff51_afd7_ed55_8ccd);
    h ^ h >> 29
}

#[derive(Clone, Copy, Default)]
struct Entry {
    from: u32,
    len: u32,
    hash: u64,
    /// Another text with the same letters is not this one.
    apart: bool,
}

/// The texts of the book. Number 0 is the empty text.
pub struct Texts {
    bytes: String,
    all: Vec<Entry>,
    free: Vec<u32>,
    index: Index,
    /// The size at which it is worth looking for texts nothing uses.
    full: usize,
}

const FULL: usize = 1 << 20;

impl Default for Texts {
    fn default() -> Texts {
        Texts {
            bytes: String::new(),
            all: vec![Entry::default()],
            free: Vec::new(),
            index: Index::default(),
            full: FULL,
        }
    }
}

impl Texts {
    pub fn get(&self, id: u32) -> &str {
        let e = self.all[id as usize];
        &self.bytes[e.from as usize..(e.from + e.len) as usize]
    }

    /// The number of `s`, new if it was not there.
    pub fn add(&mut self, s: &str) -> u32 {
        if s.is_empty() || self.bytes.len() + s.len() > u32::MAX as usize {
            return 0;
        }
        let h = hash(s.as_bytes());
        let same = |id| self.all[id as usize].hash == h && self.get(id) == s;
        if let Some(id) = self.index.find(h, same) {
            return id;
        }
        let e = Entry {
            from: self.bytes.len() as u32,
            len: s.len() as u32,
            hash: h,
            apart: false,
        };
        let id = self.put(s, e);
        let all = &self.all;
        self.index.add(id, |id| all[id as usize].hash);
        id
    }

    fn put(&mut self, s: &str, e: Entry) -> u32 {
        self.bytes.push_str(s);
        let id = self.free.pop().unwrap_or_else(|| {
            self.all.push(e);
            self.all.len() as u32 - 1
        });
        self.all[id as usize] = e;
        id
    }

    /// A number for `s` alone: there is more to it than its letters.
    pub fn add_apart(&mut self, s: &str) -> u32 {
        if s.is_empty() || self.bytes.len() + s.len() > u32::MAX as usize {
            return 0;
        }
        let e = Entry {
            from: self.bytes.len() as u32,
            len: s.len() as u32,
            hash: 0,
            apart: true,
        };
        self.put(s, e)
    }

    pub fn is_full(&self) -> bool {
        self.bytes.len() > self.full
    }

    pub fn count(&self) -> usize {
        self.all.len()
    }

    /// Forget the texts that `used` does not name. The others keep their
    /// numbers.
    pub fn keep(&mut self, used: &[bool]) {
        let mut bytes = String::new();
        self.free.clear();
        self.index.clear();
        for id in 1..self.all.len() {
            let e = self.all[id];
            let here = &self.bytes[e.from as usize..(e.from + e.len) as usize];
            self.all[id] = if used[id] {
                let from = bytes.len() as u32;
                bytes.push_str(here);
                Entry { from, ..e }
            } else {
                self.free.push(id as u32);
                Entry::default()
            };
        }
        self.bytes = bytes;
        let all = &self.all;
        for id in (1..all.len()).filter(|id| used[*id] && !all[*id].apart) {
            self.index.add(id as u32, |id| all[id as usize].hash);
        }
        self.full = (self.bytes.len() * 2).max(FULL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_kept_once_and_keeps_its_number() {
        let mut t = Texts::default();
        let ids: Vec<u32> = (0..5000).map(|i| t.add(&format!("بند {i}"))).collect();
        for (i, id) in ids.iter().enumerate() {
            assert_eq!(t.get(*id), format!("بند {i}"));
            assert_eq!(t.add(&format!("بند {i}")), *id);
        }
        assert_eq!((t.add(""), t.get(0)), (0, ""));
        let mut used = vec![false; t.count()];
        for id in ids.iter().step_by(3) {
            used[*id as usize] = true;
        }
        t.keep(&used);
        for (i, id) in ids.iter().enumerate().step_by(3) {
            assert_eq!(t.get(*id), format!("بند {i}"));
            assert_eq!(t.add(&format!("بند {i}")), *id);
        }
        let new = t.add("new");
        assert!(ids.contains(&new) && t.get(new) == "new");
    }
}
