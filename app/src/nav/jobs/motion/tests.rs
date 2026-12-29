use std::time::{Duration, Instant};

use server::config::Settings;
use server::failure::Failure;
use server::state::{Active, Job, JobEnd, Kind as JobKind, Reach, Subject};
use ui::model::{Bottom, HomeControls, JobLine, JobList, Key, Tab, Tone, Touch};
use ui::pace::{Frames, Pace};
use ui::screens::{JOB_HEADING_HEIGHT, JOB_ROW_HEIGHT, JOBS_WINDOW};

use crate::nav::tests::on;
use crate::period::{ACTIVE_HOLD, FRAME, SLIDE, SLIDE_STEP};
use crate::tests::{Bench, answered};

fn upload(bench: &Bench, name: &str) -> Active {
    bench.app.state.begin(Job::new(JobKind::Upload, Subject::Name(name.into())), 100, Reach::Anywhere)
}

fn ended(bench: &Bench, name: &str) {
    upload(bench, name).end(JobEnd::Done);
}

fn home_at(bench: &mut Bench, now: Instant) -> HomeControls {
    let Bottom::Home(controls) = bench.screens_at(now).1.body else { panic!("not Home") };
    controls
}

fn list_at(bench: &mut Bench, now: Instant) -> JobList {
    home_at(bench, now).jobs
}

/// Every job name currently listed in `list`.
fn names(list: &JobList) -> Vec<&str> {
    list.lines.iter().filter_map(JobLine::job).map(|row| row.name.as_str()).collect()
}

/// The row for `name` inside `list`, open or closed.
fn find_row<'a>(list: &'a JobList, name: &str) -> Option<&'a ui::model::JobRow> {
    list.lines.iter().filter_map(JobLine::job).find(|row| row.name == name)
}

#[test]
fn active_drawer_glides_in_holds_for_bursts_and_slides_up_when_settled() {
    let mut bench = on("motion-drawer-lifecycle", Tab::Home);
    let t0 = Instant::now();
    ended(&bench, "earlier.zip");
    let idle = list_at(&mut bench, t0);
    assert!(!idle.motion.is_active());
    assert!(matches!(bench.nav.pace(&bench.app, &bench.view), Pace::Still { until: None, .. }));

    // First active job glides down over SLIDE.
    let first = upload(&bench, "first.cia");
    let start = list_at(&mut bench, t0);
    assert_eq!(start.motion.upper_shown, 0);
    assert!(start.motion.upper_full > JOB_HEADING_HEIGHT);
    let full_h = start.motion.upper_full;
    assert!(matches!(bench.nav.pace(&bench.app, &bench.view), Pace::Stepping(_)));

    let mid = list_at(&mut bench, t0 + Duration::from_millis(66));
    assert!(mid.motion.upper_shown > 0 && mid.motion.upper_shown < full_h, "{:?}", mid.motion);
    let open = list_at(&mut bench, t0 + SLIDE);
    assert!(!open.motion.is_active());
    assert_eq!(bench.nav.pace(&bench.app, &bench.view), Pace::Moving);

    // Last active job holds open with its ended badge.
    let t_end = t0 + SLIDE + Duration::from_millis(50);
    first.end(JobEnd::Done);
    let held = list_at(&mut bench, t_end);
    assert!(held.motion.is_active() && !held.motion.is_exiting);
    assert_eq!(held.motion.upper_shown, full_h, "no vertical jump on finish");
    let shown_names = names(&held);
    assert_eq!(shown_names.iter().filter(|n| **n == "first.cia").count(), 1, "no duplicate: {shown_names:?}");
    let held_row = find_row(&held, "first.cia").unwrap();
    assert_eq!((held_row.note.as_str(), held_row.tone, held_row.is_over), ("OK", Tone::Good, true));
    assert!(
        matches!(bench.nav.pace(&bench.app, &bench.view), Pace::Still { until: Some(at), .. } if at == t_end + ACTIVE_HOLD)
    );

    // Hold expiry slides drawer up while item enters Done.
    let t_release = t_end + ACTIVE_HOLD;
    let collapsing = list_at(&mut bench, t_release);
    assert!(collapsing.motion.is_exiting);
    assert_eq!(collapsing.motion.upper_shown, full_h);
    assert!(collapsing.motion.done_push < 0, "existing Done rows push smoothly");
    let done_row = collapsing.lines[collapsing.motion.upper_lines..].iter().find_map(JobLine::job).unwrap();
    assert_eq!(done_row.name, "first.cia");
    assert!(done_row.slide_x < 0, "entering Done row slides from left");

    let mid_hide = list_at(&mut bench, t_release + Duration::from_millis(66));
    assert!(mid_hide.motion.is_exiting && mid_hide.motion.upper_shown < full_h && mid_hide.motion.upper_shown > 0);

    let settled = list_at(&mut bench, t_release + SLIDE);
    assert!(!settled.motion.is_active());
    assert!(settled.lines.iter().all(|line| !matches!(line, JobLine::Open(_))), "auto-selection collapsed");
    assert_eq!(find_row(&settled, "first.cia").unwrap().slide_x, 0);
    assert!(matches!(bench.nav.pace(&bench.app, &bench.view), Pace::Still { until: None, .. }));
}

