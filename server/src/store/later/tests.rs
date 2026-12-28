//! Play later over a made-up table, and without one.

use super::*;
use crate::catalog::{Genre, Listed};
use crate::config::Settings;
use crate::files::tripwire::{Act, Moment, Op, Snag};
use crate::games::GameType;
use crate::games::play_later::{ENTRIES_MAX, NAME_MAX_BYTES};
use crate::games::tests::{card, fixture, indexed, on_card, place};
use crate::host::HostFs;
use crate::state::State;
use crate::storage::{GAMES_FILE, GAMES_INDEX_FILE, PLAY_LATER_FILE};
use crate::store::games::{Row, Rows, browse, browse_kept};
use crate::store::{Counts, Filter};
use crate::title_id;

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

/// The games as Play later first shows them.
fn view() -> View {
    View::default().under(Filter::PlayLater)
}

fn seen(fs: &HostFs, view: &View, installed: &TitleIds) -> (Rows, Vec<Row>) {
    let rows = browse(&Shelf::default(), fs, view, installed).unwrap();
    let window = rows.window(fs, 0, rows.len()).unwrap();
    assert_eq!(window.len(), rows.len());
    (rows, window)
}

fn shown(fs: &HostFs, view: &View) -> Vec<Row> {
    seen(fs, view, &TitleIds::default()).1
}

fn ids(rows: &[Row]) -> Vec<u64> {
    rows.iter().map(Row::id).collect()
}

/// The rows `counts` has for each filter of games.
fn counted(counts: Counts) -> [usize; 4] {
    [Filter::All, Filter::Installed, Filter::NotInstalled, Filter::PlayLater].map(|filter| counts.of(filter))
}

#[test]
fn the_filter_first_shows_the_last_added() {
    let (fs, _, _) = indexed("later-added", fixture::table().as_bytes());
    list(&fs);
    let newest: Vec<u64> = [GONE].into_iter().chain(LISTED.iter().rev().map(|row| fixture::id(*row))).collect();
    let rows = shown(&fs, &view());
    assert_eq!(ids(&rows), newest);
    let added: Vec<u64> = rows.iter().filter_map(Row::added).collect();
    assert_eq!(added, [6, 5, 4, 3, 2, 1, 0]);
    assert!(rows.iter().all(Row::is_listed));
    let oldest = View { sort: Sort { key: SortKey::Added, is_descending: false }, ..view() };
    assert_eq!(ids(&shown(&fs, &oldest)), newest.into_iter().rev().collect::<Vec<_>>());
}

#[test]
fn a_row_the_table_lost_keeps_its_name_and_sorts_last_without_facts() {
    let (fs, _, _) = indexed("later-gone", fixture::table().as_bytes());
    list(&fs);
    let rows = shown(&fs, &view());
    let gone = rows.iter().find(|row| row.id() == GONE).unwrap();
    assert!(gone.game().is_none() && gone.name() == GONE_NAME);
    let lacks = |key: SortKey, row: &Row| match key {
        SortKey::Publisher => row.game().is_none_or(|game| game.publisher.is_empty()),
        _ => row.game().is_none_or(|game| game.released.is_none()),
    };
    for key in [SortKey::Publisher, SortKey::Released] {
        for is_descending in [false, true] {
            let sorted = shown(&fs, &View { sort: Sort { key, is_descending }, ..view() });
            assert!(sorted.is_sorted_by_key(|row| lacks(key, row)), "{key:?} {is_descending}");
            assert!(sorted.len() == rows.len() && lacks(key, sorted.last().unwrap()));
        }
    }
    assert_eq!(ids(&shown(&fs, &View { text: "teapot UMBRAL".into(), ..view() })), [GONE]);
    assert!(!ids(&shown(&fs, &View { kind: Some(GameType::Kind(Listed::Game)), ..view() })).contains(&GONE));
}

