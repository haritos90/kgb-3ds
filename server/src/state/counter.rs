//! A counter wider than the console's atomics.

use std::sync::Mutex;

use crate::lock::LockExt;

/// A locked 64-bit counter; the 3DS's atomics are 32-bit.
#[derive(Debug, Default)]
pub struct Counter(Mutex<u64>);

impl Counter {
    pub const fn new(value: u64) -> Counter {
        Counter(Mutex::new(value))
    }

    pub fn get(&self) -> u64 {
        *self.0.locked()
    }

    pub fn set(&self, value: u64) {
        *self.0.locked() = value;
    }

    /// Adds `n` and returns the old value.
    pub fn add(&self, n: u64) -> u64 {
        let mut value = self.0.locked();
        let old = *value;
        *value = old.wrapping_add(n);
        old
    }
}
