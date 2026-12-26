//! The card's table: each attribute as read, else the dash.

use server::catalog::{self, Class, Platform, Store};
use server::firm::agb::GbaMode;
use server::games::Fact;
use server::homebrew::Release;
use server::homebrew::standing::Standing;
use server::platform::{Items, Media, Title};
use server::time::{self, DateFormat};
use server::title_id::{self, Kind};
use server::titles::Family;
use server::titles::ready::Readiness;
use server::titles::rows::News;
use server::titles::title_type::{self, TitleType};
use server::version::Version;
use ui::Label;
use ui::model::{Attribute, CardType, CellValue, Letter, Line, Part, TableCell, TitleDetail, Tone};
use ui::screens;

use super::panel::{self, Look, NONE, PENDING};
use super::release::Recorded;
use super::{State, facts, release};
use crate::language;
use crate::nav::Frame;

/// The widest version, code and counts a cell takes.
const WIDEST_VERSION: &str = "63.63.15";
const WIDEST_CODE: &str = "WWWW";
const WIDEST_COUNT: u64 = 99;
const WIDEST_HOURS: u64 = 9999;
const WIDEST_MINUTES: &str = "59";
const WIDEST_LAUNCHES: u64 = 99_999;

/// The dash: the app has not read this.
pub(super) fn dash() -> CellValue {
    CellValue::Text(NONE.to_string(), Tone::Muted)
}

/// Plain ink, muted while read; nothing is the dash.
pub(super) fn plain(text: impl Into<String>) -> CellValue {
    match text.into() {
        text if text.is_empty() || text == NONE => dash(),
        text if text == PENDING => CellValue::Text(text, Tone::Muted),
        text => CellValue::Text(text, Tone::Plain),
    }
}

/// A label's words in plain ink.
pub(super) fn said(label: Label) -> CellValue {
    plain(language::string(label))
}

/// Such as "NDS file", from the list's form.
pub(super) fn file_form(form: Label) -> String {
    language::fill(Label::FormNamedFile, &[language::text(form)])
}

/// What the app read for one card, attribute by attribute.
pub(super) struct Offer {
    card: CardType,
    values: Vec<(Attribute, CellValue)>,
    /// Base, update and DLC, for their letters.
    parts: [Part; 3],
    /// Whether KGB's record alone tells the version, the standing.
    is_recorded: [bool; 2],
}

impl Offer {
    pub(super) fn new(card: CardType) -> Offer {
        Offer { card, values: Vec::new(), parts: [Part::Absent; 3], is_recorded: [false; 2] }
    }

    /// `value` for `attribute`.
    pub(super) fn with(mut self, attribute: Attribute, value: CellValue) -> Offer {
        self.values.push((attribute, value));
        self
    }

    /// The version of `record`, where nothing read tells one.
    pub(super) fn recorded(mut self, Recorded { version, is_standing }: Recorded<'_>) -> Offer {
        let version = version.filter(|_| self.value(Attribute::Version) == dash());
        self.is_recorded = [version.is_some(), is_standing];
        let Some(version) = version else { return self };
        self.values.retain(|(offered, _)| *offered != Attribute::Version);
        self.with(Attribute::Version, plain(release::in_full(version)))
    }

    /// The pill of what the record alone tells.
    fn mark(&self) -> Option<String> {
        let part = match self.is_recorded {
            [false, false] => return None,
            [true, true] => return Some(language::string(Label::ReleaseRecorded)),
            [true, false] => Label::FactVersion,
            [false, true] => Label::FactStatus,
        };
        Some(language::fill(Label::DetailPair, &[part, Label::ReleaseRecorded].map(language::text)))
    }

    /// The words of `label`, when there is one.
    pub(super) fn said(self, attribute: Attribute, label: Option<Label>) -> Offer {
        self.with(attribute, label.map_or_else(dash, said))
    }

