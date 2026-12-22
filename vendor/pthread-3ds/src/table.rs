//! What is known of each thread, apart from the system calls.
//!
//! Not in the published 5d9e47a. There `pthread_create` alone entered a
//! thread, after its start: one that ended before found no entry, skipped its
//! destructors, and was then entered as if it still ran.

use std::collections::BTreeMap;

#[derive(Copy, Clone, Default)]
pub struct PThread<T, R> {
    pub thread: T,
    pub os_thread_id: u32,
    pub is_detached: bool,
    pub is_finished: bool,
    pub result: R,
}

type Table<K, T, R> = BTreeMap<K, PThread<T, R>>;

/// Enters a thread that started, and may have finished since.
pub fn started<K: Ord, T: Default, R: Default>(threads: &mut Table<K, T, R>, id: K, thread: T, os_thread_id: u32) {
    let pthread = threads.entry(id).or_default();
    (pthread.thread, pthread.os_thread_id) = (thread, os_thread_id);
}

/// Notes the end of a thread, entered or not, and forgets a detached one.
pub fn finished<K: Copy + Ord, T: Default, R: Default>(threads: &mut Table<K, T, R>, id: K, result: R) {
    let pthread = threads.entry(id).or_default();
    (pthread.is_finished, pthread.result) = (true, result);
    if pthread.is_detached {
        // libctru will call threadFree once this thread dies
        threads.remove(&id);
    }
}
