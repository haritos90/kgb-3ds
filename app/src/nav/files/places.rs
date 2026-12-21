//! The places Files shows, for what watching pages may see.

use super::{Page, State};

/// The folder shown, the one opening, files read, names picked.
pub struct Places<'a> {
    pub dir: &'a str,
    pub next: Option<&'a str>,
    pub read: Vec<&'a str>,
    /// The names in `dir` whose properties show.
    pub picked: Vec<&'a str>,
}

impl State {
    pub(in crate::nav) fn places(&self) -> Places<'_> {
        let read = match self.page {
            Page::Text => self.reading.items().map(|item| item.path.as_str()).collect(),
            Page::Edit => self.edited().collect(),
            _ => Vec::new(),
        };
        let picked = match self.page {
            Page::Properties { from } => self.targets(from).into_iter().map(|entry| entry.name.as_str()).collect(),
            _ => Vec::new(),
        };
        Places { dir: &self.dir, next: self.next.as_deref(), read, picked }
    }
}
