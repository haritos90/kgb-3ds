//! The rows of KGB's own check and of each table's.

use server::config::{Check, Settings};
use server::failure::{Failure, Fault};
use server::time;
use ui::Label;
use ui::model::Tone;

use crate::app::App;
use crate::homebrew::CheckState;
use crate::language;
use crate::nav::store::HomebrewUpdates;

/// Withdrawn, or not what was signed: only a check helps.
pub(super) fn is_gone(fault: &Fault) -> bool {
    matches!(
        fault.failure,
        Failure::SiteMissing | Failure::ReleaseMismatch | Failure::InvalidCiaHeader | Failure::ReplyTooLarge
    )
}

/// What is known of one check right now.
pub(super) enum Known {
    Never,
    Checking,
    /// The version on its way, and its percentage.
    Downloading(String, u8),
    /// Nothing newer, as of then.
    Current(u64),
    /// Checked then; what it found is not known here.
    Checked(u64),
    /// A release that is not on the card yet.
    Newer(String),
    /// Its download failed since it was found.
    NotDownloaded(Fault),
    /// Installed homebrew with updates, as of then.
    Outdated(usize, u64),
    Failed(Fault),
}

impl Known {
    /// Reads `check`; `outdated` counts the homebrew with updates.
    pub(super) fn of(app: &App, check: Check, outdated: Option<usize>) -> Known {
        let homebrew = &app.homebrew;
        let is_own = check == Check::App;
        if let Some((version, percent)) = app.downloading_update().filter(|_| is_own) {
            return Known::Downloading(version, percent);
        }
        match homebrew.check_state(check) {
            CheckState::Running => return Known::Checking,
            CheckState::Failed(fault) => return Known::Failed(fault),
            CheckState::Idle | CheckState::Ok => {}
        }
        if let Some(newest) = homebrew.missing().filter(|_| is_own) {
            let version = newest.latest.version;
            return app.download_fault(&version).map_or(Known::Newer(version), Known::NotDownloaded);
        }
        let Some(at) = homebrew.last_checked(check) else { return Known::Never };
        // Counted against the table before, it proves nothing.
        let outdated = outdated.filter(|_| !homebrew.brought.has_table());
        // An earlier launch's answers prove nothing now.
        let is_checked = homebrew.check_state(check) == CheckState::Ok;
        let is_current = match check {
            Check::App => homebrew.latest().is_some() && !homebrew.has_ready(),
            Check::List => is_checked && outdated == Some(0),
            Check::Games => is_checked && !homebrew.library().has_no_index(),
        };
        match outdated {
            Some(count) if check == Check::List && count > 0 => Known::Outdated(count, at),
            _ if is_current => Known::Current(at),
            _ => Known::Checked(at),
        }
    }

    /// The row's value: a time of today, else the day.
    pub(super) fn value(&self, settings: &Settings) -> (String, Tone) {
        let when = |at: u64| {
            let is_today = time::is_same_day(at, time::now());
            if is_today { language::clock(at, settings.time) } else { language::date(at, settings.date) }
        };
        match self {
            Known::Never => (language::string(Label::ValueNeverChecked), Tone::Muted),
            Known::Checking => (language::string(Label::ClocksChecking), Tone::Muted),
            Known::Downloading(version, percent) => {
                (language::fill(Label::ValueDownloadAt, &[version, &percent.to_string()]), Tone::Good)
            }
            Known::Current(at) => (language::fill(Label::ValueUpToDate, &[&when(*at)]), Tone::Muted),
            Known::Checked(at) => (language::fill(Label::ValueCheckedAt, &[&when(*at)]), Tone::Muted),
            Known::Newer(version) => (language::fill(Label::ValueAvailable, &[version]), Tone::Good),
            Known::Outdated(count, at) => {
                let fills = [language::count(*count as u64), when(*at)];
                (
                    language::counted_with(Label::ValueHomebrewFound, *count, &fills.each_ref().map(String::as_str)),
                    Tone::Good,
                )
            }
            Known::NotDownloaded(fault) | Known::Failed(fault) => (language::cause(fault), Tone::Warn),
        }
    }
}

/// What A does on a check's row, if anything.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Act {
    Check,
    Download,
    Open,
}

impl Act {
    pub(super) fn on(app: &App, check: Check, updates: HomebrewUpdates) -> Option<Act> {
        if app.homebrew.is_busy(check) {
            return None;
        }
        match Known::of(app, check, updates.count) {
            Known::Outdated(..) if updates.can_open => Some(Act::Open),
            Known::Newer(_) if app.can_update() => Some(Act::Download),
            Known::NotDownloaded(fault) if !is_gone(&fault) && app.can_update() => Some(Act::Download),
            _ => Some(Act::Check),
        }
    }

    pub(super) fn label(self) -> Label {
        match self {
            Act::Check => Label::ControlCheck,
            Act::Download => Label::ControlDownload,
            Act::Open => Label::ControlOpen,
        }
    }
}