#[test]
fn orders_match_the_other_filters() {
    let (fs, _, _) = indexed("later-orders", fixture::table().as_bytes());
    for (at, row) in LISTED.iter().enumerate() {
        play_later::add(&fs, fixture::id(*row), "Kept", at as u64, &TitleIds::default()).unwrap();
    }
    for key in [SortKey::Name, SortKey::Publisher, SortKey::Released] {
        for is_descending in [false, true] {
            let sort = Sort { key, is_descending };
            let every = View { is_one_per_game: false, sort, ..View::default() };
            let games: Vec<Row> = shown(&fs, &every).into_iter().filter(Row::is_listed).collect();
            assert_eq!(ids(&shown(&fs, &View { sort, ..view() })), ids(&games), "{sort:?}");
        }
    }
}

#[test]
fn names_go_by_their_first_letter_or_digit() {
    let (fs, root, _) = indexed("later-marked", fixture::marked_table().as_bytes());
    for (at, name) in fixture::MARKED.iter().rev().enumerate() {
        play_later::add(&fs, fixture::marked_id(at), name, at as u64, &TitleIds::default()).unwrap();
    }
    let sorted = |is_descending| -> Vec<String> {
        let sort = Sort { key: SortKey::Name, is_descending };
        shown(&fs, &View { sort, ..view() }).iter().map(|row| row.name().to_string()).collect()
    };
    let falling: Vec<&str> = fixture::MARKED.into_iter().rev().collect();
    for has_table in [true, false] {
        assert_eq!(
            (sorted(false), sorted(true)),
            (fixture::MARKED.map(String::from).to_vec(), falling.iter().map(|name| (*name).to_string()).collect()),
            "{has_table}"
        );
        std::fs::remove_file(on_card(&root, GAMES_FILE)).ok();
    }
}

#[test]
fn both_copies_of_a_game_stay_on_the_list() {
    let (fs, _, _) = indexed("later-copies", fixture::table().as_bytes());
    for (at, row) in [0, 1].into_iter().enumerate() {
        play_later::add(&fs, fixture::id(row), "Kept", at as u64, &TitleIds::default()).unwrap();
    }
    assert!(view().is_one_per_game);
    assert_eq!(ids(&shown(&fs, &view())), [fixture::id(1), fixture::id(0)]);
    let games = ids(&shown(&fs, &View::default()));
    assert!(games.contains(&fixture::id(0)) && !games.contains(&fixture::id(1)));
}

#[test]
fn every_filter_answers_the_counts_of_all_four() {
    let (fs, _, _) = indexed("later-counts", fixture::table().as_bytes());
    list(&fs);
    let installed = TitleIds::new([fixture::id(3), fixture::id(5), GONE]);
    let base = View { is_one_per_game: false, ..View::default() };
    let views = [
        base.clone(),
        View { kind: Some(GameType::Kind(Listed::Game)), ..base.clone() },
        View { genre: Some(Genre::Action), ..base.clone() },
        View { text: "zorbel".into(), ..base },
    ];
    for chosen in views {
        let under = |filter| seen(&fs, &chosen.clone().under(filter), &installed);
        let counts = counted(under(Filter::All).0.counts());
        assert_eq!((counts[0], counts[3]), (counts[1] + counts[2], LISTED.len() + 1));
        for filter in [Filter::Installed, Filter::NotInstalled, Filter::PlayLater] {
            assert_eq!(counted(under(filter).0.counts()), counts, "{filter:?} {chosen:?}");
        }
    }
    let kept = |view: &View| seen(&fs, view, &installed).1;
    let games = LISTED.iter().filter(|row| fixture::kind(**row) == Listed::Game.key()).count();
    assert_eq!(kept(&View { kind: Some(GameType::Kind(Listed::Game)), ..view() }).len(), games);
    let actions = kept(&View { genre: Some(Genre::Action), ..view() });
    let is_action = |row: &Row| row.game().unwrap().store.genres().any(|genre| genre == Genre::Action);
    assert!(!actions.is_empty() && actions.len() < LISTED.len() && actions.iter().all(is_action));
    let marked = kept(&view());
    assert!(marked.iter().all(|row| row.is_installed() == installed.contains(row.id())));
}

