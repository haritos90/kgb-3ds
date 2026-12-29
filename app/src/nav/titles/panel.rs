//! The rows on the top screen, the selected card below.

use std::sync::Arc;
use std::time::Instant;

use server::catalog::Class;
use server::config::Columns;
use server::config::Filter;
use server::homebrew::Release;
use server::platform::{Media, Named, Starts, Title};
use server::store::words::named;
use server::time::{self, DateFormat};
use server::titles::description;
use server::titles::rows::{self, Row, Section};
use server::titles::{self, Family};
use ui::Label;
use ui::model::controls;
use ui::model::{
    Action, Badge, Binding, Bottom, Focus, Icon, Line, Pair, Part, TitleDetail, TitleFilter, TitleLine, TitleList,
    TitlePanel, TitleRow, Tone, Top,
};
use ui::screens::{self, TITLE_LIST_ROWS};

use super::icons::Source;
use super::{Page, State, firm, release, rom};
use crate::language;
use crate::nav::Frame;

pub(super) use crate::language::PENDING;
pub(super) use crate::nav::fact_page::{NONE, fact};
/// How far past the clock a stamp may lie.
const CLOCK_SLACK: u64 = time::DAY_SECONDS;

/// Whether `at` lies after the console's clock `now`.
pub(super) fn is_ahead(at: u64, now: u64) -> bool {
    at > now + CLOCK_SLACK
}

pub(super) fn part(state: titles::Part) -> Part {
    match state {
        titles::Part::Absent => Part::Absent,
        titles::Part::Whole => Part::Whole,
        titles::Part::Partial => Part::Partial,
        titles::Part::Missing => Part::Missing,
    }
}

fn parts(family: &Family) -> [Part; 3] {
    family.parts().map(part)
}

fn action(binding: Binding, is_primary: bool, is_enabled: bool) -> Action {
    Action { binding, is_primary, is_enabled }
}

/// A forwarder's game; the label says when it is missing.
pub(super) fn starts_fact(starts: &Starts) -> Option<Pair> {
    let path = starts.card_path()?;
    let label = if starts.is_there == Some(false) { Label::FactGameMissing } else { Label::FactStarts };
    Some(fact(label, path))
}

/// The release day in `date`'s pattern, or unknown.
pub(super) fn release(family: &Family, date: DateFormat) -> Pair {
    let released = family.table.as_ref().and_then(|row| row.released);
    let day = released.map_or_else(|| language::UNKNOWN.to_string(), |at| language::date(at, date));
    fact(Label::FactReleased, day)
}

/// The look of a row without one.
static NO_LOOK: Look = Look { named: None, region: String::new(), icon: None, small: None, source: None };
/// A small icon doubled while the large one is read.
const ICON_SCALE: usize = 2;
const SMALL_SIDE: usize = 24;

/// A row's names and icons, resolved once per build.
#[derive(Clone, Default)]
pub(super) struct Look {
    pub named: Option<Arc<Named>>,
    /// Such as "EUR"; empty when unknown.
    pub region: String,
    /// The list's icon, and its 24 pixel source.
    pub icon: Option<Icon>,
    pub small: Option<Icon>,
    /// Where the card's large icon is read.
    pub source: Option<Source>,
}

/// The row's names and icons, from what the listing read.
pub(super) fn look(row: &Row) -> Look {
    match row {
        Row::Title { family, .. } => {
            let found = family
                .members()
                .find_map(|title| title.named.clone().filter(|named| named.has_icon()).map(|named| (title, named)));
            let source = found.as_ref().map(|(title, _)| Source::Title(title.id, title.media.unwrap_or(Media::Sd)));
            let named = found.map(|(_, named)| named);
            let product = family.lead().map(|title| title.product.as_str());
            let region = server::region::label(named.as_ref().map(|named| named.region), product).unwrap_or_default();
            let small = named.as_ref().map(|named| named.small.clone());
            Look { icon: small.as_deref().and_then(screens::list_icon), small, named, region, source }
        }
        Row::File { file, .. } => Look {
            icon: file.small.as_deref().and_then(screens::list_icon),
            small: file.small.clone(),
            source: Some(Source::File(file.path.clone())),
            ..Look::default()
        },
        Row::Rom { rom, .. } => Look {
            icon: rom.small.as_deref().and_then(screens::list_icon),
            small: rom.small.clone(),
            region: rom::region(rom),
            source: rom.small.is_some().then(|| Source::Rom(rom.path.clone())),
            ..Look::default()
        },
        Row::Section { .. } | Row::Firm { .. } => Look::default(),
    }
}