    /// The parts' states and values.
    fn parts(mut self, family: &Family) -> Offer {
        self.parts = family.parts().map(panel::part);
        let [base, update, dlc] = self.parts;
        self.with(Attribute::Base, base_value(base))
            .with(Attribute::Update, update_value(family, update))
            .with(Attribute::Dlc, dlc_value(family, dlc))
    }

    fn value(&self, attribute: Attribute) -> CellValue {
        self.values.iter().find(|(offered, _)| *offered == attribute).map_or_else(dash, |(_, value)| value.clone())
    }

    /// The list's letter before a part's label.
    fn letter(&self, attribute: Attribute) -> Option<Letter> {
        let (label, part) = match attribute {
            Attribute::Base => (Label::PartGame, self.parts[0]),
            Attribute::Update => (Label::PartUpdate, self.parts[1]),
            Attribute::Dlc => (Label::PartDlc, self.parts[2]),
            _ => return None,
        };
        Some(Letter { text: language::string(label), part })
    }

    /// A cell for each attribute the type shows.
    fn cells(&self, date: DateFormat) -> Vec<TableCell> {
        let shown = Attribute::ALL.into_iter().filter(|attribute| self.card.shows(*attribute));
        let cell = |attribute| TableCell {
            attribute,
            label: language::string(label(attribute)),
            value: self.value(attribute),
            widest: widest(self.card, attribute, date),
            letter: self.letter(attribute),
        };
        shown.map(cell).collect()
    }

    /// The card named `name`, without a line or other pills.
    pub(super) fn detail(self, name: String, date: DateFormat) -> TitleDetail {
        TitleDetail {
            name,
            description: String::new(),
            tags: self.mark().into_iter().collect(),
            state: None,
            card: self.card,
            cells: self.cells(date),
        }
    }
}

/// The label of each attribute.
pub(super) fn label(attribute: Attribute) -> Label {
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

/// The types each card names.
fn types(card: CardType) -> &'static [Label] {
    match card {
        CardType::Game => &[Label::TitleTypeGame, Label::TitleTypeDemo, Label::TitleTypeUpdate, Label::TitleTypeDlc],
        CardType::Homebrew => &[Label::TitleTypeHomebrew],
        CardType::System => &[Label::TitleTypeSystem],
        CardType::Ds => &[Label::TitleTypeDsGame, Label::TitleTypeDsiware, Label::TitleTypeHomebrew],
        CardType::Gba => &[Label::TitleTypeGbaGame],
        CardType::Older => &[
            Label::PlatformNes,
            Label::PlatformSuperNes,
            Label::PlatformGameBoy,
            Label::PlatformGameBoyColor,
            Label::PlatformGameGear,
            Label::PlatformPcEngine,
            Label::TitleTypeVirtualConsole,
            Label::TitleTypeRetroGame,
        ],
    }
}

/// The forms each card names: installed titles, then files.
fn forms(card: CardType) -> Vec<String> {
    let titles = [Label::FormTitleSd, Label::FormTitleNand].map(language::string);
    let (cards, files): (&[Label], &[Label]) = match card {
        CardType::Game => (&[Label::StorageGameCard], &[]),
        CardType::Homebrew => (&[], &[Label::FormFile, Label::FormFirm]),
        CardType::Ds => (&[], &[Label::FormNds, Label::FormDsi]),
        CardType::Gba => (&[], &[Label::FormGba]),
        CardType::System | CardType::Older => (&[], &[]),
    };
    let files = files.iter().map(|form| file_form(*form));
    titles.into_iter().chain(cards.iter().map(|card| language::string(*card))).chain(files).collect()
}

/// The programs each card names under Via.
fn vias(card: CardType) -> &'static [Label] {
    match card {
        CardType::Homebrew => &[Label::FlagHomeMenu, Label::ViaHbLauncher, Label::ViaLuma, Label::ViaDsMode],
        CardType::Ds => &[Label::ViaDsMode, Label::ViaNdsBootstrap, Label::ViaTwlMenu],
        CardType::Gba => &[Label::ViaGbaMode, Label::ViaOpenAgbFirm],
        CardType::Older => &[Label::TitleTypeVirtualConsole],
        CardType::Game | CardType::System => &[],
    }
}

