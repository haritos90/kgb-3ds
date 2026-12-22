//! The thread library's bookkeeping, tried without a console.

#[path = "../../../vendor/pthread-3ds/src/table.rs"]
mod table;

use std::collections::BTreeMap;

use table::{PThread, finished, started};

const ID: u32 = 7;

/// `PThread` as its thread, whether finished, and its result.
fn seen(threads: &BTreeMap<u32, PThread<char, u8>>) -> Option<(char, bool, u8)> {
    threads.get(&ID).map(|thread| (thread.thread, thread.is_finished, thread.result))
}

#[test]
fn a_thread_done_before_it_is_entered_is_entered_as_finished() {
    let mut threads = BTreeMap::new();
    finished(&mut threads, ID, 5);
    started(&mut threads, ID, 't', 0);
    assert_eq!(seen(&threads), Some(('t', true, 5)));
}

#[test]
fn a_thread_stays_until_it_is_joined_and_goes_once_detached() {
    let mut threads = BTreeMap::new();
    started(&mut threads, ID, 't', 40);
    assert_eq!((seen(&threads), threads[&ID].os_thread_id), (Some(('t', false, 0)), 40));
    finished(&mut threads, ID, 5);
    assert_eq!(seen(&threads), Some(('t', true, 5)));
    started(&mut threads, ID + 1, 'u', 41);
    threads.get_mut(&(ID + 1)).unwrap().is_detached = true;
    finished(&mut threads, ID + 1, 5);
    assert!(!threads.contains_key(&(ID + 1)));
}
