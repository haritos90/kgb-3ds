use std::path::{Path, PathBuf};

use lang::search::plain;

use super::*;
use crate::catalog::{Genre, Listed, Platform};
use crate::host::HostFs;
use crate::storage::{GAMES_FILE, GAMES_INDEX_FILE};

mod broken;
pub(crate) mod fixture;
mod lists;
mod loaded;
mod lookups;
mod memory;
mod narrowing;
mod regions;
mod types;

/// An empty card with the app's folder.
pub(crate) fn card(name: &str) -> (HostFs, PathBuf) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/games-unit").join(name);
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(on_card(&root, crate::card::dirs::APP)).unwrap();
    (HostFs::new(&root).unwrap(), root)
}

pub(crate) fn on_card(root: &Path, path: &str) -> PathBuf {
    root.join(path.trim_start_matches('/'))
}

pub(crate) fn place(root: &Path, table: &[u8]) {
    std::fs::write(on_card(root, GAMES_FILE), table).unwrap();
}

/// A card holding `table`, indexed.
pub(crate) fn indexed(name: &str, table: &[u8]) -> (HostFs, PathBuf, Catalogue) {
    let (fs, root) = card(name);
    place(&root, table);
    let catalogue = build(&fs).unwrap();
    (fs, root, catalogue)
}

/// What the tests' console has: installed and listed titles.
#[derive(Default)]
struct Console {
    installed: TitleIds,
    listed: TitleIds,
}

impl Console {
    fn of(installed: impl Fn(usize) -> bool, listed: impl Fn(usize) -> bool) -> Console {
        let ids = |keeps: &dyn Fn(usize) -> bool| {
            TitleIds::new((0..fixture::ROWS).filter(|row| keeps(*row)).map(fixture::id))
        };
        Console { installed: ids(&installed), listed: ids(&listed) }
    }

    /// Some of each, a few of them both.
    fn some() -> Console {
        Console::of(|row| row % 7 == 3, |row| row % 5 == 1)
    }

    fn marks(&self, fs: &HostFs, catalogue: &Catalogue) -> RowMarks {
        catalogue.marks(fs, &self.installed, &self.listed).unwrap()
    }
}

/// A fixture row as the tests expect it read.
struct Expected {
    row: usize,
    id: u64,
    kind: Listed,
    platform: Option<Platform>,
    genres: Vec<Genre>,
    name: String,
    publisher: String,
    released: Option<u16>,
    region: Option<&'static str>,
}

fn expected_rows() -> Vec<Expected> {
    let cells =
        |row: usize| fixture::line(row).trim_end_matches('\n').split('\t').map(String::from).collect::<Vec<_>>();
    (0..fixture::ROWS)
        .map(|row| {
            let cells = cells(row);
            Expected {
                row,
                id: fixture::id(row),
                kind: Listed::of_key(fixture::kind(row)).unwrap(),
                platform: Platform::of_key(&cells[8]),
                genres: cells[5].split('|').filter_map(Genre::of_key).collect(),
                name: fixture::name(row),
                publisher: fixture::publisher(row).to_string(),
                released: fixture::released(row),
                region: fixture::region(row),
            }
        })
        .collect()
}

fn fold(text: &str) -> String {
    plain(text).collect()
}

