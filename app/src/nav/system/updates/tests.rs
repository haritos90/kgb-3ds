mod support;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use server::config::registry::{HEADINGS, LIST};
use server::config::{AppUpdates, Check, Settings};
use server::homebrew::latest::PACKAGE_URL;
use server::homebrew::update::{self as release, PACKAGE_FILE};
use server::platform::Media;
use server::state::{Finished, JobEnd, Kind, Reach, Subject};
use server::storage::SETTINGS_FILE;
use server::time::DateFormat;
use server::titles::kept::Build;
use ui::model::{Bottom, Fact, Key as Button, Menu, Opens, Tab, Tone, Top, Touch};

use self::support::{CountingFs, Installed, full_site, other};
use crate::app::App;
use crate::language;
use crate::nav::Nav;
use crate::nav::tests::confirm;
use crate::platform::Platform;
use crate::tests::{
    Bench, Fake, NEWER, OWN, Served, answered, launched, package, restarted, row, site, stand_in, trusted,
};
use crate::view::View;
use crate::whole::FsExt;

const HOMEBREW_ID: u64 = 0x0004_0000_000B_EEF5;

fn menu(bench: &mut Bench) -> Menu {
    let (_, bottom) = bench.screens();
    let Bottom::Menu(menu) = bottom.body else { panic!("not a menu") };
    menu
}

fn readings(bench: &mut Bench) -> Vec<Fact> {
    let (top, _) = bench.screens();
    let Top::Readings(readings) = top.body else { panic!("not readings: {:?}", top.body) };
    readings.rows
}

fn fact<'a>(facts: &'a [Fact], label: &str) -> &'a Fact {
    facts.iter().find(|fact| fact.label == label).unwrap_or_else(|| panic!("no fact {label}: {facts:?}"))
}

fn a_hint(bench: &mut Bench) -> Option<String> {
    let (top, _) = bench.screens();
    top.hints.into_iter().find(|hint| hint.keys.as_ref() == [Button::A]).map(|hint| hint.label.into_owned())
}

fn open_updates(bench: &mut Bench) {
    bench.tap(Touch::Tab(Tab::System));
    bench.screens();
    bench.press(Button::A);
    bench.screens();
}

/// Marks Wi-Fi online without crossing the start settle pause.
fn online(bench: &Bench) {
    bench.app.tick_homebrew(true, Instant::now());
}

fn bench_with(name: &str, settings: &Settings, served: Served) -> Bench {
    Bench::on_console(name, settings, Fake::installed(OWN, served))
}

