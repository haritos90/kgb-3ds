//! What tells a run's title from a later copy.

use super::placed::SEEN_MARK;
use crate::platform::{Fs, Titles};
use crate::time::DAY_SECONDS;
use crate::title_id;
use crate::titles::installed::Dates;
use crate::undo::{TIME_STEP, is_one_time};

/// Ends the cell of what was read late.
const LATE: &str = "/late";
/// Ends the cell of a title that stayed.
const STAYED: &str = "/stayed";
/// Ends the cell of one that was another's by then.
const FOUND: &str = "/found";

/// How a run came by a title.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Came {
    /// The run installed it.
    #[default]
    Landed,
    /// Read after the run: another copy may have come.
    Late,
    /// An earlier release's, which the run left there.
    Stayed,
    /// Another's copy, which the run left there.
    Found,
}

impl Came {
    /// Whether the title was there before the run.
    fn is_older(self) -> bool {
        matches!(self, Came::Stayed | Came::Found)
    }
}

/// What is read of an installed title, where it tells.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stamp {
    /// Its version number.
    pub number: Option<u16>,
    /// Seconds since 1970, as it was installed.
    pub installed: Option<u64>,
    pub came: Came,
}

/// Whose an installed title is, beside a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whose {
    /// As the run installed it.
    Own,
    /// Not known to be the run's, nor to be newer.
    Before,
    /// Another copy took its place since.
    Another,
}

/// How a run knows the copy it installed.
#[derive(Clone, Copy, Debug)]
pub struct Mark {
    /// Seconds since 1970, as the run began.
    pub(super) when: u64,
    /// Older notes and failed readings lack parts of it.
    pub(super) stamp: Stamp,
}

impl Stamp {
    /// Reads the title `id`.
    pub fn read(fs: &dyn Fs, system: &dyn Titles, id: u64) -> Stamp {
        let number = system.installed_version(id, title_id::media_for(id));
        Stamp { number, installed: Dates::new(fs).of_id(id), came: Came::Landed }
    }

    /// What it is to a later release of the app.
    pub(super) fn stay(&mut self) {
        if self.came != Came::Found {
            self.came = Came::Stayed;
        }
    }

    /// Its cell in the note, if anything was read.
    pub(super) fn cell(self) -> Option<String> {
        let number = self.number.map_or_default(|number| number.to_string());
        let installed = self.installed.map_or_default(|seconds| seconds.to_string());
        let came = match self.came {
            Came::Landed => "",
            Came::Late => LATE,
            Came::Stayed => STAYED,
            Came::Found => FOUND,
        };
        (self != Stamp::default()).then(|| format!("{number}{SEEN_MARK}{installed}{came}"))
    }

    pub(super) fn parse(cell: &str) -> Stamp {
        let signs = [(LATE, Came::Late), (STAYED, Came::Stayed), (FOUND, Came::Found)];
        let ended = signs.into_iter().find_map(|(sign, came)| Some((cell.strip_suffix(sign)?, came)));
        let (read, came) = ended.unwrap_or((cell, Came::Landed));
        let (number, installed) = read.split_once(SEEN_MARK).unwrap_or_default();
        Stamp { number: number.parse().ok(), installed: installed.parse().ok(), came }
    }
}

/// Whether a title installed `on` came after `when`.
pub(in crate::store) fn is_after(on: u64, when: u64) -> bool {
    on + TIME_STEP >= when
}

impl Mark {
    /// Whether no other copy passes for that one.
    pub fn is_exact(self) -> bool {
        self.stamp.came == Came::Landed && !self.is_partial()
    }

    /// Whether it may be completed.
    pub(super) fn is_partial(self) -> bool {
        !self.stamp.came.is_older() && (self.stamp.number.is_none() || self.stamp.installed.is_none())
    }

    /// Whether a copy installed `on` may be that one.
    pub(super) fn is_near(self, on: u64) -> bool {
        is_after(on, self.when) && self.is_of(Stamp { installed: Some(on), ..self.stamp })
    }

    /// Whose the title is that reads as `now`.
    pub fn whose(self, now: Stamp) -> Whose {
        let Stamp { number, installed, came } = self.stamp;
        let by_time = match (installed, now.installed) {
            (Some(_), Some(_)) if is_one_time(installed, now.installed) => Whose::Own,
            (Some(_), Some(_)) => Whose::Another,
            (Some(_), None) => Whose::Before,
            // Without a time in the note, the start decides.
            (None, Some(on)) if !is_after(on, self.when) => Whose::Before,
            (None, Some(on)) if came.is_older() || !self.is_of_its_day(on) => Whose::Another,
            (None, _) => Whose::Own,
        };
        match by_time {
            _ if number.is_some() && number != now.number => Whose::Another,
            Whose::Own if came.is_older() => Whose::Before,
            whose => whose,
        }
    }

    /// Whether the title that reads as `now` is the app's.
    pub fn is_of(self, now: Stamp) -> bool {
        let Stamp { number, installed, came } = self.stamp;
        let is_in_time = match installed {
            Some(_) => is_one_time(installed, now.installed),
            None => !came.is_older() && now.installed.is_none_or(|on| self.is_of_its_day(on)),
        };
        came != Came::Found && is_in_time && (number.is_none() || number == now.number)
    }

    /// No run lasts a day: beyond, it is another copy.
    fn is_of_its_day(self, on: u64) -> bool {
        is_after(on, self.when) && on <= self.when + DAY_SECONDS
    }
}
