//! The Titles list and its card.

use ui::lang::Label;
use ui::model::Binding;
use ui::model::controls::titles;
use ui::model::{
    Action, Badge, Bottom, BottomScreen, Choice, Command, Focus, Key, Line, List, Part, Prompt, Tab, TitleDetail,
    TitleFilter, TitleLine, TitleList, TitlePanel, TitleRow, Tone, Top, TopScreen,
};
use ui::screens::{list_icon, title_chips_rest, title_pills_rest};

use super::title_table::game;
use super::{LONG_TITLE, art, language, own, status, text};

/// Games in the middle of their section, by name.
pub(super) const NAMES: [(&str, &str); 8] = [
    ("Island Villa: New Day", "1.4 GB"),
    ("Ember Crest Fates", "3.1 GB"),
    ("Cloud Archer: Rising", "1.9 GB"),
    ("Puffy: Planet Rover", "1.2 GB"),
    ("Keeper's Manor 2", "1.6 GB"),
    ("Quarry Hunters 4 Ultimate", "2.7 GB"),
    ("Skyglider Resort", "512.0 MB"),
    ("Super Jumper 3D Land", "1.0 GB"),
];
pub(super) const MONSTER: &str = "Quarry Hunters 4 Ultimate";
/// Names that wrap, and one that is cut.
pub(super) const FULL_NAME: &str = "Island Villa: New Day - Welcome Pack";
pub(super) const FULL_NAME_WIDEST: &str = "Quarry Hunters 4 Ultimate: the Complete Hunter's Edition with every update and all downloadable content packs ever released";
/// A game with neither update nor DLC.
pub(super) const SKYGLIDER: &str = "Skyglider Resort";
/// Titles and the five section lines.
const LISTED: usize = 84;
const LINES: usize = LISTED + 5;
/// Titles each filter shows: all, 3DS, DS, GBA, system, homebrew.
pub(super) const COUNTS: [usize; 7] = [LISTED, 54, 15, 1, 0, 5, 9];

/// Where the app rests the strip's pills under `filter`.
pub(super) fn pills_at(filter: TitleFilter, counts: &[usize; TitleFilter::ALL.len()]) -> i32 {
    title_pills_rest(language().locale(), counts, filter, ("", ""), 0)
}

pub(super) fn lone(body: Top) -> TopScreen {
    TopScreen { status: status(), body, hints: Vec::new(), has_tabs: true, screenshot: None, held: None }
}

/// A game's row: its parts and region.
pub(super) fn game_row(icon: Option<usize>, name: &str, region: &str, size: &str, parts: [Part; 3]) -> TitleLine {
    let icon = icon.and_then(|hue| list_icon(&art(24, hue as u32)));
    let badge = Some(Badge::Parts(parts));
    TitleLine::Title(TitleRow {
        icon,
        name: own(name),
        badge,
        detail: own(region),
        is_recorded: false,
        tone: Tone::Muted,
        size: own(size),
        doing: None,
    })
}

pub(super) fn title_rows(names: &[(&str, &str)], has_icons: bool) -> Vec<TitleLine> {
    // One row keeps the placeholder shown without an icon.
    let icon = |i: usize| (has_icons && i != 2).then_some(i);
    // Locked games show their region; the others are open.
    let region = |name: &str| match name {
        "Island Villa: New Day" | "Puffy: Planet Rover" => "EUR",
        "Quarry Hunters 4 Ultimate" => "USA",
        _ => "",
    };
    let parts = [Part::Whole, Part::Absent, Part::Absent];
    let row = |(i, (name, size)): (usize, &(&str, &str))| game_row(icon(i), name, region(name), size, parts);
    names.iter().enumerate().map(row).collect()
}

/// Gives each game row the next of `states`.
fn with_states(mut rows: Vec<TitleLine>, states: impl Iterator<Item = [Part; 3]>) -> Vec<TitleLine> {
    for (line, parts) in rows.iter_mut().zip(states) {
        if let TitleLine::Title(row) = line {
            row.badge = Some(Badge::Parts(parts));
        }
    }
    rows
}

