use server::state::{Active, FinishedJob, Job, JobEnd, Kind as JobKind, Reach, Subject, Unfinished};
use ui::model::{Bottom, HomeControls, Key, Tab, Touch};

use super::*;
use crate::nav::Flow;
use crate::nav::tests::{on, pass_guard};
use crate::period::RATE_STEP;
use crate::tests::{Bench, wait_until};

fn upload(bench: &Bench, name: &str, total: u64) -> Active {
    bench.app.state.begin(Job::new(JobKind::Upload, Subject::Name(name.into())), total, Reach::Anywhere)
}

fn ended(bench: &Bench, name: &str) {
    upload(bench, name, 1).end(JobEnd::Done);
}

fn kept(id: &str) -> Unfinished {
    let link = format!("http://192.168.1.20/{id}.cia");
    Unfinished { id: id.into(), full: Some(link.clone()), link, name: format!("{id}.cia"), held: 1, total: 2, size: 2 }
}

fn controls(bench: &mut Bench) -> HomeControls {
    let Bottom::Home(controls) = bench.screens().1.body else { panic!("not the first tab") };
    controls
}

/// The open job's name; none while none is selected.
fn selected(bench: &mut Bench) -> Option<String> {
    let lines = controls(bench).jobs.lines;
    lines.iter().find_map(|line| if let JobLine::Open(open) = line { Some(open.row.name.clone()) } else { None })
}

/// What a tap on the row named `name` hands on.
fn row(bench: &mut Bench, name: &str) -> Touch {
    let lines = controls(bench).jobs.lines;
    let row = lines.iter().filter_map(JobLine::job).find(|row| row.name == name);
    Touch::Row(row.unwrap_or_else(|| panic!("{name} is not in view")).id)
}

/// The selected line, headings counted.
fn line(bench: &mut Bench) -> usize {
    bench.screens();
    bench.nav.home.jobs.at.expect("a selected job")
}

#[test]
fn finished_jobs_alone_are_listed_with_none_selected_until_a_key_or_tap() {
    let mut bench = on("jobs-finished", Tab::Home);
    ["old.zip", "mid.zip", "new.zip"].into_iter().for_each(|name| ended(&bench, name));
    assert_eq!(selected(&mut bench), None);
    assert!(!controls(&mut bench).has_options && !bench.screens().0.names(Key::A));
    bench.press(Key::A);
    assert!(!bench.nav.home.has_options(), "A opened something");
    bench.press(Key::Down);
    assert_eq!(selected(&mut bench).as_deref(), Some("new.zip"), "Down takes the first");
    bench.nav.home.enter();
    bench.press(Key::Up);
    assert_eq!(selected(&mut bench).as_deref(), Some("old.zip"), "Up takes the last");
}

#[test]
fn a_job_that_starts_is_selected_unless_the_player_chose_another() {
    let mut bench = on("jobs-start", Tab::Home);
    ended(&bench, "old.zip");
    let first = upload(&bench, "first.zip", 1);
    assert_eq!(selected(&mut bench).as_deref(), Some("first.zip"));
    let second = upload(&bench, "second.zip", 1);
    let tapped = row(&mut bench, "old.zip");
    bench.tap(tapped);
    let third = upload(&bench, "third.zip", 1);
    assert_eq!(selected(&mut bench).as_deref(), Some("old.zip"), "the player's own choice stays");
    drop((first, second, third));
}

#[test]
fn the_selection_follows_its_job_into_another_section() {
    let mut bench = on("jobs-follow", Tab::Home);
    let (first, second) = (upload(&bench, "first.cia", 1), upload(&bench, "second.cia", 1));
    assert_eq!((selected(&mut bench).as_deref(), line(&mut bench)), (Some("first.cia"), 1));
    bench.press(Key::Down);
    assert_eq!((selected(&mut bench).as_deref(), line(&mut bench)), (Some("second.cia"), 2));
    first.end(JobEnd::Done);
    assert_eq!((selected(&mut bench).as_deref(), line(&mut bench)), (Some("second.cia"), 1));
    second.end(JobEnd::Done);
    assert_eq!((selected(&mut bench).as_deref(), line(&mut bench)), (Some("second.cia"), 1), "under Done now");
}

