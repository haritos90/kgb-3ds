//! Older systems' games, started by RetroArch's core titles.

use ui::lang::Label;
use ui::model::{
    Attribute, BottomScreen, CardType, Command, FactGroup, Focus, Hint, Key, Line, Part, Prompt, TitleFilter,
    TitleLine, Tone, Top, TopScreen,
};

use super::browse_bottom::{grid, one_item};
use super::lists::{focused, game_row, pills_at, titles_bottom};
use super::roms::{COUNTS, WRITTEN, list, rom_row};
use super::title_more::{asking, cancelled, question};
use super::title_pages::{properties_bottom, properties_top};
use super::title_table::{Card, file_form, panel, plain};
use super::titles::{bytes, fact, section};
use super::{MB, capital, dates, fill, text};

/// A game a card shows.
struct Game {
    name: &'static str,
    path: &'static str,
    size: f64,
    form: Label,
    system: Label,
    position: &'static str,
}

const RACER: Game = Game {
    name: "Sky Racer",
    path: "/roms/snes/Sky Racer.sfc",
    size: 2.0 * MB,
    form: Label::FormSnes,
    system: Label::SystemSnes,
    position: "5 of 6",
};
/// A Mega Drive game, for the longest core name.
const BLASTER: Game = Game {
    name: "Road Blast",
    path: "/roms/gen/Road Blast.gen",
    size: MB,
    form: Label::FormMd,
    system: Label::SystemMd,
    position: "4 of 6",
};
/// A Color file Gambatte refuses: the longest refusal.
const POCKET: Game = Game {
    name: "Pocket Hero",
    path: "/roms/gb/Pocket Hero.cgb",
    size: 0.5 * MB,
    form: Label::FormGbc,
    system: Label::SystemGbc,
    position: "2 of 6",
};
/// The Super NES core the table prefers.
const CORE: &str = "Snes9x 2010";
/// The longest core name, a Mega Drive core's.
const LONGEST_CORE: &str = "Genesis Plus GX Libretro Wide";

/// The section: six games of five systems, by name.
fn lines() -> Vec<TitleLine> {
    vec![
        section(Label::SectionRetroGames, COUNTS[4]),
        rom_row(None, "Brick Breaker", Label::FormA26, "", 4.0 * 1024.0),
        rom_row(None, "Pocket Garden", Label::FormGb, "", 0.5 * MB),
        rom_row(None, "Pocket Garden Color", Label::FormGbc, "", MB),
        rom_row(None, BLASTER.name, BLASTER.form, "", BLASTER.size),
        rom_row(None, RACER.name, RACER.form, "", RACER.size),
        rom_row(None, "Star Quest", Label::FormNes, "", 256.0 * 1024.0),
    ]
}

/// The list, the cursor on Sky Racer.
fn retro_list() -> TopScreen {
    list(lines(), TitleFilter::RetroGames, (0, COUNTS[4] + 1, 5), 4.8 * MB)
}

/// The list the game limit cut while reading older games.
fn cut_list() -> TopScreen {
    let mut lines = lines();
    let first = fill(Label::TextFirst, &[&COUNTS[4].to_string()]);
    let name = fill(Label::FilesSummary, &[&text(Label::SectionRetroGames), &first]);
    lines[0] = TitleLine::Section { name, count: COUNTS[4] };
    list(lines, TitleFilter::RetroGames, (0, COUNTS[4] + 1, 5), 4.8 * MB)
}

/// `filter` unread: other games filled the list, as `counts`.
fn unread_list(filter: TitleFilter, counts: [usize; 7]) -> TopScreen {
    let mut screen = list(Vec::new(), filter, (0, 0, 0), 0.0);
    if let Top::Titles(shown) = &mut screen.body {
        (shown.counts, shown.shift) = (counts, pills_at(filter, &counts));
        (shown.summary, shown.rows.cursor) = (String::new(), None);
        shown.empty = fill(Label::EmptyGamesCut, &["300"]);
    }
    screen
}

/// The list under a question with these short keys.
fn asked(hints: Vec<Hint>) -> TopScreen {
    focused(TopScreen { hints, ..retro_list() }, Focus::Item)
}

/// A game's card: type, form, `via` core and Emulated.
fn card_with(game: &Game, via: Option<&str>) -> BottomScreen {
    let table = Card::new(CardType::Older, game.name)
        .said(Attribute::Type, Label::TitleTypeRetroGame)
        .with(Attribute::Form, plain(&file_form(game.form)))
        .with(Attribute::Via, plain(via.unwrap_or("")))
        .said(Attribute::Runs, Label::RunsEmulated);
    titles_bottom(panel(table, TitleFilter::RetroGames, game.position))
}

/// A game's card, with its core when shown.
fn card(game: &Game) -> BottomScreen {
    card_with(game, (game.form == Label::FormSnes).then_some(CORE))
}

