//! The Homebrew section, as its approved screens show it.

use server::config::Check;
use server::homebrew::{AiMade, Consoles, Release};
use server::state::{Finished, JobEnd, Subject};
use ui::model::StoreCheck;

use super::*;
use crate::language;
use crate::nav::store::card;
use crate::tests::{Fake, OWN, table_signer, table_site};

#[test]
fn every_app_shows_its_standing_and_each_filter_counts_its_own() {
    let mut bench = stocked("store-standings");
    let all = [
        ("Anvil Backup", Standing::Update),
        absent("Dune Racer 3D"),
        ("Ember Player", Standing::Installed),
        absent("Gem Quest"),
        ("Harbor Sync", Standing::Installed),
        ("Ion Sketch", Standing::New),
        absent("Kestrel Chess"),
    ];
    let shown = list(&mut bench);
    assert_eq!((shown.counts, shown.check, shown.has_table), (vec![7, 3, 1, 1, 0], StoreCheck::Current, true));
    assert_eq!(names(&mut bench), named(&all));
    let filters = [
        (StoreFilter::Installed, named(&[all[0], all[2], all[4]])),
        (StoreFilter::Updates, named(&all[..1])),
        (StoreFilter::New, named(&all[5..6])),
        (StoreFilter::Essentials, Vec::new()),
        (StoreFilter::All, named(&all)),
    ];
    for (filter, rows) in filters {
        bench.press(Key::Right);
        assert_eq!((list(&mut bench).filter, names(&mut bench)), (filter, rows));
    }
    bench.tap(Touch::Filter(2));
    assert_eq!(names(&mut bench), named(&all[..1]), "a chip filters too");
    bench.press(Key::Left);
    assert_eq!(list(&mut bench).filter, StoreFilter::Installed);
}

#[test]
fn essentials_show_what_is_here_outdated_and_missing() {
    let rows = ROWS.map(|row| match row.split('\t').next() {
        Some("Anvil Backup" | "Dune Racer 3D" | "Ember Player") => row.replace("\tmit\t", "|essential\tmit\t"),
        _ => row.to_string(),
    });
    let rows = rows.map(|row| row.replace("utility|save-tool", "utility|essential"));
    let bench = Bench::new("store-essentials", Some(&unchecked()));
    stock(&bench, &rows.each_ref().map(String::as_str));
    let mut bench = opened(bench);
    view(&mut bench, "Name");
    bench.press(Key::Left);
    let shown = list(&mut bench);
    assert_eq!((shown.filter, shown.counts), (StoreFilter::Essentials, vec![7, 3, 1, 1, 3]));
    let wanted = [("Anvil Backup", Standing::Update), absent("Dune Racer 3D"), ("Ember Player", Standing::Installed)];
    assert_eq!(names(&mut bench), named(&wanted));
}