#[test]
fn left_and_right_page_the_list_past_headings_and_stop_at_its_ends() {
    let mut bench = on("jobs-page", Tab::Home);
    // Lines: heading, six running, heading, eight queued.
    let running: Vec<_> = (0..6).map(|i| upload(&bench, &format!("run{i}.cia"), 1)).collect();
    let waiting = |i| Job::new(JobKind::Upload, Subject::Name(format!("wait{i}.cia")));
    let queued: Vec<_> = (0..8).map(|i| bench.app.state.queue(waiting(i), Reach::Anywhere)).collect();
    let keys = [Key::Right, Key::Right, Key::Right, Key::Left, Key::Left, Key::Left];
    let lines = keys.map(|key| {
        bench.press(key);
        line(&mut bench)
    });
    // Landing on the queued heading, line 7, takes line 8.
    assert_eq!(lines, [8, 14, 15, 9, 3, 1]);
    bench.press(Key::Down);
    assert_eq!(line(&mut bench), 2, "Down goes on from where the page left it");
    drop((running, queued));
}

#[test]
fn a_tap_selects_the_job_it_was_made_on_though_the_list_has_moved() {
    let mut bench = on("jobs-tap-moved", Tab::Home);
    let first = upload(&bench, "first.cia", 1);
    let second = upload(&bench, "second.cia", 1);
    let third = upload(&bench, "third.cia", 1);
    let tapped = row(&mut bench, "third.cia");
    // Every row below moves up before the finger lifts.
    first.end(JobEnd::Done);
    bench.tap(tapped);
    assert_eq!(selected(&mut bench).as_deref(), Some("third.cia"));
    assert!(!bench.nav.home.has_options(), "one tap opened the Options");
    drop((second, third));
}

#[test]
fn a_tap_on_a_job_that_is_gone_acts_on_no_other() {
    let mut bench = on("jobs-tap-gone", Tab::Home);
    ["B2", "A1"].into_iter().for_each(|id| bench.app.state.list_unfinished(kept(id)));
    let tapped = row(&mut bench, "A1.cia");
    bench.app.state.take_unfinished("A1").unwrap();
    bench.tap(tapped);
    assert!(selected(&mut bench).is_none() && !bench.nav.home.has_options());
}

#[test]
fn a_second_tap_on_the_open_job_does_what_a_does() {
    let mut bench = on("jobs-tap-twice", Tab::Home);
    let (first, second) = (upload(&bench, "first.cia", 1), upload(&bench, "second.cia", 1));
    for _ in 0..2 {
        assert!(!bench.nav.home.has_options());
        let tapped = row(&mut bench, "second.cia");
        bench.tap(tapped);
    }
    assert!(bench.nav.home.has_options());
    drop((first, second));
}

#[test]
fn a_drag_scrolls_the_open_job_away_and_a_key_brings_the_next_one_into_view() {
    let mut bench = on("jobs-drag", Tab::Home);
    (0..30).for_each(|i| ended(&bench, &format!("{i}.zip")));
    bench.press(Key::Down);
    let height = controls(&mut bench).jobs.height;
    bench.tap(Touch::Scroll(height));
    let dragged = controls(&mut bench).jobs;
    assert_eq!(dragged.offset, height - JOBS_WINDOW.rows as i32, "to the end, no further");
    assert!(selected(&mut bench).is_none(), "the open job is out of view");
    bench.press(Key::Down);
    assert_eq!(selected(&mut bench).as_deref(), Some("28.zip"), "the one after it");
    assert!(controls(&mut bench).jobs.offset < dragged.offset);
}

#[test]
fn a_on_a_job_dragged_out_of_sight_only_brings_it_back() {
    let mut bench = on("jobs-unseen", Tab::Home);
    let running = upload(&bench, "running.cia", 1);
    (0..30).for_each(|i| ended(&bench, &format!("{i}.zip")));
    bench.screens();
    bench.tap(Touch::Scroll(400));
    assert_eq!(selected(&mut bench), None);
    bench.press(Key::A);
    assert_eq!(selected(&mut bench).as_deref(), Some("running.cia"));
    assert!(!bench.nav.home.has_options());
    bench.press(Key::A);
    assert!(bench.nav.home.has_options());
    // A short drag leaves its name in view.
    bench.press(Key::B);
    bench.tap(Touch::Scroll(JOB_HEADING_HEIGHT));
    bench.screens();
    bench.press(Key::A);
    assert!(bench.nav.home.has_options());
    drop(running);
}