/// A opens the options of a selected row; then search.
pub(super) fn actions_hint(is_selected: bool) -> Vec<ui::model::Hint> {
    let open = is_selected.then(|| ui::model::Hint::new(vec![Key::A], text(Label::ControlOptions)));
    let search = ui::model::Hint::chord(vec![Key::L, Key::R], text(Label::ControlSearch));
    open.into_iter().chain([search]).collect()
}

/// The list inside the Games section.
pub(super) fn title_list(rows: Vec<TitleLine>, summary: &str, cursor: Option<usize>) -> TopScreen {
    let total = if rows.is_empty() { 0 } else { LINES };
    let counts = if rows.is_empty() { [0; 7] } else { COUNTS };
    let body = TitleList {
        search: String::new(),
        summary: own(summary),
        empty: own("No titles"),
        filter: TitleFilter::All,
        shift: pills_at(TitleFilter::All, &counts),
        focus: Focus::None,
        counts,
        rows: List { rows, cursor, first: if total > 0 { 3 } else { 0 }, total },
    };
    TopScreen { hints: actions_hint(cursor.is_some()), ..lone(Top::Titles(body)) }
}

/// The screen with its list marked for a menu.
pub(super) fn focused(mut screen: TopScreen, focus: Focus) -> TopScreen {
    screen.body.set_focus(focus);
    // An open menu has no search chord.
    screen.hints.retain(|hint| hint.keys.as_ref() != [Key::L, Key::R]);
    screen
}

/// A game's card: base, update and DLC whole.
pub(super) fn detail(name: &str) -> TitleDetail {
    game(name).detail()
}

fn action(binding: Binding, is_primary: bool, is_enabled: bool) -> Action {
    Action { binding, is_primary, is_enabled }
}

/// Options, Details and View; the first two need a row.
pub(super) fn title_actions(has_row: bool) -> Vec<Action> {
    vec![
        action(titles::OPTIONS, true, has_row),
        action(titles::PROPERTIES, false, has_row),
        action(titles::VIEW, false, true),
    ]
}

pub(super) fn title_panel(item: Option<TitleDetail>) -> TitlePanel {
    let actions = title_actions(item.is_some());
    let position = own(if item.is_some() { "7 of 54" } else { "" });
    TitlePanel { position, item, filter: TitleFilter::All, shift: 0, actions, is_searched: false }
}

/// The card's screen, chips rested as the app does.
pub(super) fn titles_bottom(panel: TitlePanel) -> BottomScreen {
    let panel = TitlePanel { shift: title_chips_rest(language(), panel.filter, panel.shift), ..panel };
    BottomScreen { tab: Tab::Titles, body: Bottom::TitlePanel(panel), prompt: None, flow: None, held: None }
}

fn choice(label: &str, value: &str, tone: Tone, is_on: bool) -> Choice {
    Choice { label: own(label), value: own(value), tone, is_on, is_enabled: true, key: None }
}

fn asking(prompt: Prompt) -> BottomScreen {
    let body = Bottom::TitlePanel(title_panel(Some(detail(MONSTER))));
    BottomScreen { tab: Tab::Titles, body, prompt: Some(prompt.into()), flow: None, held: None }
}

fn prompt(title: &str, name: &str, cancel: &str, confirm: (Key, &str)) -> Prompt {
    Prompt {
        title_warning: None,
        subtitle: String::new(),
        title: own(title),
        name: own(name),
        lines: Vec::new(),
        cancel: Command::new(Key::B, own(cancel)),
        facts: Vec::new(),
        choices: Vec::new(),
        cursor: 0,
        alternative: None,
        icon: None,
        confirm: Some(Command::new(confirm.0, own(confirm.1))),
        is_dangerous: false,
        hint: String::new(),
    }
}

