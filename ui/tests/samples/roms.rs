//! DS and GBA game files in Titles.

use ui::lang::Label;
use ui::model::{
    Attribute, Badge, BottomScreen, CardType, Choice, Command, Fact, FactGroup, Focus, Hint, Key, Line, List, Part,
    Prompt, TitleFilter, TitleLine, TitleList, TitleRow, Tone, Top, TopScreen,
};
use ui::screens::{TITLE_LIST_ROWS, list_icon};

use super::lists::{actions_hint, focused, game_row, lone, pills_at, titles_bottom};
use super::title_pages::{properties_bottom, properties_top};
use super::title_table::{Card as Table, file_form, panel as table_panel, plain, tags};
use super::titles::{bytes, fact, section};
use super::{MB, art, dates, language, own, text};

/// Shown for a value that does not apply.
const NONE: &str = "—";
/// Titles per filter: all, 3DS, DS, GBA, retro, system, homebrew.
pub(super) const COUNTS: [usize; 7] = [92, 54, 15, 2, 6, 5, 10];
pub(super) const KART: &str = "Dash Karts DS";
const KART_PATH: &str = "/roms/nds/Dash Karts DS.nds";
const EMERALD: &str = "Green Gem";
const EMERALD_PATH: &str = "/gba/Green Gem.gba";
pub(super) const WRITTEN: &str = "2026-09-14";

/// A game file's row: its form, region and size.
pub(super) fn rom_row(icon: Option<u32>, name: &str, form: Label, region: &str, amount: f64) -> TitleLine {
    let icon = icon.and_then(|hue| list_icon(&art(24, hue)));
    let badge = Some(Badge::Form(text(form)));
    TitleLine::Title(TitleRow {
        icon,
        name: own(name),
        badge,
        detail: own(region),
        is_recorded: false,
        tone: Tone::Muted,
        size: bytes(amount),
        doing: None,
    })
}

/// The DS section by name, a DSiWare game among files.
fn ds_lines() -> Vec<TitleLine> {
    let (nds, dsi) = (Label::FormNds, Label::FormDsi);
    vec![
        section(Label::SectionDsGames, COUNTS[2]),
        rom_row(Some(0), "Arena Wars: Dual Strike", nds, "USA", 32.0 * MB),
        rom_row(Some(1), "Moonlit Keep: Dawn of Echoes", nds, "USA", 64.0 * MB),
        rom_row(Some(2), "Clock Trigger", nds, "USA", 64.0 * MB),
        game_row(Some(0), "Sketch Studio", "EUR", &bytes(12.3 * MB), [Part::Whole, Part::Absent, Part::Absent]),
        rom_row(Some(1), "Puffy Super Star Ultra", nds, "USA", 128.0 * MB),
        rom_row(Some(2), KART, nds, "EUR", 32.0 * MB),
        rom_row(None, "PartyWare: Snapped!", dsi, "USA", 8.0 * MB),
    ]
}

/// The GBA section: one header title, one bare file.
fn gba_lines() -> Vec<TitleLine> {
    vec![
        section(Label::SectionGbaGames, COUNTS[3]),
        rom_row(None, "Homebrew", Label::FormGba, "", 0.5 * MB),
        rom_row(None, EMERALD, Label::FormGba, "USA", 16.0 * MB),
    ]
}

/// The end of the 3DS games, then the DS section.
fn crossing_lines() -> Vec<TitleLine> {
    let whole = [Part::Whole, Part::Absent, Part::Absent];
    let games = [
        game_row(Some(1), "Skyglider Resort", "", &bytes(512.0 * MB), whole),
        game_row(Some(2), "Super Jumper 3D Land", "", &bytes(1024.0 * MB), whole),
    ];
    games.into_iter().chain(ds_lines().into_iter().take(TITLE_LIST_ROWS - 2)).collect()
}

/// A list under `filter`, the cursor on line `at`.
pub(super) fn list(
    lines: Vec<TitleLine>,
    filter: TitleFilter,
    (first, total, at): (usize, usize, usize),
    size: f64,
) -> TopScreen {
    let rows = List { rows: lines, cursor: Some(at), first, total };
    let empty = text(Label::EmptyNoTitles);
    let shift = pills_at(filter, &COUNTS);
    let body = TitleList {
        summary: bytes(size),
        empty,
        filter,
        shift,
        focus: Focus::None,
        search: String::new(),
        counts: COUNTS,
        rows,
    };
    TopScreen { hints: actions_hint(true), ..lone(Top::Titles(body)) }
}

