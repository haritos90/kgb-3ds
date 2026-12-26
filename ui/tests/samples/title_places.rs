//! Fixed places in Titles: the strip, the chips, the columns.

use server::time::DateFormat;
use ui::lang::Label;
use ui::model::{
    Attribute, Badge, BottomScreen, Focus, List, Part, TitleFilter, TitleLine, TitleList, TitleRow, Tone, Top,
    TopScreen,
};

use super::lists::{
    MONSTER, NAMES, actions_hint, detail, game_row, lone, pills_at, title_panel, title_rows, titles_bottom,
};
use super::title_table::{WIDEST_PLAY, card_of, game, plain};
use super::titles::{brew, bytes, section};
use super::{GB, MB, dates, own, text};

/// Shown for a value that does not apply; unmeasured.
const NONE: &str = "—";
const UNKNOWN: &str = "--";

/// Titles each filter shows; wide counts make wide pills.
const COUNTS: [usize; 7] = [1240, 230, 15, 2, 40, 11, 999];
/// The narrowest total, and the widest the size format gives.
const SHORT: f64 = 512.0;
const LONG: f64 = GB - 1.0;

/// The strip under each filter, short and long totals.
const STRIPS: [(&str, TitleFilter, f64); 14] = [
    ("titles-strip-all-short", TitleFilter::All, SHORT),
    ("titles-strip-all-long", TitleFilter::All, LONG),
    ("titles-strip-3ds-short", TitleFilter::Games, SHORT),
    ("titles-strip-3ds-long", TitleFilter::Games, LONG),
    ("titles-strip-ds-short", TitleFilter::DsGames, SHORT),
    ("titles-strip-ds-long", TitleFilter::DsGames, LONG),
    ("titles-strip-gba-short", TitleFilter::GbaGames, SHORT),
    ("titles-strip-gba-long", TitleFilter::GbaGames, LONG),
    ("titles-strip-retro-short", TitleFilter::RetroGames, SHORT),
    ("titles-strip-retro-long", TitleFilter::RetroGames, LONG),
    ("titles-strip-system-short", TitleFilter::System, SHORT),
    ("titles-strip-system-long", TitleFilter::System, LONG),
    ("titles-strip-homebrew-short", TitleFilter::Homebrew, SHORT),
    ("titles-strip-homebrew-long", TitleFilter::Homebrew, LONG),
];

/// The card's chips under each filter.
const CHIPS: [(&str, TitleFilter); 7] = [
    ("titles-chips-all", TitleFilter::All),
    ("titles-chips-3ds", TitleFilter::Games),
    ("titles-chips-ds", TitleFilter::DsGames),
    ("titles-chips-gba", TitleFilter::GbaGames),
    ("titles-chips-retro", TitleFilter::RetroGames),
    ("titles-chips-system", TitleFilter::System),
    ("titles-chips-homebrew", TitleFilter::Homebrew),
];

/// A short list under `filter`, its total `amount`.
fn strip(filter: TitleFilter, amount: f64) -> TopScreen {
    let head = section(Label::SectionGames, 4);
    let rows: Vec<_> = [head].into_iter().chain(title_rows(&NAMES[..4], true)).collect();
    let body = TitleList {
        search: String::new(),
        summary: bytes(amount),
        empty: text(Label::EmptyNoTitles),
        filter,
        shift: pills_at(filter, &COUNTS),
        focus: Focus::None,
        counts: COUNTS,
        rows: List { total: rows.len(), rows, cursor: Some(1), first: 0 },
    };
    TopScreen { hints: actions_hint(true), ..lone(Top::Titles(body)) }
}

/// Games and homebrew mixing wide and narrow sizes, and gaps.
fn mixed_rows() -> Vec<TitleLine> {
    let parts = [Part::Whole, Part::Absent, Part::Absent];
    let game = |hue: usize, name: &str, region: &str, size: &str| game_row(Some(hue), name, region, size, parts);
    let firm = TitleRow {
        icon: None,
        name: own("Luma3DS"),
        badge: Some(Badge::Form(text(Label::FormFirm))),
        detail: own("13.5.0"),
        is_recorded: false,
        tone: Tone::Plain,
        size: own(NONE),
        doing: None,
    };
    vec![
        section(Label::SectionGames, 4),
        game(0, "Quarry Hunters 4 Ultimate", "USA", &bytes(GB - 1.0)),
        game(1, "Island Villa: New Day", "USA", &bytes(32.0 * MB)),
        game(2, "Ember Crest Fates", "", &bytes(128.0 * MB)),
        game(3, "Skyglider Resort", "USA", UNKNOWN),
        section(Label::SectionHomebrew, 2),
        brew(Some(0), "ftpd", Label::FormFile, (&dates::full("2026-11-17"), Tone::Plain), 512.0),
        TitleLine::Title(firm),
    ]
}

/// The mixed rows under All, cursor on the second game.
fn mixed() -> TopScreen {
    let rows = mixed_rows();
    let counts = [6, 4, 0, 0, 0, 0, 2];
    let body = TitleList {
        search: String::new(),
        summary: bytes(GB + 160.0 * MB),
        empty: text(Label::EmptyNoTitles),
        filter: TitleFilter::All,
        shift: pills_at(TitleFilter::All, &counts),
        focus: Focus::None,
        counts,
        rows: List { total: rows.len(), rows, cursor: Some(2), first: 0 },
    };
    TopScreen { hints: actions_hint(true), ..lone(Top::Titles(body)) }
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let strips = STRIPS.iter().map(|(name, filter, amount)| (*name, strip(*filter, *amount)));
    strips.chain([("titles-list-columns-mixed", mixed())]).collect()
}

/// A game's card with its widest facts and days.
fn widest_days() -> BottomScreen {
    let widest = || dates::full_in("2026-05-28", DateFormat::MonthNameDayYear);
    card_of(game(MONSTER).played(WIDEST_PLAY).with(Attribute::Last, plain(&widest())))
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let card = |filter| titles_bottom(ui::model::TitlePanel { filter, ..title_panel(Some(detail(MONSTER))) });
    let chips = CHIPS.iter().map(|(name, filter)| (*name, card(*filter)));
    chips.chain([("titles-panel-widest-days", widest_days())]).collect()
}
