//! The Games section over a made-up table.

use std::sync::atomic::Ordering;

use server::games::play_later::{self, ENTRIES_MAX};
use server::games::{REGIONS_FIRST, TitleIds};
use server::state::{Finished, JobEnd, Subject};
use server::storage::{GAMES_FILE, GAMES_INDEX_FILE};
use ui::model::{Opens, StoreCheck, StoreSection};

use super::*;
use crate::tests::{Fake, OWN, SlowFs, cancel_checks, game_row, games_signer, games_site};

/// Plain rows after the named ones, to scroll through.
const FILLER: usize = 60;
/// One row per game: five named games, then plain ones.
pub const ALL: usize = 5 + FILLER;
/// Amber Hollow's copies for Japan, America and Europe.
pub const AMBER: [u64; 3] = [0x0004_0000_0A00_0100, 0x0004_0000_0A00_0200, 0x0004_0000_0A00_0300];
pub const BRASS: u64 = 0x0004_0000_0A00_0400;
const COBALT: u64 = 0x0004_8004_4B43_5256;
pub const DUSK: u64 = 0x0004_0000_0A00_0500;
const EMBER_DEMO: u64 = 0x0004_0002_0A00_0600;

/// The plain row `at`, by one publisher.
pub fn filler(at: usize) -> String {
    let id = 0x0004_0000_0B00_0000_u64 + ((at as u64) << 8);
    let letter = |value: usize| char::from(b'A' + (value % 26) as u8);
    let product = format!("CTR-P-F{}{}E", letter(at / 26), letter(at));
    format!("{id:016X}\tgame\t\t\t\tsports\t\ten\tcard\tGame {at:02}\tOwlfeather\t{product}")
}

/// The named rows: every type, three copies of one game.
pub fn named_rows() -> Vec<String> {
    let [japan, america, europe] = AMBER;
    let amber = "adventure|puzzle\tstreetpass\ten|fr\tcard_download";
    vec![
        format!("{japan:016X}\tgame\t\t\t15000\t{amber}\tKohaku no Mori\tBrindle Works\tCTR-P-AAAJ"),
        format!("{america:016X}\tgame\t1.2.0\t\t15100\t{amber}\tAmber Hollow\tBrindle Works\tCTR-P-AAAE"),
        format!("{europe:016X}\tgame\t1.1.0\t\t15200\t{amber}\tAmber Hollow\tBrindle Works\tCTR-P-AAAP"),
        format!("{BRASS:016X}\tgame\t\t\t16000\tpuzzle\t\ten\tcard\tBrass Lantern\tQuarrix\tCTR-P-ABBP"),
        format!("{COBALT:016X}\tdsiware\t\t\t14900\tracing\t\t\t\tCobalt Rally\t\t"),
        format!("{DUSK:016X}\tvirtual_console\t\t\t15900\tadventure\t\ten\tgame_boy\tDusk Ferry\tQuarrix\tCTR-N-QADE"),
        format!("{EMBER_DEMO:016X}\tdemo\t\t\t\tmusic\t\ten\tdownload\tEmber Quartet\tBrindle Works\tCTR-N-AEQE"),
    ]
}

/// Puts the made-up table on the card, without its index.
pub fn place(bench: &Bench) {
    let rows: Vec<String> = named_rows().into_iter().chain((0..FILLER).map(filler)).collect();
    bench.place_games(&rows.iter().map(String::as_str).collect::<Vec<_>>());
}

/// The Games section, its table indexed, Dusk Ferry installed.
pub fn gamed(name: &str) -> Bench {
    let bench = Bench::new(name, Some(&unchecked()));
    place(&bench);
    bench.list_versioned([(DUSK, 0)], Media::Sd);
    games_of(opened(bench))
}

/// `bench` with its open Store on the Games section.
pub fn games_of(mut bench: Bench) -> Bench {
    bench.press(Key::Select);
    assert_eq!(list(&mut bench).section, StoreSection::Games);
    bench
}

/// Moves the cursor down to the game `name`.
pub fn select(bench: &mut Bench, name: &str) {
    for _ in 0..=list(bench).rows.total {
        if panel(bench).item.is_some_and(|item| item.name() == name) {
            return;
        }
        bench.press(Key::Down);
    }
    panic!("no {name}");
}