/// The DS list with the uninstall prompt's short keys.
fn asked_top() -> TopScreen {
    let hints =
        vec![Hint::new(vec![Key::B], text(Label::ButtonKeep)), Hint::new(vec![Key::A], text(Label::ButtonSelect))];
    ds_asked(hints)
}

/// The DS list under a question with these short keys.
pub(super) fn ds_asked(hints: Vec<Hint>) -> TopScreen {
    let shown = list(ds_lines(), TitleFilter::DsGames, (0, COUNTS[2] + 1, 6), 980.0 * MB);
    focused(TopScreen { hints, ..shown }, Focus::Item)
}

/// The DS game's card, under its questions.
pub(super) fn kart_panel() -> BottomScreen {
    rom_card(&KART_CARD, TitleFilter::DsGames, "6 of 15")
}

/// A game file's card, as the app builds it.
struct Card<'a> {
    name: &'a str,
    publisher: &'a str,
    icon: Option<u32>,
    region: &'a str,
    code: &'a str,
    path: &'a str,
    size: f64,
    save: Option<f64>,
    title_type: Label,
    form: Label,
    /// Forwarder titles that start it.
    icons: &'a [&'a str],
    /// The launcher on the card that starts it.
    via: Option<Label>,
}

fn rom_card(card: &Card, filter: TitleFilter, position: &str) -> BottomScreen {
    let is_gba = card.form == Label::FormGba;
    let table = Table::new(if is_gba { CardType::Gba } else { CardType::Ds }, card.name)
        .tags(&tags("", &[], card.region))
        .said(Attribute::Type, card.title_type)
        .with(Attribute::Form, plain(&file_form(card.form)))
        .with(Attribute::Publisher, plain(card.publisher))
        .with(Attribute::Code, plain(card.code));
    let table = match card.via {
        Some(via) => table.said(Attribute::Via, via),
        None => table,
    };
    let table = if is_gba && card.via.is_none() { table } else { table.said(Attribute::Runs, Label::RunsNative) };
    titles_bottom(table_panel(table, filter, position))
}

const KART_CARD: Card = Card {
    name: KART,
    publisher: "Nintendo",
    icon: Some(2),
    region: "EUR",
    code: "AMCP",
    path: KART_PATH,
    size: 32.0 * MB,
    save: Some(0.5 * MB),
    title_type: Label::TitleTypeDsGame,
    form: Label::FormNds,
    icons: &[],
    via: Some(Label::ViaTwlMenu),
};

const PARTY_CARD: Card = Card {
    name: "PartyWare: Snapped!",
    publisher: "",
    icon: None,
    region: "USA",
    code: "KWSE",
    path: "/roms/dsi/PartyWare Snapped.nds",
    size: 8.0 * MB,
    save: None,
    title_type: Label::TitleTypeDsiware,
    form: Label::FormDsi,
    icons: &[],
    via: Some(Label::ViaTwlMenu),
};

const EMERALD_CARD: Card = Card {
    name: EMERALD,
    publisher: "",
    icon: None,
    region: "USA",
    code: "BPEE",
    path: EMERALD_PATH,
    size: 16.0 * MB,
    save: Some(128.0 * 1024.0),
    title_type: Label::TitleTypeGbaGame,
    form: Label::FormGba,
    icons: &[],
    via: Some(Label::ViaOpenAgbFirm),
};

const BARE_CARD: Card = Card {
    name: "Homebrew",
    publisher: "",
    icon: None,
    region: "",
    code: "",
    path: "/gba/Homebrew.gba",
    size: 0.5 * MB,
    save: None,
    title_type: Label::TitleTypeGbaGame,
    form: Label::FormGba,
    icons: &[],
    via: None,
};

/// DS homebrew: no code, no region, no banner names.
const STARFIELD_CARD: Card = Card {
    name: "Starfield",
    publisher: "",
    icon: None,
    region: "",
    code: "",
    path: "/roms/nds/Starfield.nds",
    size: 0.4 * MB,
    save: None,
    title_type: Label::TitleTypeHomebrew,
    form: Label::FormNds,
    icons: &[],
    via: Some(Label::ViaTwlMenu),
};

/// The game started from two HOME Menu icons.
const STARTED_CARD: Card = Card { icons: &[KART, "Dash Karts DS (DSi)"], ..KART_CARD };

/// Such as "2 HOME Menu icons will stop working".
pub(super) fn icons_break(count: usize) -> String {
    language().locale().counted(Label::PromptIconsBreak, count)
}

