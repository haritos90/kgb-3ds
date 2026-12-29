mod cores;
mod cores_safety;
mod notices;
mod rows;
mod support;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use crate::nav::system::{SETTINGS_ROWS, TEST_SETTINGS_HEADINGS};
use server::config::{AppUpdates, Check, Settings};
use server::homebrew::update::{self as release, PACKAGE_FILE, PACKAGE_NAME};
use server::platform::Media;
use server::state::{Finished, JobEnd, Kind, Reach, Subject};
use server::storage::SETTINGS_FILE;
use server::time::DateFormat;
use ui::model::{Bottom, Fact, Key as Button, Menu, MenuRow, Opens, Tab, Tone, Top, Touch};

use self::support::{CountingFs, full_site, other};
use crate::app::App;
use crate::language;
use crate::nav::tests::{answer, confirm};
use crate::tests::{
    Bench, Fake, Installed, NEWER, OWN, Served, answered, launched, package, package_url, restarted, row, site,
    stand_in, trusted, wait_until,
};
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

/// The page's row called `name`: its value and tone.
fn shown_on(bench: &mut Bench, name: &str) -> (String, Tone) {
    let rows = menu(bench).rows.rows;
    let row: MenuRow = rows.into_iter().find(|row| row.name == name).unwrap_or_else(|| panic!("no row {name}"));
    (row.value, row.tone)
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
    let mut bench = Bench::with(app, fake);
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
    assert_eq!((fact(&rows, "Checked").value.as_str(), fact(&rows, "Checked").tone), ("Never", Tone::Muted));
    for table in ["Homebrew", "Game library"] {
        assert_eq!((fact(&rows, table).value.as_str(), fact(&rows, table).tone), ("Never", Tone::Muted));
    }
    assert_eq!(
        (fact(&rows, "Core templates").value.as_str(), fact(&rows, "Core templates").tone),
        ("Never", Tone::Muted)
    );
    let names: Vec<_> = shown.rows.rows.iter().map(|row| row.name.as_str()).collect();
    assert_eq!(names, ["KGB", "Homebrew", "Game library", "Core templates", "KGB updates", "Check homebrew at start"]);
    assert_eq!(shown.rows.total, 7);
    for name in ["KGB", "Homebrew", "Game library", "Core templates"] {
        assert_eq!(shown_on(&mut bench, name), ("Never checked".into(), Tone::Muted));
    }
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
    let mut bench =
        support::with_test_cores(bench_with("updates-both-off", &settings, full_site(server::VERSION, &other())));
    online(&bench);
    open_updates(&mut bench);
    bench.press(Button::X);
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
    let mut done: Vec<_> = Check::ALL.into_iter().map(|check| (Subject::Check(check), JobEnd::Done)).collect();
    done.push((Subject::Title("Core templates".into()), JobEnd::Done));
    assert_eq!(checks, done, "each check is a job of its own");
    let app_at = bench.app.homebrew.last_checked(Check::App).expect("app check time kept");
    let list_at = bench.app.homebrew.last_checked(Check::List).expect("list check time kept");
    let games_at = bench.app.homebrew.last_checked(Check::Games).expect("games check time kept");
    let clock = |at| language::clock(at, settings.time);
    assert_eq!(shown_on(&mut bench, "KGB"), (format!("Up to date · {}", clock(app_at)), Tone::Muted));
    // Without a list of titles, nobody knows which are behind.
    assert_eq!(shown_on(&mut bench, "Homebrew"), (format!("Checked {}", clock(list_at)), Tone::Muted));
    assert_eq!(shown_on(&mut bench, "Game library"), (format!("Up to date · {}", clock(games_at)), Tone::Muted));
    assert_eq!(a_hint(&mut bench).as_deref(), Some("Check"));
    let rows = readings(&mut bench);
    assert!(rows.iter().all(|row| row.label != "Latest"));
    let moment = |at| language::moment(at, settings.date, settings.time);
    let wanted = [moment(app_at), format!("Checked {}", moment(list_at)), format!("2 games · {}", moment(games_at))];
    for (label, value) in ["Checked", "Homebrew", "Game library"].into_iter().zip(wanted) {
        assert_eq!((&fact(&rows, label).value, fact(&rows, label).tone), (&value, Tone::Plain));
    }
    assert!(bench.toast().is_none());
}