#[test]
fn view_sorts_each_way_and_the_rows_fact_follows_the_sort() {
    let mut bench = fresh("store-sorts");
    let order = |bench: &mut Bench| (list(bench).summary, facts(bench));
    let owned = |rows: &[(&str, &str)]| -> Vec<(String, String)> {
        rows.iter().map(|(name, fact)| (name.to_string(), fact.to_string())).collect()
    };
    let date = bench.app.state.settings().date;
    let day = |text: &str| time::parse_day(text).map_or_default(|seconds| language::date(seconds, date));
    let by_name = owned(&[("Anvil Backup", &day("2026-08-03")), ("Dune Racer 3D", &day("2026-10-02"))]);
    let by_stars = [
        ("Ember Player", "14,762"),
        ("Dune Racer 3D", "1,240"),
        ("Harbor Sync", "612"),
        ("Anvil Backup", "211"),
        ("Kestrel Chess", "86"),
        ("Ion Sketch", "7"),
        ("Gem Quest", ""),
    ];
    assert_eq!(order(&mut bench), ("Popularity ↓".to_string(), owned(&by_stars)), "the first order");
    let is_starred: Vec<bool> = list(&mut bench).rows.rows.iter().map(|row| row.is_starred).collect();
    assert_eq!(is_starred, [true, true, true, true, true, true, false], "a count alone wears the star");
    view(&mut bench, "Order");
    let rising = facts(&mut bench);
    assert_eq!((list(&mut bench).summary.as_str(), rising[0].0.as_str()), ("Popularity ↑", "Ion Sketch"));
    assert_eq!(rising[6].0, "Gem Quest", "an unknown count stays last");
    view(&mut bench, "Newest");
    let newest = [
        ("Ion Sketch", "2026-11-24"),
        ("Ember Player", "2026-11-12"),
        ("Dune Racer 3D", "2026-10-02"),
        ("Anvil Backup", "2026-08-03"),
        ("Harbor Sync", "2025-09-14"),
        ("Kestrel Chess", "2024-12-05"),
        ("Gem Quest", ""),
    ];
    let newest: Vec<(String, String)> = newest.iter().map(|(name, at)| (name.to_string(), day(at))).collect();
    assert_eq!(order(&mut bench), ("Newest ↓".to_string(), newest));
    view(&mut bench, "Newest");
    assert_eq!(list(&mut bench).summary, "Newest ↓", "the same sort keeps its direction");
    view(&mut bench, "Order");
    let rising = facts(&mut bench);
    assert_eq!((rising[0].0.as_str(), rising[6].0.as_str()), ("Kestrel Chess", "Gem Quest"));
    view(&mut bench, "Name");
    let (summary, rows) = order(&mut bench);
    assert_eq!((summary.as_str(), &rows[..2]), ("Name ↑", &by_name[..]));
    view(&mut bench, "Order");
    assert_eq!((list(&mut bench).summary.as_str(), facts(&mut bench)[0].0.as_str()), ("Name ↓", "Kestrel Chess"));
}

#[test]
fn a_category_from_view_narrows_the_list_and_its_counts() {
    let mut bench = stocked("store-category");
    choose_view(&mut bench, "Category");
    let shown = menu(&mut bench);
    let wanted = [("All", "7"), ("Game", "3"), ("Media", "2"), ("Save-tool", "1"), ("Utility", "2")];
    assert_eq!(pairs(&shown), wanted);
    assert_eq!((shown.title.as_str(), shown.note.as_str(), shown.rows.cursor), ("Category", "View", Some(0)));
    bench.tap(Touch::Row(2));
    let cells = grid(&mut bench).cells;
    assert_eq!(cells.last().map(|cell| cell.value.as_str()), Some("Media"));
    bench.press(Key::B);
    let shown = list(&mut bench);
    assert_eq!((shown.counts, shown.is_narrowed), (vec![2, 1, 0, 1, 0], true));
    assert_eq!(names(&mut bench), named(&[("Ember Player", Standing::Installed), ("Ion Sketch", Standing::New)]));
    // Its page opens on the category in use.
    choose_view(&mut bench, "Category");
    assert_eq!(at_cursor(&mut bench), "Media");
    bench.press(Key::B);
    assert_eq!(grid(&mut bench).title, "View", "B goes back to View");
    bench.press(Key::B);
    show(&mut bench, StoreFilter::Updates);
    assert!(names(&mut bench).is_empty(), "no media app has an update");
    choose_view(&mut bench, "Category");
    let page = menu(&mut bench);
    assert_eq!(pairs(&page), [("All", "1"), ("Save-tool", "1"), ("Utility", "1")]);
    assert!(page.rows.rows.iter().all(|row| row.tone == ui::model::Tone::Muted), "none is the one in use");
}

