//! The games searched letter by letter, on a slow card.

use std::io;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;

use server::platform::{Entry, FileRead, FileWrite, Fs, Space};
use server::storage::GAMES_INDEX_FILE;
use ui::model::StoreCheck;

use super::games::{ALL, DUSK, card_name, games_of, place, select};
use super::*;
use crate::nav::tests::answer;
use crate::tests::{Fake, GuardedFs, Pause, SlowFs, card as folder, wait_until};

/// The Games section over `card`, its readings on threads apart.
pub(super) fn gamed_on(card: &Arc<SlowFs>) -> Bench {
    let bench = Bench::on_card(card.clone(), &unchecked(), Fake::new());
    place(&bench);
    bench.list_versioned([(DUSK, 0)], Media::Sd);
    let mut bench = games_of(opened(bench));
    list(&mut bench);
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    bench
}

/// Each row's name, and the text searched for.
pub(super) fn found(bench: &mut Bench) -> (String, Vec<String>) {
    let shown = list_over_keys(bench);
    (shown.search, shown.rows.rows.into_iter().map(|row| row.name).collect())
}

#[test]
fn a_search_that_a_letter_overtakes_stops_at_its_next_read() {
    let card = SlowFs::new(folder("typing-overtaken"));
    let mut bench = gamed_on(&card);
    bench.tap(Touch::Search);
    list_over_keys(&mut bench);
    let opens = card.open_gate.calls();
    type_by_touch(&mut bench, "e");
    list(&mut bench);
    let whole = card.open_gate.calls() - opens;
    card.open_gate.close();
    type_by_touch(&mut bench, "m");
    bench.screens();
    type_by_touch(&mut bench, "b");
    bench.screens();
    let (opens, turn) = (card.open_gate.calls(), play_later::turn());
    card.open_gate.release();
    assert_eq!(found(&mut bench), ("emb".into(), vec!["Ember Quartet".into()]));
    // Other tests' lists have the rows read again.
    let again = play_later::turn().wrapping_sub(turn) as usize * whole;
    let opens = card.open_gate.calls() - opens;
    assert!((whole..=whole + again).contains(&opens), "only the newest search went on: {opens}, not {whole}");
}

/// The Games section on its own card, keys open.
fn searching(name: &str) -> Bench {
    let mut bench = gamed_on(&SlowFs::new(folder(name)));
    bench.tap(Touch::Search);
    bench
}

/// Puts `text` on the open line, letters and digits alike.
pub(super) fn put(bench: &mut Bench, text: &str) {
    bench.nav.typed(Some(text.into()));
}

const THREE: [&str; 3] = ["Amber Hollow", "Brass Lantern", "Ember Quartet"];
const WITH_B: [&str; 4] = ["Amber Hollow", "Brass Lantern", "Cobalt Rally", "Ember Quartet"];

#[test]
fn until_the_answer_comes_the_rows_read_that_match_stay_uncounted() {
    let mut bench = searching("typing-matching");
    let held = bench.fake.lane_pause.hold();
    for (letter, text, wanted) in [("b", "b", &WITH_B[..]), ("r", "br", &THREE), ("a", "bra", &THREE[1..2])] {
        type_by_touch(&mut bench, letter);
        assert_eq!(found(&mut bench), (text.into(), wanted.iter().map(|name| (*name).into()).collect()));
        assert!(list(&mut bench).counts.is_empty(), "how many there are is not known");
    }
    finish_typing(&mut bench, "bra");
    assert!(panel(&mut bench).position.is_empty(), "nor the place among them");
    drop(held);
    assert_eq!((list(&mut bench).counts, panel(&mut bench).position), (vec![1, 0, 1, 0], "1 of 1".into()));
}

#[test]
fn with_no_row_read_that_matches_the_list_says_it_loads() {
    let mut bench = searching("typing-loading");
    let held = bench.fake.lane_pause.hold();
    put(&mut bench, "game 59");
    let shown = list_over_keys(&mut bench);
    assert_eq!((shown.check, shown.rows.total), (StoreCheck::Reading, 0));
    drop(held);
    assert_eq!(found(&mut bench).1, ["Game 59"]);
}

#[test]
fn an_answer_to_the_text_so_far_shows_until_the_newest_comes() {
    let mut bench = searching("typing-so-far");
    put(&mut bench, "game 5");
    bench.screens();
    bench.fake.workers.settle_lanes(&bench.fake.lane_pause);
    let held = bench.fake.lane_pause.hold();
    put(&mut bench, "game 59");
    assert_eq!(found(&mut bench).1, ["Game 59"], "it lies past the rows read before");
    assert!(list(&mut bench).counts.is_empty());
    drop(held);
    assert_eq!(list(&mut bench).counts[0], 1);
}

