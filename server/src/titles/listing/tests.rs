use super::console::{GAME, OTHER, SYSTEM, UPDATE, build, console};
use super::*;

fn stages(listing: &Listing) -> Vec<(u64, Stage)> {
    listing.with(|titles| titles.iter().map(|title| (title.id, title.stage)).collect()).unwrap_or_default()
}

fn names(listing: &Listing) -> Vec<String> {
    listing.with(|titles| titles.iter().map(|title| title.name.clone()).collect()).unwrap_or_default()
}

/// Takes every waiting reading, as the reader does.
fn read_all(listing: &Listing, source: &dyn TitleSource) {
    listing.check_facts(None);
    while let Some(task) = listing.next() {
        let found = match task.stage {
            Stage::Named => Found::Named(source.named(&task.build).ok()),
            _ => Found::Details { details: source.details(&task.build), installed: Some(1), starts: None },
        };
        assert!(listing.take(&task, found));
    }
}

#[test]
fn the_list_is_published_before_any_file_is_read() {
    let console = console();
    let listing = Listing::new(1);
    assert!(listing.with(<[Title]>::len).is_none() && !listing.is_listed_now());
    let listed = listing.list(console.as_ref(), None).unwrap();
    assert_eq!(listed, Some(Listed { titles: 3, kept: 0 }));
    assert!(console.reads.locked().is_empty());
    assert_eq!(stages(&listing), [(GAME, Stage::Listed), (UPDATE, Stage::Listed), (SYSTEM, Stage::Listed)]);
    assert_eq!((listing.reading(), listing.turn(), listing.list(console.as_ref(), None).unwrap()), (3, 1, None));
}

#[test]
fn names_come_first_and_each_reading_changes_its_row_alone() {
    let console = console();
    let listing = Listing::new(1);
    listing.list(console.as_ref(), None).unwrap();
    let (stamp, turn) = (listing.stamp(), listing.turn());
    let task = listing.next().unwrap();
    assert_eq!((task.build.id, task.stage), (GAME, Stage::Named));
    assert!(listing.take(&task, Found::Named(console.named(&task.build).ok())));
    assert_eq!(names(&listing), [console.name(GAME), String::new(), String::new()]);
    assert_eq!((listing.stamp(), listing.turn()), (stamp + 1, turn));
    let order: Vec<(u64, Stage)> = std::iter::from_fn(|| {
        let task = listing.next()?;
        let found = match task.stage {
            Stage::Named => Found::Named(None),
            _ => Found::Details { details: Details::default(), installed: None, starts: None },
        };
        listing.take(&task, found).then_some((task.build.id, task.stage))
    })
    .collect();
    let detailed = [GAME, UPDATE, SYSTEM].map(|id| (id, Stage::Detailed));
    assert_eq!(order, [(UPDATE, Stage::Named), (SYSTEM, Stage::Named)].into_iter().chain(detailed).collect::<Vec<_>>());
    listing.check_facts(None);
    assert_eq!((listing.reading(), listing.finish()), (0, true));
}

#[test]
fn a_reading_for_a_row_that_moved_on_is_dropped() {
    let console = console();
    let listing = Listing::new(1);
    listing.list(console.as_ref(), None).unwrap();
    let task = listing.next().unwrap();
    console.install(build(GAME, Media::Sd, 0));
    listing.touch(console.as_ref(), GAME, Media::Sd);
    assert!(!listing.take(&task, Found::Named(console.named(&task.build).ok())));
    assert_eq!(stages(&listing)[0], (GAME, Stage::Listed));
    let again = listing.next().unwrap();
    assert!(again.build == task.build && again != task);
    let late = Found::Details { details: Details::default(), installed: None, starts: None };
    assert!(!listing.take(&Task { stage: Stage::Detailed, ..again }, late));
}

