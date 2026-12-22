//! Cancelling jobs, from the console or over the network.

use std::time::Instant;

use super::{Kind, State, Transfer};
use crate::lock::LockExt;

/// Who may cancel a job.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// The console and the network.
    Anywhere,
    /// The console alone.
    Console,
}

/// Which jobs a cancel picks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    One(u32),
    Every,
    /// The running install; with `all`, the queued ones too.
    Installs {
        all: bool,
    },
}

impl Which {
    fn picks(self, transfer: &Transfer) -> bool {
        let kind = transfer.job().kind;
        match self {
            Which::One(id) => transfer.id() == id,
            Which::Every => true,
            Which::Installs { all } => kind == Kind::Install || (all && kind == Kind::Queued),
        }
    }
}

/// What a cancel over the network did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cancels {
    pub cancelled: usize,
    /// Picked, yet only the console may cancel them.
    pub skipped: usize,
}

impl State {
    /// Cancels the running install, or every install and queued item.
    pub fn cancel_installs(&self, cancels_all: bool) -> usize {
        self.cancel_from_console(Which::Installs { all: cancels_all }).cancelled
    }

    /// Cancels every transfer, queued installs too.
    pub fn cancel_all(&self) -> usize {
        self.cancel_from_console(Which::Every).cancelled
    }

    pub fn cancel(&self, id: u32) -> bool {
        self.cancel_from_console(Which::One(id)).cancelled > 0
    }

    /// As someone at the console asks: any job.
    pub fn cancel_from_console(&self, which: Which) -> Cancels {
        self.cancel_picked(which, |_| false)
    }

    /// As the network asks: console-only jobs are skipped.
    pub fn cancel_from_network(&self, which: Which) -> Cancels {
        self.cancel_picked(which, Transfer::is_console_only)
    }

    /// Cancels what `which` picks, sparing what `spares` keeps.
    fn cancel_picked(&self, which: Which, spares: impl Fn(&Transfer) -> bool) -> Cancels {
        let mut cancels = Cancels::default();
        for transfer in self.transfers.locked().iter().filter(|transfer| which.picks(transfer)) {
            if spares(transfer) {
                cancels.skipped += 1;
            } else {
                if matches!(which, Which::One(_)) {
                    transfer.cancel_alone();
                } else {
                    transfer.cancel();
                }
                cancels.cancelled += 1;
            }
        }
        self.end_stale_held(Instant::now());
        if matches!(which, Which::Every) {
            self.abandon_idle_parts();
        }
        cancels
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Settings;
    use crate::state::{Job, Subject};

    fn job(kind: Kind, name: &str) -> Job {
        Job::new(kind, Subject::Name(name.into()))
    }

    #[test]
    fn the_network_skips_a_job_only_the_console_cancels() {
        let state = State::new(Settings::default());
        let nand = state.begin(job(Kind::Copy, "sys"), 0, Reach::Console);
        let guarded = state.begin_unless(job(Kind::Delete, "db"), 0, Reach::Console, |_| false).unwrap();
        let card = state.begin(job(Kind::Copy, "photos"), 0, Reach::Anywhere);
        let one = state.cancel_from_network(Which::One(nand.transfer.id()));
        assert_eq!(one, Cancels { cancelled: 0, skipped: 1 });
        assert!(!nand.transfer.is_cancelled());
        let guarded_one = state.cancel_from_network(Which::One(guarded.transfer.id()));
        assert_eq!(guarded_one, Cancels { cancelled: 0, skipped: 1 });
        assert!(!guarded.transfer.is_cancelled());
        let every = state.cancel_from_network(Which::Every);
        assert_eq!(every, Cancels { cancelled: 1, skipped: 2 });
        assert!(!nand.transfer.is_cancelled() && !guarded.transfer.is_cancelled() && card.transfer.is_cancelled());
    }

    #[test]
    fn the_console_cancels_a_job_only_it_may_cancel() {
        let state = State::new(Settings::default());
        let nand = state.begin(job(Kind::Delete, "sys"), 0, Reach::Console);
        let waiting = state.queue(job(Kind::Move, "title"), Reach::Console);
        assert_eq!(state.cancel_from_network(Which::Every), Cancels { cancelled: 0, skipped: 2 });
        assert!(!nand.transfer.is_cancelled() && !waiting.transfer.is_cancelled());
        assert!(state.cancel(nand.transfer.id()));
        assert!(nand.transfer.is_cancelled());
        assert_eq!(state.cancel_all(), 2);
        assert!(waiting.transfer.is_cancelled());
    }
}
