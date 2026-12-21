//! Motion sensors, and the Battery page.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use server::battery::Use;
use server::config::Settings;
use server::state::{Ask, Watch};
use ui::Label;
use ui::model::{Axes, Bottom, Facts, Key, Motion, Pad, Tab, Top, Touch};
use ui::screens::MENU_ROWS;

use crate::buttons::Buttons;
use crate::language;
use crate::nav::tests::scrolled;
use crate::period::DIAG_REFRESH;
use crate::platform::{Gyro, MotionReading, PadReading, Raw, Section, UpdateStage};
use crate::tests::{Bench, answered};

const PER_DEGREE: f32 = 14.375;
/// More rows than any of these menus holds.
const MENU_ROWS_AT_MOST: usize = 20;

/// The row named `name`, scrolling down to it.
fn row_named(bench: &mut Bench, name: &str) -> usize {
    for _ in 0..MENU_ROWS_AT_MOST {
        let (_, bottom) = bench.screens();
        let Bottom::Menu(menu) = bottom.body else { panic!("no menu") };
        if let Some(at) = menu.rows.rows.iter().position(|row| row.name == name) {
            return at;
        }
        bench.press(Key::Down);
    }
    panic!("no row named {name}");
}

/// The button test, opened by taps as a person would.
fn opened(name: &str) -> Bench {
    let mut bench = Bench::new(name, Some(&Settings { is_debug: true, ..answered() }));
    bench.tap(Touch::Tab(Tab::System));
    let debug = row_named(&mut bench, language::text(Label::MenuDebug));
    bench.tap(Touch::Row(debug));
    let test = row_named(&mut bench, language::text(Label::DebugRowButtonTest));
    // The first tap selects the row, the second opens.
    bench.tap(Touch::Row(test));
    bench.tap(Touch::Row(test));
    assert!(bench.nav.is_testing());
    bench
}

fn pad(motion: MotionReading, held: Buttons, down: Buttons) -> PadReading {
    PadReading {
        held,
        down,
        circle: (0, 0),
        stick: (0, 0),
        touch: None,
        slider: 0,
        volume: 0,
        is_home_held: false,
        motion,
    }
}

fn heard() -> MotionReading {
    let raw = Raw { x: 5, y: -512, z: 40 };
    MotionReading { accel: Some(raw), gyro: Some(Gyro { raw, per_degree: PER_DEGREE }) }
}

fn resting() -> PadReading {
    pad(heard(), Buttons::empty(), Buttons::empty())
}

/// A loop pass: the test, then the sensors follow.
fn pass(bench: &mut Bench, reading: &PadReading, touch: Option<Touch>, is_lit: bool) {
    if bench.nav.is_testing() && is_lit {
        bench.nav.test(&bench.app, reading, touch);
    }
    bench.nav.follow_motion(&bench.app, is_lit);
}

fn changes(bench: &Bench) -> Vec<bool> {
    bench.fake.motion_changes.lock().unwrap().clone()
}

/// The pad as the bottom screen shows it.
fn shown(bench: &mut Bench) -> Pad {
    let (top, bottom) = bench.screens();
    let (Top::Pad(above), Bottom::Pad(below)) = (top.body, bottom.body) else { panic!("not the button test") };
    assert_eq!(above, below);
    below
}

#[test]
fn the_sensors_come_on_with_the_page_and_go_off_with_its_exit_button() {
    let mut bench = opened("motion-exit-button");
    assert!(!bench.fake.is_motion_on());
    pass(&mut bench, &resting(), None, true);
    assert!(bench.fake.is_motion_on());
    pass(&mut bench, &resting(), Some(Touch::Key(Key::B)), true);
    assert!(!bench.nav.is_testing() && !bench.fake.is_motion_on());
    assert_eq!(changes(&bench), [true, false]);
}

#[test]
fn the_exit_chord_switches_them_off() {
    let mut bench = opened("motion-exit-chord");
    pass(&mut bench, &resting(), None, true);
    pass(&mut bench, &pad(heard(), Buttons::L_AND_R, Buttons::R), None, true);
    assert!(!bench.nav.is_testing() && !bench.fake.is_motion_on());
}

