//! Damaged tables and stale or damaged indexes.

use std::fmt::Write as _;
use std::io;

use sha2::Digest as _;

use super::*;
use crate::failure::Failure;

fn failure(error: &io::Error) -> Option<Failure> {
    Failure::carried(error)
}

/// Every row, by name, with nothing installed.
fn all(fs: &HostFs, catalogue: &Catalogue) -> Vec<Game> {
    let marks = Console::default().marks(fs, catalogue);
    let matches = catalogue.query(fs, &Query::default(), &marks).unwrap();
    matches.window(fs, &marks, 0, matches.len()).unwrap().into_iter().map(|shown| shown.game).collect()
}

fn stale(error: &io::Error) -> bool {
    failure(error) == Some(Failure::FileChanged)
}

#[test]
fn bad_rows_are_skipped_and_counted() {
    let good = |row: usize| fixture::line(row);
    let mut table = format!("{}\r\n", fixture::HEADER);
    table += &good(0).replace('\n', "\r\n");
    table += "0004000000AAAA00\tgame\t\t\t\t\t\t\tcard\tShort Row\n";
    table += &good(1);
    table += &good(2).replace("\tgame\t", "\tboardgame\t");
    table += &good(3).replacen("00040000", "0004000G", 1);
    table += "\n";
    writeln!(table, "0004000000BBBB00\tgame\t\t\t\t\t\t\t\t{}\tPadded", "W".repeat(LINE_MAX_BYTES)).unwrap();
    table.push_str(&good(6));
    let mut bytes = table.into_bytes();
    let invalid = bytes.len();
    bytes.extend(good(7).as_bytes());
    bytes[invalid + 40] = 0xFF;
    bytes.extend(good(8).trim_end().as_bytes());
    let (fs, _, catalogue) = indexed("skipped", &bytes);
    assert_eq!((catalogue.rows(), catalogue.skipped()), (3, 6));
    let mut found: Vec<u64> = all(&fs, &catalogue).iter().map(|game| game.id).collect();
    found.sort_unstable();
    assert_eq!(found, [fixture::id(0), fixture::id(1), fixture::id(6)]);
}

#[test]
fn letters_that_show_nothing_reach_no_name_and_a_nameless_row_is_skipped() {
    let row = |n: usize, name: &str, publisher: &str| {
        format!("{:016X}\tgame\t\t\t\t\t\t\t\t{name}\t{publisher}\n", fixture::id(n))
    };
    let rows = [
        row(0, " Zor\u{202e}bel\u{200b}", "\u{200f}Brindle\u{3000}Works "),
        row(1, "\u{202e}\u{200b} ", "Brindle Works"),
        row(2, "", "Owlfeather"),
        row(3, "ヨル\u{2066}ノミチ", "\u{feff}"),
    ];
    let (fs, _, catalogue) = indexed("hidden", format!("{}\n{}", fixture::PLAIN_HEADER, rows.concat()).as_bytes());
    assert_eq!((catalogue.rows(), catalogue.skipped()), (2, 2));
    let texts = |games: Vec<Game>| games.into_iter().map(|game| (game.name, game.publisher)).collect::<Vec<_>>();
    let expected = [("Zorbel", "Brindle\u{3000}Works"), ("ヨルノミチ", "")].map(|(name, by)| (name.into(), by.into()));
    assert_eq!(texts(all(&fs, &catalogue)), expected);
    let ids = TitleIds::new((0..4).map(fixture::id));
    for catalogue in [Some(&catalogue), None] {
        assert_eq!(texts(lookup(&fs, catalogue, &ids).unwrap().unwrap()), expected);
    }
    let search = Query { text: "zorbel".into(), ..Query::default() };
    let marks = Console::default().marks(&fs, &catalogue);
    assert_eq!(catalogue.query(&fs, &search, &marks).unwrap().len(), 1);
}

#[test]
fn columns_are_found_by_name_whatever_their_order() {
    let row = "Lindqvarn Hollow\t0004000000ABCD00\tExtra\tgame\t1.0.0\t\t15500\tpuzzle\t\ten\tcard\tFarrow Ink\n";
    let header = "name\ttitle\tnotes\tkind\tupdate\tdlc\treleased\tgenres\tfeatures\tlanguages\tplatform\tpublisher\n";
    let (fs, _, catalogue) = indexed("columns", format!("\u{FEFF}{header}{row}").as_bytes());
    let games = all(&fs, &catalogue);
    assert_eq!(games.len(), 1);
    let game = &games[0];
    assert_eq!(
        (game.id, game.name.as_str(), game.publisher.as_str()),
        (0x0004_0000_00AB_CD00, "Lindqvarn Hollow", "Farrow Ink")
    );
    assert_eq!(game.store.genres().collect::<Vec<_>>(), [Genre::Puzzle]);
}

