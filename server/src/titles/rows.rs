//! The Titles list: games by console, system and homebrew.

use std::cmp::Ordering;
use std::sync::Arc;

use super::forwarder::{self, Target};
use super::homebrew::{self, HomebrewFile};
use super::{Family, claimed};
use crate::catalog::Class;
use crate::config::Sorted;
use crate::config::{Filter, Order, SortKey};
use crate::firm::{self, Firm};
use crate::homebrew::Release;
use crate::homebrew::standing::{self, Named, Standing};
use crate::paths;
use crate::platform::Starts;
use crate::roms::{Rom, Scanned, Shelf};
use crate::title_id::Kind;

/// A run of rows under one heading.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    /// 3DS games and their Virtual Console titles.
    Games,
    /// DS game files, DSiWare games and forwarders to DS games.
    DsGames,
    GbaGames,
    /// Older systems' game files.
    RetroGames,
    System,
    Homebrew,
}

impl Section {
    /// In the order listed.
    pub const ALL: [Section; 6] =
        [Section::Games, Section::DsGames, Section::GbaGames, Section::RetroGames, Section::System, Section::Homebrew];

    fn of_rom(rom: &Rom) -> Section {
        Section::of_shelf(Shelf::of(rom.kind))
    }

    fn of_shelf(shelf: Shelf) -> Section {
        match shelf {
            Shelf::Ds => Section::DsGames,
            Shelf::Gba => Section::GbaGames,
            Shelf::Retro => Section::RetroGames,
        }
    }

    fn of_family(family: &Family) -> Section {
        if let Some(starts) = family.starts() {
            return match forwarder::target(starts) {
                Target::Ds => Section::DsGames,
                Target::Gba => Section::GbaGames,
                Target::Retro(_) | Target::RetroOther => Section::RetroGames,
            };
        }
        match family.class {
            Class::Game if family.kind() == Kind::DsiWare => Section::DsGames,
            Class::Game => Section::Games,
            Class::System => Section::System,
            Class::Homebrew => Section::Homebrew,
        }
    }
}

impl Filter {
    /// The one section shown; none for all.
    pub fn section(self) -> Option<Section> {
        match self {
            Filter::All => None,
            Filter::Games => Some(Section::Games),
            Filter::DsGames => Some(Section::DsGames),
            Filter::GbaGames => Some(Section::GbaGames),
            Filter::RetroGames => Some(Section::RetroGames),
            Filter::System => Some(Section::System),
            Filter::Homebrew => Some(Section::Homebrew),
        }
    }
}

/// An app's other form on the card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Other {
    File,
    /// Installed, at this title version.
    App(u16),
}

/// What the release list says of a homebrew row.
#[derive(Clone, Copy, Debug, Default)]
pub struct News {
    /// Its release's place in the list the rows came from.
    pub release: Option<usize>,
    pub standing: Standing,
    pub other: Option<Other>,
}

/// One row of the list; copies share what they show.
#[derive(Clone, Debug)]
pub enum Row {
    /// Starts a section of `count` rows.
    Section {
        section: Section,
        count: usize,
    },
    /// News is for homebrew rows.
    Title {
        family: Arc<Family>,
        news: News,
    },
    File {
        file: Arc<HomebrewFile>,
        news: News,
    },
    Firm {
        firm: Arc<Firm>,
        news: News,
    },
    /// A DS, GBA or older system's game file.
    Rom {
        rom: Arc<Rom>,
    },
}

/// What a row stands for, the same across rebuilds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowId {
    Family(u64),
    File(String),
    /// The running Luma3DS.
    Luma,
    Firm(String),
    Rom(String),
}

impl Row {
    /// None for a section.
    pub fn id(&self) -> Option<RowId> {
        match self {
            Row::Section { .. } => None,
            Row::Title { family, .. } => Some(RowId::Family(family.id)),
            Row::File { file, .. } => Some(RowId::File(file.path.clone())),
            Row::Firm { firm, .. } => Some(firm.file().map_or(RowId::Luma, |file| RowId::Firm(file.path.clone()))),
            Row::Rom { rom, .. } => Some(RowId::Rom(rom.path.clone())),
        }
    }