#[test]
fn opening_updates_shows_facts_and_never_starts_work_or_reads_sd() {
    let inner = crate::tests::card("updates-visit-clean");
    let reads = Arc::new(AtomicUsize::new(0));
    let counting = Arc::new(CountingFs { inner, reads: reads.clone() });
    let fake = Arc::new(Fake::installed(OWN, full_site(NEWER, &other())));
    let settings = Settings { app_check: AppUpdates::Off, has_list_check: false, has_games_check: false, ..answered() };
    let app = App::trusting(fake.clone(), counting, trusted());
    app.update_settings(|current| *current = settings);
    let nav = Nav::starting(&app);
    let mut bench = Bench { view: View::new(app.plat.as_ref()), app, nav, fake };
    bench.tap(Touch::Tab(Tab::System));
    let sys = menu(&mut bench);
    assert_eq!((sys.rows.rows[0].name.as_str(), sys.rows.rows[0].value.as_str()), ("Updates", ""));
    assert_eq!(sys.rows.rows[0].opens, Opens::Page);
    reads.store(0, Ordering::Relaxed);
    bench.press(Button::A);
    let rows = readings(&mut bench);
    let shown = menu(&mut bench);
    assert_eq!(reads.load(Ordering::Relaxed), 0, "visiting Updates reads nothing from SD");
    assert!(bench.asked().is_empty() && bench.app.state.finished().is_empty(), "starts no work");
    assert_eq!(shown.title, "Updates");
    assert!(shown.has_back);
    let expected_date = language::date(server::BUILT, settings.date);
    assert_eq!(fact(&rows, "Installed").value, format!("{} · {expected_date}", server::VERSION));
    assert!(rows.iter().all(|row| row.label != "Latest" && row.label != "Downloaded"));
    assert_eq!((fact(&rows, "Checked").value.as_str(), fact(&rows, "Checked").tone), ("never", Tone::Muted));
    assert_eq!((fact(&rows, "Homebrew").value.as_str(), fact(&rows, "Homebrew").tone), ("never checked", Tone::Muted));
    let library = fact(&rows, "Game library");
    assert_eq!((library.value.as_str(), library.tone), ("never checked", Tone::Muted));
    assert_eq!(shown.rows.rows.len(), 4);
    assert_eq!(
        (shown.rows.rows[0].name.as_str(), shown.rows.rows[0].value.as_str(), shown.rows.rows[0].tone),
        ("Check for updates", "never checked", Tone::Muted)
    );
    assert_eq!(a_hint(&mut bench).as_deref(), Some("Check"));
    // Installed date follows the date format setting.
    bench.app.update_settings(|current| current.date = DateFormat::DayMonthYear);
    let rows = readings(&mut bench);
    assert_eq!(
        fact(&rows, "Installed").value,
        format!("{} · {}", server::VERSION, language::date(server::BUILT, DateFormat::DayMonthYear))
    );
}

#[test]
fn manual_check_runs_every_check_even_when_start_checks_are_off() {
    let settings = Settings { app_check: AppUpdates::Off, has_list_check: false, has_games_check: false, ..answered() };
    let mut bench = bench_with("updates-both-off", &settings, full_site(server::VERSION, &other()));
    online(&bench);
    open_updates(&mut bench);
    bench.press(Button::A);
    let checks: Vec<_> = bench
        .app
        .state
        .finished()
        .into_iter()
        .filter_map(|finished| match finished {
            Finished::Job(ended) if ended.job.kind == Kind::Check => Some((ended.job.subject, ended.end)),
            _ => None,
        })
        .collect();
    let done = [Check::List, Check::Games, Check::App].map(|check| (Subject::Check(check), JobEnd::Done));
    assert_eq!(checks, done, "each check is an Activity row of its own");
    let app_at = bench.app.homebrew.last_checked(Check::App).expect("app check time kept");
    assert!(bench.app.homebrew.last_checked(Check::List).is_some(), "list check time kept");
    let games_at = bench.app.homebrew.last_checked(Check::Games).expect("games check time kept");
    let shown = menu(&mut bench);
    let clock = language::clock(app_at, settings.time);
    assert_eq!(shown.rows.rows[0].value, format!("up to date · {clock}"));
    assert_eq!(shown.rows.rows[0].tone, Tone::Muted);
    assert_eq!(a_hint(&mut bench).as_deref(), Some("Check"));
    let rows = readings(&mut bench);
    assert!(rows.iter().all(|row| row.label != "Latest"));
    assert_eq!(fact(&rows, "Checked").value, language::moment(app_at, settings.date, settings.time));
    assert_eq!(fact(&rows, "Checked").tone, Tone::Plain);
    let library = fact(&rows, "Game library");
    let listed = format!("2 games · {}", language::clock(games_at, settings.time));
    assert_eq!((library.value.as_str(), library.tone), (listed.as_str(), Tone::Plain));
    assert!(bench.toast().is_none());
}