#[test]
fn a_table_without_its_columns_or_header_cannot_be_read() {
    for table in ["", "title\tkind\tname\n0004000000ABCD00\tgame\tKelvashi\n", "\u{0}\u{1}\n"] {
        let (fs, root) = card("unreadable");
        place(&root, table.as_bytes());
        assert_eq!(find(&fs).unwrap(), Found::Unindexed);
        assert_eq!(failure(&build(&fs).unwrap_err()), Some(Failure::InvalidData), "{table:?}");
        assert_eq!(
            lookup(&fs, None, &TitleIds::new([0x0004_0000_00AB_CD00])).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }
    let (fs, _, catalogue) = indexed("header-only", format!("{}\n", fixture::HEADER).as_bytes());
    assert_eq!(catalogue.rows(), 0);
    let marks = Console::default().marks(&fs, &catalogue);
    let search = Query { text: "a".into(), is_one_per_game: true, ..Query::default() };
    assert!(catalogue.query(&fs, &search, &marks).unwrap().is_empty());
}

#[test]
fn rows_past_the_limit_are_skipped_and_a_huge_table_is_refused() {
    let row = |n: usize| format!("{:016X}\tgame\t\t\t\t\t\t\t\tHush {}\t\n", 0x0004_0000_0000_0000 + n, n % 10);
    let table = format!("{}\n{}", fixture::PLAIN_HEADER, (0..=ROWS_MAX).map(row).collect::<String>());
    let (fs, root, catalogue) = indexed("many", table.as_bytes());
    assert_eq!((catalogue.rows(), catalogue.skipped()), (ROWS_MAX, 1));
    let marks = Console::default().marks(&fs, &catalogue);
    let matches = catalogue.query(&fs, &Query { text: "hush".into(), ..Query::default() }, &marks).unwrap();
    assert_eq!(matches.len(), ROWS_MAX);
    assert_eq!(matches.window(&fs, &marks, ROWS_MAX - 1, 5).unwrap().len(), 1);
    place(&root, &table.into_bytes().repeat(2));
    assert_eq!(failure(&build(&fs).unwrap_err()), Some(Failure::TooLarge));
    assert_eq!(find(&fs).unwrap(), Found::Unindexed);
}

#[test]
fn no_table_is_a_state_and_a_fresh_index_is_found() {
    let (fs, root) = card("find");
    assert_eq!(find(&fs).unwrap(), Found::NoTable);
    assert_eq!(build(&fs).unwrap_err().kind(), io::ErrorKind::NotFound);
    std::fs::create_dir(on_card(&root, GAMES_FILE)).unwrap();
    assert_eq!(find(&fs).unwrap(), Found::NoTable);
    std::fs::remove_dir(on_card(&root, GAMES_FILE)).unwrap();
    place(&root, fixture::table().as_bytes());
    assert_eq!(find(&fs).unwrap(), Found::Unindexed);
    let built = build(&fs).unwrap();
    assert_eq!(find(&fs).unwrap(), Found::Ready(built));
    let size = std::fs::metadata(on_card(&root, GAMES_INDEX_FILE)).unwrap().len() as usize;
    let texts = (0..fixture::ROWS).map(|n| fold(&fixture::name(n)).len() + fold(fixture::publisher(n)).len() + 2);
    let rows = fixture::ROWS * index::INDEX_ROW_BYTES;
    assert_eq!(size, index::HEAD_BYTES + rows + texts.sum::<usize>() + index::SUM_BYTES);
    assert_eq!(built.sha256()[..], sha2::Sha256::digest(fixture::table())[..]);
    assert!(!on_card(&root, &crate::card::part_path(GAMES_INDEX_FILE)).exists());
}

#[test]
fn an_index_of_more_rows_than_are_counted_reads_as_none() {
    const ROWS_AT: usize = 4 + 8 + 8 + 32;
    let (fs, root, catalogue) = indexed("rows-over", fixture::table().as_bytes());
    let path = on_card(&root, GAMES_INDEX_FILE);
    let made = std::fs::read(&path).unwrap();
    for (rows, is_read) in [(ROWS_MAX, true), (ROWS_MAX + 1, false)] {
        let mut bytes = made.clone();
        bytes[ROWS_AT..ROWS_AT + 4].copy_from_slice(&u32::try_from(rows).unwrap().to_le_bytes());
        bytes.resize(made.len() + (rows - fixture::ROWS) * index::INDEX_ROW_BYTES, 0);
        std::fs::write(&path, bytes).unwrap();
        assert_eq!(matches!(glance(&fs).unwrap(), Found::Ready(_)), is_read, "{rows} rows");
        assert!(!catalogue.is_fresh(&fs).unwrap());
    }
}

#[test]
fn an_index_in_an_older_order_is_made_again() {
    let (fs, root, catalogue) = indexed("older", fixture::table().as_bytes());
    let path = on_card(&root, GAMES_INDEX_FILE);
    let made = std::fs::read(&path).unwrap();
    let mut older = made.clone();
    older[..4].copy_from_slice(b"KGG2");
    let sum_at = older.len() - index::SUM_BYTES;
    let sum = crc32fast::hash(&older[..sum_at]);
    older[sum_at..].copy_from_slice(&sum.to_le_bytes());
    std::fs::write(&path, older).unwrap();
    assert_eq!([find(&fs).unwrap(), glance(&fs).unwrap()], [Found::Unindexed; 2]);
    assert!(!catalogue.is_fresh(&fs).unwrap());
    build(&fs).unwrap();
    assert_eq!((find(&fs).unwrap(), std::fs::read(path).unwrap()), (Found::Ready(catalogue), made));
}

#[test]
fn a_changed_table_stales_the_index_and_its_readers() {
    let (fs, root, catalogue) = indexed("changed", fixture::table().as_bytes());
    let marks = Console::some().marks(&fs, &catalogue);
    let matches = catalogue.query(&fs, &Query::default(), &marks).unwrap();
    let grown = fixture::table() + &fixture::line(400);
    place(&root, grown.as_bytes());
    assert_eq!(find(&fs).unwrap(), Found::Unindexed);
    assert!(stale(&catalogue.query(&fs, &Query::default(), &marks).unwrap_err()));
    assert!(stale(&catalogue.marks(&fs, &TitleIds::default(), &TitleIds::default()).unwrap_err()));
    assert!(stale(&matches.window(&fs, &marks, 0, 5).unwrap_err()));
    let newer = build(&fs).unwrap();
    assert_eq!(newer.rows(), fixture::ROWS + 1);
    assert!(!catalogue.is_fresh(&fs).unwrap() && newer.is_fresh(&fs).unwrap());
    assert!(stale(&newer.query(&fs, &Query::default(), &marks).unwrap_err()), "marks of the older table");
    assert!(stale(&catalogue.query(&fs, &Query::default(), &marks).unwrap_err()), "an index of the newer table");
    std::fs::remove_file(on_card(&root, GAMES_FILE)).unwrap();
    assert_eq!(find(&fs).unwrap(), Found::NoTable);
    assert!(!newer.is_fresh(&fs).unwrap());
}

#[test]
fn an_index_gone_under_its_readers_reads_as_changed() {
    let (fs, root, catalogue) = indexed("gone", fixture::table().as_bytes());
    let marks = Console::some().marks(&fs, &catalogue);
    let matches = catalogue.query(&fs, &Query::default(), &marks).unwrap();
    let mut reading = matches.read(&fs, &marks, 0, 3).unwrap();
    assert_eq!(reading.size_hint(), (3, Some(3)));
    std::fs::remove_file(on_card(&root, GAMES_INDEX_FILE)).unwrap();
    assert!(!catalogue.is_fresh(&fs).unwrap());
    assert!(stale(&matches.window(&fs, &marks, 0, 5).unwrap_err()));
    assert!(reading.all(|shown| shown.is_ok()), "open files read on");
    assert_eq!(find(&fs).unwrap(), Found::Unindexed);
}

#[test]
fn a_damaged_cut_or_foreign_index_counts_as_missing() {
    let (fs, root, _) = indexed("damaged", fixture::table().as_bytes());
    let path = on_card(&root, GAMES_INDEX_FILE);
    let whole = std::fs::read(&path).unwrap();
    let flipped = |at: usize| {
        let mut bytes = whole.clone();
        bytes[at] ^= 1;
        bytes
    };
    let cut = |length: usize| whole[..length].to_vec();
    let damaged = [flipped(index::HEAD_BYTES + 100), flipped(whole.len() - 100), flipped(whole.len() - 1)];
    let shorter = [cut(whole.len() - 1), cut(index::HEAD_BYTES), cut(10), Vec::new()];
    // Another layout, and a file of another kind.
    let foreign = [flipped(3), vec![b'x'; whole.len()], [whole.clone(), vec![0]].concat()];
    for broken in damaged.into_iter().chain(shorter).chain(foreign) {
        std::fs::write(&path, broken).unwrap();
        assert_eq!(find(&fs).unwrap(), Found::Unindexed);
    }
    std::fs::write(&path, &whole).unwrap();
    assert!(matches!(find(&fs).unwrap(), Found::Ready(_)));
}

#[test]
fn an_index_of_another_table_as_large_and_as_old_is_refused() {
    let (fs, root, catalogue) = indexed("foreign", fixture::table().as_bytes());
    let marks = Console::default().marks(&fs, &catalogue);
    let table = on_card(&root, GAMES_FILE);
    let time = std::fs::metadata(&table).unwrap().modified().unwrap();
    place(&root, fixture::table().replace("Zorbel", "Torbel").as_bytes());
    std::fs::File::options().write(true).open(&table).unwrap().set_modified(time).unwrap();
    let other = build(&fs).unwrap();
    assert!(other.rows() == catalogue.rows() && other != catalogue);
    assert!(stale(&catalogue.query(&fs, &Query::default(), &marks).unwrap_err()));
}
