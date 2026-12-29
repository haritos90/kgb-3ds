//! The Store through the app: made-up tables, every standing.

mod added;
mod arriving;
mod games;
mod homebrew;
mod icons;
mod kept;
mod later;
mod marks;
mod media;
mod options;
mod placing;
mod platforms;
mod refresh;
mod retro_shots;
mod review;
mod sections;
mod shared;
mod types;
mod typing;
mod typing_index;
mod unlisted;
mod unread;
mod unscanned;

use std::sync::Mutex;
use std::sync::atomic::Ordering;
use std::time::Instant;

use server::config::{AppUpdates, Settings};
use server::games::play_later;
use server::platform::Media;
use server::storage::RELEASES_FILE;
use server::time::{self, DateFormat};
use server::version::Version;
use ui::Language;
use ui::model::{
    Bottom, FactRow, Grid, Key, Menu, Standing, StoreFilter, StoreItem, StoreList, StorePanel, Tab, Top, Touch,
};

use crate::nav::Flow;
use crate::nav::files::edit::tests::type_by_touch;
use crate::nav::tests::{finish_typing, typed_line};
use crate::platform::Platform;
use crate::tests::{Bench, Installed, answered};
use crate::whole::FsExt;

/// Serializes tests sharing the global retro turn counter.
pub(crate) static RETRO_TURN_TEST: Mutex<()> = Mutex::new(());

const HEADER: &str = "name\tversion\treleased\tids\tfiles\tauthor\tcategories\tlicence\tstars\tdescription\tapp\tsaves";
/// Each row's own file name, as the table gives it.
const APP: &str = "0123456789abcdef0123456789abcdef";
/// Seven apps; Anvil and Ember are titles, Harbor a file.
const ROWS: [&str; 7] = [
    "Anvil Backup\tv2.4.1\t2026-08-03\tF7A01\t\tDara Quill\tutility|save-tool\tgpl-3.0\t211\tBacks up save data.",
    "Dune Racer 3D\tv1.2\t2026-10-02\t\t\tMira Alder\tgame\tmit\t1240\tA racing game.",
    "Ember Player\t5.0.2\t2026-11-12\tF7A02\t\tTomas Velde\tmedia\tmit\t14762\tA music player.",
    "Gem Quest\t2.0.0\t\t\t\tKestrel Labs\tgame\t\t\tA puzzle game.",
    "Harbor Sync\t1.3.0\t2025-09-14\t\t%NDS%/HarborSync.nds\tIvo Penn\tutility\tgpl-3.0\t612\tKeeps saves in step.",
    "Ion Sketch\tv0.1.0\t2026-11-24\t\t\tLena Brook\tmedia\t\t7\tDraw with the stylus.",
    "Kestrel Chess\tv1.0\t2024-12-05\t\t\tPia Marsh\tgame\tmit\t86\tChess against the console.",
];
const ANVIL: u64 = 0x0004_0000_0F7A_0100;
const EMBER: u64 = 0x0004_0000_0F7A_0200;

/// The homebrew table's lines after its header.
fn lines(rows: &[&str]) -> String {
    rows.iter().flat_map(|row| [row, "\t", APP, "\t\n"]).collect()
}

/// `version` as the title manager numbers it.
fn numbered(version: &str) -> u16 {
    Version::parse(version).and_then(Version::to_title).unwrap()
}

/// The table, Ion new; Harbor's file, Anvil and Ember here.
fn stock(bench: &Bench, rows: &[&str]) {
    let sd = &bench.app.sd;
    let today = time::format_date(time::now(), DateFormat::YearMonthDay, Language::DEFAULT);
    let added = |line: &str| if line.starts_with("Ion Sketch\t") { today.as_str() } else { "" };
    let undated = lines(rows);
    let dated: String = undated.lines().flat_map(|line| [line, "\t", added(line), "\n"]).collect();
    sd.write_all(RELEASES_FILE, format!("{HEADER}\tadded\n{dated}").as_bytes()).unwrap();
    sd.write_all("/HarborSync.nds", b"rom").unwrap();
    bench.read_titles(&[app(ANVIL, "2.3.0"), app(EMBER, "5.0.2")]);
}

