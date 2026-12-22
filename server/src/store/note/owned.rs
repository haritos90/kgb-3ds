//! Whose file stands at a path.

use std::collections::HashMap;

use super::placed::Placed;
use super::{Noted, Origin, folded};
use crate::paths;

/// An app that another store's note tells of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Holder {
    pub origin: Origin,
    /// Its name in that store.
    pub app: String,
}

/// What earlier runs placed, by whose they were.
#[derive(Default)]
pub struct Owned {
    /// The runs of the app itself.
    own: Vec<Placed>,
    /// The runs of every other app.
    others: Vec<Placed>,
    /// The other stores' apps.
    holders: Vec<Holder>,
    /// Their files, folded, and whose each is.
    files: HashMap<String, usize>,
    titles: Vec<(u64, usize)>,
    /// Their folders with files too many to list.
    counted: Vec<(String, usize)>,
}

impl Owned {
    /// As the runs `noted` tell it of `origin`'s app `app`.
    pub fn new(noted: Noted, origin: &Origin, app: &str) -> Owned {
        let (own, others): (Vec<_>, Vec<_>) = noted.into_all().partition(|run| run.is_of(origin, app));
        let mut owned = Owned { own: own.into_iter().map(|run| run.placed).collect(), ..Owned::default() };
        for mut run in others {
            let mut holds = None;
            if run.origin != *origin {
                let holder = owned.holders.len();
                owned.titles.extend(run.placed.titles.iter().map(|title| (*title, holder)));
                let folders = run.placed.folders().filter(|_| run.placed.unlisted > 0);
                owned.counted.extend(folders.map(|folder| (folder.to_string(), holder)));
                owned.holders.push(Holder { origin: run.origin, app: run.app });
                holds = Some(holder);
            }
            for (key, file) in std::mem::take(&mut run.placed.files) {
                if owned.own.iter().any(|own| own.holds(&file.path)) {
                    run.placed.files.insert(key.clone(), file);
                }
                owned.files.extend(holds.map(|holder| (key, holder)));
            }
            owned.others.push(run.placed);
        }
        owned
    }

    /// Whether the app put `path` there, `placed` being this run.
    pub fn holds(&self, path: &str, placed: &Placed) -> bool {
        if placed.lists(path) {
            return true;
        }
        // This run may have moved it there.
        let before = placed.came_from(path);
        let is_moved = || self.own.iter().chain(&self.others).any(|run| run.has_moved(&before));
        let is_own = self.own.iter().any(|run| run.lists(&before))
            || (self.own.iter().any(|run| run.holds(&before)) && !is_moved());
        is_own && !self.others.iter().any(|run| run.holds(&before))
    }

    /// Whether an earlier run of the app installed `title`.
    pub fn has_title(&self, title: u64) -> bool {
        self.own.iter().any(|run| run.titles.contains(&title))
    }

    /// Whether another store's app is noted at all.
    pub fn has_holders(&self) -> bool {
        !self.holders.is_empty()
    }

    /// The other store's app whose file stands at `path`.
    pub fn holder(&self, path: &str, placed: &Placed) -> Option<&Holder> {
        if self.holders.is_empty() || placed.lists(path) {
            return None;
        }
        let before = placed.came_from(path);
        let is_listed = || self.own.iter().any(|run| run.lists(&before));
        let counted = || self.counted.iter().find(|(folder, _)| paths::is_inside(folder, &before));
        let at = match self.files.get(&folded(&before)) {
            Some(at) => at,
            None => counted().filter(|_| !is_listed()).map(|(_, at)| at)?,
        };
        self.holders.get(*at)
    }

    /// The other store's app that installed `title`.
    pub fn title_holder(&self, title: u64) -> Option<&Holder> {
        let (_, at) = self.titles.iter().find(|(held, _)| *held == title)?;
        self.holders.get(*at)
    }
}
