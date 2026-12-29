// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The spreadsheet without its window.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod book;
pub mod calc;
pub mod csv;
pub mod dates;
mod deflate;
pub mod edit;
pub mod find;
pub mod format;
pub mod formula;
pub mod funcs;
pub mod input;
pub mod kept;
pub mod look;
pub mod num;
pub mod refs;
mod save;
pub mod sheet;
pub mod store;
pub mod table;
pub mod xlsx;
pub mod xml;
pub mod zip;
