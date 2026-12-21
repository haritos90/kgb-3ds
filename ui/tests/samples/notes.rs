//! Release notes down both screens: short, long, after an update.

use server::changes::{self, Section};
use ui::lang::Label;
use ui::model::{BottomScreen, ReaderRow, ReaderSize, Release, Tab, TopScreen};
use ui::screens::{NoteText, Paragraph, paragraphs};

use super::reader::{END, screens, seam};
use super::texts::fill;

/// The update the sample after an update comes from.
pub const FROM: &str = "0.29.12";

/// Notes that end on the top screen.
const SHORT: [Release; 1] = [Release {
    version: "0.29.16",
    notes: &["Release notes read down both screens, scrolled by the pad and by touch", "System lists Release notes"],
}];

/// Notes holding Markdown's code marks, drawn without them.
const MARKED: [Release; 1] = [Release {
    version: "0.34.12",
    notes: &[
        "Files: Launch on a `.nds` game on the SD card starts it the same way",
        "The app is now named KGB: on the HOME Menu, the top screen, the web page and in its files (`kgb.cia`, `kgb.3dsx`)",
        "The web page answers at `http://kgb.local`",
    ],
}];

/// Long notes in fixed words; the seam falls on text.
const LONG: [Release; 3] = [
    Release {
        version: "0.29.10",
        notes: &[
            "Starting, stopping and restarting the server no longer holds up the screens",
            "Several uploads at once share one memory budget sized from the console's free memory",
            "Two settings changed at the same moment no longer lose one another",
            "An idle connection that is kept open is closed after a bound; a stalled request ends the same way everywhere",
            "The sign-in redirect and the timeout replies carry their proper status texts",
        ],
    },
    Release {
        version: "0.29.9",
        notes: &[
            "Log lines follow one pattern, such as \"INSTALL update.cia 16.0 MB: insufficient SD space\"",
            "Failed work names its real cause in Activity and in the log: installs, file actions, update checks",
            "The prompt for an archive that cannot be extracted names the cause and the way out",
            "A device that leaves in the middle of a transfer is logged as LEFT, not as a failure",
            "The web page uses the console's names: Options, SD card, Devices, the Titles groups",
            "\"1 transfer running\" instead of \"1 transfers running\"",
        ],
    },
    Release {
        version: "0.29.8",
        notes: &[
            "With the PIN on, the log opens with how to sign in for web access: user empty, PIN as password",
            "Every wrong PIN is a log line with its address; the same wrong PIN repeated counts once",
            "After many wrong PINs every new sign-in waits, a minute at most; devices already signed in keep working",
            "A browser holding an old saved password gets the PIN page instead of its own prompt",
        ],
    },
];

/// The long sample laid out at `size`.
pub fn long(size: ReaderSize) -> NoteText {
    NoteText::new(paragraphs(&LONG), size)
}

/// Every row of `text`.
pub fn rows(text: &NoteText) -> Vec<ReaderRow> {
    (0..text.total()).map(|i| text.row(i)).collect()
}

pub fn releases<'a>(sections: &'a [Section<'a>]) -> Vec<Release<'a>> {
    sections.iter().map(|section| Release { version: section.version, notes: &section.notes }).collect()
}

/// What changed since `from`, under the update's head, at `size`.
pub fn updated(from: &str, size: ReaderSize) -> NoteText {
    let text = changes::unpack();
    let title = fill(Label::UpdateDoneTitle, &[server::VERSION]);
    let change = Paragraph::Change(format!("{from} \u{2192} {}", server::VERSION));
    let head = [Paragraph::Title(title), change, Paragraph::Gap];
    NoteText::new(head.into_iter().chain(paragraphs(&releases(&changes::news(&text, from)))).collect(), size)
}

/// The long notes at `size`, a note on the seam.
fn long_seam(size: ReaderSize) -> (Vec<ReaderRow>, i32) {
    let rows = rows(&long(size));
    let continues = |i: usize| matches!(rows.get(i + 1), Some(ReaderRow::More(_)));
    let offset = seam(rows.len(), size, continues);
    (rows, offset)
}

/// Each sample's rows, offset and size.
fn pages() -> Vec<(&'static str, Vec<ReaderRow>, i32, ReaderSize)> {
    let medium = ReaderSize::Medium;
    let ((medium_seam, at), (small, small_at)) = (long_seam(medium), long_seam(ReaderSize::Small));
    let (large, large_at) = long_seam(ReaderSize::Large);
    vec![
        ("reader-notes-short", rows(&NoteText::new(paragraphs(&SHORT), medium)), 0, medium),
        ("reader-notes-marks", rows(&NoteText::new(paragraphs(&MARKED), medium)), 0, medium),
        ("reader-notes-long", rows(&long(medium)), 0, medium),
        ("reader-notes-long-mid", medium_seam, at, medium),
        ("reader-notes-long-end", rows(&long(medium)), END, medium),
        ("reader-notes-updated", rows(&updated(FROM, medium)), 0, medium),
        ("reader-notes-small", small, small_at, ReaderSize::Small),
        ("reader-notes-large", large, large_at, ReaderSize::Large),
    ]
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    pages().into_iter().map(|(name, rows, at, size)| (name, screens(&rows, (at, size), Tab::System).0)).collect()
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    pages().into_iter().map(|(name, rows, at, size)| (name, screens(&rows, (at, size), Tab::System).1)).collect()
}
