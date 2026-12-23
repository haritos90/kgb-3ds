//! The tab before, with and after a new games table.

use server::config::{AppUpdates, Settings};
use server::platform::Media;
use ui::model::{Attribute, Bottom, CellValue, FactRow, Key, Part, Tab, TitleDetail, TitleLine, Tone, Top, Touch};

use crate::nav::tests::{on, prompt};
use crate::nav::titles::launch::tests::{menu, pick};
use crate::platform::Platform;
use crate::tests::{Bench, Fake, Installed, OWN, answered, games_signer, games_site, name};

const GAME: u64 = 0x0004_0000_0007_2A00;
const UPDATE: u64 = 0x0004_000E_0007_2A00;
/// A Game Boy game sold for the console.
const GAME_BOY: u64 = 0x0004_0000_0004_0A00;
const APP: u64 = 0x0004_0000_0FFF_FF00;
const DSIWARE: u64 = 0x0004_8004_4B32_3245;
const SYSTEM: u64 = 0x0004_0010_0002_1800;
/// Version 1.0.0; the table knows 1.1.0.
const OLDER: u16 = 1024;

const GAME_ROW: &str = "0004000000072A00\tgame\t1.1.0\t0.0.0\t15673\taction|adventure\tlocal\tja\tcard_download\tCavern Choir 4\tFernhollow\t";
const GAME_BOY_ROW: &str =
    "0004000000040A00\tvirtual_console\t\t\t15132\taction|platformer\t\ten\tgame_boy\tPebble Hopper\tOwlfeather\t";

const TITLES: [Installed; 6] = [
    Installed { id: GAME, media: Media::Sd, version: 0, product: "CTR-P-QCCJ" },
    Installed { id: UPDATE, media: Media::Sd, version: OLDER, product: "CTR-U-QCCJ" },
    Installed { id: GAME_BOY, media: Media::Sd, version: 0, product: "CTR-N-QPHE" },
    Installed { id: APP, media: Media::Sd, version: 0, product: "CTR-P-CTAP" },
    Installed { id: DSIWARE, media: Media::Nand, version: 0, product: "TWL-N-K22E" },
    Installed { id: SYSTEM, media: Media::Nand, version: 0, product: "CTR-N-HAAA" },
];

/// The tab over `TITLES`, with a table of `rows`.
fn tab(test: &str, rows: Option<&[&str]>) -> Bench {
    let mut bench = on(test, Tab::Home);
    if let Some(rows) = rows {
        bench.place_games(rows);
    }
    bench.read_titles(&TITLES);
    bench.tap(Touch::Tab(Tab::Titles));
    bench.screens();
    bench
}

/// The list's sections and how many titles each holds.
fn sections(bench: &mut Bench) -> Vec<(String, usize)> {
    let Top::Titles(list) = bench.screens().0.body else { panic!("not the list") };
    let section = |line| match line {
        TitleLine::Section { name, count } => Some((name, count)),
        TitleLine::Title(_) => None,
    };
    list.rows.rows.into_iter().filter_map(section).collect()
}

fn card(bench: &mut Bench, id: u64) -> TitleDetail {
    (0..=TITLES.len()).for_each(|_| drop(bench.press(Key::Up)));
    pick(bench, &name(id));
    let Bottom::TitlePanel(panel) = bench.screens().1.body else { panic!("not the card") };
    panel.item.unwrap()
}

fn value(card: &TitleDetail, attribute: Attribute) -> CellValue {
    card.cells.iter().find(|cell| cell.attribute == attribute).unwrap().value.clone()
}

/// Every label and value of the title's Properties.
fn properties(bench: &mut Bench) -> Vec<(String, String)> {
    let mut found = Vec::new();
    bench.press(Key::X);
    loop {
        let Top::Properties(page) = bench.screens().0.body else { panic!("not Properties") };
        let is_last = page.rows.first + page.rows.rows.len() >= page.rows.total;
        found.extend(page.rows.rows.into_iter().filter_map(|row| match row {
            FactRow::Heading(name) => Some((name, String::new())),
            FactRow::Fact { label, value, .. } => Some((label, value)),
            FactRow::Line(_) | FactRow::Note(_) => None,
        }));
        if is_last {
            break;
        }
        bench.press(Key::Right);
    }
    bench.press(Key::B);
    found
}

fn is_told(facts: &[(String, String)], label: &str) -> bool {
    facts.iter().any(|(known, _)| known == label)
}

