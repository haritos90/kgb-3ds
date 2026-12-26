//! What tells a run's title from a later copy.

use super::placed::SEEN_MARK;
use crate::platform::{Fs, Titles};
use crate::time::DAY_SECONDS;
use crate::title_id;
use crate::titles::installed::Dates;
use crate::undo::is_one_time;

/// What is read of an installed title, where it tells.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stamp {
    /// Its version number.
    pub number: Option<u16>,
    /// Seconds since 1970, as it was installed.
    pub installed: Option<u64>,
}

/// How a run knows the copy it installed.
#[derive(Clone, Copy, Debug)]
pub struct Mark {
    /// Seconds since 1970, as the run began.
    pub(super) when: u64,
    /// Read right after; older notes and failed readings lack it.
    pub(super) stamp: Stamp,
}

impl Stamp {
    /// An earlier release's copy: no title was installed in 1970.
    pub(super) const LEFT: Stamp = Stamp { number: None, installed: Some(0) };

    /// Reads the title `id`.
    pub fn read(fs: &dyn Fs, system: &dyn Titles, id: u64) -> Stamp {
        let number = system.installed_version(id, title_id::media_for(id));
        Stamp { number, installed: Dates::new(fs).of_id(id) }
    }

    /// Its cell in the note, if anything was read.
    pub(super) fn cell(self) -> Option<String> {
        let number = self.number.map_or_default(|number| number.to_string());
        let installed = self.installed.map_or_default(|seconds| seconds.to_string());
        (self != Stamp::default()).then(|| format!("{number}{SEEN_MARK}{installed}"))
    }

    pub(super) fn parse(cell: &str) -> Stamp {
        let (number, installed) = cell.split_once(SEEN_MARK).unwrap_or_default();
        Stamp { number: number.parse().ok(), installed: installed.parse().ok() }
    }
}

impl Mark {
    /// Whether no other copy passes for that one.
    pub fn is_exact(self) -> bool {
        self.stamp.number.is_some() && self.stamp.installed.is_some()
    }

    /// Whether the title that reads as `now` is that copy.
    pub fn is_of(self, now: Stamp) -> bool {
        let Stamp { number, installed } = self.stamp;
        let is_in_time = match installed {
            Some(_) => is_one_time(installed, now.installed),
            // No run lasts a day: beyond, it is another copy.
            None => now.installed.is_none_or(|on| on.abs_diff(self.when) <= DAY_SECONDS),
        };
        is_in_time && (number.is_none() || number == now.number)
    }
}
