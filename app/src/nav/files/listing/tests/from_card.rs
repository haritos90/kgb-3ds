//! An earlier run's item counts, against the card now.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread;

use server::browse::DirStatsCache;
use server::platform::Fs;
use server::state::{Active, Job, JobEnd, Kind, Reach, Subject};
use ui::model::{FileList, Key, Tab, Top, Touch};

use crate::nav::tests::on;
use crate::tests::{Bench, SpyFs, wait_some, wait_until};
use crate::whole::FsExt;

/// Lists `/notes` with its sizes, each folder counted.
fn open_notes(bench: &mut Bench) {
    bench.nav.files.layout.has_sizes = true;
    bench.nav.files.open_folder("/notes".into());
}

/// A later run, once an earlier one counted `folders`.
fn next_run(name: &str, folders: &[(&str, usize)]) -> (Bench, Arc<SpyFs>) {
    let mut first = on(name, Tab::Files);
    for (folder, items) in folders {
        first.app.sd.mkdirs(&format!("/notes/{folder}")).unwrap();
        (0..*items).for_each(|at| add(first.app.sd.as_ref(), folder, at));
    }
    open_notes(&mut first);
    settle(&mut first);
    first.nav.keep_music_cache(&first.app);
    let spy = SpyFs::new(first.app.sd.clone());
    drop(first);
    let mut bench = Bench::on(spy.clone());
    bench.hold_clock();
    bench.app.dirs.load(spy.as_ref());
    bench.tap(Touch::Tab(Tab::Files));
    bench.screens();
    spy.clear();
    (bench, spy)
}

/// Puts one more file into `folder`.
fn add(fs: &dyn Fs, folder: &str, at: usize) {
    fs.write_all(&format!("/notes/{folder}/{at}.txt"), b"note").unwrap();
}

/// The list of `/notes`, once it is on screen.
fn list(bench: &mut Bench) -> FileList {
    let notes = |bench: &mut Bench| {
        let Top::Files(list) = bench.screens().0.body else { return None };
        (bench.nav.files.dir == "/notes").then_some(list)
    };
    wait_some(|| notes(bench), "the folder was not listed")
}

fn counts(bench: &mut Bench) -> Vec<String> {
    list(bench).rows.rows.into_iter().map(|row| row.meta).collect()
}

/// Draws until no row waits for the card.
#[track_caller]
fn settle(bench: &mut Bench) {
    wait_until(|| !list(bench).is_busy && !bench.nav.files.is_moving(), "the counts did not settle");
}

/// The folders in `/notes` listed so far, by name.
fn lists(spy: &SpyFs) -> Vec<String> {
    let calls = spy.calls().into_iter().filter(|call| call.op == "list");
    let mut names: Vec<String> = calls.filter_map(|call| call.path.strip_prefix("/notes/").map(String::from)).collect();
    names.sort_unstable();
    names
}

/// An upload elsewhere, which counts wait for.
fn writing(bench: &Bench) -> Active {
    let job = Job::new(Kind::Upload, Subject::Path("/cias/big.cia".into()));
    bench.app.state.begin(job, 1, Reach::Anywhere)
}

fn ended(bench: &Bench, kind: Kind, subject: Subject) {
    bench.app.state.begin(Job::new(kind, subject), 0, Reach::Anywhere).end(JobEnd::Done);
}

#[test]
fn a_kept_count_shows_at_once_and_the_card_corrects_it() {
    let (mut bench, spy) = next_run("files-card-corrects", &[("may", 3), ("nov", 2), ("oct", 1)]);
    // Between the runs a computer changed the card.
    add(spy.as_ref(), "may", 3);
    add(spy.as_ref(), "may", 4);
    spy.remove_file("/notes/nov/0.txt").unwrap();

    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let writing = writing(&bench);
    open_notes(&mut bench);
    assert_eq!(counts(&mut bench), ["3 items", "2 items", "1 item"], "shown before they are counted");
    assert!(list(&mut bench).is_busy);
    assert_eq!(lists(&spy), [""; 0]);

    writing.end(JobEnd::Done);
    settle(&mut bench);
    assert_eq!(counts(&mut bench), ["5 items", "1 item", "1 item"]);
    assert_eq!(lists(&spy), ["may", "nov", "oct"], "each folder is listed once");
    let screen = thread::current().id();
    assert!(
        !spy.calls().iter().any(|call| call.op == "list" && call.thread == screen),
        "counted off the screen thread"
    );

    // The next run starts from what the card said.
    bench.nav.keep_music_cache(&bench.app);
    let kept = DirStatsCache::default();
    kept.load(spy.as_ref());
    assert_eq!(["/notes/may", "/notes/nov"].map(|path| kept.direct_items(path)), [Some(5), Some(1)]);
}

#[test]
fn a_row_is_counted_once_and_only_when_it_is_on_screen() {
    let folders: Vec<String> = (0..20).map(|at| format!("f{at:02}")).collect();
    let folders: Vec<(&str, usize)> = folders.iter().map(|name| (name.as_str(), 1)).collect();
    let (mut bench, spy) = next_run("files-card-once", &folders);
    open_notes(&mut bench);
    settle(&mut bench);
    let on_screen: Vec<&str> = folders[..8].iter().map(|(name, _)| *name).collect();
    assert_eq!(lists(&spy), on_screen);

    // Down to the end and back: the others, once each.
    [Key::Down, Key::Up].into_iter().for_each(|key| {
        for _ in 0..19 {
            bench.press(key);
            settle(&mut bench);
        }
    });
    let all: Vec<&str> = folders.iter().map(|(name, _)| *name).collect();
    assert_eq!(lists(&spy), all);

    // A file into the open folder has nothing counted.
    spy.clear();
    spy.write_all("/notes/new.txt", b"new").unwrap();
    ended(&bench, Kind::Upload, Subject::Path("/notes/new.txt".into()));
    settle(&mut bench);
    bench.nav.tick(&bench.app, true);
    settle(&mut bench);
    assert_eq!(lists(&spy), [""; 0]);
    assert_eq!(spy.calls().iter().filter(|call| call.op == "list" && call.path == "/notes").count(), 1);
}

