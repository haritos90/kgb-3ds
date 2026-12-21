//! The NAND samples: access, the PIN pad, key sequences.

use std::sync::Arc;

use ui::model::FileKind::{Folder, Other};
use ui::model::{
    Acts, Bottom, BottomScreen, Command, Fact, FileEntry, FileInfo, FileKind, FileList, FilePanel, Focus, Hint, Key,
    KeySequence, Line, List, PanelEmpty, PinPad, Prompt, SettingHelp, Status, Storage, Tab, Tone, Top, TopScreen,
    Unlock,
};

use super::dates;
use super::settings::{DEBUG_OPTIONS, NAND, NAND_PIN, restart_help};
use super::{own, status};

const WARNING: &str = "Changes to NAND can stop the console from starting";
const TITLE_DATA_WARNING: &str = "Titles and saves on the SD card can stop working";
const CONTINUE: &str = "I understand, continue";
const CHANGE: &str = "Delete movable.sed";
const UNIQUE: &str = "Unique to this console";
const KEYS: [Key; 6] = [Key::Up, Key::A, Key::Right, Key::X, Key::Down, Key::Y];

/// The bar while NAND access is on.
fn nand_status() -> Status {
    Status { is_debug: true, has_nand_access: true, ..status() }
}

/// A warning that only `key` lets through.
fn warning(title: &str, name: &str, (line, tone): (&str, Tone), (key, confirm): (Key, &str)) -> Prompt {
    Prompt {
        title_warning: None,
        subtitle: String::new(),
        title: own(title),
        name: own(name),
        lines: vec![Line::new(own(line), tone)],
        cancel: Command::new(Key::B, own("Go back")),
        facts: Vec::new(),
        choices: Vec::new(),
        cursor: 0,
        alternative: None,
        icon: None,
        confirm: Some(Command::new(key, own(confirm))),
        is_dangerous: true,
        hint: String::new(),
    }
}

/// The strip naming a prompt's own keys.
fn prompt_line<const N: usize>(line: [(Key, &str); N]) -> Vec<Hint> {
    line.map(|(key, label)| Hint::new(vec![key], own(label))).to_vec()
}

/// The card of a Debug row; `last` is none.
fn debug_card(name: &str, preview: &str, default: Option<&str>) -> TopScreen {
    let help = super::settings::help("Debug", name, preview);
    super::settings::switch_card(SettingHelp { default: default.map(own), ..help })
}

/// NAND access's card, which names the restart group.
fn nand_card() -> TopScreen {
    super::settings::switch_card(restart_help("NAND access", "off"))
}

/// The NAND PIN's card while NAND access is off.
fn nand_pin_off_top() -> TopScreen {
    let help = super::settings::help("Debug", "New NAND PIN", "");
    super::settings::greyed_card(super::settings::needing(help, NAND))
}

/// The card while the enable prompt is open.
fn enabling_top() -> TopScreen {
    let hints = prompt_line([(Key::B, "Go back")]);
    TopScreen { hints, ..nand_card() }
}

/// The Settings page on `cursor`, with the Debug rows' values.
fn settings_at(cursor: usize, debug: [&str; 3], prompt: Option<Prompt>) -> BottomScreen {
    BottomScreen { prompt: prompt.map(Arc::new), ..super::settings::debug_rows(cursor, debug) }
}

fn shelf_row(kind: FileKind, name: &str, room: &str) -> FileEntry {
    FileEntry { kind, name: own(name), meta: own(room), date: String::new(), is_marked: false }
}

fn files_top(list: FileList) -> TopScreen {
    TopScreen {
        status: nand_status(),
        hints: super::browse::line(&list),
        body: Top::Files(list),
        has_tabs: true,
        screenshot: None,
        held: None,
    }
}

fn storage_top() -> TopScreen {
    let rows = vec![
        shelf_row(FileKind::Card, "SD card", "76.4 GB free of 119 GB"),
        shelf_row(FileKind::Nand, "CTR NAND", "613 MB free of 1.2 GB"),
        shelf_row(FileKind::Nand, "TWL NAND", "98 MB free of 143 MB"),
        shelf_row(FileKind::GameCard, "Save data", "3 games"),
    ];
    files_top(FileList {
        search: String::new(),
        crumbs: vec![own("Storage")],
        summary: own("4 items"),
        summary_tone: Tone::Muted,
        is_busy: false,
        storage: None,
        focus: Focus::None,
        has_ticks: true,
        rows: List { rows, cursor: Some(1), first: 0, total: 4 },
    })
}

