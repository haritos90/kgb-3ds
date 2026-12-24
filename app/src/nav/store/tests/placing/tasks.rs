//! Work under way: what it withholds and leaves.

use std::io;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use server::platform::{Entry, FileRead, FileWrite, Space};

use super::*;
use crate::nav::store::work::MOST_READINGS;

/// Holds the first move or delete of `path` until `go`.
struct HeldFs {
    inner: Arc<dyn Fs>,
    path: &'static str,
    met: AtomicUsize,
    go: AtomicBool,
}

impl HeldFs {
    fn hold(&self, path: &str) {
        if path == self.path && self.met.fetch_add(1, Ordering::AcqRel) == 0 {
            wait_until(|| self.go.load(Ordering::Acquire), "the word to go on");
        }
    }
}

impl Fs for HeldFs {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.inner.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.inner.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.inner.open(path)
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
        self.hold(path);
        self.inner.remove_file(path)
    }
    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.hold(path);
        self.inner.remove_dir(path)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.hold(from);
        self.inner.rename(from, to)
    }
    fn space(&self) -> io::Result<Space> {
        self.inner.space()
    }
}

/// Lantern installed, its removal held at `path`.
fn removing(test: &str, path: &'static str) -> (Bench, Arc<HeldFs>) {
    let sd = crate::tests::card(test);
    let held = Arc::new(HeldFs { inner: sd, path, met: AtomicUsize::new(1), go: AtomicBool::new(false) });
    let mut bench = placed_over(held.clone(), &[lantern("")], &[("lantern.3dsx", b"new")], &unchecked());
    run(&mut bench, "Install");
    finish(&mut bench);
    option(&mut bench, "Remove");
    prompt(&mut bench);
    held.met.store(0, Ordering::Release);
    bench.fake.workers_apart.store(true, Ordering::Relaxed);
    answer(&mut bench, Key::Y);
    bench.fake.workers_apart.store(false, Ordering::Relaxed);
    wait_until(|| held.met.load(Ordering::Acquire) > 0, "the removal's turn");
    (bench, held)
}

/// Options' two rows after Details.
fn first_rows(bench: &mut Bench) -> Vec<(String, String)> {
    bench.press(Key::A);
    let menu = menu(bench);
    bench.press(Key::B);
    pairs(&menu)[1..3].iter().map(|(name, why)| ((*name).to_string(), (*why).to_string())).collect()
}

#[test]
fn an_app_being_removed_offers_neither_install_nor_remove() {
    let (mut bench, held) = removing("store-removing", LANTERN);
    let rows = first_rows(&mut bench);
    assert!(rows.iter().all(|(_, why)| why == "Queued"), "{rows:?}");
    for label in rows.iter().map(|(name, _)| name) {
        option(&mut bench, label);
        assert_eq!(asked(&mut bench), None, "{label}");
        bench.press(Key::B);
    }
    held.go.store(true, Ordering::Release);
    finish(&mut bench);
    assert_eq!((standing(&mut bench), on_card(&bench, LANTERN)), (Standing::Absent, None));
}

#[test]
fn remove_goes_though_the_note_is_written_after_the_job() {
    let (mut bench, held) = removing("store-removed-late", "/3ds/lantern");
    // The job ended; the note is still to change.
    settle(&mut bench);
    settle(&mut bench);
    held.go.store(true, Ordering::Release);
    let has_note = |bench: &Bench| !bench.app.store_opener().open().unwrap().noted().unwrap().installed.is_empty();
    wait_until(|| !has_note(&bench), "the note's change");
    let is_gone = |bench: &mut Bench| {
        settle(bench);
        first_rows(bench).iter().all(|(name, _)| name != "Remove")
    };
    wait_until(|| is_gone(&mut bench), "Remove's end");
}

/// Presses Y on the open sheet while no worker starts.
fn confirm_unseen(bench: &mut Bench) {
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    answer(bench, Key::Y);
    bench.fake.lanes_apart.store(false, Ordering::Relaxed);
}

#[test]
fn an_app_is_queued_once_however_slow_the_worker() {
    let mut bench = placed("store-queued-once", &[lantern("")], &[("lantern.3dsx", b"new")]);
    option(&mut bench, "Install");
    prompt(&mut bench);
    let pause = bench.fake.lane_pause.clone();
    let held = pause.lock().unwrap();
    confirm_unseen(&mut bench);
    assert_eq!(first_rows(&mut bench)[0], ("Install".into(), "Queued".into()));
    option(&mut bench, "Install");
    assert_eq!(asked(&mut bench), None);
    bench.press(Key::B);
    drop(held);
    wait_until(|| !bench.app.store_runs().is_empty(), "the install");
    finish(&mut bench);
    assert_eq!(bench.app.state.finished_installs().len(), 1);
    assert_ne!(first_rows(&mut bench)[0].1, "Queued", "it may be installed again");
}

#[test]
fn a_sheet_waits_for_no_reading_of_a_closed_one() {
    let mut bench = placed("store-closed", &[lantern("")], &[("lantern.3dsx", b"new")]);
    let pause = bench.fake.lane_pause.clone();
    let held = pause.lock().unwrap();
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    option(&mut bench, "Install");
    asked(&mut bench);
    bench.press(Key::B);
    bench.fake.lanes_apart.store(false, Ordering::Relaxed);
    let before = bench.fake.asked.lock().unwrap().len();
    option(&mut bench, "Install");
    assert!(prompt(&mut bench).confirm.is_some());
    // However many are closed, few read at once.
    bench.press(Key::B);
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    for _ in 0..5 {
        option(&mut bench, "Install");
        asked(&mut bench);
        bench.press(Key::B);
    }
    assert_eq!(bench.nav.store.work.readings(), MOST_READINGS);
    drop(held);
    assert_eq!(bench.fake.asked.lock().unwrap().len(), before + 1);
}
