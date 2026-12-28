//! All that is known of a row, in groups.

use std::sync::Arc;
use std::time::Instant;

use server::banner;
use server::catalog::Class;
use server::firm::Firm;
use server::platform::{Fs, Media, Title};
use server::retroarch;
use server::smdh::{self, Details};
use server::time::{self, DateFormat, TimeFormat};
use server::title_id::Kind;
use server::title_id::Slot;
use server::titles::contents::Contents;
use server::titles::forwarder::{self, Target};
use server::titles::homebrew::{self, HomebrewFile};
use server::titles::rows::{News, Row, RowId};
use server::titles::title_type::{self, TitleType};
use server::titles::{self as families, Family};
use server::version::Version;
use ui::model::{Bottom, FactGroup, FactRow, Key, Pair, Tone, Top};
use ui::screens::{PROPERTY_WINDOW, property_rows};
use ui::{Label, Language};

use super::facts::{self, Found};
use super::panel::{self, NONE, PENDING, fact, title_id};
use super::{Built, Origin, Page, State, firm, patching, release, rom};
use crate::app::App;
use crate::language;
pub(super) use crate::nav::fact_page::group;
use crate::nav::fact_page::{self, Head, scrolled};
use crate::nav::files::kinds;
use crate::nav::lane::Lane;
use crate::nav::{Frame, Keys};
use crate::period::RETRY_PAUSE;
use crate::platform::Platform;

/// A title's extra data and its bytes on the card.
#[derive(Clone, Copy)]
struct Extdata {
    id: u64,
    bytes: Option<u64>,
}

/// What a title says of itself.
enum Described {
    Icon(Details),
    /// A DSiWare title's, which has no icon file.
    Banner(banner::Names),
}

/// What one reading of a row found.
struct Read {
    id: RowId,
    described: Option<Described>,
    /// The game part's; none for a file or when unlisted.
    contents: Option<Contents>,
    extdata: Option<Extdata>,
}

/// What the page's rows were built from.
#[derive(Clone, PartialEq)]
struct PageKey {
    row: RowId,
    built: Option<Built>,
    /// Readings of the row, tickets, saves, play and mods.
    readings: [u32; 5],
    language: Language,
    date: DateFormat,
    time: TimeFormat,
}

#[derive(Default)]
pub struct Properties {
    lane: Lane<Read>,
    known: Option<Read>,
    /// Readings taken, so the page follows them.
    readings: u32,
    /// The page's rows, long values wrapped.
    page: Option<(PageKey, Vec<FactRow>)>,
    /// Pixels scrolled.
    offset: i32,
    /// The earliest the next reading starts.
    pause: Option<Instant>,
}

/// Where a row's facts are read from.
enum Source {
    Titles { parts: Vec<(u64, Media)>, game: Option<(u64, Media)> },
    File(String),
}

impl Properties {
    /// Drops the built rows so they build again.
    pub fn forget(&mut self) {
        self.page = None;
    }

    /// The reading of `id`; none while it runs.
    fn of(&self, id: &RowId) -> Option<&Read> {
        self.known.as_ref().filter(|read| read.id == *id)
    }

    /// Takes a finished reading; starts one for `row`.
    pub fn prepare(&mut self, app: &App, row: Option<&Row>) {
        if let Some(read) = self.lane.take() {
            self.known = Some(read);
            self.readings = self.readings.wrapping_add(1);
        }
        let Some((row, id)) = row.and_then(|row| row.id().map(|id| (row, id))) else { return };
        let is_paused = self.pause.is_some_and(|until| Instant::now() < until);
        if self.of(&id).is_some() || is_paused || !self.lane.is_free() {
            return;
        }
        let place = |title: &Title| (title.id, title.media.unwrap_or(Media::Sd));
        let source = match row {
            Row::Title { family, .. } => {
                Source::Titles { parts: family.members().map(place).collect(), game: family.base.as_ref().map(place) }
            }
            Row::File { file, .. } => Source::File(file.path.clone()),
            Row::Section { .. } | Row::Firm { .. } | Row::Rom { .. } => return,
        };
        let (plat, fs, language): (_, Arc<dyn Fs>, usize) =
            (app.plat.clone(), app.sd.clone(), app.plat.icon_language());
        let job = move || read(plat.as_ref(), fs.as_ref(), source, id, language);
        self.pause = (!self.lane.start(app, job)).then(|| Instant::now() + RETRY_PAUSE);
    }
}

