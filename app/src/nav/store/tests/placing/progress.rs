//! What a press shows at once, and an install's progress.

use std::sync::atomic::{AtomicBool, Ordering};

use server::toast::Toast;
use ui::model::{JobDetail, JobLine, JobList, Kind as JobKind, Stage, StoreRow, TitleLine};

use super::removals::paused;
use super::*;

/// The Store's first row and its card, one frame on.
fn shown(bench: &mut Bench) -> (StoreRow, Option<Line>) {
    let (top, bottom) = bench.screens();
    let Top::Store(mut list) = top.body else { panic!("not the Store's list") };
    let Bottom::StorePanel(panel) = bottom.body else { panic!("not the app's card") };
    let Some(StoreItem::App(app)) = panel.item else { panic!("not the app's card") };
    (list.rows.rows.swap_remove(0), app.doing)
}

/// What row and card say while no byte moves.
fn doing(bench: &mut Bench) -> Option<Line> {
    let (row, card) = shown(bench);
    assert_eq!(row.doing, card);
    card
}

fn queued() -> Line {
    Line::new("Queued", Tone::Muted)
}

/// Home's list, one frame on.
fn jobs(bench: &mut Bench) -> JobList {
    bench.tap(Touch::Tab(Tab::Home));
    let Bottom::Home(home) = bench.screens().1.body else { panic!("not Home") };
    home.jobs
}

/// Home's open job.
fn open_job(bench: &mut Bench) -> JobDetail {
    let open = jobs(bench).lines.into_iter().find_map(|line| match line {
        JobLine::Open(detail) => Some(*detail),
        JobLine::Job(_) | JobLine::Section { .. } => None,
    });
    open.expect("an open job")
}

/// Runs `label` while the worker that queues it is held.
fn press_unqueued(bench: &mut Bench, label: &str, then: impl FnOnce(&mut Bench)) {
    option(bench, label);
    prompt(bench);
    let held = bench.fake.lane_pause.hold();
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    answer(bench, Key::Y);
    bench.fake.lanes_apart.store(false, Ordering::Relaxed);
    assert!(bench.app.store_runs().is_empty(), "the worker is held");
    then(bench);
    drop(held);
    bench.fake.workers.settle();
    assert!(!bench.app.store_runs().is_empty(), "queued");
}

#[test]
fn an_install_shows_on_every_screen_before_a_worker_queues_it() {
    let mut bench = placed("store-at-once", &[lantern("")], &[]);
    let ((site, go), link) = (paused(b"new"), format!("{WEB}/lantern.3dsx"));
    bench.fake.host.sites.serve(&link, site);
    assert_eq!(doing(&mut bench), None);
    press_unqueued(&mut bench, "Install", |bench| {
        assert_eq!(doing(bench), Some(queued()));
        let row = jobs(bench).lines.iter().find_map(JobLine::job).cloned().expect("a row");
        assert_eq!((row.kind, row.name.as_str()), (JobKind::Queued, "Lantern Sync"));
        bench.tap(Touch::Tab(Tab::Homebrew));
    });
    // By its first download the waiting row has gone.
    wait_until(|| bench.fake.host.sites.asked().contains(&link), "the download");
    assert_eq!(bench.app.state.transfer_count(), 1, "one row for one install");
    go.store(true, Ordering::Release);
    finish(&mut bench);
    assert_eq!(doing(&mut bench), None);
    let row = jobs(&mut bench).lines.iter().find_map(JobLine::job).cloned().expect("a row");
    assert_eq!((row.note.as_str(), row.tone, row.is_over), ("OK", Tone::Good, true));
}

#[test]
fn a_refused_install_leaves_no_row_while_another_tab_shows() {
    let mut bench = placed("store-refused-unseen", &[lantern("")], &[("lantern.3dsx", b"new")]);
    option(&mut bench, "Install");
    prompt(&mut bench);
    let held = bench.fake.lane_pause.hold();
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    answer(&mut bench, Key::Y);
    bench.tap(Touch::Tab(Tab::Home));
    assert!(bench.app.state.is_writing(), "the row waits, and HOME with it");
    bench.fake.is_full.store(true, Ordering::Relaxed);
    assert!(bench.app.refusals.take_toast().is_none());
    drop(held);
    // Nothing is drawn, and no second goes by.
    bench.fake.workers.settle();
    let raised = bench.app.refusals.take_toast().expect("a toast");
    assert_eq!((raised.toast, raised.values), (Toast::NotStarted, vec!["no thread free".to_string()]));
    assert_eq!((bench.app.state.transfer_count(), bench.app.state.is_writing()), (0, false));
    assert!(bench.app.store_runs().iter().all(|run| run.is_ended()));
}

