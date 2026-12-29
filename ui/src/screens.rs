//! Both screens, drawn from the model.

mod bar;
mod bottom;
mod button;
mod card;
mod choose;
mod clocks;
mod code;
mod controls;
mod cover;
mod debounce;
mod devices;
mod diag;
mod editor;
mod file_panel;
mod files;
mod font_test;
mod grid;
mod header;
mod heading;
mod home;
mod home_top;
mod ink;
mod job_parts;
mod jobs;
mod key_line;
mod keyboard;
mod keycap;
mod leaving;
mod log_page;
mod log_rows;
mod measure;
mod menu;
mod motion;
mod names;
mod note;
mod notice;
mod page;
mod pager;
mod parts;
mod pick;
mod picker;
mod pill;
mod pills;
mod pin_clock;
mod playing;
mod press;
mod prompt;
mod properties;
mod reader;
mod redraw;
mod rows;
mod scan;
mod search;
mod select;
mod setup;
mod sheet;
mod speed;
mod status_bar;
mod store_card;
mod store_game;
mod store_list;
mod store_panel;
mod switch;
mod tab_bar;
mod thumb;
mod ticket_list;
mod ticket_panel;
mod title_list;
mod title_panel;
mod top;
mod top_list;
mod unlock;
mod viewer;
mod writing;

pub use bottom::{draw_bottom, hit, slide_kept};
pub use cover::{Cover, pin_cover};
pub use debounce::{Debounce, Finger};
pub use diag::FACT_ROWS;
pub use editor::{EDITOR_LAYOUT, EDITOR_ROWS, EDITOR_WINDOW, EditorLayout};
pub use file_panel::mini_player_overflows;
pub use files::FILE_LIST_ROWS;
pub use jobs::{JOB_HEADING_HEIGHT, JOB_ROW_HEIGHT, JOBS_WINDOW, job_words, jobs_in_room, jobs_in_view};
pub use keyboard::{KEY_PITCH, words_shown};
pub use leaving::{leaving, staying};
pub use log_rows::{LogBounds, LogEntry, LogRows};
pub use names::{
    NAMES_ROOM, NameRoom, file_name, holds, listed, listed_all, listed_files, listed_first, naming, naming_all,
    naming_files, renaming, told_apart,
};
pub use note::draw_note;
#[cfg(test)]
pub(crate) use pager::wrap_spans;
pub use pager::{
    DUMP_WORDS, PROPERTY_ROWS, PROPERTY_WINDOW, TEXT_ROWS, TEXT_WINDOW, TextRow, fact_column, is_drawable,
    property_rows, row_holding, text_rows,
};
pub use pick::pick_lines;
pub use picker::PICKER_WINDOW;
pub use playing::COVER_SIZE;
pub use press::{Point, Press};
pub use prompt::{address_lines, sheet_lines};
pub use reader::{
    Anchor, NoteText, Outcome, Paragraph, ReaderInput, ReaderLayout, ReaderText, Source, TextSource, paragraphs,
    reader_bottom, reader_input, reader_layout, reader_rows, reader_top, reader_window, resize,
};
pub use redraw::{redraw_bottom, redraw_top};
pub use rows::MENU_WINDOW;
pub use status_bar::status_marks_fit;
pub use store_list::{added_pills_rest, store_pills_rest, store_shelf_pills_rest, store_titled_pills_rest};
pub use store_panel::{added_chips_rest, store_chips_rest, store_shelf_chips_rest};
pub use ticket_panel::ticket_facts_fit;
pub use title_list::{list_icon, title_pills_rest};
pub use title_panel::{card_widest, part_value_fits, title_chips_rest};
pub use top::{draw_top, has_status_bar, slide_kept_top};
pub use viewer::PICTURE_WINDOW;

use crate::lang::{Label, Language, Locale, Marks};
use crate::model::Window;
use crate::text::Text;

pub const TOP: (i32, i32) = (400, 240);
pub const BOTTOM: (i32, i32) = (320, 240);

/// Rows the lists on the top screen show at once.
pub const TITLE_LIST_ROWS: usize = 8;
pub const STORE_LIST_ROWS: usize = 8;
pub const TICKET_LIST_ROWS: usize = 8;
pub const MENU_ROWS: usize = 6;
/// Log lines on the top screen.
pub const LOG_ROWS: usize = 14;
/// How the log scrolls: its lines and their pitch.
pub const LOG_WINDOW: Window = Window { rows: LOG_ROWS, pitch: 13 };
/// Most rows a plain prompt card grows to hold.
pub const PROMPT_LINE_ROWS: usize = prompt::LINE_ROWS as usize;
/// Most rows a sheet holds when only buttons share it.
pub const SHEET_LINE_ROWS: usize = choose::ROOMY_ROWS as usize;