    /// Whether the row stands for `id`.
    pub fn is(&self, id: &RowId) -> bool {
        match (self, id) {
            (Row::Title { family, .. }, RowId::Family(wanted)) => family.id == *wanted,
            (Row::File { file, .. }, RowId::File(path)) => file.path == *path,
            (Row::Firm { firm, .. }, RowId::Luma) => firm.file().is_none(),
            (Row::Firm { firm, .. }, RowId::Firm(path)) => firm.file().is_some_and(|file| file.path == *path),
            (Row::Rom { rom, .. }, RowId::Rom(path)) => rom.path == *path,
            _ => false,
        }
    }

    pub fn is_section(&self) -> bool {
        matches!(self, Row::Section { .. })
    }

    /// The `.3dsx` file of a file row.
    pub fn file(&self) -> Option<&HomebrewFile> {
        match self {
            Row::File { file, .. } => Some(file),
            Row::Section { .. } | Row::Title { .. } | Row::Firm { .. } | Row::Rom { .. } => None,
        }
    }

    pub fn section(&self) -> Section {
        match self {
            Row::Section { section, .. } => *section,
            Row::Title { family, .. } => Section::of_family(family),
            Row::File { .. } | Row::Firm { .. } => Section::Homebrew,
            Row::Rom { rom, .. } => Section::of_rom(rom),
        }
    }

    /// Empty for a section.
    pub fn name(&self) -> &str {
        match self {
            Row::Section { .. } => "",
            Row::Title { family, .. } => &family.name,
            Row::File { file, .. } => file.name(),
            Row::Firm { firm, .. } => firm.name(),
            Row::Rom { rom, .. } => rom.name(),
        }
    }

    pub fn size(&self) -> u64 {
        match self {
            Row::Section { .. } => 0,
            Row::Title { family, .. } => family.size(),
            Row::File { file, .. } => file.size,
            Row::Firm { firm, .. } => firm.size(),
            Row::Rom { rom, .. } => rom.size,
        }
    }

    /// A title whose name is still to come.
    fn is_naming(&self) -> bool {
        matches!(self, Row::Title { family, .. } if family.is_naming())
    }

    fn place(&self) -> usize {
        Section::ALL.iter().position(|section| *section == self.section()).unwrap_or(Section::ALL.len())
    }

    /// Apps by ID, then files by path.
    fn rank(&self) -> (u64, &str) {
        match self {
            Row::Title { family, .. } => (family.id, ""),
            Row::File { file, .. } => (u64::MAX, &file.path),
            Row::Firm { firm, .. } => (u64::MAX, firm.file().map_or("", |file| file.path.as_str())),
            Row::Rom { rom, .. } => (u64::MAX, &rom.path),
            Row::Section { .. } => (0, ""),
        }
    }
}

impl Sorted for Row {
    fn name(&self) -> &str {
        Row::name(self)
    }

    fn size(&self) -> u64 {
        Row::size(self)
    }

    /// When installed, or for a file when written.
    fn time(&self) -> Option<u64> {
        match self {
            Row::Section { .. } => None,
            Row::Title { family, .. } => family.installed,
            Row::File { file, .. } => file.written,
            Row::Firm { firm, .. } => firm.written(),
            Row::Rom { rom, .. } => rom.written,
        }
    }
}

/// By section, then `order`; apps first, by ID or path.
fn sort(rows: &mut [Row], order: Order) {
    // By name, titles still unnamed wait at their section's end.
    let naming = |row: &Row| order.key == SortKey::Name && row.is_naming();
    let ordered = |left: &Row, right: &Row| if naming(left) { Ordering::Equal } else { order.compare(left, right) };
    let place = |left: &Row, right: &Row| {
        left.place()
            .cmp(&right.place())
            .then_with(|| naming(left).cmp(&naming(right)))
            .then_with(|| ordered(left, right))
    };
    rows.sort_unstable_by(|left, right| place(left, right).then_with(|| left.rank().cmp(&right.rank())));
}

/// The installed version an app's row shows.
pub fn installed(family: &Family) -> u16 {
    family.lead().map_or(0, |title| title.version)
}

