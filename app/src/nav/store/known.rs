//! What a section's list can tell: its check and counts.

use server::config::Check;
use server::store::{CheckState, Counts, Filter};
use ui::model::{StoreCheck, StoreFilter, StoreSection};

use super::State;
use crate::app::App;
use crate::homebrew as checks;

/// How the last `check` of a section's table went.
pub(super) fn state_of(app: &App, check: Check) -> CheckState {
    match app.homebrew.check_state(check) {
        checks::CheckState::Running => CheckState::Checking,
        checks::CheckState::Failed(_) => CheckState::Failed,
        _ if check == Check::Games && app.homebrew.library().has_given_up() => CheckState::Failed,
        checks::CheckState::Idle | checks::CheckState::Ok => {
            app.homebrew.last_checked(check).map_or(CheckState::Never, |_| CheckState::Current)
        }
    }
}

impl State {
    /// The section's filters; nothing notes an added store's new apps.
    pub(super) fn filters(&self) -> &'static [Filter] {
        let all = Filter::of(self.listed());
        if self.added_id().is_some() { &all[..StoreFilter::ADDED.len()] } else { all }
    }

    /// Rows each of the section's filters shows; empty while unread.
    pub(super) fn counts(&self) -> Vec<usize> {
        if self.is_retro() {
            return self.retro.shelf_counts();
        }
        let counts = match self.section {
            // A store that never came has none.
            StoreSection::Homebrew
                if self.added_id().is_some() && self.added.source().is_some_and(|src| src.is_new) =>
            {
                Some(Counts::default())
            }
            StoreSection::Homebrew => self.apps().counts(),
            StoreSection::Games => self.games.counts(),
        };
        // All leads and needs no titles; Play later comes last.
        let filters = self.filters();
        let is_unlisted = self.section == StoreSection::Games && self.games.is_unlisted();
        let known = if self.is_unmarked() { 1 } else { filters.len() - usize::from(is_unlisted) };
        let shown = |counts: Counts| filters.iter().take(known).map(|filter| counts.of(*filter)).collect();
        counts.map_or_default(shown)
    }

    pub(super) fn has_table(&self) -> bool {
        if self.is_retro() {
            return self.retro.has_table();
        }
        match self.section {
            // An added store may have no app for this console.
            StoreSection::Homebrew if self.added_id().is_some() && self.added.shelf().is_some() => true,
            StoreSection::Homebrew => self.apps().has_table().unwrap_or_default(),
            StoreSection::Games => self.games.has_table(),
        }
    }

    /// Whether the rows cannot tell what is installed.
    pub(super) fn is_unmarked(&self) -> bool {
        match self.section {
            StoreSection::Homebrew => self.apps().is_unmarked(),
            StoreSection::Games => self.games.is_unmarked(),
        }
    }

    /// How the list came, or that it is being read.
    pub(super) fn check(&self, app: &App) -> StoreCheck {
        if self.is_retro() {
            return self.retro.check();
        }
        if let Some(check) = self.added_check() {
            return check;
        }
        let (is_misread, is_unread, check) = match self.section {
            StoreSection::Homebrew => (self.homebrew.is_misread, self.homebrew.has_table().is_none(), Check::List),
            StoreSection::Games => (self.games.has_failed(), self.games.is_unread(app), Check::Games),
        };
        match state_of(app, check).with_table(self.has_table()) {
            _ if is_misread => StoreCheck::Unread,
            _ if self.is_unmarked() && self.chosen().filter.tells_installed() => StoreCheck::Unlisted,
            _ if is_unread => StoreCheck::Reading,
            CheckState::Never => StoreCheck::Never,
            CheckState::Current => StoreCheck::Current,
            CheckState::Checking => StoreCheck::Checking,
            CheckState::Failed => StoreCheck::Failed,
        }
    }
}