/// The IDs `query` should find, in order, worked out plainly.
fn expected(query: &Query, console: &Console) -> (Vec<u64>, Counts) {
    let rows = expected_rows();
    let words: Vec<String> = query.text.split_whitespace().map(fold).collect();
    let keeps = |row: &&Expected| {
        (query.kinds.is_empty() || query.kinds.contains(&row.kind))
            && (query.platforms.is_empty() || row.platform.is_some_and(|platform| query.platforms.contains(&platform)))
            && query.genre.is_none_or(|genre| row.genres.contains(&genre))
            && (query.regions.is_empty() || row.region.is_some_and(|region| query.regions.contains(&region)))
            && words.iter().all(|word| fold(&row.name).contains(word) || fold(&row.publisher).contains(word))
    };
    let mut kept: Vec<&Expected> = rows.iter().filter(keeps).collect();
    if query.is_one_per_game {
        let standing = |row: &Expected| {
            let has_first = query.region_first.is_some() && row.region == query.region_first;
            let region = match row.region {
                _ if has_first => 0,
                Some("USA") => 1,
                Some("EUR") => 2,
                Some("JPN") => 3,
                _ => 4,
            };
            (!console.installed.contains(row.id), !console.listed.contains(row.id), region, row.row)
        };
        let game = |row: &Expected| if row.kind == Listed::Addon { (1, row.row) } else { (0, row.row / 3) };
        let best = |row: &&Expected| {
            kept.iter().filter(|other| game(other) == game(row)).all(|other| standing(row) <= standing(other))
        };
        kept = kept.iter().copied().filter(best).collect();
    }
    let any = kept.len();
    let installed = kept.iter().filter(|row| console.installed.contains(row.id)).count();
    match query.presence {
        Presence::Any => {}
        Presence::Installed => kept.retain(|row| console.installed.contains(row.id)),
        Presence::NotInstalled => kept.retain(|row| !console.installed.contains(row.id)),
    }
    (in_order(&rows, kept, query.sort), Counts { any, installed, not_installed: any - installed })
}

/// The IDs of `kept` as `sort` orders them.
fn in_order(rows: &[Expected], mut kept: Vec<&Expected>, sort: Sort) -> Vec<u64> {
    let mut by_name: Vec<&Expected> = rows.iter().collect();
    by_name.sort_by_key(|row| (row.name.is_empty(), fold(&row.name), row.row));
    let rank = |row: &Expected| by_name.iter().position(|ranked| ranked.row == row.row).unwrap();
    let has_value = |row: &Expected| match sort.key {
        SortKey::Name => !row.name.is_empty(),
        SortKey::Publisher => !row.publisher.is_empty(),
        SortKey::Released => row.released.is_some(),
    };
    kept.sort_by_key(|row| {
        let value = match sort.key {
            SortKey::Name => String::new(),
            SortKey::Publisher => fold(&row.publisher),
            SortKey::Released => format!("{:05}", row.released.unwrap_or(0)),
        };
        (!has_value(row), value, rank(row))
    });
    let split = kept.iter().filter(|row| has_value(row)).count();
    if sort.is_descending {
        kept[..split].reverse();
    }
    kept.iter().map(|row| row.id).collect()
}

/// Every row `query` finds, checked against the plain answer.
fn found(fs: &HostFs, catalogue: &Catalogue, query: &Query, console: &Console) -> Vec<Shown> {
    let marks = console.marks(fs, catalogue);
    let matches = catalogue.query(fs, query, &marks).unwrap();
    let shown = matches.window(fs, &marks, 0, matches.len()).unwrap();
    let ids: Vec<u64> = shown.iter().map(|shown| shown.game.id).collect();
    assert_eq!((ids, matches.counts()), expected(query, console), "{query:?}");
    assert_eq!(matches.len(), matches.counts().of(query.presence));
    shown
}

/// The names a search for `text` finds.
fn searched(fs: &HostFs, catalogue: &Catalogue, text: &str) -> Vec<String> {
    let query = Query { text: text.into(), ..Query::default() };
    found(fs, catalogue, &query, &Console::default()).into_iter().map(|shown| shown.game.name).collect()
}

#[test]
fn every_filter_alone_and_together_finds_what_it_should() {
    let (fs, _, catalogue) = indexed("filters", fixture::table().as_bytes());
    assert_eq!((catalogue.rows(), catalogue.skipped()), (fixture::ROWS, 0));
    let queries = [
        Query { kinds: vec![Listed::DsiWare], ..Query::default() },
        Query { kinds: vec![Listed::Demo, Listed::VirtualConsole], ..Query::default() },
        Query { platforms: vec![Platform::Card, Platform::CardAndDownload], ..Query::default() },
        Query { genre: Some(Genre::Puzzle), ..Query::default() },
        Query { presence: Presence::Installed, ..Query::default() },
        Query { presence: Presence::NotInstalled, ..Query::default() },
        Query { text: "zorbel".into(), ..Query::default() },
        Query {
            kinds: vec![Listed::Game],
            platforms: vec![Platform::Download],
            genre: Some(Genre::RolePlaying),
            presence: Presence::NotInstalled,
            text: "  E ".into(),
            sort: Sort { key: SortKey::Released, is_descending: true },
            ..Query::default()
        },
        Query { kinds: vec![Listed::Game, Listed::Addon], text: "works".into(), ..Query::default() },
    ];
    for query in &queries {
        let count = found(&fs, &catalogue, query, &Console::some()).len();
        assert!((1..fixture::ROWS).contains(&count), "{query:?} finds {count}");
    }
    assert_eq!(found(&fs, &catalogue, &Query::default(), &Console::some()).len(), fixture::ROWS);
}

