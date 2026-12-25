//! A name that went from one folder to another.

use std::fs::File;
use std::sync::atomic::Ordering;
use std::time::{Duration, UNIX_EPOCH};

use server::platform::Fs;
use ui::model::{Tab, Top, Touch};

use crate::language;
use crate::nav::tests::on;
use crate::tests::{Bench, SpyFs, root, wait_until};
use crate::whole::FsExt;

/// Renames `from` as another client of the server would.
pub(super) fn renamed(bench: &Bench, spy: &SpyFs, from: &str, to: &str) {
    spy.rename(from, to).unwrap();
    server::files::note_renames(spy, &bench.app.state, &[(from.into(), to.into())]);
}

/// The item count and date shown for `name`.
fn row(bench: &mut Bench, name: &str) -> Option<(String, String)> {
    let Top::Files(list) = bench.screens().0.body else { return None };
    let is_open = bench.nav.files.dir == "/notes";
    list.rows.rows.into_iter().find(|row| is_open && row.name == name).map(|row| (row.meta, row.date))
}

/// Draws until `name` is shown as the card has it.
#[track_caller]
fn wait_row(bench: &mut Bench, name: &str, items: &str) -> String {
    let mut date = String::new();
    wait_until(
        || {
            let Some((meta, shown)) = row(bench, name) else { return false };
            date = shown;
            meta == items && date != language::PENDING
        },
        "the row was not read",
    );
    date
}

#[test]
fn a_name_another_folder_took_shows_nothing_of_the_first() {
    let test = "files-renamed-row";
    let first = on(test, Tab::Files);
    let spy = SpyFs::new(first.app.sd.clone());
    drop(first);
    for (folder, items, written) in [("Save", 1, 1_600_000_000), ("Save new", 2, 1_700_000_000)] {
        spy.mkdirs(&format!("/notes/{folder}")).unwrap();
        (0..items).for_each(|at| spy.write_all(&format!("/notes/{folder}/{at}.txt"), b"note").unwrap());
        let folder = File::open(root(test).join("notes").join(folder)).unwrap();
        folder.set_modified(UNIX_EPOCH + Duration::from_secs(written)).unwrap();
    }
    spy.hides_times.store(true, Ordering::Relaxed);
    let mut bench = Bench::on(spy.clone());
    bench.hold_clock();
    bench.app.update_settings(|settings| settings.files.has_dates = true);
    (bench.nav.files.layout.has_dates, bench.nav.files.layout.has_sizes) = (true, true);
    bench.tap(Touch::Tab(Tab::Files));
    bench.nav.files.open_folder("/notes".into());
    let (old, new) = (wait_row(&mut bench, "Save", "1 item"), wait_row(&mut bench, "Save new", "2 items"));
    assert_ne!(old, new);

    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let (hit, pause) = spy.pause_on("list", "/notes/Save");
    let held = pause.hold();
    renamed(&bench, &spy, "/notes/Save", "/notes/Save old");
    renamed(&bench, &spy, "/notes/Save new", "/notes/Save");
    wait_until(|| row(&mut bench, "Save old").is_some() && hit.load(Ordering::Acquire), "the row was not asked for");
    let pending = || language::PENDING.to_string();
    assert_eq!(row(&mut bench, "Save"), Some((pending(), pending())));
    drop(held);
    assert_eq!(wait_row(&mut bench, "Save", "2 items"), new);
    assert_eq!(wait_row(&mut bench, "Save old", "1 item"), old);
}
