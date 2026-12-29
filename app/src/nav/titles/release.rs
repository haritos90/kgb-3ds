//! Homebrew rows and cards: versions, days and Universal-DB's releases.

use server::homebrew::Release;
use server::homebrew::standing::{self, Standing};
use server::paths;
use server::time::DateFormat;
use server::titles::Family;
use server::titles::found::{Installed, Proof, Source};
use server::titles::homebrew::HomebrewFile;
use server::titles::ready::Readiness;
use server::titles::rows::{News, Other, Row};
use server::titles::title_type;
use server::version::Version;
use ui::Label;
use ui::model::{Attribute, Badge, CardType, Pair, TitleDetail, TitleRow, Tone};

use super::State;
use super::card::{self, Offer};
use super::panel::{self, Look, NONE, fact};
use crate::language;
use crate::nav::Frame;

/// What KGB's record alone tells of a row.
#[derive(Clone, Copy, Default)]
pub(super) struct Recorded<'a> {
    pub version: Option<&'a str>,
    pub is_standing: bool,
}

/// `Warn` when outdated, `Muted` when unknown.
pub(super) fn tone(standing: Standing) -> Tone {
    match standing {
        Standing::Outdated => Tone::Warn,
        Standing::Unknown => Tone::Muted,
        Standing::Current => Tone::Plain,
    }
}

/// The installed version, or a dash for none.
fn installed(family: &Family, release: Option<&Release>) -> String {
    title_type::told_version(family, release).map_or_else(|| NONE.to_string(), |version| version.to_string())
}

/// An installed app: APP and its version, or KGB's `record`.
pub(super) fn app_row(
    (family, news): (&Family, &News),
    release: Option<&Release>,
    record: Option<&str>,
    look: &Look,
) -> TitleRow {
    let record = record.filter(|_| title_type::told_version(family, release).is_none());
    TitleRow {
        icon: look.icon.clone(),
        name: family.name.clone(),
        badge: Some(Badge::Form(language::string(Label::FormApp))),
        detail: record.map_or_else(|| installed(family, release), in_full),
        is_recorded: record.is_some(),
        tone: tone(news.standing),
        size: language::size(family.size()),
        doing: None,
    }
}

/// `Warn` for a date after `now`, else `plain`.
pub(super) fn dated(plain: Tone, seconds: Option<u64>, now: u64) -> Tone {
    if seconds.is_some_and(|at| panel::is_ahead(at, now)) { Tone::Warn } else { plain }
}

/// A `.3dsx` file: 3DSX and the day it was written.
pub(super) fn file_row(file: &HomebrewFile, news: &News, look: &Look, (date, now): (DateFormat, u64)) -> TitleRow {
    TitleRow {
        icon: look.icon.clone(),
        name: file.name().to_string(),
        badge: Some(Badge::Form(language::string(Label::FormFile))),
        detail: file.written.map_or_default(|seconds| language::date(seconds, date)),
        is_recorded: false,
        tone: dated(tone(news.standing), file.written, now),
        size: language::size(file.size),
        doing: None,
    }
}

/// The other form, such as "3DSX", "APP" or "APP 5.2.0".
pub(super) fn other(other: Other) -> String {
    let app = || language::string(Label::FormApp);
    match other {
        Other::File => language::string(Label::FormFile),
        Other::App(version) => Version::of_app(version).map_or_else(app, |version| format!("{} {version}", app())),
    }
}

/// `text`, a version's name, in full; unchanged when numbered apart.
pub fn in_full(text: &str) -> String {
    standing::comparable(text).map_or_else(|| text.to_string(), |version| version.to_string())
}

/// The release's version in full, when it has one.
pub fn latest(release: &Release) -> Option<String> {
    Some(in_full(&release.version)).filter(|version| !version.is_empty())
}

/// The release's line about the app, when it has one.
pub(super) fn about(release: Option<&Release>) -> Vec<Pair> {
    let line = release.map(|release| release.description.as_str()).filter(|line| !line.is_empty());
    line.map(|about| fact(Label::FactAbout, about)).into_iter().collect()
}

/// The release's name, else `name`.
pub(super) fn display<'a>(release: Option<&'a Release>, name: &'a str) -> &'a str {
    release.map_or(name, |release| &release.name)
}

