//! Each check's own row, and what A and X do.

use server::homebrew::latest;
use server::state::Checks;
use server::storage::{GAMES_INDEX_FILE, RELEASES_FILE};
use server::time;
use ui::model::Command;

use super::*;
use crate::tests::card;

const CHECKS: [(&str, Check); 3] = [("KGB", Check::App), ("Homebrew", Check::List), ("Game library", Check::Games)];

/// The page open and online, nothing checked by itself.
pub(super) fn page(name: &str, served: Served) -> Bench {
    page_of(name, Fake::installed(OWN, served))
}

/// The same page of the console `fake`.
pub(super) fn page_of(name: &str, fake: Fake) -> Bench {
    let settings = Settings { app_check: AppUpdates::Off, has_list_check: false, has_games_check: false, ..answered() };
    let mut bench = Bench::on_console(name, &settings, fake);
    online(&bench);
    open_updates(&mut bench);
    bench
}

/// The checks that ended, in their order.
fn ended(bench: &Bench) -> Vec<Subject> {
    let subject = |finished| match finished {
        Finished::Job(ended) if ended.job.kind == Kind::Check => Some(ended.job.subject),
        _ => None,
    };
    bench.app.state.finished().into_iter().filter_map(subject).collect()
}

fn never() -> (String, Tone) {
    ("Never checked".into(), Tone::Muted)
}

#[test]
fn a_on_a_row_runs_its_check_alone() {
    for (place, (name, check)) in CHECKS.into_iter().enumerate() {
        let mut bench = page(&format!("rows-alone-{place}"), full_site(server::VERSION, &other()));
        (0..place).for_each(|_| drop(bench.press(Button::Down)));
        assert_eq!(a_hint(&mut bench).as_deref(), Some("Check"));
        bench.press(Button::A);
        assert_eq!(ended(&bench), [Subject::Check(check)]);
        for (other, _) in CHECKS {
            assert_eq!(shown_on(&mut bench, other) == never(), other != name, "{other} after {name}");
        }
    }
}

#[test]
fn kgbs_answer_shows_while_the_tables_are_still_checked() {
    let mut bench = page("rows-slow-tables", full_site(NEWER, &other()));
    [Check::List, Check::Games].iter().for_each(|check| bench.app.homebrew.mark_running(*check));
    bench.press(Button::X);
    assert_eq!(shown_on(&mut bench, "KGB"), ("99.0.0 available".into(), Tone::Good));
    assert_eq!(a_hint(&mut bench).as_deref(), Some("Download"));
    for table in ["Homebrew", "Game library"] {
        assert_eq!(shown_on(&mut bench, table), ("Checking".into(), Tone::Muted));
        bench.press(Button::Down);
        assert_eq!(a_hint(&mut bench), None, "{table} is checked already");
    }
    assert_eq!(ended(&bench), [Subject::Check(Check::App), Subject::Title("Core templates".into())]);
}

#[test]
fn x_checks_all_that_is_free_also_while_kgb_downloads() {
    let mut bench = page("rows-check-all", full_site(NEWER, &other()));
    let shown = menu(&mut bench);
    assert_eq!((shown.header, shown.note.as_str()), (Some(Command::new(Button::X, "Check all")), ""));
    bench.app.homebrew.mark_downloading(NEWER);
    bench.tap(Touch::Key(Button::X));
    assert_eq!(
        ended(&bench),
        [Subject::Check(Check::List), Subject::Check(Check::Games), Subject::Title("Core templates".into())]
    );
    assert_eq!(shown_on(&mut bench, "KGB"), ("Downloading 99.0.0 · 0%".into(), Tone::Good));
}