/// The full name, else the family's name.
pub(super) fn full_name(look: &Look, family: &Family) -> String {
    let named = look.named.as_deref();
    named
        .map(|named| named.full_name.as_ref().unwrap_or(&named.name))
        .filter(|name| !name.is_empty())
        .map_or_else(|| family.name.clone(), Clone::clone)
}

/// An app's own name, else its long text.
pub(super) fn app_name(look: &Look, family: &Family) -> String {
    let own = look.named.as_deref().map(|named| named.name.as_str()).filter(|name| !name.is_empty());
    own.map_or_else(|| full_name(look, family), str::to_string)
}

/// What `text` adds to `name`, if the font draws it.
pub(super) fn describe(name: &str, text: &str) -> String {
    description::added(name, text).filter(|added| screens::is_drawable(added)).unwrap_or_default()
}

/// What the app's long name adds to its own.
pub(super) fn app_description(look: &Look, name: &str) -> String {
    let long = look.named.as_ref().and_then(|named| named.full_name.as_deref());
    long.map_or_default(|text| describe(name, text))
}

/// The publisher the icon file names, else the table's.
pub(super) fn publisher(look: &Look, family: &Family) -> String {
    let own = look.named.as_ref().map(|named| named.publisher.clone()).filter(|name| !name.is_empty());
    own.unwrap_or_else(|| family.table.as_ref().map_or_default(|row| row.publisher.to_string()))
}

/// The title ID of the family's first part.
pub(super) fn title_id(family: &Family) -> String {
    format!("{:016X}", family.lead().map_or(family.id, |title| title.id))
}

pub(super) fn filter(filter: Filter) -> TitleFilter {
    match filter {
        Filter::All => TitleFilter::All,
        Filter::Games => TitleFilter::Games,
        Filter::DsGames => TitleFilter::DsGames,
        Filter::GbaGames => TitleFilter::GbaGames,
        Filter::RetroGames => TitleFilter::RetroGames,
        Filter::System => TitleFilter::System,
        Filter::Homebrew => TitleFilter::Homebrew,
    }
}

/// The sections the game limit cut, and their games kept.
type Cut<'a> = &'a [(Section, usize)];

/// `section`'s heading; one the game limit cut says so.
fn heading(section: Section, cut: Cut) -> String {
    match cut.iter().find(|(at, _)| *at == section) {
        Some((_, kept)) => first(&section_name(section), *kept),
        None => section_name(section),
    }
}

/// `text`, then that only the first `count` games are read.
fn first(text: &str, count: usize) -> String {
    let first = language::fill(Label::TextFirst, &[&language::count(count as u64)]);
    language::fill(Label::FilesSummary, &[text, &first])
}

fn section_name(section: Section) -> String {
    language::string(match section {
        Section::Games => Label::SectionGames,
        Section::DsGames => Label::SectionDsGames,
        Section::GbaGames => Label::SectionGbaGames,
        Section::RetroGames => Label::SectionRetroGames,
        Section::System => Label::SectionSystem,
        Section::Homebrew => Label::SectionHomebrew,
    })
}

/// The product code once read; a dash for none.
pub(super) fn product(title: &Title) -> String {
    match title.product.as_str() {
        _ if title.is_reading() => PENDING.to_string(),
        "" => NONE.to_string(),
        code => code.to_string(),
    }
}

/// The family's size; a card's unmeasured one is unknown.
pub(super) fn family_size(family: &Family) -> String {
    if is_unmeasured(family) { language::UNKNOWN.to_string() } else { language::size(family.size()) }
}

