//! The log, on both screens.

use ui::lang::Label;
use ui::model::{
    Bottom, BottomScreen, Key, List, LogLine, LogLines, LogPage, ReaderRow, ReaderSize, Tab, Tone, Top, TopScreen,
};
use ui::screens::LogRows;

use super::reader::{END, screens, seam};

use super::texts::language;
use super::{own, top};

/// Time, translation, values and tone of a line.
pub type Row = (&'static str, Label, &'static [&'static str], Tone);

const BIG_FILE: &str = "/cias/Quarry Hunters 4 Ultimate (USA) (Rev 1) [Decrypted].cia";
const FAILED: &[&str] = &["update.cia", "16.0 MB", "insufficient SD space"];

pub const LOG: &[Row] = &[
    ("13:58:02", Label::LogListening, &["80"], Tone::Plain),
    ("13:58:41", Label::LogDeviceConnected, &["Desk-Laptop 192.168.1.20"], Tone::Plain),
    ("13:59:10", Label::LogFileUploaded, &[BIG_FILE, "1.9 GB 1.84 MB/s"], Tone::Good),
    ("14:16:22", Label::LogInstallDone, &["Quarry Hunters 4 Ultimate", "1.9 GB"], Tone::Good),
    ("14:16:25", Label::LogInstallQueued, &["update.cia"], Tone::Plain),
    ("14:16:31", Label::LogInstallFailed, FAILED, Tone::Bad),
    ("14:17:02", Label::LogFileDownloaded, &["/luma/config.ini", "2.1 KB"], Tone::Good),
    ("14:18:05", Label::LogDeviceLeft, &["Desk-Laptop 192.168.1.20"], Tone::Plain),
    ("14:20:11", Label::LogDeviceConnected, &["Spare-Phone 192.168.1.31"], Tone::Plain),
    ("14:21:48", Label::LogLogSaved, &["/3ds/kgb/logs/log-20261125-140211.txt"], Tone::Good),
    ("14:22:00", Label::LogUpdateRestarting, &[], Tone::Good),
];

/// One line of each tone, for the colours.
pub const TYPES: &[Row] = &[
    ("14:30:01", Label::LogListening, &["80"], Tone::Plain),
    ("14:30:05", Label::LogFileUploaded, &["/cias/update.cia", "4.2 MB 1.84 MB/s"], Tone::Good),
    ("14:30:09", Label::LogWifiSignalLow, &["Home"], Tone::Warn),
    ("14:30:12", Label::LogInstallFailed, FAILED, Tone::Bad),
];

/// Console log lines with NAND PIN entries.
pub const NAND_PIN_LOG: &[Row] = &[
    ("14:30:01", Label::LogWifiConnected, &["Home"], Tone::Plain),
    ("14:30:02", Label::LogListening, &["80"], Tone::Plain),
    ("14:30:02", Label::LogSignInHint, &[], Tone::Plain),
    ("14:30:02", Label::LogDebugStated, &[], Tone::Warn),
    ("14:30:02", Label::LogNandAccessStated, &[], Tone::Warn),
    ("14:30:02", Label::LogNandPin, &["246 810"], Tone::Warn),
    ("14:30:02", Label::LogScreensOffAfter, &["5 min"], Tone::Plain),
    ("14:31:15", Label::LogDeviceConnected, &["Desk-Laptop 192.168.1.20"], Tone::Plain),
    ("14:32:04", Label::LogNandPin, &["975 310"], Tone::Warn),
    ("14:33:10", Label::LogLogSaved, &["/3ds/kgb/logs/log-20261125-143310.txt"], Tone::Good),
];

/// Console log screen with NAND access active in status bar.
pub fn nand_pin_top() -> TopScreen {
    let mut screen = top_screen(NAND_PIN_LOG, 0, NAND_PIN_LOG.len());
    screen.status.is_debug = true;
    screen.status.has_nand_access = true;
    screen
}

pub fn lines(rows: &[Row]) -> Vec<LogLine> {
    let line = |&(time, label, values, tone): &Row| LogLine {
        time: time.into(),
        label,
        values: values.iter().map(ToString::to_string).collect(),
        count: None,
        tone,
        is_console_only: label == Label::LogNandPin,
    };
    rows.iter().map(line).collect()
}

pub fn top_screen(rows: &[Row], first: usize, total: usize) -> TopScreen {
    scrolled_top(lines(rows), first, total, 0)
}

/// The log `shift` pixels past line `first`, part lines showing.
pub fn scrolled_top(rows: Vec<LogLine>, first: usize, total: usize, shift: i32) -> TopScreen {
    let rows = LogLines { lines: List { rows, cursor: None, first, total }, shift };
    let keys: &[(&[Key], &str)] = &[
        (&[Key::Up, Key::Down], "Scroll"),
        (&[Key::Left, Key::Right], "Page"),
        (&[Key::X], "Save"),
        (&[Key::B], "Back"),
    ];
    top(Top::Log(rows), keys)
}

pub fn bottom_screen(first: usize, shown: usize, total: usize, saved: &str) -> BottomScreen {
    scrolled_bottom(first, shown, total, 0, saved)
}

pub fn scrolled_bottom(first: usize, shown: usize, total: usize, shift: i32, saved: &str) -> BottomScreen {
    let page = LogPage { first, shown, total, shift, saved: own(saved) };
    BottomScreen { tab: Tab::System, body: Bottom::Log(page), prompt: None, flow: None, held: None }
}

/// The log five times over, every type, at `size`.
pub fn reader_log(size: ReaderSize) -> LogRows {
    let mut rows = LogRows::new(size);
    let all = LOG.iter().chain(TYPES).cycle().take(5 * (LOG.len() + TYPES.len()));
    let shown: Vec<Row> = all.copied().collect();
    lines(&shown).iter().for_each(|line| rows.push(line, language()));
    rows
}

/// Every row of the log at `size`.
pub fn reader_rows(size: ReaderSize) -> Vec<ReaderRow> {
    let rows = reader_log(size);
    (0..rows.total()).map(|i| rows.row(i)).collect()
}

/// The log at `size` and `offset`, or on the seam.
fn log_page(size: ReaderSize, offset: Option<i32>) -> (TopScreen, BottomScreen) {
    let rows = reader_rows(size);
    let is_rest = |i: usize| matches!(rows.get(i + 1), Some(ReaderRow::Logged { time, .. }) if time.is_empty());
    let offset = offset.unwrap_or_else(|| seam(rows.len(), size, is_rest));
    screens(&rows, (offset, size), Tab::System)
}

/// The log in the reader: start, seam, end, other sizes.
pub fn reader_pages() -> Vec<(&'static str, (TopScreen, BottomScreen))> {
    let medium = ReaderSize::Medium;
    vec![
        ("reader-log-start", log_page(medium, Some(0))),
        ("reader-log-mid", log_page(medium, None)),
        ("reader-log-end", log_page(medium, Some(END))),
        ("reader-log-smallest", log_page(ReaderSize::Smallest, None)),
        ("reader-log-smaller", log_page(ReaderSize::Smaller, None)),
        ("reader-log-small", log_page(ReaderSize::Small, None)),
        ("reader-log-large", log_page(ReaderSize::Large, None)),
        ("reader-log-larger", log_page(ReaderSize::Larger, None)),
        ("reader-log-largest", log_page(ReaderSize::Largest, None)),
    ]
}
