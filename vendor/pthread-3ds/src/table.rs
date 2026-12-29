//! What is known of each thread, apart from the system calls.
//!
//! Not in the published 5d9e47a. There `pthread_create` alone entered a
//! thread, after its start: one that ended before found no entry, skipped its
//! destructors, and was then entered as if it still ran.

#[derive(Copy, Clone, Default)]
pub struct PThread<T, R> {
    pub thread: T,
    pub os_thread_id: u32,
    pub is_detached: bool,
    pub is_finished: bool,
    pub result: R,
}

pub type Table<K, T, R> = Vec<(K, PThread<T, R>)>;

pub fn get<'a, K: Eq, T, R>(threads: &'a Table<K, T, R>, id: &K) -> Option<&'a PThread<T, R>> {
    threads.iter().find(|(kept, _)| kept == id).map(|(_, pthread)| pthread)
}

pub fn insert<K: Eq, T, R>(threads: &mut Table<K, T, R>, id: K, value: PThread<T, R>) {
    if let Some((_, pthread)) = threads.iter_mut().find(|(kept, _)| *kept == id) {
        *pthread = value;
    } else {
        threads.push((id, value));
    }
}

pub fn remove<K: Eq, T, R>(threads: &mut Table<K, T, R>, id: &K) -> Option<PThread<T, R>> {
    let pos = threads.iter().position(|(kept, _)| kept == id)?;
    Some(threads.swap_remove(pos).1)
}

/// Enters a thread that started, and may have finished since.
pub fn started<K: Copy + Eq, T: Default, R: Default>(
    threads: &mut Table<K, T, R>,
    id: K,
    thread: T,
    os_thread_id: u32,
) {
    if let Some((_, pthread)) = threads.iter_mut().find(|(kept, _)| *kept == id) {
        (pthread.thread, pthread.os_thread_id) = (thread, os_thread_id);
    } else {
        threads.push((id, PThread { thread, os_thread_id, ..PThread::default() }));
    }
}

/// Notes the end of a thread, entered or not, and forgets a detached one.
pub fn finished<K: Copy + Eq, T: Default, R: Default>(threads: &mut Table<K, T, R>, id: K, result: R) {
    if let Some(pos) = threads.iter().position(|(kept, _)| *kept == id) {
        let pthread = &mut threads[pos].1;
        (pthread.is_finished, pthread.result) = (true, result);
        if pthread.is_detached {
            // libctru will call threadFree once this thread dies
            threads.swap_remove(pos);
        }
    } else {
        threads.push((id, PThread { is_finished: true, result, ..PThread::default() }));
    }
}
