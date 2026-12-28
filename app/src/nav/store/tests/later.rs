//! Play later, the games marked for another day.

use server::games::TitleIds;
use server::games::play_later;
use server::storage::{GAMES_FILE, GAMES_INDEX_FILE};
use server::store::later;
use ui::model::StoreCheck;

use super::games::{ALL, AMBER, BRASS, DUSK, first_option, gamed, games_of, select};
use super::*;

const DAY: u64 = 86_400;
/// Marked before the table dropped it.
const GONE: u64 = 0x0004_0000_0D00_0100;

/// Marks `ids`, each named, a day after the last.
fn mark(bench: &Bench, ids: &[(u64, &str)]) {
    for (day, (id, name)) in (1..).zip(ids) {
        play_later::add(bench.app.sd.as_ref(), *id, name, day * DAY, &TitleIds::default()).unwrap();
    }
}

fn day(bench: &Bench, day: u64) -> String {
    crate::language::date(day * DAY, bench.app.state.settings().date)
}

#[test]
fn marked_games_show_the_last_added_first_and_sort_apart() {
    let mut bench = gamed("later-order");
    mark(&bench, &[(BRASS, "Brass"), (GONE, "Cloud Archer"), (AMBER[1], "Amber")]);
    show(&mut bench, StoreFilter::PlayLater);
    let shown = list(&mut bench);
    assert_eq!((shown.summary.as_str(), shown.rows.total), ("Added ↓", 3));
    let rows = [("Amber Hollow", 3), ("Cloud Archer", 2), ("Brass Lantern", 1)];
    let wanted: Vec<(String, String)> = rows.iter().map(|(name, at)| (name.to_string(), day(&bench, *at))).collect();
    assert_eq!(facts(&mut bench), wanted);
    assert_eq!(names(&mut bench)[1], ("Cloud Archer".into(), Standing::Missing), "the table lacks its row");
    view(&mut bench, "Name");
    assert_eq!(facts(&mut bench)[0], ("Amber Hollow".into(), "Brindle Works".into()));
    view(&mut bench, "Order");
    assert_eq!(list(&mut bench).summary, "Name ↓");
    show(&mut bench, StoreFilter::All);
    assert_eq!(list(&mut bench).summary, "Name ↑", "the catalogue kept its own order");
    view(&mut bench, "Publisher");
    show(&mut bench, StoreFilter::PlayLater);
    assert_eq!(list(&mut bench).summary, "Name ↓");
    bench.press(Key::Y);
    let labels: Vec<String> = grid(&mut bench).cells.into_iter().map(|cell| cell.label).collect();
    assert_eq!(labels, ["Platform", "Added", "Name", "Publisher", "Released", "Order", "Type", "Genre"]);
}

#[test]
fn without_a_table_the_kept_names_stay() {
    let mut bench = Bench::new("later-no-table", Some(&unchecked()));
    bench.list_versioned([(DUSK, 0)], Media::Sd);
    mark(&bench, &[(BRASS, "Brass Lantern"), (GONE, "Cloud Archer")]);
    settle(&mut bench);
    let mut bench = games_of(opened(bench));
    show(&mut bench, StoreFilter::PlayLater);
    let shown = list(&mut bench);
    assert_eq!((shown.check, shown.has_table, shown.counts), (StoreCheck::Never, false, vec![0, 0, 0, 2]));
    let wanted = [("Cloud Archer", Standing::Listed), ("Brass Lantern", Standing::Listed)];
    assert_eq!(names(&mut bench), named(&wanted));
    let StoreItem::Game(game) = card(&mut bench) else { panic!("no game") };
    assert_eq!((game.standing, game.added.clone(), game.kind.as_str()), (Standing::Listed, day(&bench, 2), ""));
    let known = details(&mut bench);
    let labels: Vec<&str> = known.iter().map(|(label, _)| label.as_str()).collect();
    assert_eq!(labels, ["", "Status", "Title ID", "Added", "Download"], "nothing the table would say");
    option(&mut bench, "Remove from Play later");
    assert_eq!(names(&mut bench), named(&wanted[1..]));
}

#[test]
fn an_installed_marked_game_stays_with_its_mark() {
    let mut bench = gamed("later-installed");
    mark(&bench, &[(BRASS, "Brass"), (AMBER[1], "Amber")]);
    show(&mut bench, StoreFilter::PlayLater);
    assert_eq!(list(&mut bench).rows.total, 2);
    relist(&bench, &[app(DUSK, "1.0.0"), app(BRASS, "1.0.0")]);
    settle(&mut bench);
    let wanted = [("Amber Hollow", Standing::Listed), ("Brass Lantern", Standing::Installed)];
    assert_eq!(names(&mut bench), named(&wanted));
    select(&mut bench, "Brass Lantern");
    assert_eq!(first_option(&mut bench), ("Remove from Play later".into(), String::new(), true));
}

#[test]
fn a_marked_copy_leads_its_game() {
    let mut bench = gamed("later-copy");
    assert_eq!(list(&mut bench).rows.rows[0].region, "USA");
    mark(&bench, &[(AMBER[0], "Kohaku")]);
    let shown = list(&mut bench);
    assert_eq!((shown.rows.total, shown.counts[3]), (ALL, 1));
    search(&mut bench, "kohaku");
    let shown = list(&mut bench);
    assert_eq!((shown.rows.rows[0].region.as_str(), shown.rows.rows[0].standing), ("JPN", Standing::Listed));
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test adds as a page's request does")]
fn a_game_a_page_adds_shows_once_the_list_moved() {
    let mut bench = gamed("later-page");
    show(&mut bench, StoreFilter::PlayLater);
    assert_eq!(list(&mut bench).rows.total, 0);
    let still = bench.nav.pace(&bench.app, &bench.view);
    let (sd, shelf) = (bench.app.sd.clone(), bench.app.state.shelf());
    std::thread::spawn(move || later::add(&shelf, sd.as_ref(), BRASS, DAY, &TitleIds::default()).unwrap())
        .join()
        .unwrap();
    assert_ne!(bench.nav.pace(&bench.app, &bench.view), still, "the screens are built again");
    assert_eq!(names(&mut bench), named(&[("Brass Lantern", Standing::Listed)]));
}

#[test]
fn a_table_that_goes_leaves_the_marked_games() {
    let mut bench = gamed("later-gone");
    mark(&bench, &[(BRASS, "Brass Lantern")]);
    show(&mut bench, StoreFilter::PlayLater);
    assert!(list(&mut bench).has_table);
    for file in [GAMES_FILE, GAMES_INDEX_FILE] {
        bench.app.sd.remove_file(file).unwrap();
    }
    mark(&bench, &[(AMBER[1], "Amber Hollow")]);
    let shown = list(&mut bench);
    assert_eq!((shown.has_table, shown.rows.total), (false, 2));
}