#[test]
fn an_install_a_removal_and_a_card_touch_one_row() {
    let console = console();
    let listing = Listing::new(1);
    listing.list(console.as_ref(), None).unwrap();
    read_all(&listing, console.as_ref());
    let before = names(&listing);
    let turn = listing.turn();
    console.install(build(OTHER, Media::Sd, 0));
    listing.touch(console.as_ref(), OTHER, Media::Sd);
    assert_eq!(listing.turn(), turn + 1);
    assert_eq!(names(&listing), [&before[..], &[String::new()]].concat());
    assert_eq!((listing.reading(), listing.next().map(|task| task.build.id)), (1, Some(OTHER)));
    read_all(&listing, console.as_ref());
    console.install(build(UPDATE, Media::Sd, 2080));
    listing.touch(console.as_ref(), UPDATE, Media::Sd);
    assert_eq!(stages(&listing)[1], (UPDATE, Stage::Listed));
    assert_eq!(names(&listing)[0], before[0]);
    read_all(&listing, console.as_ref());
    console.remove(GAME);
    listing.touch(console.as_ref(), GAME, Media::Sd);
    assert_eq!(stages(&listing).iter().map(|(id, _)| *id).collect::<Vec<_>>(), [UPDATE, SYSTEM, OTHER]);
    let reads = console.reads.locked().len();
    let card = Title { id: GAME, name: "On the card".into(), ..Title::default() };
    listing.set_card(Some(card));
    assert_eq!(stages(&listing).last(), Some(&(GAME, Stage::Detailed)));
    assert_eq!((listing.next(), listing.reading()), (None, 0));
    listing.set_card(None);
    assert_eq!((stages(&listing).len(), console.reads.locked().len()), (3, reads));
}

#[test]
fn a_card_read_before_the_list_stays_after_it() {
    let console = console();
    let listing = Listing::new(1);
    listing.set_card(Some(Title { id: OTHER, ..Title::default() }));
    assert!(listing.with(<[Title]>::len).is_none());
    listing.list(console.as_ref(), None).unwrap();
    assert_eq!(stages(&listing).last(), Some(&(OTHER, Stage::Detailed)));
    listing.forget();
    listing.list(console.as_ref(), None).unwrap();
    assert_eq!(stages(&listing).len(), 4);
}

#[test]
fn a_refresh_lists_again_and_rereads_every_title() {
    let console = console();
    let listing = Listing::new(1);
    listing.list(console.as_ref(), None).unwrap();
    read_all(&listing, console.as_ref());
    listing.forget();
    assert!(listing.with(<[Title]>::len).is_none());
    assert_eq!(listing.list(console.as_ref(), None).unwrap(), Some(Listed { titles: 3, kept: 0 }));
    assert!(names(&listing).iter().all(String::is_empty));
    read_all(&listing, console.as_ref());
    assert_eq!(console.reads_of(Stage::Named), [GAME, UPDATE, SYSTEM, GAME, UPDATE, SYSTEM]);
}

#[test]
fn one_reader_at_a_time_and_none_while_idle() {
    let console = console();
    let listing = Listing::new(1);
    assert!(listing.wants_reader_now() && listing.claim());
    assert!(!listing.claim() && !listing.wants_reader_now());
    listing.list(console.as_ref(), None).unwrap();
    assert!(!listing.finish(), "rows wait, the reader goes on");
    read_all(&listing, console.as_ref());
    assert!(listing.finish() && !listing.wants_reader_now() && !listing.claim());
    console.install(build(OTHER, Media::Sd, 0));
    listing.touch(console.as_ref(), OTHER, Media::Sd);
    assert!(listing.claim());
    listing.pause();
    assert_eq!((listing.claim(), listing.reading(), listing.waiting()), (false, 0, 1));
    listing.touch(console.as_ref(), OTHER, Media::Sd);
    assert!(listing.claim());
    listing.release();
    assert!(listing.claim());
}

#[test]
fn a_touch_before_the_first_list_waits_for_it() {
    let console = console();
    let listing = Listing::new(1);
    listing.touch(console.as_ref(), GAME, Media::Sd);
    assert_eq!(listing.turn(), 0);
    listing.list(console.as_ref(), None).unwrap();
    assert_eq!(stages(&listing).len(), 3);
}

struct BlockingSource {
    inner: Arc<console::Console>,
    entered: std::sync::mpsc::Sender<()>,
    release: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

impl BlockingSource {
    fn pause(&self) {
        if let Some(wait) = self.release.locked().take() {
            self.entered.send(()).ok();
            wait.recv().ok();
        }
    }
}

impl TitleSource for BlockingSource {
    fn builds(&self) -> io::Result<Vec<Build>> {
        let rows = self.inner.builds();
        self.pause();
        rows
    }

    fn build(&self, id: u64, media: Media) -> Option<Build> {
        let row = self.inner.build(id, media);
        self.pause();
        row
    }

    fn named(&self, build: &Build) -> io::Result<crate::platform::Named> {
        self.inner.named(build)
    }

    fn details(&self, build: &Build) -> Details {
        self.inner.details(build)
    }
}

struct BlockingFs {
    inner: crate::host::HostFs,
    entered: std::sync::mpsc::Sender<()>,
    release: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

impl BlockingFs {
    fn pause(&self) {
        if let Some(wait) = self.release.locked().take() {
            self.entered.send(()).unwrap();
            wait.recv().unwrap();
        }
    }
}

impl Fs for BlockingFs {
    fn list(&self, path: &str, each: &mut dyn FnMut(crate::platform::Entry) -> bool) -> io::Result<()> {
        self.inner.list(path, each)
    }