#[test]
fn manual_check_with_off_shows_available_then_a_downloads_and_asks() {
    let settings = Settings { app_check: AppUpdates::Off, has_list_check: false, has_games_check: false, ..answered() };
    let mut bench = bench_with("updates-off-download", &settings, full_site(NEWER, &other()));
    online(&bench);
    open_updates(&mut bench);
    bench.press(Button::A);
    assert!(!bench.asked().iter().any(|url| url == PACKAGE_URL), "off does not download on check");
    assert!(bench.screens().1.prompt.is_none());
    let shown = menu(&mut bench);
    assert_eq!((shown.rows.rows[0].value.as_str(), shown.rows.rows[0].tone), ("99.0.0 available", Tone::Good));
    assert_eq!(a_hint(&mut bench).as_deref(), Some("Download"));
    let rows = readings(&mut bench);
    assert_eq!((fact(&rows, "Latest").value.as_str(), fact(&rows, "Latest").tone), (NEWER, Tone::Good));
    assert!(rows.iter().all(|row| row.label != "Downloaded"));
    // Pressing A now downloads and asks to install.
    bench.press(Button::A);
    assert!(bench.asked().iter().any(|url| url == PACKAGE_URL));
    let (_, bottom) = bench.screens();
    assert_eq!(bottom.prompt.as_deref().map(|prompt| prompt.title.as_str()), Some("Install update?"));
    bench.press(Button::B);
    let shown = menu(&mut bench);
    assert_eq!((shown.rows.rows[0].name.as_str(), shown.rows.rows[0].value.as_str()), ("Install update", NEWER));
    assert_eq!(shown.rows.rows[0].tone, Tone::Good);
    assert_eq!(shown.rows.rows[1].name, "Check for updates");
    assert!(shown.rows.rows[1].value.starts_with("checked "));
    let rows = readings(&mut bench);
    assert_eq!(fact(&rows, "Latest").value, NEWER);
    assert!(fact(&rows, "Downloaded").value.contains(&language::size(package().len() as u64)));
}

#[test]
fn manual_check_with_install_choice_asks_and_never_auto_installs() {
    let settings =
        Settings { app_check: AppUpdates::Install, has_list_check: false, has_games_check: false, ..answered() };
    let mut bench = bench_with("updates-manual-no-auto", &settings, full_site(NEWER, &other()));
    online(&bench);
    open_updates(&mut bench);
    bench.press(Button::A);
    let (_, bottom) = bench.screens();
    assert_eq!(bottom.prompt.as_deref().map(|prompt| prompt.title.as_str()), Some("Install update?"));
    assert!(!bench.app.state.is_installing() && bench.app.state.finished_installs().is_empty());
    bench.press(Button::B);
    for _ in 0..3 {
        bench.tick();
    }
    assert!(!bench.app.state.is_installing() && bench.app.state.finished_installs().is_empty());
}

#[test]
fn failed_manual_check_toasts_once_and_start_failure_never_toasts() {
    // Offline manual check: one toast, no re-toast on revisit.
    let settings = Settings { app_check: AppUpdates::Off, has_list_check: false, has_games_check: false, ..answered() };
    let mut offline = bench_with("updates-fail-offline", &settings, Vec::new());
    open_updates(&mut offline);
    offline.press(Button::A);
    assert_eq!(offline.toast().as_deref(), Some("Not checked: no Wi-Fi"));
    assert!(offline.toast().is_none(), "toast raised once");
    let shown = menu(&mut offline);
    assert_eq!((shown.rows.rows[0].value.as_str(), shown.rows.rows[0].tone), ("could not check", Tone::Warn));
    assert_eq!(a_hint(&mut offline).as_deref(), Some("Check"));
    let rows = readings(&mut offline);
    assert_eq!((fact(&rows, "Checked").value.as_str(), fact(&rows, "Checked").tone), ("no Wi-Fi", Tone::Warn));
    for table in ["Homebrew", "Game library"] {
        assert_eq!((fact(&rows, table).value.as_str(), fact(&rows, table).tone), ("no Wi-Fi", Tone::Warn));
    }
    assert!(rows.iter().all(|row| row.label != "Latest"));
    offline.press(Button::B);
    offline.press(Button::A);
    assert!(offline.toast().is_none(), "revisiting does not re-toast");
    // Online 404 on every check: still only one toast.
    let mut http = bench_with("updates-fail-404", &settings, Vec::new());
    online(&http);
    open_updates(&mut http);
    http.press(Button::A);
    assert_eq!(http.toast().as_deref(), Some("Not checked: GitHub answered an error (404)"));
    assert!(http.toast().is_none(), "one toast when every check fails");
    let rows = readings(&mut http);
    assert_eq!(fact(&rows, "Checked").value, "GitHub answered an error (404)");
    for table in ["Homebrew", "Game library"] {
        assert_eq!(fact(&rows, table).value, "GitHub answered an error (404)");
    }
    // Automatic start check failure never raises a toast.
    let auto_settings = Settings { app_check: AppUpdates::Download, has_list_check: true, ..answered() };
    let auto = bench_with("updates-auto-fail", &auto_settings, Vec::new());
    auto.tick();
    assert!(auto.toast().is_none());
}