#[test]
fn a_failed_homebrew_check_warns_on_its_row_alone() {
    let mut bench = page("rows-list-failed", site(server::VERSION, &package(), &stand_in()));
    bench.press(Button::Down);
    bench.press(Button::A);
    let why = "GitHub answered an error (404)";
    assert_eq!(shown_on(&mut bench, "Homebrew"), (why.into(), Tone::Warn));
    assert_eq!([shown_on(&mut bench, "KGB"), shown_on(&mut bench, "Game library")], [never(), never()]);
    let rows = readings(&mut bench);
    assert_eq!((fact(&rows, "Homebrew").value.as_str(), fact(&rows, "Homebrew").tone), (why, Tone::Warn));
}

/// `Homebrew`'s value once its `count` is known.
fn homebrew_counted(bench: &mut Bench, count: usize) -> String {
    let tick = || {
        bench.nav.tick(&bench.app, true);
        bench.nav.titles.outdated_homebrew() == Some(count)
    };
    wait_until(tick, "never counted");
    shown_on(bench, "Homebrew").0
}

#[test]
fn homebrew_is_up_to_date_only_by_this_launchs_check() {
    let title = Installed { id: HOMEBREW_ID, media: Media::Sd, version: 0x0400, product: "CTR-P-CTAP" };
    let behind = row("Relay", "v3.2.1", &format!("{HOMEBREW_ID:X}"), "");
    for (name, table, count, now, later) in
        [("current", other(), 0, "Up to date · ", "Checked "), ("behind", behind, 1, "1 update · ", "1 update · ")]
    {
        let mut first = page(&format!("rows-homebrew-{name}"), full_site(server::VERSION, &table));
        first.read_titles(&[title]);
        first.app.check_by_hand(Checks::of(|check| check == Check::List).unwrap());
        assert!(homebrew_counted(&mut first, count).starts_with(now), "{name}");
        let mut next = restarted(&first, Vec::new());
        online(&next);
        next.read_titles(&[title]);
        open_updates(&mut next);
        assert!(homebrew_counted(&mut next, count).starts_with(later), "{name} at the next launch");
        // A table that cannot be read counts nothing.
        first.app.sd.write_all(RELEASES_FILE, b"name\tversion\treleased\n").unwrap();
        first.nav.titles.reload_table();
        (0..8).for_each(|_| first.nav.tick(&first.app, true));
        assert!(first.nav.titles.has_misread());
        assert!(shown_on(&mut first, "Homebrew").0.starts_with("Checked "), "{name}, unread");
    }
}

#[test]
fn homebrew_is_not_called_up_to_date_while_system_memory_is_unread() {
    let title = Installed { id: HOMEBREW_ID, media: Media::Sd, version: 0x0400, product: "CTR-P-CTAP" };
    let behind = row("Relay", "v3.2.1", &format!("{HOMEBREW_ID:X}"), "");
    for (name, table, count, unread, whole) in
        [("current", other(), 0, "Checked ", "Up to date · "), ("behind", behind, 1, "1 update · ", "1 update · ")]
    {
        let mut bench = page(&format!("rows-no-nand-{name}"), full_site(server::VERSION, &table));
        bench.relist_without_nand(&[title]);
        bench.app.check_by_hand(Checks::of(|check| check == Check::List).unwrap());
        let takes_table = || {
            bench.nav.tick(&bench.app, true);
            bench.nav.titles.apps().is_some_and(|apps| !apps.is_empty())
        };
        wait_until(takes_table, "the new table was never read");
        let shown = shown_on(&mut bench, "Homebrew").0;
        assert!(shown.starts_with(unread), "{name}: {shown}");
        bench.read_titles(&[title]);
        assert!(homebrew_counted(&mut bench, count).starts_with(whole), "{name}, once all are listed");
    }
}

