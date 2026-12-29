//! The card's table: each attribute as read, else the dash.

mod layout;

use server::catalog::{self, Class, Platform, Store};
use server::firm::agb::GbaMode;
use server::games::Fact;
use server::homebrew::Release;
use server::homebrew::standing::Standing;
use server::platform::{Items, Media, Runner, Starts, Title};
use server::retroarch::Core;
use server::time::{self, DateFormat};
use server::title_id::{self, Kind};
use server::titles::Family;
use server::titles::forwarder::{self, Target};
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

    #[inline(never)]
    fn push(&mut self, attribute: Attribute, value: CellValue) {
        self.values.push((attribute, value));
    }

    /// `value` for `attribute`.
    pub(super) fn with(&mut self, attribute: Attribute, value: CellValue) -> &mut Self {
        self.push(attribute, value);
        self
    }

    /// The version of `record`, where nothing read tells one.
    #[inline(never)]
    pub(super) fn recorded(&mut self, Recorded { version, is_standing }: Recorded<'_>) -> &mut Self {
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
    #[inline(never)]
    pub(super) fn said(&mut self, attribute: Attribute, label: Option<Label>) -> &mut Self {
        self.push(attribute, label.map_or_else(dash, said));
        self
    }

    /// The parts' states and values.
    #[inline(never)]
    fn parts(&mut self, family: &Family) -> &mut Self {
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
        let mut cells = Vec::new();
        for attribute in Attribute::ALL {
            if self.card.shows(attribute) {
                cells.push(TableCell {
                    attribute,
                    label: language::string(layout::label(attribute)),
                    value: self.value(attribute),
                    widest: layout::widest(self.card, attribute, date),
                    letter: self.letter(attribute),
                });
            }
        }
        cells
    }

    /// The card named `name`, without a line or other pills.
    #[inline(never)]
    pub(super) fn detail(&self, name: String, date: DateFormat) -> TitleDetail {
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
        _ if family.class == Class::Homebrew && family.starts().is_none() => CardType::Homebrew,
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
    if let Some(starts) = family.starts() {
        return match forwarder::target(starts) {
            Target::Ds => Label::TitleTypeDsGame,
            Target::Gba => Label::TitleTypeGbaGame,
            Target::Retro(system) => system.name(),
            Target::RetroOther => Label::TitleTypeRetroGame,
        };
    }
    match (card, title_type) {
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

/// What starts a forwarder or icon, if read or installed.
fn starts_via(starts: &Starts, installed: Option<&str>) -> CellValue {
    match &starts.runner {
        Runner::RedViper => said(Label::ViaRedViper),
        Runner::Core(info) => plain(Core::by_key(&info.key).map_or(info.key.as_str(), |core| core.short_name())),
        Runner::Card => match forwarder::target(starts) {
            Target::Ds => said(Label::ViaNdsBootstrap),
            Target::Retro(_) => installed.map_or_else(dash, plain),
            Target::Gba | Target::RetroOther => dash(),
        },
    }
}

/// What starts the title, where the title or Luma3DS tells.
fn title_via(
    family: &Family,
    card: CardType,
    platform: Option<Platform>,
    gba: Option<GbaMode>,
    installed: Option<&str>,
) -> CellValue {
    if let Some(starts) = family.starts() {
        return starts_via(starts, installed);
    }
    match card {
        CardType::Ds | CardType::Homebrew if family.kind() == Kind::DsiWare => said(Label::ViaDsMode),
        CardType::Homebrew => said(Label::FlagHomeMenu),
        CardType::Older => platform.map_or_else(dash, |_| said(Label::TitleTypeVirtualConsole)),
        CardType::Gba => gba.map_or_else(dash, |mode| {
            said(match mode {
                GbaMode::Nintendo => Label::ViaGbaMode,
                GbaMode::OpenAgbFirm => Label::ViaOpenAgbFirm,
            })
        }),
        CardType::Game | CardType::System | CardType::Ds => dash(),
    }
}

/// Native on DS and GBA hardware, emulated for older systems.
fn title_runs(family: &Family, card: CardType, platform: Option<Platform>) -> Option<Label> {
    if let Some(starts) = family.starts() {
        return match forwarder::target(starts) {
            Target::Ds => Some(Label::RunsNative),
            Target::Retro(_) | Target::RetroOther => Some(Label::RunsEmulated),
            Target::Gba => matches!(starts.runner, Runner::Core(_)).then_some(Label::RunsEmulated),
        };
    }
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
#[inline(never)]
fn title_offer(
    family: &Family,
    look: &Look,
    news: &News,
    release: Option<&Release>,
    gba: Option<GbaMode>,
    installed: Option<&str>,
) -> Offer {
    let title_type = TitleType::of(family, news.release.is_some());
    let platform = family.table.as_ref().and_then(|row| row.store.platform);
    let card = card_type(family, title_type, platform);
    let code = match family.starts() {
        Some(starts) => starts.code.clone(),
        None if family.kind() == Kind::DsiWare => id_code(family.id),
        None => String::new(),
    };
    let version = title_type::told_version(family, release).map_or_default(|version| version.to_string());
    let mut offer = Offer::new(card);
    offer
        .said(Attribute::Type, Some(type_label(family, card, title_type, platform)))
        .said(Attribute::Form, title_form(family))
        .with(Attribute::Via, title_via(family, card, platform, gba, installed))
        .said(Attribute::Runs, title_runs(family, card, platform))
        .parts(family)
        .with(Attribute::Publisher, publisher(look, family))
        .with(Attribute::Code, plain(code))
        .with(Attribute::Version, plain(version))
        .with(Attribute::Latest, newer(news.standing, release));
    offer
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
#[inline(never)]
fn title_detail(offer: &Offer, family: &Family, look: &Look, date: DateFormat) -> TitleDetail {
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
    #[inline(never)]
    pub(super) fn family_card(&self, frame: &Frame, family: &Family, news: &News, record: Recorded<'_>) -> TitleDetail {
        let (date, look) = (frame.settings.date, self.current_look());
        let game = family.base.as_ref().map(|game| game.id);
        let [time, launches, last] = self.played.values(game, date);
        let is_ahead = self.played.is_last_ahead(game, time::now());
        let last = if is_ahead { CellValue::Text(last, Tone::Warn) } else { plain(last) };
        let release = self.release(news);
        let installed = family.starts().filter(|starts| matches!(starts.runner, Runner::Card)).and_then(|starts| {
            let Target::Retro(system) = forwarder::target(starts) else { return None };
            frame
                .app
                .plat
                .with_known_titles_now(|titles, _| {
                    system.installed(titles, &starts.path).map(|(core, _)| core.short_name())
                })
                .flatten()
        });
        let mut offer = title_offer(family, look, news, release, self.cached.gba_mode, installed);
        offer
            .recorded(record)
            .with(Attribute::PlayTime, plain(time.clone()))
            .with(Attribute::ScreenTime, plain(time))
            .with(Attribute::Launches, plain(launches))
            .with(Attribute::Last, last)
            .with(Attribute::Encryption, self.encryptions.value(family));
        title_detail(&offer, family, look, date)
    }
}

#[cfg(test)]
mod tests;
