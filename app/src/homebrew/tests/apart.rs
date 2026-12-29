//! The app's check and each table's, apart from each other.

use server::config::Check::{App as Own, Games, List};
use server::games::check::TABLE as GAMES_TABLE;
use server::state::Checks;

use super::*;
use crate::homebrew::claim::{Claim, JobCheck};
use crate::tests::{game_row, games_site};

/// Nothing checked at start, nothing downloaded by itself.
pub(super) fn by_hand() -> Settings {
    Settings { app_check: AppUpdates::Off, has_list_check: false, has_games_check: false, ..answered() }
}

fn tables() -> Served {
    let games = game_row("Zorbel Fennick", 0x0004_0000_0012_3400, "Brindle Works");
    [table_site(&paddle("v1.0.0"), &table_signer()), games_site(&games, &games_signer())].concat()
}

pub(super) fn full_site(version: &str) -> Served {
    [site(version, &package(), &stand_in()), tables()].concat()
}

/// A bench online to `served`, nothing checked yet.
pub(super) fn online(name: &str, settings: &Settings, served: Served) -> Bench {
    let mut bench = Bench::on_console(name, settings, Fake::installed(OWN, served));
    bench.app = bench.app.with_core_source(crate::tests::cores::CORES_TEST_URL, None);
    bench.app.tick_homebrew(true, Instant::now());
    assert!(bench.asked().is_empty(), "before the launch settles");
    bench
}

pub(super) fn check(app: &App, wanted: Check) {
    app.check_by_hand(Checks::of(|check| check == wanted).unwrap());
}

/// Whether `url` is the app's version file, or its signature.
fn is_own(url: &str) -> bool {
    url.trim_end_matches(".sig").ends_with("/version.txt")
}

pub(super) fn games_hash() -> String {
    format!("{}/{}", GAMES_TABLE.base, GAMES_TABLE.hash_name)
}

pub(super) fn states(app: &App) -> [CheckState; 3] {
    Check::ALL.map(|check| app.homebrew.check_state(check))
}

#[test]
fn the_app_has_its_answer_before_any_table_is_asked() {
    let hand = Settings { app_check: AppUpdates::Download, ..by_hand() };
    let bench = online("apart-first", &hand, full_site(NEWER));
    let (state, latest) = (bench.app.homebrew.app.state.clone(), bench.app.homebrew.latest.clone());
    *bench.fake.during.lock().unwrap() = Some(Arc::new(move |url| {
        if url == at(HASH_NAME) {
            assert_eq!(*state.lock().unwrap(), CheckState::Ok);
            assert_eq!(latest.get().map(|newest| newest.latest.version), Some(NEWER.into()));
        }
    }));
    bench.app.check_updates();
    let asked = bench.asked();
    let place = |url: &str| asked.iter().position(|asked| asked == url).unwrap_or_else(|| panic!("{url}: {asked:?}"));
    assert_eq!(place(LATEST_URL), 0);
    assert!(is_own(&asked[1]) && place(&at(HASH_NAME)) > 1, "{asked:?}");
    assert!(place(&at(HASH_NAME)) < place(&games_hash()));
    assert_eq!(states(&bench.app), [const { CheckState::Ok }; 3]);
}

#[test]
fn a_table_at_work_holds_back_neither_the_app_nor_the_other_table() {
    let bench = online("apart-busy-table", &by_hand(), full_site(NEWER));
    let list = JobCheck::claim(&bench.app.homebrew, List).unwrap();
    check(&bench.app, List);
    assert!(bench.asked().is_empty(), "it runs already");
    check(&bench.app, Own);
    assert_eq!(states(&bench.app), [CheckState::Ok, CheckState::Running, CheckState::Idle]);
    check(&bench.app, Games);
    assert_eq!(states(&bench.app), [CheckState::Ok, CheckState::Running, CheckState::Ok]);
    assert!(!bench.asked().contains(&at(HASH_NAME)));
    drop(list);
    assert_eq!(bench.app.homebrew.check_state(List), CheckState::Idle);
    check(&bench.app, List);
    assert_eq!(bench.app.homebrew.check_state(List), CheckState::Ok);
}

#[test]
fn a_download_holds_back_no_table() {
    let bench = online("apart-download", &by_hand(), full_site(NEWER));
    let download = Claim::take(&bench.app.homebrew, Own).unwrap();
    bench.app.check_updates();
    assert_eq!(states(&bench.app), [CheckState::Idle, CheckState::Ok, CheckState::Ok]);
    assert!(!bench.asked().iter().any(|url| is_own(url)));
    assert!(bench.app.homebrew.is_running());
    drop(download);
    assert!(!bench.app.homebrew.is_running());
}

#[test]
fn a_check_by_hand_asks_for_what_it_names_alone() {
    let of_list = [HASH_NAME, TABLE_NAME].map(at);
    for (wanted, name) in [(Own, "own"), (List, "list"), (Games, "games")] {
        let bench = online(&format!("apart-alone-{name}"), &by_hand(), full_site(server::VERSION));
        check(&bench.app, wanted);
        let asked = bench.asked();
        assert_eq!(asked.len() == 2 && asked.iter().all(|url| is_own(url)), wanted == Own, "{asked:?}");
        assert!(wanted == Own || !asked.iter().any(|url| is_own(url)), "{asked:?}");
        assert_eq!(of_list.iter().all(|url| asked.contains(url)), wanted == List, "{asked:?}");
        assert_eq!(asked.contains(&games_hash()), wanted == Games, "{asked:?}");
        assert_eq!(
            states(&bench.app),
            Check::ALL.map(|check| if check == wanted { CheckState::Ok } else { CheckState::Idle })
        );
    }
}

#[test]
fn a_start_check_waits_only_for_its_own_work() {
    let settings = Settings { app_check: AppUpdates::Off, ..answered() };
    let bench = online("apart-start", &settings, tables());
    let list = JobCheck::claim(&bench.app.homebrew, List).unwrap();
    bench.tick();
    assert_eq!(states(&bench.app), [CheckState::Idle, CheckState::Running, CheckState::Ok]);
    drop(list);
    bench.tick();
    assert_eq!(states(&bench.app), [CheckState::Idle, CheckState::Ok, CheckState::Ok]);
}

#[test]
fn a_refused_thread_fails_every_check_by_hand_and_ends_a_start() {
    let bench = online("apart-refused", &Settings { app_check: AppUpdates::Download, ..answered() }, full_site(NEWER));
    bench.fake.is_full.store(true, Ordering::Relaxed);
    let refused = |app: &App| {
        app.state.with_log_since(0, |fresh| {
            fresh.lines.filter(|line| line.text(ui::Language::DEFAULT.locale()).contains("update-check")).count()
        })
    };
    let before = refused(&bench.app);
    (0..3).for_each(|_| bench.tick());
    assert_eq!(states(&bench.app), [const { CheckState::Idle }; 3]);
    assert_eq!(refused(&bench.app) - before, 1, "the log says so, and no tick tries again");
    bench.app.check_updates();
    assert!(states(&bench.app).iter().all(|state| matches!(state, CheckState::Failed(_))), "{:?}", states(&bench.app));
    assert!(bench.toast().is_some() && !bench.app.homebrew.is_running());
}