#[test]
fn the_game_library_is_up_to_date_only_by_this_launchs_check() {
    let mut first = page("rows-library-first", full_site(server::VERSION, &other()));
    first.app.check_by_hand(Checks::of(|check| check == Check::Games).unwrap());
    let is_current = |bench: &mut Bench| {
        let (value, _) = shown_on(bench, "Game library");
        assert!(value.starts_with("Up to date · ") || value.starts_with("Checked "), "{value}");
        value.starts_with("Up to date")
    };
    assert!(is_current(&mut first));
    first.app.homebrew.library().want_index();
    assert!(!is_current(&mut first), "its table has no index");
    online(&first);
    assert!(is_current(&mut first), "the index is made again");
    // The next launch indexes it, which checks nothing.
    first.app.sd.remove_file(GAMES_INDEX_FILE).unwrap();
    let mut next = restarted(&first, Vec::new());
    open_updates(&mut next);
    assert!(!is_current(&mut next));
    online(&next);
    assert!(next.app.sd.stat(GAMES_INDEX_FILE).is_ok() && !is_current(&mut next));
}

#[test]
fn an_earlier_launchs_check_of_kgb_says_when_and_no_more() {
    let days = 2 * 24 * 60 * 60;
    for (name, before) in [("today", 0), ("earlier", days)] {
        let (sd, at) = (card(&format!("rows-kept-{name}")), time::now() - before);
        latest::keep_checked(sd.as_ref(), at).unwrap();
        let fake = Arc::new(Fake::installed(OWN, Vec::new()));
        let app = App::trusting(fake.clone(), sd, trusted());
        app.update_settings(|current| *current = answered());
        let mut bench = Bench::with(app, fake);
        open_updates(&mut bench);
        let settings = answered();
        let when = if before == 0 { language::clock(at, settings.time) } else { language::date(at, settings.date) };
        assert_eq!(shown_on(&mut bench, "KGB"), (format!("Checked {when}"), Tone::Muted));
        let moment = language::moment(at, settings.date, settings.time);
        assert_eq!(fact(&readings(&mut bench), "Checked").value, moment, "the top screen has it whole");
    }
}

#[test]
fn homebrew_updates_list_on_top_and_open_homebrew_updates_on_a() {
    let apps = [
        row("Alpha", "v2.0.0", &format!("{HOMEBREW_ID:X}"), "%3DSX%/Alpha.3dsx"),
        row("Beta", "v3.1.0", &format!("{:X}", HOMEBREW_ID + 1), ""),
    ];
    let table = apps.concat();
    let mut bench = page("rows-homebrew-open", full_site(server::VERSION, &table));
    bench.app.sd.mkdirs("/3ds").unwrap();
    bench.app.sd.write_all("/3ds/Alpha.3dsx", b"3DSX").unwrap();
    bench.read_titles(&[
        Installed { id: HOMEBREW_ID, media: Media::Sd, version: 0x0400, product: "CTR-P-CTAP" },
        Installed { id: HOMEBREW_ID + 1, media: Media::Sd, version: 0x0800, product: "CTR-P-CTAP" },
    ]);
    bench.press(Button::Down);
    assert_eq!(a_hint(&mut bench).as_deref(), Some("Check"));
    bench.press(Button::A);
    assert!(homebrew_counted(&mut bench, 2).starts_with("2 updates · "));
    assert_eq!(a_hint(&mut bench).as_deref(), Some("Open"));
    assert_eq!(menu(&mut bench).header, Some(Command::new(Button::X, "Check all")));
    let row = menu(&mut bench).rows.rows.into_iter().find(|row| row.name == "Homebrew").unwrap();
    assert_eq!(row.opens, Opens::Page);
    let top = readings(&mut bench);
    assert_eq!(fact(&top, "Alpha").value, "1.0.0 → 2.0.0");
    assert_eq!(fact(&top, "Beta").value, "2.0.0 → 3.1.0");
    bench.press(Button::A);
    assert_eq!(bench.nav.tab, Tab::Homebrew);
    let Top::Store(shown) = bench.screens().0.body else { panic!("not Homebrew") };
    assert_eq!((shown.filter, shown.rows.total), (ui::model::StoreFilter::Updates, 2));
}