    fn stat(&self, path: &str) -> io::Result<crate::platform::Entry> {
        self.pause();
        self.inner.stat(path)
    }

    fn open(&self, path: &str) -> io::Result<Box<dyn crate::platform::FileRead>> {
        self.pause();
        self.inner.open(path)
    }

    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn crate::platform::FileWrite>> {
        self.pause();
        self.inner.create(path, size)
    }

    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn crate::platform::FileWrite>> {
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

    fn space(&self) -> io::Result<crate::platform::Space> {
        self.inner.space()
    }
}

#[test]
fn recheck_is_lock_free_and_only_wakes_with_forwarders() {
    let console = console();
    let listing = Listing::new(1);
    listing.list(console.as_ref(), None).unwrap();
    read_all(&listing, console.as_ref());
    assert!(listing.finish());
    // Holding the mutex proves recheck never locks it.
    let held = listing.held.locked();
    listing.recheck();
    drop(held);
    assert!(!listing.wants_reader_now() && !listing.claim());
    listing.check_games(None);
    listing.held.locked().titles[0].starts = Some(forwarder::starts("/roms/nds/game.nds".into()));
    assert!(!listing.wants_reader_now());
    listing.recheck();
    assert!(listing.wants_reader_now() && listing.claim());
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn held_is_not_locked_across_source_or_fs_io() {
    use std::path::PathBuf;
    use std::sync::mpsc;

    let console = console();
    let listing = Arc::new(Listing::new(1));
    let (enter_tx, enter_rx) = mpsc::channel();
    let (go_tx, go_rx) = mpsc::channel();
    let source =
        Arc::new(BlockingSource { inner: console.clone(), entered: enter_tx, release: Mutex::new(Some(go_rx)) });
    let worker = {
        let (listing, source) = (listing.clone(), source.clone());
        std::thread::spawn(move || listing.list(source.as_ref(), None).unwrap())
    };
    enter_rx.recv().unwrap();
    listing.recheck();
    assert!(!listing.is_listed_now());
    assert!(listing.with_now(<[Title]>::len).is_none());
    go_tx.send(()).unwrap();
    worker.join().unwrap();
    read_all(&listing, console.as_ref());

    let (enter_tx, enter_rx) = mpsc::channel();
    let (go_tx, go_rx) = mpsc::channel();
    let source =
        Arc::new(BlockingSource { inner: console.clone(), entered: enter_tx, release: Mutex::new(Some(go_rx)) });
    let worker = {
        let (listing, source) = (listing.clone(), source.clone());
        std::thread::spawn(move || listing.touch(source.as_ref(), GAME, Media::Sd))
    };
    enter_rx.recv().unwrap();
    listing.recheck();
    assert_eq!(listing.with_now(<[Title]>::len), Some(3));
    go_tx.send(()).unwrap();
    worker.join().unwrap();
    read_all(&listing, console.as_ref());

    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/listing-unit/keep-io");
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(root.join("3ds/kgb")).unwrap();
    let (enter_tx, enter_rx) = mpsc::channel();
    let (go_tx, go_rx) = mpsc::channel();
    let fs = Arc::new(BlockingFs {
        inner: crate::host::HostFs::new(&root).unwrap(),
        entered: enter_tx,
        release: Mutex::new(Some(go_rx)),
    });
    let worker = {
        let (listing, fs) = (listing.clone(), fs.clone());
        std::thread::spawn(move || listing.keep(fs.as_ref()).unwrap())
    };
    enter_rx.recv().unwrap();
    listing.recheck();
    assert_eq!(listing.with_now(<[Title]>::len), Some(3));
    go_tx.send(()).unwrap();
    worker.join().unwrap();
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn touch_during_listed_is_not_lost() {
    use std::sync::mpsc;

    let console = console();
    let listing = Arc::new(Listing::new(1));
    let (enter_tx, enter_rx) = mpsc::channel();
    let (go_tx, go_rx) = mpsc::channel();
    let source =
        Arc::new(BlockingSource { inner: console.clone(), entered: enter_tx, release: Mutex::new(Some(go_rx)) });
    let list_job = {
        let (listing, source) = (listing.clone(), source.clone());
        std::thread::spawn(move || listing.list(source.as_ref(), None).unwrap())
    };
    enter_rx.recv().unwrap();
    assert!(!listing.is_listed_now());
    console.install(build(OTHER, Media::Sd, 0));
    let (start_tx, start_rx) = mpsc::channel();
    let (done_tx, done_rx) = mpsc::channel();
    let touch_job = {
        let (listing, console) = (listing.clone(), console.clone());
        std::thread::spawn(move || {
            start_tx.send(()).ok();
            listing.touch(console.as_ref(), OTHER, Media::Sd);
            done_tx.send(()).ok();
        })
    };
    start_rx.recv().unwrap();
    assert!(done_rx.recv_timeout(std::time::Duration::from_millis(20)).is_err());
    go_tx.send(()).unwrap();
    list_job.join().unwrap();
    touch_job.join().unwrap();
    assert_eq!(
        stages(&listing),
        [(GAME, Stage::Listed), (UPDATE, Stage::Listed), (SYSTEM, Stage::Listed), (OTHER, Stage::Listed)]
    );
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn forget_during_listed_discards_stale_rows_and_rereads() {
    use std::path::PathBuf;
    use std::sync::mpsc;

    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/listing-unit/forget-race");
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(root.join("3ds/kgb")).unwrap();
    let fs = Arc::new(crate::host::HostFs::new(&root).unwrap());
    let console = console();
    let seed = Listing::new(1);
    seed.list(console.as_ref(), Some(fs.as_ref())).unwrap();
    read_all(&seed, console.as_ref());
    seed.keep(fs.as_ref()).unwrap();

    let listing = Arc::new(Listing::new(1));
    let (enter_tx, enter_rx) = mpsc::channel();
    let (go_tx, go_rx) = mpsc::channel();
    let source =
        Arc::new(BlockingSource { inner: console.clone(), entered: enter_tx, release: Mutex::new(Some(go_rx)) });
    let list_job = {
        let (listing, source, fs) = (listing.clone(), source.clone(), fs.clone());
        std::thread::spawn(move || listing.list(source.as_ref(), Some(fs.as_ref())).unwrap())
    };
    enter_rx.recv().unwrap();
    console.install(build(OTHER, Media::Sd, 0));
    listing.forget();
    go_tx.send(()).unwrap();
    let listed = list_job.join().unwrap();
    assert_eq!(listed, Some(Listed { titles: 4, kept: 0 }));
    assert_eq!(
        stages(&listing),
        [(GAME, Stage::Listed), (UPDATE, Stage::Listed), (SYSTEM, Stage::Listed), (OTHER, Stage::Listed)]
    );
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn concurrent_touch_and_forget_do_not_publish_stale_build() {
    use std::sync::mpsc;

    let console = console();
    let listing = Arc::new(Listing::new(1));
    listing.list(console.as_ref(), None).unwrap();
    read_all(&listing, console.as_ref());

    let (enter_tx, enter_rx) = mpsc::channel();
    let (go_tx, go_rx) = mpsc::channel();
    let source =
        Arc::new(BlockingSource { inner: console.clone(), entered: enter_tx, release: Mutex::new(Some(go_rx)) });
    let first = {
        let (listing, source) = (listing.clone(), source.clone());
        std::thread::spawn(move || listing.touch(source.as_ref(), GAME, Media::Sd))
    };
    enter_rx.recv().unwrap();
    console.remove(GAME);
    let (start_tx, start_rx) = mpsc::channel();
    let (done_tx, done_rx) = mpsc::channel();
    let second = {
        let (listing, console) = (listing.clone(), console.clone());
        std::thread::spawn(move || {
            start_tx.send(()).ok();
            listing.touch(console.as_ref(), GAME, Media::Sd);
            done_tx.send(()).ok();
        })
    };
    start_rx.recv().unwrap();
    assert!(done_rx.recv_timeout(std::time::Duration::from_millis(20)).is_err());
    go_tx.send(()).unwrap();
    first.join().unwrap();
    second.join().unwrap();
    assert_eq!(stages(&listing).iter().map(|(id, _)| *id).collect::<Vec<_>>(), [UPDATE, SYSTEM]);

    console.install(build(GAME, Media::Sd, 0));
    listing.touch(console.as_ref(), GAME, Media::Sd);
    let (enter_tx, enter_rx) = mpsc::channel();
    let (go_tx, go_rx) = mpsc::channel();
    let source =
        Arc::new(BlockingSource { inner: console.clone(), entered: enter_tx, release: Mutex::new(Some(go_rx)) });
    let stale = {
        let (listing, source) = (listing.clone(), source.clone());
        std::thread::spawn(move || listing.touch(source.as_ref(), GAME, Media::Sd))
    };
    enter_rx.recv().unwrap();
    listing.forget();
    go_tx.send(()).unwrap();
    stale.join().unwrap();
    assert!(!listing.is_listed_now());
    assert!(listing.with(<[Title]>::len).is_none());
}
