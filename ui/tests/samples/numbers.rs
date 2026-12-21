//! Two screens full of numbers, in sample marks.

use ui::lang::{Label, Locale, NumberFormat};
use ui::model::{
    BottomScreen, Focus, JobDetail, Kind, List, Pad, Part, TitleFilter, TitleLine, TitleList, Top, TopScreen,
};
use ui::screens::{size, title_pills_rest};

use super::jobs::{at, counting, title_scan};
use super::lists::{actions_hint, game_row, job_options, lone};
use super::motion::{on_pad, spinning};
use super::texts::{language, text};
use super::{GB, MB, history};

/// The marks these samples are written and drawn with.
pub fn locale() -> Locale {
    Locale::new(language(), NumberFormat::SpaceComma)
}

/// Titles each filter shows, and each section's.
const COUNTS: [usize; 7] = [1240, 1180, 38, 9, 0, 14, 1];

fn sized(bytes: f64) -> String {
    size(bytes as u64, locale())
}

fn section(label: Label, count: usize) -> TitleLine {
    TitleLine::Section { name: text(label), count }
}

/// The Titles list: pills, sections and sizes with thousands.
fn titles() -> TopScreen {
    let whole = [Part::Whole, Part::Absent, Part::Absent];
    let lines = vec![
        section(Label::SectionGames, COUNTS[1]),
        game_row(Some(1), "Island Villa: New Day", "EUR", &sized(1023.9 * MB), whole),
        game_row(Some(0), "Quarry Hunters 4 Ultimate", "USA", &sized(2.8 * GB), whole),
        game_row(Some(2), "Puffy: Planet Rover", "EUR", &sized(1.5 * 1024.0 * MB), whole),
        section(Label::SectionSystem, COUNTS[6]),
        game_row(Some(3), "Neighborhood Plaza", "EUR", &sized(41.0 * MB), whole),
    ];
    let filter = TitleFilter::All;
    let shift = title_pills_rest(locale(), &COUNTS, filter, "", 0);
    let rows = List { rows: lines, cursor: Some(1), first: 0, total: 1245 };
    let body = TitleList {
        search: String::new(),
        summary: sized(1.3 * 1024.0 * GB),
        empty: text(Label::EmptyNoTitles),
        filter,
        shift,
        focus: Focus::None,
        counts: COUNTS,
        rows,
    };
    TopScreen { hints: actions_hint(true), ..lone(Top::Titles(body)) }
}

/// A scan well in: counts in thousands.
fn scan() -> JobDetail {
    JobDetail {
        rate: 2500,
        left: Some(1100),
        peak: 2800,
        history: history(2800),
        found: 12_345,
        ..counting(Kind::Scan, &title_scan(), (1240, 3600), 98)
    }
}

/// Every top screen of this sample set, by file name.
pub fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![("numbers-titles", titles())]
}

/// Every touch screen of this sample set, by file name.
pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let pad = Pad { motion: spinning(), ..Pad::default() };
    vec![("numbers-activity", at("1 of 1", scan(), false, job_options())), ("numbers-pad", on_pad(pad))]
}