/// The part's icon file, or a DSiWare title's DS banner.
fn describe(plat: &dyn Platform, part: u64, media: Media, language: usize) -> Option<Described> {
    if Kind::of(part) == Kind::DsiWare {
        let bytes = plat.banner_file(part, media).ok()?;
        return banner::names(&bytes, language).map(Described::Banner);
    }
    let bytes = plat.icon_file(part, media).ok()?;
    smdh::details(&bytes, language).map(Described::Icon)
}

/// Reads the icon file, the game's contents and extra data.
fn read(plat: &dyn Platform, fs: &dyn Fs, source: Source, id: RowId, language: usize) -> Read {
    let (described, game) = match source {
        Source::Titles { parts, game } => {
            (parts.into_iter().find_map(|(part, media)| describe(plat, part, media, language)), game)
        }
        Source::File(path) => {
            let bytes = homebrew::read_icon(fs, &path).ok().flatten();
            (bytes.and_then(|bytes| smdh::details(&bytes, language)).map(Described::Icon), None)
        }
    };
    let contents = game.and_then(|(title, media)| plat.contents(title, media)).map(|listed| Contents::of(&listed));
    let extdata = game.and_then(|(title, media)| {
        let id = plat.extdata_id(title, media)?;
        Some(Extdata { id, bytes: families::extdata_bytes(fs, title, id) })
    });
    Read { id, described, contents, extdata }
}

/// What a reading's icon file or banner gave.
fn found(read: Option<&Read>) -> Found<'_> {
    match read.map(|read| &read.described) {
        None => Found::Reading,
        Some(None) => Found::Absent,
        Some(Some(Described::Icon(details))) => Found::Icon(details),
        Some(Some(Described::Banner(names))) => Found::Banner(names),
    }
}

/// The moment `at` in the chosen patterns, or a dash.
pub(super) fn moment(frame: &Frame, at: Option<u64>) -> String {
    at.map_or_else(|| NONE.to_string(), |at| language::moment(at, frame.settings.date, frame.settings.time))
}

/// A reading's field: pending, absent or `value`.
fn read_value<T: Copy>(read: Option<&Read>, field: fn(&Read) -> Option<T>, value: impl Fn(T) -> String) -> String {
    match read.map(field) {
        None => PENDING.to_string(),
        Some(None) => NONE.to_string(),
        Some(Some(found)) => value(found),
    }
}

/// A size, a dash for none.
fn size_or_none(bytes: Option<u64>) -> String {
    bytes.map_or_else(|| NONE.to_string(), language::size)
}

/// `group` with the facts dated after the clock marked.
pub(super) fn flagged(group: FactGroup, dates: &[(Label, Option<u64>)]) -> FactGroup {
    let now = time::now();
    let is_ahead = |label: &str| {
        dates.iter().any(|(name, at)| language::text(*name) == label && at.is_some_and(|at| panel::is_ahead(at, now)))
    };
    let ahead = group.facts.iter().enumerate().filter(|(_, fact)| is_ahead(&fact.label));
    let toned: Vec<(usize, Tone)> = ahead.map(|(at, _)| (at, Tone::Warn)).collect();
    let note = if toned.is_empty() { String::new() } else { language::string(Label::NoteClockAhead) };
    FactGroup { toned, note, ..group }
}

impl State {
    /// Opens the page at its top.
    pub(super) fn open_properties(&mut self, from: Origin) {
        self.page = Page::Properties { from };
        self.properties.offset = 0;
    }

