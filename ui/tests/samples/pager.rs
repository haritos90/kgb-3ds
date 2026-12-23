//! Rows on the top screen: text files, title properties.

use ui::lang::Label;
use ui::model::{Bottom, BottomScreen, Command, FileKind, Key, List, Pager, Tab, TextPage, Top, TopScreen};
use ui::screens::{TEXT_ROWS, TEXT_WINDOW, text_rows};

use super::texts::text;
use super::{hints, own, status};

/// A text file named too long for one line.
const LONG_TEXT: &str = "Wide words keep going Wide words keep going Wide words keep going.txt";

/// A TWL NAND log; one line overflows a row.
pub const LOG: &str = "[2026/11/25 13:58:02] boot: TWL firmware 1.4.5
[2026/11/25 13:58:02] launcher: title 00030004484E4741 started
\tsave: 00000001.sav opened read only
[2026/11/25 13:58:41] wlan: connected to access point Home Wi-Fi on channel 6 with WPA2 after 3 retries and a scan of 14 networks
[2026/11/25 13:59:10] nand: 98 MB free of 143 MB

[2026/11/25 14:16:22] shop: ticket 0004000E00126300 checked
[2026/11/25 14:16:25] shop: download queued
[2026/11/25 14:16:31] error: 0xC8A0CFEF while writing /title/0004000e/00126300/content/00000000.app
[2026/11/25 14:17:02] power: battery 53 percent
[2026/11/25 14:18:05] wlan: disconnected
[2026/11/25 14:20:11] wlan: connected
[2026/11/25 14:21:48] launcher: title 0004000000126300 started
[2026/11/25 14:22:00] power: sleep
[2026/11/25 14:31:17] power: wake
[2026/11/25 14:31:18] wlan: connected";

/// The rows of `text` from `first`, as the app slices.
fn window(text: &str, first: usize) -> List<String> {
    rows_from(text, first, TEXT_ROWS)
}

/// `count` rows of `text` from `first`.
fn rows_from(text: &str, first: usize, count: usize) -> List<String> {
    let body = text.replace('\t', "    ");
    let rows = text_rows(&body);
    let shown = rows.iter().skip(first).take(count);
    List {
        rows: shown.map(|row| body[row.start as usize..row.end as usize].to_string()).collect(),
        cursor: None,
        first,
        total: rows.len(),
    }
}

fn back() -> Vec<ui::model::Hint> {
    hints(&[(&[Key::B], "Back")])
}

fn text_top(rows: List<String>, empty: &str) -> TopScreen {
    text_top_shifted(rows, 0, empty)
}

fn text_top_shifted(rows: List<String>, shift: i32, empty: &str) -> TopScreen {
    let body = Top::Text(TextPage { rows, shift, empty: own(empty) });
    TopScreen { status: status(), body, hints: back(), has_tabs: true, screenshot: None, held: None }
}

fn reader(name: &str, detail: &str, (first, shown, total): (usize, usize, usize)) -> BottomScreen {
    reader_shifted(name, detail, (first, shown, total), 0)
}

fn reader_shifted(name: &str, detail: &str, (first, shown, total): (usize, usize, usize), shift: i32) -> BottomScreen {
    let body = Pager {
        window: TEXT_WINDOW,
        shift,
        head: own("Text"),
        name: own(name),
        detail: own(detail),
        icon: None,
        kind: FileKind::Text,
        first,
        shown,
        total,
        header: Some(Command::new(Key::Y, text(Label::ControlReader))),
        more: None,
    };
    BottomScreen { tab: Tab::Files, body: Bottom::Pager(body), prompt: None, flow: None, held: None }
}

/// The text viewer's top screens.
pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let long = format!("{LONG_TEXT}\n{}", "Wide words keep going ".repeat(30));
    vec![
        ("browse-text", text_top(window(LOG, 0), "No text")),
        ("browse-text-end", text_top(window(LOG, window(LOG, 0).total - TEXT_ROWS), "No text")),
        ("browse-text-loading", text_top(List { rows: Vec::new(), cursor: None, first: 0, total: 0 }, "Loading")),
        ("browse-text-long", text_top(window(&long, 0), "No text")),
        ("browse-text-part", text_top_shifted(rows_from(LOG, 2, TEXT_ROWS + 1), 7, "No text")),
    ]
}

/// The text viewer's touch screens.
pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let total = window(LOG, 0).total;
    vec![
        ("browse-text", reader("inspect.log", "LOG file · 1.2 KB", (0, TEXT_ROWS, total))),
        ("browse-text-end", reader("inspect.log", "LOG file · 1.2 KB", (total - TEXT_ROWS, TEXT_ROWS, total))),
        ("browse-text-cut", reader("inspect.log", "LOG file · 1.4 MB · First 256.0 KB", (0, TEXT_ROWS, 4096))),
        ("browse-text-part", reader_shifted("inspect.log", "LOG file · 1.2 KB", (2, TEXT_ROWS, total), 7)),
        ("browse-text-loading", reader("inspect.log", "LOG file · 1.2 KB", (0, 0, 0))),
        ("browse-text-long", reader(LONG_TEXT, "TXT file · 1023.9 MB · First 256.0 KB", (0, TEXT_ROWS, 9999))),
    ]
}
