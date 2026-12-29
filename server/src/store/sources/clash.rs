//! Another origin's app that a store's app would touch.

use std::collections::HashSet;
use std::iter;

use super::Opened;
use super::standing::{Clash, Console, plain_id};
use crate::homebrew::{Release, words as cells};
use crate::paths;
use crate::platform::Fs;
use crate::store::details::Script;
use crate::store::note::{Installed, Origin, folded};
use crate::store::place;
use crate::store::script::Effect;
use crate::store::words::{self, drawn};
use crate::titles::homebrew::folder_of;

/// The app that an added store's app clashes with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clashing {
    pub by: Clash,
    /// The signed table, or the store that installed it.
    pub origin: Origin,
    pub app: String,
    /// The path of both; empty for a name or title.
    pub path: String,
}

/// `path`, then each folder above it.
fn upward(path: &str) -> impl Iterator<Item = &str> {
    iter::successors(Some(path), |path| Some(paths::parent(path)).filter(|above| above.len() < path.len()))
}

/// What an app's entry and scripts name, paths folded.
#[derive(Default)]
struct Named {
    titles: HashSet<u64>,
    /// Files and folders it changes, sorted.
    paths: Vec<String>,
    /// Folders it unpacks into.
    filled: HashSet<String>,
    /// Folders it moves or removes whole.
    taken: HashSet<String>,
}

impl Named {
    fn of(fs: &dyn Fs, release: &Release, scripts: &[Script]) -> Named {
        let mut named = Named { titles: release.ids.iter().map(|id| plain_id(*id)).collect(), ..Named::default() };
        release.files.iter().filter_map(|file| cells::card_path(file)).for_each(|path| named.add(&path));
        let is_folder = |path: &str| fs.stat(path).is_ok_and(|found| found.is_folder);
        for script in scripts {
            let Ok(plan) = script.plan.clone() else { continue };
            let plan = plan.on_card(is_folder);
            for effect in plan.effects() {
                match effect {
                    Effect::Covers(path) | Effect::Deletes(path) => named.add(path),
                    Effect::Fills(folder) => {
                        named.add(folder);
                        named.filled.insert(folded(folder));
                    }
                    Effect::Moves { from, to } => {
                        named.add(from);
                        named.add(to);
                        named.taken.insert(folded(from));
                    }
                    Effect::Removes(folder) => {
                        named.add(folder);
                        named.taken.insert(folded(folder));
                    }
                }
            }
        }
        named.paths.sort_unstable();
        named
    }

    fn add(&mut self, path: &str) {
        self.titles.extend(place::patched(path).map(plain_id));
        self.paths.push(folded(path));
    }

    /// Whether it changes `held`, a file or an app's folder.
    fn touches(&self, held: &str) -> bool {
        let held = folded(held);
        let inside = format!("{held}/");
        let first = self.paths.partition_point(|path| *path < inside);
        let is_entered = || self.paths.get(first).is_some_and(|path| path.starts_with(&inside));
        self.paths.binary_search(&held).is_ok()
            || is_entered()
            || folder_of(&held).is_some_and(|own| self.filled.contains(own))
            || upward(&held).any(|above| self.taken.contains(above))
    }

    fn touches_title(&self, title: u64) -> bool {
        self.titles.contains(&plain_id(title))
    }

    /// How it clashes with a signed app, its name aside.
    fn meets(&self, release: &Release) -> Option<(Clash, String)> {
        if release.ids.iter().any(|id| self.touches_title(*id)) {
            return Some((Clash::Title, String::new()));
        }
        let mut files = release.files.iter().filter_map(|file| cells::card_path(file));
        files.find(|path| self.touches(path)).map(|path| (Clash::File, path))
    }

    /// How it clashes with what a run placed.
    fn undoes(&self, run: &Installed) -> Option<(Clash, String)> {
        if run.placed.titles().any(|title| self.touches_title(title)) {
            return Some((Clash::Title, String::new()));
        }
        for file in run.placed.files() {
            if self.touches(&file.path) {
                return Some((Clash::File, file.path.clone()));
            }
        }
        // Files too many to list lie in the run's folders.
        if run.placed.unlisted() > 0 {
            for folder in run.placed.folders() {
                if self.touches(folder) {
                    return Some((Clash::File, folder.to_string()));
                }
            }
        }
        None
    }
}

impl Opened {
    /// Whom its script at `at` touches, its twin last.
    pub fn script_clash(&self, at: usize, console: &Console<'_>) -> Option<Clashing> {
        let script = self.app.details.scripts.get(at..=at)?;
        let twin = self.twin(console.signed);
        self.among(script, twin.map(|(_, twin)| twin), console).or_else(|| twin.map(passes))
    }

    /// The signed app it passes for, first by name.
    fn twin<'a>(&self, signed: &'a [Release]) -> Option<(Clash, &'a Release)> {
        let (name, ids) = (drawn(&self.app.release.name), &self.app.release.ids);
        let has_id =
            |release: &&Release| release.ids.iter().any(|id| ids.iter().any(|own| plain_id(*own) == plain_id(*id)));
        let copied = signed.iter().find(|release| drawn(&release.name) == name).map(|release| (Clash::Name, release));
        copied.or_else(|| signed.iter().find(has_id).map(|release| (Clash::Title, release)))
    }

    /// Signed apps it touches, then others', but no `twin`.
    fn among(&self, scripts: &[Script], twin: Option<&Release>, console: &Console<'_>) -> Option<Clashing> {
        let own = self.store.origin();
        let named = Named::of(console.fs, &self.app.release, scripts);
        for release in console.signed {
            if twin.is_none_or(|twin| !std::ptr::eq(release, twin))
                && let Some((by, path)) = named.meets(release)
            {
                return Some(Clashing { by, origin: Origin::Table, app: release.name.clone(), path });
            }
        }
        let is_twins = |run: &Installed| twin.is_some_and(|twin| run.is_of(&Origin::Table, &words::named(&twin.name)));
        for run in console.notes.all() {
            if run.origin != own
                && !is_twins(run)
                && let Some((by, path)) = named.undoes(run)
            {
                return Some(Clashing { by, origin: run.origin.clone(), app: run.app.clone(), path });
            }
        }
        None
    }
}

/// The clash with the signed app that one passes for.
fn passes((by, twin): (Clash, &Release)) -> Clashing {
    Clashing { by, origin: Origin::Table, app: twin.name.clone(), path: String::new() }
}
