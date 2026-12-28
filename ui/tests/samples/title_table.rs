//! Title cards as the app builds them, per software type.

use ui::lang::Label;
use ui::model::{
    Attribute, BottomScreen, CardType, CellValue, Letter, Line, Part, TableCell, TitleDetail, TitleFilter, TitlePanel,
    Tone,
};
use ui::screens::{card_widest, part_value_fits};

use super::lists::{MONSTER, SKYGLIDER, title_actions, titles_bottom};
use super::titles::History;
use super::{LONG_TITLE, dates, fill, own, text};

/// What the app has not read.
pub(super) const NONE: &str = "—";
/// The widest version, code and play the app measures.
const WIDEST_VERSION: &str = "63.63.15";
const WIDEST_CODE: &str = "WWWW";
const WIDEST_DLC: &str = "99/99+";
const WIDEST_LAUNCHES: &str = "99999";
const WIDEST_HOURS: &str = "9999";
const WIDEST_MINUTES: &str = "59";
pub(super) const WIDEST_PUBLISHER: &str = "Wide Words Homebrew Collective International";
/// Play at its widest: hours, launches and a day.
pub(super) const WIDEST_PLAY: History = Some((9999 * 60 + 59, 99_999, "2026-09-30"));

pub(super) fn dash() -> CellValue {
    CellValue::Text(own(NONE), Tone::Muted)
}

/// `value` in plain ink; the dash when empty.
pub(super) fn plain(value: &str) -> CellValue {
    if value.is_empty() || value == NONE { dash() } else { CellValue::Text(own(value), Tone::Plain) }
}

/// A label's words in plain ink.
pub(super) fn said(label: Label) -> CellValue {
    plain(&text(label))
}

pub(super) fn toned(value: &str, tone: Tone) -> CellValue {
    CellValue::Text(own(value), tone)
}

/// Such as "NDS file".
pub(super) fn file_form(form: Label) -> String {
    fill(Label::FormNamedFile, &[&text(form)])
}

fn label(attribute: Attribute) -> Label {
    match attribute {
        Attribute::Type => Label::FactType,
        Attribute::Form => Label::CardForm,
        Attribute::Via => Label::CardVia,
        Attribute::Runs => Label::CardRuns,
        Attribute::Base => Label::FilesPartBase,
        Attribute::Update => Label::FilesPartUpdate,
        Attribute::Dlc => Label::FilesPartDlc,
        Attribute::Publisher => Label::FactPublisher,
        Attribute::Code => Label::ReleaseCode,
        Attribute::Version => Label::FactVersion,
        Attribute::Latest => Label::ReleaseLatest,
        Attribute::PlayTime => Label::FactPlayTime,
        Attribute::ScreenTime => Label::FactScreenTime,
        Attribute::Launches => Label::FactLaunches,
        Attribute::Last => Label::FactLast,
        Attribute::Encryption => Label::CardEncryption,
    }
}

