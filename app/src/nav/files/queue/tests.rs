//! One press's packages reach the installer together.

use std::sync::atomic::Ordering;

use server::state::{Job, Kind, Reach, Subject};
use ui::model::{Key, Tab};

use crate::nav::confirm::tests::{drawn, drawn_above};
use crate::nav::files::counting::tests::{GAME, asked, holding, named};
use crate::nav::tests::{confirm, on, pass_guard, prompt};
use crate::tests::{Bench, wait_until};

#[test]
fn packages_the_queue_has_no_room_for_stay_marked_and_are_told_once() {
    let files = named(&(0..130).map(|n| GAME + n * 0x100).collect::<Vec<_>>());
    let mut bench = holding("beyond-queue", &files);
    let installer = bench.app.installer().unwrap();
    let held = installer.hold().unwrap();
    asked(&mut bench, &files);
    confirm(&mut bench);
    let refused = prompt(&mut bench);
    assert_eq!((refused.title.as_str(), refused.name.as_str()), ("Cannot install", "2 items"));
    let mut marked: Vec<&String> = bench.nav.files.manager.marked.iter().collect();
    marked.sort();
    assert_eq!(marked, ["p128.cia", "p129.cia"]);
    assert_eq!(bench.app.state.transfers().len(), 128);
    bench.app.state.cancel_installs(true);
    drop(held);
}

#[test]
fn one_press_starts_one_lane_for_all_its_packages() {
    let files = named(&(0..40).map(|n| GAME + n * 0x100).collect::<Vec<_>>());
    let lanes = |bench: &Bench| bench.fake.lane_spawns.load(Ordering::Relaxed);
    let names = |bench: &Bench| {
        let listed = bench.app.state.transfers();
        listed.iter().map(|row| row.job().subject.text(ui::Language::DEFAULT.locale())).collect::<Vec<_>>()
    };
    let wanted: Vec<String> = files.iter().map(|(name, _)| name.clone()).collect();
    for (test, is_waiting) in [("one-lane", false), ("one-lane-waiting", true)] {
        let mut bench = holding(test, &files);
        let installer = bench.app.installer().unwrap();
        let held = installer.hold().unwrap();
        asked(&mut bench, &files);
        let long = is_waiting.then(|| {
            let job = Job::new(Kind::Delete, Subject::Path("/big".into()));
            let long = bench.app.state.begin(job, 0, Reach::Anywhere);
            long.transfer.set_long(true);
            long
        });
        let before = lanes(&bench);
        confirm(&mut bench);
        assert_eq!(lanes(&bench) - before, 1, "{test}");
        assert!(bench.nav.files.manager.marked.is_empty(), "{test}");
        if long.is_some() {
            drop(long);
            // No thread is free: they wait on.
            bench.fake.is_full.store(true, Ordering::Relaxed);
            bench.nav.files.pump(&bench.app);
            assert_eq!(names(&bench), wanted);
            assert!(bench.app.refusals.take_toast().is_none());
            bench.fake.is_full.store(false, Ordering::Relaxed);
            let before = lanes(&bench);
            bench.nav.files.pump(&bench.app);
            assert_eq!(lanes(&bench) - before, 1, "{test}: once they start");
        }
        assert_eq!(names(&bench), wanted, "{test}");
        assert!(bench.app.state.transfers().iter().all(|row| row.job().kind == Kind::Queued), "{test}");
        bench.app.state.cancel_installs(true);
        drop(held);
    }
}

#[test]
fn packages_that_find_no_thread_stay_marked_and_are_told_once() {
    let files = named(&[GAME, GAME + 0x100, GAME + 0x200]);
    let mut bench = holding("no-lane", &files);
    asked(&mut bench, &files);
    let logged = |bench: &Bench| bench.app.state.with_log_since(0, |since| since.lines.count());
    let before = logged(&bench);
    bench.fake.is_full.store(true, Ordering::Relaxed);
    confirm(&mut bench);
    assert_eq!(bench.nav.files.manager.marked.len(), 3);
    assert!(bench.app.refusals.take_toast().is_some() && bench.app.state.transfers().is_empty());
    assert_eq!(logged(&bench) - before, 1);
}

#[test]
fn packages_stay_listed_until_the_installer_has_them() {
    let files = named(&[GAME, GAME + 0x100]);
    let mut bench = holding("listed-until-queued", &files);
    let installer = bench.app.installer().unwrap();
    let held = installer.hold().unwrap();
    asked(&mut bench, &files);
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let hold = bench.fake.lane_pause.hold();
    confirm(&mut bench);
    let rows = bench.app.state.transfers();
    assert!(rows.len() == 2 && rows.iter().all(|row| row.is_queued()));
    rows[0].cancel();
    drop(hold);
    let is_queued = |bench: &Bench| bench.app.state.with_transfers(|rows| rows.iter().any(|row| row.is_queued()));
    wait_until(|| !is_queued(&bench), "the installer never took them");
    assert_eq!(bench.app.state.transfers().len(), 1, "a cancelled one stays out");
    bench.app.state.cancel_installs(true);
    drop(held);
}

#[test]
fn a_delete_on_screen_and_its_stop_name_how_its_file_ends() {
    let name = "Harbor Lights - The Keeper of the Northern Road (Europe) (Rev 12).cci";
    let mut bench = on("stop-long-name", Tab::Files);
    let job = Job::new(Kind::Delete, Subject::Path(format!("/{name}")));
    let long = bench.app.state.begin(job, 0, Reach::Anywhere);
    bench.nav.files.watch(long.transfer.clone(), name.into());
    let card = drawn_above(&mut bench, "Harbor");
    pass_guard(&mut bench);
    bench.press(Key::X);
    let asked = drawn(&mut bench, "Harbor");
    let shown = [card, asked].concat();
    assert!(shown.len() == 2 && shown.iter().all(|text| text.ends_with("12).cci")), "{shown:?}");
}