#[test]
fn a_search_finds_names_and_authors_and_b_clears_it() {
    let mut bench = stocked("store-search");
    search(&mut bench, "em");
    let shown = list(&mut bench);
    assert_eq!((shown.search.as_str(), shown.counts), ("em", vec![2, 1, 0, 0, 0]));
    assert_eq!(names(&mut bench), named(&[("Ember Player", Standing::Installed), absent("Gem Quest")]));
    let hints: Vec<String> = bench.screens().0.hints.into_iter().map(|hint| hint.label.into_owned()).collect();
    assert_eq!(hints, ["Options", "Clear search"]);
    search(&mut bench, " QUILL ");
    assert_eq!(names(&mut bench), named(&[("Anvil Backup", Standing::Update)]));
    search(&mut bench, "émber");
    assert_eq!(names(&mut bench), named(&[("Ember Player", Standing::Installed)]), "accents fold away");
    search(&mut bench, "zebra");
    let shown = list(&mut bench);
    assert!(shown.rows.rows.is_empty() && shown.has_table && shown.counts == [0; 5]);
    let empty = panel(&mut bench);
    assert!(empty.item.is_none() && empty.position.is_empty() && empty.is_searched);
    bench.press(Key::B);
    assert_eq!((list_search(&mut bench).as_str(), names(&mut bench).len()), ("", 7));
    // A closed keyboard keeps the search; Clear search ends it.
    search(&mut bench, "gem");
    assert_eq!(names(&mut bench), named(&[absent("Gem Quest")]));
    option(&mut bench, "Search");
    bench.press(Key::B);
    assert_eq!(list_search(&mut bench), "gem");
    assert_eq!(menu(&mut bench).title, "Gem Quest", "back on Options");
    bench.press(Key::B);
    option(&mut bench, "Clear search");
    assert_eq!((list_search(&mut bench).as_str(), names(&mut bench).len()), ("", 7));
}

#[test]
fn apps_narrow_as_one_types_and_cancel_goes_back_to_the_row() {
    let mut bench = stocked("store-live");
    (0..4).for_each(|_| drop(bench.press(Key::Down)));
    assert_eq!(card(&mut bench).name(), "Harbor Sync");
    bench.tap(Touch::Search);
    type_by_touch(&mut bench, "em");
    let found = list_over_keys(&mut bench);
    assert_eq!((found.search.as_str(), found.rows.total, found.counts[0]), ("em", 2, 2));
    type_by_touch(&mut bench, "b");
    assert_eq!(list_over_keys(&mut bench).rows.rows[0].name, "Ember Player");
    bench.press(Key::B);
    assert_eq!((list_search(&mut bench).as_str(), names(&mut bench).len()), ("", 7));
    assert_eq!(card(&mut bench).name(), "Harbor Sync");
}

#[test]
fn the_search_opens_by_l_and_r_and_by_the_header_which_clears_it() {
    let mut bench = stocked("store-search-ways");
    let chord = crate::buttons::Buttons::L | crate::buttons::Buttons::R;
    let none = crate::buttons::Buttons::empty();
    let keys = crate::nav::Keys::new(chord, chord, chord, (none, 0), None).with_chord(true);
    bench.keys(&keys);
    finish_typing(&mut bench, "gem");
    assert_eq!(names(&mut bench), named(&[absent("Gem Quest")]));
    bench.tap(Touch::Search);
    assert_eq!((list_search(&mut bench).as_str(), names(&mut bench).len()), ("", 7));
    bench.tap(Touch::Search);
    assert!(typed_line(&bench).is_some(), "without one it opens the keys");
}

#[test]
fn the_cursor_keeps_its_app_through_filters_and_sorts() {
    let mut bench = stocked("store-cursor");
    (0..4).for_each(|_| drop(bench.press(Key::Down)));
    let selected = |bench: &mut Bench| (card(bench).name().to_string(), panel(bench).position);
    assert_eq!(selected(&mut bench), ("Harbor Sync".into(), "5 of 7".into()));
    show(&mut bench, StoreFilter::Installed);
    assert_eq!(selected(&mut bench), ("Harbor Sync".into(), "3 of 3".into()));
    view(&mut bench, "Popularity (stars)");
    assert_eq!(selected(&mut bench), ("Harbor Sync".into(), "2 of 3".into()));
    search(&mut bench, "e");
    assert_eq!(panel(&mut bench).position, "1 of 2", "a new search starts at the top");
}

