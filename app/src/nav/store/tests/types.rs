//! Games of every type: their tags and cards.

use ui::model::GameDetail;

use super::games::{games_of, select};
use super::*;

/// A row's kind, platform, name and product code.
type Cells = (&'static str, &'static str, &'static str, &'static str);

/// Every game type, some told by code alone.
const ROWS: [Cells; 14] = [
    ("game", "card", "Adeltane", "CTR-P-AADE"),
    ("game", "download", "Corvel", "KTR-N-CCVE"),
    ("dsiware", "download", "Drumlin", "TWL-N-KDRE"),
    ("demo", "download", "Eskar", "CTR-N-DESE"),
    ("demo", "", "Fennow", "KTR-N-DFNE"),
    ("virtual_console", "game_boy", "Gorlet", "CTR-N-RGOE"),
    ("game", "game_boy_color", "Hushel", "CTR-N-QHUZ"),
    ("virtual_console", "", "Ivorn", "CTR-N-PAVE"),
    ("virtual_console", "nes", "Jasket", "CTR-N-TJAE"),
    ("virtual_console", "snes", "Kelpin", "KTR-N-UKEE"),
    ("virtual_console", "game_gear", "Lorrim", "CTR-N-GLOE"),
    ("virtual_console", "pc_engine", "Mavrel", "CTR-N-PNME"),
    ("virtual_console", "", "Nerrith", "CTR-N-XNEE"),
    ("game", "card", "Nerrith Two", "CTR-P-ANTE"),
];
/// Each game's tag in the list, then its card's platform.
const SHOWN: [(&str, &str); 14] = [
    ("", "3DS"),
    ("New 3DS", "New 3DS only"),
    ("DSiWare", "DSiWare"),
    ("Demo", "3DS"),
    ("Demo", "New 3DS only"),
    ("GB", "Game Boy"),
    ("GBC", "Game Boy Color"),
    ("GBA", "Game Boy Advance"),
    ("NES", "NES"),
    ("SNES", "Super NES"),
    ("GG", "Game Gear"),
    ("PCE", "PC Engine"),
    ("", ""),
    ("", "3DS"),
];

fn id(at: usize) -> u64 {
    0x0004_0000_0A10_0000 + ((at as u64) << 8)
}

/// The Games section over `ROWS`.
fn typed(name: &str) -> Bench {
    let bench = Bench::new(name, Some(&unchecked()));
    let line = |(at, (kind, platform, name, product)): (usize, &Cells)| {
        format!("{:016X}\t{kind}\t\t\t\tpuzzle\t\ten\t{platform}\t{name}\tQuarrix\t{product}", id(at))
    };
    let rows: Vec<String> = ROWS.iter().enumerate().map(line).collect();
    bench.place_games(&rows.iter().map(String::as_str).collect::<Vec<_>>());
    bench.list_versioned([(id(0), 0)], Media::Sd);
    games_of(opened(bench))
}

fn game(bench: &mut Bench, name: &str) -> GameDetail {
    select(bench, name);
    let StoreItem::Game(game) = card(bench) else { panic!("no game") };
    game
}

#[test]
fn a_card_names_the_platform_and_keeps_only_genres_as_tags() {
    let mut bench = typed("types-card");
    for ((_, _, name, _), (_, platform)) in ROWS.into_iter().zip(SHOWN) {
        let game = game(&mut bench, name);
        assert_eq!((game.platform.as_str(), game.tags), (platform, vec!["Puzzle".to_string()]), "{name}");
    }
    let facts = details(&mut bench);
    assert_eq!(value(&facts, "Download"), Some("Not offered"), "Details still says it");
}

#[test]
fn the_list_tags_every_game_but_the_plain_ones() {
    let mut bench = typed("types-tags");
    let mut found = Vec::new();
    for (_, _, name, _) in ROWS {
        select(&mut bench, name);
        let shown = list(&mut bench).rows;
        found.push(shown.rows[shown.cursor.unwrap()].platform.clone());
    }
    assert_eq!(found, SHOWN.map(|(tag, _)| tag));
}
