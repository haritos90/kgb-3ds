//! The product column: regions, and one row per game.

use super::*;

/// One row per game, Europe's copies before the others.
fn one_per_game() -> Query {
    Query { is_one_per_game: true, region_first: Some("EUR"), ..Query::default() }
}

/// The rows shown, by the fixture's numbers.
fn numbers(shown: &[Shown]) -> Vec<usize> {
    let number = |shown: &Shown| (0..fixture::ROWS).find(|n| fixture::id(*n) == shown.game.id).unwrap();
    let mut numbers: Vec<usize> = shown.iter().map(number).collect();
    numbers.sort_unstable();
    numbers
}

#[test]
fn without_the_column_games_have_no_product_or_region() {
    let (fs, _, catalogue) = indexed("no-product", fixture::table_without_products().as_bytes());
    let marks = Console::some().marks(&fs, &catalogue);
    let all = |query: &Query| {
        let matches = catalogue.query(&fs, query, &marks).unwrap();
        matches.window(&fs, &marks, 0, matches.len()).unwrap()
    };
    let games = all(&Query::default());
    assert!(!catalogue.has_products() && games.len() == fixture::ROWS);
    let is_bare = |game: &Game| game.product.is_empty() && game.region.is_none() && game.game_code().is_none();
    assert!(games.iter().all(|shown| is_bare(&shown.game)));
    assert_eq!(all(&one_per_game()), games);
    assert!(all(&Query { regions: vec!["EUR"], ..Query::default() }).is_empty());
}

#[test]
fn the_column_gives_each_game_its_product_code_and_region() {
    let (fs, _, catalogue) = indexed("product", fixture::table().as_bytes());
    let console = Console::some();
    let games = found(&fs, &catalogue, &Query::default(), &console);
    assert!(catalogue.has_products());
    for shown in &games {
        let n = (0..fixture::ROWS).find(|n| fixture::id(*n) == shown.game.id).unwrap();
        assert_eq!((&shown.game.product, shown.game.region), (&fixture::product(n), fixture::region(n)));
    }
    let europe = found(&fs, &catalogue, &Query { regions: vec!["EUR"], ..Query::default() }, &console);
    let rest = found(&fs, &catalogue, &Query { regions: vec!["JPN", "USA"], ..Query::default() }, &console);
    let with_region = games.iter().filter(|shown| shown.game.region.is_some()).count();
    assert!(!europe.is_empty() && europe.len() + rest.len() == with_region);
}

#[test]
fn one_row_per_game_keeps_the_region_put_first_else_america() {
    let (fs, _, catalogue) = indexed("per-game", fixture::table().as_bytes());
    let none = Console::default();
    let mut kept = numbers(&found(&fs, &catalogue, &one_per_game(), &none));
    let is_addon = |n: &usize| fixture::kind(*n) == "addon";
    kept.retain(|n| !is_addon(n));
    assert_eq!(kept, (0..fixture::ROWS / 3).map(|game| game * 3 + 2).collect::<Vec<_>>());
    // An add-on has no product code, so no game.
    let america: Vec<usize> = (0..fixture::ROWS / 3).map(|game| game * 3 + 1).collect();
    for region_first in [None, Some("KOR")] {
        let mut kept = numbers(&found(&fs, &catalogue, &Query { region_first, ..one_per_game() }, &none));
        kept.retain(|n| !is_addon(n));
        assert_eq!(kept, america, "{region_first:?}");
    }
    let elsewhere = Query { regions: vec!["JPN", "USA"], ..one_per_game() };
    assert!(numbers(&found(&fs, &catalogue, &elsewhere, &none)).iter().all(|n| n % 3 != 2));
}

/// The letter of the one copy shown of `copies`.
fn shown(card: &str, copies: &str, region_first: Option<&'static str>, [installed, listed]: [&str; 2]) -> String {
    let id = |letter: char| 0x0004_0000_00D0_0000 | u64::from(letter) << 8;
    let line = |letter: char| format!("{:016X}\tgame\t\t\t\t\t\t\t\tOrvane\t\tCTR-P-ABC{letter}\n", id(letter));
    let table = copies.chars().fold(format!("{}\n", fixture::HEADER), |table, letter| table + &line(letter));
    let (fs, _, catalogue) = indexed(card, table.as_bytes());
    let ids = |letters: &str| TitleIds::new(letters.chars().map(id));
    let console = Console { installed: ids(installed), listed: ids(listed) };
    let marks = console.marks(&fs, &catalogue);
    let matches = catalogue.query(&fs, &Query { region_first, ..one_per_game() }, &marks).unwrap();
    let window = matches.window(&fs, &marks, 0, 9).unwrap();
    window.iter().filter_map(|shown| shown.game.product.chars().last()).collect()
}

