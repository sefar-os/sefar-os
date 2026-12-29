// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! XML, read piece by piece without a tree, and written. Nothing outside the
//! file is ever fetched, and no entities are made: a file with a DOCTYPE is
//! refused.

use alloc::borrow::Cow;
use alloc::string::String;
use core::fmt::Write;

/// The file is not XML as it should be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bad;

#[derive(Clone)]
pub struct Xml<'a> {
    s: &'a str,
    at: usize,
    /// Elements open now, and how many.
    open: [&'a str; DEEPEST],
    deep: usize,
    /// Where the last piece starts.
    from: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct Tag<'a> {
    /// Without what stands before a colon.
    pub name: &'a str,
    /// With it.
    pub full: &'a str,
    attrs: &'a str,
    /// It has nothing in it, and no end follows.
    pub empty: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum Event<'a> {
    Start(Tag<'a>),
    End(&'a str),
    /// As written: see `plain`.
    Text(&'a str),
    /// Text in which nothing is written otherwise.
    Exact(&'a str),
}

const DEEPEST: usize = 64;
/// The most values one element may have.
const ATTRS: usize = 96;

fn local(name: &str) -> &str {
    name.rsplit_once(':').map_or(name, |n| n.1)
}

/// An element's start, `s` being what follows its `<`, and where it ends.
/// All is as XML has it, since pieces are written again as they were read.
fn start(s: &str) -> Option<(Tag<'_>, usize)> {
    let b = s.as_bytes();
    let past =
        |from: usize, f: fn(&u8) -> bool| Some(from + b.get(from..)?.iter().position(|c| !f(c))?);
    let space = |from: usize| past(from, u8::is_ascii_whitespace);
    let word = |from: usize| {
        past(from, |c| {
            c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.' | b':' | 0x80..)
        })
        .filter(|to| *to > from)
    };
    let end = word(0)?;
    let mut at = end;
    let mut names: [&str; ATTRS] = [""; ATTRS];
    for n in 0.. {
        let next = space(at)?;
        let empty = b[next] == b'/';
        if empty || b[next] == b'>' {
            let to = next + usize::from(empty);
            let t = Tag {
                name: local(&s[..end]),
                full: &s[..end],
                attrs: &s[end..at],
                empty,
            };
            return (b.get(to) == Some(&b'>')).then_some((t, to + 1));
        }
        let to = word(next).filter(|_| next > at)?;
        let name = &s[next..to];
        if names[..n].contains(&name) {
            return None;
        }
        *names.get_mut(n)? = name;
        let quote = space(to)
            .filter(|i| b[*i] == b'=')
            .and_then(|i| space(i + 1))?;
        let q = Some(b[quote]).filter(|q| matches!(q, b'"' | b'\''))?;
        let len = s[quote + 1..].find(q as char)?;
        at = quote + 1 + len + 1;
        if s[quote..at].contains('<') {
            return None;
        }
    }
    None
}

impl<'a> Xml<'a> {
    pub fn new(s: &'a str) -> Xml<'a> {
        Xml {
            s,
            at: 0,
            open: [""; DEEPEST],
            deep: 0,
            from: 0,
        }
    }

    /// The next piece; none at the end.
    #[allow(clippy::should_implement_trait)] // it says when the text is no XML
    pub fn next(&mut self) -> Result<Option<Event<'a>>, Bad> {
        loop {
            let rest = &self.s[self.at..];
            self.from = self.at;
            let Some(open) = rest.find('<') else {
                return if self.deep == 0 { Ok(None) } else { Err(Bad) };
            };
            if open > 0 {
                self.at += open;
                if self.deep == 0 {
                    continue;
                }
                return Ok(Some(Event::Text(&rest[..open])));
            }
            let mut to = |end: &str| {
                let n = rest.find(end).ok_or(Bad)?;
                self.at += n + end.len();
                Ok::<_, Bad>(&rest[..n])
            };
            if rest.starts_with("<?") {
                to("?>")?;
            } else if rest.starts_with("<!--") {
                to("-->")?;
            } else if rest.starts_with("<![CDATA[") {
                return Ok(Some(Event::Exact(&to("]]>")?[9..])));
            } else if rest.starts_with("<!") {
                return Err(Bad);
            } else if rest.starts_with("</") {
                let name = to(">")?[2..].trim_end();
                self.deep = self.deep.checked_sub(1).ok_or(Bad)?;
                if self.open[self.deep] != name {
                    return Err(Bad);
                }
                return Ok(Some(Event::End(local(name))));
            } else {
                let (t, n) = start(&rest[1..]).ok_or(Bad)?;
                self.at += 1 + n;
                if !t.empty {
                    *self.open.get_mut(self.deep).ok_or(Bad)? = t.full;
                    self.deep += 1;
                }
                return Ok(Some(Event::Start(t)));
            }
        }
    }

    /// The last piece as it is written.
    pub fn last(&self) -> &'a str {
        &self.s[self.from..self.at]
    }

    /// Where the last piece starts and ends.
    pub fn place(&self) -> core::ops::Range<usize> {
        self.from..self.at
    }

    /// All of `t`, whose start was just read, as it is written.
    pub fn whole(&mut self, t: &Tag) -> Result<&'a str, Bad> {
        let from = self.from;
        self.skip(t)?;
        Ok(&self.s[from..self.at])
    }

    /// Go past everything in `t`, whose start was just read.
    pub fn skip(&mut self, t: &Tag) -> Result<(), Bad> {
        self.inside(t, |_, _| Ok(()))
    }

    /// Every element in `t`, however deep, for `f` to look at.
    pub fn inside(
        &mut self,
        t: &Tag,
        mut f: impl FnMut(&mut Xml<'a>, Tag<'a>) -> Result<(), Bad>,
    ) -> Result<(), Bad> {
        if t.empty {
            return Ok(());
        }
        let end = self.deep - 1;
        while self.deep > end {
            if let Event::Start(t) = self.next()?.ok_or(Bad)? {
                f(self, t)?;
            }
        }
        Ok(())
    }

    /// The text in `t`, whose start was just read, without its elements'.
    pub fn text(&mut self, t: &Tag) -> Result<Cow<'a, str>, Bad> {
        let mut out = Cow::Borrowed("");
        if t.empty {
            return Ok(out);
        }
        let end = self.deep;
        loop {
            let new = match self.next()?.ok_or(Bad)? {
                Event::Text(t) if self.deep == end => plain(t),
                Event::Exact(t) if self.deep == end => Cow::Borrowed(t),
                Event::End(_) if self.deep < end => return Ok(out),
                _ => continue,
            };
            if out.is_empty() {
                out = new;
            } else {
                out.to_mut().push_str(&new);
            }
        }
    }
}

impl<'a> Tag<'a> {
    pub fn each(&self) -> impl Iterator<Item = (&'a str, &'a str)> {
        let mut rest = self.attrs;
        core::iter::from_fn(move || {
            let (name, after) = rest.split_once('=')?;
            let after = after.trim_start();
            let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            let (value, more) = after[1..].split_once(quote)?;
            rest = more;
            Some((name.trim(), value))
        })
    }

    /// The value of `name`.
    pub fn get(&self, name: &str) -> Option<Cow<'a, str>> {
        self.each().find(|a| a.0 == name).map(|a| plain(a.1))
    }

    /// A value that has nothing written otherwise: a number, a cell's name.
    pub fn raw(&self, name: &str) -> Option<&'a str> {
        self.each().find(|a| a.0 == name).map(|a| a.1)
    }

    pub fn number(&self, name: &str) -> Option<f64> {
        self.raw(name)?
            .trim()
            .parse()
            .ok()
            .filter(|v: &f64| v.is_finite())
    }

    pub fn int(&self, name: &str) -> Option<u32> {
        self.raw(name)?.trim().parse().ok()
    }

    /// Whether it is so: `1` or `true`.
    pub fn is(&self, name: &str) -> bool {
        self.raw(name).is_some_and(yes)
    }

    /// `r:id`, whatever stands for the `r`.
    pub fn relation(&self) -> Option<&'a str> {
        self.each().find(|a| a.0.ends_with(":id")).map(|a| a.1)
    }
}