/// An installed app's age, first by its file's version.
pub fn family_standing(release: Option<&Release>, family: &Family) -> Standing {
    match family.file_version {
        Some(version) => standing::version_standing(release, version),
        None => standing::app_standing(release, family.id, installed(family), family.installed),
    }
}

/// Each section sorted by `order`; empty sections are left out.
pub fn rows(
    families: Vec<Family>,
    files: Vec<HomebrewFile>,
    firms: &[Firm],
    roms: &[Arc<Rom>],
    releases: &[Release],
    order: Order,
) -> Vec<Row> {
    let is_homebrew = |family: &Family| family.class == Class::Homebrew;
    let app_releases: Vec<Option<usize>> =
        families.iter().map(|family| is_homebrew(family).then(|| claimed::named(releases, family)).flatten()).collect();
    let file_releases: Vec<Option<usize>> =
        files.iter().map(|file| homebrew::release_of_file(releases, file)).collect();
    let release = |at: Option<usize>| at.and_then(|at| releases.get(at));
    let named = |name, release| Named { name, release };
    let apps = || families.iter().zip(&app_releases).filter(|(family, _)| is_homebrew(family));
    let app_news = families.iter().zip(&app_releases).map(|(family, &found)| {
        if !is_homebrew(family) {
            return News::default();
        }
        let app = named(&family.name, found);
        let has_file = files
            .iter()
            .zip(&file_releases)
            .any(|(file, &other)| standing::is_same_app(app, named(file.name(), other)));
        let standing = family_standing(release(found), family);
        News { release: found, standing, other: has_file.then_some(Other::File) }
    });
    let file_news = files.iter().zip(&file_releases).map(|(file, &found)| {
        let this = named(file.name(), found);
        let app = apps().find(|(family, other)| standing::is_same_app(named(&family.name, **other), this));
        let standing = standing::file_standing(release(found), file.written);
        News { release: found, standing, other: app.map(|(family, _)| Other::App(installed(family))) }
    });
    let firm_rows = firms.iter().map(|firm| {
        let found = firm::release_of(releases, firm);
        let news = News { release: found, standing: firm::standing(release(found), firm), other: None };
        Row::Firm { firm: Arc::new(firm.clone()), news }
    });
    let (app_news, file_news): (Vec<News>, Vec<News>) = (app_news.collect(), file_news.collect());
    let is_started = |rom: &Rom| {
        families.iter().any(|family| {
            family.starts().and_then(Starts::card_path).is_some_and(|path| paths::is_same(&rom.path, path))
        })
    };
    let rom_rows: Vec<Row> =
        roms.iter().filter(|rom| !is_started(rom)).map(|rom| Row::Rom { rom: Arc::clone(rom) }).collect();
    let titles = families.into_iter().zip(app_news).map(|(family, news)| Row::Title { family: Arc::new(family), news });
    let files = files.into_iter().zip(file_news).map(|(file, news)| Row::File { file: Arc::new(file), news });
    let mut listed: Vec<Row> = titles.chain(files).chain(firm_rows).chain(rom_rows).collect();
    sort(&mut listed, order);
    sectioned(listed)
}

/// Each section the scan's limit cut, and its games kept.
pub fn cut(scanned: &Scanned) -> Vec<(Section, usize)> {
    let kept = |section: Section| scanned.roms.iter().filter(|rom| Section::of_rom(rom) == section).count();
    scanned.cut.iter().map(|shelf| Section::of_shelf(*shelf)).map(|section| (section, kept(section))).collect()
}

/// What a search and a filter leave of a list.
#[derive(Debug, Default)]
pub struct Narrowed {
    pub rows: Vec<Row>,
    /// Where the whole list holds each of `rows`.
    pub places: Vec<usize>,
    /// Titles each filter shows, as `Filter::ALL` lists them.
    pub counts: [usize; Filter::ALL.len()],
}

