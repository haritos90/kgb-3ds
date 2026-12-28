//! Whether a script waits for a person's answer.

use std::sync::atomic::Ordering;

use super::{Kind, State, Transfer};
use crate::lock::LockExt;

impl Transfer {
    /// Whether its script waits for an answer.
    pub fn is_asking(&self) -> bool {
        self.is_asking.load(Ordering::Relaxed)
    }

    pub(crate) fn set_asking(&self, is_asking: bool) {
        self.is_asking.store(is_asking, Ordering::Relaxed);
        if !is_asking {
            // The time a person took is no speed.
            self.begin_estimate();
        }
    }
}

impl State {
    /// Whether a script waits for an answer.
    pub fn is_asking(&self) -> bool {
        self.transfers.locked().iter().any(|transfer| transfer.is_asking())
    }

    /// Whether one does, and nothing else is being written.
    pub fn is_only_asking(&self) -> bool {
        let transfers = self.transfers.locked();
        let waits = |transfer: &Transfer| transfer.is_asking() || transfer.job().kind == Kind::Queued;
        transfers.iter().any(|transfer| transfer.is_asking())
            && transfers.iter().filter(|transfer| transfer.writes()).all(|transfer| waits(transfer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Settings;
    use crate::state::{Job, Reach, Subject};

    #[test]
    fn an_uninstall_prevents_sleep_while_a_script_waits_for_an_answer() {
        let state = State::new(Settings::default());
        let install = state.begin(Job::new(Kind::Install, Subject::Name("app.cia".into())), 1, Reach::Anywhere);
        install.transfer.set_asking(true);
        assert!(state.is_writing() && state.is_only_asking());
        let uninstall = state.begin(Job::new(Kind::Uninstall, Subject::Title("Game".into())), 1, Reach::Anywhere);
        assert!(state.is_writing() && !state.is_only_asking());
        uninstall.transfer.cancel();
        assert!(state.is_writing() && !state.is_only_asking());
        drop(uninstall);
        assert!(state.is_writing() && state.is_only_asking());
        drop(install);
        assert!(!state.is_writing() && !state.is_only_asking());
    }
}
