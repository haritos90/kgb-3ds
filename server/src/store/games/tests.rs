//! Views of a made-up games table.

mod typing;

use super::*;
use crate::card::write_whole;
use crate::games::play_later;
use crate::games::tests::{card, fixture, indexed, place};
use crate::host::HostFs;
use crate::storage::PLAY_LATER_FILE;
use crate::store::shelf::Share;

/// Rows of the fixture's kind that views leave out.
fn add_ons() -> usize {
    (0..fixture::ROWS).filter(|row| fixture::kind(*row) == Listed::Addon.key()).count()
}

fn seen(shelf: &Shelf, fs: &HostFs, view: &View, installed: &TitleIds) -> (Rows, Vec<Shown>) {
    let rows = browse(shelf, fs, view, installed).unwrap();
    let window = rows.window(fs, 0, rows.len()).unwrap();
    assert!(rows.has_table() && window.len() == rows.len());
    assert_eq!(rows.len(), rows.counts().of(view.filter));
    let of_table = |row: Row| match row {
        Row::Table(shown) => shown,
        Row::Listed(marked) => panic!("{marked:?}"),
    };
    (rows, window.into_iter().map(of_table).collect())
}

#[test]
fn a_view_shows_one_copy_of_each_game_and_no_add_ons() {
    let (fs, _, _) = indexed("store-copies", fixture::table().as_bytes());
    let shelf = Shelf::default();
    let (rows, shown) = seen(&shelf, &fs, &View::default(), &TitleIds::default());
    // Three rows in a line are one game's copies.
    assert_eq!((rows.total(), rows.len()), (fixture::ROWS, fixture::ROWS / 3));
    assert!(shown.iter().all(|shown| shown.game.kind != Listed::Addon));
    let every = View { is_one_per_game: false, ..View::default() };
    let (rows, shown) = seen(&shelf, &fs, &every, &TitleIds::default());
    assert_eq!(rows.len(), fixture::ROWS - add_ons());
    assert!(add_ons() > 0 && shown.iter().all(|shown| shown.game.kind != Listed::Addon));
}

#[test]
fn the_copy_shown_is_the_installed_the_listed_or_the_consoles() {
    let (fs, _, _) = indexed("store-region", fixture::table().as_bytes());
    let shelf = Shelf::default();
    let under = |region_first, installed: &TitleIds| -> Vec<u64> {
        let view = View { region_first, ..View::default() };
        seen(&shelf, &fs, &view, installed).1.iter().map(|shown| shown.game.id).collect()
    };
    let shown = |installed: &TitleIds| under(None, installed);
    let [japan, america, europe] = [0, 1, 2].map(fixture::id);
    assert!(shown(&TitleIds::default()).contains(&america), "no region published");
    let chosen = |region| under(Some(region), &TitleIds::default());
    let has_choice = || chosen("JPN").contains(&japan) && chosen("EUR").contains(&europe);
    assert!(has_choice());
    shelf.publish(Share { region: Some("EUR"), ..Share::default() });
    assert!(has_choice() && shown(&TitleIds::default()).contains(&europe));
    let all = |region_first| View { is_one_per_game: false, region_first, ..View::default() }.query(Some("EUR"));
    assert_eq!(all(Some("JPN")), all(None), "every copy is kept");
    assert!(play_later::add(&fs, america, "Listed", 1, &TitleIds::default()).unwrap());
    let ids = shown(&TitleIds::default());
    assert!(ids.contains(&america) && !ids.contains(&europe));
    let ids = shown(&TitleIds::new([japan]));
    assert!(ids.contains(&japan) && !ids.contains(&america) && !ids.contains(&europe));
    assert!(under(Some("EUR"), &TitleIds::new([japan])).contains(&japan));
}

#[test]
fn counts_follow_the_kind_the_genre_and_the_search() {
    let (fs, _, _) = indexed("store-counts", fixture::table().as_bytes());
    let shelf = Shelf::default();
    let installed = TitleIds::new((0..fixture::ROWS).filter(|row| row % 4 == 2).map(fixture::id));
    let base = View {
        kind: Some(GameType::Kind(Listed::Game)),
        is_one_per_game: false,
        text: " Zorbel ".into(),
        ..View::default()
    };
    let all = seen(&shelf, &fs, &base, &installed).0.counts();
    for filter in [Filter::Installed, Filter::NotInstalled] {
        let (rows, shown) = seen(&shelf, &fs, &View { filter, ..base.clone() }, &installed);
        assert!(rows.counts() == all && !rows.is_empty(), "{filter:?}");
        assert!(shown.iter().all(|shown| shown.is_installed == (filter == Filter::Installed)));
    }
    assert_eq!(all.of(Filter::All), all.of(Filter::Installed) + all.of(Filter::NotInstalled));
    let puzzles = seen(&shelf, &fs, &View { genre: Some(Genre::Puzzle), ..base }, &installed).0.counts();
    assert!((1..all.of(Filter::All)).contains(&puzzles.of(Filter::All)));
}

