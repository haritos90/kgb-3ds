//! Card watcher state transitions and non-blocking worker guard.

use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use server::platform::{Fs, Media, Threads, Title, Worker};

use super::*;
use crate::tests::{Gate, card};

const GAME: u64 = 0x0004_0000_0012_3400;

/// Runs card jobs on a real thread, optionally refusing spawns.
#[derive(Default)]
struct Runner {
    refuse: AtomicBool,
    spawns: AtomicUsize,
}

impl Threads for Runner {
    #[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
    fn spawn(&self, _worker: Worker, work: Box<dyn FnOnce() + Send>) -> io::Result<()> {
        if self.refuse.load(Ordering::Relaxed) {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        self.spawns.fetch_add(1, Ordering::AcqRel);
        let _ = std::thread::spawn(move || {
            let _ = catch_unwind(AssertUnwindSafe(work));
        });
        Ok(())
    }
}

fn wait_until(done: impl Fn() -> bool, what: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn ctr_read(fs: Arc<dyn Fs>) -> CardRead {
    let title = Title { id: GAME, media: Some(Media::GameCard), name: "Cart".into(), ..Title::default() };
    CardRead { inserted: Inserted { slot: Slot::Ctr, title: Some(title), meta: None }, files: Some(fs) }
}

/// A look at the slot, then the work it left.
fn poll(
    watcher: &CardWatcher,
    probe: impl FnOnce() -> Slot,
    read: impl FnOnce(Slot) -> io::Result<CardRead>,
    on_title: impl FnMut(Option<Title>),
    on_note: impl FnOnce(Note),
) {
    watcher.look(probe);
    if watcher.has_work.load(Ordering::Acquire) {
        watcher.work(read, on_title, on_note);
    }
}

#[test]
fn inserting_and_removing_ctr_card_updates_stamp_files_and_title_list() {
    let watcher = CardWatcher::default();
    let fs = card("card-ctr-cycle");
    let mut titles = Vec::new();
    let mut notes = Vec::new();

    // Empty poll does nothing.
    poll(&watcher, || Slot::Empty, |_| panic!(), |title| titles.push(title), |note| notes.push(note));
    assert_eq!(watcher.stamp(), 0);
    assert!(watcher.game_card().is_none());
    assert!(watcher.files().current().is_none());

    // CTR card inserted and read.
    let mut reads = 0;
    poll(
        &watcher,
        || Slot::Ctr,
        |kind| {
            assert_eq!(kind, Slot::Ctr);
            reads += 1;
            Ok(ctr_read(fs.clone()))
        },
        |title| titles.push(title),
        |note| notes.push(note),
    );
    assert_eq!(reads, 1);
    assert_eq!(watcher.stamp(), 2);
    assert_eq!(watcher.game_card().and_then(|card| card.title.as_ref().map(|title| title.id)), Some(GAME));
    assert!(watcher.files().current().is_some());
    assert_eq!(titles.len(), 1);
    assert_eq!(titles[0].as_ref().map(|title| title.id), Some(GAME));

    // Polling again with the same card does not reread.
    poll(&watcher, || Slot::Ctr, |_| panic!("already read"), |title| titles.push(title), |note| notes.push(note));
    assert_eq!(watcher.stamp(), 2);

    // Removing the card clears state and notifies the title list.
    poll(&watcher, || Slot::Empty, |_| panic!(), |title| titles.push(title), |note| notes.push(note));
    assert_eq!(watcher.stamp(), 3);
    assert!(watcher.game_card().is_none());
    assert!(watcher.files().current().is_none());
    assert_eq!(titles.len(), 2);
    assert!(titles[1].is_none());
    assert!(notes.is_empty());
}

#[test]
fn read_retries_show_unread_and_log_once_on_final_failure() {
    let watcher = CardWatcher::default();
    let mut titles = Vec::new();
    let mut notes = Vec::new();

    for try_index in 1..READ_TRIES {
        poll(
            &watcher,
            || Slot::Ctr,
            |_| Err(io::Error::from(io::ErrorKind::InvalidData)),
            |title| titles.push(title),
            |note| notes.push(note),
        );
        assert!(watcher.game_card().is_none(), "unread before final try {try_index}");
        assert!(notes.is_empty());
    }

    // Final failure marks the card unread and logs once.
    let before_stamp = watcher.stamp();
    poll(
        &watcher,
        || Slot::Ctr,
        |_| Err(io::Error::from(io::ErrorKind::InvalidData)),
        |title| titles.push(title),
        |note| notes.push(note),
    );
    assert_eq!(notes.len(), 1);
    assert_eq!(watcher.stamp(), before_stamp + 1);
    let unread = watcher.game_card().expect("unread card placeholder");
    assert_eq!(unread.slot, Slot::Ctr);
    assert!(unread.title.is_none());
    assert!(titles.is_empty());

    // Subsequent polls do not retry or log again.
    poll(&watcher, || Slot::Ctr, |_| panic!("must stop after READ_TRIES"), |_| {}, |note| notes.push(note));
    assert_eq!(notes.len(), 1);
}

#[test]
fn twl_card_and_slot_swap_clear_old_title_and_files() {
    let watcher = CardWatcher::default();
    let fs = card("card-swap");
    let mut titles = Vec::new();
    poll(&watcher, || Slot::Ctr, |_| Ok(ctr_read(fs.clone())), |title| titles.push(title), |_| {});
    assert_eq!(titles.len(), 1);

    // Direct CTR-to-TWL swap drops old title and files.
    poll(
        &watcher,
        || Slot::Twl,
        |kind| {
            assert_eq!(kind, Slot::Twl);
            Ok(CardRead { inserted: Inserted { slot: Slot::Twl, title: None, meta: None }, files: None })
        },
        |title| titles.push(title),
        |_| {},
    );
    assert_eq!(titles.len(), 2);
    assert!(titles[1].is_none());
    assert!(watcher.files().current().is_none());
    assert_eq!(watcher.game_card().map(|card| card.slot), Some(Slot::Twl));
}

#[test]
fn the_card_is_read_apart_once_and_again_after_a_refusal_or_a_panic() {
    let watcher = Arc::new(CardWatcher::default());
    let runner = Runner::default();
    let gate = Arc::new(Gate::open());
    gate.close();

    // An empty slot starts no thread.
    watcher.look(|| Slot::Empty);
    assert!(!watcher.watch(&runner, |_| panic!("nothing to read")));

    // A refused thread leaves the card for the next look.
    watcher.look(|| Slot::Ctr);
    runner.refuse.store(true, Ordering::Relaxed);
    assert!(!watcher.watch(&runner, |_| panic!()));
    assert!(!watcher.working.load(Ordering::Acquire));
    runner.refuse.store(false, Ordering::Relaxed);

    // So does a panic.
    watcher.look(|| Slot::Ctr);
    assert!(watcher.watch(&runner, |_| panic!("simulated card panic")));
    wait_until(|| !watcher.working.load(Ordering::Acquire), "panic left working set");

    watcher.look(|| Slot::Ctr);
    let (read_gate, fs) = (gate.clone(), card("card-watch-guard"));
    let started = watcher.watch(&runner, move |card| {
        card.work(
            |_| {
                read_gate.pass();
                Ok(ctr_read(fs))
            },
            |_| {},
            |_| {},
        );
    });
    assert!(started);
    wait_until(|| gate.calls() == 1, "card worker never began to read");

    // Looks go on during the read and start no other.
    for _ in 0..3 {
        watcher.look(|| Slot::Ctr);
        assert!(!watcher.watch(&runner, |_| panic!("a second reader ran")));
    }
    assert_eq!(runner.spawns.load(Ordering::Acquire), 2);

    gate.release();
    wait_until(|| watcher.game_card().is_some(), "card read never finished");
    wait_until(|| !watcher.working.load(Ordering::Acquire), "worker flag stayed set");
    watcher.look(|| Slot::Ctr);
    assert!(!watcher.watch(&runner, |_| panic!("the card is read already")));
}