/// A retro HOME icon: system, runner and play.
fn icon_card(name: &str, system: Label, via: &str, publisher: &str, position: &str, is_there: bool) -> BottomScreen {
    let table = Card::new(CardType::Older, name)
        .said(Attribute::Type, system)
        .said(Attribute::Form, Label::FormTitleSd)
        .with(Attribute::Via, plain(via))
        .said(Attribute::Runs, Label::RunsEmulated)
        .with(Attribute::Publisher, plain(publisher))
        .said(Attribute::Encryption, Label::EncryptionDecrypted)
        .played(is_there.then_some((95, 7, "2026-11-28")));
    let table = if is_there { table } else { table.state(Label::StateGameFileMissing, Tone::Warn) };
    titles_bottom(panel(table, TitleFilter::RetroGames, position))
}

/// The section with HOME icons and bare ROMs.
fn icon_lines() -> Vec<TitleLine> {
    let whole = [Part::Whole, Part::Absent, Part::Absent];
    vec![
        section(Label::SectionRetroGames, COUNTS[4]),
        rom_row(None, "Brick Breaker", Label::FormA26, "", 4.0 * 1024.0),
        rom_row(None, "Pocket Garden", Label::FormGb, "", 0.5 * MB),
        game_row(Some(1), "Pocket Lantern Color", "", &bytes(1.6 * MB), whole),
        rom_row(None, BLASTER.name, BLASTER.form, "", BLASTER.size),
        rom_row(None, RACER.name, RACER.form, "", RACER.size),
        game_row(Some(2), "Star Volley 3D", "", &bytes(2.4 * MB), whole),
    ]
}

/// Details: type and system, then the file.
fn groups() -> Vec<FactGroup> {
    let title =
        vec![fact(Label::FactType, &text(Label::TitleTypeRetroGame)), fact(Label::FactSystem, &text(RACER.system))];
    let package = vec![
        fact(Label::FactFile, RACER.path),
        fact(Label::FactSize, &bytes(RACER.size)),
        fact(Label::FactModified, &format!("{}, 16:20", dates::full(WRITTEN))),
    ];
    [(Label::GroupTitle, title), (Label::GroupPackage, package)]
        .map(|(heading, facts)| FactGroup { heading: text(heading), facts, ..FactGroup::default() })
        .into()
}

/// Details for a bundled Red Viper icon.
fn red_viper_groups() -> Vec<FactGroup> {
    let title = vec![
        fact(Label::FactType, &text(Label::TitleTypeRetroGame)),
        fact(Label::FactTitleId, "0004000009310200"),
        fact(Label::FactSystem, &text(Label::SystemVb)),
    ];
    let package = vec![fact(Label::FactSize, &bytes(2.4 * MB)), fact(Label::FactStorage, &text(Label::StorageSd))];
    [(Label::GroupTitle, title), (Label::GroupPackage, package)]
        .map(|(heading, facts)| FactGroup { heading: text(heading), facts, ..FactGroup::default() })
        .into()
}

/// Details once the cores played it three times.
fn played_groups() -> Vec<FactGroup> {
    let started = vec![
        fact(Label::FactPlayTime, &fill(Label::PlayedHours, &["1", "25"])),
        fact(Label::FactLaunches, "3"),
        fact(Label::FactLast, &dates::with("{2026-11-24}")),
    ];
    let group = FactGroup { heading: text(Label::GroupStarted), facts: started, ..FactGroup::default() };
    groups().into_iter().chain([group]).collect()
}

/// Asked before `core` starts, as `said` tells, `jobs` running.
fn launch(game: &Game, said: Label, core: &str, jobs: usize) -> BottomScreen {
    let line = Line::new(fill(said, &[core]), Tone::Muted);
    let prompt = Prompt {
        lines: std::iter::once(line).chain(cancelled(jobs)).collect(),
        confirm: Some(Command::new(Key::Y, text(Label::ButtonLaunch))),
        is_dangerous: jobs > 0,
        ..question(Label::PromptLaunchTitle, game.name, Label::ButtonKeep)
    };
    asking(card(game), prompt)
}

/// No core title for the Super NES is installed.
fn no_core() -> BottomScreen {
    let lines = vec![
        Line::new(fill(Label::PromptCoreMissing, &[&text(RACER.system)]), Tone::Plain),
        Line::new(fill(Label::PromptCoreMissingFix, &[CORE]), Tone::Muted),
    ];
    asking(
        card_with(&RACER, None),
        Prompt { lines, ..question(Label::PromptCannotLaunch, RACER.name, Label::ButtonBack) },
    )
}