fn uninstall(disabled: Option<usize>) -> BottomScreen {
    let mut choices = vec![
        choice("Game", "2.7 GB", Tone::Plain, true),
        choice("Update", "48.3 MB", Tone::Plain, false),
        choice("DLC · 12 of 14", "12.7 MB", Tone::Plain, false),
    ];
    if let Some(i) = disabled {
        choices[i].is_enabled = false;
    }
    // Tick prompts confirm with Y; A ticks.
    let base = prompt("Uninstall?", "Quarry Hunters 4 Ultimate", "Keep", (Key::Y, "Uninstall"));
    let alternative = Some(Command::new(Key::Select, own("Select")));
    asking(Prompt { choices, cursor: 0, alternative, icon: Some(art(48, 0)), is_dangerous: true, ..base })
}

fn install() -> BottomScreen {
    let base = prompt("Install 2 packages?", "Checkpoint.cia, kgb.cia", "Cancel", (Key::Y, "Install"));
    let lines =
        vec![Line::new(own("1 other item skipped:"), Tone::Muted), Line::new(own("Luma3DS v13.3.zip"), Tone::Muted)];
    let choices = vec![choice("Delete the files after install", "", Tone::Plain, false)];
    asking(Prompt { lines, choices, alternative: Some(Command::new(Key::Select, own("Select"))), ..base })
}

fn new_item() -> BottomScreen {
    let base = prompt("New", "/cias", "Cancel", (Key::Y, "Folder"));
    asking(Prompt { alternative: Some(Command::new(Key::X, own("File"))), ..base })
}

fn tagged_rows() -> Vec<TitleLine> {
    use Part::{Absent, Missing, Partial, Whole};
    let states = [[Whole, Whole, Absent], [Whole, Absent, Whole], [Whole, Absent, Absent], [Missing, Whole, Absent]];
    with_states(title_rows(&NAMES, true), states.into_iter().chain(std::iter::repeat([Whole, Whole, Partial])))
}

/// A warning update, a muted update and a muted DLC.
fn known_rows() -> Vec<TitleLine> {
    use Part::{Absent, Missing, Partial, Whole};
    let states = [[Whole, Partial, Partial], [Whole, Missing, Absent], [Whole, Absent, Missing], [Whole, Whole, Whole]];
    with_states(title_rows(&NAMES, true), states.into_iter().chain(std::iter::repeat([Whole, Absent, Absent])))
}

/// The list screens of the top screen.
pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let rows = |icons| title_rows(&NAMES, icons);
    let long: Vec<(&str, &str)> =
        NAMES.iter().map(|(n, size)| if *size == "2.7 GB" { (LONG_TITLE, *size) } else { (*n, *size) }).collect();
    vec![
        ("titles-list", title_list(rows(true), "21.4 GB", Some(5))),
        ("titles-list-plain", title_list(rows(false), "21.4 GB", Some(0))),
        ("titles-list-long", title_list(title_rows(&long, true), "21.4 GB", Some(5))),
        ("titles-list-last", title_list(rows(true), "21.4 GB", Some(7))),
        ("titles-list-empty", title_list(Vec::new(), "", None)),
        ("titles-list-tags", title_list(tagged_rows(), "21.4 GB", Some(5))),
        ("titles-list-known", title_list(known_rows(), "21.4 GB", Some(1))),
    ]
}

/// The list screens of the touch screen.
pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let long = LONG_TITLE;
    vec![
        ("titles-panel", titles_bottom(title_panel(Some(detail(MONSTER))))),
        ("titles-panel-long", titles_bottom(title_panel(Some(detail(long))))),
        ("titles-panel-full-name", titles_bottom(title_panel(Some(detail(FULL_NAME))))),
        ("titles-panel-full-name-widest", titles_bottom(title_panel(Some(detail(FULL_NAME_WIDEST))))),
        ("titles-panel-empty", titles_bottom(title_panel(None))),
        ("titles-panel-uninstall", uninstall(None)),
        ("titles-panel-uninstall-off", uninstall(Some(0))),
        ("titles-panel-install", install()),
        ("titles-panel-new", new_item()),
    ]
}
