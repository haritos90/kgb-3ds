//! Shared meter sampling for Monitor RAM history and status marks.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use server::config::Settings;
use server::lock::LockExt;
use server::platform::{CoreLoad, Space};
use server::state::{Ask, Watch};
use server::time;
use ui::model::{Bottom, Key, MarkBand, MarkGauge, StatusMarks, Tab, Top, Touch, WebAccess};
use ui::pace::Pace;
use ui::palette::MATTE;
use ui::picture::Picture;
use ui::{Canvas, Label, bmp};

use super::select;
use crate::language;
use crate::period::{CONFIRM_GUARD, SAMPLES_STALE};
use crate::platform::{Areas, Memory, application_area};
use crate::tests::{Bench, answered};
use crate::whole::FsExt;

/// Past the least gap between two readings.
const LONG_ENOUGH: Duration = Duration::from_millis(550);
const MB: u64 = 1024 * 1024;

fn space(used: u64, total: u64) -> Space {
    Space { free: total.saturating_sub(used) * MB, total: total * MB }
}

fn fill_areas(bench: &Bench, app: (u64, u64), sys: (u64, u64), base: (u64, u64)) {
    *bench.fake.memory.locked() = Memory {
        heap: space(5, 55),
        linear: space(2, 4),
        limit: space(64, 64),
        areas: Areas { application: space(app.0, app.1), system: space(sys.0, sys.1), base: space(base.0, base.1) },
    };
}

fn taken(bench: &Bench) -> usize {
    bench.fake.readings_taken.load(Ordering::Relaxed)
}

fn tick(bench: &mut Bench, is_lit: bool) {
    std::thread::sleep(LONG_ENOUGH);
    bench.nav.tick(&bench.app, is_lit);
}

fn scroll_to(bench: &mut Bench, label: Label) -> usize {
    let name = language::text(label);
    loop {
        let (_, bottom) = bench.screens();
        let Bottom::Menu(menu) = bottom.body else { panic!("no menu") };
        if let Some(at) = menu.rows.rows.iter().position(|row| row.name == name) {
            return at;
        }
        bench.press(Key::Down);
    }
}

fn open_monitor(bench: &mut Bench) {
    let debug = scroll_to(bench, Label::MenuDebug);
    bench.tap(Touch::Row(debug));
    let at = scroll_to(bench, Label::DebugRowMonitor);
    bench.tap(Touch::Row(at));
    bench.tap(Touch::Row(at));
}

fn monitor_histories(bench: &mut Bench) -> Vec<Vec<u8>> {
    let (top, _) = bench.screens();
    let Top::Monitor(monitor) = top.body else { panic!("not Monitor") };
    monitor.panels[0].rows.iter().map(|row| row.history.clone().expect("RAM history")).collect()
}

#[test]
fn system_menu_supplies_history_before_monitor_opens() {
    let settings = Settings { is_debug: true, ..answered() };
    let mut bench = Bench::new("monitor-menu-history", Some(&settings));
    fill_areas(&bench, (64, 124), (70, 100), (26, 32));
    bench.tap(Touch::Tab(Tab::System));
    fill_areas(&bench, (93, 124), (80, 100), (24, 32));
    tick(&mut bench, true);
    open_monitor(&mut bench);
    // First Monitor frame already holds the System-menu samples.
    let histories = monitor_histories(&mut bench);
    assert_eq!(histories, [vec![51, 75], vec![70, 80], vec![81, 75]]);
}

#[test]
fn one_poll_produces_one_shared_platform_reading() {
    let settings = Settings { is_debug: true, has_status_marks: true, ..answered() };
    let mut bench = Bench::new("monitor-shared-poll", Some(&settings));
    *bench.fake.cores.locked() = vec![
        CoreLoad { core: 0, percent: Some(30) },
        CoreLoad { core: 1, percent: None },
        CoreLoad { core: 2, percent: Some(72) },
    ];
    fill_areas(&bench, (64, 124), (70, 100), (26, 32));
    bench.tap(Touch::Tab(Tab::System));
    open_monitor(&mut bench);
    let before = taken(&bench);
    tick(&mut bench, true);
    assert_eq!(taken(&bench), before + 1);
    let (top, _) = bench.screens();
    assert_eq!(top.status.marks, Some(StatusMarks::from_percents(Some(72), Some(62))));
    let Top::Monitor(monitor) = top.body else { panic!("not Monitor") };
    assert!(monitor.panels[0].rows.iter().all(|row| row.history.as_ref().is_some_and(|points| !points.is_empty())));
}

