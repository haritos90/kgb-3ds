//! Games of every system: View's types, their tags and cards.

use server::games::{TitleIds, play_later};
use server::storage::VIEWS_FILE;
use ui::model::GameDetail;

use super::games::{games_of, select};
use super::kept::close;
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
/// Each type View names, and the games it keeps.
const KEPT: [(&str, &[&str]); 12] = [
    ("3DS game", &["Adeltane", "Nerrith Two"]),
    ("New 3DS only", &["Corvel"]),
    ("DSiWare", &["Drumlin"]),
    ("Demo", &["Eskar", "Fennow"]),
    ("Virtual Console", &["Gorlet", "Hushel", "Ivorn", "Jasket", "Kelpin", "Lorrim", "Mavrel", "Nerrith"]),
    ("Game Boy", &["Gorlet"]),
    ("Game Boy Color", &["Hushel"]),
    ("Game Boy Advance", &["Ivorn"]),
    ("NES", &["Jasket"]),
    ("Super NES", &["Kelpin"]),
    ("Game Gear", &["Lorrim"]),
    ("PC Engine", &["Mavrel"]),
];

fn id(at: usize) -> u64 {
    0x0004_0000_0A10_0000 + ((at as u64) << 8)
}

/// The Games section over `ROWS`, with `views` kept before.
fn typed(name: &str, views: &str) -> Bench {
    let mut bench = Bench::new(name, Some(&unchecked()));
    let line = |(at, (kind, platform, name, product)): (usize, &Cells)| {
        format!("{:016X}\t{kind}\t\t\t\tpuzzle\t\ten\t{platform}\t{name}\tQuarrix\t{product}", id(at))
    };
    let rows: Vec<String> = ROWS.iter().enumerate().map(line).collect();
    bench.place_games(&rows.iter().map(String::as_str).collect::<Vec<_>>());
    if !views.is_empty() {
        bench.app.sd.write_all(VIEWS_FILE, views.as_bytes()).unwrap();
        // Kept views are read as KGB starts.
        bench = Bench::on(close(bench));
    }
    bench.list_versioned([(id(0), 0)], Media::Sd);
    games_of(opened(bench))
}

/// Every game the list shows, scrolled to its end.
fn every_name(bench: &mut Bench) -> Vec<String> {
    let total = list(bench).rows.total;
    let walked = (0..total).map(|_| {
        let name = card(bench).name().to_string();
        bench.press(Key::Down);
        name
    });
    walked.collect()
}

fn game(bench: &mut Bench, name: &str) -> GameDetail {
    select(bench, name);
    let StoreItem::Game(game) = card(bench) else { panic!("no game") };
    game
}

#[test]
fn view_names_every_type_in_order_and_keeps_its_games() {
    let mut bench = typed("types-view", "");
    choose_view(&mut bench, "Type");
    let mut offered = Vec::new();
    for _ in 0..menu(&mut bench).rows.total {
        offered.push(at_cursor(&mut bench));
        bench.press(Key::Down);
    }
    bench.press(Key::B);
    bench.press(Key::B);
    assert_eq!(offered[0], "All");
    assert_eq!(offered[1..], KEPT.map(|(label, _)| label));
    for (label, wanted) in KEPT {
        pick(&mut bench, "Type", label);
        let shown = list(&mut bench);
        assert_eq!((shown.counts[0], shown.is_narrowed), (wanted.len(), true), "{label}");
        assert_eq!(every_name(&mut bench), wanted, "{label}");
        choose_view(&mut bench, "Type");
        assert_eq!(at_cursor(&mut bench), label, "the page opens on the one in use");
        bench.press(Key::B);
        bench.press(Key::B);
    }
    view(&mut bench, "One row per game");
    pick(&mut bench, "Type", "NES");
    assert_eq!(every_name(&mut bench), ["Jasket"], "every copy");
}

#[test]
fn a_type_narrows_play_later_too() {
    let mut bench = typed("types-later", "");
    for (at, (_, _, name, _)) in ROWS.iter().enumerate() {
        play_later::add(bench.app.sd.as_ref(), id(at), name, 1, &TitleIds::default()).unwrap();
    }
    show(&mut bench, StoreFilter::PlayLater);
    view(&mut bench, "Name");
    // The first game is installed, so not marked.
    for (label, wanted) in KEPT.into_iter().skip(1) {
        pick(&mut bench, "Type", label);
        assert_eq!(every_name(&mut bench), wanted, "{label}");
    }
}

#[test]
fn a_kept_type_is_read_by_its_older_and_newer_words() {
    let kept = [
        ("virtual_console", "Virtual Console", 8),
        ("game", "3DS game", 2),
        ("demo", "Demo", 2),
        ("dsiware", "DSiWare", 1),
        ("new_3ds", "New 3DS only", 1),
        ("game_boy_advance", "Game Boy Advance", 1),
        ("addon", "All", ROWS.len()),
        ("card", "All", ROWS.len()),
    ];
    for (word, label, total) in kept {
        let views = format!("games\tkind={word}\n");
        let mut bench = typed(&format!("types-kept-{word}"), &views);
        assert_eq!(list(&mut bench).rows.total, total, "{word}");
        bench.press(Key::Y);
        let cells = grid(&mut bench).cells;
        assert_eq!(cells.iter().find(|cell| cell.label == "Type").unwrap().value, label, "{word}");
    }
}

#[test]
fn a_card_names_the_platform_and_keeps_only_genres_as_tags() {
    let mut bench = typed("types-card", "");
    for ((_, _, name, _), (_, platform)) in ROWS.into_iter().zip(SHOWN) {
        let game = game(&mut bench, name);
        assert_eq!((game.platform.as_str(), game.tags), (platform, vec!["Puzzle".to_string()]), "{name}");
    }
    let facts = details(&mut bench);
    assert_eq!(value(&facts, "Download"), Some("Not offered"), "Details still says it");
}

#[test]
fn the_list_tags_every_game_but_the_plain_ones() {
    let mut bench = typed("types-tags", "");
    let mut found = Vec::new();
    for (_, _, name, _) in ROWS {
        select(&mut bench, name);
        let shown = list(&mut bench).rows;
        found.push(shown.rows[shown.cursor.unwrap()].platform.clone());
    }
    assert_eq!(found, SHOWN.map(|(tag, _)| tag));
}