/// The app `id`, installed on the card at `version`.
fn app(id: u64, version: &str) -> Installed {
    Installed { id, media: Media::Sd, version: numbered(version), product: "CTR-P-CTAP" }
}

/// Lists `titles` anew, as after an install or a removal.
fn relist(bench: &Bench, titles: &[Installed]) {
    bench.fake.listing().forget();
    bench.read_titles(titles);
}

/// The checks off, so only Check now runs one.
fn unchecked() -> Settings {
    Settings { app_check: AppUpdates::Off, has_list_check: false, has_games_check: false, ..answered() }
}

/// Seconds go by: the checks tick, the lists follow.
fn settle(bench: &mut Bench) {
    for _ in 0..4 {
        bench.app.tick_homebrew(false, Instant::now());
        bench.nav.tick(&bench.app, true);
        bench.screens();
    }
}

/// Homebrew open on `bench` after its first readings.
fn opened(mut bench: Bench) -> Bench {
    settle(&mut bench);
    bench.tap(Touch::Tab(Tab::Homebrew));
    bench
}

/// The Store on a card with the made-up homebrew table.
fn fresh(name: &str) -> Bench {
    let bench = Bench::new(name, Some(&unchecked()));
    stock(&bench, &ROWS);
    opened(bench)
}

/// The same, its apps by name from the first.
fn stocked(name: &str) -> Bench {
    let mut bench = fresh(name);
    view(&mut bench, "Name");
    while !panel(&mut bench).position.starts_with("1 ") {
        bench.press(Key::Up);
    }
    bench
}

/// The list once every reading was taken.
fn list(bench: &mut Bench) -> StoreList {
    let (top, _) = bench.screens_at_rest();
    let Top::Store(list) = top.body else { panic!("not the Store's list") };
    list
}

fn panel(bench: &mut Bench) -> StorePanel {
    list(bench);
    let Bottom::StorePanel(panel) = bench.screens().1.body else { panic!("not the card") };
    *panel
}

fn card(bench: &mut Bench) -> StoreItem {
    panel(bench).item.expect("a card")
}

fn grid(bench: &mut Bench) -> Grid {
    let Bottom::Grid(grid) = bench.screens().1.body else { panic!("not View") };
    grid
}

fn menu(bench: &mut Bench) -> Menu {
    let Bottom::Menu(menu) = bench.screens().1.body else { panic!("not a menu") };
    menu
}

/// Each menu row's name and value.
fn pairs(menu: &Menu) -> Vec<(&str, &str)> {
    menu.rows.rows.iter().map(|row| (row.name.as_str(), row.value.as_str())).collect()
}

/// Each row's name and standing, top to bottom.
fn names(bench: &mut Bench) -> Vec<(String, Standing)> {
    list(bench).rows.rows.into_iter().map(|row| (row.name, row.standing)).collect()
}

/// Each row's name and the fact beside it.
fn facts(bench: &mut Bench) -> Vec<(String, String)> {
    list(bench).rows.rows.into_iter().map(|row| (row.name, row.detail)).collect()
}

fn named(rows: &[(&str, Standing)]) -> Vec<(String, Standing)> {
    rows.iter().map(|(name, standing)| (name.to_string(), *standing)).collect()
}

const fn absent(name: &str) -> (&str, Standing) {
    (name, Standing::Absent)
}

/// Chooses View's row `label`, still on View or its values.
fn choose_view(bench: &mut Bench, label: &str) {
    bench.press(Key::Y);
    let row = grid(bench).cells.iter().position(|cell| cell.label == label).expect(label);
    bench.tap(Touch::Row(row));
}

/// Chooses View's row `label`, then goes back to the list.
fn view(bench: &mut Bench, label: &str) {
    choose_view(bench, label);
    bench.press(Key::B);
}

