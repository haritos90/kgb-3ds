//! Sections and homebrew, and play time.

use ui::lang::Label;
use ui::model::{
    Attribute, Badge, BottomScreen, CardType, CellValue, Focus, Line, List, Pair, Part, TitleFilter, TitleLine,
    TitleList, TitleRow, Tone, Top, TopScreen,
};
use ui::screens::{TITLE_LIST_ROWS, list_icon, size};

use super::jobs::{asks, doing};
use super::lists::{MONSTER, actions_hint, game_row, lone, pills_at, title_list, titles_bottom};
use super::title_table::{
    Card, WIDEST_PLAY, WIDEST_PUBLISHER, card_of, dash, file_form, game, panel, plain, tags, toned,
};
use super::{GB, LONG_TITLE, MB, art, dates, language, own, text};

/// Minutes, launches, and the last day.
pub(super) type History<'a> = Option<(u32, u32, &'a str)>;

/// A card whose name carries symbols.
fn symbols_card() -> BottomScreen {
    card_of(game("Broadside™ ★☆ ♪♥ ○ ① Ⅳ Ψω").with(Attribute::Publisher, plain("≒ Ż")))
}

/// The card with these play facts.
fn card(history: History) -> BottomScreen {
    card_of(game(MONSTER).played(history))
}

pub(super) fn bytes(amount: f64) -> String {
    size(amount as u64, language().locale())
}

pub(super) fn section(label: Label, count: usize) -> TitleLine {
    TitleLine::Section { name: text(label), count }
}

/// A homebrew row: its form, then its version or day.
pub(super) fn brew(icon: Option<u32>, name: &str, form: Label, (detail, tone): (&str, Tone), amount: f64) -> TitleLine {
    let icon = icon.and_then(|hue| list_icon(&art(24, hue)));
    let badge = Some(Badge::Form(text(form)));
    TitleLine::Title(TitleRow {
        icon,
        name: own(name),
        badge,
        detail: own(detail),
        is_recorded: false,
        tone,
        size: bytes(amount),
        doing: None,
    })
}

/// The same row, its version told by KGB's record alone.
fn with_record(line: TitleLine) -> TitleLine {
    match line {
        TitleLine::Title(row) => TitleLine::Title(TitleRow { is_recorded: true, ..row }),
        section @ TitleLine::Section { .. } => section,
    }
}