#[test]
fn without_a_table_every_title_is_listed_and_no_fact_is_made_up() {
    let mut bench = tab("facts-none", None);
    let sections = sections(&mut bench);
    let held: Vec<(&str, usize)> = sections.iter().map(|(name, count)| (name.as_str(), *count)).collect();
    assert_eq!(held, [("3DS games", 2), ("DS games", 1), ("System", 1), ("Homebrew", 1)]);
    let game = card(&mut bench, GAME);
    assert_eq!(value(&game, Attribute::Update), CellValue::Text("1.0.0".into(), Tone::Good));
    assert_eq!((value(&game, Attribute::Dlc), value(&game, Attribute::Publisher)), {
        let dash = CellValue::Text("—".into(), Tone::Muted);
        (dash.clone(), dash)
    });
    assert_eq!(game.tags, ["JPN"], "no year, no genre");
    for title in TITLES.iter().filter(|title| title.id != UPDATE) {
        card(&mut bench, title.id);
        let facts = properties(&mut bench);
        assert!(is_told(&facts, "Title ID"), "{:X}", title.id);
        assert!(!["Genre", "Latest update"].iter().any(|label| is_told(&facts, label)), "{:X}", title.id);
    }
}

#[test]
fn without_a_table_a_title_still_exports_and_uninstalls() {
    let mut bench = tab("facts-acts", None);
    card(&mut bench, GAME);
    bench.press(Key::A);
    let rows = menu(&mut bench);
    let place = |name: &str| rows.iter().position(|row| *row == (name.to_string(), true)).unwrap();
    let (export, uninstall) = (place("Export"), place("Uninstall"));
    bench.tap(Touch::Row(export));
    assert_eq!(prompt(&mut bench).title, "Export?");
    bench.press(Key::B);
    bench.press(Key::A);
    bench.tap(Touch::Row(uninstall));
    assert_eq!(prompt(&mut bench).choices.len(), 2, "the game and its update");
}

#[test]
fn a_new_table_brings_its_facts_without_a_restart() {
    let mut bench = tab("facts-new", None);
    card(&mut bench, GAME);
    bench.place_games(&[GAME_BOY_ROW, GAME_ROW]);
    bench.fake.reread_facts();
    bench.read_titles(&TITLES);
    let game = card(&mut bench, GAME);
    assert_eq!(value(&game, Attribute::Update), CellValue::Text("1.0.0/1.1.0".into(), Tone::Warn));
    assert_eq!(value(&game, Attribute::Dlc), CellValue::Mark(Part::Missing));
    assert_eq!(value(&game, Attribute::Publisher), CellValue::Text("Fernhollow".into(), Tone::Plain));
    assert_eq!(game.tags, ["2012", "Action", "Adventure", "JPN"]);
    let facts = properties(&mut bench);
    assert!(["Genre", "Released", "Latest update"].iter().all(|label| is_told(&facts, label)), "{facts:?}");
    let older = card(&mut bench, GAME_BOY);
    assert_eq!(value(&older, Attribute::Type), CellValue::Text("Game Boy".into(), Tone::Plain));
    assert_eq!(value(&older, Attribute::Publisher), CellValue::Text("Owlfeather".into(), Tone::Plain));
    assert_eq!(older.tags[..3], ["2011", "Action", "Platformer"]);
}

#[test]
fn a_table_the_check_keeps_wakes_the_titles_reader() {
    let site = games_site(&format!("{GAME_BOY_ROW}\n{GAME_ROW}\n"), &games_signer());
    let settings = Settings { app_check: AppUpdates::Off, has_list_check: false, ..answered() };
    let mut bench = Bench::on_console("facts-check", &settings, Fake::installed(OWN, site));
    bench.read_titles(&TITLES);
    bench.nav.tick(&bench.app, true);
    assert!(!bench.fake.listing().wants_reader_now(), "nothing is new yet");
    bench.tick();
    bench.nav.tick(&bench.app, true);
    assert!(bench.fake.listing().wants_reader_now());
    bench.read_titles(&TITLES);
    let facts = bench.fake.listing().facts();
    assert_eq!(facts.of(GAME).map(|fact| fact.publisher.to_string()).as_deref(), Some("Fernhollow"));
}

#[test]
fn a_title_the_table_lacks_is_shown_without_the_facts() {
    let mut bench = tab("facts-missing", Some(&[GAME_ROW]));
    let older = card(&mut bench, GAME_BOY);
    assert!(older.tags.is_empty());
    let facts = properties(&mut bench);
    assert!(is_told(&facts, "Title ID") && !is_told(&facts, "Genre"));
    assert_eq!(card(&mut bench, GAME).tags, ["2012", "Action", "Adventure", "JPN"]);
}