    /// The installed parts, each with its size.
    fn part_facts(family: &Family) -> Vec<Pair> {
        let part = |slot: Slot| {
            let title = family.part(slot)?;
            let size = language::size(title.size);
            let (label, value) = match slot {
                Slot::Game => (Label::FilesPartBase, size),
                Slot::Update => {
                    let version = Version::of_title(title.version).to_string();
                    (Label::FilesPartUpdate, language::fill(Label::FilesSummary, &[&version, &size]))
                }
                Slot::Dlc => {
                    let items = title.items.map_or_default(|items| kinds::items(u64::from(items.installed)));
                    let value =
                        if items.is_empty() { size } else { language::fill(Label::FilesSummary, &[&items, &size]) };
                    (Label::FilesPartDlc, value)
                }
            };
            Some(fact(label, value))
        };
        Slot::ALL.into_iter().filter_map(part).collect()
    }

    /// Size, storage, install day, parts, contents, tickets and mods.
    fn package_facts(&self, frame: &Frame, family: &Family, read: Option<&Read>) -> Vec<Pair> {
        let storage = match family.lead().and_then(|title| title.media) {
            Some(Media::Nand) => language::string(Label::ValueNand),
            Some(Media::GameCard) => language::string(Label::StorageGameCard),
            _ => language::string(Label::StorageSd),
        };
        let is_reading = family.members().any(Title::is_reading);
        let installed = if is_reading { PENDING.to_string() } else { moment(frame, family.installed) };
        let tickets = self.ticket_count().map_or_else(|| PENDING.to_string(), |count| language::count(count as u64));
        let contents = |value: fn(Contents) -> String| read_value(read, |read| read.contents, value);
        let own = [
            fact(Label::FactSize, panel::family_size(family)),
            fact(Label::FactStorage, storage),
            fact(Label::FactInstalled, installed),
        ];
        let held = [
            fact(Label::FactContents, contents(|found| language::count(found.count as u64))),
            fact(Label::FactManual, contents(|found| size_or_none(found.manual))),
            fact(Label::FactDownloadPlay, contents(|found| size_or_none(found.download_play))),
            fact(Label::FactTickets, tickets),
        ];
        let mods = self.mods.of(family.id).map(|mods| fact(Label::FactMods, language::size(mods.bytes)));
        own.into_iter().chain(Self::part_facts(family)).chain(held).chain(mods).collect()
    }

    /// Save data, extra data and play.
    fn play_facts(&self, frame: &Frame, family: &Family, read: Option<&Read>) -> Vec<Pair> {
        let extdata = |found: Extdata| {
            let id = format!("{:08X}", found.id);
            found
                .bytes
                .map_or_else(|| id.clone(), |bytes| language::fill(Label::FilesSummary, &[&id, &language::size(bytes)]))
        };
        let kept = [
            fact(Label::FactSaveData, self.saves.value(family.base.as_ref(), language::size)),
            fact(Label::FactExtraData, read_value(read, |read| read.extdata, extdata)),
        ];
        let game = family.base.as_ref().map(|game| game.id);
        let played = self.played.page_facts(game, family.class, frame.settings.date);
        kept.into_iter().chain(played).collect()
    }

    /// The games table's facts; none for titles it lacks.
    fn store_facts(frame: &Frame, family: &Family) -> Vec<Pair> {
        let Some(row) = &family.table else { return Vec::new() };
        let newest = |version: Option<u16>| {
            version.map_or_else(|| NONE.to_string(), |value| Version::of_title(value).to_string())
        };
        let released = panel::release(family, frame.settings.date);
        let versions = [
            fact(Label::FactLatestUpdate, newest(family.known.update)),
            fact(Label::FactLatestDlc, newest(family.known.dlc)),
        ];
        [released].into_iter().chain(facts::store(row.store)).chain(versions).collect()
    }

    /// KGB's record, the newest release, then the app's other form.
    fn homebrew_facts(&self, frame: &Frame, news: &News) -> Vec<Pair> {
        let found = self.release(news);
        let is_unlisted = found.is_none() && !self.cached.table.releases.releases.is_empty();
        let missing = || if is_unlisted { language::string(Label::ReleaseUnlisted) } else { NONE.to_string() };
        let latest = found.and_then(release::latest).unwrap_or_else(missing);
        let day = found.and_then(|found| time::parse_day(&found.released));
        let released = day.map_or_else(|| NONE.to_string(), |seconds| language::date(seconds, frame.settings.date));
        let also = news.other.map(|form| fact(Label::FactAlso, release::other(form)));
        let facts = [fact(Label::ReleaseLatest, latest), fact(Label::ReleaseReleased, released)];
        let record = self.current_row().and_then(|row| self.recorded(row).version);
        let noted = record.map(|record| fact(Label::ReleaseRecorded, release::in_full(record)));
        noted.into_iter().chain(facts).chain(also).chain(release::about(found)).collect()
    }