/// A card game whose size apps cannot measure.
fn is_unmeasured(family: &Family) -> bool {
    family.size() == 0 && family.base.as_ref().is_some_and(|game| game.media == Some(Media::GameCard))
}

/// A game or system app: its parts and region.
fn game_row(family: &Family, look: &Look) -> TitleRow {
    TitleRow {
        icon: look.icon.clone(),
        name: family.name.clone(),
        badge: Some(Badge::Parts(parts(family))),
        detail: look.region.clone(),
        is_recorded: false,
        tone: Tone::Muted,
        size: family_size(family),
        doing: None,
    }
}

/// A list line in `columns`; days follow `date`.
fn line(
    (row, release, doing): (&Row, Option<&Release>, Option<Line>),
    record: Option<&str>,
    look: &Look,
    columns: Columns,
    (date, now): (DateFormat, u64),
    cut: Cut,
) -> TitleLine {
    let (row, has_detail) = match row {
        Row::Section { section, count } => {
            return TitleLine::Section { name: heading(*section, cut), count: *count };
        }
        Row::Title { family, news } if family.class == Class::Homebrew => {
            (release::app_row((family, news), release, record, look), columns.has_versions)
        }
        Row::Title { family, .. } => (game_row(family, look), columns.has_regions),
        Row::File { file, news } => (release::file_row(file, news, look, (date, now)), columns.has_versions),
        Row::Firm { firm, news } => (firm::firm_row(firm, news, date, now), columns.has_versions),
        Row::Rom { rom, .. } => (rom::rom_row(rom, look), columns.has_regions),
    };
    TitleLine::Title(TitleRow {
        doing,
        badge: row.badge.filter(|_| columns.has_parts),
        detail: if has_detail { row.detail } else { String::new() },
        size: if columns.has_sizes { row.size } else { String::new() },
        ..row
    })
}

/// `small` at twice its size, each pixel a square.
fn doubled(small: &[u16]) -> Option<Icon> {
    let side = SMALL_SIDE * ICON_SCALE;
    let at = |i: usize| small.get((i / side / ICON_SCALE) * SMALL_SIDE + (i % side) / ICON_SCALE).copied();
    (small.len() == SMALL_SIDE * SMALL_SIDE).then(|| (0..side * side).filter_map(at).collect())
}

impl State {
    fn look_at(&self, at: usize) -> &Look {
        self.looks.get(at).map_or(&NO_LOOK, Arc::as_ref)
    }

    /// The look of the row under the cursor.
    pub(super) fn current_look(&self) -> &Look {
        self.look_at(self.title.cursor())
    }

    /// The large icon once read; the small one doubled meanwhile.
    pub(super) fn card_icon(&self, look: &Look) -> Option<Icon> {
        let source = look.source.as_ref()?;
        if self.large_icon.has_read(source) {
            return self.large_icon.of(source);
        }
        look.small.as_deref().and_then(doubled)
    }

    /// What the Store's install of `name` does now.
    fn doing(&self, name: &str) -> Option<Line> {
        let mut doing = self.under_way.iter();
        doing.find(|(app, _)| *app == named(name)).map(|(_, line)| line.clone())
    }

    /// The card of a row; none for a section's.
    #[inline(never)]
    fn card(&self, frame: &Frame, row: &Row) -> Option<TitleDetail> {
        let record = self.recorded(row);
        match row {
            Row::Section { .. } => None,
            Row::Title { family, news } => Some(self.family_card(frame, family, news, record)),
            Row::File { file, news } => Some(self.file_card(frame, file, news, record)),
            Row::Firm { firm, news } => Some(self.firm_card(frame, firm, news, record)),
            Row::Rom { rom } => Some(self.rom_card(frame, rom)),
        }
    }

