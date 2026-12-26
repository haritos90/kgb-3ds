//! What each letter of a typed search reads from the card.

use super::*;
use crate::games::tests::{fixture, place};
use crate::music::tests::Counting;

/// Rows of a made-up table as long as the published one.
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
