//! Converting a cartridge image: its page and the list above.

use ui::model::FileKind::{Folder, Package};
use ui::model::{BottomScreen, Cell, FileEntry, FileList, Focus, Hint, Key, List, Storage, Tone, Top, TopScreen};

use super::browse_bottom::grid;
use super::{GB, own, status};

pub const IMAGE: &str = "Dash Karts 7 (Europe).3ds";
const FOLDER: &str = "/roms/3ds";

fn cell(label: &str, value: &str, opens_more: bool) -> Cell {
    Cell { label: own(label), value: own(value), is_enabled: true, is_current: false, opens_more, switch: None }
}

/// The page as the app builds it.
pub(super) fn page(folder: &str, name: &str, size: &str, cursor: usize) -> BottomScreen {
    let cells = vec![
        cell("Folder", folder, true),
        cell("Name", name, true),
        cell("Convert", size, false),
        cell("Install directly", "SD card", false),
    ];
    grid("Convert to CIA", IMAGE, 1, cells, cursor)
}

/// Every touch screen of converting, by file name.
pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let far = "/roms/3ds/Nintendo 3DS cartridges dumped with GodMode9 in November 2026";
    let long = "The Harbor Lights Lantern of Dusk 3D Master Voyage Collector's Edition.cia";
    vec![
        ("convert-page", page(FOLDER, "Dash Karts 7.cia", "1.0 GB", 0)),
        ("convert-page-install", page(FOLDER, "Dash Karts 7.cia", "1.0 GB", 3)),
        ("convert-page-long", page(far, long, "3.9 GB", 1)),
    ]
}

/// The folder of images, the cursor on Dash Karts 7.
fn list(focus: Focus) -> FileList {
    let entry = |(kind, name, meta): (ui::model::FileKind, &str, &str)| FileEntry {
        kind,
        name: own(name),
        meta: own(meta),
        date: String::new(),
        is_marked: false,
    };
    let rows: Vec<FileEntry> = [
        (Folder, "saves", "4 items"),
        (Package, "Island Villa - New Day (Europe).3ds", "1.9 GB"),
        (Package, IMAGE, "1.0 GB"),
        (Package, "Dash Karts 7.cia", "1.0 GB"),
        (Package, "Gem Hunt Y (Europe).cci", "1.7 GB"),
    ]
    .into_iter()
    .map(entry)
    .collect();
    FileList {
        search: String::new(),
        crumbs: ["SD card", "roms", "3ds"].iter().map(|crumb| own(crumb)).collect(),
        summary: own("5 items · Name ↑"),
        summary_tone: Tone::Muted,
        is_busy: false,
        storage: Some(Storage { free: (31.2 * GB) as u64, total: 63_864_569_856 }),
        focus,
        has_ticks: true,
        rows: List { cursor: Some(2), total: rows.len(), rows, first: 0 },
    }
}

fn top(focus: Focus, action: &str) -> TopScreen {
    let hints = [(Key::A, action), (Key::B, "Back")].into_iter().map(|(key, label)| Hint::new(vec![key], own(label)));
    TopScreen {
        status: status(),
        hints: hints.collect(),
        body: Top::Files(list(focus)),
        has_tabs: true,
        screenshot: None,
        held: None,
    }
}

/// The list on an image, and with its page open.
pub fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![("convert", top(Focus::None, "To CIA")), ("convert-page", top(Focus::Item, "Choose"))]
}