#[test]
fn manual_check_with_off_shows_available_then_a_downloads_and_asks() {
    let settings = Settings { app_check: AppUpdates::Off, has_list_check: false, has_games_check: false, ..answered() };
    let mut bench = bench_with("updates-off-download", &settings, full_site(NEWER, &other()));
    online(&bench);
    open_updates(&mut bench);
    bench.press(Button::A);
    assert!(!bench.asked().iter().any(|url| url.ends_with(PACKAGE_NAME)), "off does not download on check");
    assert!(bench.screens().1.prompt.is_none());
    let shown = menu(&mut bench);
    assert_eq!((shown.rows.rows[0].value.as_str(), shown.rows.rows[0].tone), ("99.0.0 available", Tone::Good));
    assert_eq!(a_hint(&mut bench).as_deref(), Some("Download"));
    let rows = readings(&mut bench);
    assert_eq!((fact(&rows, "Latest").value.as_str(), fact(&rows, "Latest").tone), (NEWER, Tone::Good));
    assert!(rows.iter().all(|row| row.label != "Downloaded"));
    // Pressing A now downloads and asks to install.
    bench.press(Button::A);
    assert!(bench.asked().contains(&package_url(NEWER)));
    let (_, bottom) = bench.screens();
    assert_eq!(bottom.prompt.as_deref().map(|prompt| prompt.title.as_str()), Some("Install update?"));
    bench.press(Button::B);
    let shown = menu(&mut bench);
    assert_eq!((shown.rows.rows[0].name.as_str(), shown.rows.rows[0].value.as_str()), ("Install update", NEWER));
    assert_eq!(shown.rows.rows[0].tone, Tone::Good);
    assert_eq!(shown.rows.rows[1].name, "KGB");
    assert!(shown.rows.rows[1].value.starts_with("Checked "));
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
    offline.press(Button::X);
    assert_eq!(offline.toast().as_deref(), Some("KGB not checked: no Wi-Fi"));
    assert!(offline.toast().is_none(), "toast raised once");
    for name in ["KGB", "Homebrew", "Game library"] {
        assert_eq!(shown_on(&mut offline, name), ("No Wi-Fi".into(), Tone::Warn));
    }
    assert_eq!(a_hint(&mut offline).as_deref(), Some("Check"));
    let rows = readings(&mut offline);
    assert_eq!((fact(&rows, "Checked").value.as_str(), fact(&rows, "Checked").tone), ("No Wi-Fi", Tone::Warn));
    for table in ["Homebrew", "Game library"] {
        assert_eq!((fact(&rows, table).value.as_str(), fact(&rows, table).tone), ("No Wi-Fi", Tone::Warn));
    }
    assert!(rows.iter().all(|row| row.label != "Latest"));
    offline.press(Button::B);
    offline.press(Button::A);
    assert!(offline.toast().is_none(), "revisiting does not re-toast");
    // Online 404 on every check: still only one toast.
    let mut http = bench_with("updates-fail-404", &settings, Vec::new());
    online(&http);
    open_updates(&mut http);
    http.press(Button::X);
    assert_eq!(http.toast().as_deref(), Some("KGB not checked: GitHub answered an error (404)"));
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
        ("Checking", Tone::Muted)
    );
    assert_eq!(a_hint(&mut bench), None);
    let rows = readings(&mut bench);
    assert!(rows.iter().all(|row| row.value != "Checking"), "the rows say it");
    bench.press(Button::A);
    assert!(bench.asked().is_empty(), "A does nothing while checking");
    // Downloading shows version and percent, A does nothing.
    let active = bench.app.state.begin(release::job(NEWER), 1000, Reach::Anywhere);
    active.transfer.add(400);
    bench.app.homebrew.mark_downloading(NEWER);
    let shown = menu(&mut bench);
    assert_eq!((shown.rows.rows[0].value.as_str(), shown.rows.rows[0].tone), ("Downloading 99.0.0 · 40%", Tone::Good));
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
    for _ in 0..SETTINGS_ROWS - TEST_SETTINGS_HEADINGS.len() {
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
    (0..4).for_each(|_| drop(bench.press(Button::Down)));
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
    answer(&mut bench, Button::B);
    open_updates(&mut bench);
    bench.press(Button::A);
    answer(&mut bench, Button::X);
    let shown = menu(&mut bench);
    assert_eq!((shown.rows.rows[0].name.as_str(), shown.rows.rows[0].value.as_str()), ("KGB", "99.0.0 available"));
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
    answer(&mut next, Button::X);
    let shown = menu(&mut next);
    assert!(shown.rows.rows[0].value.starts_with("Checked "), "{}", shown.rows.rows[0].value);
    assert_eq!(a_hint(&mut next).as_deref(), Some("Check"));
    // Installing clears the waiting release once tick runs.
    let mut installing = launched(
        "updates-install-clears",
        AppUpdates::Download,
        Fake::installed(OWN, site(NEWER, &package(), &stand_in())),
    );
    installing.tick();
    installing.screens();
    answer(&mut installing, Button::B);
    open_updates(&mut installing);
    installing.press(Button::A);
    confirm(&mut installing);
    assert!(installing.installed());
    assert!(installing.app.sd.stat(PACKAGE_FILE).is_err());
    installing.nav.tick(&installing.app, true);
    assert!(installing.app.homebrew.ready().is_none());
    assert_eq!(menu(&mut installing).rows.rows[0].name, "KGB");
    installing.press(Button::B);
    assert_eq!(menu(&mut installing).rows.rows[0].value, "");
}