#[test]
fn a_b_key_that_reaches_navigation_switches_them_off() {
    let mut bench = opened("motion-b-key");
    pass(&mut bench, &resting(), None, true);
    bench.press(Key::B);
    pass(&mut bench, &resting(), None, true);
    assert!(!bench.nav.is_testing() && !bench.fake.is_motion_on());
}

#[test]
fn a_tab_change_ends_the_test_and_switches_them_off() {
    let mut bench = opened("motion-tab");
    pass(&mut bench, &resting(), None, true);
    bench.tap(Touch::Tab(Tab::Home));
    assert!(!bench.nav.is_testing());
    pass(&mut bench, &resting(), None, true);
    assert!(!bench.fake.is_motion_on());
    // The test does not wait behind the tab.
    bench.tap(Touch::Tab(Tab::System));
    pass(&mut bench, &resting(), None, true);
    assert!(!bench.nav.is_testing() && !bench.fake.is_motion_on());
}

#[test]
fn choosing_the_system_tab_again_ends_the_test_too() {
    let mut bench = opened("motion-system-tab");
    pass(&mut bench, &resting(), None, true);
    bench.tap(Touch::Tab(Tab::System));
    pass(&mut bench, &resting(), None, true);
    assert!(!bench.nav.is_testing() && !bench.fake.is_motion_on());
}

#[test]
fn an_update_switches_them_off() {
    let mut bench = opened("motion-update");
    pass(&mut bench, &resting(), None, true);
    assert!(bench.fake.is_motion_on());
    bench.fake.update_stage.store(UpdateStage::Updating as u8, Ordering::Relaxed);
    pass(&mut bench, &resting(), None, true);
    assert!(!bench.nav.is_testing() && !bench.fake.is_motion_on());
}

#[test]
fn dark_screens_switch_them_off_and_the_lit_page_brings_them_back() {
    let mut bench = opened("motion-dark");
    pass(&mut bench, &resting(), None, true);
    pass(&mut bench, &resting(), None, false);
    assert!(bench.nav.is_testing() && !bench.fake.is_motion_on());
    pass(&mut bench, &resting(), None, true);
    assert!(bench.fake.is_motion_on());
    pass(&mut bench, &resting(), Some(Touch::Key(Key::B)), true);
    assert!(!bench.fake.is_motion_on());
    assert_eq!(changes(&bench), [true, false, true, false]);
}

#[test]
fn no_other_debug_page_switches_them_on() {
    let mut bench = Bench::new("motion-other-pages", Some(&Settings { is_debug: true, ..answered() }));
    bench.tap(Touch::Tab(Tab::System));
    let debug = row_named(&mut bench, language::text(Label::MenuDebug));
    bench.tap(Touch::Row(debug));
    for name in [Label::DebugRowMonitor, Label::DebugRowDiagnostics] {
        let at = row_named(&mut bench, language::text(name));
        bench.tap(Touch::Row(at));
        bench.tap(Touch::Row(at));
        pass(&mut bench, &resting(), None, true);
        bench.press(Key::B);
        pass(&mut bench, &resting(), None, true);
    }
    assert_eq!(changes(&bench), Vec::<bool>::new());
}

#[test]
fn the_page_shows_what_the_sensors_read_in_g_and_degrees() {
    let mut bench = opened("motion-values");
    pass(&mut bench, &resting(), None, true);
    let Motion { accel: Some(accel), gyro: Some(gyro) } = shown(&mut bench).motion else { panic!("no motion") };
    assert_eq!(accel, Axes { x: 5.0 / 512.0, y: -1.0, z: 40.0 / 512.0 });
    assert!((gyro.y + 512.0 / PER_DEGREE).abs() < 1e-3, "{gyro:?}");
}

#[test]
fn a_sensor_that_does_not_answer_shows_as_unknown() {
    let mut bench = opened("motion-unknown");
    let refused = MotionReading { accel: None, gyro: None };
    pass(&mut bench, &pad(refused, Buttons::empty(), Buttons::empty()), None, true);
    assert_eq!(shown(&mut bench).motion, Motion::default());
    // A sensor silent after switching on is no zero.
    let silent =
        MotionReading { accel: Some(Raw::default()), gyro: Some(Gyro { raw: Raw::default(), per_degree: PER_DEGREE }) };
    pass(&mut bench, &pad(silent, Buttons::empty(), Buttons::empty()), None, true);
    assert_eq!(shown(&mut bench).motion, Motion::default());
}