/// The rows of `every` that `keep` accepts and `filter` shows.
pub fn narrowed(every: &[Row], filter: Filter, keep: impl Fn(&Row) -> bool) -> Narrowed {
    let is_shown = |row: &Row, filter: Filter| filter.section().is_none_or(|section| row.section() == section);
    let mut found = Narrowed::default();
    // The section still to head, and the last headed.
    let (mut waiting, mut heading) = (None, 0);
    for (place, row) in every.iter().enumerate() {
        if row.is_section() {
            waiting = Some(place);
            continue;
        }
        if !keep(row) {
            continue;
        }
        for (count, each) in found.counts.iter_mut().zip(Filter::ALL) {
            *count += usize::from(is_shown(row, each));
        }
        if !is_shown(row, filter) {
            continue;
        }
        if let Some(place) = waiting.take() {
            heading = found.rows.len();
            found.rows.push(Row::Section { section: row.section(), count: 0 });
            found.places.push(place);
        }
        if let Some(Row::Section { count, .. }) = found.rows.get_mut(heading) {
            *count += 1;
        }
        found.rows.push(row.clone());
        found.places.push(place);
    }
    found
}

/// The files of `rows`, to build rows from again.
pub fn into_files(rows: Vec<Row>) -> Vec<HomebrewFile> {
    let file = |row| match row {
        Row::File { file, .. } => Some(Arc::unwrap_or_clone(file)),
        Row::Section { .. } | Row::Title { .. } | Row::Firm { .. } | Row::Rom { .. } => None,
    };
    rows.into_iter().filter_map(file).collect()
}

/// A section row before each run of one section.
fn sectioned(sorted: Vec<Row>) -> Vec<Row> {
    let counts = Section::ALL.map(|section| sorted.iter().filter(|row| row.section() == section).count());
    let mut out = Vec::with_capacity(sorted.len() + Section::ALL.len());
    for row in sorted {
        if out.last().is_none_or(|last: &Row| last.section() != row.section()) {
            let count = counts.get(row.place()).copied().unwrap_or(0);
            out.push(Row::Section { section: row.section(), count });
        }
        out.push(row);
    }
    out
}

/// The nearest title row at or below `at`, else above.
pub fn settle(rows: &[Row], at: usize) -> usize {
    let at = at.min(rows.len().saturating_sub(1));
    let is_title = |i: &usize| rows.get(*i).is_some_and(|row| !row.is_section());
    (at..rows.len()).find(is_title).or_else(|| (0..at).rev().find(is_title)).unwrap_or(at)
}

/// `by` rows on from `at`, wrapping, skipping sections.
pub fn step(rows: &[Row], at: usize, by: i32) -> usize {
    let total = rows.len();
    let mut at = settle(rows, at);
    for _ in 0..by.unsigned_abs() {
        let next = |step: usize| if by > 0 { (at + step) % total } else { (at + total - step) % total };
        at = (1..=total).map(next).find(|i| !rows[*i].is_section()).unwrap_or(at);
    }
    at
}

/// `by` pages of `per` rows on, stopping at the ends.
pub fn page(rows: &[Row], at: usize, by: i32, per: usize) -> usize {
    let jump = usize::try_from(by.unsigned_abs()).map_or(usize::MAX, |pages| pages.saturating_mul(per));
    let target = if by < 0 { at.saturating_sub(jump) } else { at.saturating_add(jump) };
    settle(rows, target.min(rows.len().saturating_sub(1)))
}

/// The row's place in its section and the section's size.
pub fn place(rows: &[Row], at: usize) -> Option<(usize, usize)> {
    let start = rows.get(..=at)?.iter().rposition(Row::is_section)?;
    let Row::Section { count, .. } = rows[start] else { return None };
    (at > start).then_some((at - start, count))
}

/// The count and total size of rows besides sections.
pub fn totals(rows: &[Row]) -> (usize, u64) {
    let titles = rows.iter().filter(|row| !row.is_section());
    titles.fold((0, 0), |(count, size), row| (count + 1, size + row.size()))
}

/// How many distinct homebrew releases have a newer version.
pub fn outdated(rows: &[Row]) -> usize {
    let mut seen: Vec<usize> = Vec::new();
    let mut extra = 0;
    for row in rows {
        let (Row::Title { news, .. } | Row::File { news, .. } | Row::Firm { news, .. }) = row else { continue };
        if news.standing != Standing::Outdated {
            continue;
        }
        match news.release {
            Some(release) if !seen.contains(&release) => seen.push(release),
            Some(_) => {}
            None => extra += 1,
        }
    }
    seen.len() + extra
}

#[cfg(test)]
mod tests;
