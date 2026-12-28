//! The memory bounds, from the sizes the parts hold.

use super::*;
use crate::games::making::Gathered;
use crate::games::query::Scratch;

/// What an open catalogue may hold: its head alone.
const CATALOGUE_MAX_BYTES: usize = 128;

#[test]
fn a_query_works_within_its_stated_bytes() {
    let (fs, _, catalogue) = indexed("memory", fixture::table().as_bytes());
    assert!(size_of::<Catalogue>() <= CATALOGUE_MAX_BYTES, "{}", size_of::<Catalogue>());
    let marks = Console::some().marks(&fs, &catalogue);
    let long_text = "ΐŉ".repeat(lang::search::SEARCH_CHARS);
    let queries = [
        Query::default(),
        Query { presence: Presence::Installed, is_one_per_game: true, ..Query::default() },
        Query { text: "zorbel".into(), ..Query::default() },
        Query { text: long_text, sort: Sort { key: SortKey::Publisher, is_descending: true }, ..Query::default() },
    ];
    let bound = query_scratch_bytes(catalogue.rows());
    for query in &queries {
        let mut scratch = Scratch::new(catalogue.rows(), &query.text);
        let made = scratch.bytes();
        let matches = catalogue.run(&fs, (query, None), &marks, &mut scratch).unwrap();
        assert!(made <= bound && scratch.bytes() == made, "{made} {} {bound}", scratch.bytes());
        let basis = matches.bytes() - matches.len() * size_of::<u16>();
        assert!(basis <= bound - CHUNK_BYTES, "{basis}");
    }
}

#[test]
fn marks_take_two_bits_a_row() {
    let (fs, _, catalogue) = indexed("memory-marks", fixture::table().as_bytes());
    let marks = Console::of(|_| true, |_| true).marks(&fs, &catalogue);
    assert_eq!(marks.bytes(), RowMarks::bytes_for(fixture::ROWS));
    assert_eq!(RowMarks::bytes_for(fixture::ROWS), 2 * fixture::ROWS.div_ceil(64) * 8);
}

#[test]
fn a_build_gathers_within_its_stated_bytes() {
    let tiny = |n: usize| format!("{:016X}\tgame\t\t\t\t\t\t\t\tA\t\n", 0x0004_0000_0000_0000 + n);
    let shortest = format!("{}\n{}", fixture::PLAIN_HEADER, (0..20_000).map(tiny).collect::<String>());
    let widest =
        format!("{}\n{}", fixture::PLAIN_HEADER, tiny(1).replace('\n', &format!("{}\n", "\u{23A}".repeat(400))));
    for (at, table) in [fixture::table(), shortest, widest].iter().enumerate() {
        let (fs, root) = card(&format!("memory-build-{at}"));
        place(&root, table.as_bytes());
        let mut gathered = Gathered::default();
        let mut file = crate::platform::Fs::open(&fs, GAMES_FILE).unwrap();
        let mut chunk = vec![0; CHUNK_BYTES];
        let tally = scan::rows(file.as_mut(), &mut chunk, |_| {}, |placed| gathered.add(&placed)).unwrap();
        assert!(tally.rows > 0 && tally.skipped == 0);
        let sorted = tally.rows as usize * making::SORTED_ROW_BYTES;
        let (held, bound) = (chunk.len() + gathered.bytes() + sorted, build_scratch_bytes(table.len()));
        assert!(held <= bound, "table {at}: {held} over {bound}");
    }
}

#[test]
fn the_stated_bounds_for_the_largest_table() {
    assert_eq!(query_scratch_bytes(ROWS_MAX), CHUNK_BYTES + 1024 * 8 + 2 * 64 * 4);
    assert!(query_scratch_bytes(ROWS_MAX) < 26 << 10 && RowMarks::bytes_for(ROWS_MAX) == 16 << 10);
    assert_eq!(index::INDEX_ROW_BYTES, 27);
    assert!(build_scratch_bytes(TABLE_MAX_BYTES as usize) < 9 << 20);
}

/// The network and card workers' stack on the console.
const WORKER_STACK_BYTES: usize = 64 << 10;

#[test]
#[expect(clippy::disallowed_methods, reason = "bounded-stack host test")]
fn every_reader_fits_a_workers_stack() {
    let (fs, root) = card("stack");
    place(&root, fixture::table().as_bytes());
    let work = move || {
        let catalogue = build(&fs).unwrap();
        assert_eq!(find(&fs).unwrap(), Found::Ready(catalogue));
        let marks = Console::some().marks(&fs, &catalogue);
        let query = Query { text: "zorbel".into(), is_one_per_game: true, ..Query::default() };
        let matches = catalogue.query(&fs, &query, &marks).unwrap();
        assert!(!matches.window(&fs, &marks, 0, 20).unwrap().is_empty());
        let loaded = std::sync::Arc::new(catalogue.load(&fs).unwrap());
        let in_memory = loaded.query_from(&query, &marks, Some(&matches)).unwrap();
        assert!(in_memory.read_with(&fs, Some(&loaded), &marks, 0, 20).unwrap().next().is_some());
        let ids = TitleIds::new([fixture::id(1), fixture::id(2)]);
        assert_eq!(play_later::listing(&fs, Some(&catalogue), &ids).unwrap().marked.len(), 0);
        for catalogue in [Some(&catalogue), None] {
            assert_eq!(lookup(&fs, catalogue, &ids).unwrap().unwrap().len(), 2);
        }
        assert!(Facts::read(&fs, [fixture::id(1)]).unwrap().of(fixture::id(1)).is_some());
    };
    std::thread::Builder::new().stack_size(WORKER_STACK_BYTES).spawn(work).unwrap().join().unwrap();
}