/// The values a type shows under `attribute`, for the widest.
fn lists(card: CardType, attribute: Attribute) -> Vec<String> {
    let said = |labels: &[Label]| labels.iter().map(|label| text(*label)).collect::<Vec<_>>();
    let titles = [Label::FormTitleSd, Label::FormTitleNand];
    let files = |forms: &[Label]| said(&titles).into_iter().chain(forms.iter().map(|form| file_form(*form))).collect();
    match (attribute, card) {
        (Attribute::Type, CardType::Game) => {
            said(&[Label::TitleTypeGame, Label::TitleTypeDemo, Label::TitleTypeUpdate, Label::TitleTypeDlc])
        }
        (Attribute::Type, CardType::Homebrew) => said(&[Label::TitleTypeHomebrew]),
        (Attribute::Type, CardType::System) => said(&[Label::TitleTypeSystem]),
        (Attribute::Type, CardType::Ds) => {
            said(&[Label::TitleTypeDsGame, Label::TitleTypeDsiware, Label::TitleTypeHomebrew])
        }
        (Attribute::Type, CardType::Gba) => said(&[Label::TitleTypeGbaGame]),
        (Attribute::Type, CardType::Older) => said(&[
            Label::PlatformNes,
            Label::PlatformSuperNes,
            Label::PlatformGameBoy,
            Label::PlatformGameBoyColor,
            Label::PlatformGameGear,
            Label::PlatformPcEngine,
            Label::TitleTypeVirtualConsole,
            Label::TitleTypeRetroGame,
            Label::SystemNes,
            Label::SystemSnes,
            Label::SystemMd,
            Label::SystemSms,
            Label::SystemGg,
            Label::SystemSg,
            Label::SystemGb,
            Label::SystemGbc,
            Label::SystemPce,
            Label::SystemVb,
            Label::SystemNgp,
            Label::SystemWs,
            Label::SystemA26,
            Label::SystemA78,
            Label::SystemMin,
        ]),
        (Attribute::Form, CardType::Game) => said(&[titles[0], titles[1], Label::StorageGameCard]),
        (Attribute::Form, CardType::Homebrew) => files(&[Label::FormFile, Label::FormFirm]),
        (Attribute::Form, CardType::Ds) => files(&[Label::FormNds, Label::FormDsi]),
        (Attribute::Form, CardType::Gba) => files(&[Label::FormGba]),
        (Attribute::Form, _) => said(&titles),
        (Attribute::Via, CardType::Homebrew) => {
            said(&[Label::FlagHomeMenu, Label::ViaHbLauncher, Label::ViaLuma, Label::ViaDsMode])
        }
        (Attribute::Via, CardType::Ds) => said(&[Label::ViaDsMode, Label::ViaNdsBootstrap, Label::ViaTwlMenu]),
        (Attribute::Via, CardType::Gba) => said(&[Label::ViaGbaMode, Label::ViaOpenAgbFirm]),
        (Attribute::Via, CardType::Older) => said(&[Label::TitleTypeVirtualConsole, Label::ViaRedViper]),
        (Attribute::Runs, _) => said(&[Label::RunsNative, Label::RunsEmulated]),
        (Attribute::Base, _) => said(&[Label::ValueNotInstalled]),
        (Attribute::Update | Attribute::Version | Attribute::Latest, _) => vec![own(WIDEST_VERSION)],
        (Attribute::Dlc, _) => vec![own(WIDEST_DLC)],
        (Attribute::Code, _) => vec![own(WIDEST_CODE)],
        (Attribute::PlayTime | Attribute::ScreenTime, _) => {
            vec![fill(Label::PlayedHours, &[WIDEST_HOURS, WIDEST_MINUTES])]
        }
        (Attribute::Launches, _) => vec![own(WIDEST_LAUNCHES)],
        (Attribute::Last, _) => (1..=12).map(|number| dates::measured(&format!("2026-{number:02}-28"))).collect(),
        (Attribute::Encryption, _) => {
            said(&[Label::EncryptionDecrypted, Label::EncryptionEncrypted, Label::EncryptionSeed])
        }
        (Attribute::Via | Attribute::Publisher, _) => Vec::new(),
    }
}

/// A card: type, name, pills and what was read.
#[derive(Clone)]
pub(super) struct Card {
    kind: CardType,
    name: String,
    description: String,
    tags: Vec<String>,
    state: Option<Line>,
    values: Vec<(Attribute, CellValue)>,
    parts: [Part; 3],
}

impl Card {
    /// Every attribute the dash until given.
    pub(super) fn new(card: CardType, name: &str) -> Card {
        Card {
            kind: card,
            name: own(name),
            description: String::new(),
            tags: Vec::new(),
            state: None,
            values: Vec::new(),
            parts: [Part::Absent; 3],
        }
    }

    pub(super) fn with(mut self, attribute: Attribute, value: CellValue) -> Card {
        self.values.retain(|(given, _)| *given != attribute);
        self.values.push((attribute, value));
        self
    }

