//! The games' mods folders, read off the screen thread.

use std::io;
use std::sync::Arc;
use std::time::Instant;

use server::platform::Fs;
use server::titles::mods::{self, Mods};

use crate::app::App;
use crate::nav::lane::Lane;
use crate::period::RETRY_PAUSE;

#[derive(Default)]
pub struct ModsFolders {
    lane: Lane<io::Result<Vec<Mods>>>,
    /// The last reading; empty when it failed.
    known: Option<Vec<Mods>>,
    /// The earliest the next reading starts.
    pause: Option<Instant>,
    /// Readings taken, so pages built from them follow.
    readings: u32,
}

impl ModsFolders {
    /// `title`'s folder, once read; none when it has none.
    pub fn of(&self, title: u64) -> Option<&Mods> {
        self.known.as_ref()?.iter().find(|mods| mods.title == title)
    }

    /// `title`'s folder, when the undo space would keep it.
    pub fn kept(&self, title: u64, app: &App) -> Option<&Mods> {
        self.of(title).filter(|found| mods::undo_keeps(&app.state, std::slice::from_ref(*found)))
    }

    pub fn forget(&mut self) {
        self.known = None;
        self.readings = self.readings.wrapping_add(1);
    }

    pub fn readings(&self) -> u32 {
        self.readings
    }

    /// Takes a finished reading; starts one if none is known.
    pub fn prepare(&mut self, app: &App) {
        if let Some(read) = self.lane.take() {
            self.known = Some(read.unwrap_or_default());
            self.readings = self.readings.wrapping_add(1);
        }
        let is_paused = self.pause.is_some_and(|until| Instant::now() < until);
        if self.known.is_some() || !self.lane.is_free() || is_paused {
            return;
        }
        let fs: Arc<dyn Fs> = app.storages.clone();
        self.pause = (!self.lane.start(app, move || mods::scan(fs.as_ref()))).then(|| Instant::now() + RETRY_PAUSE);
    }
}