#[test]
fn checking_and_downloading_disable_a_and_show_live_values() {
    let settings = Settings { app_check: AppUpdates::Off, has_list_check: false, has_games_check: false, ..answered() };
    let mut bench = bench_with("updates-live", &settings, full_site(NEWER, &other()));
    open_updates(&mut bench);
    bench.app.homebrew.mark_checking();
    assert_eq!(
        (menu(&mut bench).rows.rows[0].value.as_str(), menu(&mut bench).rows.rows[0].tone),
        ("checking", Tone::Muted)
    );
    assert_eq!(a_hint(&mut bench), None);
    let rows = readings(&mut bench);
    assert_eq!(fact(&rows, "Checked").value, "checking");
    assert_eq!(fact(&rows, "Homebrew").value, "checking");
    assert_eq!(fact(&rows, "Game library").value, "checking");
    bench.press(Button::A);
    assert!(bench.asked().is_empty(), "A does nothing while checking");
    // Downloading shows version and percent, A does nothing.
    let active = bench.app.state.begin(release::job(NEWER), 1000, Reach::Anywhere);
    active.transfer.add(400);
    bench.app.homebrew.mark_downloading(NEWER);
    let shown = menu(&mut bench);
    assert_eq!((shown.rows.rows[0].value.as_str(), shown.rows.rows[0].tone), ("99.0.0 · 40%", Tone::Accent));
    assert_eq!(a_hint(&mut bench), None);
    bench.press(Button::A);
    assert!(bench.asked().is_empty(), "A does nothing while downloading");
    drop(active);
}

#[test]
fn updates_settings_save_immediately_and_are_absent_from_settings() {
    let settings = Settings { app_check: AppUpdates::Download, has_list_check: true, ..answered() };
    let mut bench = bench_with("updates-settings", &settings, Vec::new());
    // Settings no longer lists the two update rows.
    bench.tap(Touch::Tab(Tab::System));
    bench.press(Button::Down);
    bench.press(Button::A);
    let mut seen = Vec::new();
    for _ in 0..LIST.len() - HEADINGS.len() {
        let (top, _) = bench.screens();
        let Top::Setting(help) = top.body else { panic!("not a setting card") };
        seen.push(help.name);
        bench.press(Button::Down);
    }
    assert!(
        !seen.iter().any(|name| name == "KGB updates" || (name.starts_with("Check ") && name.ends_with(" at start"))),
        "{seen:?}"
    );
    bench.press(Button::B);
    // Updates draws both settings under Updates and saves.
    bench.press(Button::Up);
    bench.press(Button::A);
    bench.press(Button::Down);
    let (top, _) = bench.screens();
    let Top::Setting(help) = top.body else { panic!("not KGB updates card") };
    assert_eq!((help.group.as_str(), help.name.as_str()), ("Updates", "KGB updates"));
    bench.press(Button::A);
    assert!(menu(&mut bench).picker.is_some());
    bench.press(Button::Down);
    bench.press(Button::A);
    assert_eq!(bench.app.state.settings().app_check, AppUpdates::Install);
    let saved = String::from_utf8(bench.app.sd.read_all(SETTINGS_FILE).unwrap()).unwrap();
    assert!(saved.contains("app_check=install"), "{saved}");
    // Flip Check homebrew at start.
    bench.press(Button::Down);
    let (top, _) = bench.screens();
    let Top::Setting(help) = top.body else { panic!("not homebrew switch card") };
    assert_eq!((help.group.as_str(), help.name.as_str()), ("Updates", "Check homebrew at start"));
    bench.press(Button::A);
    assert!(!bench.app.state.settings().has_list_check);
    let saved = String::from_utf8(bench.app.sd.read_all(SETTINGS_FILE).unwrap()).unwrap();
    assert!(saved.contains("homebrew_at_start=off"), "{saved}");
    // The game library's switch follows, and leaves the others.
    bench.press(Button::Down);
    let (top, _) = bench.screens();
    let Top::Setting(help) = top.body else { panic!("not the games switch card") };
    assert_eq!((help.group.as_str(), help.name.as_str()), ("Updates", "Check game library at start"));
    bench.press(Button::A);
    let kept = bench.app.state.settings();
    assert_eq!((kept.app_check, kept.has_list_check, kept.has_games_check), (AppUpdates::Install, false, false));
    let saved = String::from_utf8(bench.app.sd.read_all(SETTINGS_FILE).unwrap()).unwrap();
    assert!(saved.contains("games_at_start=off"), "{saved}");
}