/// The widest value `card` shows for `attribute`; columns hold still.
fn widest(card: CardType, attribute: Attribute, date: DateFormat) -> String {
    let said = |labels: &[Label]| labels.iter().map(|label| language::string(*label)).collect::<Vec<_>>();
    let count = |n: u64| language::count(n);
    let texts = match attribute {
        Attribute::Type => said(types(card)),
        Attribute::Form => forms(card),
        Attribute::Via => said(vias(card)),
        Attribute::Runs => said(&[Label::RunsNative, Label::RunsEmulated]),
        Attribute::Base => said(&[Label::ValueNotInstalled]),
        Attribute::Update | Attribute::Version | Attribute::Latest => vec![WIDEST_VERSION.to_string()],
        Attribute::Dlc => {
            let total = format!("{}/{}", count(WIDEST_COUNT), count(WIDEST_COUNT));
            vec![catalog::dlc_status(total, 0, Some(1), |_| true)]
        }
        Attribute::Code => vec![WIDEST_CODE.to_string()],
        Attribute::PlayTime | Attribute::ScreenTime => {
            vec![language::fill(Label::PlayedHours, &[&count(WIDEST_HOURS), WIDEST_MINUTES])]
        }
        Attribute::Launches => vec![count(WIDEST_LAUNCHES)],
        Attribute::Last => time::each_month().map(|day| language::date(day, date)).collect(),
        Attribute::Encryption => said(&[Label::EncryptionDecrypted, Label::EncryptionEncrypted, Label::EncryptionSeed]),
        Attribute::Publisher => Vec::new(),
    };
    screens::card_widest(texts)
}

/// A tick; "Not installed" for parts without the game.
fn base_value(state: Part) -> CellValue {
    match state {
        Part::Whole => CellValue::Mark(Part::Whole),
        Part::Missing => CellValue::Text(language::string(Label::ValueNotInstalled), Tone::Warn),
        Part::Partial | Part::Absent => dash(),
    }
}

/// The ink of a part's words: green whole, amber partial.
fn part_tone(state: Part) -> Tone {
    if state == Part::Partial { Tone::Warn } else { Tone::Good }
}

/// The installed version; with the newest when older.
fn update_value(family: &Family, state: Part) -> CellValue {
    let installed = family.update.as_ref().map(|title| title.version);
    match (state, installed, family.known.update) {
        (Part::Missing, ..) => CellValue::Mark(Part::Missing),
        (Part::Partial, Some(version), Some(newest)) => {
            CellValue::Text(catalog::update_status(Some(version), newest, screens::part_value_fits), Tone::Warn)
        }
        (Part::Whole | Part::Partial, Some(version), _) => {
            CellValue::Text(Version::of_title(version).to_string(), part_tone(state))
        }
        _ => dash(),
    }
}

/// Installed of all, or a tick; older DLC shows versions.
fn dlc_value(family: &Family, state: Part) -> CellValue {
    let Some(dlc) = family.dlc.as_ref() else {
        return if state == Part::Missing { CellValue::Mark(Part::Missing) } else { dash() };
    };
    match (dlc.items, family.known.dlc) {
        (None, _) if dlc.is_reading() => plain(PENDING),
        (Some(Items { installed, total: Some(total) }), newest) => {
            let count = format!("{}/{}", language::count(u64::from(installed)), language::count(u64::from(total)));
            let status = catalog::dlc_status(count, dlc.version, newest, screens::part_value_fits);
            CellValue::Text(status, part_tone(state))
        }
        (_, Some(newest)) if dlc.version < newest => {
            CellValue::Text(catalog::update_status(Some(dlc.version), newest, screens::part_value_fits), Tone::Warn)
        }
        _ => CellValue::Mark(state),
    }
}

