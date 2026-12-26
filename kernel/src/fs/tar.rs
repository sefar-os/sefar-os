// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Minimal ustar reader for the initrd: over a whole archive in memory
//! ([`entries`]), or fed in pieces as it is decompressed ([`Stream`]).

use alloc::string::String;
use alloc::vec::Vec;

pub struct Entry<'a> {
    pub path: String,
    pub is_dir: bool,
    pub data: &'a [u8],
    /// A symbolic link: its target.
    pub link: Option<String>,
}

fn octal(field: &[u8]) -> Option<usize> {
    let s = field.iter().take_while(|&&b| b != 0 && b != b' ').copied();
    let mut v: usize = 0;
    let mut any = false;
    for b in s.skip_while(|&b| b == b' ') {
        if !(b'0'..=b'7').contains(&b) {
            return None;
        }
        v = v.checked_mul(8)?.checked_add((b - b'0') as usize)?;
        any = true;
    }
    any.then_some(v)
}

fn cstr(field: &[u8]) -> &str {
    let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
    core::str::from_utf8(&field[..end]).unwrap_or("")
}

#[derive(PartialEq, Eq)]
enum Kind {
    File,
    Dir,
    /// A symbolic link (its target in `Header::link`).
    Symlink,
    /// Hard links and metadata: skipped.
    Other,
}

struct Header {
    path: String,
    kind: Kind,
    size: usize,
    link: String,
}

/// Parse one 512-byte header; `Ok(None)` for the end marker (zeros).
fn header(h: &[u8]) -> Result<Option<Header>, &'static str> {
    if h.iter().all(|&b| b == 0) {
        return Ok(None);
    }
    // Header checksum: sum of all bytes with the checksum field as spaces.
    let sum: usize = h
        .iter()
        .enumerate()
        .map(|(i, &b)| {
            if (148..156).contains(&i) {
                32
            } else {
                b as usize
            }
        })
        .sum();
    if octal(&h[148..156]) != Some(sum) {
        return Err("bad header checksum");
    }
    let size = octal(&h[124..136]).ok_or("bad size field")?;
    let mut path = String::new();
    if &h[257..262] == b"ustar" && h[345] != 0 {
        path.push_str(cstr(&h[345..500]));
        path.push('/');
    }
    path.push_str(cstr(&h[0..100]));
    let kind = match h[156] {
        b'0' | 0 => Kind::File,
        b'5' => Kind::Dir,
        b'2' => Kind::Symlink,
        _ => Kind::Other,
    };
    let link = cstr(&h[157..257]).into();
    Ok(Some(Header {
        path,
        kind,
        size,
        link,
    }))
}

/// Iterate over entries. Stops at the end marker; yields `Err` on corruption.
pub fn entries(data: &[u8]) -> impl Iterator<Item = Result<Entry<'_>, &'static str>> {
    let mut off = 0usize;
    let mut done = false;
    core::iter::from_fn(move || {
        while !done {
            let Some(h) = data.get(off..off + 512) else {
                done = true;
                return None;
            };
            let hd = match header(h) {
                Ok(Some(hd)) => hd,
                Ok(None) => {
                    done = true;
                    return None;
                }
                Err(e) => {
                    done = true;
                    return Some(Err(e));
                }
            };
            let body = off + 512;
            let Some(file) = data.get(body..body + hd.size) else {
                done = true;
                return Some(Err("truncated archive"));
            };
            off = body + hd.size.div_ceil(512) * 512;
            match hd.kind {
                Kind::File | Kind::Dir | Kind::Symlink => {
                    return Some(Ok(Entry {
                        path: hd.path,
                        is_dir: hd.kind == Kind::Dir,
                        data: if hd.kind == Kind::File { file } else { &[] },
                        link: (hd.kind == Kind::Symlink).then_some(hd.link),
                    }));
                }
                Kind::Other => continue,
            }
        }
        None
    })
}

/// A file of the archive, complete (from [`Stream`]).
pub struct Owned {
    pub path: String,
    pub is_dir: bool,
    pub data: Vec<u8>,
    pub link: Option<String>,
}

/// Largest file the stream accepts (the initrd is trusted, but a corrupt
/// size field must not exhaust memory).
/// The statically linked Sefar Browser currently occupies about 272 MiB.
const MAX_FILE: usize = 320 << 20;

enum State {
    Header,
    /// Receiving an entry's contents: `got` bytes so far; regular files
    /// are kept in `buf`, other entries' contents are skipped.
    Data {
        hd: Header,
        buf: Vec<u8>,
        got: usize,
    },
    /// Padding to the next 512-byte boundary.
    Pad(usize),
    Done,
}

/// Reads an archive handed over in pieces; each complete file or
/// directory goes to the callback.
pub struct Stream {
    hdr: Vec<u8>,
    state: State,
}

impl Stream {
    pub fn new() -> Self {
        Self {
            hdr: Vec::with_capacity(512),
            state: State::Header,
        }
    }

    pub fn feed(&mut self, mut d: &[u8], emit: &mut dyn FnMut(Owned)) -> Result<(), &'static str> {
        while !d.is_empty() {
            match &mut self.state {
                State::Done => return Ok(()),
                State::Header => {
                    let take = (512 - self.hdr.len()).min(d.len());
                    self.hdr.extend_from_slice(&d[..take]);
                    d = &d[take..];
                    if self.hdr.len() < 512 {
                        continue;
                    }
                    let parsed = header(&self.hdr)?;
                    self.hdr.clear();
                    self.state = match parsed {
                        None => State::Done,
                        Some(hd) if hd.size > MAX_FILE => return Err("file too large"),
                        Some(hd) => {
                            let mut buf = Vec::new();
                            if hd.kind == Kind::File {
                                buf.try_reserve_exact(hd.size)
                                    .map_err(|_| "out of memory")?;
                            }
                            State::Data { hd, buf, got: 0 }
                        }
                    };
                    self.finish_if_complete(emit);
                }
                State::Data { hd, buf, got } => {
                    let take = (hd.size - *got).min(d.len());
                    if hd.kind == Kind::File {
                        buf.extend_from_slice(&d[..take]);
                    }
                    *got += take;
                    d = &d[take..];
                    self.finish_if_complete(emit);
                }
                State::Pad(n) => {
                    let take = (*n).min(d.len());
                    *n -= take;
                    d = &d[take..];
                    if *n == 0 {
                        self.state = State::Header;
                    }
                }
            }
        }
        Ok(())
    }

    /// After a header or data: hand over a complete entry and move on to
    /// the padding.
    fn finish_if_complete(&mut self, emit: &mut dyn FnMut(Owned)) {
        let State::Data { hd, buf, got } = &mut self.state else {
            return;
        };
        if *got < hd.size {
            return;
        }
        let pad = hd.size.div_ceil(512) * 512 - hd.size;
        if hd.kind != Kind::Other {
            emit(Owned {
                path: core::mem::take(&mut hd.path),
                is_dir: hd.kind == Kind::Dir,
                data: core::mem::take(buf),
                link: (hd.kind == Kind::Symlink).then(|| core::mem::take(&mut hd.link)),
            });
        }
        self.state = if pad == 0 {
            State::Header
        } else {
            State::Pad(pad)
        };
    }

    pub fn finished(&self) -> bool {
        matches!(self.state, State::Done)
    }
}
