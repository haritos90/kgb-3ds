//! Whose file stands at a path.

use super::{Came, File, Installed, Noted, Origin, Placed, Stamp, Whose};
use crate::paths;
use crate::platform::{Entry, Fs};
use crate::store::bounds;

/// An app that another store's note tells of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Holder {
    pub origin: Origin,
    /// Its name in that store.
    pub app: String,
}

impl Holder {
    fn of(run: &Installed) -> Holder {
        Holder { origin: run.origin.clone(), app: run.app.clone() }
    }
}

/// Whether `is_so` holds for all files in `folder` but junk.
#[optimize(size)]
pub fn every_file(fs: &dyn Fs, folder: &str, is_so: impl Fn(&str) -> bool) -> bool {
    // One run places no more.
    let (mut below, mut left) = (vec![folder.to_string()], bounds::FILES);
    while let Some(folder) = below.pop() {
        let mut are_all = true;
        let listed = fs.list(&folder, &mut |entry| {
            let path = paths::join(&folder, &entry.name);
            left = left.saturating_sub(1);
            if entry.is_folder {
                below.push(path);
            } else {
                are_all = paths::is_junk(&path) || is_so(&path);
            }
            are_all &= left > 0;
            are_all
        });
        // What cannot be read may be anyone's.
        if listed.is_err() || !are_all {
            return false;
        }
    }
    true
}

/// What earlier runs placed, as one app sees it.
pub struct Owned<'a> {
    noted: &'a Noted,
    origin: &'a Origin,
    app: &'a str,
}

impl<'a> Owned<'a> {
    /// As the runs `noted` tell it of `origin`'s app `app`.
    pub fn new(noted: &'a Noted, origin: &'a Origin, app: &'a str) -> Owned<'a> {
        Owned { noted, origin, app }
    }

    /// The runs of the app itself.
    fn own(&self) -> impl Iterator<Item = &'a Installed> {
        self.noted.all().filter(|run| run.is_of(self.origin, self.app))
    }

    /// The runs of the other stores' apps.
    fn others(&self) -> impl Iterator<Item = &'a Installed> {
        self.noted.all().filter(|run| run.origin != *self.origin)
    }

    /// Whether the app or this run's `placed` owns the file.
    pub fn holds(&self, fs: &dyn Fs, path: &str, placed: &Placed) -> bool {
        // This run may have moved it there.
        let before = placed.came_from(path);
        let current = placed.file(path);
        let has_any = current.is_some() || self.own().any(|run| run.placed.file(&before).is_some());
        if !has_any {
            return false;
        }
        let Ok(found) = fs.stat(path) else { return false };
        current.is_some_and(|file| file.is_own(&found))
            || self.own().any(|run| run.placed.file(&before).is_some_and(|file| file.is_own(&found)))
    }

    /// Whether an earlier run of the app installed `title`.
    pub fn has_title(&self, title: u64) -> bool {
        self.own().any(|run| run.placed.has_title(title))
    }

    /// Whether such a run installed `title`, which reads as `now`.
    pub fn installed(&self, title: u64, now: Stamp) -> bool {
        self.own().any(|run| run.mark(title).is_some_and(|mark| mark.is_of(now)))
    }

    /// Notes in `run` how its script's older titles `read` now.
    pub fn leave_titles(&self, run: &mut Installed, read: impl Fn(u64) -> Stamp) {
        for old in self.own().filter(|old| !old.is_unfinished && old.script == run.script) {
            let is_alike = (&old.version, &old.released) == (&run.version, &run.released);
            for id in old.placed.titles() {
                let now = read(id);
                // That release's own copy stays its own.
                let mark = old.mark(id);
                let is_own = is_alike && mark.is_some_and(|mark| mark.whose(now) == Whose::Own);
                if !is_own && now != Stamp::default() {
                    let is_apps = mark.is_some_and(|mark| mark.is_of(now));
                    let came = if is_apps { Came::Stayed } else { Came::Found };
                    run.placed.join_title(id, Stamp { came, ..now });
                }
            }
        }
    }

    /// Files the app's runs placed.
    pub fn files(&self) -> impl Iterator<Item = &'a File> {
        self.own().flat_map(|run| run.placed.files())
    }

    /// Whether its store's apps account for `found` at `path`.
    pub fn knows(&self, path: &str, found: &Entry) -> bool {
        let placed = |run: &Installed| run.placed.file(path).is_some_and(|file| file.is_own(found));
        // A signed app is believed about files not listed.
        let may_be = |run: &Installed| self.origin.is_signed() && run.placed.counts(path);
        // What changed since of its own goes to undo unasked.
        self.own().any(|run| run.placed.lists(path) || may_be(run))
            || self.noted.all().any(|run| run.origin == *self.origin && placed(run))
    }

    /// The other store's app whose file stands at `path`.
    #[optimize(size)]
    pub fn holder(&self, fs: &dyn Fs, path: &str, placed: &Placed) -> Option<Holder> {
        if placed.lists(path) {
            return None;
        }
        let before = placed.came_from(path);
        let is_theirs = |file: &File| fs.stat(path).is_ok_and(|found| file.is_own(&found));
        let mut listed = self.others().filter(|run| run.placed.file(&before).is_some_and(is_theirs));
        // A folder with files only counted may hold others too.
        let is_listed = || self.own().any(|run| run.placed.lists(&before));
        let counted = || self.others().find(|run| run.placed.counts(&before)).filter(|_| !is_listed());
        listed.next().or_else(counted).map(Holder::of)
    }

    /// The other store's app that installed `title`.
    pub fn title_holder(&self, title: u64) -> Option<Holder> {
        self.others().find(|run| run.placed.has_title(title)).map(Holder::of)
    }
}