/// The DS section, a forwarder beside the game it starts.
fn forwarder_lines() -> Vec<TitleLine> {
    let mut lines = ds_lines();
    let size = bytes(1.2 * MB);
    lines.insert(6, game_row(Some(2), KART, "EUR", &size, [Part::Whole, Part::Absent, Part::Absent]));
    lines
}

/// The DS list on the forwarder, with these keys.
pub(super) fn forwarder_asked(hints: Vec<Hint>) -> TopScreen {
    let shown = list(forwarder_lines(), TitleFilter::DsGames, (0, COUNTS[2] + 2, 6), 981.2 * MB);
    focused(TopScreen { hints, ..shown }, Focus::Item)
}

/// A forwarder's card: its game file there, or gone.
pub(super) fn forwarder(is_there: bool) -> BottomScreen {
    let table = Table::new(CardType::Ds, KART)
        .tags(&tags("", &[], "EUR"))
        .said(Attribute::Type, Label::TitleTypeDsGame)
        .said(Attribute::Form, Label::FormTitleSd)
        .said(Attribute::Via, Label::ViaNdsBootstrap)
        .said(Attribute::Runs, Label::RunsNative)
        .with(Attribute::Publisher, plain("Nintendo"))
        .with(Attribute::Code, plain(if is_there { "ADKE" } else { "" }))
        .played(is_there.then_some((340, 21, "2026-11-24")));
    let table = if is_there { table } else { table.state(Label::StateGameFileMissing, Tone::Warn) };
    titles_bottom(table_panel(table, TitleFilter::DsGames, "6 of 16"))
}

/// A 3DS forwarder with its game, and one without.
fn forwarders() -> Vec<(&'static str, BottomScreen)> {
    vec![
        ("titles-panel-forwarder", forwarder(true)),
        ("titles-panel-forwarder-missing", forwarder(false)),
        ("titles-panel-ds-icons", rom_card(&STARTED_CARD, TitleFilter::DsGames, "7 of 16")),
        ("titles-panel-uninstall-rom-icons", uninstall(&STARTED_CARD, Some(false), (TitleFilter::DsGames, "7 of 16"))),
    ]
}

/// A game file's Properties: banner, header, file and save.
fn groups(card: &Card, internal: &str, save_path: Option<&str>) -> Vec<FactGroup> {
    let names = (!card.publisher.is_empty()).then(|| {
        [
            fact(Label::FactShortName, card.name),
            fact(Label::FactLongName, card.name),
            fact(Label::FactPublisher, card.publisher),
        ]
    });
    let header = [
        fact(Label::FactInternalName, internal),
        fact(Label::FactType, &text(card.title_type)),
        fact(Label::FactGameCode, if card.code.is_empty() { NONE } else { card.code }),
        fact(Label::FactRegion, if card.region.is_empty() { NONE } else { card.region }),
    ];
    let save = card.save.map_or_else(|| own(NONE), bytes);
    let package = vec![
        fact(Label::FactFile, card.path),
        fact(Label::FactSize, &bytes(card.size)),
        fact(Label::FactModified, &format!("{}, 16:20", dates::full(WRITTEN))),
        fact(Label::FactSaveData, &save),
        fact(Label::FactSaveFile, save_path.unwrap_or(NONE)),
    ];
    let title = FactGroup {
        heading: text(Label::GroupTitle),
        facts: names.into_iter().flatten().chain(header).collect(),
        ..FactGroup::default()
    };
    vec![title, FactGroup { heading: text(Label::GroupPackage), facts: package, ..FactGroup::default() }]
}

fn kart_groups() -> Vec<FactGroup> {
    groups(&KART_CARD, "DASHKARTS DS", Some("/roms/nds/saves/Dash Karts DS.sav"))
}

fn emerald_groups() -> Vec<FactGroup> {
    groups(&EMERALD_CARD, "GREEN GEM 01", Some("/gba/Green Gem.sav"))
}

/// A game file's menu: Launch lit for DS games only.
fn rom_actions(name: &str, is_ds: bool) -> BottomScreen {
    let names = [Label::TitleShowInFiles, Label::TitleProperties, Label::TitleUninstall];
    let rows = names.map(|name| super::title_menus::row(name, "", Tone::Plain, true, true));
    let launch = if is_ds {
        super::title_menus::row(Label::TitleLaunch, "", Tone::Plain, true, true)
    } else {
        super::title_menus::launch_off(Label::TitleLaunchNoApp)
    };
    super::title_menus::menu_screen(name, std::iter::once(launch).chain(rows).collect())
}