/// How the list check's last row ended.
fn list_end(bench: &Bench) -> Option<JobEnd> {
    let mut ends = bench.app.state.finished().into_iter().filter_map(|finished| match finished {
        Finished::Job(ended) if ended.job.subject == Subject::Check(Check::List) => Some(ended.end),
        _ => None,
    });
    ends.next_back()
}

#[test]
fn each_check_state_shows_with_and_without_a_kept_table() {
    for has_table in [false, true] {
        let bench = Bench::new(&format!("store-states-{has_table}"), Some(&unchecked()));
        if has_table {
            stock(&bench, &ROWS);
        }
        bench.list_versioned([(ANVIL, 0)], Media::Sd);
        let mut bench = opened(bench);
        let state = |bench: &mut Bench| {
            let shown = list(bench);
            (shown.check, shown.has_table, shown.rows.rows.len())
        };
        let rows = if has_table { 7 } else { 0 };
        let first = if has_table { StoreCheck::Current } else { StoreCheck::Never };
        assert_eq!(state(&mut bench), (first, has_table, rows));
        // Without a network the check fails and says so.
        option(&mut bench, "Check now");
        assert!(bench.toast().is_some_and(|text| text.starts_with("Homebrew not checked")));
        assert_eq!(state(&mut bench), (StoreCheck::Failed, has_table, rows));
        assert_eq!(panel(&mut bench).item.is_some(), has_table);
        bench.app.homebrew.mark_checking();
        assert_eq!(state(&mut bench), (StoreCheck::Checking, has_table, rows));
        bench.press(Key::A);
        let checks = menu(&mut bench).rows.rows.pop().unwrap();
        assert_eq!((checks.name.as_str(), checks.is_enabled), ("Check now", false), "one runs already");
    }
}

#[test]
fn check_now_waits_only_for_its_own_tables_check() {
    let bench = Bench::new("store-check-own", Some(&unchecked()));
    stock(&bench, &ROWS);
    let mut bench = opened(bench);
    bench.app.homebrew.mark_downloading("99.0.0");
    bench.app.homebrew.mark_running(Check::Games);
    bench.press(Key::A);
    let checks = menu(&mut bench).rows.rows.pop().unwrap();
    assert_eq!((checks.name.as_str(), checks.is_enabled), ("Check now", true), "neither brings this table");
}

#[test]
fn before_the_first_reading_the_list_says_it_loads() {
    let mut bench = Bench::new("store-reading", Some(&unchecked()));
    bench.tap(Touch::Tab(Tab::Homebrew));
    let Top::Store(shown) = bench.screens().0.body else { panic!("not Homebrew") };
    assert_eq!((shown.check, shown.has_table, shown.counts), (StoreCheck::Reading, false, Vec::new()));
    bench.tap(Touch::Tab(Tab::Store));
    let Top::Store(shown) = bench.screens().0.body else { panic!("not the Store") };
    assert_eq!((shown.check, shown.has_table, shown.counts), (StoreCheck::Reading, false, Vec::new()));
}

#[test]
fn check_now_brings_a_new_table_and_the_list_follows_it() {
    let fake = Fake::installed(OWN, table_site(&lines(&ROWS), &table_signer()));
    let bench = Bench::on_console("store-check-now", &unchecked(), fake);
    stock(&bench, &ROWS[..2]);
    bench.app.tick_homebrew(true, Instant::now());
    let mut bench = opened(bench);
    assert_eq!(list(&mut bench).counts, [2, 1, 1, 0, 0]);
    bench.app.tick_homebrew(true, Instant::now());
    option(&mut bench, "Check now");
    assert_eq!(list_end(&bench), Some(JobEnd::Done));
    settle(&mut bench);
    let shown = list(&mut bench);
    assert_eq!((shown.check, shown.has_table, shown.counts[0]), (StoreCheck::Current, true, 7));
    view(&mut bench, "Name");
    let rows = names(&mut bench);
    assert_eq!(rows[2], ("Ember Player".to_string(), Standing::Installed));
    assert_eq!(rows[3], ("Gem Quest".to_string(), Standing::Absent), "no day it joined");
}