/// The first title's row in Titles, one frame on.
fn title_doing(bench: &mut Bench) -> Option<Line> {
    let Top::Titles(list) = bench.screens().0.body else { panic!("not Titles") };
    let rows = list.rows.rows.into_iter().filter_map(|line| match line {
        TitleLine::Title(row) => Some(row.doing),
        TitleLine::Section { .. } => None,
    });
    rows.flatten().next()
}

#[test]
fn an_update_shows_in_its_titles_row_at_once() {
    let mut anvil_package = package();
    anvil_package[TITLE_ID_AT..][..8].copy_from_slice(&ANVIL.to_be_bytes());
    let mut bench = placed("store-at-once-title", &[anvil()], &[("anvil.cia", &anvil_package)]);
    relist(&bench, &[app(ANVIL, "2.3.0")]);
    settle(&mut bench);
    press_unqueued(&mut bench, "Update", |bench| {
        bench.tap(Touch::Tab(Tab::Titles));
        assert_eq!(title_doing(bench), Some(queued()));
    });
    finish(&mut bench);
    assert_eq!(title_doing(&mut bench), None);
}

#[test]
fn a_second_press_says_that_the_install_already_runs() {
    let mut bench = placed("store-second-press", &[lantern("")], &[("lantern.3dsx", b"new")]);
    press_unqueued(&mut bench, "Install", |bench| {
        bench.app.refusals.take_toast();
        let refused = |bench: &mut Bench| {
            assert_eq!(asked(bench), None);
            let raised = bench.app.refusals.take_toast().expect("a toast");
            assert_eq!((raised.toast, raised.values), (Toast::NotStarted, vec!["already running".to_string()]));
        };
        option(bench, "Install");
        refused(bench);
        bench.press(Key::B);
        option(bench, "Details");
        bench.press(Key::A);
        refused(bench);
        bench.press(Key::B);
        bench.press(Key::B);
    });
    finish(&mut bench);
    assert_eq!(bench.app.state.finished_installs().len(), 1);
}

#[test]
fn a_run_tells_its_step_and_share_and_no_time_while_it_asks() {
    // The run asks before it deletes a folder with files.
    let folder = "/3ds/old-lantern";
    let mut bench = placed("store-steps", &[with_steps(&[step("rmdir", &["directory", folder])])], &[]);
    bench.app.sd.mkdirs(folder).unwrap();
    bench.app.sd.write_all(&format!("{folder}/notes.txt"), b"mine").unwrap();
    let go = Arc::new(AtomicBool::new(false));
    let site = Site::Paused { bytes: vec![7; 200_000], at: 100_000, go: go.clone() };
    bench.fake.host.sites.serve(&format!("{WEB}/lantern.3dsx"), site);
    run(&mut bench, "Install");
    let is_downloading = |line: Option<Line>| line.is_some_and(|line| line.text.starts_with("Downloading"));
    // The row alone: bytes arrive before the card is read.
    wait_until(|| is_downloading(shown(&mut bench).0.doing), "the download");
    bench.tap(Touch::Tab(Tab::Home));
    go.store(true, Ordering::Release);
    question(&mut bench);
    let asking = Some(Line::new("Needs your answer", Tone::Warn));
    wait_until(|| bench.nav.store.doing("Lantern Sync") == asking, "the question");
    let job = open_job(&mut bench);
    assert_eq!((job.row.note.as_str(), job.row.tone, job.stage), ("Needs your answer", Tone::Warn, Stage::Asking));
    assert_eq!((job.left, job.share), (None, Some(99)), "never whole, and no time left");
    let Bottom::Home(home) = bench.screens().1.body else { panic!("not Home") };
    assert_eq!(home.summary, "-- left in all");
    bench.app.cancel(server::state::Which::Every, Source::Console);
    finish(&mut bench);
}