#[test]
fn counts_follow_the_other_filters_and_the_search() {
    let (fs, _, catalogue) = indexed("counts", fixture::table().as_bytes());
    let marks = Console::some().marks(&fs, &catalogue);
    let base = Query { kinds: vec![Listed::Game], text: "quintaro".into(), ..Query::default() };
    let presences = [Presence::Any, Presence::Installed, Presence::NotInstalled];
    let answers = presences.map(|presence| {
        let query = Query { presence, ..base.clone() };
        catalogue.query(&fs, &query, &marks).unwrap()
    });
    let counts = answers[0].counts();
    assert!(answers.iter().all(|matches| matches.counts() == counts), "the shown filter changes no count");
    assert_eq!(presences.map(|presence| counts.of(presence)), answers.each_ref().map(Matches::len));
    assert!(counts.installed > 0 && counts.not_installed > 0 && counts.any < fixture::ROWS);
    assert_eq!(counts.any, counts.installed + counts.not_installed);
}

#[test]
fn each_sort_runs_both_ways_with_rows_lacking_values_last() {
    let (fs, _, catalogue) = indexed("sorts", fixture::table().as_bytes());
    let sorted = |key, is_descending| {
        let query = Query { sort: Sort { key, is_descending }, ..Query::default() };
        found(&fs, &catalogue, &query, &Console::default())
    };
    for key in SortKey::ALL {
        let [rising, falling] = [false, true].map(|is_descending| sorted(key, is_descending));
        assert_ne!(rising, falling, "{key:?}");
    }
    let days = |is_descending| -> Vec<Option<u64>> {
        sorted(SortKey::Released, is_descending).iter().map(|shown| shown.game.released).collect()
    };
    let (rising, falling) = (days(false), days(true));
    assert!(rising.windows(2).all(|pair| pair[1].is_none() || pair[0] <= pair[1]));
    assert!(rising[0] < falling[0] && rising.last() == Some(&None) && falling.last() == Some(&None));
}

#[test]
fn names_go_by_their_first_letter_or_digit() {
    let (fs, _, catalogue) = indexed("marked", fixture::marked_table().as_bytes());
    let marks = Console::default().marks(&fs, &catalogue);
    let sorted = |key, is_descending| {
        let matches =
            catalogue.query(&fs, &Query { sort: Sort { key, is_descending }, ..Query::default() }, &marks).unwrap();
        matches.window(&fs, &marks, 0, matches.len()).unwrap()
    };
    let names = |shown: &[Shown]| shown.iter().map(|shown| shown.game.name.clone()).collect::<Vec<_>>();
    // No row has a publisher or day: names decide.
    for key in SortKey::ALL {
        let rising = sorted(key, false);
        assert_eq!(names(&rising), fixture::MARKED, "{key:?}");
        let twins: Vec<u64> =
            rising.iter().filter(|shown| shown.game.name == "Zorbel").map(|shown| shown.game.id).collect();
        assert_eq!(twins, [2, 3].map(fixture::marked_id), "alike in name, by row");
    }
    let falling: Vec<&str> = fixture::MARKED.into_iter().rev().collect();
    assert_eq!(names(&sorted(SortKey::Name, true)), falling);
}