    /// A game's, system app's or homebrew app's groups.
    fn family_groups(&self, frame: &Frame, family: &Family, news: &News, read: Option<&Read>) -> Vec<FactGroup> {
        let product = family.lead().map(|title| title.product.as_str()).filter(|code| !code.is_empty());
        let version =
            title_type::installed_version(family).map_or_else(|| NONE.to_string(), |version| version.to_string());
        let title_type = TitleType::of(family, news.release.is_some());
        let ids = [
            fact(Label::FactType, language::string(facts::type_label(title_type))),
            fact(Label::FactTitleId, title_id(family)),
            fact(Label::FactProduct, family.lead().map_or_else(|| NONE.to_string(), panel::product)),
            fact(Label::FactVersion, version),
        ];
        let details = found(read);
        let settings = match family.kind() {
            Kind::DsiWare => facts::banner_settings(product),
            _ => facts::settings(details, product),
        };
        let system = family.starts().and_then(|starts| match forwarder::target(starts) {
            Target::Retro(system) => Some(fact(Label::FactSystem, language::string(system.name()))),
            Target::Ds | Target::Gba | Target::RetroOther => None,
        });
        let starts = family.starts().and_then(panel::starts_fact);
        let title = facts::names(details).into_iter().chain(ids).chain(system).chain(starts).chain(settings);
        let game = family.base.as_ref().map(|game| game.id);
        let homebrew = if family.class == Class::Homebrew { self.homebrew_facts(frame, news) } else { Vec::new() };
        vec![
            group(Label::GroupTitle, title.collect()),
            flagged(
                group(Label::GroupPackage, self.package_facts(frame, family, read)),
                &[(Label::FactInstalled, family.installed)],
            ),
            flagged(group(Label::GroupPlay, self.play_facts(frame, family, read)), &self.played.dates(game)),
            group(Label::GroupStore, Self::store_facts(frame, family)),
            group(Label::GroupHomebrew, homebrew),
        ]
    }

    /// A `.3dsx` file's groups.
    fn file_groups(&self, frame: &Frame, file: &HomebrewFile, news: &News, read: Option<&Read>) -> Vec<FactGroup> {
        let package = vec![
            fact(Label::FactFile, file.path.clone()),
            fact(Label::FactSize, language::size(file.size)),
            fact(Label::FactModified, moment(frame, file.written)),
        ];
        let details = found(read);
        let title_type = fact(Label::FactType, language::string(Label::TitleTypeHomebrew));
        let title = facts::names(details).into_iter().chain([title_type]).chain(facts::settings(details, None));
        vec![
            group(Label::GroupTitle, title.collect()),
            flagged(group(Label::GroupPackage, package), &[(Label::FactModified, file.written)]),
            group(Label::GroupHomebrew, self.homebrew_facts(frame, news)),
        ]
    }

    /// A FIRM's own groups, then Universal-DB's.
    fn firm_groups(&self, frame: &Frame, firm: &Firm, news: &News) -> Vec<FactGroup> {
        let homebrew = group(Label::GroupHomebrew, self.homebrew_facts(frame, news));
        firm::groups(frame, firm, patching::running(self)).into_iter().chain([homebrew]).collect()
    }

    /// Builds the page's rows again once what they show changed.
    pub(super) fn fit_properties(&mut self, frame: &Frame) {
        let Some(row) = self.current_row().and_then(Row::id) else {
            self.properties.page = None;
            return;
        };
        let (properties, tickets, saves) = (self.properties.readings, self.tickets.readings(), self.saves.readings());
        let readings = [properties, tickets, saves, self.played.readings(), self.mods.readings()];
        let (date, time) = (frame.settings.date, frame.settings.time);
        let key = PageKey { row, built: self.built, readings, language: language::current(), date, time };
        if self.properties.page.as_ref().is_none_or(|(known, _)| *known != key) {
            self.properties.page = Some((key, self.page_rows(frame)));
        }
    }

