//! What a row is, where its cells tell it together.

use super::*;

/// A row's name, kind, platform and product code.
type Cells = (&'static str, &'static str, &'static str, &'static str);

/// A row of every type, told by the table alone.
const PLAIN: [Cells; 13] = [
    ("Adeltane", "game", "card_download", "CTR-P-AADE"),
    ("Brask Valley", "game", "", "CTR-N-ABVE"),
    ("Corvel", "game", "download", "KTR-N-CCVE"),
    ("Drumlin", "dsiware", "download", "TWL-N-KDRE"),
    ("Eskar", "demo", "download", "CTR-T-AESE"),
    ("Fennow", "demo", "", "KTR-T-CFNE"),
    ("Gorlet", "virtual_console", "game_boy", "CTR-N-RGOE"),
    ("Hushel", "virtual_console", "game_boy_color", "CTR-N-QHUE"),
    ("Ivorn", "virtual_console", "game_boy_advance", "CTR-N-PAVE"),
    ("Jasket", "virtual_console", "nes", "CTR-N-TJAE"),
    ("Kelpin", "virtual_console", "snes", "KTR-N-UKEE"),
    ("Lorrim", "virtual_console", "game_gear", "CTR-N-GLOE"),
    ("Mavrel", "virtual_console", "pc_engine", "CTR-N-PNME"),
];

/// A card's catalogue of `rows`, and the games it shows.
fn shelf(name: &str, rows: &[Cells]) -> (HostFs, PathBuf, Catalogue) {
    let line = |(n, (name, kind, platform, product)): (usize, &Cells)| {
        format!("{:016X}\t{kind}\t\t\t\t\t\t\t{platform}\t{name}\tOwlfeather\t{product}\n", fixture::marked_id(n))
    };
    let lines: String = rows.iter().enumerate().map(line).collect();
    indexed(name, format!("{}\n{lines}", fixture::HEADER).as_bytes())
}

/// The names `query` keeps, checked against its count.
fn kept((fs, _, catalogue): &(HostFs, PathBuf, Catalogue), query: &Query) -> Vec<Game> {
    let marks = Console::default().marks(fs, catalogue);
    let matches = catalogue.query(fs, query, &marks).unwrap();
    assert_eq!(matches.counts().any, matches.len());
    matches.window(fs, &marks, 0, matches.len()).unwrap().into_iter().map(|shown| shown.game).collect()
}

/// What `of` asks the table.
fn asking(of: GameType) -> Query {
    let platforms = of.platform().into_iter().collect();
    Query { kinds: vec![of.kind()], platforms, needs_new_3ds: of.needs_new_3ds(), ..Query::default() }
}

fn names(games: &[Game]) -> Vec<&str> {
    games.iter().map(|game| game.name.as_str()).collect()
}

/// Each row's kind and platform, indexed and raw.
fn told(name: &str, rows: &[Cells]) -> Vec<(Listed, Option<Platform>)> {
    let shelf = shelf(name, rows);
    let ids = TitleIds::new((0..rows.len()).map(fixture::marked_id));
    let games = lookup(&shelf.0, None, &ids).unwrap().unwrap();
    for game in &games {
        let query = Query {
            kinds: vec![game.kind],
            platforms: game.store.platform.into_iter().collect(),
            text: game.name.clone(),
            ..Query::default()
        };
        assert_eq!(kept(&shelf, &query), std::slice::from_ref(game), "the filter tells what the row shows");
    }
    games.iter().map(|game| (game.kind, game.store.platform)).collect()
}

#[test]
fn a_game_of_an_older_system_is_virtual_console_whatever_its_kind() {
    let rows = [
        ("Nerrith", "game", "nes", "CTR-N-TNEZ"),
        ("Ombrel", "game", "game_boy", "CTR-N-ROMZ"),
        ("Pruvost", "game", "game_boy_color", ""),
        ("Quennet", "demo", "game_gear", "CTR-N-GQUE"),
    ];
    let systems = [Platform::Nes, Platform::GameBoy, Platform::GameBoyColor, Platform::GameGear];
    assert_eq!(told("types-older", &rows), systems.map(|system| (Listed::VirtualConsole, Some(system))));
}

#[test]
fn the_product_code_tells_a_virtual_console_games_system_where_no_cell_does() {
    let rows = [
        ("Rasmere", "virtual_console", "", "CTR-N-TRAJ"),
        ("Sorrel", "virtual_console", "", "CTR-P-RSOA"),
        ("Tamsin", "virtual_console", "", "CTR-N-QTAD"),
        ("Ulverst", "virtual_console", "", "CTR-N-PAUE"),
        ("Vandrel", "virtual_console", "", "KTR-N-UVAE"),
        ("Wexcombe", "virtual_console", "", "CTR-N-GWEE"),
    ];
    let systems = [
        Platform::Nes,
        Platform::GameBoy,
        Platform::GameBoyColor,
        Platform::GameBoyAdvance,
        Platform::SuperNes,
        Platform::GameGear,
    ];
    assert_eq!(told("types-codes", &rows), systems.map(|system| (Listed::VirtualConsole, Some(system))));
}

