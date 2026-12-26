//! A name that went from one folder to another.

use std::fs::File;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, UNIX_EPOCH};

use server::platform::Fs;
use server::state::{Job, JobEnd, Kind, Reach, Subject};
use ui::model::{Tab, Top, Touch};

use crate::language;
use crate::nav::tests::on;
use crate::tests::{Bench, SpyFs, root, wait_some, wait_until};
use crate::whole::FsExt;

const FIRST: u64 = 1_600_000_000;
const SECOND: u64 = 1_700_000_000;

/// Renames `from` as another client of the server would.
pub(super) fn renamed(bench: &Bench, spy: &SpyFs, from: &str, to: &str) {
    spy.rename(from, to).unwrap();
    server::files::note_renames(spy, &bench.app.state, &[(from.into(), to.into())]);
}

/// Puts `items` notes into the new `folder`, all `written` then.
fn save(test: &str, spy: &SpyFs, folder: &str, items: usize, written: u64) {
    spy.mkdirs(folder).unwrap();
    let notes: Vec<String> = (0..items).map(|at| format!("{folder}/{at}.txt")).collect();
    notes.iter().for_each(|note| spy.write_all(note, b"note").unwrap());
    for path in notes.iter().map(String::as_str).chain([folder]) {
        let file = File::open(root(test).join(path.trim_start_matches('/'))).unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_secs(written)).unwrap();
    }
}

/// `open` with sizes and dates, beside two saves in `/notes`.
fn two_saves(test: &str, open: &str) -> (Bench, Arc<SpyFs>) {
    let spy = SpyFs::new(on(test, Tab::Files).app.sd.clone());
    save(test, &spy, "/notes/Save", 1, FIRST);
    save(test, &spy, "/notes/Save new", 2, SECOND);
    spy.hides_times.store(true, Ordering::Relaxed);
    let mut bench = Bench::on(spy.clone());
    bench.hold_clock();
    bench.app.update_settings(|settings| settings.files.has_dates = true);
    (bench.nav.files.layout.has_dates, bench.nav.files.layout.has_sizes) = (true, true);
    bench.tap(Touch::Tab(Tab::Files));
    bench.nav.files.open_folder(open.into());
    wait_until(
        || {
            bench.screens();
            bench.nav.files.dir == open
        },
        "the folder did not open",
    );
    (bench, spy)
}

/// The size and date shown for `name`.
fn row(bench: &mut Bench, name: &str) -> Option<(String, String)> {
    let Top::Files(list) = bench.screens().0.body else { return None };
    list.rows.rows.into_iter().find(|row| row.name == name).map(|row| (row.meta, row.date))
}

/// The same once nothing is read any more.
#[track_caller]
fn settled(bench: &mut Bench, name: &str) -> (String, String) {
    let is_busy = |bench: &mut Bench| {
        let Top::Files(list) = bench.screens().0.body else { return true };
        list.is_busy || bench.nav.files.is_moving()
    };
    wait_until(|| !is_busy(bench), "the rows were not read");
    row(bench, name).expect("the row is listed")
}

fn both_renamed(bench: &Bench, spy: &SpyFs) {
    renamed(bench, spy, "/notes/Save", "/notes/Save old");
    renamed(bench, spy, "/notes/Save new", "/notes/Save");
}

fn ended(bench: &Bench, kind: Kind, path: &str) {
    bench.app.state.begin(Job::new(kind, Subject::Path(path.into())), 0, Reach::Anywhere).end(JobEnd::Done);
}

#[test]
fn a_name_another_folder_took_shows_nothing_of_the_first() {
    let (mut bench, spy) = two_saves("files-renamed-row", "/notes");
    let (old, new) = (settled(&mut bench, "Save"), settled(&mut bench, "Save new"));
    assert_eq!((old.0.as_str(), new.0.as_str()), ("1 item", "2 items"));
    assert_ne!(old.1, new.1);

    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let (hit, pause) = spy.pause_on("list", "/notes/Save");
    let held = pause.hold();
    both_renamed(&bench, &spy);
    wait_until(|| row(&mut bench, "Save old").is_some() && hit.load(Ordering::Acquire), "the row was not asked for");
    let pending = || language::PENDING.to_string();
    assert_eq!(row(&mut bench, "Save"), Some((pending(), pending())));
    drop(held);
    assert_eq!((settled(&mut bench, "Save"), settled(&mut bench, "Save old")), (new, old));
}

/// Dates of the changed `Save`: early, at last, and expected.
fn dates_around_the_list(test: &str, change: impl Fn(&Bench, &SpyFs)) -> [String; 3] {
    let (mut bench, spy) = two_saves(test, "/notes");
    let new = settled(&mut bench, "Save new").1;
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let (hit, pause) = spy.pause_on("list", "/notes");
    let held = pause.hold();
    change(&bench, &spy);
    let is_read = |(items, date): &(String, String)| items == "2 items" && date != language::PENDING;
    let early = wait_some(
        || row(&mut bench, "Save").filter(|shown| is_read(shown) && hit.load(Ordering::Acquire)),
        "the row was not read",
    );
    drop(held);
    [early.1, settled(&mut bench, "Save").1, new]
}

#[test]
fn a_row_read_before_the_new_list_has_no_former_date() {
    let [early, last, new] = dates_around_the_list("files-renamed-early", both_renamed);
    assert_eq!((&early, &last), (&new, &new));

    let test = "files-made-anew-early";
    let [early, last, new] = dates_around_the_list(test, |bench, spy| {
        spy.remove_file("/notes/Save/0.txt").unwrap();
        spy.remove_dir("/notes/Save").unwrap();
        ended(bench, Kind::Delete, "/notes/Save");
        save(test, spy, "/notes/Save", 2, SECOND);
        ended(bench, Kind::NewFolder, "/notes/Save");
    });
    assert_eq!((&early, &last), (&new, &new));
}

#[test]
fn a_burst_of_jobs_leaves_no_former_date() {
    let (mut bench, spy) = two_saves("files-renamed-burst", "/notes");
    let new = settled(&mut bench, "Save new");
    both_renamed(&bench, &spy);
    (0..34).for_each(|at| ended(&bench, Kind::Upload, &format!("/other/{at}.bin")));
    assert_eq!(settled(&mut bench, "Save"), new);
}

#[test]
fn an_open_folder_another_one_replaced_shows_no_former_date() {
    let (mut bench, spy) = two_saves("files-renamed-open", "/notes/Save");
    let old = settled(&mut bench, "0.txt");
    both_renamed(&bench, &spy);
    let new = settled(&mut bench, "0.txt");
    assert_eq!(new.0, old.0);
    assert_ne!(new.1, old.1);
    assert!(row(&mut bench, "1.txt").is_some());
}