    /// A label's words under `attribute`.
    pub(super) fn said(self, attribute: Attribute, label: Label) -> Card {
        self.with(attribute, said(label))
    }

    pub(super) fn tags(mut self, tags: &[String]) -> Card {
        self.tags = tags.to_vec();
        self
    }

    pub(super) fn state(mut self, label: Label, tone: Tone) -> Card {
        self.state = Some(Line::new(text(label), tone));
        self
    }

    pub(super) fn description(mut self, description: &str) -> Card {
        self.description = own(description);
        self
    }

    /// Base, update and DLC: their states and values.
    pub(super) fn parts(mut self, parts: [Part; 3], [base, update, dlc]: [CellValue; 3]) -> Card {
        self.parts = parts;
        self.with(Attribute::Base, base).with(Attribute::Update, update).with(Attribute::Dlc, dlc)
    }

    /// Play or screen time, launches and last day, as written.
    pub(super) fn played(self, history: History) -> Card {
        let Some((minutes, launches, day)) = history else {
            let none = [Attribute::PlayTime, Attribute::ScreenTime, Attribute::Launches, Attribute::Last];
            return none.into_iter().fold(self, |card, attribute| card.with(attribute, dash()));
        };
        let (hours, rest) = ((minutes / 60).to_string(), (minutes % 60).to_string());
        let time = match minutes / 60 {
            0 => fill(Label::PlayedMinutes, &[&rest]),
            _ => fill(Label::PlayedHours, &[&hours, &rest]),
        };
        self.with(Attribute::PlayTime, plain(&time))
            .with(Attribute::ScreenTime, plain(&time))
            .with(Attribute::Launches, plain(&launches.to_string()))
            .with(Attribute::Last, plain(&dates::full(day)))
    }

    fn letter(&self, attribute: Attribute) -> Option<Letter> {
        let (letter, part) = match attribute {
            Attribute::Base => (Label::PartGame, self.parts[0]),
            Attribute::Update => (Label::PartUpdate, self.parts[1]),
            Attribute::Dlc => (Label::PartDlc, self.parts[2]),
            _ => return None,
        };
        Some(Letter { text: text(letter), part })
    }

    pub(super) fn detail(self) -> TitleDetail {
        let value =
            |attribute| self.values.iter().find(|(given, _)| *given == attribute).map(|(_, value)| value.clone());
        let cell = |attribute| TableCell {
            attribute,
            label: text(label(attribute)),
            value: value(attribute).unwrap_or_else(dash),
            widest: card_widest(lists(self.kind, attribute)),
            letter: self.letter(attribute),
        };
        let shown = Attribute::ALL.into_iter().filter(|attribute| self.kind.shows(*attribute));
        TitleDetail {
            cells: shown.map(cell).collect(),
            name: self.name,
            description: self.description,
            tags: self.tags,
            state: self.state,
            card: self.kind,
        }
    }
}

/// The year, genres and region, as the strip shows.
pub(super) fn tags(year: &str, genres: &[Label], region: &str) -> Vec<String> {
    let genres = genres.iter().map(|genre| text(*genre));
    [own(year)].into_iter().chain(genres).chain([own(region)]).filter(|tag| !tag.is_empty()).collect()
}

/// A 3DS game on the SD card, all parts whole.
pub(super) fn game(name: &str) -> Card {
    let parts = [CellValue::Mark(Part::Whole), toned("1.1.0", Tone::Good), toned("14/14", Tone::Good)];
    Card::new(CardType::Game, name)
        .tags(&tags("2015", &[Label::GenreAction, Label::GenreRolePlaying], "USA"))
        .said(Attribute::Type, Label::TitleTypeGame)
        .said(Attribute::Form, Label::FormTitleSd)
        .parts([Part::Whole; 3], parts)
        .with(Attribute::Publisher, plain("QUARRIX"))
        .said(Attribute::Encryption, Label::EncryptionEncrypted)
        .played(Some((5200, 124, "2026-11-21")))
}

