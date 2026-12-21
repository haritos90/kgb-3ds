//! The folder chooser: Files' list above, its own buttons below.

use ui::lang::Label;
use ui::model::FileKind::Folder;
use ui::model::{
    Acts, Bottom, BottomScreen, FileEntry, FileInfo, FileList, FilePanel, Focus, Hint, Key, List, PanelEmpty, Storage,
    Tab, Tone, Top, TopScreen,
};

use super::super::{GB, own, status, text};

/// The card: free of total bytes.
const SD: (u64, u64) = ((76.4 * GB) as u64, 127_951_601_664);
/// The card's top, folders alone.
const ROOT: [(&str, &str); 6] = [
    ("3ds", "14 items"),
    ("DCIM", "2 items"),
    ("Nintendo 3DS", "1 item"),
    ("cias", "9 items"),
    ("music", "31 items"),
    ("roms", "4 items"),
];
/// Inside the app's folder.
const APP: [(&str, &str); 3] = [("logs", "6 items"), ("screenshots", "12 items"), ("undo", "0 items")];

/// The folder at `crumbs` holding `rows`, the cursor on `cursor`.
fn list(crumbs: &[&str], rows: &[(&str, &str)], cursor: usize) -> FileList {
    let entry = |(name, meta): &(&str, &str)| FileEntry {
        kind: Folder,
        name: own(name),
        meta: own(meta),
        date: String::new(),
        is_marked: false,
    };
    let rows: Vec<FileEntry> = rows.iter().map(entry).collect();
    let total = rows.len();
    let items = if total == 1 { own("1 item") } else { format!("{total} items") };
    FileList {
        search: String::new(),
        crumbs: crumbs.iter().map(|crumb| own(crumb)).collect(),
        summary: format!("{items} · Name ↑"),
        summary_tone: Tone::Muted,
        is_busy: false,
        storage: Some(Storage { free: SD.0, total: SD.1 }),
        focus: Focus::None,
        has_ticks: false,
        rows: List { cursor: (total > 0).then_some(cursor), rows, first: 0, total },
    }
}

/// A opens the cursor's folder; B goes up, or back.
fn top(list: FileList) -> TopScreen {
    let open = (!list.rows.rows.is_empty()).then(|| Hint::new(vec![Key::A], own("Open")));
    let hints = open.into_iter().chain([Hint::new(vec![Key::B], own("Back"))]).collect();
    TopScreen { status: status(), body: Top::Files(list), hints, has_tabs: true, screenshot: None, held: None }
}

/// The chooser's panel on the System tab, any folder.
fn bottom((name, items): (&str, &str), position: &str) -> BottomScreen {
    let item = (!name.is_empty()).then(|| FileInfo {
        kind: Folder,
        name: own(name),
        position: own(position),
        detail: own("Folder"),
        facts: vec![ui::model::Fact { label: own("Contains"), value: own(items), tone: Tone::Plain, mark: None }],
        preview: None,
    });
    let primary = item.is_some().then(|| text(Label::ControlOpen));
    let panel = FilePanel {
        is_searched: false,
        item,
        can_go_up: true,
        primary,
        is_primary_on: true,
        status: String::new(),
        status_tone: Tone::Muted,
        mini_player: None,
        acts: Acts::Choose,
        clipboard: String::new(),
        empty: PanelEmpty::Folder,
    };
    BottomScreen { tab: Tab::System, body: Bottom::FilePanel(panel), prompt: None, flow: None, held: None }
}

/// Every top screen of the chooser samples, by file name.
pub fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![
        ("chooser-root", top(list(&["SD card"], &ROOT, 0))),
        ("chooser-folder", top(list(&["SD card", "3ds", "kgb"], &APP, 1))),
        ("chooser-empty", top(list(&["SD card", "3ds", "kgb", "screenshots"], &[], 0))),
    ]
}

/// Every touch screen of the chooser samples, by file name.
pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    vec![
        ("chooser-root", bottom(ROOT[0], "1 of 6")),
        ("chooser-folder", bottom(APP[1], "2 of 3")),
        ("chooser-empty", bottom(("", ""), "")),
    ]
}
