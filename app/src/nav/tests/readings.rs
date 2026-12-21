//! The System tab reads the console while the meter shows.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use crate::platform::{Areas, Memory};
use server::config::Settings;
use server::lock::LockExt;
use server::platform::{CoreLoad, Space};
use server::state::{Ask, Watch};
use ui::Label;
use ui::model::{Bottom, Gauge, Key, Panel, Tab, Top, Touch};

use crate::language;
use crate::meter;
use crate::period::SAMPLE_APART;
use crate::tests::{Bench, answered};

/// Past the least gap between two readings.
const LONG_ENOUGH: Duration = Duration::from_millis(550);
const NETWORK: &str = "Home Wi-Fi";
const MB: u64 = 1024 * 1024;

/// The System tab, with cores and a network.
fn console(name: &str) -> Bench {
    let mut bench = Bench::new(name, Some(&answered()));
    *bench.fake.cores.locked() = vec![CoreLoad { core: 0, percent: Some(40) }, CoreLoad { core: 1, percent: None }];
    *bench.fake.network.locked() = Some(NETWORK.to_string());
    bench.tap(Touch::Tab(Tab::System));
    bench
}

fn taken(bench: &Bench) -> usize {
    bench.fake.readings_taken.load(Ordering::Relaxed)
}

/// One loop tick, a reading's gap after the last.
fn tick(bench: &mut Bench, is_lit: bool) {
    std::thread::sleep(LONG_ENOUGH);
    bench.nav.tick(&bench.app, is_lit);
}

fn panels(bench: &mut Bench) -> Vec<Panel> {
    let (top, _) = bench.screens();
    let Top::System(panels) = top.body else { panic!("not the System panels") };
    panels
}

fn panel(panels: &[Panel], label: Label) -> &[Gauge] {
    let title = language::text(label);
    &panels.iter().find(|panel| panel.title == title).unwrap_or_else(|| panic!("no panel {title}")).rows
}

fn value(rows: &[Gauge], label: Label) -> &str {
    let name = language::text(label);
    &rows.iter().find(|row| row.label == name).unwrap_or_else(|| panic!("no row {name}")).value
}

/// Opens the menu row named `label`.
fn open(bench: &mut Bench, label: Label) {
    let name = language::text(label);
    let (_, bottom) = bench.screens();
    let Bottom::Menu(menu) = bottom.body else { panic!("no menu") };
    let at = menu.rows.rows.iter().position(|row| row.name == name).expect("a row of that name");
    bench.tap(Touch::Row(at));
}

#[test]
fn the_first_page_fills_load_and_wi_fi_when_the_tab_is_entered() {
    let mut bench = console("readings-fill");
    tick(&mut bench, true);
    let panels = panels(&mut bench);
    let load = panel(&panels, Label::PanelLoad);
    let core = |id: i32| language::fill(Label::GaugeCore, &[&id.to_string()]);
    let labels: Vec<&str> = load.iter().map(|row| row.label.as_str()).collect();
    assert_eq!(labels, [core(0).as_str(), core(1).as_str(), language::text(Label::GaugeAppRam)]);
    assert_eq!(load[0].level, Some(40));
    assert_eq!(load[1].value, language::text(Label::GaugeSystem), "the system core is never measured");
    let wifi = value(panel(&panels, Label::PanelNetwork), Label::GaugeWifi);
    assert!(wifi.starts_with(NETWORK), "{wifi}");
}

#[test]
fn the_rates_are_not_zero_after_traffic() {
    let mut bench = console("readings-rates");
    for _ in 0..3 {
        bench.app.state.received(None, 600_000);
        bench.app.state.sent(None, 90_000);
        tick(&mut bench, true);
        let panels = panels(&mut bench);
        let network = panel(&panels, Label::PanelNetwork);
        let zero = meter::rate(0);
        // A late tick restarts the history; the next mends it.
        if value(network, Label::GaugeReceive) != zero && value(network, Label::GaugeSend) != zero {
            return;
        }
    }
    panic!("the rates stayed at zero");
}

#[test]
fn no_reading_is_taken_where_the_page_does_not_draw_the_meter() {
    let mut bench = console("readings-pages");
    for page in [Label::MenuUpdates, Label::MenuSettings, Label::MenuLog] {
        open(&mut bench, page);
        assert!(!bench.nav.system.is_at_menu());
        let before = taken(&bench);
        tick(&mut bench, true);
        assert_eq!(taken(&bench), before, "{page:?} takes no reading");
        // Back on the first page, the next tick reads again.
        bench.press(Key::B);
        assert!(bench.nav.system.is_at_menu());
        tick(&mut bench, true);
        assert_eq!(taken(&bench), before + 1, "back from {page:?}");
    }
}