/// Options' first row: name, value and whether it acts.
pub fn first_option(bench: &mut Bench) -> (String, String, bool) {
    list(bench);
    bench.press(Key::X);
    let row = menu(bench).rows.rows.remove(0);
    bench.press(Key::B);
    (row.name, row.value, row.is_enabled)
}

fn owned((name, value, is_enabled): (&str, &str, bool)) -> (String, String, bool) {
    (name.into(), value.into(), is_enabled)
}

#[test]
fn the_games_show_their_counts_standings_and_regions() {
    let mut bench = gamed("games-list");
    let shown = list(&mut bench);
    assert_eq!((shown.check, shown.has_table, shown.summary.as_str()), (StoreCheck::Current, true, "Name ↑"));
    assert_eq!((shown.counts, shown.rows.total), (vec![ALL, 1, ALL - 1, 0], ALL));
    let rows: Vec<(String, String, String, Standing)> =
        (shown.rows.rows.into_iter().take(5)).map(|row| (row.name, row.detail, row.region, row.standing)).collect();
    let row = |name: &str, detail: &str, region: &str, standing| (name.into(), detail.into(), region.into(), standing);
    let wanted = [
        row("Amber Hollow", "Brindle Works", "USA", Standing::Absent),
        row("Brass Lantern", "Quarrix", "EUR", Standing::Absent),
        row("Cobalt Rally", "", "", Standing::Absent),
        row("Dusk Ferry", "Quarrix", "USA", Standing::Installed),
        row("Ember Quartet", "Brindle Works", "USA", Standing::Absent),
    ];
    assert_eq!(rows, wanted);
    show(&mut bench, StoreFilter::Installed);
    assert_eq!(names(&mut bench), named(&[("Dusk Ferry", Standing::Installed)]));
    show(&mut bench, StoreFilter::NotInstalled);
    assert_eq!((list(&mut bench).rows.total, panel(&mut bench).position), (ALL - 1, format!("1 of {}", ALL - 1)));
}

#[test]
fn the_sort_type_and_genre_change_the_rows_and_their_facts() {
    let mut bench = gamed("games-view");
    choose_view(&mut bench, "Section");
    bench.press(Key::B);
    let labels: Vec<String> = grid(&mut bench).cells.into_iter().map(|cell| cell.label).collect();
    let wanted =
        ["Section", "Name", "Publisher", "Released", "Order", "Type", "Genre", "One row per game", "Region first"];
    assert_eq!(labels, wanted);
    bench.press(Key::B);
    view(&mut bench, "Released");
    let shown = list(&mut bench);
    assert_eq!((shown.summary.as_str(), shown.rows.rows[0].name.as_str()), ("Released ↓", "Brass Lantern"));
    assert!(!shown.rows.rows[0].detail.is_empty() && shown.rows.rows[7].detail.is_empty(), "days, where known");
    view(&mut bench, "Name");
    pick(&mut bench, "Type", "Virtual Console");
    let shown = list(&mut bench);
    assert_eq!((shown.counts, shown.is_narrowed), (vec![1, 1, 0, 0], true));
    assert_eq!(names(&mut bench), named(&[("Dusk Ferry", Standing::Installed)]));
    pick(&mut bench, "Type", "All");
    pick(&mut bench, "Genre", "Puzzle");
    assert_eq!(names(&mut bench), named(&[absent("Amber Hollow"), absent("Brass Lantern")]));
    choose_view(&mut bench, "Genre");
    let marked: Vec<String> = menu(&mut bench)
        .rows
        .rows
        .into_iter()
        .filter(|row| row.opens == Opens::Value(true))
        .map(|row| row.name)
        .collect();
    assert_eq!(marked, ["Puzzle"], "the value in use is checked");
}

