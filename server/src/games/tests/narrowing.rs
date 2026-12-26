//! A search that looks among what an older one found.

use super::*;

/// Growing, shrinking and unlike each other.
const TEXTS: [&str; 10] =
    ["", "e", "el", "fennick", "fennick w", "works fennick", "ミ", "ミズ", "écre", "nothing like it"];

fn asked(text: &str, base: &Query) -> Query {
    Query { text: text.into(), ..base.clone() }
}

#[test]
fn a_search_finds_the_same_whatever_was_found_before() {
    let (fs, _, catalogue) = indexed("narrowing", fixture::table().as_bytes());
    let marks = Console::some().marks(&fs, &catalogue);
    let bases = [
        Query::default(),
        Query { is_one_per_game: true, region_first: Some("EUR"), ..Query::default() },
        Query { kinds: vec![Listed::Game], presence: Presence::Installed, ..Query::default() },
        Query {
            genre: Some(Genre::Puzzle),
            sort: Sort { key: SortKey::Released, is_descending: true },
            ..Query::default()
        },
    ];
    let queries: Vec<Query> = bases.iter().flat_map(|base| TEXTS.map(|text| asked(text, base))).collect();
    let answers: Vec<Matches> = queries.iter().map(|query| catalogue.query(&fs, query, &marks).unwrap()).collect();
    for (query, answer) in queries.iter().zip(&answers) {
        for (before, older) in queries.iter().zip(&answers) {
            let found = catalogue.query_from(&fs, query, &marks, Some(older)).unwrap();
            assert!(found == *answer, "{query:?} after {before:?}");
        }
    }
}

#[test]
fn a_letter_may_bring_another_copy_of_a_game() {
    let (fs, _, catalogue) = indexed("narrowing-copies", fixture::table().as_bytes());
    let marks = Console::default().marks(&fs, &catalogue);
    let base = Query { is_one_per_game: true, ..Query::default() };
    let shown = |matches: &Matches| -> Vec<u64> {
        matches.window(&fs, &marks, 0, matches.len()).unwrap().iter().map(|shown| shown.game.id).collect()
    };
    let older = catalogue.query(&fs, &asked("e", &base), &marks).unwrap();
    let newer = catalogue.query_from(&fs, &asked("el", &base), &marks, Some(&older)).unwrap();
    let before = shown(&older);
    assert!(shown(&newer).iter().any(|id| !before.contains(id)));
}

#[test]
fn an_older_answer_from_another_table_is_not_looked_at() {
    let (fs, root, catalogue) = indexed("narrowing-table", fixture::table().as_bytes());
    let marks = Console::default().marks(&fs, &catalogue);
    let older = catalogue.query(&fs, &asked("e", &Query::default()), &marks).unwrap();
    place(&root, fixture::marked_table().as_bytes());
    let catalogue = build(&fs).unwrap();
    let marks = Console::default().marks(&fs, &catalogue);
    let query = asked("el", &Query::default());
    let found = catalogue.query_from(&fs, &query, &marks, Some(&older)).unwrap();
    assert_eq!(found, catalogue.query(&fs, &query, &marks).unwrap());
}
