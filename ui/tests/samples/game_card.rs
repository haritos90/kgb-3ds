//! The game card in Files: list, panel and folders.

use ui::model::FileKind::{Folder, Other};
use ui::model::{
    Acts, Bottom, BottomScreen, Cell, Command, Fact, FileEntry, FileInfo, FileKind, FileList, FilePanel, Focus, Grid,
    Hint, Key, Line, List, PREVIEW_HEIGHT, PanelEmpty, Preview, Prompt, Status, Tab, Tone, Top, TopScreen,
};

use super::{art, own, status};

const GAME: &str = "Island Villa: New Day";
const SAVE: &str = "garden_plus.dat";
/// A large icon's side, as the title manager hands it.
const ICON_SIDE: usize = 48;

fn hint(key: Key, label: &str) -> Hint {
    Hint::new(vec![key], own(label))
}

fn row(kind: FileKind, name: &str, meta: &str) -> FileEntry {
    FileEntry { kind, name: own(name), meta: own(meta), date: String::new(), is_marked: false }
}

fn fact(label: &str, value: &str) -> Fact {
    Fact { label: own(label), value: own(value), tone: Tone::Plain, mark: None }
}

/// A large icon's middle rows, as the app fits them.
fn icon(hue: u32) -> Preview {
    let art = art(ICON_SIDE, hue);
    let cut = (ICON_SIDE - PREVIEW_HEIGHT) / 2;
    Preview { width: ICON_SIDE, rows: art[cut * ICON_SIDE..(ICON_SIDE - cut) * ICON_SIDE].into() }
}

fn files_top(status: Status, list: FileList, hints: Vec<Hint>) -> TopScreen {
    TopScreen { status, hints, body: Top::Files(list), has_tabs: true, screenshot: None, held: None }
}

fn list(crumbs: &[&str], summary: &str, rows: Vec<FileEntry>, cursor: usize) -> FileList {
    let total = rows.len();
    FileList {
        search: String::new(),
        crumbs: crumbs.iter().map(|crumb| own(crumb)).collect(),
        summary: own(summary),
        summary_tone: Tone::Muted,
        is_busy: false,
        storage: None,
        focus: Focus::None,
        has_ticks: true,
        rows: List { rows, cursor: Some(cursor), first: 0, total },
    }
}

/// The storage list; NAND rows only while access is on.
fn shelf(has_nand_access: bool, card: &str) -> TopScreen {
    let mut rows = vec![row(FileKind::Card, "SD card", "76.4 GB free of 119 GB")];
    if has_nand_access {
        rows.push(row(FileKind::Nand, "CTR NAND", "613 MB free of 1.2 GB"));
        rows.push(row(FileKind::Nand, "TWL NAND", "98 MB free of 143 MB"));
    }
    rows.push(row(FileKind::GameCard, "Game card", card));
    let cursor = rows.len() - 1;
    rows.push(row(FileKind::GameCard, "Save data", "3 games"));
    let summary = format!("{} items", rows.len());
    let opens = card == GAME;
    let hints = if opens { vec![hint(Key::A, "Open")] } else { Vec::new() };
    files_top(
        Status { is_debug: has_nand_access, has_nand_access, ..status() },
        list(&["Storage"], &summary, rows, cursor),
        hints,
    )
}

fn files(body: Bottom) -> BottomScreen {
    BottomScreen { tab: Tab::Files, body, prompt: None, flow: None, held: None }
}

fn panel(item: FileInfo, primary: Option<&str>, status: &str, tone: Tone, is_inside: bool) -> Bottom {
    let acts = if is_inside { Acts::All } else { Acts::None };
    Bottom::FilePanel(FilePanel {
        is_searched: false,
        item: Some(item),
        can_go_up: is_inside,
        primary: primary.map(own),
        is_primary_on: true,
        status: own(status),
        status_tone: tone,
        mini_player: None,
        acts,
        clipboard: String::new(),
        empty: PanelEmpty::Folder,
    })
}

/// A 3DS card's row offers its actions under Options.
fn with_options(mut screen: BottomScreen) -> BottomScreen {
    if let Bottom::FilePanel(panel) = &mut screen.body {
        panel.acts = Acts::Options;
    }
    screen
}

/// The 3DS card's panel on the storage list.
fn card_panel(position: &str, has_nand_access: bool) -> BottomScreen {
    let item = FileInfo {
        kind: FileKind::GameCard,
        name: own(GAME),
        position: own(position),
        detail: own("3DS card · 0004000000086300 · USA"),
        facts: vec![fact("Product", "CTR-P-EGDE"), fact("Version", "1.5.0"), fact("Size", "1.3 GB")],
        preview: Some(icon(1)),
    };
    let (status, tone) = if has_nand_access { ("NAND access enabled", Tone::Bad) } else { ("", Tone::Bad) };
    files(panel(item, Some("Open"), status, tone, false))
}