#[test]
fn a_deleted_letter_keeps_the_list_until_its_answer_comes() {
    let mut bench = searching("typing-deleted");
    put(&mut bench, "game 5");
    let whole = list_over_keys(&mut bench);
    let held = bench.fake.lane_pause.hold();
    put(&mut bench, "game");
    let kept = list_over_keys(&mut bench);
    assert_eq!((&kept.rows, kept.search.as_str(), kept.counts.len()), (&whole.rows, "game", 0));
    drop(held);
    assert!(list_over_keys(&mut bench).counts[0] > whole.counts[0]);
}

#[test]
fn cancel_before_an_answer_is_back_at_the_row_at_once() {
    let mut bench = gamed_on(&SlowFs::new(folder("typing-cancel")));
    select(&mut bench, "Game 40");
    let before = list(&mut bench);
    bench.tap(Touch::Search);
    let held = bench.fake.lane_pause.hold();
    type_by_touch(&mut bench, "br");
    assert_eq!(list_over_keys(&mut bench).rows.cursor, None, "no row near the cursor matches");
    bench.press(Key::B);
    let back = list(&mut bench);
    assert_eq!((back.rows, back.counts[0]), (before.rows, ALL));
    assert_eq!(card_name(&mut bench), "Game 40");
    drop(held);
}

/// Counts index opens and reads; optionally pauses index loads.
pub(super) struct IndexSpy {
    inner: Arc<dyn Fs>,
    index_opens: Arc<AtomicUsize>,
    index_reads: Arc<AtomicUsize>,
    pub(super) load_pause: Pause,
}

struct SpyFile {
    file: Box<dyn FileRead>,
    reads: Arc<AtomicUsize>,
    load_pause: Pause,
}

impl FileRead for SpyFile {
    fn size(&self) -> u64 {
        self.file.size()
    }

    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        // Only the whole-index loader reads one large body chunk.
        if offset < 256 && buffer.len() > 1000 {
            self.load_pause.pass();
        }
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.file.read_at(offset, buffer)
    }
}

impl IndexSpy {
    fn new(inner: Arc<dyn Fs>) -> Arc<IndexSpy> {
        Arc::new(IndexSpy {
            inner,
            index_opens: Arc::new(AtomicUsize::new(0)),
            index_reads: Arc::new(AtomicUsize::new(0)),
            load_pause: Pause::default(),
        })
    }

    pub(super) fn reset(&self) {
        self.index_opens.store(0, Ordering::Relaxed);
        self.index_reads.store(0, Ordering::Relaxed);
    }

    pub(super) fn index_io(&self) -> (usize, usize) {
        (self.index_opens.load(Ordering::Relaxed), self.index_reads.load(Ordering::Relaxed))
    }
}

impl Fs for IndexSpy {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.inner.stat(path)
    }

    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.inner.list(path, each)
    }

    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        let file = self.inner.open(path)?;
        if path != GAMES_INDEX_FILE {
            return Ok(file);
        }
        self.index_opens.fetch_add(1, Ordering::Relaxed);
        Ok(Box::new(SpyFile { file, reads: self.index_reads.clone(), load_pause: self.load_pause.clone() }))
    }

    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.inner.create(path, size)
    }

    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.inner.append(path, size)
    }

    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.inner.mkdir(path)
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.inner.remove_file(path)
    }

    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.inner.remove_dir(path)
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.inner.rename(from, to)
    }

    fn space(&self) -> io::Result<Space> {
        self.inner.space()
    }
}

/// The Games section on a guarded `IndexSpy` card.
pub(super) fn spied(name: &str) -> (Arc<IndexSpy>, Bench) {
    let spy = IndexSpy::new(folder(name));
    let fake = Fake::new();
    let sd = GuardedFs::wrapping(spy.clone(), fake.guard.clone());
    let bench = Bench::on_card(sd, &unchecked(), fake);
    place(&bench);
    bench.list_versioned([(DUSK, 0)], Media::Sd);
    let mut bench = games_of(opened(bench));
    list(&mut bench);
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    (spy, bench)
}