#[test]
fn a_job_has_only_the_folder_it_changed_counted() {
    let (mut bench, spy) = next_run("files-card-jobs", &[("may", 1), ("nov", 1)]);
    open_notes(&mut bench);
    settle(&mut bench);
    spy.clear();
    // Two files arrive, and the app hears of one.
    let job = Job::new(Kind::Upload, Subject::Path("/notes/may/1.txt".into()));
    let running = bench.app.state.begin(job, 0, Reach::Anywhere);
    bench.nav.tick(&bench.app, true);
    add(spy.as_ref(), "may", 1);
    add(spy.as_ref(), "may", 2);
    running.end(JobEnd::Done);
    settle(&mut bench);
    bench.nav.tick(&bench.app, true);
    settle(&mut bench);
    assert_eq!((counts(&mut bench), lists(&spy)), (vec!["3 items".into(), "1 item".into()], vec!["may".into()]));

    // A job with many files has every row counted.
    add(spy.as_ref(), "nov", 1);
    ended(&bench, Kind::Upload, Subject::InFolder { folder: "/notes/nov".into(), count: 1 });
    settle(&mut bench);
    assert_eq!(counts(&mut bench), ["3 items", "2 items"]);
}

#[test]
fn coming_back_counts_the_rows_again() {
    let (mut bench, spy) = next_run("files-card-back", &[("may", 1), ("nov", 1)]);
    open_notes(&mut bench);
    settle(&mut bench);
    bench.press(Key::A);
    wait_until(
        || {
            bench.screens();
            bench.nav.files.dir == "/notes/may"
        },
        "may did not open",
    );
    add(spy.as_ref(), "nov", 1);
    bench.press(Key::B);
    settle(&mut bench);
    assert_eq!(counts(&mut bench), ["1 item", "2 items"]);

    bench.tap(Touch::Tab(Tab::Home));
    add(spy.as_ref(), "nov", 2);
    bench.tap(Touch::Tab(Tab::Files));
    settle(&mut bench);
    assert_eq!(counts(&mut bench), ["1 item", "3 items"]);
}

#[test]
fn a_folder_without_a_time_is_counted_once_a_visit() {
    let (mut bench, spy) = next_run("files-card-timeless", &[("may", 1)]);
    [&spy.hides_times, &spy.lacks_times].into_iter().for_each(|is_on| is_on.store(true, Ordering::Relaxed));
    bench.nav.files.layout.has_dates = true;
    open_notes(&mut bench);
    settle(&mut bench);
    bench.tap(Touch::Tab(Tab::Home));
    add(spy.as_ref(), "may", 1);
    spy.clear();

    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let (hit, pause) = spy.pause_on("list", "/notes/may");
    let held = pause.hold();
    bench.tap(Touch::Tab(Tab::Files));
    wait_until(
        || {
            bench.screens();
            hit.load(Ordering::Acquire)
        },
        "may was not counted",
    );
    drop(held);
    bench.fake.workers.settle();
    assert_eq!(counts(&mut bench), ["2 items"], "the answer is kept");
    bench.fake.workers.settle();
    assert!(!list(&mut bench).is_busy);
    assert_eq!(lists(&spy), ["may"], "asked once");
}

#[test]
fn leaving_the_folder_stops_its_count() {
    let (mut bench, spy) = next_run("files-card-leave", &[("may", 1), ("nov", 1)]);
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let writing = writing(&bench);
    open_notes(&mut bench);
    list(&mut bench);
    let held = bench.fake.lane_pause.hold();
    writing.end(JobEnd::Done);
    bench.screens();
    let stop = bench.nav.files.details_cancel.clone().expect("a count under way");
    bench.nav.files.open_folder("/3ds".into());
    assert!(stop.load(Ordering::Relaxed), "stopped as another folder opens");
    drop(held);
    wait_until(
        || {
            bench.screens();
            bench.nav.files.dir == "/3ds"
        },
        "3ds did not open",
    );
    bench.fake.workers.settle();
    assert_eq!(lists(&spy), [""; 0], "stopped before a folder was listed");
}

#[test]
fn a_folder_that_cannot_be_read_shows_no_kept_count() {
    let (mut bench, spy) = next_run("files-card-unread", &[("may", 1), ("nov", 1)]);
    let writing = writing(&bench);
    open_notes(&mut bench);
    assert_eq!(counts(&mut bench), ["1 item", "1 item"]);
    spy.remove_file("/notes/nov/0.txt").unwrap();
    spy.remove_dir("/notes/nov").unwrap();
    writing.end(JobEnd::Done);
    settle(&mut bench);
    assert_eq!(counts(&mut bench), ["1 item", ""]);
    settle(&mut bench);
    assert_eq!(lists(&spy), ["may", "nov"], "asked once");
    assert_eq!(bench.app.dirs.find("/notes/nov"), None, "the old count is dropped");
}
