//! Homebrew rows and cards: versions, days and Universal-DB's releases.

use server::homebrew::Release;
use server::homebrew::standing::{self, Standing};
use server::time::DateFormat;
use server::titles::Family;
use server::titles::homebrew::HomebrewFile;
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

/// An installed homebrew app: APP and its version.
pub(super) fn app_row(family: &Family, news: &News, release: Option<&Release>, look: &Look) -> TitleRow {
    TitleRow {
        icon: look.icon.clone(),
        name: family.name.clone(),
        badge: Some(Badge::Form(language::string(Label::FormApp))),
        detail: installed(family, release),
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

/// The release's version in full; as published when numbered apart.
pub fn latest(release: &Release) -> Option<String> {
    let text = &release.version;
    let version = standing::comparable(text).map_or_else(|| text.clone(), |version| version.to_string());
    Some(version).filter(|version| !version.is_empty())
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

impl State {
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
    pub(super) fn file_card(&self, frame: &Frame, file: &HomebrewFile, news: &News) -> TitleDetail {
        let release = self.release(news);
        let name = display(release, file.name()).to_string();
        let offer = Offer::new(CardType::Homebrew)
            .said(Attribute::Type, Some(Label::TitleTypeHomebrew))
            .with(Attribute::Form, card::plain(card::file_form(Label::FormFile)))
            .said(Attribute::Via, Some(Label::ViaHbLauncher))
            .with(Attribute::Publisher, card::plain(file.publisher.clone()))
            .with(Attribute::Latest, card::newer(news, release));
        TitleDetail {
            description: panel::describe(&name, &file.description),
            ..offer.detail(name, frame.settings.date)
        }
    }
}