#[test]
fn rapid_burst_within_hold_never_collapses_or_duplicates_and_slides_done_in() {
    let mut bench = on("motion-burst-hold", Tab::Home);
    let t0 = Instant::now();
    ended(&bench, "older.zip");
    let first = upload(&bench, "one.cia");
    let _ = list_at(&mut bench, t0);
    let full_h = list_at(&mut bench, t0 + SLIDE).motion.upper_full;
    assert_eq!(full_h, 0, "settled uses default motion");
    let live_h = bench.nav.home.jobs.live_upper_height();

    // Job 1 holds steady with warning and no duplicate.
    let t1 = t0 + SLIDE + Duration::from_millis(40);
    first.end(JobEnd::Warned(Failure::SdFull.into()));
    let held = list_at(&mut bench, t1);
    assert_eq!(find_row(&held, "one.cia").unwrap().tone, Tone::Warn);
    assert_eq!(names(&held).iter().filter(|n| **n == "one.cia").count(), 1);

    // Next job keeps drawer open while Job 1 enters Done.
    let t2 = t1 + Duration::from_millis(80);
    let second = upload(&bench, "two.cia");
    let burst = list_at(&mut bench, t2);
    assert!(!burst.motion.is_exiting);
    assert_eq!(burst.motion.upper_shown, live_h, "drawer did not collapse");
    assert_eq!(burst.motion.done_push, -JOB_ROW_HEIGHT);
    let entered = find_row(&burst, "one.cia").unwrap();
    assert!(entered.slide_x < 0, "released item slides in from left");
    assert!(find_row(&burst, "two.cia").is_some());
    assert!(matches!(bench.nav.pace(&bench.app, &bench.view), Pace::Stepping(_)));

    // Settled slide drops pacing back to Moving.
    let settled = list_at(&mut bench, t2 + SLIDE);
    assert!(!settled.motion.is_active());
    assert_eq!(find_row(&settled, "one.cia").unwrap().slide_x, 0);
    assert_eq!(bench.nav.pace(&bench.app, &bench.view), Pace::Moving);
    drop(second);
}