#[test]
fn one_row_per_game_and_region_first_choose_the_copies() {
    let mut bench = gamed("games-copies");
    view(&mut bench, "One row per game");
    assert_eq!(list(&mut bench).counts[0], ALL + 2, "every copy");
    choose_view(&mut bench, "Region first");
    let cells = grid(&mut bench).cells;
    assert!(!cells.last().unwrap().is_enabled, "no copy leads while all show");
    bench.press(Key::B);
    view(&mut bench, "One row per game");
    for (region, name) in REGIONS_FIRST.into_iter().zip(["Amber Hollow", "Amber Hollow", "Kohaku no Mori"]) {
        pick(&mut bench, "Region first", region);
        search(&mut bench, "brindle");
        let shown = list(&mut bench);
        let copy = shown.rows.rows.iter().find(|row| row.name == name).unwrap();
        assert_eq!((copy.region.as_str(), shown.counts[0]), (region, 2));
        assert_eq!(bench.app.state.settings().store_region.code(), Some(region), "kept in the settings");
        bench.press(Key::B);
    }
    choose_view(&mut bench, "Region first");
    assert_eq!(at_cursor(&mut bench), "JPN", "the page opens on the one in use");
}

#[test]
fn a_window_of_rows_follows_the_cursor() {
    let mut bench = gamed("games-window");
    list(&mut bench);
    bench.press(Key::Up);
    // The place moves at once; the row follows its window.
    let (top, bottom) = bench.screens();
    let (Top::Store(shown), Bottom::StorePanel(card)) = (top.body, bottom.body) else { panic!("not the Store") };
    assert_eq!((card.item.is_none(), card.position), (true, format!("{ALL} of {ALL}")));
    assert!(shown.rows.rows.iter().all(|row| row.name.is_empty()) && shown.rows.first + 8 == ALL);
    assert_eq!(card.actions.iter().filter(|action| action.is_enabled).count(), 2, "Details waits for the row");
    assert_eq!(panel(&mut bench).item.map(|item| item.name().to_string()), Some("Game 59".into()));
    bench.press(Key::Down);
    let mut walked = Vec::new();
    for at in 0..ALL {
        let shown = list(&mut bench);
        assert!(shown.rows.rows.iter().all(|row| !row.name.is_empty()), "row {at}: every row on screen was read");
        walked.push(card_name(&mut bench));
        bench.press(Key::Down);
    }
    assert!(walked.is_sorted() && walked.len() == ALL, "{walked:?}");
    assert_eq!((walked[0].as_str(), walked[ALL - 1].as_str()), ("Amber Hollow", "Game 59"));
}

fn card_name(bench: &mut Bench) -> String {
    card(bench).name().to_string()
}

#[test]
fn a_game_is_added_and_removed_from_options() {
    let mut bench = gamed("games-mark");
    assert_eq!(first_option(&mut bench), owned(("Add to Play later", "", true)));
    option(&mut bench, "Add to Play later");
    let shown = list(&mut bench);
    assert_eq!((shown.counts[3], shown.rows.rows[0].standing), (1, Standing::Listed));
    let StoreItem::Game(game) = card(&mut bench) else { panic!("no game") };
    assert!(game.standing == Standing::Listed && !game.added.is_empty(), "the card names the day");
    assert_eq!(first_option(&mut bench), owned(("Remove from Play later", "", true)));
    option(&mut bench, "Remove from Play later");
    let shown = list(&mut bench);
    assert_eq!((shown.counts[3], shown.rows.rows[0].standing), (0, Standing::Absent));
    assert_eq!(bench.toast(), None);
}

#[test]
fn installed_games_and_a_full_list_take_no_mark() {
    let mut bench = gamed("games-refused");
    select(&mut bench, "Dusk Ferry");
    assert_eq!(first_option(&mut bench), owned(("Add to Play later", "Installed", false)));
    option(&mut bench, "Add to Play later");
    assert_eq!(menu(&mut bench).title, "Dusk Ferry", "a greyed row keeps the page");
    bench.press(Key::B);
    let none = TitleIds::default();
    for at in 0..ENTRIES_MAX as u64 {
        play_later::add(bench.app.sd.as_ref(), 0x0004_0000_0C00_0000 + (at << 8), "Marked", at, &none).unwrap();
    }
    select(&mut bench, "Brass Lantern");
    assert_eq!(first_option(&mut bench), owned(("Add to Play later", "Full", false)));
    assert_eq!(list(&mut bench).counts[3], ENTRIES_MAX);
}

