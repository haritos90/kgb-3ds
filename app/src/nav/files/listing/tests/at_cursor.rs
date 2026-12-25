//! The item count shown for the folder at the cursor.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use server::state::{Job, JobEnd, Kind, Reach, Subject};
use ui::model::{Bottom, Tab, Touch};

use super::renamed::renamed;
use crate::nav::tests::{on, select};
use crate::period::CURSOR_REST;
use crate::tests::{Bench, SpyFs, wait_until};
use crate::whole::FsExt;

/// Files at `/`, the cursor on `/may` with one item.
fn resting(name: &str) -> (Bench, Arc<SpyFs>) {
    let first = on(name, Tab::Files);
    let spy = SpyFs::new(first.app.sd.clone());
    drop(first);
    for path in ["/may/0.txt", "/nov/0.txt"] {
        spy.mkdirs(server::paths::parent(path)).unwrap();
        spy.write_all(path, b"note").unwrap();
    }
    let mut bench = Bench::on(spy.clone());
    bench.nav.files.layout.has_sizes = false;
    bench.tap(Touch::Tab(Tab::Files));
    bench.screens();
    select(&mut bench, "may");
    (bench, spy)
}

/// "Contains" of the folder at the cursor, `rest` after now.
fn contains(bench: &mut Bench, rest: Duration) -> Option<String> {
    let Bottom::FilePanel(panel) = bench.screens_at(Instant::now() + rest).1.body else { panic!("not FilePanel") };
    let facts = panel.item.expect("the item at the cursor").facts;
    facts.into_iter().find(|fact| fact.label == "Contains").map(|fact| fact.value)
}

/// Draws past the rest until the count shown is `wanted`.
#[track_caller]
fn wait_count(bench: &mut Bench, wanted: &str) {
    wait_until(|| contains(bench, CURSOR_REST).as_deref() == Some(wanted), "the folder was not counted");
}

fn uploaded(bench: &mut Bench, spy: &SpyFs, path: &str) {
    spy.write_all(path, b"note").unwrap();
    bench.app.state.begin(Job::new(Kind::Upload, Subject::Path(path.into())), 0, Reach::Anywhere).end(JobEnd::Done);
    bench.nav.tick(&bench.app, true);
}

fn times_counted(spy: &SpyFs) -> usize {
    spy.calls().iter().filter(|call| call.op == "list" && call.path == "/may").count()
}

#[test]
fn a_job_elsewhere_leaves_the_count_at_the_cursor() {
    let (mut bench, spy) = resting("files-cursor-elsewhere");
    wait_count(&mut bench, "1 item");
    spy.clear();
    for at in 1..4 {
        uploaded(&mut bench, &spy, &format!("/nov/{at}.txt"));
        assert_eq!(contains(&mut bench, Duration::ZERO).as_deref(), Some("1 item"));
        assert_eq!(contains(&mut bench, CURSOR_REST).as_deref(), Some("1 item"));
    }
    let subject = Subject::InFolder { folder: "/nov".into(), count: 3 };
    bench.app.state.begin(Job::new(Kind::Delete, subject), 0, Reach::Anywhere).end(JobEnd::Done);
    bench.nav.tick(&bench.app, true);
    assert_eq!(contains(&mut bench, CURSOR_REST).as_deref(), Some("1 item"));
    bench.fake.workers.settle();
    assert_eq!(times_counted(&spy), 0);
}

#[test]
fn a_job_inside_keeps_the_old_count_until_the_new_one() {
    let (mut bench, spy) = resting("files-cursor-inside");
    wait_count(&mut bench, "1 item");
    spy.clear();
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let held = bench.fake.lane_pause.hold();
    uploaded(&mut bench, &spy, "/may/1.txt");
    assert_eq!(contains(&mut bench, Duration::ZERO).as_deref(), Some("1 item"));
    assert_eq!(contains(&mut bench, CURSOR_REST).as_deref(), Some("1 item"), "being counted");
    drop(held);
    wait_count(&mut bench, "2 items");
    bench.fake.workers.settle();
    contains(&mut bench, CURSOR_REST);
    assert_eq!(times_counted(&spy), 1);
}

#[test]
fn a_folder_that_took_the_name_is_not_shown_with_the_count_of_the_first() {
    let (mut bench, spy) = resting("files-cursor-renamed");
    spy.write_all("/nov/1.txt", b"note").unwrap();
    wait_count(&mut bench, "1 item");
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let held = bench.fake.lane_pause.hold();
    renamed(&bench, &spy, "/may", "/june");
    renamed(&bench, &spy, "/nov", "/may");
    bench.nav.tick(&bench.app, true);
    assert_ne!(contains(&mut bench, Duration::ZERO).as_deref(), Some("1 item"));
    drop(held);
    wait_count(&mut bench, "2 items");
}

#[test]
fn a_count_a_job_has_overtaken_is_taken_again() {
    let (mut bench, spy) = resting("files-cursor-overtaken");
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let held = bench.fake.lane_pause.hold();
    wait_until(
        || {
            contains(&mut bench, CURSOR_REST);
            bench.nav.files.asked.is_some()
        },
        "the folder was not asked for",
    );
    drop(held);
    bench.fake.workers.settle();
    assert_eq!(times_counted(&spy), 1);
    uploaded(&mut bench, &spy, "/may/1.txt");
    wait_count(&mut bench, "2 items");
}
