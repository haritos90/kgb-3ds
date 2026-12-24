//! Links' downloads kept on the card, waiting to go on.

use super::State;
use crate::lock::LockExt;

/// A kept download, as the job list shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unfinished {
    /// Its part's name on the card.
    pub id: String,
    /// The link without credentials, query or fragment.
    pub link: String,
    pub name: String,
    /// Bytes a resume keeps.
    pub held: u64,
    pub total: u64,
    /// What its part takes on the card: what Delete frees.
    pub size: u64,
    /// The kept link it resumes from; none to resend.
    pub full: Option<String>,
}

impl State {
    /// The kept downloads, newest first.
    pub fn unfinished(&self) -> Vec<Unfinished> {
        self.unfinished.locked().clone()
    }

    /// Lists `download` first, in place of one of its id.
    pub fn list_unfinished(&self, download: Unfinished) {
        let mut listed = self.unfinished.locked();
        listed.retain(|kept| kept.id != download.id);
        listed.insert(0, download);
    }

    /// Takes download `id` off the list; one caller gets it.
    pub fn take_unfinished(&self, id: &str) -> Option<Unfinished> {
        let mut listed = self.unfinished.locked();
        let at = listed.iter().position(|kept| kept.id == id)?;
        Some(listed.remove(at))
    }

    /// Sets each download's kept link by `find`.
    pub fn relink_unfinished(&self, find: impl Fn(&str) -> Option<String>) {
        for kept in self.unfinished.locked().iter_mut() {
            kept.full = find(&kept.id).or_else(|| kept.full.take());
        }
    }

    /// Cached text of the last accepted install links.
    pub fn last_links(&self) -> Option<String> {
        self.last_links.locked().clone()
    }

    /// Updates the cached last install links text.
    pub fn set_last_links(&self, links: Option<String>) {
        *self.last_links.locked() = links;
    }
}
