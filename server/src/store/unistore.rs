//! Store files as Universal-Updater reads them: apps in JSON.

mod app;
mod facts;
pub(super) mod index;
mod pass;
mod values;

use std::sync::Arc;

use super::details::Details;
use crate::homebrew::{Release, Releases};

pub(super) use pass::{Apps, info, read};

/// The largest store file taken; Universal-DB's has 1 MiB.
pub const MOST_FILE_BYTES: u64 = 4 << 20;
/// Universal-DB's mean entry fills the largest file 1967 times.
pub const MOST_APPS: usize = 2048;
/// The largest entry opened, in bytes.
pub const MOST_ENTRY_BYTES: u32 = 256 << 10;
/// Formats read, as Universal-Updater takes them.
const VERSIONS: [u64; 2] = [3, 4];
const SYSTEM_3DS: &str = "3ds";

/// What a store file says of itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Info {
    pub title: String,
    /// Empty when the file names none.
    pub author: String,
    /// Moves up with every change of the store.
    pub revision: i64,
    /// Where these lines can be asked for alone.
    pub info_link: Option<String>,
    /// Where the file says it lives.
    pub link: Option<String>,
}

/// Where an app's entry lies, and what it offers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mark {
    pub(super) at: u64,
    pub(super) length: u32,
    /// Consoles it names, such as `3DS` and `NDS`.
    pub consoles: Vec<String>,
    /// Whether a download names a `.cia` or `.3dsx` file.
    pub has_3ds_file: bool,
    /// Its downloads, unchecked until the app is opened.
    pub scripts: u32,
}

impl Mark {
    /// The signed table's rule; one naming no console counts.
    pub fn is_for_3ds(&self) -> bool {
        let is_named = || self.consoles.iter().any(|console| console.eq_ignore_ascii_case(SYSTEM_3DS));
        self.consoles.is_empty() || self.has_3ds_file || is_named()
    }
}

/// Entries a store holds that are not listed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LeftOut {
    /// Without a usable title.
    pub unnamed: usize,
    /// Under the title of an earlier entry.
    pub doubled: usize,
}

/// A store's apps, from its index.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Catalogue {
    pub(super) stamp: index::Stamp,
    /// The rows; description and licence wait for `App`.
    pub releases: Arc<Releases>,
    /// A mark for each row, in the rows' order.
    pub marks: Vec<Mark>,
    pub left_out: LeftOut,
}

impl Catalogue {
    /// The same store without the apps for other consoles.
    pub fn for_3ds(self) -> Catalogue {
        if self.marks.iter().all(Mark::is_for_3ds) {
            return self;
        }
        let Releases { mut releases, skipped } = Arc::unwrap_or_clone(self.releases);
        let mut marks = self.marks;
        let mut kept = marks.iter().map(Mark::is_for_3ds);
        releases.retain(|_| kept.next().unwrap_or_default());
        marks.retain(Mark::is_for_3ds);
        releases.shrink_to_fit();
        marks.shrink_to_fit();
        Catalogue { releases: Arc::new(Releases { releases, skipped }), marks, ..self }
    }
}

/// One app of a store, read whole.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct App {
    pub release: Release,
    pub details: Details,
}

#[cfg(all(test, not(target_os = "horizon")))]
pub(super) mod tests;