#[test]
fn opening_the_page_again_starts_from_unknown() {
    let mut bench = opened("motion-reopen");
    pass(&mut bench, &resting(), None, true);
    pass(&mut bench, &resting(), Some(Touch::Key(Key::B)), true);
    let test = row_named(&mut bench, language::text(Label::DebugRowButtonTest));
    bench.tap(Touch::Row(test));
    assert!(bench.nav.is_testing());
    assert_eq!(shown(&mut bench).motion, Motion::default());
}

/// The use rate the Battery section shows, read afresh.
fn use_rate_shown(bench: &mut Bench) -> String {
    // Leaving the section and coming back reads its facts again.
    bench.press(Key::Up);
    bench.press(Key::Down);
    let (top, _) = bench.screens();
    let Top::Facts(facts) = top.body else { panic!("not a facts page") };
    facts.rows[0].value.clone()
}

#[test]
fn the_battery_page_shows_the_use_rate_the_status_row_timed() {
    let mut bench = Bench::new("battery-use-rate", Some(&Settings { is_debug: true, ..answered() }));
    bench.tap(Touch::Tab(Tab::System));
    let debug = row_named(&mut bench, language::text(Label::MenuDebug));
    bench.tap(Touch::Row(debug));
    let diagnostics = row_named(&mut bench, language::text(Label::DebugRowDiagnostics));
    bench.tap(Touch::Row(diagnostics));
    bench.tap(Touch::Row(diagnostics));
    bench.press(Key::Down);
    bench.press(Key::Down);
    assert_eq!(use_rate_shown(&mut bench), language::UNKNOWN);
    bench.view.status.sample_shown(&bench.app, true);
    assert_eq!(use_rate_shown(&mut bench), language::text(Label::DiagUseRateMeasuring));
}

#[test]
fn a_page_watching_dark_screens_keeps_the_use_rate_timed() {
    let mut bench = Bench::new("battery-watched", Some(&answered()));
    bench.view.status.sample_shown(&bench.app, false);
    assert_eq!(bench.app.state.use_rate(), Use::Unread);
    let ask = Ask { watcher: 1, since: 0, until: Instant::now() };
    assert!(matches!(bench.app.state.watch(ask, &|| true), Watch::Nothing));
    bench.view.status.sample_shown(&bench.app, false);
    assert_eq!(bench.app.state.use_rate(), Use::Measuring);
}

#[test]
fn the_monitor_keeps_its_scroll_while_the_cursor_climbs_back() {
    let mut bench = Bench::new("monitor-scroll", Some(&Settings { is_debug: true, ..answered() }));
    bench.tap(Touch::Tab(Tab::System));
    let debug = row_named(&mut bench, language::text(Label::MenuDebug));
    bench.tap(Touch::Row(debug));
    let monitor = row_named(&mut bench, language::text(Label::DebugRowMonitor));
    bench.tap(Touch::Row(monitor));
    bench.tap(Touch::Row(monitor));
    assert!(matches!(bench.screens().0.body, Top::Monitor(_)));
    // One row past the last whole row shown.
    for _ in 0..=MENU_ROWS {
        bench.press(Key::Down);
    }
    let (first, shift, at) = scrolled(&bench.screens().1.body);
    assert!(first > 0 && at + 1 == MENU_ROWS, "the cursor rides the bottom line");
    bench.press(Key::Up);
    assert_eq!(scrolled(&bench.screens().1.body), (first, shift, at - 1));
}

/// Opens System > Debug > Diagnostics on `bench`.
fn open_diagnostics(bench: &mut Bench) {
    bench.tap(Touch::Tab(Tab::System));
    let debug = row_named(bench, language::text(Label::MenuDebug));
    bench.tap(Touch::Row(debug));
    let diagnostics = row_named(bench, language::text(Label::DebugRowDiagnostics));
    bench.tap(Touch::Row(diagnostics));
    bench.tap(Touch::Row(diagnostics));
}

fn diag_facts(bench: &mut Bench, at: Instant) -> Facts {
    let (top, _) = bench.screens_at(at);
    let Top::Facts(facts) = top.body else { panic!("not a facts page") };
    facts
}