#[test]
fn details_and_the_card_tell_each_standing() {
    let mut bench = stocked("store-details");
    let wanted = [
        (0, "Update available", Some("2.3.0"), Some(("Title ID", "000400000F7A0100"))),
        (2, "Installed", Some("5.0.2"), Some(("Title ID", "000400000F7A0200"))),
        (4, "Installed", None, Some(("File", "/HarborSync.nds"))),
        (5, "New in the store", None, None),
        (6, "Not installed", None, None),
    ];
    let mut at = 0;
    for (row, status, installed, place) in wanted {
        while at < row {
            bench.press(Key::Down);
            at += 1;
        }
        let shown = panel(&mut bench);
        let Some(StoreItem::App(card)) = shown.item else { panic!("no app's card") };
        assert_eq!(shown.position, format!("{} of 7", row + 1));
        assert_eq!(card.installed, installed.unwrap_or_default(), "{}", card.name);
        let facts = details(&mut bench);
        assert_eq!(value(&facts, "Status"), Some(status), "{}", card.name);
        assert_eq!(value(&facts, "Installed"), installed, "{}", card.name);
        assert_eq!(value(&facts, "Author"), Some(card.author.as_str()));
        if let Some((label, place)) = place {
            assert_eq!(value(&facts, label), Some(place), "{}", card.name);
        }
        assert_eq!(value(&facts, "Title ID").is_some(), row < 4, "{}", card.name);
    }
    (0..at).for_each(|_| drop(bench.press(Key::Up)));
    let anvil = details(&mut bench);
    let wanted = [
        ("Licence", "GPL-3.0"),
        ("Stars", "211"),
        ("Categories", "Utility, Save-tool"),
        ("Console", "—"),
        ("AI content", "—"),
        ("About", "Backs up save data."),
        ("Latest", "2.4.1"),
    ];
    for (label, text) in wanted {
        assert_eq!(value(&anvil, label), Some(text), "{label}");
    }
    let groups: Vec<&str> =
        anvil.iter().filter(|(label, _)| label.is_empty()).map(|(_, heading)| heading.as_str()).collect();
    assert_eq!(groups, ["Homebrew", "App", "On this console"], "an update's versions come first");
    assert!(matches!(bench.screens().1.body, Bottom::StorePanel(_)), "B goes back to the card");
}

#[test]
fn details_name_the_consoles_and_what_an_ai_made() {
    let shown = |consoles, ai_made| {
        let release = Release { consoles, ai_made, ..Release::default() };
        card::made(&release).into_iter().map(|fact| fact.value).collect::<Vec<_>>()
    };
    assert_eq!(shown(Consoles::Unknown, AiMade::Unknown), ["—", "—"]);
    assert_eq!(shown(Consoles::ThreeDs, AiMade::No), ["3DS", "No"]);
    assert_eq!(shown(Consoles::Ds, AiMade::Minor), ["DS", "Minor"]);
    assert_eq!(shown(Consoles::Both, AiMade::Yes), ["3DS, DS", "Yes"]);
}

#[test]
fn titles_still_mark_the_tables_apps() {
    let mut bench = stocked("store-titles-too");
    bench.tap(Touch::Tab(Tab::Titles));
    let Top::Titles(titles) = bench.screens().0.body else { panic!("not Titles") };
    let homebrew =
        server::config::Filter::ALL.iter().position(|filter| *filter == server::config::Filter::Homebrew).unwrap();
    assert_eq!(titles.counts[homebrew], 2, "both apps are homebrew");
    bench.tap(Touch::Tab(Tab::Homebrew));
    assert_eq!(list(&mut bench).counts, [7, 3, 1, 1, 0], "Homebrew reads what Titles read");
}
