// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The clipboard of the windows (wl_data_device): text, or one picture as
//! PNG.
//!
//! What a program copies is read from it at once, through a pipe, and kept
//! in this process's memory: never on a disk, and it stays after the program
//! ends. Only the program that has the keyboard may set it, is told about it
//! and may read it.

use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};
use libsefar as os;

/// The most text that is taken; more is refused, not cut.
pub const MOST: usize = 1 << 20;
/// The largest picture (a PNG file); a larger one is refused.
pub const MOST_PICTURE: usize = 16 << 20;
/// How long a program may take to hand over what it copied: text, and a
/// picture.
const PATIENCE: [u64; 2] = [5000, 20_000];
/// Programs being written to at the same time.
const WRITERS: usize = 4;
/// The names under which text is offered, the best first.
pub const TEXT: [&str; 4] = [
    "text/plain;charset=utf-8",
    "UTF8_STRING",
    "text/plain",
    "STRING",
];
/// The name under which a picture is.
pub const PICTURE: &str = "image/png";

enum Held {
    Text(Arc<str>),
    Picture(Arc<[u8]>),
}

/// Text, or a picture, on its way from the program that copied it.
struct Incoming {
    fd: u64,
    got: Vec<u8>,
    until: u64,
    picture: bool,
    /// What was held before it, put back if it turns out to be too large.
    before: Option<Held>,
}

impl Drop for Incoming {
    fn drop(&mut self) {
        let _ = os::close(self.fd);
    }
}

#[derive(Default)]
pub struct Clipboard {
    held: Option<Held>,
    incoming: Option<Incoming>,
    /// The program (its number) and the wl_data_source it copied from.
    pub source: Option<(u32, u32)>,
    /// Threads that write, each with its "finished" mark.
    writers: Vec<(Arc<AtomicBool>, os::thread::JoinHandle)>,
}

/// What became of a copy.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outcome {
    Taken,
    TooBig,
    Picture,
    PictureTooBig,
    /// Neither text nor a PNG picture, or the program did not hand it over.
    Failed,
}

impl Clipboard {
    pub fn text(&self) -> Option<&Arc<str>> {
        match &self.held {
            Some(Held::Text(t)) => Some(t),
            _ => None,
        }
    }

    pub fn picture(&self) -> Option<&Arc<[u8]>> {
        match &self.held {
            Some(Held::Picture(p)) => Some(p),
            _ => None,
        }
    }

