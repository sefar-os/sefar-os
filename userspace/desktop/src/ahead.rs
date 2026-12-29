// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Drawing a picture waits for the card, which may be busy with a program's
//! picture, several times over. The card's own pointer does not have to wait
//! with it: between two pieces of a picture the mouse is read ahead and the
//! pointer moved. What was read is handled after the picture, in order.
use alloc::vec::Vec;
use libsefar::{self as os, EV_MOUSE, Event};

/// More is left with the kernel.
const MOST: usize = 256;

#[derive(Default)]
pub struct Ahead {
    /// The card shows the pointer.
    on: bool,
    at: (i32, i32),
    size: (i32, i32),
    events: Vec<Event>,
}

impl Ahead {
    /// A picture begins, with the pointer at `at` of a screen this large.
    pub fn start(&mut self, on: bool, at: (i32, i32), size: (i32, i32)) {
        (self.on, self.at, self.size) = (on, at, size);
        if on {
            self.on = os::gfx_cursor(at.0 as u32, at.1 as u32).is_ok();
        }
    }

    pub fn look(&mut self) {
        if !self.on || self.events.len() >= MOST {
            return;
        }
        let mut new = [Event::default(); 64];
        let n = os::input_poll(&mut new);
        self.events.extend_from_slice(&new[..n]);
        let to = follow(self.at, self.size, &new[..n]);
        if to != self.at {
            self.at = to;
            // The desktop finds out at the picture's end, if it fails.
            self.on = os::gfx_cursor(to.0 as u32, to.1 as u32).is_ok();
        }
    }

    /// Where the pointer is by now, if that is not the desktop's to say.
    pub fn shown(&self) -> Option<(i32, i32)> {
        self.on.then_some(self.at)
    }

    /// Reuse an already drained batch for the next frame.
    pub fn recycle(&mut self, mut batch: Vec<Event>) {
        if self.events.is_empty() && self.events.capacity() < batch.capacity() {
            batch.clear();
            self.events = batch;
        }
    }

    /// Everything read, for the desktop.
    pub fn take(&mut self) -> Vec<Event> {
        self.on = false;
        core::mem::take(&mut self.events)
    }
}

/// Where the mouse leads, as `Ui::handle` works it out.
fn follow(at: (i32, i32), size: (i32, i32), events: &[Event]) -> (i32, i32) {
    let moves = events.iter().filter(|e| e.kind == EV_MOUSE);
    moves.fold(at, |(x, y), e| {
        (
            (x + e.b).clamp(0, size.0 - 1),
            (y + e.c).clamp(0, size.1 - 1),
        )
    })
}