fn nand_folder_top() -> TopScreen {
    let file = |name: &str, size: &str, is_marked: bool| FileEntry {
        kind: Other,
        name: own(name),
        meta: own(size),
        date: String::new(),
        is_marked,
    };
    let rows = vec![
        file("LocalFriendCodeSeed_B", "272 B", false),
        file("SecureInfo_A", "273 B", false),
        file("movable.sed", "320 B", true),
        file("rand_seed", "1 KB", false),
    ];
    files_top(FileList {
        search: String::new(),
        crumbs: vec![own("CTR NAND"), own("rw"), own("sys")],
        summary: own("1 selected · 320 B"),
        summary_tone: Tone::Accent,
        is_busy: false,
        storage: Some(Storage { free: 613 << 20, total: 1_288_490_189 }),
        focus: Focus::None,
        has_ticks: true,
        rows: List { rows, cursor: Some(2), first: 0, total: 4 },
    })
}

fn fact(label: &str, value: &str) -> Fact {
    Fact { label: own(label), value: own(value), tone: Tone::Plain, mark: None }
}

fn nand_panel(item: FileInfo, can_go_up: bool, primary: &str, can_act: bool) -> FilePanel {
    FilePanel {
        is_searched: false,
        item: Some(item),
        can_go_up,
        primary: Some(own(primary)),
        is_primary_on: true,
        status: own("NAND access enabled"),
        status_tone: Tone::Bad,
        mini_player: None,
        acts: if can_act { Acts::All } else { Acts::None },
        clipboard: own("FBI.cia · copy"),
        empty: PanelEmpty::Folder,
    }
}

fn storage_panel() -> Bottom {
    let item = FileInfo {
        kind: FileKind::Nand,
        name: own("CTR NAND"),
        position: own("2 of 4"),
        detail: own("System memory"),
        facts: vec![fact("Free", "613 MB"), fact("Total", "1.2 GB")],
        preview: None,
    };
    Bottom::FilePanel(nand_panel(item, false, "Open", false))
}

/// TWL NAND whose archive would not open.
fn closed_panel() -> Bottom {
    let item = FileInfo {
        kind: FileKind::Nand,
        name: own("TWL NAND"),
        position: own("3 of 4"),
        detail: own("DSiWare memory"),
        facts: Vec::new(),
        preview: None,
    };
    Bottom::FilePanel(FilePanel { primary: None, ..nand_panel(item, false, "Open", false) })
}

fn folder_panel() -> Bottom {
    let item = FileInfo {
        kind: Other,
        name: own("movable.sed"),
        position: own("3 of 4"),
        detail: dates::with("320 B · {2026-11-26}, 13:12"),
        facts: Vec::new(),
        preview: None,
    };
    Bottom::FilePanel(nand_panel(item, true, "View", true))
}

fn files(body: Bottom, prompt: Option<Prompt>) -> BottomScreen {
    BottomScreen { tab: Tab::Files, body, prompt: prompt.map(Arc::new), flow: None, held: None }
}

/// The folder under a pad or sequence; `action` names A.
fn unlocking_top(action: &str) -> TopScreen {
    TopScreen { hints: super::hints(&[(&[Key::A], action), (&[Key::B], "Cancel")]), ..nand_folder_top() }
}

fn pad(typed: &str, cursor: usize, is_wrong: bool) -> BottomScreen {
    files(
        Bottom::Unlock(Unlock::Pin(PinPad { typed: own(typed), cursor, is_wrong, ..PinPad::new(own(CHANGE), 6) })),
        None,
    )
}

fn sequence(change: &str, (reason, tone): (&str, Tone), keys: &[Key], (done, is_wrong): (usize, bool)) -> BottomScreen {
    let keys = keys.to_vec();
    let sequence = KeySequence { change: own(change), reason: own(reason), tone, keys, done, is_wrong };
    files(Bottom::Unlock(Unlock::Sequence(sequence)), None)
}

fn sd_folder(name: &str, items: &str) -> FileEntry {
    FileEntry { kind: Folder, name: own(name), meta: own(items), date: String::new(), is_marked: false }
}

