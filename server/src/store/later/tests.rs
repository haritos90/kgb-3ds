//! Play later over a made-up table, and without one.

use super::*;
use crate::games::play_later::{ENTRIES_MAX, NAME_MAX_BYTES};
use crate::games::tests::{card, fixture, indexed, on_card};
use crate::host::HostFs;
use crate::storage::PLAY_LATER_FILE;
use crate::{store, title_id};

/// A title no table row has.
const GONE: u64 = 0x0004_0000_0FFF_0000;
const GONE_NAME: &str = "Umbral Teapot";
/// Rows listed, in the order added.
const LISTED: [usize; 6] = [40, 3, 20, 31, 5, 13];

/// A list of `LISTED` and one title the table lost.
fn list(fs: &HostFs) {
    let titles = LISTED.iter().map(|row| (fixture::id(*row), fixture::name(*row)));
    for (at, (id, name)) in titles.chain([(GONE, GONE_NAME.to_string())]).enumerate() {
        assert!(play_later::add(fs, id, &name, at as u64, &TitleIds::default()).unwrap());
    }
}

/// The listed IDs `view` shows, in its order.
fn ids(view: &View, marked: &[Marked]) -> Vec<u64> {
    let narrowed = narrow(view, marked);
    assert_eq!(narrowed.shown.len(), narrowed.counts.of(view.filter));
    narrowed.shown.iter().map(|at| marked[usize::from(*at)].entry.id).collect()
}

#[test]
fn a_new_view_shows_the_last_added_first() {
    let (fs, _, _) = indexed("later-added", fixture::table().as_bytes());
    list(&fs);
    let listing = read(&Shelf::default(), &fs, &TitleIds::default()).unwrap();
    assert!(listing.has_table);
    let newest: Vec<u64> = [GONE].into_iter().chain(LISTED.iter().rev().map(|row| fixture::id(*row))).collect();
    assert_eq!(ids(&View::default(), &listing.marked), newest);
    let oldest = View { sort: Sort { key: SortKey::Added, is_descending: false }, ..View::default() };
    assert_eq!(ids(&oldest, &listing.marked), newest.into_iter().rev().collect::<Vec<_>>());
}

#[test]
fn a_row_the_table_lost_keeps_its_name_and_sorts_last_without_facts() {
    let (fs, _, _) = indexed("later-gone", fixture::table().as_bytes());
    list(&fs);
    let marked = read(&Shelf::default(), &fs, &TitleIds::default()).unwrap().marked;
    let gone = marked.iter().find(|row| row.entry.id == GONE).unwrap();
    assert!(gone.game.is_none() && gone.name() == GONE_NAME);
    for key in [SortKey::Publisher, SortKey::Released] {
        for is_descending in [false, true] {
            let sorted = ids(&View { sort: Sort { key, is_descending }, ..View::default() }, &marked);
            let lacks = |id: &u64| {
                let row = marked.iter().find(|row| row.entry.id == *id).unwrap();
                row.game.as_ref().is_none_or(|game| match key {
                    SortKey::Publisher => game.publisher.is_empty(),
                    _ => game.released.is_none(),
                })
            };
            assert!(sorted.is_sorted_by_key(lacks), "{key:?} {is_descending}");
            assert!(sorted.len() == marked.len() && lacks(sorted.last().unwrap()));
        }
    }
    let found = ids(&View { text: "teapot UMBRAL".into(), ..View::default() }, &marked);
    assert_eq!(found, [GONE]);
    assert!(!ids(&View { kind: Some(Listed::Game), ..View::default() }, &marked).contains(&GONE));
}