/// The card of a title's type.
fn card_type(family: &Family, title_type: TitleType, platform: Option<Platform>) -> CardType {
    match title_type {
        _ if family.starts().is_some() => CardType::Ds,
        _ if family.class == Class::Homebrew => CardType::Homebrew,
        TitleType::System => CardType::System,
        TitleType::DsiWare | TitleType::DsGame => CardType::Ds,
        TitleType::VirtualConsole if platform == Some(Platform::GameBoyAdvance) => CardType::Gba,
        TitleType::VirtualConsole | TitleType::RetroGame => CardType::Older,
        TitleType::GbaGame => CardType::Gba,
        TitleType::Homebrew => CardType::Homebrew,
        TitleType::Game | TitleType::GameCard | TitleType::Demo | TitleType::Update | TitleType::Dlc => CardType::Game,
    }
}

/// What the title is, as its card names it.
fn type_label(family: &Family, card: CardType, title_type: TitleType, platform: Option<Platform>) -> Label {
    match (card, title_type) {
        _ if family.starts().is_some() => Label::TitleTypeDsGame,
        (CardType::Homebrew, _) => Label::TitleTypeHomebrew,
        (CardType::Gba, _) => Label::TitleTypeGbaGame,
        (CardType::Older, _) => platform.and_then(facts::system_label).unwrap_or(Label::TitleTypeVirtualConsole),
        (_, TitleType::GameCard) => Label::TitleTypeGame,
        _ => facts::type_label(title_type),
    }
}

/// On the SD card, the NAND or a game card.
fn title_form(family: &Family) -> Option<Label> {
    family.lead().and_then(|title| title.media).map(|media| match media {
        Media::Sd => Label::FormTitleSd,
        Media::Nand => Label::FormTitleNand,
        Media::GameCard => Label::StorageGameCard,
    })
}

/// What starts the title, where the title or Luma3DS tells.
fn title_via(family: &Family, card: CardType, platform: Option<Platform>, gba: Option<GbaMode>) -> Option<Label> {
    match card {
        CardType::Ds if family.starts().is_some() => Some(Label::ViaNdsBootstrap),
        CardType::Ds | CardType::Homebrew if family.kind() == Kind::DsiWare => Some(Label::ViaDsMode),
        CardType::Homebrew => Some(Label::FlagHomeMenu),
        CardType::Older => platform.map(|_| Label::TitleTypeVirtualConsole),
        CardType::Gba => gba.map(|mode| match mode {
            GbaMode::Nintendo => Label::ViaGbaMode,
            GbaMode::OpenAgbFirm => Label::ViaOpenAgbFirm,
        }),
        CardType::Game | CardType::System | CardType::Ds => None,
    }
}

/// Native on DS and GBA hardware, emulated for older systems.
fn title_runs(card: CardType, platform: Option<Platform>) -> Option<Label> {
    match card {
        CardType::Ds | CardType::Gba => Some(Label::RunsNative),
        CardType::Older => platform.map(|_| Label::RunsEmulated),
        CardType::Game | CardType::Homebrew | CardType::System => None,
    }
}

/// A DSiWare title's game code: its ID's low half.
fn id_code(id: u64) -> String {
    let bytes = title_id::low(id).to_be_bytes();
    let is_code = bytes.iter().all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit());
    if is_code { String::from_utf8_lossy(&bytes).into_owned() } else { String::new() }
}

/// The year, genres and region, for a game's strip.
pub(super) fn tags(table: Option<&Fact>, region: &str) -> Vec<String> {
    let year = table.and_then(|row| row.released).map(|at| time::year(at).to_string());
    let store = table.map(|row| row.store);
    let genres = store.into_iter().flat_map(Store::genres).map(|genre| language::string(facts::genre_label(genre)));
    let tags = year.into_iter().chain(genres).chain([region.to_string()]);
    tags.filter(|tag| !tag.is_empty()).collect()
}

/// The newest release, green when newer, else the dash.
pub(super) fn newer(standing: Standing, release: Option<&Release>) -> CellValue {
    let latest = release.and_then(release::latest).filter(|_| standing == Standing::Outdated);
    latest.map_or_else(dash, |latest| CellValue::Text(latest, Tone::Good))
}