#[test]
fn dark_screens_take_no_reading() {
    let mut bench = console("readings-dark");
    let before = taken(&bench);
    tick(&mut bench, false);
    assert_eq!(taken(&bench), before);
    tick(&mut bench, true);
    assert_eq!(taken(&bench), before + 1);
    assert!(SAMPLE_APART < LONG_ENOUGH, "each tick is past the least gap, so the rule alone decides");
}

#[test]
fn dark_screens_are_read_while_a_page_watches() {
    let mut bench = console("readings-watched");
    let state = bench.app.state.clone();
    let ask = Ask { watcher: 1, since: 0, until: Instant::now() };
    assert!(matches!(state.watch(ask, &|| true), Watch::Nothing));
    let before = taken(&bench);
    tick(&mut bench, false);
    assert_eq!(taken(&bench), before + 1, "the page sees the gauges");
    state.leave(1);
    tick(&mut bench, false);
    assert_eq!(taken(&bench), before + 1, "the page left");
}

#[test]
fn another_tab_takes_no_reading() {
    let mut bench = console("readings-tabs");
    bench.tap(Touch::Tab(Tab::Home));
    let before = taken(&bench);
    tick(&mut bench, true);
    assert_eq!(taken(&bench), before);
}

/// A New model at its usual use.
fn fill_memory(bench: &Bench) {
    let space = |used: u64, total: u64| Space { free: (total - used) * MB, total: total * MB };
    *bench.fake.memory.locked() = Memory {
        heap: space(5, 55),
        linear: space(2, 4),
        limit: space(64, 64),
        areas: Areas { application: space(64, 124), system: space(70, 100), base: space(26, 32) },
    };
}

/// The Monitor of a New model.
fn monitor(name: &str) -> Bench {
    opened(Bench::new(name, Some(&debugging())))
}

fn debugging() -> Settings {
    Settings { is_debug: true, ..answered() }
}

/// `bench` with the Monitor opened by taps.
fn opened(mut bench: Bench) -> Bench {
    bench.tap(Touch::Tab(Tab::System));
    let debug = scroll_to(&mut bench, Label::MenuDebug);
    bench.tap(Touch::Row(debug));
    let at = scroll_to(&mut bench, Label::DebugRowMonitor);
    // The first tap selects the row, the second opens.
    bench.tap(Touch::Row(at));
    bench.tap(Touch::Row(at));
    bench
}

/// The menu row named `label`, scrolling down to it.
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

fn pairs(rows: &[Gauge]) -> Vec<(&str, &str)> {
    rows.iter().map(|row| (row.label.as_str(), row.value.as_str())).collect()
}

#[test]
fn the_console_panel_names_the_ram_it_is_built_with() {
    let rows = |mut bench: Bench| {
        tick(&mut bench, true);
        let panels = panels(&mut bench);
        panel(&panels, Label::PanelConsole).to_vec()
    };
    let new = rows(console("memory-new"));
    let labels: Vec<&str> = new.iter().map(|row| row.label.as_str()).collect();
    let names = [Label::GaugeModel, Label::GaugeSystem, Label::GaugeRam, Label::GaugeAddress, Label::FactUptime];
    assert_eq!(labels, names.map(language::text), "RAM follows the system version");
    assert_eq!(value(&new, Label::GaugeRam), "256 MB");
    let mut old = Bench::old_3ds("memory-old", &answered());
    old.tap(Touch::Tab(Tab::System));
    let old = rows(old);
    assert_eq!(value(&old, Label::GaugeRam), "128 MB");
}

#[test]
fn the_load_panel_ends_with_the_apps_use_of_its_share() {
    let mut bench = console("memory-load");
    fill_memory(&bench);
    tick(&mut bench, true);
    let panels = panels(&mut bench);
    let load = panel(&panels, Label::PanelLoad);
    let last = load.last().expect("rows");
    assert_eq!((last.label.as_str(), last.value.as_str()), (language::text(Label::GaugeAppRam), "12 / 64 MB"));
    assert_eq!(last.level, Some(18));
}