#[test]
fn no_consumer_and_no_watcher_stop_all_load_sampling() {
    // Marks off on Home: no reading and no pending deadline.
    let mut off = Bench::new("meter-no-consumer", Some(&answered()));
    assert!(matches!(off.nav.pace(&off.app, &off.view), Pace::Still { until: None, .. }));
    let before = taken(&off);
    tick(&mut off, true);
    assert_eq!(taken(&off), before);
    // Marks on but dark and unwatched: no reading.
    let marks_on = Settings { has_status_marks: true, ..answered() };
    let mut dark = Bench::new("meter-dark-marks", Some(&marks_on));
    let before = taken(&dark);
    tick(&mut dark, false);
    assert_eq!(taken(&dark), before);
    // Marks on and lit on Home: samples once.
    tick(&mut dark, true);
    assert_eq!(taken(&dark), before + 1);
    // Non-fitting bar stops status-only sampling.
    std::thread::sleep(LONG_ENOUGH);
    let before = taken(&dark);
    dark.nav.sample_meter_with(&dark.app, true, |probe, lang| {
        assert!(ui::screens::status_marks_fit(probe, lang));
        false
    });
    assert_eq!(taken(&dark), before);
    assert!(!dark.nav.shows_status_marks_with(&marks_on, time::now(), |_, _| false));
    // Camera open covers the status bar: no reading.
    dark.press(Key::Y);
    dark.nav.ask_since = Instant::now().checked_sub(CONFIRM_GUARD).unwrap();
    dark.press(Key::A);
    assert!(dark.nav.hides_status_bar());
    let before = taken(&dark);
    tick(&mut dark, true);
    assert_eq!(taken(&dark), before);
    // Close camera, then its chooser.
    dark.press(Key::B);
    dark.press(Key::B);
    // Full-screen picture in Files covers the bar; B resumes polling.
    let shot = bmp::encode(&Picture::from_screens(&Canvas::new(8, 8), &Canvas::new(8, 0), MATTE));
    dark.app.sd.write_all("/sample.bmp", &shot).unwrap();
    dark.tap(Touch::Tab(Tab::Files));
    dark.screens();
    select(&mut dark, "sample.bmp");
    dark.press(Key::A);
    dark.screens();
    assert!(matches!(dark.screens().0.body, Top::Picture(_)));
    assert!(dark.nav.hides_status_bar());
    let before = taken(&dark);
    tick(&mut dark, true);
    assert_eq!(taken(&dark), before);
    dark.press(Key::B);
    assert!(!dark.nav.hides_status_bar());
    tick(&mut dark, true);
    assert_eq!(taken(&dark), before + 1);
}

#[test]
fn dark_remote_monitor_keeps_sampling_and_history() {
    let settings = Settings { is_debug: true, ..answered() };
    let mut bench = Bench::new("monitor-dark-remote", Some(&settings));
    fill_areas(&bench, (64, 124), (70, 100), (26, 32));
    bench.tap(Touch::Tab(Tab::System));
    open_monitor(&mut bench);
    let state = bench.app.state.clone();
    let ask = Ask { watcher: 7, since: 0, until: Instant::now() };
    assert!(matches!(state.watch(ask, &|| true), Watch::Nothing));
    fill_areas(&bench, (93, 124), (80, 100), (28, 32));
    let before = taken(&bench);
    tick(&mut bench, false);
    assert_eq!(taken(&bench), before + 1);
    assert_eq!(monitor_histories(&mut bench)[0].last().copied(), Some(75));
    // Last watcher leaves: dark sampling stops.
    state.leave(7);
    tick(&mut bench, false);
    assert_eq!(taken(&bench), before + 1);
}

