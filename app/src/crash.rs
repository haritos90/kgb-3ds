//! What panics said, kept for the next start's log.

mod record;

use std::cell::Cell;
use std::io::ErrorKind;
use std::panic::PanicHookInfo;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use server::card;
use server::platform::Worker;
use server::state::Note;
use server::storage::PANICS_FILE;

use self::record::{BYTES, Record};
use crate::app::App;
use crate::period::PANIC_REST;

/// Records that stay after the log told them.
const KEPT: usize = 8;
/// Records the file holds at most.
const MOST: usize = 16;
/// Rests before going on although another thread writes.
const RESTS: usize = 20;

pub const SCREEN: &str = "screen";
const UNNAMED: &str = "unnamed";

thread_local! {
    /// The running thread's name, should it panic.
    static THREAD: Cell<Option<&'static str>> = const { Cell::new(None) };
}

pub fn name_thread(name: &'static str) {
    THREAD.set(Some(name));
}

pub fn is_screen() -> bool {
    THREAD.get() == Some(SCREEN)
}

/// Set while a thread changes the file.
static BUSY: AtomicBool = AtomicBool::new(false);

/// A thread's turn at the file, ended by panics too.
struct Turn<'a>(&'a AtomicBool);

impl Turn<'_> {
    /// Past `RESTS` calls of `rest` it waits no more.
    fn take(busy: &AtomicBool, mut rest: impl FnMut()) -> Turn<'_> {
        for _ in 0..RESTS {
            if !busy.swap(true, Ordering::Acquire) {
                break;
            }
            rest();
        }
        Turn(busy)
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// Where the next record goes in `size` bytes.
pub fn next_at(size: u64) -> u64 {
    // A cut record, or a full file's last, is replaced.
    let whole = size / BYTES as u64;
    whole.min(MOST as u64 - 1) * BYTES as u64
}

/// Hands `write` a panic's record; no heap, lock or panic.
#[inline(never)]
pub fn keep(info: &PanicHookInfo<'_>, rest: impl FnMut(), write: impl FnOnce(&[u8])) {
    let record = Record::of(info, THREAD.get().unwrap_or(UNNAMED));
    let _turn = Turn::take(&BUSY, rest);
    write(record.bytes());
}

/// Tells the log of earlier runs' panics, each once.
pub fn tell(app: &App) {
    let (sd, state) = (app.sd.clone(), app.state.clone());
    let job = move || {
        let _turn = Turn::take(&BUSY, || thread::sleep(PANIC_REST));
        let kept = match card::read_kept(sd.as_ref(), PANICS_FILE, (MOST * BYTES) as u64) {
            Ok(bytes) => bytes,
            // Not the hook's: begun anew.
            Err(error) if error.kind() == ErrorKind::FileTooLarge => vec![0],
            Err(_) => return,
        };
        let mut records: Vec<Record> = kept.chunks(BYTES).filter_map(Record::read).collect();
        let mut is_changed = records.len() * BYTES != kept.len();
        for record in &mut records {
            let Some(panic) = record.panic().filter(|panic| !panic.is_told) else { continue };
            state.log(Note::panic_kept(panic.thread, panic.place, panic.version, panic.said));
            record.mark_told();
            is_changed = true;
        }
        if is_changed {
            let last: Vec<u8> =
                records.iter().skip(records.len().saturating_sub(KEPT)).flat_map(|record| *record.bytes()).collect();
            state.log_err(card::write_whole(sd.as_ref(), PANICS_FILE, &last), Note::panics_not_kept);
        }
    };
    if let Err(error) = app.plat.spawn(Worker::Keep, Box::new(job)) {
        app.state.log(Note::worker_not_started(Worker::Keep.as_str(), &error));
    }
}

#[cfg(test)]
mod tests;