/// `card` on the Titles screen, seventh of 54.
pub(super) fn card_of(card: Card) -> BottomScreen {
    titles_bottom(panel(card, TitleFilter::All, "7 of 54"))
}

pub(super) fn panel(card: Card, filter: TitleFilter, position: &str) -> TitlePanel {
    let actions = title_actions(true);
    TitlePanel { item: Some(card.detail()), position: own(position), filter, shift: 0, actions, is_searched: false }
}

/// An update installed without its game.
fn update_alone() -> Card {
    let parts = [toned(&text(Label::ValueNotInstalled), Tone::Warn), toned("1.4.0", Tone::Good), dash()];
    game("Crystal Harbor 3D")
        .tags(&tags("2015", &[Label::GenreAdventure], "USA"))
        .said(Attribute::Type, Label::TitleTypeUpdate)
        .parts([Part::Missing, Part::Whole, Part::Absent], parts)
        .with(Attribute::Publisher, dash())
        .said(Attribute::Encryption, Label::EncryptionSeed)
        .played(None)
}

/// A DSiWare game in the console's own memory.
fn dsiware_game() -> Card {
    Card::new(CardType::Ds, "Sketch Studio")
        .tags(&tags("2009", &[Label::GenreLifestyle], "USA"))
        .said(Attribute::Type, Label::TitleTypeDsiware)
        .said(Attribute::Form, Label::FormTitleNand)
        .said(Attribute::Via, Label::ViaDsMode)
        .said(Attribute::Runs, Label::RunsNative)
        .with(Attribute::Publisher, plain("Paper Kite"))
        .with(Attribute::Code, plain("K22E"))
        .played(Some((95, 6, "2026-10-04")))
}

/// A GBA game installed as a title.
fn gba_title() -> Card {
    Card::new(CardType::Gba, "Green Gem")
        .tags(&tags("2002", &[Label::GenrePlatformer], "EUR"))
        .said(Attribute::Type, Label::TitleTypeGbaGame)
        .said(Attribute::Form, Label::FormTitleSd)
        .said(Attribute::Via, Label::ViaGbaMode)
        .said(Attribute::Runs, Label::RunsNative)
        .with(Attribute::Publisher, plain("Brindle Works"))
        .said(Attribute::Encryption, Label::EncryptionEncrypted)
        .played(Some((240, 9, "2026-12-03")))
}

/// A Game Boy game in the Virtual Console.
fn game_boy() -> Card {
    Card::new(CardType::Older, "Pocket Lantern")
        .tags(&tags("1995", &[Label::GenrePuzzle], "EUR"))
        .said(Attribute::Type, Label::PlatformGameBoy)
        .said(Attribute::Form, Label::FormTitleSd)
        .said(Attribute::Via, Label::TitleTypeVirtualConsole)
        .said(Attribute::Runs, Label::RunsEmulated)
        .with(Attribute::Publisher, plain("Owlfeather"))
        .said(Attribute::Encryption, Label::EncryptionEncrypted)
        .played(Some((61, 3, "2026-11-30")))
}

/// A Virtual Console title without the games table's facts.
fn older_unknown() -> Card {
    Card::new(CardType::Older, "Retro Arcade Pack")
        .said(Attribute::Type, Label::TitleTypeVirtualConsole)
        .said(Attribute::Form, Label::FormTitleSd)
        .played(None)
}

