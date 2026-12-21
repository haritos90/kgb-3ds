//! The Debug samples: rows, Pacing and value lists.

use ui::model::{
    Bottom, BottomScreen, DebugInfo, Key, Menu, MenuRow, Opens, Picker, Place, Speed, Status, Tab, Tone, Top, TopScreen,
};
use ui::screens::{MENU_WINDOW, PICKER_WINDOW};

use super::{hints, own, pairs, picking, status, top};

fn row(name: &str, value: &str, tone: Tone, opens: Opens) -> MenuRow {
    MenuRow { name: own(name), value: own(value), note: String::new(), tone, opens, is_enabled: tone != Tone::Heading }
}

/// A row's height and gap.
const PITCH: i32 = 28;

fn rows() -> Vec<MenuRow> {
    let head = [
        row("Monitor", "", Tone::Muted, Opens::Page),
        row("Diagnostics", "", Tone::Muted, Opens::Page),
        row("Button test", "", Tone::Muted, Opens::Page),
        row("Font test", "", Tone::Muted, Opens::Page),
        row("Clocks", "", Tone::Muted, Opens::Page),
        row("Screenshot", "", Tone::Muted, Opens::Nothing),
    ];
    head.into_iter().chain(pacing()).collect()
}

fn pacing() -> [MenuRow; 6] {
    [
        row("Pacing", "Resets at restart", Tone::Heading, Opens::Nothing),
        row("Read size", "32 KiB", Tone::Accent, Opens::List),
        row("Write size", "64 KiB", Tone::Accent, Opens::List),
        row("Read pause", "4 ms", Tone::Accent, Opens::List),
        row("Write pause", "4 ms", Tone::Accent, Opens::List),
        row("Socket buffer", "48 KiB", Tone::Accent, Opens::List),
    ]
}

/// The page from row `first`, the cursor on row `cursor`.
fn page(first: usize, cursor: usize, picker: Option<Picker>) -> BottomScreen {
    let all = rows();
    let total = all.len();
    let mut place = Place::default();
    place.scroll(Some(first as i32 * PITCH), total, MENU_WINDOW);
    place.jump(cursor, total, MENU_WINDOW);
    let menu = Menu {
        title: own("Debug"),
        note: String::new(),
        has_back: true,
        rows: place.list(total, MENU_WINDOW, |i| all[i].clone()),
        shift: place.shift(total, MENU_WINDOW),
        actions: Vec::new(),
        header: None,
        picker,
    };
    BottomScreen { tab: Tab::System, body: Bottom::Menu(menu), prompt: None, flow: None, held: None }
}

/// Values open on the one in use; default one flagged.
fn picker(title: &str, options: &[&str], selected: usize, default: usize) -> Picker {
    let place = Place::at(selected, options.len(), PICKER_WINDOW);
    Picker {
        title: own(title),
        options: options.iter().map(|option| own(option)).collect(),
        selected: Some(selected),
        default: Some(default),
        cursor: place.cursor(),
        offset: place.offset(),
        samples: Vec::new(),
    }
}

/// Every touch screen of the Debug samples, by file name.
pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let sizes = ["4 KiB", "8 KiB", "16 KiB", "32 KiB", "64 KiB", "128 KiB"];
    let sockets = ["System", "16 KiB", "32 KiB", "48 KiB", "64 KiB"];
    let pauses = ["0 ms", "1 ms", "2 ms", "4 ms", "8 ms", "12 ms", "16 ms", "20 ms"];
    vec![
        ("debug", page(0, 0, None)),
        ("debug-screenshot", page(0, 5, None)),
        ("debug-pacing", page(6, 7, None)),
        ("debug-pause", page(6, 9, None)),
        ("debug-read-size", page(6, 7, Some(picker("Read size", &sizes, 3, 3)))),
        ("debug-socket-buffer", page(6, 11, Some(picker("Socket buffer", &sockets, 3, 3)))),
        ("debug-pause-list", page(6, 9, Some(picker("Read pause", &pauses, 3, 3)))),
    ]
}

fn debug_top() -> TopScreen {
    let body = DebugInfo {
        tests: vec![
            Speed { label: own("Upload"), value: own("1.2"), unit: own("MB/s") },
            Speed { label: own("Download"), value: own("1.5"), unit: own("MB/s") },
        ],
        note: own("16 MB · 14:02"),
        facts: pairs(&[
            ("Receive buffer", "64 KiB"),
            ("Send buffer", "64 KiB"),
            ("Free memory", "41.3 MB"),
            ("Reads per MB", "310"),
            ("Read waits", "12%"),
            ("SD time", "27%"),
        ]),
    };
    let list: &[(&[Key], &str)] = &[(&[Key::A], "Open"), (&[Key::B], "Back")];
    TopScreen { status: Status { is_debug: true, ..status() }, ..top(Top::Debug(body), list) }
}

/// The bottom line on a row that opens values.
fn choosing(screen: TopScreen) -> TopScreen {
    TopScreen { hints: hints(&[(&[Key::A], "Choose"), (&[Key::B], "Back")]), ..screen }
}

/// The bottom line on the Screenshot row.
fn saving(screen: TopScreen) -> TopScreen {
    TopScreen { hints: hints(&[(&[Key::A], "Save"), (&[Key::B], "Back")]), ..screen }
}

/// Every top screen of the Debug samples, by file name.
pub fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![
        ("debug", debug_top()),
        ("debug-screenshot", saving(debug_top())),
        ("debug-pacing", choosing(debug_top())),
        ("debug-read-size", picking(debug_top())),
        ("debug-socket-buffer", picking(debug_top())),
        ("debug-pause-list", picking(debug_top())),
    ]
}