pub fn yes(s: &str) -> bool {
    matches!(s.trim(), "1" | "true" | "on")
}

/// `&amp;` and its like as the letters they mean.
pub fn plain(s: &str) -> Cow<'_, str> {
    if !s.contains(['&', '\r']) {
        return Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find(['&', '\r']) {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        if let Some(r) = rest.strip_prefix('\r') {
            // Lines end with a line feed alone.
            if !r.starts_with('\n') {
                out.push('\n');
            }
            rest = r;
            continue;
        }
        let end = rest.find(';').filter(|e| *e < 12);
        let c = end.and_then(|e| match &rest[1..e] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            n => {
                let n = n.strip_prefix('#')?;
                let v = match n.strip_prefix('x') {
                    Some(h) => u32::from_str_radix(h, 16),
                    None => n.parse(),
                };
                char::from_u32(v.ok()?)
            }
        });
        match (c, end) {
            (Some(c), Some(e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// Write text so that it is read as it is.
pub fn put(out: &mut String, s: &str) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' => out.push('\n'),
            '\t' => out.push('\t'),
            // Not letters XML can have.
            '\0'..'\u{20}' | '\u{fffe}' | '\u{ffff}' => {
                let _ = write!(out, "_x{:04X}_", c as u32);
            }
            c => out.push(c),
        }
    }
}

/// The text of a file: UTF-8, or the UTF-16 some programs write.
pub fn decode(d: Vec<u8>) -> Result<String, Bad> {
    let wide = |f: fn([u8; 2]) -> u16| {
        let v: Vec<u16> = d[2..].as_chunks().0.iter().map(|b| f(*b)).collect();
        String::from_utf16(&v).map_err(|_| Bad)
    };
    match d.get(..2) {
        Some([0xff, 0xfe]) => wide(u16::from_le_bytes),
        Some([0xfe, 0xff]) => wide(u16::from_be_bytes),
        _ => {
            let mut s = String::from_utf8(d).map_err(|_| Bad)?;
            if s.starts_with('\u{feff}') {
                s.drain(..3);
            }
            Ok(s)
        }
    }
}

use alloc::vec::Vec;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_come_in_order() {
        let s = "<?xml version='1.0'?><!-- <no> --><x:a r:id=\"r1\" v='a>b &quot;c&quot;'>one &amp; <b/><c>in</c><![CDATA[<two>]]></x:a>";
        let mut x = Xml::new(s);
        let Some(Event::Start(a)) = x.next().unwrap() else {
            panic!()
        };
        assert_eq!((a.name, a.relation()), ("a", Some("r1")));
        assert_eq!(a.get("v").unwrap(), "a>b \"c\"");
        assert_eq!(x.text(&a).unwrap(), "one & <two>");
        assert!(x.next().unwrap().is_none());
        assert_eq!(plain("&#1605;&#x41;&nope;&"), "مA&nope;&");
    }

    #[test]
    fn what_is_broken_is_refused() {
        let all = |s: &str| {
            let mut x = Xml::new(s);
            loop {
                match x.next() {
                    Ok(None) => return true,
                    Ok(_) => {}
                    Err(_) => return false,
                }
            }
        };
        assert!(all("<a><b/></a>") && all("<x:a b = '>'\nc=\"'\" ><b d='' /></x:a >"));
        for s in [
            "<a>",
            "<a",
            "</a>",
            "<!DOCTYPE a><a/>",
            "<a b='>",
            "<>",
            "<a></a></a>",
            "<a></b>",
            "<x:a></a>",
            "<a b='1'c='2'/>",
            "<a b='1' b='2'/>",
            "<a b='<'/>",
            "<a b=1/>",
            "<a b/>",
            "<a / >",
            "<a,b/>",
        ] {
            assert!(!all(s), "{s}");
        }
        assert!(!all(&"<a>".repeat(100_000)));
        let nested = |n: usize| "<a>".repeat(n) + &"</a>".repeat(n);
        assert!(all(&nested(64)) && !all(&nested(65)));
        assert_eq!(decode(b"\xff\xfe<\0a\0".to_vec()).unwrap(), "<a");
        assert_eq!(decode(b"\xef\xbb\xbf<a".to_vec()).unwrap(), "<a");
        assert!(decode(b"\xc0".to_vec()).is_err());
    }
}