#[test]
fn deleting_or_installing_updates_the_page_and_system_row() {
    // Checked then deleted: available, with A Download.
    let mut bench = launched(
        "updates-delete-session",
        AppUpdates::Download,
        Fake::installed(OWN, site(NEWER, &package(), &stand_in())),
    );
    bench.tick();
    bench.screens();
    bench.press(Button::B);
    open_updates(&mut bench);
    bench.press(Button::A);
    bench.press(Button::X);
    let shown = menu(&mut bench);
    assert_eq!(
        (shown.rows.rows[0].name.as_str(), shown.rows.rows[0].value.as_str()),
        ("Check for updates", "99.0.0 available")
    );
    assert_eq!(a_hint(&mut bench).as_deref(), Some("Download"));
    // Kept from earlier launch, deleted: says checked.
    let first = launched(
        "updates-delete-kept",
        AppUpdates::Download,
        Fake::installed(OWN, site(NEWER, &package(), &stand_in())),
    );
    first.tick();
    first.app.update_settings(|current| current.app_check = AppUpdates::Off);
    let mut next = restarted(&first, Vec::new());
    open_updates(&mut next);
    next.press(Button::A);
    next.press(Button::X);
    let shown = menu(&mut next);
    assert!(shown.rows.rows[0].value.starts_with("checked "), "{}", shown.rows.rows[0].value);
    assert_eq!(a_hint(&mut next).as_deref(), Some("Check"));
    // Installing clears the waiting release once tick runs.
    let mut installing = launched(
        "updates-install-clears",
        AppUpdates::Download,
        Fake::installed(OWN, site(NEWER, &package(), &stand_in())),
    );
    installing.tick();
    installing.screens();
    installing.press(Button::B);
    open_updates(&mut installing);
    installing.press(Button::A);
    confirm(&mut installing);
    assert!(installing.installed());
    assert!(installing.app.sd.stat(PACKAGE_FILE).is_err());
    installing.nav.tick(&installing.app, true);
    assert!(installing.app.homebrew.ready().is_none());
    assert_eq!(menu(&mut installing).rows.rows[0].name, "Check for updates");
    installing.press(Button::B);
    assert_eq!(menu(&mut installing).rows.rows[0].value, "");
}