#[test]
fn a_refusal_behind_the_screens_says_why() {
    let mut bench = gamed("games-late-refusal");
    // It fills up between the row's drawing and the press.
    list(&mut bench);
    bench.press(Key::X);
    let none = TitleIds::default();
    for at in 0..ENTRIES_MAX as u64 {
        play_later::add(bench.app.sd.as_ref(), 0x0004_0000_0C00_0000 + (at << 8), "Marked", at, &none).unwrap();
    }
    bench.tap(Touch::Row(0));
    list(&mut bench);
    assert_eq!(bench.toast().as_deref(), Some("Not changed: Play later is full"));
}

#[test]
fn details_name_what_the_table_and_the_console_know() {
    let mut bench = gamed("games-details");
    let facts = details(&mut bench);
    let headings: Vec<&str> =
        facts.iter().filter(|(label, _)| label.is_empty()).map(|(_, heading)| heading.as_str()).collect();
    assert_eq!(headings, ["Game", "On this console"]);
    let wanted = [
        ("Publisher", "Brindle Works"),
        ("Type", "3DS game"),
        ("Region", "USA"),
        ("Product", "CTR-P-AAAE"),
        ("Latest update", "1.2.0"),
        ("Latest DLC", "—"),
        ("Status", "Not installed"),
        ("Title ID", "000400000A000200"),
        ("Download", "Not offered"),
    ];
    for (label, text) in wanted {
        assert_eq!(value(&facts, label), Some(text), "{label}");
    }
    assert_eq!(value(&facts, "Added"), None, "only a listed game has a day");
    select(&mut bench, "Dusk Ferry");
    let StoreItem::Game(game) = card(&mut bench) else { panic!("no game") };
    assert_eq!((game.kind.as_str(), game.standing), ("Virtual Console", Standing::Installed));
    assert_eq!(game.tags, ["Game Boy", "Adventure"]);
    assert_eq!(value(&details(&mut bench), "System"), Some("Game Boy"));
}

/// How the games check's rows ended.
fn check_ends(bench: &Bench) -> Vec<JobEnd> {
    let ended = bench.app.state.finished().into_iter().filter_map(|finished| match finished {
        Finished::Job(ended) if ended.job.subject == Subject::Check(server::config::Check::Games) => Some(ended.end),
        _ => None,
    });
    ended.collect()
}

#[test]
fn a_table_without_an_index_gets_one_and_then_shows() {
    let bench = gamed("games-unindexed");
    assert_eq!(check_ends(&bench), [JobEnd::Done], "asked for by the reading");
    assert!(bench.app.sd.stat(GAMES_INDEX_FILE).is_ok());
}

#[test]
fn another_table_on_the_card_is_indexed_and_shown() {
    let mut bench = gamed("games-stale");
    assert_eq!(list(&mut bench).rows.total, ALL);
    let rows: Vec<String> = named_rows();
    bench.place_games(&rows.iter().map(String::as_str).collect::<Vec<_>>());
    // The next window finds an index of another table.
    bench.press(Key::Up);
    list(&mut bench);
    settle(&mut bench);
    let shown = list(&mut bench);
    assert_eq!((shown.rows.total, shown.check, shown.has_table), (5, StoreCheck::Current, true));
    assert_eq!(check_ends(&bench), [JobEnd::Done]);
}

#[test]
fn check_now_brings_the_games_table() {
    let rows = [game_row("Amber Hollow", AMBER[1], "Brindle Works"), game_row("Brass Lantern", BRASS, "Quarrix")];
    let fake = Fake::installed(OWN, games_site(&rows.concat(), &games_signer()));
    let bench = Bench::on_console("games-check-now", &unchecked(), fake);
    bench.list_versioned([(BRASS, 0)], Media::Sd);
    let mut bench = games_of(opened(bench));
    assert_eq!(list(&mut bench).check, StoreCheck::Never);
    bench.app.tick_homebrew(true, Instant::now());
    option(&mut bench, "Check now");
    assert_eq!(check_ends(&bench), [JobEnd::Done]);
    settle(&mut bench);
    let shown = list(&mut bench);
    assert_eq!((shown.check, shown.has_table, shown.counts), (StoreCheck::Current, true, vec![2, 1, 1, 0]));
    assert_eq!(names(&mut bench), named(&[absent("Amber Hollow"), ("Brass Lantern", Standing::Installed)]));
}