/// Units past bytes, each 1024 times the one before.
const UNITS: [Label; 4] = [Label::SizeKilobytes, Label::SizeMegabytes, Label::SizeGigabytes, Label::SizeTerabytes];
/// The longest number `size` writes; digits share one advance.
const WIDEST_UNITS: f64 = 1024.0;
/// Decimals a size in a unit past bytes shows.
const SIZE_PLACES: usize = 1;
/// The least value whose tenths read `100.0`.
const WIDE: f64 = 99.95;

/// A size in the unit that fits it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct SizeParts {
    /// Bytes, or units of `unit`.
    pub value: f64,
    pub unit: Label,
}

impl SizeParts {
    pub(super) fn of(n: u64) -> SizeParts {
        if n < 1024 {
            return SizeParts { value: n as f64, unit: Label::SizeBytes };
        }
        let mut value = n as f64 / 1024.0;
        let mut i = 0;
        while value >= 1024.0 && i < UNITS.len() - 1 {
            value /= 1024.0;
            i += 1;
        }
        SizeParts { value, unit: UNITS[i] }
    }

    /// Whole bytes, else units with tenths.
    pub(super) fn number(self, marks: Marks) -> String {
        marks.number(self.value, if self.unit == Label::SizeBytes { 0 } else { SIZE_PLACES })
    }

    /// The number in whole units.
    pub(super) fn whole(self, marks: Marks) -> String {
        marks.number(self.value, 0)
    }

    /// Whether its tenths take more than four characters.
    pub(super) fn is_wide(self) -> bool {
        self.unit != Label::SizeBytes && self.value >= WIDE
    }

    /// `number` in the unit's text.
    pub(super) fn text(self, number: &str, language: Language) -> String {
        language.fill(self.unit, &[number])
    }
}

pub fn size(n: u64, locale: Locale) -> String {
    let parts = SizeParts::of(n);
    parts.text(&parts.number(locale.marks), locale.language)
}

/// The widest text `size` can give, in small type.
pub(super) fn widest_size(locale: Locale) -> i32 {
    let number = locale.marks.number(WIDEST_UNITS, SIZE_PLACES);
    let widths = UNITS.into_iter().chain([Label::SizeBytes]).map(|unit| locale.language.fill(unit, &[&number]));
    widths.map(|text| Text::Detail.width(&text)).max().unwrap_or_default()
}

pub fn clock(seconds: u64) -> String {
    if seconds >= 3600 {
        format!("{}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60)
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}

#[cfg(test)]
mod tests {
    mod every_wrap;

    use super::*;
    use crate::font::{BOLD, Cut, SMALL};

    #[test]
    fn long_names_keep_their_extension() {
        let fit = BOLD.fit("Moonlit Keep - Symphony of the Dusk (USA) (Track 1).bin", 150, Cut::Middle);
        assert!(fit.contains("…") && fit.ends_with("1).bin") && BOLD.width(&fit) <= 150, "{fit} {}", BOLD.width(&fit));
        assert_eq!(BOLD.fit("short.cia", 150, Cut::Middle), "short.cia");
        assert!(SMALL.width("Москва") > 0);
    }

    #[test]
    fn sizes_and_clocks_read_as_before() {
        let locale = Language::DEFAULT.locale();
        assert_eq!(size(512, locale), "512 B");
        assert_eq!(size(82_033_871_257, locale), "76.4 GB");
        assert_eq!(clock(1060), "17:40");
        assert_eq!(clock(3733), "1:02:13");
        let parts = SizeParts::of(150 * 1024 * 1024);
        assert_eq!(
            (parts.number(locale.marks), parts.whole(locale.marks), parts.is_wide()),
            ("150.0".into(), "150".into(), true)
        );
        assert!(!SizeParts::of(1000).is_wide() && !SizeParts::of(99 << 20).is_wide());
        for parts in (100_000..105_000).chain([1 << 50]).map(SizeParts::of) {
            assert_eq!(parts.is_wide(), parts.number(locale.marks).len() > 4, "{parts:?}");
        }
    }

    #[test]
    fn no_size_is_wider_than_the_widest() {
        let locale = Language::DEFAULT.locale();
        let widest = widest_size(locale);
        let edges = (0..44).flat_map(|bits| [1_u64 << bits, (1_u64 << bits) - 1, (1_u64 << bits) / 1000 * 999]);
        assert!(edges.map(|n| Text::Detail.width(&size(n, locale))).all(|w| w <= widest));
        // A byte short of a gigabyte rounds to the widest.
        assert_eq!(size((1 << 30) - 1, locale), "1,024.0 MB");
        assert_eq!(Text::Detail.width("1,024.0 MB"), widest);
    }
}
