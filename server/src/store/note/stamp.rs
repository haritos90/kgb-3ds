//! What tells a run's title from a later copy.

use super::placed::SEEN_MARK;
use crate::platform::{Fs, Titles};
use crate::time::DAY_SECONDS;
use crate::title_id;
use crate::titles::installed::Dates;
use crate::undo::{TIME_STEP, is_one_time};

/// Ends the cell of what was read late.
const LATE: &str = "/late";

/// What is read of an installed title, where it tells.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stamp {
    /// Its version number.
    pub number: Option<u16>,
    /// Seconds since 1970, as it was installed.
    pub installed: Option<u64>,
    /// Read after the run: another copy may have come.
    pub is_late: bool,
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
    /// An earlier release's copy: no title was installed in 1970.
    pub(super) const LEFT: Stamp = Stamp { number: None, installed: Some(0), is_late: false };

    /// Reads the title `id`.
    pub fn read(fs: &dyn Fs, system: &dyn Titles, id: u64) -> Stamp {
        let number = system.installed_version(id, title_id::media_for(id));
        Stamp { number, installed: Dates::new(fs).of_id(id), is_late: false }
    }

    /// Its cell in the note, if anything was read.
    pub(super) fn cell(self) -> Option<String> {
        let number = self.number.map_or_default(|number| number.to_string());
        let installed = self.installed.map_or_default(|seconds| seconds.to_string());
        let late = if self.is_late { LATE } else { "" };
        (self != Stamp::default()).then(|| format!("{number}{SEEN_MARK}{installed}{late}"))
    }

    pub(super) fn parse(cell: &str) -> Stamp {
        let read = cell.strip_suffix(LATE);
        let (number, installed) = read.unwrap_or(cell).split_once(SEEN_MARK).unwrap_or_default();
        Stamp { number: number.parse().ok(), installed: installed.parse().ok(), is_late: read.is_some() }
    }
}

/// Whether a title installed `on` came after `when`.
fn is_after(on: u64, when: u64) -> bool {
    on + TIME_STEP >= when
}

impl Mark {
    /// Whether no other copy passes for that one.
    pub fn is_exact(self) -> bool {
        !self.stamp.is_late && !self.is_partial()
    }

    pub(super) fn is_partial(self) -> bool {
        self.stamp.number.is_none() || self.stamp.installed.is_none()
    }

    /// Whether a copy installed `on` may be that one.
    pub(super) fn is_near(self, on: u64) -> bool {
        is_after(on, self.when) && self.is_of(Stamp { installed: Some(on), ..self.stamp })
    }

    /// Whether that copy may be of an earlier release.
    pub fn is_doubtful(self, now: Stamp) -> bool {
        self.stamp.installed.is_none() && now.installed.is_some_and(|on| !is_after(on, self.when))
    }

    /// Whether what reads as `now` replaced it after `when`.
    pub fn was_replaced(self, now: Stamp, when: u64) -> bool {
        let is_another = self.stamp.number.is_some() && self.stamp.number != now.number;
        !self.is_of(now) && now.installed.map_or(is_another, |on| is_after(on, when))
    }

    /// Whether the title that reads as `now` is that copy.
    pub fn is_of(self, now: Stamp) -> bool {
        let Stamp { number, installed, .. } = self.stamp;
        let is_in_time = match installed {
            Some(_) => is_one_time(installed, now.installed),
            // No run lasts a day: beyond, it is another copy.
            None => now.installed.is_none_or(|on| on.abs_diff(self.when) <= DAY_SECONDS),
        };
        is_in_time && (number.is_none() || number == now.number)
    }
}