#[test]
fn old_and_new_models_keep_their_own_area_totals() {
    let settings = Settings { is_debug: true, has_status_marks: true, ..answered() };
    let mut old = Bench::old_3ds("monitor-old-areas", &settings);
    *old.fake.cores.locked() = vec![CoreLoad { core: 0, percent: Some(45) }, CoreLoad { core: 1, percent: None }];
    fill_areas(&old, (64, 64), (31, 44), (17, 20));
    old.tap(Touch::Tab(Tab::System));
    open_monitor(&mut old);
    let (top, _) = old.screens();
    let Top::Monitor(monitor) = top.body else { panic!("not Monitor") };
    assert_eq!(monitor.panels[0].note, "128 MB");
    assert_eq!(monitor_histories(&mut old), [vec![100], vec![70], vec![85]]);
    assert_eq!(top.status.marks, Some(StatusMarks::from_percents(Some(45), Some(87))));
    // New 3DS corrected application area (layout 6: 124 MB).
    let mut new = Bench::new("monitor-new-areas", Some(&settings));
    *new.fake.cores.locked() = vec![
        CoreLoad { core: 0, percent: Some(20) },
        CoreLoad { core: 1, percent: None },
        CoreLoad { core: 2, percent: Some(62) },
        CoreLoad { core: 3, percent: Some(15) },
    ];
    let limit = space(64, 64);
    let corrected = application_area(limit, 6);
    *new.fake.memory.locked() = Memory {
        heap: space(5, 55),
        linear: space(2, 4),
        limit,
        areas: Areas { application: corrected, system: space(70, 100), base: space(26, 32) },
    };
    new.tap(Touch::Tab(Tab::System));
    open_monitor(&mut new);
    let (top, _) = new.screens();
    let Top::Monitor(monitor) = top.body else { panic!("not Monitor") };
    assert_eq!(monitor.panels[0].note, "256 MB");
    assert_eq!(monitor_histories(&mut new), [vec![51], vec![70], vec![81]]);
    assert_eq!(top.status.marks, Some(StatusMarks::from_percents(Some(62), Some(62))));
}

#[test]
fn status_marks_preview_in_settings_and_restore_on_cancel() {
    let mut bench = Bench::new("settings-marks-preview", Some(&answered()));
    *bench.fake.cores.locked() = vec![CoreLoad { core: 0, percent: Some(42) }, CoreLoad { core: 1, percent: None }];
    fill_areas(&bench, (64, 124), (70, 100), (26, 32));
    bench.tap(Touch::Tab(Tab::System));
    // Open Settings under Updates.
    bench.press(Key::Down);
    bench.press(Key::A);
    assert_eq!(bench.screens().0.status.marks, None);
    assert!(matches!(bench.nav.pace(&bench.app, &bench.view), Pace::Still { until: None, .. }));
    let before = taken(&bench);
    tick(&mut bench, true);
    assert_eq!(taken(&bench), before);
    let at = scroll_to(&mut bench, Label::SettingStatusMarks);
    bench.tap(Touch::Switch(at));
    // Draft edit previews marks immediately and polls live.
    assert_eq!(bench.screens().0.status.marks, Some(StatusMarks::from_percents(Some(42), Some(62))));
    let Pace::Still { stamp: preview, until: None } = bench.nav.pace(&bench.app, &bench.view) else {
        panic!("not still")
    };
    *bench.fake.cores.locked() = vec![CoreLoad { core: 0, percent: Some(75) }, CoreLoad { core: 1, percent: None }];
    tick(&mut bench, true);
    assert_eq!(taken(&bench), before + 1);
    let Pace::Still { stamp: polled, until: None } = bench.nav.pace(&bench.app, &bench.view) else {
        panic!("not still")
    };
    assert_ne!(preview, polled);
    // Switching off restores date bar and stops polling.
    bench.tap(Touch::Switch(at));
    assert_eq!(bench.screens().0.status.marks, None);
    let stopped = taken(&bench);
    tick(&mut bench, true);
    assert_eq!(taken(&bench), stopped);
    // Undo changes restores default-off and stops polling on Home.
    bench.tap(Touch::Switch(at));
    bench.press(Key::X);
    assert_eq!(bench.screens().0.status.marks, None);
    assert!(!bench.app.state.settings().has_status_marks);
    bench.tap(Touch::Tab(Tab::Home));
    let home_stopped = taken(&bench);
    tick(&mut bench, true);
    assert_eq!(taken(&bench), home_stopped);
}

#[test]
fn unchanged_mark_buckets_keep_the_frame_stamp_still() {
    let settings = Settings { has_status_marks: true, ..answered() };
    let mut bench = Bench::new("marks-stamp-still", Some(&settings));
    fill_areas(&bench, (64, 124), (70, 100), (26, 32));
    let mut step = 0;
    let (first, same) = loop {
        let minute = time::now() / 60;
        let start = Instant::now();
        *bench.fake.cores.locked() = vec![CoreLoad { core: 0, percent: Some(41) }];
        bench.nav.meter.sample_at(&bench.app, start + Duration::from_secs(step));
        let Pace::Still { stamp: first, until } = bench.nav.pace(&bench.app, &bench.view) else { panic!("not still") };
        assert_eq!(until, None);
        // Raw CPU moves inside the same five-row normal bucket.
        *bench.fake.cores.locked() = vec![CoreLoad { core: 0, percent: Some(49) }];
        bench.nav.meter.sample_at(&bench.app, start + Duration::from_secs(step + 1));
        let Pace::Still { stamp: same, until } = bench.nav.pace(&bench.app, &bench.view) else { panic!("not still") };
        assert_eq!(until, None);
        if time::now() / 60 == minute {
            break (first, same);
        }
        step += 10;
    };
    assert_eq!(first, same);
    // Crossing to 70% enters warning and moves the stamp.
    *bench.fake.cores.locked() = vec![CoreLoad { core: 0, percent: Some(70) }];
    bench.nav.meter.sample_at(&bench.app, Instant::now() + Duration::from_secs(step + 2));
    let Pace::Still { stamp: warned, until } = bench.nav.pace(&bench.app, &bench.view) else { panic!("not still") };
    assert_eq!(until, None);
    assert_ne!(same, warned);
    assert_eq!(bench.screens().0.status.marks.unwrap().cpu, Some(MarkGauge { rows: 7, band: MarkBand::Warning }));
}

