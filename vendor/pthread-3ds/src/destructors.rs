//! Which value of an ending thread is destroyed next, apart from where they
//! are kept.
//!
//! Not in the published 5d9e47a. That one took a destructor out of the table
//! all threads share, so only the first thread to end ran it, and left alone
//! what a destructor sets.

use std::{mem, ptr};

/// The most rounds while destructors set values, as POSIX has it.
const ROUNDS: usize = 4;

/// Inserts or replaces `key`'s entry in a small linear table.
pub fn set<K: Eq, V>(entries: &mut Vec<(K, V)>, key: K, value: V) {
    if let Some((_, kept)) = entries.iter_mut().find(|(known, _)| *known == key) {
        *kept = value;
    } else {
        entries.push((key, value));
    }
}

/// Clears and gives the first value behind `last` that has a destructor.
///
/// The destructor is copied: every other thread needs it as well.
pub fn take<K: Copy + Ord, D: Copy, T>(
    keys: &[(K, Option<D>)],
    values: &mut [(K, *mut T)],
    last: Option<K>,
) -> Option<(K, D, *mut T)> {
    let next = values
        .iter_mut()
        .filter(|(key, value)| last.is_none_or(|prev| *key > prev) && !value.is_null())
        .filter_map(|(key, value)| {
            let destructor = keys.iter().find(|(known, _)| *known == *key)?.1?;
            Some((*key, destructor, value))
        })
        .min_by_key(|(key, _, _)| *key)?;
    Some((next.0, next.1, mem::replace(next.2, ptr::null_mut())))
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