#[test]
fn homebrew_outdated_count_shows_on_updates_without_visiting_titles() {
    let relay = row("Relay", "v3.2.1", &format!("{HOMEBREW_ID:X}"), "");
    let settings = Settings { app_check: AppUpdates::Off, has_list_check: false, has_games_check: false, ..answered() };
    let mut bench = bench_with("updates-homebrew-count", &settings, full_site(server::VERSION, &relay));
    // 0x0400 is v1.0.0, behind v3.2.1.
    let one = Installed(vec![Build { id: HOMEBREW_ID, media: Media::Sd, version: 0x0400, size: 1 << 20 }]);
    bench.fake.listing().list(&one, None).unwrap();
    online(&bench);
    // Start scan finishes via ticks without ever visiting Titles.
    let deadline = Instant::now() + Duration::from_secs(3);
    while bench.nav.titles.outdated_homebrew().is_none() {
        bench.nav.tick(&bench.app, true);
        assert!(Instant::now() < deadline, "start scan never finished");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(bench.nav.titles.outdated_homebrew(), Some(0), "no table yet");
    open_updates(&mut bench);
    bench.press(Button::A);
    // Tick picks up the newly written table and rescans.
    let deadline = Instant::now() + Duration::from_secs(3);
    while bench.nav.titles.outdated_homebrew() != Some(1) {
        bench.nav.tick(&bench.app, true);
        assert!(Instant::now() < deadline, "outdated count never updated");
        std::thread::sleep(Duration::from_millis(5));
    }
    let at = bench.app.homebrew.last_checked(Check::List).unwrap();
    let clock = language::clock(at, settings.time);
    let rows = readings(&mut bench);
    assert_eq!(
        (fact(&rows, "Homebrew").value.as_str(), fact(&rows, "Homebrew").tone),
        (format!("1 update · {clock}").as_str(), Tone::Good)
    );
    // With zero outdated homebrew, Homebrew says up to date.
    let mut current = bench_with("updates-homebrew-zero", &settings, full_site(server::VERSION, &other()));
    current.fake.listing().list(&Installed(Vec::new()), None).unwrap();
    online(&current);
    let deadline = Instant::now() + Duration::from_secs(3);
    while current.nav.titles.outdated_homebrew().is_none() {
        current.nav.tick(&current.app, true);
        assert!(Instant::now() < deadline, "start scan never finished");
        std::thread::sleep(Duration::from_millis(5));
    }
    open_updates(&mut current);
    current.press(Button::A);
    let at = current.app.homebrew.last_checked(Check::List).unwrap();
    let clock = language::clock(at, settings.time);
    let rows = readings(&mut current);
    assert_eq!(
        (fact(&rows, "Homebrew").value.as_str(), fact(&rows, "Homebrew").tone),
        (format!("up to date · {clock}").as_str(), Tone::Plain)
    );
}

#[test]
fn a_failed_games_check_warns_alone_and_a_kept_count_stays() {
    let settings = Settings { app_check: AppUpdates::Off, has_list_check: false, ..answered() };
    let mut first = bench_with("updates-library", &settings, full_site(server::VERSION, &other()));
    first.tick();
    open_updates(&mut first);
    let rows = readings(&mut first);
    let (checked, library) = (fact(&rows, "Checked"), fact(&rows, "Game library"));
    assert!(library.value.starts_with("2 games · "), "{}", library.value);
    assert_eq!((checked.value.as_str(), fact(&rows, "Homebrew").value.as_str()), ("never", "never checked"));
    // Another launch shows what the card holds, then the failure.
    let mut next = restarted(&first, Vec::new());
    open_updates(&mut next);
    assert_eq!(fact(&readings(&mut next), "Game library").value, library.value);
    next.tick();
    let rows = readings(&mut next);
    let library = fact(&rows, "Game library");
    assert_eq!((library.value.as_str(), library.tone), ("GitHub answered an error (404)", Tone::Warn));
    assert_eq!(fact(&rows, "Homebrew").value, "never checked");
    let row = &menu(&mut next).rows.rows[0];
    assert_eq!((row.value.as_str(), row.tone), ("could not check", Tone::Warn));
}