/// Picks `value` on the page View's row `label` opens.
fn pick(bench: &mut Bench, label: &str, value: &str) {
    choose_view(bench, label);
    while at_cursor(bench) != value {
        bench.press(Key::Down);
    }
    bench.press(Key::A);
    bench.press(Key::B);
}

/// The menu row under the cursor, by name.
fn at_cursor(bench: &mut Bench) -> String {
    let menu = menu(bench);
    menu.rows.rows[menu.rows.cursor.expect("a cursor")].name.clone()
}

/// Chooses Options' row `label`.
fn option(bench: &mut Bench, label: &str) -> Flow {
    bench.press(Key::A);
    let mut shown = menu(bench);
    for _ in 0..shown.rows.total {
        if let Some(row) = pairs(&shown).iter().position(|(name, _)| *name == label) {
            return bench.tap(Touch::Row(row));
        }
        // A long menu scrolls to the row.
        bench.press(Key::Down);
        shown = menu(bench);
    }
    panic!("no row {label}");
}

/// Types `text` into the search, from Options.
fn search(bench: &mut Bench, text: &str) {
    let before = list_search(bench);
    option(bench, "Search");
    assert_eq!(typed_line(bench), Some(("Search", before)), "the keys open on the search so far");
    finish_typing(bench, text);
}

/// The list above the keys that type its search.
fn list_over_keys(bench: &mut Bench) -> StoreList {
    let shown = list(bench);
    assert!(matches!(bench.screens().1.body, Bottom::Keyboard(_)), "the keys stay open");
    shown
}

fn list_search(bench: &mut Bench) -> String {
    list(bench).search
}

/// Presses toward `filter` until it is in use.
fn show(bench: &mut Bench, filter: StoreFilter) {
    let section = list(bench).section;
    bench.tap(Touch::Filter(filter.index(section)));
    assert_eq!(list(bench).filter, filter);
}

/// Leaves a page that Options opened, back to the list.
fn leave(bench: &mut Bench) {
    bench.press(Key::B);
    bench.press(Key::B);
}

/// Every fact of the Details page, scrolled through.
fn details(bench: &mut Bench) -> Vec<(String, String)> {
    option(bench, "Details");
    let found = rows(bench);
    leave(bench);
    paired(found)
}

/// Every row of the open facts, scrolled through.
fn rows(bench: &mut Bench) -> Vec<FactRow> {
    let mut found: Vec<FactRow> = Vec::new();
    loop {
        let Top::Properties(page) = bench.screens().0.body else { panic!("not Details") };
        found.extend(page.rows.rows.iter().skip(found.len() - page.rows.first).cloned());
        if found.len() >= page.rows.total {
            return found;
        }
        bench.press(Key::Right);
    }
}

/// Readings begun, but those that other tests' Play later causes.
struct Begun {
    lanes: usize,
    turn: u32,
}

impl Begun {
    fn from_now(bench: &Bench) -> Begun {
        let turn = play_later::turn();
        Begun { lanes: bench.fake.lane_spawns.load(Ordering::Acquire), turn }
    }

    /// Whether `wanted` began, beside those for other tests' lists.
    fn is(&self, bench: &Bench, wanted: usize) -> bool {
        let begun = bench.fake.lane_spawns.load(Ordering::Acquire) - self.lanes;
        let moves = play_later::turn().wrapping_sub(self.turn) as usize;
        (wanted..=wanted + moves).contains(&begun)
    }
}

/// Facts and headings as pairs, running text left out.
fn paired(rows: Vec<FactRow>) -> Vec<(String, String)> {
    let mut found = Vec::new();
    for row in rows {
        match row {
            FactRow::Fact { label, value, .. } => found.push((label, value)),
            FactRow::Heading(name) => found.push((String::new(), name)),
            FactRow::Line(_) => drop(found.pop_if(|(label, _)| label.is_empty())),
            FactRow::Note(note) => panic!("{note}"),
        }
    }
    found
}

fn value<'a>(facts: &'a [(String, String)], label: &str) -> Option<&'a str> {
    facts.iter().find(|(name, _)| name == label).map(|(_, value)| value.as_str())
}