#[test]
fn homebrew_outdated_count_shows_on_updates_without_visiting_titles() {
    let relay = row("Relay", "v3.2.1", &format!("{HOMEBREW_ID:X}"), "");
    let settings = Settings { app_check: AppUpdates::Off, has_list_check: false, has_games_check: false, ..answered() };
    let mut bench = bench_with("updates-homebrew-count", &settings, full_site(server::VERSION, &relay));
    // 0x0400 is v1.0.0, behind v3.2.1.
    bench.read_titles(&[Installed { id: HOMEBREW_ID, media: Media::Sd, version: 0x0400, product: "CTR-P-CTAP" }]);
    online(&bench);
    // Start scan finishes via ticks without ever visiting Titles.
    wait_until(
        || {
            bench.nav.tick(&bench.app, true);
            bench.nav.titles.outdated_homebrew().is_some()
        },
        "start scan never finished",
    );
    assert_eq!(bench.nav.titles.outdated_homebrew(), Some(0), "no table yet");
    open_updates(&mut bench);
    bench.press(Button::Down);
    bench.press(Button::A);
    // Tick picks up the newly written table and rescans.
    wait_until(
        || {
            bench.nav.tick(&bench.app, true);
            bench.nav.titles.outdated_homebrew() == Some(1)
        },
        "outdated count never updated",
    );
    let at = bench.app.homebrew.last_checked(Check::List).unwrap();
    let clock = language::clock(at, settings.time);
    assert_eq!(shown_on(&mut bench, "Homebrew"), (format!("1 update · {clock}"), Tone::Good));
    let moment = language::moment(at, settings.date, settings.time);
    assert_eq!(fact(&readings(&mut bench), "Homebrew").value, format!("Checked {moment}"));
    // With zero outdated homebrew, Homebrew says up to date.
    let mut current = bench_with("updates-homebrew-zero", &settings, full_site(server::VERSION, &other()));
    current.read_titles(&[]);
    online(&current);
    wait_until(
        || {
            current.nav.tick(&current.app, true);
            current.nav.titles.outdated_homebrew().is_some()
        },
        "start scan never finished",
    );
    open_updates(&mut current);
    current.press(Button::Down);
    current.press(Button::A);
    wait_until(
        || {
            current.nav.tick(&current.app, true);
            current.nav.titles.outdated_homebrew().is_some()
        },
        "the new table was never read",
    );
    let at = current.app.homebrew.last_checked(Check::List).unwrap();
    let clock = language::clock(at, settings.time);
    assert_eq!(shown_on(&mut current, "Homebrew"), (format!("Up to date · {clock}"), Tone::Muted));
}

#[test]
fn homebrew_is_not_called_up_to_date_before_its_new_table_is_read() {
    let relay = row("Relay", "v3.2.1", &format!("{HOMEBREW_ID:X}"), "");
    let mut bench = rows::page("updates-homebrew-unread", full_site(server::VERSION, &relay));
    bench.read_titles(&[Installed { id: HOMEBREW_ID, media: Media::Sd, version: 0x0400, product: "CTR-P-CTAP" }]);
    let counted = |bench: &mut Bench, wanted: usize| {
        let tick = || {
            bench.nav.tick(&bench.app, true);
            bench.nav.titles.outdated_homebrew() == Some(wanted)
        };
        wait_until(tick, "never counted");
    };
    counted(&mut bench, 0);
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let held = bench.fake.lane_pause.hold();
    bench.press(Button::Down);
    bench.press(Button::A);
    let checked = |bench: &mut Bench| shown_on(bench, "Homebrew").0.starts_with("Checked ");
    assert!(checked(&mut bench), "before the next tick");
    bench.nav.tick(&bench.app, true);
    assert!(checked(&mut bench), "while the table is read");
    drop(held);
    counted(&mut bench, 1);
    assert!(shown_on(&mut bench, "Homebrew").0.starts_with("1 update · "));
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
    assert_eq!((checked.value.as_str(), fact(&rows, "Homebrew").value.as_str()), ("Never", "Never"));
    // Another launch shows what the card holds, then the failure.
    let mut next = restarted(&first, Vec::new());
    open_updates(&mut next);
    assert_eq!(fact(&readings(&mut next), "Game library").value, library.value);
    next.tick();
    let rows = readings(&mut next);
    let library = fact(&rows, "Game library");
    assert_eq!((library.value.as_str(), library.tone), ("GitHub answered an error (404)", Tone::Warn));
    assert_eq!(fact(&rows, "Homebrew").value, "Never");
    assert_eq!(shown_on(&mut next, "Game library"), (library.value.clone(), Tone::Warn));
    assert_eq!(shown_on(&mut next, "KGB"), ("Never checked".into(), Tone::Muted));
}