/// The card's root with its title data at the cursor.
fn title_data_top() -> TopScreen {
    let rows = vec![sd_folder("3ds", "14 items"), sd_folder("Nintendo 3DS", "2 items"), sd_folder("luma", "3 items")];
    let list = FileList {
        search: String::new(),
        crumbs: vec![own("SD card")],
        summary: own("3 items"),
        summary_tone: Tone::Muted,
        is_busy: false,
        storage: Some(Storage { free: 82_033_871_257, total: 127_775_277_056 }),
        focus: Focus::None,
        has_ticks: true,
        rows: List { rows, cursor: Some(1), first: 0, total: 3 },
    };
    let hints = prompt_line([(Key::B, "Go back")]);
    TopScreen { status: status(), hints, body: Top::Files(list), has_tabs: true, screenshot: None, held: None }
}

fn title_data_panel() -> Bottom {
    let item = FileInfo {
        kind: Folder,
        name: own("Nintendo 3DS"),
        position: own("2 of 3"),
        detail: dates::with("{2026-11-26}, 13:12"),
        facts: Vec::new(),
        preview: None,
    };
    let panel = FilePanel {
        is_searched: false,
        item: Some(item),
        can_go_up: false,
        primary: Some(own("Open")),
        is_primary_on: true,
        status: String::new(),
        status_tone: Tone::Muted,
        mini_player: None,
        acts: Acts::All,
        clipboard: String::new(),
        empty: PanelEmpty::Folder,
    };
    Bottom::FilePanel(panel)
}

/// Every top screen of the NAND samples, by file name.
pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let pin = TopScreen {
        status: nand_status(),
        hints: super::hints(&[(&[Key::A], "Change"), (&[Key::B], "Apply")]),
        ..debug_card("New NAND PIN", "246 810", None)
    };
    vec![
        ("settings-debug", debug_card("Debug options", "off", None)),
        ("settings-debug-on", debug_card("Debug options", "on", None)),
        ("settings-nand", nand_card()),
        ("settings-nand-pin", pin),
        ("settings-nand-pin-off", nand_pin_off_top()),
        ("nand-enable", enabling_top()),
        ("storage", storage_top()),
        ("nand-folder", nand_folder_top()),
        ("nand-pin", unlocking_top("Press")),
        ("nand-sequence", unlocking_top("Sequence")),
        ("title-data", title_data_top()),
    ]
}

/// Every touch screen of the NAND samples, by file name.
pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let enable = warning("Enable NAND access?", "", (WARNING, Tone::Bad), (Key::Y, "I understand, enable"));
    let title_data =
        warning("Change title data?", "Delete Nintendo 3DS", (TITLE_DATA_WARNING, Tone::Warn), (Key::Y, CONTINUE));
    let named = "SecureInfo_A · Unique to this console";
    let twl = ("DSi system file", Tone::Warn);
    vec![
        ("settings-debug", settings_at(DEBUG_OPTIONS, ["off", "off", ""], None)),
        ("settings-debug-on", settings_at(DEBUG_OPTIONS, ["on", "off", ""], None)),
        ("settings-nand", settings_at(NAND, ["on", "off", ""], None)),
        ("settings-nand-pin", settings_at(NAND_PIN, ["on", "on", "246810"], None)),
        ("settings-nand-pin-off", settings_at(NAND_PIN, ["on", "off", ""], None)),
        ("nand-enable", settings_at(NAND, ["on", "off", ""], Some(enable))),
        ("storage", files(storage_panel(), None)),
        ("storage-closed", files(closed_panel(), None)),
        ("nand-folder", files(folder_panel(), None)),
        ("nand-pin", pad("", 0, false)),
        ("nand-pin-typed", pad("2468", 4, false)),
        ("nand-pin-wrong", pad("", 11, true)),
        ("nand-sequence", sequence(CHANGE, (UNIQUE, Tone::Bad), &KEYS, (0, false))),
        ("nand-sequence-half", sequence("Delete 3 items", (named, Tone::Bad), &KEYS, (3, false))),
        ("nand-sequence-wrong", sequence(CHANGE, (UNIQUE, Tone::Bad), &KEYS, (0, true))),
        ("nand-sequence-twl", sequence("Delete TWLFontTable.dat", twl, &KEYS[..5], (1, false))),
        ("title-data", files(title_data_panel(), Some(title_data))),
    ]
}