    #[inline(never)]
    pub fn top(&self, frame: &Frame) -> Top {
        match self.page {
            Page::Tickets => return self.tickets_top(),
            Page::Properties { .. } => return self.properties_top(),
            Page::LaunchAs => {
                if let Some(top) = self.launch_as_top(frame.app) {
                    return top;
                }
            }
            Page::Panel | Page::Menu | Page::LaunchAsLimit | Page::View { .. } | Page::SaveData | Page::Backups => {}
        }
        let loaded = self.built.is_some();
        let (clock, columns) = ((frame.settings.date, time::now()), self.view.columns);
        let cut = &rows::cut(&self.cached.games);
        Top::Titles(TitleList {
            search: self.search.text.text().to_string(),
            summary: self.summary(),
            empty: self.empty(loaded, cut),
            filter: filter(self.view.filter),
            shift: self.pills.place(),
            focus: self.focus(),
            counts: self.counts,
            rows: self.title.list(self.shown.len(), TITLE_LIST_ROWS, |i| {
                let row = &self.shown[i];
                let release = self.published_for(row).map(|(release, _)| release);
                let doing = release.and_then(|release| self.doing(&release.name));
                line((row, release, doing), self.recorded(row).version, self.look_at(i), columns, clock, cut)
            }),
        })
    }

    /// The size of the rows shown, unless some are missing.
    fn summary(&self) -> String {
        match rows::totals(&self.shown) {
            _ if self.is_nand_unread => language::string(Label::TitlesNandUnread),
            (0, _) => String::new(),
            (_, size) => language::size(size),
        }
    }

    /// Slides the filters toward the one in use.
    pub(super) fn slide_filters(&mut self, now: Instant) {
        let (locale, filter) = (language::locale(), filter(self.view.filter));
        // A size never needs more room than its own.
        let words = if self.is_nand_unread { language::text(Label::TitlesNandUnread) } else { "" };
        let note = (self.search.text.text(), words);
        let pills = screens::title_pills_rest(locale, &self.counts, filter, note, self.pills.target());
        let chips = screens::title_chips_rest(locale.language, filter, self.chips.target());
        self.pills.aim(pills, now);
        self.chips.aim(chips, now);
        self.pills.build(now);
        self.chips.build(now);
    }

    /// The empty list's words; a cut kind says so.
    fn empty(&self, is_loaded: bool, cut: Cut) -> String {
        let is_cut = self.view.filter.section().is_some_and(|section| cut.iter().any(|(at, _)| *at == section));
        if !is_loaded || !is_cut {
            return language::string(self.empty_label(is_loaded));
        }
        language::fill(Label::EmptyGamesCut, &[&language::count(self.cached.games.roms.len() as u64)])
    }

    /// What the open page acts on.
    fn focus(&self) -> Focus {
        match self.page {
            Page::Menu | Page::LaunchAs | Page::LaunchAsLimit | Page::SaveData | Page::Backups => Focus::Item,
            Page::View { .. } => Focus::List,
            Page::Panel | Page::Tickets | Page::Properties { .. } => Focus::None,
        }
    }

    pub fn bottom(&self, frame: &Frame) -> Bottom {
        match self.page {
            Page::Panel => self.panel_bottom(frame),
            Page::Menu => self.menu_bottom(frame),
            Page::LaunchAs => self.launch_as_bottom(frame),
            Page::LaunchAsLimit => self.launch_as_limit_bottom(),
            Page::Tickets => self.tickets_bottom(),
            Page::View { at, .. } => self.view_bottom(at),
            Page::Properties { .. } => self.properties_bottom(),
            Page::SaveData => self.save_data_bottom(),
            Page::Backups => self.backups_bottom(frame),
        }
    }

    #[optimize(speed)]
    fn panel_bottom(&self, frame: &Frame) -> Bottom {
        let item = match self.current_row() {
            Some(row) => self.card(frame, row),
            None => None,
        };
        let has_row = self.current_row().is_some();
        let place = rows::place(&self.shown, self.title.cursor());
        Bottom::TitlePanel(TitlePanel {
            is_searched: self.is_searching(),
            item,
            position: place.map_or_default(|(at, of)| {
                language::fill(Label::PositionOf, &[&language::count(at as u64), &language::count(of as u64)])
            }),
            filter: filter(self.view.filter),
            shift: self.chips.place(),
            actions: vec![
                action(controls::titles::OPTIONS, true, has_row),
                action(controls::titles::PROPERTIES, false, has_row),
                action(controls::titles::VIEW, false, true),
            ],
        })
    }
}

#[cfg(test)]
mod tests;