/// Polls frames at `at` until `predicate` holds.
fn wait_for(bench: &mut Bench, at: Instant, mut predicate: impl FnMut(&Bench, &Facts) -> bool) -> Facts {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let facts = diag_facts(bench, at);
        if predicate(bench, &facts) {
            return facts;
        }
        assert!(Instant::now() < deadline, "diagnostics worker never completed");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn diagnostics_loads_fixed_and_live_facts_off_the_main_thread() {
    let main = std::thread::current().id();
    let mut bench = Bench::new("diag-off-thread", Some(&Settings { is_debug: true, ..answered() }));
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let pause = bench.fake.lane_pause.clone();
    let held = pause.lock().unwrap();
    open_diagnostics(&mut bench);
    let t0 = Instant::now();
    let initial = diag_facts(&mut bench, t0);
    assert_eq!(initial.title, language::string(Section::Kernel.label()));
    assert!(initial.rows.iter().any(|row| row.value == language::UNKNOWN), "placeholders show dashes");
    assert!(initial.rows.iter().any(|row| row.value == language::string(Label::DiagHidden)), "ids stay hidden");
    assert!(bench.fake.diag_reads.lock().unwrap().is_empty(), "neither fixed nor facts ran on main thread");
    drop(held);
    let loaded = wait_for(&mut bench, t0, |_, facts| facts.rows.len() == 1);
    assert_eq!(loaded.title, language::string(Section::Kernel.label()));
    let reads = bench.fake.diag_reads.lock().unwrap().clone();
    assert!(reads.iter().any(|(section, thread)| section.is_none() && *thread != main));
    assert!(reads.iter().any(|(section, thread)| *section == Some(Section::Kernel) && *thread != main));
    // Check 500 ms live refresh on Battery.
    bench.press(Key::Down);
    bench.press(Key::Down);
    wait_for(&mut bench, t0, |_, facts| {
        facts.title == language::string(Section::Battery.label()) && facts.rows.len() == 1
    });
    let count_before = bench.fake.diag_reads.lock().unwrap().len();
    diag_facts(&mut bench, t0 + DIAG_REFRESH.saturating_sub(Duration::from_millis(50)));
    assert_eq!(bench.fake.diag_reads.lock().unwrap().len(), count_before, "no refresh before 500 ms");
    let pause = bench.fake.lane_pause.clone();
    let held = pause.lock().unwrap();
    let t1 = t0 + DIAG_REFRESH;
    let during = diag_facts(&mut bench, t1);
    assert_eq!(during.rows.len(), 1, "keeps previous live facts while refreshing");
    drop(held);
    wait_for(&mut bench, t1, |bench, _| bench.fake.diag_reads.lock().unwrap().len() > count_before);
    // Reopening reuses cached fixed readings.
    let fixed_calls =
        |bench: &Bench| bench.fake.diag_reads.lock().unwrap().iter().filter(|(section, _)| section.is_none()).count();
    assert_eq!(fixed_calls(&bench), 1);
    bench.press(Key::B);
    let diagnostics = row_named(&mut bench, language::text(Label::DebugRowDiagnostics));
    bench.tap(Touch::Row(diagnostics));
    wait_for(&mut bench, t1, |_, facts| facts.rows.len() == 1);
    assert_eq!(fixed_calls(&bench), 1, "fixed is cached across reopens");
    assert!(bench.fake.diag_reads.lock().unwrap().iter().all(|(_, thread)| *thread != main));
}

#[test]
fn diagnostics_discards_stale_live_facts_after_section_change_or_id_toggle() {
    let mut bench = Bench::new("diag-stale", Some(&Settings { is_debug: true, ..answered() }));
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    open_diagnostics(&mut bench);
    let t0 = Instant::now();
    // Move to Battery and let it load.
    bench.press(Key::Down);
    bench.press(Key::Down);
    wait_for(&mut bench, t0, |_, facts| {
        facts.title == language::string(Section::Battery.label()) && facts.rows.len() == 1
    });
    // Pause a live Battery refresh, then open Hardware.
    let reads_before = bench.fake.diag_reads.lock().unwrap().len();
    let pause = bench.fake.lane_pause.clone();
    let held = pause.lock().unwrap();
    let t1 = t0 + DIAG_REFRESH;
    let _ = diag_facts(&mut bench, t1);
    bench.press(Key::Down);
    let hardware = language::string(Section::Hardware.label());
    let placeholder = diag_facts(&mut bench, t1);
    assert_eq!(placeholder.title, hardware);
    assert!(placeholder.rows.len() > 1, "hardware placeholders show while stale battery finishes");
    drop(held);
    // Let the stale Battery read finish before polling Hardware.
    let deadline = Instant::now() + Duration::from_secs(5);
    while bench.fake.diag_reads.lock().unwrap().len() <= reads_before {
        assert!(Instant::now() < deadline, "stale battery worker never finished");
        std::thread::sleep(Duration::from_millis(2));
    }
    std::thread::sleep(Duration::from_millis(10));
    let arrived = wait_for(&mut bench, t1, |_, facts| {
        assert_eq!(facts.title, hardware, "stale battery page showed on Hardware");
        facts.rows.len() == 1
    });
    assert_eq!(arrived.title, hardware);
    assert_eq!(arrived.rows[0].label, "");
    // Toggling X mid-refresh discards the stale non-ID page.
    let reads_before = bench.fake.diag_reads.lock().unwrap().len();
    let pause = bench.fake.lane_pause.clone();
    let held = pause.lock().unwrap();
    let t2 = t1 + DIAG_REFRESH;
    let _ = diag_facts(&mut bench, t2);
    bench.press(Key::X);
    assert!(bench.nav.system.shows_ids());
    drop(held);
    let deadline = Instant::now() + Duration::from_secs(5);
    while bench.fake.diag_reads.lock().unwrap().len() <= reads_before {
        assert!(Instant::now() < deadline, "stale non-ID worker never finished");
        std::thread::sleep(Duration::from_millis(2));
    }
    std::thread::sleep(Duration::from_millis(10));
    let shown = wait_for(&mut bench, t2, |_, facts| {
        if facts.rows.len() == 1 {
            assert_eq!(facts.rows[0].label, "ids", "stale non-ID page accepted after X toggle");
            return true;
        }
        false
    });
    assert_eq!(shown.rows[0].label, "ids");
    assert!(bench.nav.system.shows_ids());
}

#[test]
fn kernel_and_system_keep_rows_while_facts_lane_runs_after_fixed_loads() {
    let mut bench = Bench::new("diag-no-blank-flash", Some(&Settings { is_debug: true, ..answered() }));
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    open_diagnostics(&mut bench);
    let t0 = Instant::now();
    wait_for(&mut bench, t0, |_, facts| facts.rows.len() == 1);
    let pause = bench.fake.lane_pause.clone();
    let held = pause.lock().unwrap();
    // Switching to System shows rows immediately while facts_lane waits.
    bench.press(Key::Down);
    let system = diag_facts(&mut bench, t0);
    assert_eq!(system.title, language::string(Section::System.label()));
    assert!(!system.rows.is_empty(), "System flashed blank after fixed loaded");
    // Switching back to Kernel shows rows immediately.
    bench.press(Key::Up);
    let kernel = diag_facts(&mut bench, t0);
    assert_eq!(kernel.title, language::string(Section::Kernel.label()));
    assert!(!kernel.rows.is_empty(), "Kernel flashed blank after fixed loaded");
    assert!(kernel.rows.iter().any(|row| row.value == language::string(Label::DiagHidden)));
    // Toggling X on Kernel keeps rows and reveals identifiers immediately.
    bench.press(Key::X);
    let revealed = diag_facts(&mut bench, t0);
    assert!(!revealed.rows.is_empty(), "Kernel flashed blank on X toggle");
    assert!(revealed.rows.iter().all(|row| row.value != language::string(Label::DiagHidden)));
    assert!(bench.nav.system.shows_ids());
    bench.press(Key::X);
    let hidden = diag_facts(&mut bench, t0);
    assert!(hidden.rows.iter().any(|row| row.value == language::string(Label::DiagHidden)));
    // Reopening Diagnostics on Kernel never flashes blank either.
    bench.press(Key::B);
    let diagnostics = row_named(&mut bench, language::text(Label::DebugRowDiagnostics));
    bench.tap(Touch::Row(diagnostics));
    let reopened = diag_facts(&mut bench, t0);
    assert_eq!(reopened.title, language::string(Section::Kernel.label()));
    assert!(!reopened.rows.is_empty(), "reopened Kernel flashed blank");
    drop(held);
    wait_for(&mut bench, t0, |_, facts| facts.rows.len() == 1);
}