#[test]
fn orders_run_the_way_they_are_first_wanted() {
    let (fs, _, _) = indexed("store-orders", fixture::table().as_bytes());
    let shelf = Shelf::default();
    let sort = |sort| seen(&shelf, &fs, &View { sort, ..View::default() }, &TitleIds::default()).1;
    let sorted = |key| sort(Sort::by(key));
    let days: Vec<_> = sorted(SortKey::Released).iter().map_while(|shown| shown.game.released).collect();
    assert!(days.len() > 9 && days.is_sorted_by(|newer, older| newer >= older));
    let publishers: Vec<String> = sorted(SortKey::Publisher).into_iter().map(|shown| shown.game.publisher).collect();
    assert_eq!((publishers[0].as_str(), publishers.last().map(String::as_str)), ("Brindle Works", Some("")));
    let lacking = sort(Sort { key: SortKey::Stars, is_descending: false });
    assert_eq!(lacking, sorted(SortKey::Name), "an order games lack");
}

#[test]
fn another_filter_keeps_the_order_unless_it_lacks_it() {
    let released = Sort { key: SortKey::Released, is_descending: false };
    let base = View { sort: released, text: "zorbel".into(), ..View::default() };
    let installed = base.clone().under(Filter::Installed);
    assert_eq!(installed, View { filter: Filter::Installed, ..base.clone() });
    let later = installed.under(Filter::PlayLater);
    assert_eq!((later.sort, later.text.as_str()), (Sort::by(SortKey::Added), "zorbel"));
    let rising = Sort { key: SortKey::Added, is_descending: false };
    let turned = View { sort: rising, ..later };
    assert_eq!(turned.clone().under(Filter::PlayLater), turned);
    assert_eq!(turned.under(Filter::All).sort, Sort::by(SortKey::Name));
}

#[test]
fn an_installed_listed_game_carries_both_marks() {
    let (fs, _, _) = indexed("store-both", fixture::table().as_bytes());
    let id = fixture::id(11);
    assert!(play_later::add(&fs, id, "Both", 1, &TitleIds::default()).unwrap());
    let view = View { filter: Filter::Installed, ..View::default() };
    let (_, shown) = seen(&Shelf::default(), &fs, &view, &TitleIds::new([id]));
    assert_eq!(shown.len(), 1);
    assert!(shown[0].game.id == id && shown[0].is_installed && shown[0].is_listed);
}

#[test]
fn without_an_indexed_table_there_is_nothing_to_browse() {
    let (fs, root) = card("store-none");
    let shelf = Shelf::default();
    let ready = || browse(&shelf, &fs, &View::default(), &TitleIds::default()).unwrap().has_table();
    assert!(!ready());
    assert!(play_later::add(&fs, fixture::id(1), "Kept", 1, &TitleIds::default()).unwrap());
    let rows = browse(&shelf, &fs, &View::default(), &TitleIds::default()).unwrap();
    assert!(rows.is_empty() && rows.total() == 0 && rows.window(&fs, 0, 50).unwrap().is_empty());
    assert_eq!(Filter::ALL.map(|filter| rows.counts().of(filter)), [0, 0, 0, 0, 0, 0, 1]);
    place(&root, fixture::table().as_bytes());
    assert!(!ready(), "not indexed yet");
    games::build(&fs).unwrap();
    assert!(ready());
}

#[test]
fn an_unreadable_play_later_fails_only_its_own_view() {
    let (fs, _, _) = indexed("store-later-unread", fixture::table().as_bytes());
    let shelf = Shelf::default();
    let whole = browse(&shelf, &fs, &View::default(), &TitleIds::default()).unwrap();
    assert!(play_later::add(&fs, fixture::id(1), "Listed", 1, &TitleIds::default()).unwrap());
    // Longer than any list the app writes.
    write_whole(&fs, PLAY_LATER_FILE, &vec![b' '; 70 << 10]).unwrap();
    let rows = browse(&shelf, &fs, &View::default(), &TitleIds::default()).unwrap();
    assert_eq!((rows.len(), rows.counts().of(Filter::PlayLater)), (whole.len(), 0));
    let shown = rows.window(&fs, 0, rows.len()).unwrap();
    assert!(shown.iter().all(|row| !row.is_listed()));
    let later = View::default().under(Filter::PlayLater);
    assert!(browse(&shelf, &fs, &later, &TitleIds::default()).is_err());
}

#[test]
fn a_view_holds_two_bytes_a_row_kept_and_three_bits_of_each() {
    let (fs, _, catalogue) = indexed("store-bytes", fixture::table().as_bytes());
    let view = View { is_one_per_game: false, ..View::default() };
    let (rows, _) = seen(&Shelf::default(), &fs, &view, &TitleIds::default());
    let Source::Table { matches, marks } = &rows.source else { panic!("{rows:?}") };
    assert_eq!(matches.bytes(), rows.len() * size_of::<u16>() + RowMarks::bytes_for(catalogue.rows()) / 2);
    assert_eq!(marks.bytes(), RowMarks::bytes_for(catalogue.rows()));
}

#[test]
fn place_of_finds_a_listed_game_by_title_id() {
    let (fs, _, _) = indexed("store-place-of", fixture::table().as_bytes());
    let shelf = Shelf::default();
    let rows = browse(&shelf, &fs, &View::default(), &TitleIds::default()).unwrap();
    let shown = rows.window(&fs, 0, rows.len()).unwrap();
    for (at, row) in shown.iter().enumerate() {
        assert_eq!(rows.place_of(&shelf, &fs, row.id()).unwrap(), Some(at));
    }
    assert_eq!(rows.place_of(&shelf, &fs, 0xDEAD_BEEF).unwrap(), None);
}
