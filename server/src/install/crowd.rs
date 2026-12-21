//! DSiWare past the HOME Menu's room, told once per request.

use std::sync::{Arc, Mutex};

use super::prefix::Prefix;
use super::{Installed, Installer};
use crate::lock::LockExt;
use crate::state::{Note, Transfer, Versions};
use crate::titles::dsiware;

/// Warnings known for a package before or during install.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Warnings {
    pub dsiware: Option<usize>,
    pub needs_seed: bool,
}

impl Warnings {
    pub fn apply(self, transfer: &Transfer) {
        transfer.set_dsiware(self.dsiware);
        if self.needs_seed {
            transfer.set_needs_seed(true);
        }
    }
}

/// What a request has told so far.
#[derive(Default)]
struct Told {
    /// Its jobs that have not ended.
    open: usize,
    has_spoken: bool,
    /// Titles past the room that came after the first.
    later: u64,
    /// The titles held after the newest of them.
    held: usize,
}

/// The installs of one request, which tell once between them.
pub(super) struct Crowd {
    is_silent: bool,
    told: Mutex<Told>,
}

/// What passed after the first, told at the end.
pub(super) struct Later {
    pub more: u64,
    pub held: usize,
}

impl Crowd {
    /// A request of `jobs` installs.
    pub fn of(jobs: usize) -> Arc<Crowd> {
        Arc::new(Crowd { is_silent: false, told: Mutex::new(Told { open: jobs, ..Told::default() }) })
    }

    pub fn alone() -> Arc<Crowd> {
        Crowd::of(1)
    }

    /// Installs that tell nothing, as their question told it.
    pub fn silent() -> Arc<Crowd> {
        Arc::new(Crowd { is_silent: true, told: Mutex::default() })
    }

    /// True when the console question already told the warnings.
    pub fn is_silent(&self) -> bool {
        self.is_silent
    }

    /// Whether `held` titles are told at once; later ones wait.
    fn tells_now(&self, held: usize) -> bool {
        if self.is_silent {
            return false;
        }
        let mut told = self.told.locked();
        told.held = held;
        let is_first = !std::mem::replace(&mut told.has_spoken, true);
        told.later += u64::from(!is_first);
        is_first
    }

    /// A job ended; the last hands back what stayed untold.
    pub fn ended(&self) -> Option<Later> {
        let mut told = self.told.locked();
        told.open = told.open.saturating_sub(1);
        (told.open == 0 && told.later > 0).then(|| Later { more: told.later, held: told.held })
    }
}

impl Installer {
    /// The titles held if `title` installs fresh past the room.
    pub(super) fn dsiware_past(&self, title: u64, versions: Versions) -> Option<usize> {
        // An update or a ticket takes no place.
        if versions.from.is_some() || versions.to.is_none() {
            return None;
        }
        let mut held = None;
        self.system.listed(&mut |titles| held = dsiware::passed(titles, title));
        held
    }

    /// Marks a running transfer with warnings already known from `prefix`.
    pub(super) fn mark_transfer(&self, transfer: &Transfer, prefix: &Prefix, versions: Versions) {
        transfer.set_dsiware(self.dsiware_past(prefix.title, versions));
        if prefix.needs_seed() {
            transfer.set_needs_seed(true);
        }
    }

    /// The titles held, when `installed` passes the room and tells.
    pub(super) fn crowded(&self, crowd: &Crowd, installed: &Installed, versions: Versions) -> Option<usize> {
        self.dsiware_past(installed.title, versions).filter(|held| crowd.tells_now(*held))
    }

    /// `installed` with the count its own request tells.
    pub(super) fn alone(&self, installed: Installed, versions: Versions) -> Installed {
        let dsiware = self.crowded(&Crowd::alone(), &installed, versions);
        Installed { dsiware, ..installed }
    }

    /// Says what a request's last job found left untold.
    pub(super) fn tell_later(&self, crowd: &Crowd) {
        if let Some(Later { more, held }) = crowd.ended() {
            self.state.log(Note::install_dsiware_more(more, held as u64, dsiware::HOME_MENU_LIMIT as u64));
        }
    }
}