#[test]
fn search_ignores_case_accents_and_widths_in_every_script() {
    let (fs, _, catalogue) = indexed("search", fixture::table().as_bytes());
    let search = |text: &str| searched(&fs, &catalogue, text);
    let finds = [
        ("STRASSVINK", "Straßvink"),
        ("лесной", "ЛЕСНОЙ ДОМ"),
        ("ΣΟΦΊΑ", "Σοφία"),
        ("ecrelune", "Écrelune"),
        ("brumolt", "Brûmolt"),
        ("ｎａｖａｒｅｌ", "Ñavarel"),
        ("かけら", "ほしのかけら"),
        ("정원", "별빛 정원"),
    ];
    for (text, start) in finds {
        let names = search(text);
        assert!(!names.is_empty() && names.iter().all(|name| name.starts_with(start)), "{text}: {names:?}");
    }
    assert_eq!(search("ZORBEL"), search("zorbel"));
    assert_eq!(search("ÉCRELUNE"), search("ecrelune"));
    assert!(!search("ミズキ堂").is_empty(), "publishers are searched too");
    assert!(search("no such game anywhere").is_empty());
    assert_eq!(search("   ").len(), fixture::ROWS);
}

#[test]
fn two_words_are_found_in_either_order_and_across_fields() {
    let (fs, _, catalogue) = indexed("words", fixture::table().as_bytes());
    let search = |text: &str| searched(&fs, &catalogue, text);
    let both = search("mivvik skerra");
    assert!(!both.is_empty() && both == search("SKERRA  mivvik"));
    assert!(both.iter().all(|name| fold(name) == "mivvik skerra"));
    let across = search("works fennick");
    assert!(!across.is_empty() && across == search("fennick works") && across.len() < search("fennick").len());
    assert!(search("fennick brindleworks").is_empty());
}

#[test]
fn windows_cover_the_start_the_end_and_past_it() {
    let (fs, _, catalogue) = indexed("windows", fixture::table().as_bytes());
    let marks = Console::some().marks(&fs, &catalogue);
    let query = Query { kinds: vec![Listed::Game], ..Query::default() };
    let matches = catalogue.query(&fs, &query, &marks).unwrap();
    let (all, _) = expected(&query, &Console::some());
    let ids = |first, count| -> Vec<u64> {
        matches.window(&fs, &marks, first, count).unwrap().iter().map(|shown| shown.game.id).collect()
    };
    assert_eq!(ids(0, 10), all[..10]);
    assert_eq!(ids(matches.len() - 3, 10), all[all.len() - 3..]);
    assert_eq!(ids(17, 5), all[17..22]);
    assert!(ids(matches.len(), 10).is_empty() && ids(matches.len() + 5, 10).is_empty() && ids(3, 0).is_empty());
    let empty = catalogue.query(&fs, &Query { text: "nothing like it".into(), ..query }, &marks).unwrap();
    assert!(empty.is_empty() && empty.window(&fs, &marks, 0, 10).unwrap().is_empty());
}

#[test]
fn a_window_carries_each_rows_facts_and_marks() {
    let (fs, _, catalogue) = indexed("facts", fixture::table().as_bytes());
    let console = Console::some();
    let shown = found(&fs, &catalogue, &Query::default(), &console);
    let game = |row: usize| &shown.iter().find(|shown| shown.game.id == fixture::id(row)).unwrap().game;
    let first = game(0);
    assert_eq!(
        (first.kind, first.name.as_str(), first.publisher.as_str(), first.product.as_str()),
        (Listed::Game, "ほしのかけら 0", "Brindle Works", "CTR-P-AAAJ")
    );
    assert_eq!(first.known, Known { update: Some(1 << 10 | 2 << 4), dlc: Some(1 << 4) });
    assert_eq!((first.released, first.year()), (Some(15000 * time::DAY_SECONDS), Some(2011)));
    assert_eq!(first.store.platform, Some(Platform::CardAndDownload));
    assert_eq!(first.store.genres().collect::<Vec<_>>(), [Genre::Action]);
    assert_eq!(first.store.languages().collect::<Vec<_>>(), ["EN", "JA"]);
    assert!(game(4).released.is_none() && game(4).year().is_none());
    assert!(shown.iter().all(|shown| shown.is_installed == console.installed.contains(shown.game.id)));
    assert!(shown.iter().all(|shown| shown.is_listed == console.listed.contains(shown.game.id)));
    let both = shown.iter().filter(|shown| shown.is_installed && shown.is_listed).count();
    assert!(both > 0 && shown.iter().any(|shown| !shown.is_installed && !shown.is_listed));
}
