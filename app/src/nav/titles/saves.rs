//! Save data sizes, measured off the screen thread.

use std::sync::Arc;
use std::time::Instant;

use server::platform::{Fs, Media, Title};
use server::title_id::Kind;
use server::titles;

use crate::app::App;
use crate::nav::lane::Lane;
use crate::period::CURSOR_REST;

/// A finished measure.
struct Measured {
    game: u64,
    bytes: Option<u64>,
}

/// Since when the cursor has stayed on a game.
struct Rest {
    game: u64,
    since: Instant,
}

/// Games on the card keep their saves there.
fn is_measured(game: &Title) -> bool {
    game.media != Some(Media::Nand) && Kind::of(game.id) == Kind::Game
}

#[derive(Default)]
pub struct Saves {
    /// Bytes by game; none when it keeps no save.
    known: Vec<(u64, Option<u64>)>,
    lane: Lane<Measured>,
    rest: Option<Rest>,
    /// Measures taken, so pages built from them follow.
    readings: u32,
}

impl Saves {
    fn index(&self, game: u64) -> Result<usize, usize> {
        self.known.binary_search_by_key(&game, |(kept, _)| *kept)
    }

    /// When the resting cursor's save is measured.
    pub fn until(&self) -> Option<Instant> {
        let rest = self.rest.as_ref().filter(|rest| self.index(rest.game).is_err())?;
        self.lane.is_free().then_some(rest.since + CURSOR_REST)
    }

    pub fn forget(&mut self) {
        self.known.clear();
        self.readings = self.readings.wrapping_add(1);
    }

    pub fn readings(&self) -> u32 {
        self.readings
    }

    /// `game`'s save data as `show` writes its size.
    pub fn value(&self, game: Option<&Title>, show: impl Fn(u64) -> String) -> String {
        let Some(game) = game.filter(|game| is_measured(game)) else {
            return "—".into();
        };
        match self.index(game.id) {
            Err(_) => crate::language::PENDING.into(),
            Ok(at) => self.known[at].1.map_or_else(|| "—".into(), show),
        }
    }

    /// Takes a finished measure; starts one once the cursor rested.
    pub fn prepare(&mut self, app: &App, game: Option<&Title>, now: Instant) {
        if let Some(done) = self.lane.take() {
            match self.index(done.game) {
                Ok(at) => self.known[at].1 = done.bytes,
                Err(at) => self.known.insert(at, (done.game, done.bytes)),
            }
            self.readings = self.readings.wrapping_add(1);
        }
        let game = game.filter(|game| is_measured(game)).map(|game| game.id);
        if game != self.rest.as_ref().map(|rest| rest.game) {
            self.rest = game.map(|game| Rest { game, since: now });
        }
        let Some(rest) = &self.rest else { return };
        let is_due = now.saturating_duration_since(rest.since) >= CURSOR_REST && self.index(rest.game).is_err();
        if !is_due || !self.lane.is_free() {
            return;
        }
        let game = rest.game;
        let fs: Arc<dyn Fs> = app.sd.clone();
        if !self.lane.start(app, move || Measured { game, bytes: titles::save_bytes(fs.as_ref(), game) }) {
            // No thread free: tried again after another rest.
            self.rest = None;
        }
    }
}