/// A DS card: its banner and publisher, nothing to open.
fn ds_panel() -> BottomScreen {
    let item = FileInfo {
        kind: FileKind::GameCard,
        name: own("Gem Hunt Gold"),
        position: own("2 of 3"),
        detail: own("DS card"),
        facts: vec![fact("Publisher", "Nintendo")],
        preview: Some(icon(2)),
    };
    files(panel(item, None, "", Tone::Bad, false))
}

fn top_folder() -> TopScreen {
    let rows = vec![row(Folder, "RomFS", "6 items"), row(Folder, "Save data", "2 items")];
    let hints = vec![hint(Key::A, "Open"), hint(Key::B, "Back")];
    files_top(status(), list(&["Game card"], "2 items · Name ↑", rows, 0), hints)
}

fn top_panel() -> BottomScreen {
    let item = FileInfo {
        kind: Folder,
        name: own("RomFS"),
        position: own("1 of 2"),
        detail: own("Folder"),
        facts: vec![fact("Contains", "6 items")],
        preview: None,
    };
    files(panel(item, Some("Open"), "Read-only", Tone::Muted, true))
}

fn save_folder() -> TopScreen {
    let rows = vec![row(Other, SAVE, "563 KB"), row(Other, "secure_value.bin", "8 B")];
    let list = list(&["Game card", "Save data"], "2 items · Name ↑", rows, 0);
    files_top(status(), list, vec![hint(Key::B, "Back")])
}

fn save_panel() -> BottomScreen {
    let item = FileInfo {
        kind: Other,
        name: own(SAVE),
        position: own("1 of 2"),
        detail: own("563 KB"),
        facts: Vec::new(),
        preview: None,
    };
    files(panel(item, None, "Read-only", Tone::Muted, true))
}

/// The storage list under a card prompt.
fn shelf_under(hints: Vec<Hint>) -> TopScreen {
    let mut top = shelf(false, GAME);
    top.hints = hints;
    if let Top::Files(list) = &mut top.body {
        list.focus = Focus::Item;
    }
    top
}

fn cell(label: &str) -> Cell {
    Cell { label: own(label), value: own("--"), is_enabled: true, is_current: false, opens_more: true, switch: None }
}

/// X on the card's row: its actions, sizes unknown.
fn actions() -> BottomScreen {
    let cells = ["Install", "Save as CCI", "Convert to CIA"].map(cell);
    let grid = Grid { title: own("Options"), note: own(GAME), columns: 1, cells: cells.into(), cursor: 0 };
    files(Bottom::Grid(grid))
}

/// The card's panel while its size is unknown.
fn closed_panel() -> BottomScreen {
    let mut screen = with_options(card_panel("2 of 3", false));
    if let Bottom::FilePanel(FilePanel { item: Some(item), .. }) = &mut screen.body {
        item.facts[2] = fact("Size", "--");
    }
    screen
}

/// The console keeps the game's data from apps.
fn unreadable(title: &str) -> BottomScreen {
    let lines = vec![
        Line::new(own("Apps cannot read this card's game data"), Tone::Plain),
        Line::new(own("Dump the card in GodMode9 first"), Tone::Muted),
    ];
    let prompt = Prompt {
        title_warning: None,
        title: own(title),
        subtitle: String::new(),
        name: own(GAME),
        lines,
        cancel: Command::new(Key::B, own("Back")),
        facts: Vec::new(),
        choices: Vec::new(),
        cursor: 0,
        alternative: None,
        icon: None,
        confirm: None,
        is_dangerous: false,
        hint: String::new(),
    };
    BottomScreen { prompt: Some(prompt.into()), ..closed_panel() }
}

/// The card's actions and refusals, by name.
pub fn card_refusal_bottoms() -> Vec<(&'static str, BottomScreen)> {
    vec![
        ("card-storage-closed", closed_panel()),
        ("card-actions", actions()),
        ("card-install-refused", unreadable("Cannot install")),
        ("card-save-refused", unreadable("Cannot save")),
        ("card-convert-refused", unreadable("Cannot convert")),
    ]
}

/// The top screens above them.
pub fn card_refusal_tops() -> Vec<(&'static str, TopScreen)> {
    vec![
        ("card-actions", shelf_under(vec![hint(Key::A, "Choose"), hint(Key::B, "Back")])),
        ("card-install-refused", shelf_under(vec![hint(Key::B, "Back")])),
    ]
}

/// Every top screen of the game card samples, by name.
pub fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![
        ("card-storage", shelf(false, GAME)),
        ("card-storage-all", shelf(true, GAME)),
        ("card-storage-ds", shelf(false, "Gem Hunt Gold")),
        ("card-folder", top_folder()),
        ("card-save", save_folder()),
    ]
}

/// Every touch screen of the game card samples, by name.
pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    vec![
        ("card-storage", with_options(card_panel("2 of 3", false))),
        ("card-storage-all", with_options(card_panel("4 of 5", true))),
        ("card-storage-ds", ds_panel()),
        ("card-folder", top_panel()),
        ("card-save", save_panel()),
        ("card-options", super::save_storage::read_only_options(SAVE)),
    ]
}
