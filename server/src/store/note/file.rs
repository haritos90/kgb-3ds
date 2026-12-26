//! A file that a script placed, as noted.

use super::{NEW, REPLACED, escaped};
use crate::platform::Entry;
use crate::undo::Seen;

/// Parts a size or a title's number from the time.
pub(super) const SEEN_MARK: char = '/';
/// Ends the line of a file reinstalled at one release.
const REINSTALLED: &str = "same";

/// A file a script placed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub path: String,
    /// A file the app never placed was there.
    pub is_replaced: bool,
    /// As it landed; what differs now is somebody else's.
    pub(super) seen: Seen,
    /// As the change under way will leave it.
    pub(super) coming: Option<Seen>,
    /// As it stood before the last change, for undo.
    pub(super) earlier: Option<Seen>,
    /// The same release placed that one too.
    pub(super) is_reinstalled: bool,
}

/// How a run's file stands on the card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stands {
    AsLeft,
    /// At the release before, one step back.
    Back,
    Changed,
}

impl File {
    pub(super) fn new(path: &str, is_replaced: bool, seen: Seen) -> File {
        File { path: path.into(), is_replaced, seen, coming: None, earlier: None, is_reinstalled: false }
    }

    /// Whether `found` is this file, unchanged.
    pub fn is(&self, found: &Entry) -> bool {
        let found = (!found.is_folder).then(|| Seen::of(found));
        found.is_some() && (found == Some(self.seen) || found == self.coming)
    }

    /// Whether `found` is this file, or it one step back.
    pub fn is_own(&self, found: &Entry) -> bool {
        self.is(found) || (!found.is_folder && self.earlier == Some(Seen::of(found)))
    }

    /// How `found`, at its path, stands beside it.
    pub(super) fn stands(&self, found: &Entry) -> Stands {
        match (self.is(found), self.is_own(found)) {
            (true, _) => Stands::AsLeft,
            // This release placed that one too.
            (false, true) if self.is_reinstalled => Stands::AsLeft,
            (false, true) => Stands::Back,
            (false, false) => Stands::Changed,
        }
    }

    /// Its line in the note.
    #[optimize(size)]
    pub(super) fn line(&self) -> String {
        let kind = if self.is_replaced { REPLACED } else { NEW };
        let look = |look: Option<Seen>| {
            look.map_or_default(|Seen { size, mtime }| {
                format!("{size}{SEEN_MARK}{}", mtime.map_or_default(|seconds| seconds.to_string()))
            })
        };
        let [seen, coming, earlier] = [Some(self.seen), self.coming, self.earlier].map(look);
        let end = if self.is_reinstalled && self.earlier.is_some() { REINSTALLED } else { "" };
        let looks = [&seen, &coming, &earlier, end].join("\t");
        format!("{kind}\t{}\t{}\n", escaped(&self.path), looks.trim_end_matches('\t'))
    }

    /// Reads a line's cells after its kind.
    #[optimize(size)]
    pub(super) fn parse(is_replaced: bool, cells: &[String]) -> Option<File> {
        let look = |cell: &String| {
            let (size, mtime) = cell.split_once(SEEN_MARK)?;
            let mtime = if mtime.is_empty() { None } else { Some(mtime.parse().ok()?) };
            Some(Seen { size: size.parse().ok()?, mtime })
        };
        let (path, seen) = (cells.first()?.clone(), look(cells.get(1)?)?);
        let [coming, earlier] = [2, 3].map(|at| cells.get(at).and_then(look));
        let is_reinstalled = cells.get(4).is_some_and(|end| end == REINSTALLED);
        Some(File { path, is_replaced, seen, coming, earlier, is_reinstalled })
    }
}