/// Every attribute at its widest, the strip full.
fn widest(card: CardType) -> Card {
    let widest = |attribute| plain(&card_widest(lists(card, attribute)));
    let filled = Attribute::ALL.into_iter().filter(|attribute| card.shows(*attribute));
    let full = filled.fold(Card::new(card, LONG_TITLE), |made, attribute| made.with(attribute, widest(attribute)));
    let genres = [Label::GenreAction, Label::GenreAdventure, Label::GenrePuzzle, Label::GenreRolePlaying];
    let parts = [CellValue::Mark(Part::Whole), older("34.34.0", WIDEST_VERSION), toned("12/14", Tone::Warn)];
    full.tags(&tags("1999", &genres, "EUR"))
        .with(Attribute::Publisher, plain(WIDEST_PUBLISHER))
        .parts([Part::Whole, Part::Partial, Part::Partial], parts)
        .with(Attribute::Latest, toned(WIDEST_VERSION, Tone::Good))
        .played(WIDEST_PLAY)
}

/// Older and newest in amber; the newest alone if wider.
fn older(installed: &str, newest: &str) -> CellValue {
    let both = format!("{installed}/{newest}");
    toned(if part_value_fits(&both) { &both } else { newest }, Tone::Warn)
}

/// A game with its parts in these states.
fn parts(name: &str, parts: [Part; 3], values: [CellValue; 3]) -> BottomScreen {
    card_of(game(name).parts(parts, values))
}

/// Base, update and DLC in each state the list shows.
fn part_states() -> Vec<(&'static str, BottomScreen)> {
    let (tick, cross) = (CellValue::Mark(Part::Whole), CellValue::Mark(Part::Missing));
    let not_installed = toned(&text(Label::ValueNotInstalled), Tone::Warn);
    let (current, some) = (toned("1.1.0", Tone::Good), toned("12/14", Tone::Warn));
    let (whole, partial, missing, absent) = (Part::Whole, Part::Partial, Part::Missing, Part::Absent);
    vec![
        ("titles-panel-missing", parts(MONSTER, [missing, whole, absent], [not_installed, current.clone(), dash()])),
        ("titles-panel-partial", parts(MONSTER, [whole, whole, partial], [tick.clone(), current, some.clone()])),
        (
            "titles-panel-older",
            parts(MONSTER, [whole, partial, partial], [tick.clone(), older("1.0.0", "1.1.0"), some.clone()]),
        ),
        (
            "titles-panel-older-wide",
            parts(MONSTER, [whole, partial, partial], [tick.clone(), older("34.34.0", "63.63.15"), some.clone()]),
        ),
        ("titles-panel-update-missing", parts(MONSTER, [whole, missing, partial], [tick.clone(), cross, some])),
        (
            "titles-panel-dlc-newer",
            parts(MONSTER, [whole, absent, partial], [tick.clone(), dash(), toned("12/12+", Tone::Warn)]),
        ),
        ("titles-panel-game", parts(SKYGLIDER, [whole, absent, absent], [tick, dash(), dash()])),
    ]
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let cards = vec![
        ("titles-panel-update-alone", card_of(update_alone())),
        ("titles-panel-dsiware-game", titles_bottom(panel(dsiware_game(), TitleFilter::DsGames, "9 of 15"))),
        ("titles-panel-gba-title", titles_bottom(panel(gba_title(), TitleFilter::GbaGames, "1 of 2"))),
        (
            "titles-panel-gba-title-open-agb-firm",
            titles_bottom(panel(
                gba_title().said(Attribute::Via, Label::ViaOpenAgbFirm),
                TitleFilter::GbaGames,
                "1 of 2",
            )),
        ),
        ("titles-panel-game-boy", card_of(game_boy())),
        ("titles-panel-older-unknown", card_of(older_unknown())),
        ("titles-panel-widest-game", card_of(widest(CardType::Game))),
        ("titles-panel-widest-system", card_of(widest(CardType::System))),
        ("titles-panel-widest-ds", card_of(widest(CardType::Ds))),
        ("titles-panel-widest-gba", card_of(widest(CardType::Gba))),
        ("titles-panel-widest-older", card_of(widest(CardType::Older))),
        ("titles-panel-widest-homebrew", card_of(widest(CardType::Homebrew).tags(&[]))),
    ];
    cards.into_iter().chain(part_states()).collect()
}
