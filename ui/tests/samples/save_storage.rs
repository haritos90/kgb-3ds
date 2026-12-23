//! Save data in Files: its storage row, folders, Options.

use ui::lang::Label;
use ui::model::FileKind::{Folder, GameCard, Other};
use ui::model::{
    Acts, Bottom, BottomScreen, Cell, Fact, FileEntry, FileInfo, FileKind, FileList, FilePanel, Focus, Grid, Hint, Key,
    List, PanelEmpty, Tab, Tone, Top, TopScreen,
};

use super::texts::{language, text};
use super::{own, status};

const GAME: &str = "Dash Karts 7";
const SAVE: &str = "main";
/// The games Save data lists, by name and items.
const GAMES: [(&str, &str); 3] =
    [(GAME, "2 items"), ("Island Villa: New Day", "1 item"), ("Skyglider Resort", "4 items")];

fn hints(keys: &[(Key, &str)]) -> Vec<Hint> {
    keys.iter().map(|(key, label)| Hint::new(vec![*key], own(label))).collect()
}

fn row(kind: FileKind, name: &str, meta: &str) -> FileEntry {
    FileEntry { kind, name: own(name), meta: own(meta), date: String::new(), is_marked: false }
}

fn fact(label: Label, value: &str) -> Fact {
    Fact { label: text(label), value: own(value), tone: Tone::Plain, mark: None }
}

fn games(count: usize) -> String {
    language().locale().counted(Label::StorageSavesGames, count)
}

fn files_top(list: FileList, hints: Vec<Hint>) -> TopScreen {
    TopScreen { status: status(), hints, body: Top::Files(list), has_tabs: true, screenshot: None, held: None }
}

fn list(crumbs: &[&str], summary: &str, rows: Vec<FileEntry>, (cursor, focus): (usize, Focus)) -> FileList {
    let total = rows.len();
    FileList {
        search: String::new(),
        crumbs: crumbs.iter().map(|crumb| own(crumb)).collect(),
        summary: own(summary),
        summary_tone: Tone::Muted,
        is_busy: false,
        storage: None,
        focus,
        has_ticks: true,
        rows: List { rows, cursor: Some(cursor), first: 0, total },
    }
}

fn files(body: Bottom) -> BottomScreen {
    BottomScreen { tab: Tab::Files, body, prompt: None, flow: None, held: None }
}

/// The storage list with NAND off and no card.
fn shelf() -> TopScreen {
    let rows = vec![
        row(FileKind::Card, &text(Label::StorageSd), "76.4 GB free of 119 GB"),
        row(GameCard, &text(Label::StorageSaves), &games(GAMES.len())),
    ];
    let list = list(&[&text(Label::StorageList)], "2 items", rows, (1, Focus::None));
    files_top(list, hints(&[(Key::A, "Open")]))
}

/// Save data's row: its games, no room to show.
fn shelf_panel() -> BottomScreen {
    let item = FileInfo {
        kind: GameCard,
        name: text(Label::StorageSaves),
        position: own("2 of 2"),
        detail: text(Label::StorageSavesDetail),
        facts: vec![fact(Label::FactContains, &games(GAMES.len()))],
        preview: None,
    };
    files(Bottom::FilePanel(FilePanel {
        is_searched: false,
        item: Some(item),
        can_go_up: false,
        primary: Some(own("Open")),
        is_primary_on: true,
        status: String::new(),
        status_tone: Tone::Bad,
        mini_player: None,
        acts: Acts::None,
        clipboard: String::new(),
        empty: PanelEmpty::Folder,
    }))
}

/// Inside Save data: one folder per game.
fn top_folder() -> TopScreen {
    let rows = GAMES.iter().map(|(name, items)| row(Folder, name, items)).collect();
    let list = list(&[&text(Label::StorageSaves)], "3 items · Name ↑", rows, (0, Focus::None));
    files_top(list, hints(&[(Key::A, "Open"), (Key::B, "Back")]))
}

/// The panel inside a read-only folder.
fn panel(item: FileInfo, primary: Option<&str>, clipboard: &str) -> BottomScreen {
    files(Bottom::FilePanel(FilePanel {
        is_searched: false,
        item: Some(item),
        can_go_up: true,
        primary: primary.map(own),
        is_primary_on: true,
        status: text(Label::FilesReadOnly),
        status_tone: Tone::Muted,
        mini_player: None,
        acts: Acts::All,
        clipboard: own(clipboard),
        empty: PanelEmpty::Folder,
    }))
}

fn top_panel() -> BottomScreen {
    let item = FileInfo {
        kind: Folder,
        name: own(GAME),
        position: own("1 of 3"),
        detail: own("Folder"),
        facts: vec![fact(Label::FactContains, "2 items")],
        preview: None,
    };
    panel(item, Some("Open"), "")
}

/// A game's save files; `focus` marks what Options act on.
fn game_folder(focus: Focus, hints: Vec<Hint>) -> TopScreen {
    let rows = vec![row(Folder, "extra", "1 item"), row(Other, SAVE, "512 KB")];
    files_top(list(&[&text(Label::StorageSaves), GAME], "2 items · Name ↑", rows, (1, focus)), hints)
}

fn game_panel() -> BottomScreen {
    let item = FileInfo {
        kind: Other,
        name: own(SAVE),
        position: own("2 of 2"),
        detail: own("512 KB"),
        facts: Vec::new(),
        preview: None,
    };
    panel(item, None, "notes.txt · Copy")
}

/// Options on a read-only storage: writes greyed, saying why.
pub(super) fn read_only_options(note: &str) -> BottomScreen {
    let cells = [
        ("Details", Some(true)),
        ("Open", Some(false)),
        ("Copy", Some(true)),
        ("Move", None),
        ("Delete", None),
        ("Paste here", None),
        ("Install", Some(false)),
        ("Extract", None),
        ("Rename", None),
        ("New", None),
        ("Go to folder", Some(true)),
        ("Refresh", Some(true)),
        ("Select all", Some(true)),
        ("Unselect all", Some(false)),
        ("Undo", None),
    ];
    // None stands for a write, refused here.
    let cell = |(label, is_enabled): (&str, Option<bool>)| Cell {
        label: own(label),
        value: if is_enabled.is_none() { text(Label::FilesReadOnly) } else { String::new() },
        is_enabled: is_enabled.unwrap_or(false),
        is_current: false,
        opens_more: matches!(label, "Install" | "Extract" | "New"),
        switch: None,
    };
    let grid = Grid { title: own("Options"), note: own(note), columns: 2, cells: cells.map(cell).into(), cursor: 2 };
    files(Bottom::Grid(grid))
}

/// Every top screen of the Save data samples, by name.
pub fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![
        ("saves-storage", shelf()),
        ("saves-folder", top_folder()),
        ("saves-game", game_folder(Focus::None, hints(&[(Key::B, "Back")]))),
        ("saves-options", game_folder(Focus::Item, hints(&[(Key::A, "Choose"), (Key::B, "Back")]))),
    ]
}

/// Every touch screen of the Save data samples, by name.
pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    vec![
        ("saves-storage", shelf_panel()),
        ("saves-folder", top_panel()),
        ("saves-game", game_panel()),
        ("saves-options", read_only_options(SAVE)),
    ]
}