#[test]
fn orders_match_the_games_sections() {
    let (fs, _, _) = indexed("later-orders", fixture::table().as_bytes());
    for (at, row) in LISTED.iter().enumerate() {
        play_later::add(&fs, fixture::id(*row), "Kept", at as u64, &TitleIds::default()).unwrap();
    }
    let (shelf, none) = (Shelf::default(), TitleIds::default());
    let marked = read(&shelf, &fs, &none).unwrap().marked;
    for key in [SortKey::Name, SortKey::Publisher, SortKey::Released] {
        for is_descending in [false, true] {
            let sort = Sort { key, is_descending };
            let every = store::games::View { is_one_per_game: false, sort, ..Default::default() };
            let rows = store::games::browse(&shelf, &fs, &every, &none).unwrap().unwrap();
            let shown = rows.window(&fs, 0, rows.len()).unwrap();
            let games: Vec<u64> = shown.iter().filter(|shown| shown.is_listed).map(|shown| shown.game.id).collect();
            assert_eq!(ids(&View { sort, ..View::default() }, &marked), games, "{sort:?}");
        }
    }
}

#[test]
fn counts_follow_the_kind_the_genre_and_the_search() {
    let (fs, _, _) = indexed("later-counts", fixture::table().as_bytes());
    list(&fs);
    let installed = TitleIds::new([fixture::id(3), fixture::id(5), GONE]);
    let marked = read(&Shelf::default(), &fs, &installed).unwrap().marked;
    let counts = |view: &View| {
        let counts = narrow(view, &marked).counts;
        [Filter::All, Filter::Installed, Filter::NotInstalled].map(|filter| counts.of(filter))
    };
    assert_eq!(counts(&View::default()), [7, 3, 4]);
    assert_eq!(counts(&View { filter: Filter::Installed, ..View::default() }), [7, 3, 4]);
    let games = LISTED.iter().filter(|row| fixture::kind(**row) == Listed::Game.key()).count();
    assert_eq!(counts(&View { kind: Some(Listed::Game), ..View::default() })[0], games);
    assert_eq!(counts(&View { text: GONE_NAME.into(), ..View::default() }), [1, 1, 0]);
    let is_action =
        |row: &&Marked| row.game.as_ref().is_some_and(|game| game.store.genres().any(|genre| genre == Genre::Action));
    let actions = marked.iter().filter(is_action).count();
    assert!(actions > 0);
    assert_eq!(counts(&View { genre: Some(Genre::Action), ..View::default() })[0], actions);
    let shown = ids(&View { filter: Filter::Installed, ..View::default() }, &marked);
    assert!(shown.len() == 3 && shown.iter().all(|id| installed.contains(*id)));
}

#[test]
fn without_a_table_the_list_shows_kept_names() {
    let (fs, _) = card("later-tableless");
    list(&fs);
    let installed = TitleIds::new([fixture::id(3)]);
    let listing = read(&Shelf::default(), &fs, &installed).unwrap();
    assert!(!listing.has_table && listing.marked.iter().all(|row| row.game.is_none()));
    let by_name = View { sort: Sort::by(SortKey::Name), text: "e".into(), ..View::default() };
    let names: Vec<&str> =
        narrow(&by_name, &listing.marked).shown.iter().map(|at| listing.marked[usize::from(*at)].name()).collect();
    assert!(names.contains(&GONE_NAME) && names.iter().map(|name| folded(name)).is_sorted());
    assert_eq!(ids(&View { filter: Filter::Installed, ..View::default() }, &listing.marked), [fixture::id(3)]);
    let refused = add(&Shelf::default(), &fs, fixture::id(1), 9, &installed);
    assert_eq!(refused, Err(Failure::NotInGamesTable.into()));
}

#[test]
fn an_add_takes_the_tables_name_and_answers_the_first_time() {
    let (fs, _, _) = indexed("later-add", fixture::table().as_bytes());
    let shelf = Shelf::default();
    let installed = TitleIds::new([fixture::id(2)]);
    let added = |row: usize, now| add(&shelf, &fs, fixture::id(row), now, &installed);
    assert_eq!((added(6, 100), added(6, 200)), (Ok(100), Ok(100)));
    assert_eq!(play_later::entries(&fs).unwrap()[0].name, fixture::name(6));
    assert_eq!(added(2, 100), Err(Failure::PlayLaterInstalled.into()));
    let add_on = (0..fixture::ROWS).find(|row| fixture::kind(*row) == Listed::Addon.key()).unwrap();
    assert_eq!(added(add_on, 100), Err(Failure::NotInGamesTable.into()));
    assert_eq!(add(&shelf, &fs, GONE, 100, &installed), Err(Failure::NotInGamesTable.into()));
    assert_eq!(play_later::entries(&fs).unwrap().len(), 1);
}

