//! FIRM rows and cards: the running Luma3DS and its payloads.

use server::firm::{Firm, Luma};
use server::time::DateFormat;
use server::titles::rows::News;
use ui::Label;
use ui::model::{Attribute, Badge, CardType, FactGroup, TitleDetail, TitleRow};

use super::State;
use super::card::{self, Offer};
use super::panel::{NONE, fact};
use super::patching;
use super::properties::{flagged, group, moment};
use super::release::{self, Recorded, dated, tone};
use crate::language;
use crate::nav::Frame;

/// The file's day, when it stands in for a version.
fn stand_in_day(firm: &Firm) -> Option<u64> {
    firm.written().filter(|_| firm.version().is_none())
}

/// Luma3DS's commit, or a dash.
fn commit(luma: &Luma) -> String {
    luma.commit_text().unwrap_or_else(|| NONE.to_string())
}

/// A FIRM: its version, else its day.
pub(super) fn firm_row(firm: &Firm, news: &News, date: DateFormat, now: u64) -> TitleRow {
    let written = || firm.written().map_or_default(|seconds| language::date(seconds, date));
    TitleRow {
        icon: None,
        name: firm.name().to_string(),
        badge: Some(Badge::Form(language::string(Label::FormFirm))),
        detail: firm.version().map_or_else(written, |version| version.to_string()),
        is_recorded: false,
        tone: dated(tone(news.standing), stand_in_day(firm), now),
        size: firm.file().map_or_else(|| NONE.to_string(), |file| language::size(file.size)),
        doing: None,
    }
}

/// Luma3DS's version, commit, game patching; a file's path, size, day.
pub(super) fn groups(frame: &Frame, firm: &Firm, running: Option<bool>) -> Vec<FactGroup> {
    let version = fact(Label::FactVersion, firm.version().map_or_else(|| NONE.to_string(), |found| found.to_string()));
    match firm {
        Firm::Luma(luma) => {
            let facts = vec![
                version,
                fact(Label::FactCommit, commit(luma)),
                fact(Label::FactGamePatching, patching::text(&luma.game_patching, running)),
            ];
            vec![group(Label::GroupTitle, facts)]
        }
        Firm::File(file) => {
            let package = vec![
                fact(Label::FactFile, file.path.clone()),
                fact(Label::FactSize, language::size(file.size)),
                fact(Label::FactModified, moment(frame, file.written)),
            ];
            let package = flagged(group(Label::GroupPackage, package), &[(Label::FactModified, file.written)]);
            vec![group(Label::GroupTitle, vec![version]), package]
        }
    }
}

impl State {
    /// A FIRM's card: Via is Luma3DS for its payloads.
    #[inline(never)]
    pub(super) fn firm_card(&self, frame: &Frame, firm: &Firm, news: &News, record: Recorded<'_>) -> TitleDetail {
        let release = self.release(news);
        let file = firm.file();
        let version = firm.version().map_or_default(|version| version.to_string());
        let is_unknown = version.is_empty() && record.version.is_none();
        let latest = if is_unknown { card::dash() } else { card::newer(news.standing, release) };
        let mut offer = Offer::new(CardType::Homebrew);
        offer
            .said(Attribute::Type, Some(Label::TitleTypeHomebrew))
            .with(Attribute::Form, card::plain(file.map_or_default(|_| card::file_form(Label::FormFirm))))
            .said(Attribute::Via, file.filter(|file| file.is_payload()).map(|_| Label::ViaLuma))
            .with(Attribute::Version, card::plain(version))
            .with(Attribute::Latest, latest)
            .recorded(record);
        offer.detail(release::display(release, firm.name()).to_string(), frame.settings.date)
    }
}