#[test]
fn an_index_that_cannot_be_made_says_the_check_failed() {
    let mut bench = Bench::new("games-broken", Some(&unchecked()));
    bench.app.sd.write_all(GAMES_FILE, b"no table\n").unwrap();
    bench.list_versioned([(DUSK, 0)], Media::Sd);
    settle(&mut bench);
    let mut bench = games_of(opened(bench));
    let shown = list(&mut bench);
    assert_eq!((shown.check, shown.has_table, shown.rows.total), (StoreCheck::Failed, false, 0));
    assert!(shown.counts.is_empty(), "the table is there, its games uncounted");
    let tried = bench.app.homebrew.stamp();
    settle(&mut bench);
    settle(&mut bench);
    assert_eq!(bench.app.homebrew.stamp(), tried, "it is not tried without end");
}

#[test]
fn an_index_cancelled_each_time_says_the_check_failed() {
    let card = SlowFs::new(crate::tests::card("store-games-cancelled"));
    let mut bench = Bench::on_card(card.clone(), &unchecked(), Fake::new());
    place(&bench);
    bench.list_versioned([(DUSK, 0)], Media::Sd);
    cancel_checks(&card, &bench.app);
    settle(&mut bench);
    let mut bench = games_of(opened(bench));
    let shown = list(&mut bench);
    assert_eq!((shown.check, shown.rows.total), (StoreCheck::Failed, 0), "nothing runs, nothing will");
    assert_eq!(bench.app.state.shelf().share().games, server::store::CheckState::Failed, "the pages hear it too");
    card.open_gate.watch(|| ());
    bench.app.tick_homebrew(true, Instant::now());
    assert_eq!(list(&mut bench).check, StoreCheck::Failed);
}

#[test]
fn without_a_table_each_filter_but_play_later_says_so() {
    let mut bench = Bench::new("games-none", Some(&unchecked()));
    bench.list_versioned([(DUSK, 0)], Media::Sd);
    settle(&mut bench);
    let mut bench = games_of(opened(bench));
    let shown = list(&mut bench);
    assert_eq!((shown.check, shown.has_table, shown.counts), (StoreCheck::Never, false, vec![0; 4]));
    assert!(panel(&mut bench).item.is_none());
    bench.press(Key::X);
    let rows: Vec<String> = menu(&mut bench).rows.rows.into_iter().map(|row| row.name).collect();
    assert_eq!(rows, ["Search", "Clear search", "Check now"], "no game, nothing to mark");
}

#[test]
fn a_reading_that_fails_twice_is_logged_once_and_waits() {
    let bench = Bench::new("games-unread", Some(&unchecked()));
    place(&bench);
    // Longer than any list the app writes.
    bench.app.sd.write_all(server::storage::PLAY_LATER_FILE, &vec![b' '; 70 << 10]).unwrap();
    bench.list_versioned([(DUSK, 0)], Media::Sd);
    let mut bench = games_of(opened(bench));
    assert_eq!((list(&mut bench).rows.total, card_is_shown(&mut bench)), (0, false));
    let started = bench.fake.lane_spawns.load(Ordering::Relaxed);
    settle(&mut bench);
    assert_eq!(bench.fake.lane_spawns.load(Ordering::Relaxed), started, "it waits before the next try");
    assert!(bench.nav.store.until().is_some(), "which the frames come back for");
    let locale = crate::language::locale();
    let logged: Vec<String> =
        bench.app.state.with_log_since(0, |fresh| fresh.lines.map(|line| line.text(locale)).collect());
    assert_eq!(logged.iter().filter(|line| line.contains(GAMES_FILE)).count(), 1, "{logged:?}");
}

fn card_is_shown(bench: &mut Bench) -> bool {
    panel(bench).item.is_some()
}