#[test]
fn opening_keys_loads_the_index_and_closing_frees_it() {
    let (spy, mut bench) = spied("typing-memory");
    let shelf = bench.app.state.shelf();
    let index_bytes = spy.stat(GAMES_INDEX_FILE).unwrap().size as usize;
    assert_eq!(shelf.index_bytes(), 0);

    // Arm the main-thread guard across open, type, delete, close.
    bench.fake.guard.arm();
    bench.tap(Touch::Search);
    list_over_keys(&mut bench);
    assert_eq!(shelf.index_bytes(), index_bytes);

    spy.reset();
    type_by_touch(&mut bench, "b");
    assert_eq!(found(&mut bench), ("b".into(), WITH_B.map(String::from).to_vec()));
    type_by_touch(&mut bench, "r");
    assert_eq!(found(&mut bench), ("br".into(), THREE.map(String::from).to_vec()));
    type_by_touch(&mut bench, "a");
    assert_eq!(found(&mut bench), ("bra".into(), vec!["Brass Lantern".into()]));
    put(&mut bench, "br");
    assert_eq!(found(&mut bench), ("br".into(), THREE.map(String::from).to_vec()));
    assert_eq!(spy.index_io(), (0, 0), "typing and deleting read no index on card");

    // Done frees memory at once.
    answer(&mut bench, Key::A);
    assert!(typed_line(&bench).is_none());
    assert_eq!(shelf.index_bytes(), 0, "freed on Done");

    // Cancel frees memory at once.
    bench.press(Key::B);
    bench.tap(Touch::Search);
    list_over_keys(&mut bench);
    assert_eq!(shelf.index_bytes(), index_bytes);
    bench.press(Key::B);
    assert!(typed_line(&bench).is_none());
    assert_eq!(shelf.index_bytes(), 0, "freed on Cancel");

    // Leaving the line frees memory at once.
    bench.tap(Touch::Search);
    list_over_keys(&mut bench);
    assert_eq!(shelf.index_bytes(), index_bytes);
    bench.nav.leave_line(&bench.app);
    assert!(typed_line(&bench).is_none());
    assert_eq!(shelf.index_bytes(), 0, "freed on leaving line");
    bench.fake.guard.disarm();
}

#[test]
fn typing_while_the_index_loads_falls_back_to_the_card() {
    let (spy, mut bench) = spied("typing-loading-fallback");
    let shelf = bench.app.state.shelf();
    let held = spy.load_pause.hold();
    bench.tap(Touch::Search);
    bench.screens();
    wait_until(|| spy.load_pause.is_reached(), "index load paused");
    assert_eq!(shelf.index_bytes(), 0);

    // Search works on the card while the index still loads.
    spy.reset();
    type_by_touch(&mut bench, "b");
    wait_until(
        || {
            let Top::Store(shown) = bench.screens().0.body else { return false };
            shown.search == "b" && !shown.counts.is_empty()
        },
        "card fallback answer",
    );
    assert!(spy.index_io().0 > 0, "fell back to card index");
    assert_eq!(shelf.index_bytes(), 0);

    // Once the load finishes, further letters scan memory alone.
    drop(held);
    list_over_keys(&mut bench);
    assert!(shelf.index_bytes() > 0);
    spy.reset();
    type_by_touch(&mut bench, "r");
    assert_eq!(found(&mut bench), ("br".into(), THREE.map(String::from).to_vec()));
    assert_eq!(spy.index_io(), (0, 0), "now scans memory alone");
}

#[test]
fn a_refused_index_allocation_falls_back_to_the_card_quietly() {
    let (spy, mut bench) = spied("typing-oom");
    bench.nav.store.games.index.limit = Some(0);
    let shelf = bench.app.state.shelf();
    let begun = Begun::from_now(&bench);
    bench.tap(Touch::Search);
    list_over_keys(&mut bench);
    assert!(begun.is(&bench, 1), "index load was tried once");
    assert_eq!(shelf.index_bytes(), 0);
    // Further frames do not retry a refused allocation.
    let after = Begun::from_now(&bench);
    bench.screens();
    bench.screens();
    assert!(after.is(&bench, 0), "no retry loop after refusal");

    spy.reset();
    type_by_touch(&mut bench, "bra");
    let shown = list_over_keys(&mut bench);
    assert_eq!(shown.check, StoreCheck::Current);
    assert_eq!(shown.rows.rows.iter().map(|row| row.name.as_str()).collect::<Vec<_>>(), ["Brass Lantern"]);
    assert!(spy.index_io().0 > 0, "card search ran without index");
    assert_eq!(bench.toast(), None);
}

#[test]
fn closing_keys_stops_an_unfinished_index_load_and_keeps_nothing() {
    let (spy, mut bench) = spied("typing-close-midload");
    let shelf = bench.app.state.shelf();
    let held = spy.load_pause.hold();
    bench.tap(Touch::Search);
    bench.screens();
    wait_until(|| spy.load_pause.is_reached(), "index load paused");
    bench.press(Key::B);
    drop(held);
    list(&mut bench);
    assert_eq!(shelf.index_bytes(), 0, "dropped result after keys closed");
}