/// Homebrew sizes, sorted by name as the app sorts them.
pub(super) fn brews() -> [(&'static str, Label, String, f64); 8] {
    let (app, file) = (Label::FormApp, Label::FormFile);
    [
        ("Anemone3DS", app, own("3.0.1"), 4.6),
        ("Checkpoint", app, own("5.2.0"), 2.9),
        ("Checkpoint", file, dates::full("2026-02-02"), 2.7),
        ("FBI", app, own("2.6.1"), 1.9),
        ("ftpd", file, dates::full("2026-11-17"), 1.1),
        ("KGB", app, own("0.17.0"), 1.8),
        ("NetPass", app, own("2.1.4"), 8.0),
        ("Universal-Updater", app, own("3.2.4"), 6.2),
    ]
}
const GAMES: [f64; 2] = [1.4 * GB, 2.8 * GB];
const PLAZA: f64 = 41.0 * MB;

/// The whole list: two games, Plaza, eight homebrew.
fn grouped(is_checked: bool) -> Vec<TitleLine> {
    use Part::{Absent, Missing, Partial, Whole};
    // Checkpoint is outdated in both forms; KGB is not listed.
    let tone = |i: usize| match i {
        _ if !is_checked => Tone::Muted,
        1 | 2 => Tone::Warn,
        5 => Tone::Muted,
        _ => Tone::Plain,
    };
    let table = brews();
    let brews = table.iter().enumerate().map(|(i, (name, form, detail, amount))| {
        brew((i != 3).then_some(i as u32), name, *form, (detail, tone(i)), amount * MB)
    });
    let games = [
        game_row(Some(1), "Island Villa: New Day", "EUR", &bytes(GAMES[0]), [Whole, Missing, Absent]),
        game_row(Some(0), MONSTER, "USA", &bytes(GAMES[1]), [Whole, Whole, Partial]),
    ];
    let system = game_row(Some(2), "Neighborhood Plaza", "EUR", &bytes(PLAZA), [Whole, Missing, Missing]);
    let heads = [section(Label::SectionGames, 2), section(Label::SectionSystem, 1), section(Label::SectionHomebrew, 8)];
    let [games_head, system_head, homebrew_head] = heads;
    [games_head].into_iter().chain(games).chain([system_head, system, homebrew_head]).chain(brews).collect()
}

/// The list as the app shows it with `shown` columns.
fn columns(lines: Vec<TitleLine>, [parts, regions, versions, sizes]: [bool; 4]) -> Vec<TitleLine> {
    let shown = |line| match line {
        TitleLine::Title(row) => {
            let has_detail = if matches!(row.badge, Some(Badge::Form(_))) { versions } else { regions };
            TitleLine::Title(TitleRow {
                badge: row.badge.filter(|_| parts),
                detail: if has_detail { row.detail } else { String::new() },
                size: if sizes { row.size } else { String::new() },
                ..row
            })
        }
        section @ TitleLine::Section { .. } => section,
    };
    lines.into_iter().map(shown).collect()
}

/// Both forms of an app while the Store updates it.
fn updating(doing: &Line) -> Vec<TitleLine> {
    let mut lines = grouped(true);
    for line in &mut lines {
        if let TitleLine::Title(row) = line
            && row.name == CHECKPOINT
        {
            row.doing = Some(doing.clone());
        }
    }
    lines
}

/// Two apps whose versions KGB's record alone tells.
fn recorded() -> Vec<TitleLine> {
    let mut lines = grouped(true);
    for line in &mut lines {
        if let TitleLine::Title(row) = line {
            let is_app = row.badge == Some(Badge::Form(text(Label::FormApp)));
            row.is_recorded = is_app && matches!(row.name.as_str(), CHECKPOINT | "NetPass");
        }
    }
    lines
}

/// The size of the titles listed, as the strip sums.
fn grouped_summary() -> String {
    let homebrew: f64 = brews().iter().map(|(.., amount)| amount * MB).sum();
    bytes(GAMES.iter().sum::<f64>() + PLAZA + homebrew)
}

/// Titles each filter shows in the grouped list.
const GROUPED_COUNTS: [usize; 7] = [11, 2, 0, 0, 0, 1, 8];

/// The app's window from `first`, the cursor at `at`.
fn window(lines: Vec<TitleLine>, first: usize, at: usize, summary: String) -> TopScreen {
    let total = lines.len();
    let rows = lines.into_iter().skip(first).take(TITLE_LIST_ROWS).collect();
    let list = List { rows, cursor: Some(at - first), first, total };
    let empty = text(Label::EmptyNoTitles);
    let body = TitleList {
        search: String::new(),
        summary,
        empty,
        filter: TitleFilter::All,
        shift: 0,
        focus: Focus::None,
        counts: GROUPED_COUNTS,
        rows: list,
    };
    TopScreen { hints: actions_hint(true), ..lone(Top::Titles(body)) }
}

/// A homebrew-only list of 999 rows at its widest.
fn widest_list() -> TopScreen {
    let lines = vec![
        section(Label::SectionHomebrew, 999),
        brew(Some(0), LONG_TITLE, Label::FormApp, ("63.63.15", Tone::Warn), 1023.9 * MB),
        brew(
            None,
            "Universal-Updater-Nightly.3dsx",
            Label::FormFile,
            (&dates::full("2019-05-30"), Tone::Muted),
            1023.9 * MB,
        ),
        brew(Some(1), LONG_TITLE, Label::FormFile, (&dates::full("2026-05-30"), Tone::Warn), 1023.9 * MB),
        with_record(brew(Some(2), LONG_TITLE, Label::FormApp, ("63.63.15", Tone::Plain), 1023.9 * MB)),
        brew(
            None,
            "WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW",
            Label::FormFile,
            (&dates::full("2026-05-30"), Tone::Plain),
            999.9 * MB,
        ),
        brew(Some(0), "Mid", Label::FormApp, ("12.34.5", Tone::Muted), 1.0 * MB),
        brew(Some(1), "Last", Label::FormFile, (&dates::full("2026-02-02"), Tone::Warn), 512.0),
    ];
    let (first, total) = (0, 1000);
    let list = List { rows: lines, cursor: Some(1), first, total };
    let summary = bytes(512.0 * GB);
    let (filter, counts) = (TitleFilter::Homebrew, [1240, 230, 0, 0, 0, 11, 999]);
    let body = Top::Titles(TitleList {
        search: String::new(),
        summary,
        empty: text(Label::EmptyNoTitles),
        filter,
        shift: pills_at(filter, &counts),
        focus: Focus::None,
        counts,
        rows: list,
    });
    TopScreen { hints: actions_hint(true), ..lone(body) }
}

pub(super) fn fact(label: Label, value: &str) -> Pair {
    Pair::new(text(label), own(value))
}

const CHECKPOINT: &str = "Checkpoint";
const CHECKPOINT_PUBLISHER: &str = "Bernardo Giordano";

/// A homebrew's card on the Titles screen.
fn homebrew(card: Card, position: &str) -> BottomScreen {
    titles_bottom(panel(card, TitleFilter::All, position))
}

/// An installed app: its type, form, version and publisher.
fn app(name: &str, publisher: &str, version: &str) -> Card {
    Card::new(CardType::Homebrew, name)
        .said(Attribute::Type, Label::TitleTypeHomebrew)
        .said(Attribute::Form, Label::FormTitleSd)
        .said(Attribute::Via, Label::FlagHomeMenu)
        .with(Attribute::Version, plain(version))
        .with(Attribute::Publisher, plain(publisher))
        .said(Attribute::Encryption, Label::EncryptionDecrypted)
}

/// A `.3dsx` file, started from the Homebrew Launcher.
pub(super) fn file(name: &str, publisher: &str) -> Card {
    Card::new(CardType::Homebrew, name)
        .said(Attribute::Type, Label::TitleTypeHomebrew)
        .with(Attribute::Form, plain(&file_form(Label::FormFile)))
        .said(Attribute::Via, Label::ViaHbLauncher)
        .with(Attribute::Publisher, plain(publisher))
}

/// Checkpoint installed: outdated, or with no list yet.
fn checkpoint_app(is_checked: bool) -> BottomScreen {
    let latest = if is_checked { toned("5.3.0", Tone::Good) } else { dash() };
    let card = app(CHECKPOINT, CHECKPOINT_PUBLISHER, "5.2.0").with(Attribute::Latest, latest);
    homebrew(card.played(is_checked.then_some((95, 14, "2026-11-24"))), "2 of 8")
}

/// The same app, all or one `part` by KGB's record.
fn recorded_app(part: Option<Label>, version: &str, latest: CellValue) -> BottomScreen {
    let record = text(Label::ReleaseRecorded);
    let of = |part| language().join(Label::DetailPair, &[text(part), record.clone()]);
    let mark = part.map_or_else(|| record.clone(), of);
    let card = app(CHECKPOINT, CHECKPOINT_PUBLISHER, version).with(Attribute::Latest, latest);
    homebrew(card.tags(&[mark]).played(Some((95, 14, "2026-11-24"))), "2 of 8")
}

/// Checkpoint's file, older than the release.
fn checkpoint_file() -> BottomScreen {
    let card = file(CHECKPOINT, CHECKPOINT_PUBLISHER).with(Attribute::Latest, toned("5.3.0", Tone::Good));
    homebrew(card.description("Fast and simple save manager."), "3 of 8")
}

/// A file without an icon file, not in the list.
fn bare_file() -> BottomScreen {
    homebrew(file("boot.3dsx", ""), "1 of 1")
}

/// An app and a file at their widest values.
fn widest_release(is_file: bool) -> BottomScreen {
    let card = if is_file {
        file(LONG_TITLE, WIDEST_PUBLISHER)
    } else {
        app(LONG_TITLE, WIDEST_PUBLISHER, "62.63.15").played(WIDEST_PLAY)
    };
    homebrew(card.with(Attribute::Latest, toned("63.63.15", Tone::Good)), "999 of 999")
}

/// Plaza: its update and DLC not installed, on NAND.
fn system_card() -> BottomScreen {
    let (tick, cross) = (CellValue::Mark(Part::Whole), CellValue::Mark(Part::Missing));
    let card = Card::new(CardType::System, "Neighborhood Plaza")
        .said(Attribute::Type, Label::TitleTypeSystem)
        .said(Attribute::Form, Label::FormTitleNand)
        .parts([Part::Whole, Part::Missing, Part::Missing], [tick, cross.clone(), cross])
        .with(Attribute::Version, plain("5.1.0"))
        .said(Attribute::Encryption, Label::EncryptionEncrypted)
        .played(Some((725, 58, "2026-11-20")));
    titles_bottom(panel(card, TitleFilter::All, "1 of 1"))
}

/// A game on its game card, its update on SD.
fn card_game() -> BottomScreen {
    let parts = [CellValue::Mark(Part::Whole), toned("1.5.0", Tone::Good), dash()];
    let card = game("Island Villa: New Day")
        .tags(&tags("2012", &[Label::GenreLifestyle], "USA"))
        .said(Attribute::Form, Label::StorageGameCard)
        .parts([Part::Whole, Part::Whole, Part::Absent], parts)
        .with(Attribute::Publisher, plain("Nintendo"))
        .played(Some((1210, 96, "2026-11-26")));
    titles_bottom(panel(card, TitleFilter::All, "3 of 54"))
}

/// Names with symbols, numerals, Greek and Latin Extended-A.
const SYMBOL_NAMES: [&str; 8] = [
    "Broadside™ €5 ®",
    "Puffy ★ Star Allies ☆",
    "Rhythm ♪ Heaven ♥ ♡ ○",
    "Distant Realm Ⅰ Ⅱ Ⅲ Ⅳ Ⅶ Ⅷ Ⅹ",
    "Fate ① ② ③ Ψ ω ― ‐",
    "Ratio ∞ ≠ ≒ Zażółć Ż",
    "Čapek Ğ Ł Ő Ŵ Œ ß",
    "Ελληνικά Σίγμα",
];

fn symbol_rows() -> Vec<TitleLine> {
    let games = SYMBOL_NAMES.iter().enumerate().map(|(i, name)| {
        let parts = [Part::Whole, Part::Absent, Part::Absent];
        game_row(Some(i), name, "EUR", &bytes((i + 1) as f64 * GB), parts)
    });
    games.collect()
}

/// The sectioned lists on the top screen.
pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let strips = super::title_places::tops();
    let lists = vec![
        ("titles-list-grouped", window(grouped(true), 0, 4, grouped_summary())),
        ("titles-list-homebrew", window(grouped(true), 5, 7, grouped_summary())),
        ("titles-list-homebrew-recorded", window(recorded(), 5, 7, grouped_summary())),
        ("titles-list-homebrew-file", window(grouped(true), 5, 8, grouped_summary())),
        ("titles-list-doing", window(updating(&doing(Label::JobDownloading, 45)), 5, 7, grouped_summary())),
        ("titles-list-asking", window(updating(&asks()), 5, 7, grouped_summary())),
        ("titles-list-never", window(grouped(false), 5, 7, grouped_summary())),
        ("titles-list-widest", widest_list()),
        ("titles-list-bare", window(columns(grouped(true), [false; 4]), 0, 4, grouped_summary())),
        ("titles-list-columns", window(columns(grouped(true), [false, true, true, false]), 5, 7, grouped_summary())),
        ("titles-list-sizes", window(columns(grouped(true), [true, false, false, true]), 0, 4, grouped_summary())),
        ("titles-list-symbols", title_list(symbol_rows(), "36 GB", Some(1))),
    ];
    lists.into_iter().chain(strips).collect()
}

