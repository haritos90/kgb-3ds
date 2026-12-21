//! Play time from the console's history, read in the background.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use server::catalog::Class;
use server::platform::Fs;
use server::time::{self, DateFormat};
use server::titles::play_time::{self, Played, Tally};
use server::titles::started::{self, Closed, Record};
use ui::Label;
use ui::model::{FactGroup, Pair};

use super::panel::{NONE, PENDING, fact};
use super::properties::{flagged, group};
use crate::app::App;
use crate::language;
use crate::nav::lane::Lane;
use crate::period::RETRY_PAUSE;
use crate::platform::Platform;

/// Play time by title; none when the history is unreadable.
type Plays = Option<Arc<HashMap<u64, Played>>>;

/// One reading of the history, and what it closed.
struct Reading {
    plays: Plays,
    closed: Closed,
}

/// Reads the history, closing the jumps the play file holds.
fn reading(plat: &dyn Platform, sd: &dyn Fs) -> Reading {
    let mut tally = Tally::default();
    let now = play_time::minutes_of(time::now());
    let (read, closed) = started::close(sd, now, |each| {
        plat.play_history(&mut |event| {
            tally.add(event);
            each(event);
        })
    });
    Reading { plays: read.ok().map(|()| Arc::new(tally.finish())), closed }
}

/// Play time for games, screen time for the rest.
fn time_label(class: Class) -> Label {
    if class == Class::Game { Label::FactPlayTime } else { Label::FactScreenTime }
}

#[derive(Default)]
pub struct History {
    lane: Lane<Reading>,
    /// The last reading; none before the first ends.
    known: Option<Plays>,
    /// What the cores played, by game file.
    started: Vec<Record>,
    /// The list was read again: so is the history.
    is_stale: bool,
    /// The title list's stamp when last followed.
    stamp: Option<u32>,
    /// The earliest the next reading starts.
    pause: Option<Instant>,
    /// Readings taken, so pages built from them follow.
    readings: u32,
}

impl History {
    pub fn readings(&self) -> u32 {
        self.readings
    }

    /// Reads again when the title list was read again.
    pub fn follow(&mut self, stamp: u32) {
        self.is_stale |= self.stamp.is_some_and(|known| known != stamp);
        self.stamp = Some(stamp);
    }

    /// Takes a finished reading; starts the first or fresh one.
    pub fn prepare(&mut self, app: &App) {
        if let Some(Reading { plays, closed }) = self.lane.take() {
            self.known = Some(plays);
            self.started = closed.records;
            closed.notes.into_iter().for_each(|note| app.state.log(note));
            self.readings = self.readings.wrapping_add(1);
        }
        let is_wanted = self.known.is_none() || self.is_stale;
        let is_paused = self.pause.is_some_and(|until| Instant::now() < until);
        if !is_wanted || is_paused || !self.lane.is_free() {
            return;
        }
        let (plat, sd) = (app.plat.clone(), app.sd.clone());
        let job = move || reading(plat.as_ref(), sd.as_ref());
        let is_started = self.lane.start(app, job);
        self.is_stale &= !is_started;
        self.pause = (!is_started).then(|| Instant::now() + RETRY_PAUSE);
    }

    /// Cached play tallies for off-thread launch workers.
    pub fn plays(&self) -> Plays {
        self.known.as_ref().and_then(Clone::clone)
    }

    /// `title`'s launches in `minute`; none before a reading.
    #[cfg(test)]
    pub fn launches(&self, title: u64, minute: u32) -> Option<u32> {
        let plays = self.known.as_ref()?.as_ref()?;
        Some(plays.get(&title).map_or(0, |played| played.launches_in(minute)))
    }

    /// `game`'s play, or the text standing in for it.
    fn of(&self, game: Option<u64>) -> Result<&Played, &'static str> {
        let plays = self.known.as_ref().ok_or(PENDING)?;
        plays.as_ref().zip(game).and_then(|(plays, game)| plays.get(&game)).ok_or(NONE)
    }

    /// Time, launches and last for `game`, dates in `date`'s pattern.
    pub fn values(&self, game: Option<u64>, date: DateFormat) -> [String; 3] {
        let values = Values::of(self.of(game), date);
        [values.time, values.launches, values.last]
    }

    /// The first and last play's seconds, with their labels.
    pub fn dates(&self, game: Option<u64>) -> [(Label, Option<u64>); 2] {
        let played = self.of(game).ok();
        [
            (Label::FactFirst, played.and_then(Played::first_seconds)),
            (Label::FactLast, played.and_then(Played::last_seconds)),
        ]
    }

    /// Whether the last play is dated after `now`.
    pub fn is_last_ahead(&self, game: Option<u64>, now: u64) -> bool {
        let last = self.of(game).ok().and_then(Played::last_seconds);
        last.is_some_and(|at| super::panel::is_ahead(at, now))
    }

    /// What cores played of the game at `path`; empty unrecorded.
    pub fn started(&self, path: &str, date: DateFormat) -> FactGroup {
        let played = started::find(&self.started, path).map(Record::played);
        let facts = played.as_ref().map_or_else(Vec::new, |played| {
            let values = Values::of(Ok(played), date);
            vec![
                fact(Label::FactPlayTime, values.time),
                fact(Label::FactLaunches, values.launches),
                fact(Label::FactLast, values.last),
            ]
        });
        let last = played.as_ref().and_then(Played::last_seconds);
        flagged(group(Label::GroupStarted, facts), &[(Label::FactLast, last)])
    }

    /// The card's facts and the first play, for Properties.
    pub fn page_facts(&self, game: Option<u64>, class: Class, date: DateFormat) -> Vec<Pair> {
        let values = Values::of(self.of(game), date);
        vec![
            fact(time_label(class), values.time),
            fact(Label::FactLaunches, values.launches),
            fact(Label::FactFirst, values.first),
            fact(Label::FactLast, values.last),
        ]
    }
}

/// One title's play as text.
struct Values {
    time: String,
    launches: String,
    first: String,
    last: String,
}

impl Values {
    fn of(played: Result<&Played, &str>, date: DateFormat) -> Values {
        let played = match played {
            Ok(played) => played,
            Err(stand_in) => {
                let text = || stand_in.to_string();
                let (time, launches, first, last) = (text(), text(), text(), text());
                return Values { time, launches, first, last };
            }
        };
        let (whole, rest) = played.hours_and_minutes();
        let (hours, minutes) = (language::count(u64::from(whole)), rest.to_string());
        let time = match whole {
            0 => language::fill(Label::PlayedMinutes, &[&minutes]),
            _ => language::fill(Label::PlayedHours, &[&hours, &minutes]),
        };
        let day = |at: Option<u64>| at.map_or_else(|| NONE.to_string(), |at| language::date(at, date));
        Values {
            time,
            launches: language::count(u64::from(played.launches)),
            first: day(played.first_seconds()),
            last: day(played.last_seconds()),
        }
    }
}