    /// The names of the kinds it can be read as.
    pub fn kinds(&self) -> &'static [&'static str] {
        match self.held {
            Some(Held::Text(_)) => &TEXT,
            Some(Held::Picture(_)) => &[PICTURE],
            None => &[],
        }
    }

    /// Text copied by the desktop itself.
    pub fn set(&mut self, text: Option<String>) {
        self.incoming = None;
        let text = text.filter(|t| !t.is_empty());
        self.held = text.map(|t| Held::Text(t.into()));
    }

    /// A picture, as a PNG file. Only that it begins as one is looked at:
    /// the program that pastes it reads it, not the desktop.
    pub fn set_picture(&mut self, png: Arc<[u8]>) -> Outcome {
        if png.len() > MOST_PICTURE {
            return Outcome::PictureTooBig;
        }
        if sefar_picture::format(&png) != Some(sefar_picture::Format::Png) {
            return Outcome::Failed;
        }
        self.incoming = None;
        self.held = Some(Held::Picture(png));
        Outcome::Picture
    }

    /// A program copied text, or a picture: the pipe end it is to write to.
    /// Until it has arrived there is nothing to paste.
    pub fn expect(&mut self, picture: bool) -> Option<u64> {
        let last = self.incoming.take().and_then(|mut i| i.before.take());
        let before = self.held.take().or(last);
        let (r, w) = os::pipe().ok()?;
        self.incoming = Some(Incoming {
            fd: r,
            got: Vec::new(),
            until: os::uptime_ms() + PATIENCE[picture as usize],
            picture,
            before,
        });
        Some(w)
    }

    /// Read what has arrived; `Some` once the copy is over.
    pub fn poll(&mut self) -> Option<Outcome> {
        while let Some(i) = self.writers.iter().position(|w| w.0.load(Ordering::SeqCst)) {
            let _ = self.writers.swap_remove(i).1.join();
        }
        let i = self.incoming.as_mut()?;
        let (most, too_big) = if i.picture {
            (MOST_PICTURE, Outcome::PictureTooBig)
        } else {
            (MOST, Outcome::TooBig)
        };
        let mut buf = [0u8; 4096];
        let over = loop {
            if !os::fd_ready(i.fd) {
                if os::uptime_ms() < i.until {
                    return None;
                }
                break Outcome::Failed;
            }
            match os::read(i.fd, &mut buf) {
                Ok(0) => break Outcome::Taken,
                Ok(n) if i.got.len() + n > most => break too_big,
                Ok(n) => i.got.extend_from_slice(&buf[..n]),
                Err(_) => break Outcome::Failed,
            }
        };
        let mut i = self.incoming.take()?;
        if over != Outcome::Taken {
            if over == too_big {
                self.held = i.before.take();
            }
            return Some(over);
        }
        if i.picture {
            return Some(self.set_picture(i.got.as_slice().into()));
        }
        match core::str::from_utf8(&i.got) {
            Ok(t) if !t.is_empty() => {
                self.held = Some(Held::Text(t.into()));
                Some(Outcome::Taken)
            }
            _ => Some(Outcome::Failed),
        }
    }

    /// Write it to a program that pastes, and close `fd`. A thread
    /// does it: a program that does not read must not hold the desktop.
    pub fn give(&mut self, fd: u64) {
        if self.writers.len() < WRITERS
            && let Some(held) = &self.held
        {
            let data: Arc<[u8]> = match held {
                Held::Text(t) => t.clone().into(),
                Held::Picture(p) => p.clone(),
            };
            let done = Arc::new(AtomicBool::new(false));
            let mark = done.clone();
            let made = os::thread::spawn(move || {
                let mut rest = &data[..];
                while let Ok(n @ 1..) = os::write(fd, rest) {
                    rest = &rest[n..];
                    if rest.is_empty() {
                        break;
                    }
                }
                let _ = os::close(fd);
                mark.store(true, Ordering::SeqCst);
            });
            if let Ok(thread) = made {
                self.writers.push((done, thread));
                return;
            }
        }
        let _ = os::close(fd);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What becomes of `data`, copied by a program.
    fn copy(c: &mut Clipboard, picture: bool, data: &[u8]) -> Option<Outcome> {
        let w = c.expect(picture).unwrap();
        os::write(w, data).unwrap();
        let _ = os::close(w);
        c.poll()
    }

    fn text(c: &Clipboard) -> Option<&str> {
        c.text().map(|t| &**t)
    }

    #[test]
    fn what_is_refused_leaves_what_was_copied() {
        let mut c = Clipboard::default();
        let most = "a".repeat(MOST);
        assert_eq!(copy(&mut c, false, most.as_bytes()), Some(Outcome::Taken));
        assert_eq!(text(&c), Some(&*most));
        let more = "b".repeat(MOST + 1);
        assert_eq!(copy(&mut c, false, more.as_bytes()), Some(Outcome::TooBig));
        assert_eq!(text(&c), Some(&*most));
        let more = alloc::vec![0; MOST_PICTURE + 1];
        assert_eq!(copy(&mut c, true, &more), Some(Outcome::PictureTooBig));
        assert_eq!(text(&c), Some(&*most));
        assert_eq!(copy(&mut c, false, b"new"), Some(Outcome::Taken));
        assert_eq!(text(&c), Some("new"));
    }

    #[test]
    fn a_picture_is_put_back_too() {
        let mut c = Clipboard::default();
        let png = sefar_picture::encode_png(1, 1, &[0]).unwrap();
        assert_eq!(copy(&mut c, true, &png), Some(Outcome::Picture));
        let more = "b".repeat(MOST + 1);
        assert_eq!(copy(&mut c, false, more.as_bytes()), Some(Outcome::TooBig));
        assert_eq!(c.picture().map(|p| &**p), Some(&*png));
        assert_eq!(text(&c), None);
    }

    #[test]
    fn nothing_old_is_pasted_for_what_is_on_its_way_or_was_lost() {
        let mut c = Clipboard::default();
        c.set(Some("old".into()));
        let w = c.expect(false).unwrap();
        assert_eq!(c.poll(), None);
        assert!(c.kinds().is_empty());
        // Another copy before it came, which is refused.
        let more = "b".repeat(MOST + 1);
        assert_eq!(copy(&mut c, false, more.as_bytes()), Some(Outcome::TooBig));
        assert_eq!(text(&c), Some("old"));
        let _ = os::close(w);
        // Not text: the person copied something else than "old".
        assert_eq!(copy(&mut c, false, &[0xff]), Some(Outcome::Failed));
        assert_eq!(text(&c), None);
    }
}