/// A core of the system installed, none for this ending.
fn no_core_for_ending() -> BottomScreen {
    let lines = vec![
        Line::new(fill(Label::PromptCoreEndingMissing, &[&text(POCKET.system), "cgb"]), Tone::Plain),
        Line::new(fill(Label::PromptCoreMissingFix, &["Gearboy"]), Tone::Muted),
    ];
    asking(card(&POCKET), Prompt { lines, ..question(Label::PromptCannotLaunch, POCKET.name, Label::ButtonBack) })
}

/// Why the game cannot start: its cause, then the fix.
fn refused(cause: Label, fix: Label) -> BottomScreen {
    let lines = vec![Line::new(capital(cause), Tone::Plain), Line::new(capital(fix), Tone::Muted)];
    asking(card(&RACER), Prompt { lines, ..question(Label::PromptCannotLaunch, RACER.name, Label::ButtonBack) })
}

/// The game's menu: Launch lit.
fn actions() -> BottomScreen {
    let names = [
        Label::TitleLaunch,
        Label::TitleLaunchRetroarch,
        Label::TitleShowInFiles,
        Label::TitleProperties,
        Label::TitleUninstall,
    ];
    let rows = names.map(|name| super::title_menus::row(name, "", Tone::Plain, true, true));
    super::title_menus::menu_screen(RACER.name, rows.into())
}

/// A `.sfc` on the SD card's Options: Open launches it.
fn files_item() -> BottomScreen {
    let mut list = one_item(true, ("Install", "", false));
    list[1].label = text(Label::ActionLaunch);
    grid("Options", "Sky Racer.sfc", 2, list, 1)
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let key = |key, label| Hint::new(vec![key], text(label));
    vec![
        ("titles-list-retro-games", retro_list()),
        ("titles-list-retro-icons", list(icon_lines(), TitleFilter::RetroGames, (0, COUNTS[4] + 1, 3), 7.5 * MB)),
        ("titles-list-retro-cut", cut_list()),
        ("titles-list-retro-unread", unread_list(TitleFilter::RetroGames, [300, 0, 0, 300, 0, 0, 0])),
        ("titles-list-gba-unread", unread_list(TitleFilter::GbaGames, [300, 0, 300, 0, 0, 0, 0])),
        ("titles-list-retro-launch", asked(vec![key(Key::B, Label::ButtonKeep)])),
        ("titles-list-retro-refused", asked(vec![key(Key::B, Label::ButtonBack)])),
        ("titles-properties-retro", properties_top(&groups(), 0)),
        ("titles-properties-retro-played", properties_top(&played_groups(), 0)),
        ("titles-properties-retro-red-viper", properties_top(&red_viper_groups(), 0)),
    ]
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    vec![
        ("titles-panel-retro", card(&RACER)),
        ("titles-panel-retro-bare", card_with(&RACER, None)),
        (
            "titles-panel-retro-icon",
            icon_card("Pocket Lantern Color", Label::SystemGbc, "Gambatte", "Owlfeather", "3 of 6", true),
        ),
        (
            "titles-panel-retro-icon-missing",
            icon_card("Pocket Lantern Color", Label::SystemGbc, "Gambatte", "Owlfeather", "3 of 6", false),
        ),
        (
            "titles-panel-retro-red-viper",
            icon_card("Star Volley 3D", Label::SystemVb, &text(Label::ViaRedViper), "Brindle Works", "6 of 6", true),
        ),
        ("titles-actions-rom-retro", actions()),
        ("titles-panel-retro-launch", launch(&RACER, Label::PromptLaunchCore, CORE, 0)),
        ("titles-panel-retro-launch-busy", launch(&RACER, Label::PromptLaunchCore, CORE, 2)),
        ("titles-panel-retro-launch-longest-core", launch(&BLASTER, Label::PromptLaunchCore, LONGEST_CORE, 0)),
        ("titles-panel-retro-launch-alone", launch(&RACER, Label::PromptLaunchCoreAlone, CORE, 0)),
        ("titles-panel-retro-launch-alone-busy", launch(&BLASTER, Label::PromptLaunchCoreAlone, LONGEST_CORE, 2)),
        ("titles-panel-retro-no-core", no_core()),
        ("titles-panel-retro-no-core-for-ending", no_core_for_ending()),
        ("titles-panel-retro-path-too-long", refused(Label::ErrorCorePathTooLong, Label::FixShortenPath)),
        ("titles-panel-retro-name-unreadable", refused(Label::ErrorCorePathUnreadable, Label::FixRenamePath)),
        ("titles-properties-retro", properties_bottom(RACER.name, "", None, &groups())),
        ("titles-properties-retro-played", properties_bottom(RACER.name, "", None, &played_groups())),
        (
            "titles-properties-retro-red-viper",
            properties_bottom("Star Volley 3D", "Brindle Works", Some(2), &red_viper_groups()),
        ),
        ("browse-grid-retro-game", files_item()),
    ]
}