/// Uninstalling a game file; `save` ticks its save, if any.
fn uninstall(card: &Card, save: Option<bool>, (filter, position): (TitleFilter, &str)) -> BottomScreen {
    let size = Fact { label: text(Label::FactSize), value: bytes(card.size), tone: Tone::Plain, mark: None };
    let choices: Vec<Choice> = save
        .map(|is_on| Choice {
            label: text(Label::FactSaveData),
            value: card.save.map_or_default(bytes),
            tone: Tone::Plain,
            is_on,
            is_enabled: true,
            key: None,
        })
        .into_iter()
        .collect();
    let effect = save.map(|is_on| {
        if is_on {
            Line::new(text(Label::UninstallSavesRemoved), Tone::Warn)
        } else {
            Line::new(text(Label::UninstallSaveKept), Tone::Muted)
        }
    });
    let goes = 1 + usize::from(save == Some(true));
    let undone = Line::new(language().locale().counted(Label::PromptModsUndo, goes), Tone::Muted);
    let icons = (!card.icons.is_empty()).then(|| Line::new(icons_break(card.icons.len()), Tone::Warn));
    let prompt = Prompt {
        title_warning: None,
        subtitle: String::new(),
        title: text(Label::UninstallTitle),
        name: own(card.name),
        lines: effect.into_iter().chain([undone]).chain(icons).collect(),
        cancel: Command::new(Key::B, text(Label::ButtonKeep)),
        facts: vec![size],
        alternative: save.map(|_| Command::new(Key::Select, text(Label::ButtonSelect))),
        choices,
        cursor: 0,
        icon: card.icon.map(|hue| art(48, hue)),
        confirm: Some(Command::new(Key::Y, text(Label::ButtonUninstall))),
        is_dangerous: true,
        hint: String::new(),
    };
    BottomScreen { prompt: Some(prompt.into()), ..rom_card(card, filter, position) }
}

/// The DS and GBA lists, and where 3DS games end.
pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let ds_total = COUNTS[2] + 1;
    vec![
        ("titles-list-ds", list(ds_lines(), TitleFilter::DsGames, (0, ds_total, 6), 980.0 * MB)),
        ("titles-list-gba", list(gba_lines(), TitleFilter::GbaGames, (0, COUNTS[3] + 1, 2), 16.5 * MB)),
        ("titles-list-retro", list(crossing_lines(), TitleFilter::All, (52, COUNTS[0] + 5, 3), 23.1 * 1024.0 * MB)),
        ("titles-list-uninstall-rom", asked_top()),
        ("titles-list-ds-forwarder", list(forwarder_lines(), TitleFilter::DsGames, (0, ds_total + 1, 6), 981.2 * MB)),
        ("titles-properties-ds", properties_top(&kart_groups(), 0)),
        ("titles-properties-gba", properties_top(&emerald_groups(), 0)),
    ]
}

/// Cards, the menu, Properties and the uninstall prompts.
pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    vec![
        ("titles-panel-ds", rom_card(&KART_CARD, TitleFilter::DsGames, "6 of 15")),
        ("titles-panel-dsi", rom_card(&PARTY_CARD, TitleFilter::DsGames, "7 of 15")),
        ("titles-panel-ds-homebrew", rom_card(&STARFIELD_CARD, TitleFilter::DsGames, "8 of 15")),
        ("titles-panel-gba", rom_card(&EMERALD_CARD, TitleFilter::GbaGames, "2 of 2")),
        ("titles-panel-gba-bare", rom_card(&BARE_CARD, TitleFilter::GbaGames, "1 of 2")),
        ("titles-actions-rom", rom_actions(KART, true)),
        ("titles-actions-rom-gba", rom_actions(EMERALD, false)),
        ("titles-panel-uninstall-rom", uninstall(&KART_CARD, Some(false), (TitleFilter::DsGames, "6 of 15"))),
        ("titles-panel-uninstall-rom-save", uninstall(&KART_CARD, Some(true), (TitleFilter::DsGames, "6 of 15"))),
        ("titles-panel-uninstall-rom-alone", uninstall(&BARE_CARD, None, (TitleFilter::GbaGames, "1 of 2"))),
        ("titles-properties-ds", properties_bottom(KART, "Nintendo", Some(2), &kart_groups())),
        ("titles-properties-gba", properties_bottom(EMERALD, "", None, &emerald_groups())),
    ]
    .into_iter()
    .chain(forwarders())
    .collect()
}