#[test]
fn the_monitor_shows_the_three_areas_under_the_installed_size() {
    let mut bench = monitor("memory-areas");
    fill_memory(&bench);
    tick(&mut bench, true);
    let (top, _) = bench.screens();
    let Top::Monitor(monitor) = top.body else { panic!("not the Monitor") };
    let memory = &monitor.panels[0];
    assert_eq!((memory.title.as_str(), memory.note.as_str()), (language::text(Label::PanelMemory), "256 MB"));
    let names = [Label::AreaApplication, Label::AreaSystem, Label::AreaBase].map(language::text);
    let values = ["64 / 124 MB", "70 / 100 MB", "26 / 32 MB"];
    assert_eq!(pairs(&memory.rows), names.into_iter().zip(values).collect::<Vec<_>>());
    let levels: Vec<Option<u8>> = memory.rows.iter().map(|row| row.level).collect();
    assert_eq!(levels, [Some(51), Some(70), Some(81)]);
}

/// The listed rows, and the row the cursor is on.
fn listed(bench: &mut Bench) -> (Vec<(String, String)>, usize) {
    let (_, bottom) = bench.screens();
    let Bottom::Menu(menu) = bottom.body else { panic!("no menu") };
    let rows = menu.rows.rows.into_iter().map(|row| (row.name, row.value)).collect();
    (rows, menu.rows.first + menu.rows.cursor.expect("a cursor"))
}

#[test]
fn the_monitor_list_scrolls_through_the_pools_to_the_processors() {
    let mut bench = monitor("memory-pools");
    fill_memory(&bench);
    tick(&mut bench, true);
    let (first, at) = listed(&mut bench);
    assert_eq!(at, 0);
    assert!(first.iter().all(|(name, _)| name != language::text(Label::MonitorAppMemory)));
    for _ in 0..8 {
        bench.press(Key::Down);
    }
    let (rows, at) = listed(&mut bench);
    assert_eq!(at, 8, "the cursor reaches the last pool");
    let last: Vec<(&str, &str)> =
        rows[rows.len() - 3..].iter().map(|(name, value)| (name.as_str(), value.as_str())).collect();
    let names = [Label::MonitorAppMemory, Label::MonitorAppHeap, Label::MonitorLinearHeap].map(language::text);
    assert_eq!(last, names.into_iter().zip(["12 / 64 MB", "5 / 55 MB", "2 / 4 MB"]).collect::<Vec<_>>());
    for _ in 0..3 {
        bench.press(Key::Down);
    }
    assert_eq!(listed(&mut bench).1, 11, "the cursor reaches the last row");
    bench.press(Key::Down);
    assert_eq!(listed(&mut bench).1, 0, "one more step wraps to the first row");
}

/// The Monitor's last three rows, the console having `count` cores.
fn processors(mut bench: Bench, count: i32) -> Vec<(String, String)> {
    *bench.fake.cores.locked() = (0..count).map(|core| CoreLoad { core, percent: (core != 1).then_some(10) }).collect();
    tick(&mut bench, true);
    for _ in 0..11 {
        bench.press(Key::Down);
    }
    let (rows, at) = listed(&mut bench);
    assert_eq!(at, 11);
    rows[rows.len() - 3..].to_vec()
}

#[test]
fn the_monitor_list_ends_with_the_console_s_processors() {
    let names = [Label::MonitorArm11, Label::MonitorArm9, Label::MonitorArm7].map(language::text);
    let roles = ["Boot and storage", "DS and GBA modes"];
    let list = |arm11: &str| names.iter().map(ToString::to_string).zip([arm11, roles[0], roles[1]].map(String::from));
    assert_eq!(processors(monitor("arm-new"), 4), list("4 cores · 804 MHz").collect::<Vec<_>>());
    let old = opened(Bench::old_3ds("arm-old", &debugging()));
    assert_eq!(processors(old, 2), list("2 cores · 268 MHz").collect::<Vec<_>>());
}

#[test]
fn the_load_panel_names_the_processor_beside_its_clock() {
    let note = |mut bench: Bench| {
        tick(&mut bench, true);
        let panels = panels(&mut bench);
        let title = language::text(Label::PanelLoad);
        panels.into_iter().find(|panel| panel.title == title).expect("the Load panel").note
    };
    assert_eq!(note(console("clock-new")), "ARM11 · 804 MHz");
    let mut old = Bench::old_3ds("clock-old", &answered());
    *old.fake.cores.locked() = vec![CoreLoad { core: 0, percent: Some(40) }, CoreLoad { core: 1, percent: None }];
    old.tap(Touch::Tab(Tab::System));
    assert_eq!(note(old), "ARM11 · 268 MHz");
}
