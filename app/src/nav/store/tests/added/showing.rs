//! An added store's section: its list, states, views and Details.

use super::*;
use crate::period::CURSOR_REST;

#[test]
fn a_row_an_app_of_homebrew_also_has_is_marked() {
    let mut bench = shop("added-twin", &[sold("Lantern Sync"), sold("Moth Radio")]);
    let marks: Vec<_> = rows(&mut bench).into_iter().map(|row| (row.name, row.region)).collect();
    assert_eq!(marks, [("Lantern Sync".into(), "Homebrew".into()), ("Moth Radio".into(), String::new())]);
    assert_eq!(added_panel(&mut bench).twin, "Lantern Sync");
    bench.press(Key::Down);
    added(&mut bench);
    bench.screens_at(Instant::now() + CURSOR_REST);
    let panel = added_panel(&mut bench);
    assert_eq!((panel.twin.as_str(), panel.panel.position.as_str()), ("", "2 of 2"));
    let Some(StoreItem::App(card)) = panel.panel.item else { panic!("no card") };
    assert_eq!((card.name.as_str(), card.author.as_str(), card.version.as_str()), ("Moth Radio", "Ivo Penn", "1.0.0"));
    assert_eq!((card.categories, card.description.as_str()), (vec!["Utility".into(), "Save-tool".into()], "Made up."));
}

#[test]
fn details_names_the_store_first_and_says_what_the_card_says() {
    let mut bench = shop("added-details", &[sold("Lantern Sync")]);
    let facts = details(&mut bench);
    let heads: Vec<&str> = facts.iter().filter(|(name, _)| name.is_empty()).map(|(_, head)| head.as_str()).collect();
    assert_eq!(heads, [SHELF, "App", "On this console"]);
    let labels: Vec<&str> = facts.iter().map(|(name, _)| name.as_str()).filter(|name| !name.is_empty()).collect();
    let wanted = [
        "Author",
        "Address",
        "Checked",
        "Author",
        "Categories",
        "Latest",
        "Released",
        "Also in Homebrew",
        "About",
        "Status",
    ];
    assert_eq!(labels, wanted);
    assert_eq!(value(&facts, "Address"), Some("apps.example.com/shelf.unistore"));
    assert_eq!(value(&facts, "Also in Homebrew"), Some("Lantern Sync"));
}

#[test]
fn filters_sorts_and_search_work_and_come_back() {
    let mut bench = shop("added-views", &[sold("Moth Radio"), sold("Glass Tides"), sold("Night Ferry")]);
    assert_eq!(added(&mut bench).list.counts, [3, 0, 0]);
    bench.press(Key::Y);
    let page = grid(&mut bench);
    let labels: Vec<&str> = page.cells.iter().map(|cell| cell.label.as_str()).collect();
    assert_eq!(labels, ["Section", "Name", "Newest", "Order", "Category"]);
    assert_eq!(page.cells[0].value, SHELF);
    bench.press(Key::B);
    option(&mut bench, "Search");
    bench.nav.typed(&bench.app, Some("ferry".into()));
    let found = added(&mut bench).list;
    assert_eq!((found.search.as_str(), found.rows.rows.len()), ("ferry", 1));
    bench.press(Key::Select);
    assert_eq!(list(&mut bench).search, "", "Homebrew keeps its own search");
    bench.press(Key::Select);
    bench.press(Key::Select);
    let back = added(&mut bench).list;
    assert_eq!((back.search.as_str(), back.rows.rows[0].name.as_str()), ("ferry", "Night Ferry"));
    bench.press(Key::B);
    assert_eq!(rows(&mut bench).len(), 3);
    for (filter, count) in [(1, 0), (2, 0), (0, 3)] {
        bench.tap(Touch::Filter(filter));
        assert_eq!(rows(&mut bench).len(), count);
    }
}

#[test]
fn a_store_left_and_opened_again_stands_on_the_same_app() {
    let mut bench = shop("added-place", &[sold("Moth Radio"), sold("Glass Tides"), sold("Night Ferry")]);
    go_to(&mut bench, "Night Ferry");
    for _ in 0..3 {
        bench.press(Key::Select);
        settle(&mut bench);
    }
    assert_eq!(added(&mut bench).list.rows.cursor, Some(2));
    // Another tab in between keeps it open.
    bench.press(Key::R);
    bench.press(Key::L);
    assert_eq!((added(&mut bench).store.as_str(), added(&mut bench).list.rows.cursor), (SHELF, Some(2)));
}

/// What the card says of the store itself.
fn told(bench: &mut Bench) -> AddedStore {
    added_panel(bench).store
}

