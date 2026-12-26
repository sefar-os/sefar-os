// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! A strict DER reader (only what X.509 needs).

/// A cursor over DER-encoded bytes. Every read returns None on malformed
/// input (bad lengths, non-minimal lengths, overruns).
#[derive(Clone)]
pub struct Der<'a> {
    data: &'a [u8],
}

pub const SEQUENCE: u8 = 0x30;
pub const SET: u8 = 0x31;
pub const INTEGER: u8 = 0x02;
pub const BIT_STRING: u8 = 0x03;
pub const OCTET_STRING: u8 = 0x04;
pub const NULL: u8 = 0x05;
pub const OID: u8 = 0x06;
pub const BOOLEAN: u8 = 0x01;
pub const UTC_TIME: u8 = 0x17;
pub const GENERALIZED_TIME: u8 = 0x18;

impl<'a> Der<'a> {
    pub fn new(data: &'a [u8]) -> Der<'a> {
        Der { data }
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    pub fn end(&self) -> Option<()> {
        if self.data.is_empty() { Some(()) } else { None }
    }

    pub fn peek_tag(&self) -> Option<u8> {
        self.data.first().copied()
    }

    /// The next element: (tag, contents, the whole encoding).
    pub fn any(&mut self) -> Option<(u8, &'a [u8], &'a [u8])> {
        let d = self.data;
        let tag = *d.first()?;
        if tag & 0x1f == 0x1f {
            return None; // multi-byte tags: not used in X.509
        }
        let l0 = *d.get(1)? as usize;
        let (len, hdr) = if l0 < 0x80 {
            (l0, 2)
        } else {
            let n = l0 & 0x7f;
            if n == 0 || n > 4 {
                return None;
            }
            let bytes = d.get(2..2 + n)?;
            if bytes[0] == 0 {
                return None;
            }
            let len = bytes.iter().fold(0usize, |a, &b| a << 8 | b as usize);
            if len < 0x80 {
                return None;
            }
            (len, 2 + n)
        };
        let end = hdr.checked_add(len)?;
        let all = d.get(..end)?;
        self.data = &d[end..];
        Some((tag, &all[hdr..], all))
    }

    /// The next element, which must have `tag`; its contents.
    pub fn expect(&mut self, tag: u8) -> Option<&'a [u8]> {
        let (t, c, _) = self.any()?;
        if t == tag { Some(c) } else { None }
    }

    /// The next element if it has `tag`.
    pub fn optional(&mut self, tag: u8) -> Option<Option<&'a [u8]>> {
        if self.peek_tag() == Some(tag) {
            Some(Some(self.expect(tag)?))
        } else {
            Some(None)
        }
    }

    pub fn seq(&mut self) -> Option<Der<'a>> {
        Some(Der::new(self.expect(SEQUENCE)?))
    }

    /// A non-negative INTEGER, without its leading zero byte.
    pub fn uint(&mut self) -> Option<&'a [u8]> {
        let c = self.expect(INTEGER)?;
        match c {
            [] => None,
            [0] => Some(c),
            [0, b, ..] if *b & 0x80 == 0 => None, // not minimal
            [0, rest @ ..] => Some(rest),
            [b, ..] if *b & 0x80 != 0 => None, // negative
            _ => Some(c),
        }
    }

    pub fn oid(&mut self) -> Option<&'a [u8]> {
        self.expect(OID)
    }

    /// A BIT STRING with no unused bits; its bytes.
    pub fn bits(&mut self) -> Option<&'a [u8]> {
        let c = self.expect(BIT_STRING)?;
        if c.first()? != &0 {
            return None;
        }
        Some(&c[1..])
    }

    pub fn boolean(&mut self) -> Option<bool> {
        match self.expect(BOOLEAN)? {
            [0] => Some(false),
            [0xff] => Some(true),
            _ => None,
        }
    }
}