/// Cards, menus and the play time.
pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let chips = super::title_places::bottoms();
    let cards = vec![
        ("titles-panel-never", card(None)),
        ("titles-panel-symbols", symbols_card()),
        ("titles-panel-short", card(Some((40, 1, "2026-03-02")))),
        ("titles-panel-widest", card(Some((9999 * 60 + 59, 99999, "2026-09-30")))),
        ("titles-panel-wide", card(Some((999 * 60 + 59, 9999, "2026-09-30")))),
        ("titles-panel-system", system_card()),
        ("titles-panel-card", card_game()),
        ("titles-panel-homebrew", checkpoint_app(true)),
        ("titles-panel-homebrew-recorded", recorded_app(None, "5.2.0", toned("5.3.0", Tone::Good))),
        ("titles-panel-version-recorded", recorded_app(Some(Label::FactVersion), "5.3.0", dash())),
        ("titles-panel-standing-recorded", recorded_app(Some(Label::FactStatus), "1.0.0", dash())),
        ("titles-panel-unchecked", checkpoint_app(false)),
        ("titles-panel-file", checkpoint_file()),
        ("titles-panel-file-bare", bare_file()),
        ("titles-panel-homebrew-widest", widest_release(false)),
        ("titles-panel-file-widest", widest_release(true)),
    ];
    cards.into_iter().chain(chips).collect()
}