#[test]
fn a_first_fetch_that_fails_says_why_and_check_now_mends_it() {
    let mut bench = stocked("added-failing");
    serve(&bench, LINK, "<html>");
    add(&mut bench, LINK);
    let shown = added(&mut bench);
    assert_eq!(
        (shown.store.as_str(), shown.list.check, shown.list.has_table),
        ("shelf.unistore", StoreCheck::Failed, false)
    );
    let store = told(&mut bench);
    assert_eq!(
        (store.check, store.cause.as_str(), store.advice.as_str()),
        (StoreCheck::Failed, "Not a store file", "Check the link")
    );
    assert_eq!((store.address.as_str(), store.checked.as_str()), ("apps.example.com/shelf.unistore", ""));
    let page = sections(&mut bench);
    assert_eq!((page.rows.rows[2].name.as_str(), page.rows.rows[2].value.as_str()), ("shelf.unistore", "Check failed"));
    bench.press(Key::B);
    bench.press(Key::B);
    serve(&bench, LINK, shelf(SHELF, 1, &[sold("Moth Radio")]));
    option(&mut bench, "Check now");
    settle(&mut bench);
    assert_eq!(stands(&mut bench), [("Moth Radio".into(), Standing::Absent)]);
    let store = told(&mut bench);
    assert_eq!((store.name.as_str(), store.author.as_str(), store.cause.as_str()), (SHELF, "Mira Alder", ""));
    assert!(store.checked.starts_with("Checked "), "{}", store.checked);
}

#[test]
fn a_later_check_that_fails_keeps_the_list_and_warns() {
    let mut bench = shop("added-stale", &[sold("Moth Radio")]);
    serve(&bench, LINK, "<html>");
    option(&mut bench, "Check now");
    settle(&mut bench);
    let shown = added(&mut bench).list;
    assert_eq!((shown.check, shown.has_table, shown.rows.rows.len()), (StoreCheck::Failed, true, 1));
    // An app's card hides why: Details tells it.
    let facts = details(&mut bench);
    let told = |facts: &[(String, String)]| ["Cause", "Advice"].map(|name| value(facts, name).map(str::to_string));
    assert_eq!(told(&facts), [Some("Not a store file (byte 0)".into()), Some("Check the link".into())]);
    bench.press(Key::B);
    let page = sections(&mut bench);
    assert_eq!(page.rows.rows[2].value, "Check failed");
    bench.press(Key::B);
    bench.press(Key::B);
    serve(&bench, LINK, shelf(SHELF, 2, &[sold("Moth Radio")]));
    option(&mut bench, "Check now");
    settle(&mut bench);
    assert_eq!(told(&details(&mut bench)), [None, None]);
}

#[test]
fn an_empty_store_and_an_unmatched_search_say_so() {
    let mut bench = shop("added-empty", &[]);
    let shown = added(&mut bench).list;
    assert_eq!(
        (shown.check, shown.has_table, shown.rows.total, shown.counts),
        (StoreCheck::Current, true, 0, vec![0, 0, 0])
    );
    assert_eq!((told(&mut bench).name.as_str(), told(&mut bench).author.as_str()), (SHELF, "Mira Alder"));
    let offered = [("Search", ""), ("Clear search", ""), ("Check now", ""), ("Remove this store", "")];
    bench.press(Key::X);
    assert_eq!(pairs(&menu(&mut bench)), offered);
}

#[test]
fn stores_of_one_title_are_told_apart_by_address() {
    let mut bench = shop("added-namesakes", &[sold("Moth Radio")]);
    let other = "https://mirror.example.com/shelf.unistore";
    serve(&bench, other, shelf(SHELF, 1, &[sold("Glass Tides")]));
    add(&mut bench, other);
    assert_eq!(added(&mut bench).store, "mirror.example.com/shelf.unistore");
    let page = sections(&mut bench);
    let names: Vec<&str> = page.rows.rows.iter().map(|row| row.name.as_str()).collect();
    let both = ["apps.example.com/shelf.unistore", "mirror.example.com/shelf.unistore"];
    assert_eq!(names, ["Homebrew", "Games", both[0], both[1], "Add a store"]);
}

#[test]
fn a_console_that_listed_no_title_says_so_only_where_it_matters() {
    // Homebrew's own table may never have come.
    for (test, has_table) in [("added-unlisted", true), ("added-unlisted-bare", false)] {
        let mut bench = Bench::new(test, Some(&unchecked()));
        if has_table {
            bench.app.sd.write_all(RELEASES_FILE, format!("{HEADER}\n{}", lines_of(&ROWS)).as_bytes()).unwrap();
        }
        bench = opened(bench);
        serve(&bench, LINK, shelf(SHELF, 1, &[sold("Moth Radio")]));
        add(&mut bench, LINK);
        assert_eq!((stands(&mut bench)[0].1, added(&mut bench).list.check), (Standing::Unknown, StoreCheck::Current));
        bench.tap(Touch::Filter(1));
        assert_eq!(added(&mut bench).list.check, StoreCheck::Unlisted);
    }
}

fn lines_of(rows: &[&str]) -> String {
    super::super::lines(rows)
}
