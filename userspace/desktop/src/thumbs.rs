// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The small pictures Files shows for picture files. The desktop reads no
//! picture itself: `/bin/images --small` does, isolated, with nothing but
//! that one file and a pipe for the answer. One at a time; what does not
//! answer in time is ended, and the file keeps its plain icon.

use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use gui::{Canvas, Rect, rr_cover};
use libsefar as os;
use os::thread::Mutex;

/// In the grid, and in the panel beside it (docs/design/liquid-glass).
pub const SMALL: (i32, i32) = (118, 74);
pub const LARGE: (i32, i32) = (186, 112);
const PIXELS: usize = (SMALL.0 * SMALL.1 + LARGE.0 * LARGE.1) as usize;
/// The answer: the picture's width and height, then the pixels of both.
const ANSWER: usize = 8 + 4 * PIXELS;
/// How many are kept (120 KB each).
const KEPT: usize = 96;
/// Larger files keep their icon.
const MOST_BYTES: u64 = 32 << 20;
const TIME_MS: u64 = 15_000;

pub struct Thumb {
    /// The size of the picture itself.
    pub w: u32,
    pub h: u32,
    px: Vec<u32>,
}

/// A file as it was: another size is another picture.
type Key = (String, u64);

#[derive(Default)]
struct State {
    /// None: it could not be read.
    kept: VecDeque<(Key, Option<Arc<Thumb>>)>,
    /// Asked for by the last drawing, the first shown first.
    wanted: Vec<Key>,
    job: Option<Job>,
}

struct Job {
    key: Key,
    pid: u64,
    since: u64,
    /// The pipe it answers on, and what has come so far.
    from: u64,
    answer: Vec<u8>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

/// The small pictures of a file, if they are made; else they are asked for.
pub fn get(path: &str, size: u64) -> Option<Arc<Thumb>> {
    if size == 0 || size > MOST_BYTES {
        return None;
    }
    let mut st = STATE.lock();
    let st = st.get_or_insert_with(State::default);
    if let Some((_, t)) = st.kept.iter().find(|(k, _)| k.1 == size && k.0 == path) {
        return t.clone();
    }
    let working = st.job.as_ref().is_some_and(|j| j.key.0 == path);
    if !working && st.wanted.len() < KEPT / 2 && !st.wanted.iter().any(|k| k.0 == path) {
        st.wanted.push((path.into(), size));
    }
    None
}

/// Drop cached thumbnails and pending requests without stopping the worker.
pub fn trim() {
    if let Some(st) = STATE.lock().as_mut() {
        st.kept.clear();
        st.wanted.clear();
    }
}

/// Forget them all, and stop (the person left).
pub fn forget() {
    if let Some(st) = STATE.lock().take()
        && let Some(j) = st.job
    {
        let _ = os::close(j.from);
        let _ = os::kill(j.pid);
        let _ = os::wait(j.pid);
    }
}

/// The file whose pictures are to be made next. Those asked for later are
/// asked for again by the next drawing.
pub fn next() -> Option<(String, u64)> {
    let mut st = STATE.lock();
    let st = st.as_mut()?;
    if st.job.is_some() || st.wanted.is_empty() {
        return None;
    }
    let first = st.wanted.remove(0);
    Some(first)
}

/// The reader of `key` was started, and answers on `fd`; or it was not.
pub fn started(key: (String, u64), run: Option<(u64, u64)>) {
    let mut lock = STATE.lock();
    let st = lock.get_or_insert_with(State::default);
    let Some((pid, fd)) = run else {
        st.keep(key, None);
        return;
    };
    st.job = Some(Job {
        key,
        pid,
        since: os::uptime_ms(),
        from: fd,
        answer: Vec::with_capacity(ANSWER),
    });
}

/// Has the reader ended? True: there is something new to show.
pub fn poll(now: u64) -> bool {
    let mut lock = STATE.lock();
    let Some(st) = lock.as_mut() else {
        return false;
    };
    let Some(j) = &mut st.job else { return false };
    let late = now > j.since + TIME_MS;
    if !j.read() && !late {
        return false;
    }
    let Some(j) = st.job.take() else { return false };
    let _ = os::close(j.from);
    // It has said all it will: nothing is lost by ending it.
    let _ = os::kill(j.pid);
    let _ = os::wait(j.pid);
    let t = thumb(&j.answer);
    let new = t.is_some();
    st.keep(j.key, t.map(Arc::new));
    new
}

fn thumb(d: &[u8]) -> Option<Thumb> {
    if d.len() != ANSWER {
        return None;
    }
    let mut words = d
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let (w, h) = (words.next()?, words.next()?);
    let px = words.map(|p| p & 0xff_ffff).collect();
    Some(Thumb { w, h, px })
}

impl Job {
    /// Take what is there, without waiting for more. True: that was all.
    fn read(&mut self) -> bool {
        let mut buf = [0u8; 4096];
        while os::poll(&[self.from], 0).is_ok_and(|ready| ready != 0) {
            match os::read(self.from, &mut buf) {
                Ok(n @ 1..) => self.answer.extend_from_slice(&buf[..n]),
                _ => return true,
            }
            if self.answer.len() > ANSWER {
                return true;
            }
        }
        false
    }
}

impl State {
    fn keep(&mut self, key: Key, t: Option<Arc<Thumb>>) {
        self.kept.retain(|(k, _)| k.0 != key.0);
        while self.kept.len() >= KEPT {
            self.kept.pop_front();
        }
        self.kept.push_back((key, t));
    }
}

impl Thumb {
    /// It with round corners, filling `r`.
    pub fn draw(&self, s: &mut Canvas, r: Rect, radius: i32) {
        let (from, (w, h)) = if r.w > SMALL.0 {
            (&self.px[(SMALL.0 * SMALL.1) as usize..], LARGE)
        } else {
            (&self.px[..], SMALL)
        };
        // The part of it that has the shape of `r`.
        let (pw, ph) = if w * r.h > h * r.w {
            (h * r.w / r.h.max(1), h)
        } else {
            (w, w * r.h / r.w.max(1))
        };
        let (px, py) = ((w - pw) / 2, (h - ph) / 2);
        let v = r.intersect(&s.clip);
        for y in v.y..v.y + v.h {
            let (y0, y1) = span(y - r.y, r.h, ph);
            for x in v.x..v.x + v.w {
                let a = rr_cover(r, radius, x, y);
                if a == 0 {
                    continue;
                }
                let (x0, x1) = span(x - r.x, r.w, pw);
                let mut sum = [0u32; 3];
                for sy in y0..y1 {
                    for sx in x0..x1 {
                        let c = from[((py + sy) * w + px + sx) as usize];
                        sum[0] += c >> 16;
                        sum[1] += c >> 8 & 255;
                        sum[2] += c & 255;
                    }
                }
                let n = ((y1 - y0) * (x1 - x0)) as u32;
                let c = (sum[0] / n) << 16 | (sum[1] / n) << 8 | (sum[2] / n);
                s.mix(x, y, c, if a >= 16 { 255 } else { a * 16 });
            }
        }
    }
}

/// The source columns under column `i` of `n`, of `of`: one at least.
fn span(i: i32, n: i32, of: i32) -> (i32, i32) {
    let a = (i * of / n).min(of - 1);
    (a, ((i + 1) * of / n).clamp(a + 1, of))
}
