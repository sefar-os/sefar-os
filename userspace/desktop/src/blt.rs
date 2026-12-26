// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! MAP_SCENE grants a single mapping for the lifetime of the desktop.
//! A display event can arrive after the first render has already claimed it.
#[derive(Default)]
pub struct Binding {
    generation: Option<u64>,
    attempts: u8,
    pub glass: bool,
}

impl Binding {
    const LIMIT: u8 = 30;

    pub fn screen_changed(&mut self, same_canvas: bool, current: Option<u64>) {
        if !same_canvas || self.generation != current {
            self.generation = None;
            self.glass = false;
        }
        // A driver may have appeared since we stopped polling. Never
        // request a second mutable alias of an already mapped canvas.
        if self.generation.is_none() {
            self.attempts = 0;
        }
    }

    pub fn try_map(&mut self) -> bool {
        if self.generation.is_some() || self.attempts >= Self::LIMIT {
            return false;
        }
        self.attempts += 1;
        true
    }

    pub fn mapped(&mut self, generation: u64) {
        self.generation = Some(generation);
    }

    pub fn for_damage(&self, pixels: i32) -> Option<u64> {
        self.generation.filter(|_| pixels >= 4096)
    }

    pub fn failed(&mut self) {
        self.generation = None;
        self.glass = false;
        self.attempts = Self::LIMIT;
    }
}

/// Give up a complete, exclusively owned scene or window bank. The kernel
/// rejects munmap for the legacy fixed Intel mappings outside the mmap window.
#[cfg(not(test))]
pub fn release_pixels(pixels: &'static mut [u32]) {
    let len = core::mem::size_of_val(pixels);
    // SAFETY: u32 is initialized byte data. No user holds this slice after transfer.
    let bytes = unsafe { core::slice::from_raw_parts_mut(pixels.as_mut_ptr().cast::<u8>(), len) };
    let _ = libsefar::munmap(bytes);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_display_event_after_first_frame_keeps_binding() {
        let mut b = Binding::default();
        assert!(b.try_map());
        b.mapped(1);
        assert_eq!(b.for_damage(1366 * 768), Some(1));
        for _ in 0..50 {
            b.screen_changed(true, Some(1));
            assert!(!b.try_map());
            assert_eq!(b.for_damage(12 * 18), None);
            assert_eq!(b.for_damage(4096), Some(1));
        }
        b.failed();
        assert_eq!(b.for_damage(1366 * 768), None);
        assert!(!b.try_map());
    }

    #[test]
    fn same_size_restart_requires_fresh_banks() {
        let mut b = Binding::default();
        b.mapped(1);
        b.glass = true;
        b.screen_changed(true, Some(2));
        assert!(b.try_map());
        assert!(!b.glass);
        b.mapped(2);
        b.screen_changed(true, Some(2));
        assert!(!b.try_map());
        b.screen_changed(true, None);
        assert_eq!(b.for_damage(4096), None);
    }

    #[test]
    fn late_driver_and_canvas_replacement() {
        let mut b = Binding::default();
        for _ in 0..30 {
            assert!(b.try_map());
        }
        assert!(!b.try_map());
        b.screen_changed(true, Some(1));
        assert!(b.try_map());
        b.mapped(1);
        b.screen_changed(false, Some(1));
        assert_eq!(b.for_damage(1366 * 768), None);
        assert!(b.try_map());
    }
}
