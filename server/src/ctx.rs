//! What a request handler may use.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::install::Installer;
use crate::platform::{Fs, Io, System};
use crate::state::{Era, State};
use crate::storage::joined::Storages;
use crate::storage::served::Served;

#[derive(Clone)]
pub(crate) struct Runtime {
    pub system: Arc<dyn System>,
    /// The storages as clients may see and change them.
    pub fs: Arc<dyn Fs>,
    /// The card as the app sees it, for undo.
    pub card: Arc<dyn Fs>,
    storages: Arc<Storages>,
    pub state: Arc<State>,
    pub installer: Arc<Installer>,
    pub port: u16,
    /// The listener's receive and send buffer; zero is the system's.
    pub buffers: (u32, u32),
    pub host: Arc<Mutex<Option<String>>>,
    stopped: Arc<AtomicBool>,
    /// A connection waits with no worker free for it.
    crowded: Arc<AtomicBool>,
}

impl Runtime {
    pub fn new(
        system: Arc<dyn System>,
        storages: Arc<Storages>,
        state: Arc<State>,
        installer: Arc<Installer>,
        port: u16,
    ) -> Self {
        let storages = Arc::new(Arc::unwrap_or_clone(storages).refusing_identifying());
        let buffers = system.io().buffers();
        // Links learn the name Bonjour answers to.
        let host = installer.bonjour();
        Self {
            system,
            fs: Arc::new(Served::new(storages.clone(), state.clone())),
            card: storages.clone(),
            storages,
            state,
            installer,
            port,
            buffers,
            host,
            stopped: Arc::default(),
            crowded: Arc::default(),
        }
    }

    /// As this, for a listener that took `buffers`.
    pub fn over(self, buffers: (u32, u32)) -> Runtime {
        Runtime { buffers, ..self }
    }

    /// As this, for a request that reads NAND in `era`.
    pub fn within(&self, era: Era) -> Runtime {
        let served = Served::new(self.storages.clone(), self.state.clone()).within(era);
        Runtime { fs: Arc::new(served), ..self.clone() }
    }

    /// The pacing in force on this listener.
    pub fn io(&self) -> Io {
        self.system.io_over(self.buffers)
    }

    /// Ends idle waits; false when already stopped.
    pub fn stop(&self) -> bool {
        !self.stopped.swap(true, Ordering::AcqRel)
    }

    /// Whether no request may start, stopped or ending.
    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire) || self.system.is_ending()
    }

    /// Set once stopped; idle waits end on it.
    pub fn stop_flag(&self) -> &Arc<AtomicBool> {
        &self.stopped
    }

    /// Whether a connection waits with every worker busy.
    pub fn is_crowded(&self) -> bool {
        self.crowded.load(Ordering::Acquire)
    }

    pub(crate) fn set_crowded(&self, is_crowded: bool) {
        self.crowded.store(is_crowded, Ordering::Release);
    }
}
