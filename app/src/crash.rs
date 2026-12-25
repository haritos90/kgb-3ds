//! What panics said, kept for the next start's log.

mod record;

use std::cell::Cell;
use std::io::{self, ErrorKind};
use std::panic::PanicHookInfo;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use server::card::{self, dirs};
use server::platform::{Fs, Worker};
use server::state::{Note, State};
use server::storage::PANICS_FILE;
use server::time;
use ui::Label;

use self::record::{BYTES, Record};
use crate::app::App;
use crate::language;
use crate::period::PANIC_REST;

/// Records that stay after the log told them.
const KEPT: usize = 8;
/// Records the file holds at most.
const MOST: usize = 16;
const MOST_BYTES: u64 = (MOST * BYTES) as u64;
/// Rests before a thread gives up its turn.
const RESTS: usize = 100;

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
    /// None when `RESTS` calls of `rest` were too few.
    fn take(busy: &AtomicBool, mut rest: impl FnMut()) -> Option<Turn<'_>> {
        for _ in 0..RESTS {
            if !busy.swap(true, Ordering::Acquire) {
                return Some(Turn(busy));
            }
            rest();
        }
        None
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
pub fn keep(info: &PanicHookInfo<'_>, ending: &AtomicBool, rest: impl FnMut(), write: impl FnOnce(&[u8])) {
    // Before the slow card, so no request starts meanwhile.
    if is_screen() {
        ending.store(true, Ordering::Release);
    }
    let record = Record::of(info, THREAD.get().unwrap_or(UNNAMED));
    // Out of turn it would write over another's record.
    let Some(_turn) = Turn::take(&BUSY, rest) else { return };
    write(record.bytes());
}

/// The panics to log now, and what the card refused.
fn take_untold(sd: &dyn Fs) -> (Vec<Record>, Option<io::Error>) {
    let Some(_turn) = Turn::take(&BUSY, || thread::sleep(PANIC_REST)) else { return (Vec::new(), None) };
    let kept = match card::read_kept(sd, PANICS_FILE, MOST_BYTES) {
        Ok(bytes) => bytes,
        // Not the hook's: begun anew.
        Err(error) if error.kind() == ErrorKind::FileTooLarge => vec![0],
        Err(error) if error.kind() == ErrorKind::NotFound => return (Vec::new(), None),
        Err(error) => return (Vec::new(), Some(error)),
    };
    let mut records: Vec<Record> = kept.chunks(BYTES).filter_map(Record::read).collect();
    let is_new = |record: &&Record| record.panic().is_some_and(|panic| !panic.is_told);
    let new: Vec<Record> = records.iter().filter(is_new).cloned().collect();
    if new.is_empty() && records.len() * BYTES == kept.len() {
        return (new, None);
    }
    records.iter_mut().for_each(Record::mark_told);
    let last = records.iter().skip(records.len().saturating_sub(KEPT));
    let told: Vec<u8> = last.flat_map(|record| *record.bytes()).collect();
    let Err(error) = card::write_whole(sd, PANICS_FILE, &told) else { return (new, None) };
    // Unlike writing, removing takes no room.
    card::remove_kept(sd, PANICS_FILE).ok();
    let is_told = match card::read_kept(sd, PANICS_FILE, MOST_BYTES) {
        Ok(left) => left == told,
        Err(error) => error.kind() == ErrorKind::NotFound,
    };
    // Those still on the card wait for a later start.
    (if is_told { new } else { Vec::new() }, Some(error))
}

/// Names the crash text a former version left, once.
fn name_left(sd: &dyn Fs, state: &State) {
    let left = format!("{}/crash.txt", dirs::LOGS);
    if sd.stat(&left).is_err() {
        return;
    }
    let kept = format!("{}/crash-{}.txt", dirs::LOGS, time::file_stamp(time::now()));
    match sd.rename(&left, &kept) {
        Ok(()) => state.log(Note::crash_kept(&kept)),
        Err(error) => state.log(Note::move_item_failed(&left, &error)),
    }
}

/// Tells the log of earlier runs' panics, each once.
pub fn tell(app: &App) {
    let (sd, state) = (app.sd.clone(), app.state.clone());
    let job = move || {
        name_left(sd.as_ref(), &state);
        let (new, refused) = take_untold(sd.as_ref());
        for panic in new.iter().filter_map(Record::panic) {
            state.log(Note::panic_kept(panic.thread, panic.place, panic.version, panic.said));
        }
        if let Some(error) = refused {
            state.log(Note::panics_not_kept(&error));
        }
    };
    if let Err(error) = app.plat.spawn(Worker::Keep, Box::new(job)) {
        app.state.log(Note::worker_not_started(Worker::Keep.as_str(), &error));
    }
}

/// Panics as any code might, to try what is kept.
#[expect(clippy::panic, reason = "Debug tries a real panic")]
pub fn on_purpose() -> ! {
    panic!("{}", language::text(Label::DebugRowTestCrash))
}

#[cfg(test)]
pub(crate) mod tests;