#[test]
fn down_and_a_tap_reach_each_of_two_rows_alike_in_every_way() {
    let mut bench = on("jobs-alike", Tab::Home);
    let made = |path: &str| FinishedJob::done(Job::new(JobKind::NewFolder, Subject::Path(path.into())));
    ["/oldest", "/roms", "/between", "/roms"].into_iter().for_each(|path| bench.app.state.finish_job(made(path)));
    let mut reached = || {
        bench.press(Key::Down);
        line(&mut bench)
    };
    assert_eq!([reached(), reached(), reached(), reached()], [1, 2, 3, 4]);
    let rows: Vec<usize> = controls(&mut bench).jobs.lines.iter().filter_map(JobLine::job).map(|row| row.id).collect();
    bench.tap(Touch::Row(rows[2]));
    assert_eq!(line(&mut bench), 3);
}

#[test]
fn every_selected_job_is_in_view_whole() {
    let mut bench = on("jobs-in-view", Tab::Home);
    let running: Vec<_> = (0..3).map(|i| upload(&bench, &format!("run{i}.cia"), 1)).collect();
    (0..20).for_each(|i| ended(&bench, &format!("{i}.zip")));
    for key in [Key::Down, Key::Up] {
        for _ in 0..24 {
            bench.press(key);
            bench.screens();
            let jobs = &bench.nav.home.jobs;
            let (heights, at) = (jobs.heights(), jobs.at.unwrap());
            let top: i32 = heights[..at].iter().sum();
            let bottom = jobs.offset + JOBS_WINDOW.rows as i32;
            assert!(top >= jobs.offset && top + heights[at] <= bottom, "{key:?}: line {at}");
        }
    }
    drop(running);
}

#[test]
fn the_time_left_is_one_jobs_own_or_every_byte_at_the_speed_of_all() {
    let mut bench = on("jobs-left", Tab::Home);
    assert_eq!(controls(&mut bench).summary, "Nothing running");
    let first = upload(&bench, "first.cia", 1000);
    assert_eq!(controls(&mut bench).summary, "-- left in all", "no speed is known yet");
    let waiting = bench.app.state.begin_queued("next.cia", 5000);
    wait_until(|| first.transfer.started().elapsed() >= RATE_STEP, "time to tell a speed by");
    first.transfer.add_done(200);
    let shown = controls(&mut bench).summary;
    let rate = first.transfer.steady_rate().unwrap();
    let wanted = (5800.0 / rate).ceil() as u64;
    // It counts down by what passes between two looks.
    let is_near = |shown: &str| {
        let most = first.transfer.started().elapsed().as_secs() + 1;
        (0..=most).any(|passed| shown == format!("{} left in all", clock(wanted.saturating_sub(passed))))
    };
    assert!(is_near(&shown), "{shown}, {rate} a second");
    // Items beside bytes: no speed covers both.
    let folder = Job::new(JobKind::Delete, Subject::Path("/old".into()));
    let delete = bench.app.state.begin(folder, 3, Reach::Anywhere);
    delete.transfer.set_counts_items(true);
    assert_eq!(controls(&mut bench).summary, "-- left in all");
    // What is stopping moves no more bytes.
    delete.transfer.cancel();
    let shown = controls(&mut bench).summary;
    assert!(is_near(&shown), "{shown}");
    waiting.transfer.cancel();
    first.transfer.cancel();
    assert_eq!(controls(&mut bench).summary, "-- left in all");
    drop((waiting, delete));
}

#[test]
fn when_done_answers_a_touch_or_the_options_only_while_a_job_runs_or_waits() {
    let mut bench = on("jobs-when-done", Tab::Home);
    ended(&bench, "old.zip");
    assert!(!controls(&mut bench).when_done.is_enabled);
    bench.tap(Touch::WhenDone);
    assert!(controls(&mut bench).picker.is_none(), "nothing is left to follow");
    let job = upload(&bench, "game.cia", 1);
    assert!(controls(&mut bench).when_done.is_enabled);
    bench.tap(Touch::WhenDone);
    assert!(controls(&mut bench).picker.is_some());
    // The open list takes B, which would stop the server.
    bench.press(Key::B);
    assert!(controls(&mut bench).picker.is_none() && bench.nav.ask.is_none());
    bench.press(Key::A);
    let Bottom::Grid(grid) = bench.screens().1.body else { panic!("not the Options") };
    let at = grid.cells.iter().position(|cell| cell.label == "When done").expect("the choice");
    pass_guard(&mut bench);
    assert!(matches!(bench.tap(Touch::Row(at)), Flow::Stay));
    assert!(controls(&mut bench).picker.is_some(), "from the Options too");
    drop(job);
}
