//! Which value of an ending thread is destroyed next, apart from where they
//! are kept.
//!
//! Not in the published 5d9e47a. That one took a destructor out of the table
//! all threads share, so only the first thread to end ran it, and left alone
//! what a destructor sets.

use std::collections::BTreeMap;
use std::ops::Bound;
use std::{mem, ptr};

/// The most rounds while destructors set values, as POSIX has it.
const ROUNDS: usize = 4;

/// Clears and gives the first value behind `last` that has a destructor.
///
/// The destructor is copied: every other thread needs it as well.
pub fn take<K: Copy + Ord, D: Copy, T>(
    keys: &BTreeMap<K, Option<D>>,
    values: &mut BTreeMap<K, *mut T>,
    last: Option<K>,
) -> Option<(K, D, *mut T)> {
    let behind = (last.map_or(Bound::Unbounded, Bound::Excluded), Bound::Unbounded);
    values.range_mut(behind).filter(|(_, value)| !value.is_null()).find_map(|(key, value)| {
        let destructor = (*keys.get(key)?)?;
        Some((*key, destructor, mem::replace(value, ptr::null_mut())))
    })
}

/// Destroys what `take` gives, round after round, until it gives nothing.
///
/// `take` gets the key it gave last, none as a round begins.
pub fn run<K: Copy, D, T>(
    mut take: impl FnMut(Option<K>) -> Option<(K, D, *mut T)>,
    mut destroy: impl FnMut(D, *mut T),
) {
    for _ in 0..ROUNDS {
        let mut last = None;
        while let Some((key, destructor, value)) = take(last) {
            last = Some(key);
            destroy(destructor, value);
        }
        if last.is_none() {
            return;
        }
    }
}