/// Whether `proof` shows `row` itself.
fn is_of(row: &Row, proof: &Proof) -> bool {
    match (row, proof) {
        (Row::Title { family, .. }, Proof::Title(id)) => family.id == *id,
        (Row::File { file, .. }, Proof::Scanned(path) | Proof::Path(path)) => paths::is_same(&file.path, path),
        (Row::Firm { firm, .. }, Proof::Scanned(path) | Proof::Path(path)) => {
            firm.file().is_some_and(|file| paths::is_same(&file.path, path))
        }
        _ => false,
    }
}

/// Whether `found` speaks of `row`, not of another copy.
fn speaks_of(row: &Row, found: &Installed) -> bool {
    let runs = matches!(row, Row::Firm { firm, .. } if firm.file().is_none());
    (runs && found.proofs.contains(&Proof::Running)) || found.proofs.first().is_some_and(|proof| is_of(row, proof))
}

impl State {
    /// The Store's app that speaks of `row`.
    fn store_app(&self, row: &Row) -> Option<&Installed> {
        let (Row::Title { news, .. } | Row::File { news, .. } | Row::Firm { news, .. }) = row else { return None };
        let apps = self.apps.as_ref().filter(|apps| apps.is_of(&self.cached.table.releases))?;
        apps.app(news.release?.try_into().ok()?)?.found.filter(|found| speaks_of(row, found))
    }

    /// What only KGB's record tells of `row`.
    pub(super) fn recorded(&self, row: &Row) -> Recorded<'_> {
        let Some(found) = self.store_app(row) else { return Recorded::default() };
        // Missing files are read, whatever tells the version.
        let is_broken = found.readiness.is_some_and(Readiness::is_broken);
        Recorded {
            version: found.version.as_deref().filter(|_| found.source == Source::Record),
            is_standing: found.judge == Source::Record && !is_broken,
        }
    }

    /// Gives `rows` the standing that KGB's record judges.
    pub(super) fn judge(&self, rows: &mut [Row]) {
        for row in rows {
            let found = self.store_app(row).filter(|found| found.judge == Source::Record);
            let Some(standing) = found.map(|found| found.standing) else { continue };
            if let Row::Title { news, .. } | Row::File { news, .. } | Row::Firm { news, .. } = row {
                news.standing = standing;
            }
        }
    }

    pub(super) fn release(&self, news: &News) -> Option<&Release> {
        news.release.and_then(|at| self.cached.table.releases.releases.get(at))
    }

    /// The selected row's release, and its standing.
    pub(super) fn published(&self) -> Option<(&Release, Standing)> {
        self.published_for(self.current_row()?)
    }

    /// The release of `row`, and its standing.
    pub(super) fn published_for(&self, row: &Row) -> Option<(&Release, Standing)> {
        match row {
            Row::Title { news, .. } | Row::File { news, .. } | Row::Firm { news, .. } => {
                self.release(news).map(|release| (release, news.standing))
            }
            Row::Section { .. } | Row::Rom { .. } => None,
        }
    }

    /// A file or FIRM takes its release's title.
    pub(super) fn shown_name(&self, row: &Row) -> String {
        match row {
            Row::File { news, .. } | Row::Firm { news, .. } => display(self.release(news), row.name()).to_string(),
            _ => row.name().to_string(),
        }
    }

    /// A `.3dsx` file: what its icon file and releases tell.
    #[inline(never)]
    pub(super) fn file_card(
        &self,
        frame: &Frame,
        file: &HomebrewFile,
        news: &News,
        record: Recorded<'_>,
    ) -> TitleDetail {
        let release = self.release(news);
        let name = display(release, file.name()).to_string();
        let mut offer = Offer::new(CardType::Homebrew);
        offer
            .said(Attribute::Type, Some(Label::TitleTypeHomebrew))
            .with(Attribute::Form, card::plain(card::file_form(Label::FormFile)))
            .said(Attribute::Via, Some(Label::ViaHbLauncher))
            .with(Attribute::Publisher, card::plain(file.publisher.clone()))
            .with(Attribute::Latest, card::newer(news.standing, release))
            .recorded(record);
        TitleDetail {
            description: panel::describe(&name, &file.description),
            ..offer.detail(name, frame.settings.date)
        }
    }
}