    /// The rows `fit_properties` built.
    fn rows(&self) -> &[FactRow] {
        self.properties.page.as_ref().map_or(&[], |(_, rows)| rows.as_slice())
    }

    /// The page's rows, long values wrapped.
    fn page_rows(&self, frame: &Frame) -> Vec<FactRow> {
        let Some(row) = self.current_row() else { return Vec::new() };
        let read = row.id().and_then(|id| self.properties.of(&id));
        let groups = match row {
            Row::Title { family, news } => self.family_groups(frame, family, news, read),
            Row::File { file, news } => self.file_groups(frame, file, news, read),
            Row::Firm { firm, news } => self.firm_groups(frame, firm, news),
            Row::Rom { rom, icons } => {
                let started = retroarch::starts(rom).then(|| self.played.started(&rom.path, frame.settings.date));
                rom::rom_groups(frame, rom, icons).into_iter().chain(started).collect()
            }
            Row::Section { .. } => Vec::new(),
        };
        property_rows(&groups)
    }

    /// Up and Down step rows, Left and Right pages.
    pub(super) fn properties_input(&mut self, keys: &Keys, from: Origin) {
        if keys.is_pressed(Key::B) {
            self.page = from.page();
            return;
        }
        self.properties.offset = scrolled(self.properties.offset, keys, PROPERTY_WINDOW, self.rows().len());
    }

    pub(super) fn properties_top(&self) -> Top {
        fact_page::top(self.rows(), self.properties.offset)
    }

    pub(super) fn properties_bottom(&self) -> Bottom {
        let look = self.current_look();
        let detail = match self.current_row() {
            Some(Row::Title { family, .. }) => panel::publisher(look, family),
            Some(Row::File { file, .. }) => file.publisher.clone(),
            Some(Row::Rom { rom, .. }) => rom.publisher().to_string(),
            _ => String::new(),
        };
        let name = self.current_row().map_or_default(|row| self.shown_name(row));
        let icon = self.card_icon(look).filter(|icon| !icon.is_empty());
        fact_page::bottom(Head { name, detail, icon }, self.properties.offset, self.rows().len())
    }
}

#[cfg(test)]
mod tests {
    use server::platform::{CoreInfo, CoreMode, Runner, Starts};

    use super::*;
    use crate::tests::{Bench, Fake, answered};

    #[test]
    fn retro_and_red_viper_properties_name_their_system_and_card_path() {
        let bench = Bench::on_console("props-retro-icons", &answered(), Fake::new());
        let (frame, titles) = (Frame::new(&bench.app, &bench.view), &bench.nav.titles);
        let facts_of = |starts: Starts| {
            let base = Title {
                id: 0x0004_0000_0931_0100,
                media: Some(Media::Sd),
                size: 1,
                starts: Some(Arc::new(starts)),
                ..Title::default()
            };
            let family = Family { id: base.id, name: "Pocket Lantern".into(), base: Some(base), ..Family::default() };
            titles.family_groups(&frame, &family, &News::default(), None)[0].facts.clone()
        };
        let gbc = facts_of(Starts {
            path: "/roms/gb/Pocket Lantern.gbc".into(),
            is_there: Some(true),
            runner: Runner::Core(CoreInfo { key: "gambatte".into(), version: Some(1), mode: CoreMode::Own }),
            ..Starts::default()
        });
        assert!(gbc.contains(&fact(Label::FactSystem, language::string(Label::SystemGbc))));
        assert!(gbc.contains(&fact(Label::FactStarts, "/roms/gb/Pocket Lantern.gbc")));
        let vb = facts_of(Starts { runner: Runner::RedViper, ..Starts::default() });
        assert!(vb.contains(&fact(Label::FactSystem, language::string(Label::SystemVb))));
        assert!(vb.iter().all(|pair| pair.label != language::text(Label::FactStarts)));
    }
}
