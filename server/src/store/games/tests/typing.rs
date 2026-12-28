//! What each letter reads from the card.

use super::*;
use crate::games::tests::{fixture, on_card, place};
use crate::music::tests::Counting;
use crate::storage::GAMES_INDEX_FILE;

/// Rows of a made-up table matching the published size.
const ROWS: usize = 8_539;

const FIRST: [&str; 9] =
    ["Zorbel", "Quintaro", "Vespin", "Mivvik", "Velquist", "Granolt", "Vestrel", "Tolvane", "Ebbrix"];
const SECOND: [&str; 7] =
    ["Fennick Hollow", "of the Ruvalo", "Skerra Nights", "and Doumet Isle", "Pallix", "Wendro Racing", "Mokkari"];
const PUBLISHERS: [&str; 4] =
    ["Brindle Works of Northcape", "Owlfeather Interactive", "Kettle & Pike", "Northcape Entertainment"];

fn line(row: usize) -> String {
    let id = 0x0004_0000_0100_0000_u64 + ((row as u64) << 8);
    let letter = |value: usize| char::from(b'A' + (value % 26) as u8);
    let game = row / 3;
    let code = [letter(game / 676), letter(game / 26), letter(game), ['J', 'E', 'P'][row % 3]];
    let name = format!("{} {} {}", FIRST[game % 9], SECOND[game % 7], game / 63);
    let (publisher, code) = (PUBLISHERS[game % 4], code.iter().collect::<String>());
    format!("{id:016X}\tgame\t\t\t15000\tpuzzle\t\ten\tcard\t{name}\t{publisher}\tCTR-P-{code}\n")
}

/// A card holding the long table, indexed.
fn long(name: &str) -> Counting {
    let fs = Counting::on(name);
    std::fs::create_dir_all(fs.card.root().join("3ds/kgb")).unwrap();
    let table: String = std::iter::once(format!("{}\n", fixture::HEADER)).chain((0..ROWS).map(line)).collect();
    place(fs.card.root(), table.as_bytes());
    games::build(&fs).unwrap();
    fs
}

/// What `work` opens, reads and moves, and what it gives.
fn cost<T>(fs: &Counting, work: impl Fn() -> T) -> ([usize; 3], T) {
    let spent = || [fs.opens(), fs.reads(), fs.bytes()];
    loop {
        // Other tests' lists have the marks read again.
        let turn = play_later::turn();
        work();
        let before = spent();
        let made = work();
        let after = spent();
        if play_later::turn() == turn {
            return ([0, 1, 2].map(|at| after[at] - before[at]), made);
        }
    }
}

#[test]
fn a_longer_text_reads_no_facts_again_and_the_same_text_no_names() {
    let fs = long("typing-older");
    let (shelf, none) = (Shelf::default(), TitleIds::default());
    let ask = |text: &str, sort: Sort, older: Option<&Rows>| {
        let view = View { text: text.into(), sort, ..View::default() };
        cost(&fs, || browse_from(&shelf, &fs, &view, &none, older).unwrap())
    };
    let (name, released) = (Sort::by(SortKey::Name), Sort::by(SortKey::Released));
    let (_, all) = ask("", name, None);
    let ([_, _, whole], first) = ask("v", name, None);
    let ([_, _, longer], second) = ask("ve", name, Some(&first));
    assert_eq!(whole - longer, 4 * ROWS, "a row's facts");
    assert!((1..first.len()).contains(&second.len()) && first.len() < all.len());
    let ([_, _, turned], third) = ask("ve", released, Some(&second));
    assert_eq!(third.counts(), second.counts());
    assert!(turned < 6 * ROWS, "only the copies and the order: {turned}");
}

/// Opens, reads and bytes for one step on `fs`.
fn step_cost<T>(fs: &Counting, work: impl FnOnce() -> T) -> ([usize; 3], T) {
    let before = [fs.opens(), fs.reads(), fs.bytes()];
    let made = work();
    let after = [fs.opens(), fs.reads(), fs.bytes()];
    ([0, 1, 2].map(|at| after[at] - before[at]), made)
}

#[test]
fn typing_five_letters_and_deleting_one_reads_no_index_once_loaded() {
    let fs = long("typing-five");
    let index_bytes = std::fs::metadata(on_card(fs.card.root(), GAMES_INDEX_FILE)).unwrap().len() as usize;
    let steps = ["v", "ve", "ves", "vesp", "vespi", "vesp"];
    let none = TitleIds::default();
    let view_of = |text: &str| View { text: text.into(), ..View::default() };

    // Warm both shelves so marks and Play later stay cached.
    let before_shelf = Shelf::default();
    let after_shelf = Arc::new(Shelf::default());
    let (mut before_totals, mut after_totals) = ([0usize; 3], [0usize; 3]);
    let mut before_windows = Vec::new();
    let mut before_counts = Vec::new();
    browse(&before_shelf, &fs, &view_of(""), &none).unwrap();
    let mut prev_after = browse(&after_shelf, &fs, &view_of(""), &none).unwrap();

    // Before: each letter queries the card and reads rows.
    for text in steps {
        let view = view_of(text);
        let (query_cost, rows) = cost(&fs, || browse(&before_shelf, &fs, &view, &none).unwrap());
        let (window_cost, window) = cost(&fs, || rows.window(&fs, 0, 24).unwrap());
        assert!(query_cost[1] >= 25 && query_cost[2] > 350_000, "card query '{text}': {query_cost:?}");
        assert_eq!(
            (window_cost[0], window_cost[1]),
            (2, 1 + 2 * window.len()),
            "card window '{text}': {window_cost:?}"
        );
        for i in 0..3 {
            before_totals[i] += query_cost[i] + window_cost[i];
        }
        before_counts.push((rows.len(), rows.counts()));
        before_windows.push(window);
    }

    // After: one load on open, then memory scans alone.
    let hold = after_shelf.hold_index();
    let (load_cost, is_loaded) = step_cost(&fs, || after_shelf.load_index(&fs, hold.turn()).unwrap());
    assert!(is_loaded && after_shelf.index_bytes() == index_bytes);
    for i in 0..3 {
        after_totals[i] += load_cost[i];
    }

    for ((text, expected_count), expected_window) in steps.iter().zip(&before_counts).zip(&before_windows) {
        let view = view_of(text);
        let (query_cost, rows) = cost(&fs, || browse_from(&after_shelf, &fs, &view, &none, Some(&prev_after)).unwrap());
        let (window_cost, window) = cost(&fs, || rows.window_on(&after_shelf, &fs, 0, 24).unwrap());
        assert_eq!(query_cost, [0, 0, 0], "in-memory query '{text}' reads nothing from card");
        assert_eq!((window_cost[0], window_cost[1]), (1, window.len()), "window '{text}' reads table lines alone");
        assert_eq!((rows.len(), rows.counts()), *expected_count, "counts match '{text}'");
        assert_eq!(window, *expected_window, "rows match '{text}'");
        for i in 0..3 {
            after_totals[i] += query_cost[i] + window_cost[i];
        }
        prev_after = rows;
    }

    drop(hold);
    assert_eq!(after_shelf.index_bytes(), 0, "index freed when keys close");
    assert!(after_totals[1] * 2 < before_totals[1], "reads {after_totals:?} vs {before_totals:?}");
    assert!(after_totals[2] * 3 < before_totals[2], "bytes {after_totals:?} vs {before_totals:?}");
}
