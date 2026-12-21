//! Thread-safe installer slot and off-thread download helpers.

use std::io;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use server::failure::Failure;
use server::install::Installer;
use server::install::link::{Own, Verdict, check as check_link_text, read_last_links};
use server::lock::LockExt;
use server::platform::{Fs, Worker};
use server::signature::Key;
use server::state::State;
use server::toast::Toast;

use super::App;
use crate::nav::Lane;
use crate::platform::Platform;

/// Refreshes cached last links off-thread, discarding stale reads.
#[derive(Default)]
pub(super) struct LastLinks {
    lane: Lane<(u32, Option<String>)>,
    turn: AtomicU32,
}

/// Shared lazy installer handle, safe to open from workers.
#[derive(Clone, Default)]
pub(super) struct InstallerSlot {
    /// Serializes worker opens without blocking main-thread reads.
    opening: Arc<Mutex<()>>,
    slot: Arc<Mutex<Option<Arc<Installer>>>>,
}

impl InstallerSlot {
    pub(super) fn get(&self) -> Option<Arc<Installer>> {
        self.slot.locked().clone()
    }

    pub(super) fn open(
        &self,
        plat: Arc<dyn Platform>,
        sd: Arc<dyn Fs>,
        state: Arc<State>,
        key: Key,
    ) -> io::Result<Arc<Installer>> {
        if let Some(installer) = self.get() {
            return Ok(installer);
        }
        let _open = self.opening.locked();
        if let Some(installer) = self.get() {
            return Ok(installer);
        }
        let started = Installer::start_trusting(plat, sd, state, key)?;
        *self.slot.locked() = Some(started.clone());
        Ok(started)
    }
}

impl App {
    /// The install queue, if already started.
    pub fn running_installer(&self) -> Option<Arc<Installer>> {
        self.installer.get()
    }

    /// Closure that opens or reuses the install queue off-thread.
    pub fn installer_opener(&self) -> impl FnOnce() -> io::Result<Arc<Installer>> + Send + 'static {
        let (slot, plat, sd, state, key) =
            (self.installer.clone(), self.plat.clone(), self.sd.clone(), self.state.clone(), self.homebrew.key());
        move || slot.open(plat, sd, state, key)
    }

    /// The install queue the server and Files share.
    #[cfg(test)]
    pub fn installer(&self) -> io::Result<Arc<Installer>> {
        self.installer.open(self.plat.clone(), self.sd.clone(), self.state.clone(), self.homebrew.key())
    }

    /// Checks `text`'s links without touching the card or blocking IPC.
    pub fn check_links(&self, text: &str) -> server::failure::Result<Vec<Verdict>> {
        let name = self.running_installer().and_then(|installer| installer.bonjour().locked().clone());
        let own = Own { ip: self.plat.cached_ip(), name };
        check_link_text(text, &own)
    }

    /// Refreshes cached last links off-thread; returns what is known now.
    pub fn refresh_last_links(&self) -> Option<String> {
        // Discard any unconsumed read from an earlier chooser.
        self.last_links.lane.take();
        let turn = self.last_links.turn.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        if self.last_links.lane.is_free() {
            let (sd, state) = (self.sd.clone(), self.state.clone());
            self.last_links.lane.start(self, move || (turn, read_last_links(sd.as_ref(), &state)));
        }
        self.last_links
            .lane
            .take()
            .filter(|(done, _)| *done == turn)
            .map_or_else(|| self.state.last_links(), |(_, fresh)| fresh)
    }

    /// Applies freshly read last links; true when `last` changed.
    pub fn take_last_links(&self, last: &mut Option<String>) -> bool {
        let Some((done, fresh)) = self.last_links.lane.take() else { return false };
        if done != self.last_links.turn.load(Ordering::Acquire) || *last == fresh {
            return false;
        }
        *last = fresh;
        true
    }

    /// Removes kept download `id` off the screen thread.
    pub fn delete_download(&self, id: String) {
        let open = self.installer_opener();
        let started = self.plat.spawn(
            Worker::Lane,
            Box::new(move || {
                if let Ok(installer) = open() {
                    installer.delete_download(&id);
                }
            }),
        );
        if started.is_err() {
            self.refusals.because(Toast::NotStarted, Failure::NoThread);
        }
    }
}