#[test]
fn what_no_cell_tells_stays_as_the_table_says() {
    let rows = [
        ("Yarrel", "virtual_console", "", "CTR-N-PNYJ"),
        ("Zennor", "virtual_console", "", "CTR-N-XZEE"),
        ("Abbrel", "virtual_console", "", ""),
        ("Bexhol", "virtual_console", "nes", "CTR-N-RBEE"),
        ("Cawdry", "game", "", "CTR-N-RCAE"),
        ("Dewsall", "game", "download", "CTR-N-TDEE"),
    ];
    let unknown = (Listed::VirtualConsole, None);
    let wanted = [
        unknown,
        unknown,
        unknown,
        (Listed::VirtualConsole, Some(Platform::Nes)),
        (Listed::Game, None),
        (Listed::Game, Some(Platform::Download)),
    ];
    assert_eq!(told("types-untold", &rows), wanted);
}

#[test]
fn games_that_need_a_new_3ds_are_kept_alone_or_left_out() {
    let shelf = shelf("types-new", &PLAIN);
    let games = |needs_new_3ds| kept(&shelf, &Query { kinds: vec![Listed::Game], needs_new_3ds, ..Query::default() });
    assert_eq!(names(&games(Some(true))), ["Corvel"]);
    assert_eq!(names(&games(Some(false))), ["Adeltane", "Brask Valley"]);
    assert_eq!(names(&games(None)), ["Adeltane", "Brask Valley", "Corvel"]);
    assert_eq!(games(Some(true))[0].store.platform, Some(Platform::Download), "how it was sold stays told");
    assert_eq!(names(&kept(&shelf, &Query { needs_new_3ds: Some(true), ..Query::default() })), ["Corvel"]);
    let demo_new = Query { kinds: vec![Listed::Demo], needs_new_3ds: Some(true), ..Query::default() };
    assert!(kept(&shelf, &demo_new).is_empty());
    assert_eq!(kept(&shelf, &Query { needs_new_3ds: Some(false), ..Query::default() }).len(), PLAIN.len() - 1);
}

#[test]
fn each_type_finds_its_own_games_and_together_they_find_all() {
    let shelf = shelf("types-all", &PLAIN);
    let every = kept(&shelf, &Query::default());
    let mut found = Vec::new();
    for of in GameType::ALL {
        let games = kept(&shelf, &asking(of));
        assert_eq!(games, every.iter().filter(|game| of.has(game)).cloned().collect::<Vec<_>>(), "{of:?}");
        assert!(!games.is_empty(), "{of:?}");
        // Sub-filters are counted under their kind.
        if matches!(of, GameType::Kind(_)) {
            found.extend(games.into_iter().map(|game| game.name));
        }
    }
    found.sort_unstable();
    assert_eq!(found, names(&every));
    assert_eq!(names(&kept(&shelf, &asking(GameType::Kind(Listed::Game)))), ["Adeltane", "Brask Valley", "Corvel"]);
    let systems = GameType::ALL.into_iter().filter(|of| of.platform().is_some());
    let of_systems: usize = systems.map(|of| kept(&shelf, &asking(of)).len()).sum();
    assert_eq!(of_systems, kept(&shelf, &asking(GameType::Kind(Listed::VirtualConsole))).len());
}

#[test]
fn a_types_word_reads_back_and_the_older_words_keep_their_meaning() {
    for of in GameType::ALL {
        assert_eq!(GameType::of_key(of.key()), Some(of));
    }
    for kind in crate::store::games::KINDS {
        assert_eq!(GameType::of_key(kind.key()), Some(GameType::Kind(kind)));
    }
    assert_eq!(["", "addon", "card_download", "theme"].map(GameType::of_key), [None; 4]);
}

#[test]
fn an_index_of_facts_told_otherwise_is_made_again() {
    let (fs, root, catalogue) = shelf("types-mark", &PLAIN);
    let path = on_card(&root, GAMES_INDEX_FILE);
    let made = std::fs::read(&path).unwrap();
    let summed = |mut bytes: Vec<u8>| {
        bytes.truncate(bytes.len() - index::SUM_BYTES);
        let sum = crc32fast::hash(&bytes).to_le_bytes();
        [bytes, sum.to_vec()].concat()
    };
    let mark_at = index::HEAD_BYTES - 1;
    assert_eq!(&made[..4], b"KGG5");
    assert_eq!(summed(made.clone()), made);
    let mut other = made.clone();
    other[mark_at] ^= 1;
    let mut kgg4 = made.clone();
    kgg4[..4].copy_from_slice(b"KGG4");
    // A KGG4 index lacked the trailing facts mark byte.
    let mut prior = kgg4.clone();
    prior.remove(mark_at);
    for older in [other, kgg4, prior] {
        std::fs::write(&path, summed(older)).unwrap();
        assert_eq!([find(&fs).unwrap(), glance(&fs).unwrap()], [Found::Unindexed; 2]);
        assert!(!catalogue.is_fresh(&fs).unwrap());
    }
    assert_eq!(build(&fs).unwrap(), catalogue);
    assert_eq!(std::fs::read(path).unwrap(), made);
}