#[test]
fn a_full_list_refuses_a_new_title_but_not_a_listed_one() {
    let (fs, root, _) = indexed("later-full", fixture::table().as_bytes());
    let line = |at: usize| format!("{}\t{at}\tFiller {at}\n", title_id::hex(GONE + at as u64 * 0x100));
    let full: String = (0..ENTRIES_MAX).map(line).collect();
    std::fs::write(on_card(&root, PLAY_LATER_FILE), full).unwrap();
    let (shelf, none) = (Shelf::default(), TitleIds::default());
    assert_eq!(add(&shelf, &fs, fixture::id(0), 9, &none), Err(Failure::PlayLaterFull.into()));
    assert_eq!(add(&shelf, &fs, GONE + 0x500, 9, &none), Ok(5));
    let marked = read(&shelf, &fs, &none).unwrap().marked;
    let narrowed = narrow(&View::default(), &marked);
    assert_eq!((narrowed.shown.len(), narrowed.counts.of(Filter::All)), (ENTRIES_MAX, ENTRIES_MAX));
}

/// The most bytes a full list of longest names holds.
const LIST_MAX_BYTES: usize = 150 << 10;

#[test]
fn a_full_list_of_the_longest_names_stays_small() {
    let name = "W".repeat(NAME_MAX_BYTES);
    let (publisher, product) = ("Brindle Works and Friends of Northcape", "CTR-P-ABCE");
    let id = |at: usize| title_id::hex(GONE + at as u64 * 0x100);
    let row = |at: usize| format!("{}\tgame\t\t\t15000\taction\t\ten\tcard\t{name}\t{publisher}\t{product}\n", id(at));
    let table = (0..ENTRIES_MAX).fold(format!("{}\n", fixture::HEADER), |table, at| table + &row(at));
    let (fs, root, _) = indexed("later-bytes", table.as_bytes());
    let full = (0..ENTRIES_MAX).fold(String::new(), |list, at| list + &format!("{}\t{at}\t{name}\n", id(at)));
    std::fs::write(on_card(&root, PLAY_LATER_FILE), full).unwrap();
    let marked = read(&Shelf::default(), &fs, &TitleIds::default()).unwrap().marked;
    let texts = |row: &Marked| {
        let game = row.game.as_ref().unwrap();
        [&row.entry.name, &game.name, &game.publisher, &game.product].map(String::capacity).iter().sum::<usize>()
    };
    let bytes = marked.capacity() * size_of::<Marked>() + marked.iter().map(texts).sum::<usize>();
    assert!(marked.len() == ENTRIES_MAX && bytes <= LIST_MAX_BYTES, "{bytes}");
    assert!(narrow(&View::default(), &marked).shown.capacity() <= 2 * ENTRIES_MAX);
}

/// A connection worker's stack on the console.
const WORKER_STACK_BYTES: usize = 64 << 10;

#[test]
#[expect(clippy::disallowed_methods, reason = "bounded-stack host test")]
fn every_section_fits_a_workers_stack() {
    let (fs, _, _) = indexed("later-stack", fixture::table().as_bytes());
    let work = move || {
        let (shelf, none) = (Shelf::default(), TitleIds::default());
        let view = store::games::View { text: "zorbel fennick".into(), ..Default::default() };
        let rows = store::games::browse_kept(&shelf, &fs, &view, &none, std::time::Instant::now());
        assert!(!rows.unwrap().unwrap().window(&fs, 0, 100).unwrap().is_empty());
        for row in 0..30 {
            add(&shelf, &fs, fixture::id(row * 7), 1, &none).unwrap_or_default();
        }
        let marked = read(&shelf, &fs, &none).unwrap().marked;
        let view = View { sort: Sort::by(SortKey::Publisher), text: "e".into(), ..View::default() };
        assert!(!narrow(&view, &marked).shown.is_empty());
    };
    std::thread::Builder::new().stack_size(WORKER_STACK_BYTES).spawn(work).unwrap().join().unwrap();
}