/// The publisher; pending while the icon file is read.
fn publisher(look: &Look, family: &Family) -> CellValue {
    let is_reading = look.named.is_none() && family.members().any(Title::is_reading);
    if is_reading { plain(PENDING) } else { plain(panel::publisher(look, family)) }
}

/// What the listing, tables and SD card tell; play aside.
fn title_offer(family: &Family, look: &Look, news: &News, release: Option<&Release>, gba: Option<GbaMode>) -> Offer {
    let title_type = TitleType::of(family, news.release.is_some());
    let platform = family.table.as_ref().and_then(|row| row.store.platform);
    let card = card_type(family, title_type, platform);
    let code = match family.starts() {
        Some(starts) => starts.code.clone(),
        None if family.kind() == Kind::DsiWare => id_code(family.id),
        None => String::new(),
    };
    let version = title_type::told_version(family, release).map_or_default(|version| version.to_string());
    Offer::new(card)
        .said(Attribute::Type, Some(type_label(family, card, title_type, platform)))
        .said(Attribute::Form, title_form(family))
        .said(Attribute::Via, title_via(family, card, platform, gba))
        .said(Attribute::Runs, title_runs(card, platform))
        .parts(family)
        .with(Attribute::Publisher, publisher(look, family))
        .with(Attribute::Code, plain(code))
        .with(Attribute::Version, plain(version))
        .with(Attribute::Latest, newer(news.standing, release))
}

fn warned(label: Label) -> Line {
    Line::new(language::string(label), Tone::Warn)
}

/// What keeps a DS-type app from starting.
fn state(family: &Family) -> Option<Line> {
    match family.readiness? {
        Readiness::Ready => None,
        Readiness::NoTitle => Some(warned(Label::StoreStandingNoTitle)),
        Readiness::NoFiles => Some(warned(Label::StoreStandingNoFiles)),
        Readiness::Unknown => Some(Line::new(language::string(Label::TitleFilesUnread), Tone::Muted)),
    }
}

/// The card: name, line under it, pills and table.
fn title_detail(offer: Offer, family: &Family, look: &Look, date: DateFormat) -> TitleDetail {
    let is_app = family.class == Class::Homebrew;
    let name = if is_app { panel::app_name(look, family) } else { panel::full_name(look, family) };
    let description = if is_app { panel::app_description(look, &name) } else { String::new() };
    let has_tags = !matches!(offer.card, CardType::Homebrew | CardType::System);
    let gone = family.starts().filter(|starts| starts.is_there == Some(false));
    let mut detail = offer.detail(name, date);
    if has_tags {
        detail.tags.extend(tags(family.table.as_ref(), &look.region));
    }
    let state = gone.map(|_| warned(Label::StateGameFileMissing)).or_else(|| state(family));
    TitleDetail { description, state, ..detail }
}

impl State {
    /// A title's card, its play from the console's record.
    pub(super) fn family_card(&self, frame: &Frame, family: &Family, news: &News, record: Recorded<'_>) -> TitleDetail {
        let (date, look) = (frame.settings.date, self.current_look());
        let game = family.base.as_ref().map(|game| game.id);
        let [time, launches, last] = self.played.values(game, date);
        let is_ahead = self.played.is_last_ahead(game, time::now());
        let last = if is_ahead { CellValue::Text(last, Tone::Warn) } else { plain(last) };
        let release = self.release(news);
        let offer = title_offer(family, look, news, release, self.cached.gba_mode)
            .recorded(record)
            .with(Attribute::PlayTime, plain(time.clone()))
            .with(Attribute::ScreenTime, plain(time))
            .with(Attribute::Launches, plain(launches))
            .with(Attribute::Last, last)
            .with(Attribute::Encryption, self.encryptions.value(family));
        title_detail(offer, family, look, date)
    }
}

#[cfg(test)]
mod tests;