#[test]
fn first_finished_job_omits_empty_done_heading_during_hold() {
    let mut bench = on("motion-first-done", Tab::Home);
    let t0 = Instant::now();
    let only = upload(&bench, "solo.cia");
    let _ = list_at(&mut bench, t0);
    let _ = list_at(&mut bench, t0 + SLIDE);

    let t1 = t0 + SLIDE + Duration::from_millis(20);
    only.end(JobEnd::Failed(Failure::SdFull.into()));
    let held = list_at(&mut bench, t1);
    let headings: Vec<&str> = held
        .lines
        .iter()
        .filter_map(|line| match line {
            JobLine::Section { name, .. } => Some(name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(headings, ["Active"], "no empty Done heading during hold");
    assert_eq!(find_row(&held, "solo.cia").unwrap().note, "Fail");

    let released = list_at(&mut bench, t1 + ACTIVE_HOLD);
    assert_eq!(released.motion.done_push, 0, "no older Done rows to push");
    let settled = list_at(&mut bench, t1 + ACTIVE_HOLD + SLIDE);
    assert_eq!(names(&settled), ["solo.cia"]);
}

#[test]
fn massive_done_burst_coalesces_within_viewport_bounds() {
    let mut bench = on("motion-big-burst", Tab::Home);
    let t0 = Instant::now();
    for i in 0..5 {
        ended(&bench, &format!("old{i}.zip"));
    }
    let _ = list_at(&mut bench, t0);

    // 25 items finish in rapid succession.
    let t1 = t0 + Duration::from_millis(20);
    for i in 0..25 {
        ended(&bench, &format!("burst{i}.zip"));
    }
    let frame = list_at(&mut bench, t1);
    assert_eq!(frame.motion.done_push, -(JOBS_WINDOW.rows as i32));
    assert!(frame.lines.iter().filter_map(JobLine::job).take(8).all(|row| row.slide_x < 0));

    let mid = list_at(&mut bench, t1 + Duration::from_millis(100));
    assert!(mid.motion.done_push > -(JOBS_WINDOW.rows as i32) && mid.motion.done_push < 0);

    let settled = list_at(&mut bench, t1 + SLIDE);
    assert!(!settled.motion.is_active());
    assert!(settled.lines.iter().filter_map(JobLine::job).all(|row| row.slide_x == 0));
    assert!(matches!(bench.nav.pace(&bench.app, &bench.view), Pace::Still { until: None, .. }));
}

#[test]
fn user_input_during_hold_commits_immediately_and_chosen_job_follows_into_done() {
    let mut bench = on("motion-input-commit", Tab::Home);
    let t0 = Instant::now();
    ended(&bench, "old.zip");
    let first = upload(&bench, "held.cia");
    let _ = list_at(&mut bench, t0);
    let _ = list_at(&mut bench, t0 + SLIDE);

    let t1 = t0 + SLIDE + Duration::from_millis(20);
    first.end(JobEnd::Done);
    let held = list_at(&mut bench, t1);
    assert!(held.motion.is_active());

    // Down commits hold and selects ended job in Done.
    bench.press(Key::Down);
    let after = list_at(&mut bench, t1 + Duration::from_millis(10));
    assert!(!after.motion.is_active());
    let open = after.lines.iter().find_map(|line| if let JobLine::Open(open) = line { Some(open) } else { None });
    assert_eq!(open.map(|open| open.row.name.as_str()), Some("held.cia"));

    // Manually chosen active job follows directly into Done.
    let chosen = upload(&bench, "chosen.cia");
    let _ = list_at(&mut bench, t1 + Duration::from_millis(20));
    bench.press(Key::Up);
    let selected = list_at(&mut bench, t1 + Duration::from_millis(30));
    let open = selected.lines.iter().find_map(|line| if let JobLine::Open(open) = line { Some(open) } else { None });
    assert_eq!(open.map(|open| open.row.name.as_str()), Some("chosen.cia"));
    chosen.end(JobEnd::Done);
    let followed = list_at(&mut bench, t1 + Duration::from_millis(40));
    assert!(!followed.motion.is_active());
    assert_eq!(bench.nav.home.jobs.at, Some(1));
    let open = followed.lines.iter().find_map(|line| if let JobLine::Open(open) = line { Some(open) } else { None });
    assert_eq!(open.map(|open| open.row.name.as_str()), Some("chosen.cia"));
}

#[test]
fn tapping_held_row_selects_it_in_done_immediately() {
    let mut bench = on("motion-tap-held", Tab::Home);
    let t0 = Instant::now();
    ended(&bench, "old.zip");
    let job = upload(&bench, "tapped.cia");
    let _ = list_at(&mut bench, t0);
    let _ = list_at(&mut bench, t0 + SLIDE);

    let t1 = t0 + SLIDE + Duration::from_millis(20);
    job.end(JobEnd::Done);
    let held = list_at(&mut bench, t1);
    let row_id = find_row(&held, "tapped.cia").unwrap().id;
    bench.tap(Touch::Row(row_id));
    let after = list_at(&mut bench, t1 + Duration::from_millis(10));
    assert!(!after.motion.is_active());
    let open = after.lines.iter().find_map(|line| if let JobLine::Open(open) = line { Some(open) } else { None });
    assert_eq!(open.map(|open| open.row.name.as_str()), Some("tapped.cia"));
}

#[test]
fn scrolled_history_stays_locked_when_new_done_items_arrive() {
    let mut bench = on("motion-scrolled-lock", Tab::Home);
    let t0 = Instant::now();
    for i in 0..20 {
        ended(&bench, &format!("old{i}.zip"));
    }
    let _ = list_at(&mut bench, t0);
    bench.tap(Touch::Scroll(120));
    let before = list_at(&mut bench, t0 + Duration::from_millis(10));
    let first_before = names(&before)[0].to_string();

    ended(&bench, "fresh1.zip");
    ended(&bench, "fresh2.zip");
    let after = list_at(&mut bench, t0 + Duration::from_millis(20));
    assert!(!after.motion.is_active());
    assert_eq!(after.offset, before.offset + 2 * JOB_ROW_HEIGHT);
    assert_eq!(names(&after)[0], first_before, "reading position stayed steady");
}

#[test]
fn animation_setting_off_snaps_instantly_with_zero_deadlines() {
    let settings = Settings { has_tab_animation: false, ..answered() };
    let mut bench = Bench::new("motion-disabled", Some(&settings));
    let t0 = Instant::now();
    ended(&bench, "old.zip");
    let _ = list_at(&mut bench, t0);

    let job = upload(&bench, "instant.cia");
    let active = list_at(&mut bench, t0 + Duration::from_millis(10));
    assert!(!active.motion.is_active());
    assert_eq!(bench.nav.home.until(), None);
    assert_eq!(bench.nav.pace(&bench.app, &bench.view), Pace::Moving);

    job.end(JobEnd::Done);
    let done = list_at(&mut bench, t0 + Duration::from_millis(20));
    assert!(!done.motion.is_active());
    assert_eq!(find_row(&done, "instant.cia").unwrap().slide_x, 0);
    assert_eq!(bench.nav.home.until(), None);
    assert!(matches!(bench.nav.pace(&bench.app, &bench.view), Pace::Still { until: None, .. }));
}

#[test]
fn stepping_frames_run_at_thirty_fps_while_gliding_during_active_transfer() {
    let mut bench = on("motion-thirty-fps", Tab::Home);
    let t0 = Instant::now();
    ended(&bench, "old.zip");
    let _ = list_at(&mut bench, t0);

    let mut frames = Frames::new(FRAME, t0);
    assert!(frames.is_due(bench.nav.pace(&bench.app, &bench.view), true, t0));

    let running = upload(&bench, "fast.cia");
    let _ = list_at(&mut bench, t0);
    let blank = Duration::from_micros(16_667);
    let mut draws = 0;
    let mut now = t0;
    for _ in 0..15 {
        now += blank;
        let pace = bench.nav.pace(&bench.app, &bench.view);
        if frames.is_due(pace, false, now) {
            let _ = list_at(&mut bench, now);
            draws += 1;
        }
    }
    let expected_steps = SLIDE.as_micros() / SLIDE_STEP.as_micros();
    assert!(draws >= expected_steps as usize, "expected 30 FPS draws, got {draws}");
    assert_eq!(bench.nav.pace(&bench.app, &bench.view), Pace::Moving);
    drop(running);
}

#[test]
fn undo_and_forget_options_remain_available_without_undoable_row_text() {
    let mut bench = on("motion-undo-options", Tab::Home);
    let t0 = Instant::now();
    let delete =
        bench.app.state.begin(Job::new(JobKind::Delete, Subject::Name("item.zip".into())), 10, Reach::Anywhere);
    delete.transfer.set_undo(42);
    delete.end(JobEnd::Done);
    let _ = list_at(&mut bench, t0);
    bench.press(Key::Down);
    let list = list_at(&mut bench, t0 + Duration::from_millis(10));
    let open =
        list.lines.iter().find_map(|line| if let JobLine::Open(open) = line { Some(open) } else { None }).unwrap();
    assert!(open.words.is_empty(), "no redundant undoable note");
    bench.press(Key::A);
    let Bottom::Grid(grid) = bench.screens_at(t0 + Duration::from_millis(20)).1.body else { panic!("not Options") };
    let enabled: Vec<&str> = grid.cells.iter().filter(|cell| cell.is_enabled).map(|cell| cell.label.as_str()).collect();
    assert_eq!(enabled, ["Undo", "Delete forever"]);
}