#[test]
fn without_a_table_the_list_shows_kept_names() {
    let (fs, root) = card("later-tableless");
    list(&fs);
    let installed = TitleIds::new([fixture::id(3)]);
    let (rows, window) = seen(&fs, &view(), &installed);
    assert!(!rows.has_table() && rows.total() == 0 && window.iter().all(|row| row.game().is_none()));
    assert_eq!(counted(rows.counts()), [0, 0, 0, LISTED.len() + 1]);
    assert_eq!(window.iter().filter(|row| row.is_installed()).count(), 1);
    let by_name = shown(&fs, &View { sort: Sort::by(SortKey::Name), text: "e".into(), ..view() });
    let names: Vec<&str> = by_name.iter().map(Row::name).collect();
    assert!(names.contains(&GONE_NAME) && names.iter().map(|name| folded(name)).is_sorted());
    let refused = add(&Shelf::default(), &fs, fixture::id(1), 9, &installed);
    assert_eq!(refused, Err(Failure::NotInGamesTable.into()));
    place(&root, fixture::table().as_bytes());
    let (rows, window) = seen(&fs, &view(), &installed);
    assert!(!rows.has_table() && window[1].game().is_some(), "read, though not indexed");
}

#[test]
fn a_damaged_table_or_index_still_shows_the_list() {
    let (fs, root, _) = indexed("later-broken", fixture::table().as_bytes());
    list(&fs);
    let (shelf, none) = (Shelf::default(), TitleIds::default());
    let whole = ids(&shown(&fs, &view()));
    let at: Moment = Box::new(|op| (op == Op::Open(GAMES_INDEX_FILE)).then_some(Act::Fail));
    let snag = Snag { inner: fs, state: State::new(Settings::default()), at };
    assert!(browse(&shelf, &snag, &View::default(), &none).is_err());
    let listed = || browse(&shelf, &snag, &view(), &none).unwrap();
    assert!(!listed().has_table());
    assert_eq!(ids(&listed().window(&snag, 0, 100).unwrap()), whole);
    place(&root, b"title\tkind\n");
    assert_eq!(ids(&listed().window(&snag, 0, 100).unwrap()), whole);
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
    let (rows, _) = seen(&fs, &view(), &none);
    assert_eq!((rows.len(), rows.counts().of(Filter::PlayLater)), (ENTRIES_MAX, ENTRIES_MAX));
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
    let (fs, root, catalogue) = indexed("later-bytes", table.as_bytes());
    let full = (0..ENTRIES_MAX).fold(String::new(), |list, at| list + &format!("{}\t{at}\t{name}\n", id(at)));
    std::fs::write(on_card(&root, PLAY_LATER_FILE), full).unwrap();
    let mut marked = play_later::listing(&fs, Some(&catalogue), &TitleIds::default()).unwrap().marked;
    narrow(&view(), &mut marked);
    let texts = |row: &Marked| {
        let game = row.game.as_ref().unwrap();
        [&row.entry.name, &game.name, &game.publisher, &game.product].map(String::capacity).iter().sum::<usize>()
    };
    let bytes = marked.capacity() * size_of::<Marked>() + marked.iter().map(texts).sum::<usize>();
    assert!(marked.len() == ENTRIES_MAX && bytes <= LIST_MAX_BYTES, "{bytes}");
}

/// A connection worker's stack on the console.
const WORKER_STACK_BYTES: usize = 64 << 10;

#[test]
#[expect(clippy::disallowed_methods, reason = "bounded-stack host test")]
fn every_filter_fits_a_workers_stack() {
    let (fs, _, _) = indexed("later-stack", fixture::table().as_bytes());
    let work = move || {
        let (shelf, none) = (Shelf::default(), TitleIds::default());
        let seen = |view: &View| {
            let rows = browse_kept(&shelf, &fs, view, &none, std::time::Instant::now()).unwrap();
            rows.window(&fs, 0, 100).unwrap().len()
        };
        assert!(seen(&View { text: "zorbel fennick".into(), ..View::default() }) > 0);
        for row in 0..30 {
            add(&shelf, &fs, fixture::id(row * 7), 1, &none).unwrap_or_default();
        }
        assert!(seen(&View { sort: Sort::by(SortKey::Publisher), text: "e".into(), ..view() }) > 0);
    };
    std::thread::Builder::new().stack_size(WORKER_STACK_BYTES).spawn(work).unwrap().join().unwrap();
}
