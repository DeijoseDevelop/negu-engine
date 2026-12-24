//! Temporary in-memory program, not a serialized .nbc format.
#![no_std]

extern crate alloc;

use alloc::boxed::Box;

#[derive(Debug)]
pub struct Program {
    pub first: f64,
    pub additions: Box<[f64]>,
}