#[test]
fn more_than_nine_outdated_homebrew_apps_cap_with_and_more() {
    let rows_text: String =
        (0..11).map(|i| row(&format!("App {i:02}"), "v2.0.0", &format!("{:X}", HOMEBREW_ID + i as u64), "")).collect();
    let mut bench = page("rows-homebrew-many", full_site(server::VERSION, &rows_text));
    let titles: Vec<Installed> = (0..11)
        .map(|i| Installed { id: HOMEBREW_ID + i as u64, media: Media::Sd, version: 0x0400, product: "CTR-P-CTAP" })
        .collect();
    bench.read_titles(&titles);
    bench.press(Button::Down);
    bench.press(Button::A);
    assert!(homebrew_counted(&mut bench, 11).starts_with("11 updates · "));
    let top = readings(&mut bench);
    assert_eq!(top.len(), ui::screens::FACT_ROWS);
    assert_eq!(top.last().unwrap().label, "… and 3 more");
}

#[test]
fn unmarked_homebrew_never_reports_up_to_date_before_titles_read() {
    let table = row("Relay", "v3.2.1", &format!("{HOMEBREW_ID:X}"), "");
    let first = page("rows-unmarked-init", full_site(server::VERSION, &table));
    first.app.check_by_hand(Checks::of(|check| check == Check::List).unwrap());
    let mut next = restarted(&first, full_site(server::VERSION, &table));
    online(&next);
    open_updates(&mut next);
    next.press(Button::Down);
    next.press(Button::A);
    let loaded = || {
        next.nav.tick(&next.app, true);
        next.nav.titles.apps().is_some_and(|apps| apps.is_unmarked() && !apps.is_empty())
    };
    wait_until(loaded, "unmarked table loaded");
    let (value, tone) = shown_on(&mut next, "Homebrew");
    assert!(value.starts_with("Checked "), "unread titles must not say up to date: {value}");
    assert_eq!(tone, Tone::Muted);
    assert_eq!(a_hint(&mut next).as_deref(), Some("Check"));
}

#[test]
fn unread_nand_deduplicates_homebrew_updates_and_waits_to_open() {
    let second = HOMEBREW_ID + 0x100;
    let table = row("Alpha", "v2.0.0", &format!("{HOMEBREW_ID:X}|{second:X}"), "");
    let titles = [
        Installed { id: HOMEBREW_ID, media: Media::Sd, version: 0x0400, product: "CTR-P-CTAP" },
        Installed { id: second, media: Media::Sd, version: 0x0400, product: "CTR-P-CTAP" },
    ];
    let mut bench = page("rows-unread-nand-dedup", full_site(server::VERSION, &table));
    bench.relist_without_nand(&titles);
    bench.press(Button::Down);
    bench.press(Button::A);
    let ready = || {
        bench.nav.tick(&bench.app, true);
        bench.nav.titles.apps().is_some_and(|apps| !apps.is_empty())
    };
    wait_until(ready, "table read");
    let (value, tone) = shown_on(&mut bench, "Homebrew");
    assert!(value.starts_with("1 update · "), "deduplicated SD update count: {value}");
    assert_eq!(tone, Tone::Good);
    let top = readings(&mut bench);
    assert_eq!(top.iter().filter(|row| row.tone == Tone::Good).count(), 1);
    assert_eq!(fact(&top, "Alpha").value, "1.0.0 → 2.0.0");
    // Unmarked Homebrew waits for NAND before offering Open.
    assert_eq!(a_hint(&mut bench).as_deref(), Some("Check"));
    let hb_row = menu(&mut bench).rows.rows.into_iter().find(|row| row.name == "Homebrew").unwrap();
    assert_eq!(hb_row.opens, Opens::Nothing);
    // Once NAND loads, A opens Tab::Homebrew on Updates.
    bench.read_titles(&titles);
    assert!(homebrew_counted(&mut bench, 1).starts_with("1 update · "));
    assert_eq!(a_hint(&mut bench).as_deref(), Some("Open"));
    bench.press(Button::A);
    assert_eq!(bench.nav.tab, Tab::Homebrew);
    let Top::Store(shown) = bench.screens().0.body else { panic!("not Homebrew") };
    assert_eq!((shown.filter, shown.rows.total), (ui::model::StoreFilter::Updates, 1));
}
