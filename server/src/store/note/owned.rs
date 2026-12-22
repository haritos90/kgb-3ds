//! Whose file stands at a path.

use super::placed::Placed;
use super::{Installed, Noted, Origin};

/// What earlier runs placed, by whose they were.
#[derive(Default)]
pub struct Owned {
    /// The runs of the app itself.
    own: Vec<Placed>,
    /// The runs of every other app.
    others: Vec<Placed>,
}

impl Owned {
    /// As the runs `noted` tell it of `origin`'s app `app`.
    pub fn new(noted: Noted, origin: &Origin, app: &str) -> Owned {
        let (own, others): (Vec<_>, Vec<_>) = noted.into_all().partition(|run| run.is_of(origin, app));
        let placed = |runs: Vec<Installed>| runs.into_iter().map(|run| run.placed);
        let own: Vec<Placed> = placed(own).collect();
        let is_shared = |path: &str| own.iter().any(|run| run.holds(path));
        let mut others: Vec<Placed> = placed(others).collect();
        others.iter_mut().for_each(|run| run.files.retain(|_, file| is_shared(&file.path)));
        Owned { own, others }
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
}
