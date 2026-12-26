// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

use std::collections::HashMap;
use std::sync::{Condvar, Mutex, atomic::{AtomicBool, Ordering}};

static VALUE: Mutex<u32> = Mutex::new(0);
static READY: Condvar = Condvar::new();
static DROPPED: AtomicBool = AtomicBool::new(false);

struct Marker;
impl Drop for Marker {
    fn drop(&mut self) {
        DROPPED.store(true, Ordering::Release);
    }
}
thread_local! { static MARKER: Marker = const { Marker }; }

#[unsafe(no_mangle)]
pub extern "C" fn worker(_: *mut core::ffi::c_void) -> *mut core::ffi::c_void {
    MARKER.with(|_| {});
    let mut values = HashMap::new();
    values.insert("answer", 42);
    *VALUE.lock().unwrap() = values["answer"];
    READY.notify_one();
    core::ptr::null_mut()
}

#[unsafe(no_mangle)]
pub extern "C" fn wait_value() -> u32 {
    let state = VALUE.lock().unwrap();
    *READY.wait_while(state, |v| *v == 0).unwrap()
}

#[unsafe(no_mangle)]
pub extern "C" fn tls_dropped() -> bool {
    DROPPED.load(Ordering::Acquire)
}