#[test]
fn a_game_shows_the_copy_highest_in_the_order_of_regions() {
    // Single-country copies stand first in the table.
    for (copies, wanted) in [("DFJPEA", "J"), ("DFPEA", "A"), ("DFPE", "E"), ("DFP", "P"), ("DF", "D"), ("FD", "F")] {
        assert_eq!(shown("regions-order", copies, Some("JPN"), ["", ""]), wanted, "{copies}");
    }
    for (first, wanted) in [(Some("USA"), "E"), (Some("EUR"), "P"), (Some("JPN"), "J"), (Some("KOR"), "A"), (None, "A")]
    {
        assert_eq!(shown("regions-order", "DFJPEA", first, ["", ""]), wanted, "{first:?}");
    }
    for (copies, wanted) in [("DJPE", "E"), ("DJP", "P"), ("DJ", "J"), ("KD", "K")] {
        assert_eq!(shown("regions-order", copies, None, ["", ""]), wanted, "{copies}");
        assert_eq!(shown("regions-order", copies, Some("KOR"), ["", ""]), wanted, "{copies}");
    }
}

#[test]
fn an_installed_or_listed_copy_passes_the_region_put_first() {
    for first in [None, Some("JPN"), Some("USA"), Some("EUR")] {
        assert_eq!(shown("regions-marked", "DFJPEA", first, ["F", "D"]), "F", "{first:?}");
        assert_eq!(shown("regions-marked", "DFJPEA", first, ["", "D"]), "D", "{first:?}");
        assert_eq!(shown("regions-marked", "DFJPEA", first, ["D", ""]), "D", "{first:?}");
    }
}

#[test]
fn a_region_free_copy_names_no_region_and_passes_no_region_filter() {
    let line = "0004000000D00000\tgame\t\t\t\t\t\t\t\tOrvane\t\tCTR-P-ABCA\n";
    let (fs, _, catalogue) = indexed("region-free", format!("{}\n{line}", fixture::HEADER).as_bytes());
    let marks = Console::default().marks(&fs, &catalogue);
    let all = catalogue.query(&fs, &Query::default(), &marks).unwrap().window(&fs, &marks, 0, 9).unwrap();
    assert_eq!((all.len(), all[0].game.region), (1, None));
    let named = Query { regions: region::CODES.to_vec(), ..Query::default() };
    assert!(catalogue.query(&fs, &named, &marks).unwrap().is_empty());
}

#[test]
fn an_installed_copy_leads_then_a_listed_one_then_the_region_s() {
    let (fs, _, catalogue) = indexed("standing", fixture::table().as_bytes());
    // Of three games' rows, those before the European copy.
    let console = Console::of(|row| matches!(row, 1 | 7), |row| matches!(row, 0 | 3 | 6));
    let shown = found(&fs, &catalogue, &one_per_game(), &console);
    let kept = numbers(&shown);
    assert_eq!(kept[..5], [1, 3, 7, 9, 11]);
    let by_number = |n: usize| shown.iter().find(|shown| shown.game.id == fixture::id(n)).unwrap();
    assert!(by_number(1).is_installed && !by_number(1).is_listed);
    assert!(!by_number(3).is_installed && by_number(3).is_listed);
    assert!(by_number(7).is_installed && !by_number(11).is_installed);
}

#[test]
fn a_game_installed_in_one_region_is_never_shown_as_missing() {
    let (fs, _, catalogue) = indexed("not-missing", fixture::table().as_bytes());
    let console = Console::of(|row| row == 1, |_| false);
    let kept = |presence| {
        let shown = found(&fs, &catalogue, &Query { presence, ..one_per_game() }, &console);
        numbers(&shown)
    };
    assert_eq!(kept(Presence::Installed), [1]);
    assert!(kept(Presence::NotInstalled).iter().all(|n| *n > 2), "its other copies stay hidden");
    assert_eq!(kept(Presence::Any).len(), kept(Presence::NotInstalled).len() + 1);
}