#[test]
fn stale_meter_readings_do_not_flash_on_wake() {
    let settings = Settings { is_debug: true, has_status_marks: true, ..answered() };
    let mut bench = Bench::new("meter-stale-wake", Some(&settings));
    *bench.fake.cores.locked() = vec![CoreLoad { core: 0, percent: Some(88) }];
    fill_areas(&bench, (120, 124), (95, 100), (31, 32));
    let old = Instant::now().checked_sub(SAMPLES_STALE + Duration::from_secs(1)).unwrap();
    bench.nav.meter.sample_at(&bench.app, old);
    assert_eq!(bench.nav.meter.cpu_percent(), Some(88));
    // Waking before a poll drops stale pre-dark marks.
    let (top, _) = bench.screens();
    assert_eq!(top.status.marks, Some(StatusMarks::default()));
    // Relight with marks on clears history and reads fresh values.
    bench.nav.meter.sample_at(&bench.app, old);
    *bench.fake.cores.locked() = vec![CoreLoad { core: 0, percent: None }];
    fill_areas(&bench, (62, 124), (50, 100), (16, 32));
    let before = taken(&bench);
    bench.nav.relit(&bench.app);
    assert_eq!(taken(&bench), before + 1);
    assert_eq!(bench.nav.meter.memory.application.to_vec(), [50]);
    assert_eq!(bench.screens().0.status.marks, Some(StatusMarks::from_percents(None, Some(50))));
    // Relight with marks off clears stale state without polling.
    let mut off = Bench::new("meter-stale-wake-off", Some(&answered()));
    *off.fake.cores.locked() = vec![CoreLoad { core: 0, percent: Some(88) }];
    fill_areas(&off, (120, 124), (95, 100), (31, 32));
    off.nav.meter.sample_at(&off.app, old);
    let before = taken(&off);
    off.nav.relit(&off.app);
    assert_eq!(taken(&off), before);
    assert!(off.nav.meter.live.is_none());
}

#[test]
fn settings_draft_keeps_live_safety_pills_while_previewing_marks() {
    // Unapplied PIN toggle keeps live No PIN while previewing marks.
    let open = Settings { is_pin_enabled: false, has_status_marks: false, ..answered() };
    let mut bench = Bench::new("settings-live-no-pin", Some(&open));
    bench.tap(Touch::Tab(Tab::System));
    bench.press(Key::Down);
    bench.press(Key::A);
    let marks_row = scroll_to(&mut bench, Label::SettingStatusMarks);
    bench.tap(Touch::Switch(marks_row));
    let pin_row = scroll_to(&mut bench, Label::SettingPin);
    bench.tap(Touch::Switch(pin_row));
    let (top, _) = bench.screens();
    assert_eq!(top.status.web, WebAccess::Open);
    assert!(top.status.marks.is_some());
    assert!(bench.nav.shows_status_marks_with(&open, time::now(), |probe, _| probe.web == WebAccess::Open));
    // Planned NAND-off restart keeps live NAND access pill in Settings.
    let nand_on = Settings { is_debug: true, is_nand_on: true, has_status_marks: true, ..answered() };
    let mut bench = Bench::new("settings-live-nand", Some(&nand_on));
    bench.app.plan_restart(&Settings { is_nand_on: false, ..nand_on });
    bench.tap(Touch::Tab(Tab::System));
    bench.press(Key::Down);
    bench.press(Key::A);
    let (top, _) = bench.screens();
    assert!(top.status.has_nand_access);
    assert!(bench.nav.shows_status_marks_with(&nand_on, time::now(), |probe, _| probe.has_nand_access));
}
