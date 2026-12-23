//! An install's DSiWare and seed counts, off the screen thread.

use std::cmp::Ordering;
use std::sync::Arc;

use server::cia;
use server::install::{Identity, Installer};
use server::platform::{Fs, Media, Title};
use server::title_id::{self, Kind};
use server::titles::dsiware;
use server::version::Version;
use ui::Label;

use crate::app::App;
use crate::language;
use crate::nav::Lane;

/// The most packages read; past it the counts are partial.
const MOST_READ: usize = 64;

/// What an install prompt says about existing save data.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SaveHint {
    #[default]
    None,
    /// Updating an installed SD game keeps its save in place.
    Kept,
    /// Same-version SD reinstall keeps its save.
    ReinstallKept,
    /// Downgrading backs up and restores the save automatically.
    BackedUp,
    /// Reinstalling DSiWare backs up and restores its save.
    ReinstallBackedUp,
}

/// What the reading found.
struct Read {
    /// Each read package's title ID and version.
    packages: Vec<(u64, u16)>,
    /// Packages that need a seed to start.
    seeded: usize,
    /// One of them is this app itself.
    has_own: bool,
    /// Every package of the question was read.
    is_whole: bool,
}

/// The counts of an install question; unknown until read.
#[derive(Default)]
pub struct Counting {
    lane: Lane<Read>,
    /// Waits for the title list.
    read: Option<Read>,
    count: Option<dsiware::Count>,
    older: Option<String>,
    save: SaveHint,
    seeded: usize,
    has_own: bool,
}

/// A package older than its installed title, as a line.
fn older_line(titles: &[Title], packages: &[(u64, u16)]) -> Option<String> {
    packages.iter().find_map(|&(id, version)| {
        let installed = titles.iter().find(|title| title.id == id)?;
        let [current, older] = [installed.version, version].map(|value| Version::of_title(value).to_string());
        (installed.version > version).then(|| language::fill(Label::PromptOlder, &[&current, &older]))
    })
}

/// Reads the packages; tickets and unreadable files give nothing.
fn read(installer: &Installer, fs: &dyn Fs, paths: &[String], is_whole: bool) -> Read {
    let identities = paths.iter().filter_map(|path| Some((path, installer.inspect(path).ok()?)));
    // A ticket has no version.
    let packages: Vec<(&String, Identity)> = identities.filter(|(_, identity)| identity.version.is_some()).collect();
    let needs_seed = |path: &str, title| !title_id::is_dsiware(title) && cia::needs_seed_file(fs, path);
    Read {
        packages: packages.iter().filter_map(|(_, identity)| Some((identity.title, identity.version?))).collect(),
        seeded: packages.iter().filter(|(path, identity)| needs_seed(path, identity.title)).count(),
        has_own: packages.iter().any(|(_, identity)| installer.is_ours(*identity)),
        is_whole,
    }
}

/// What `packages` will do to already-installed games' save data.
fn save_hint(titles: &[Title], packages: &[(u64, u16)], own: Option<u64>) -> SaveHint {
    let (mut reinstall_backup, mut older_backup, mut reinstall_kept, mut update_kept) = (false, false, false, false);
    for &(id, incoming) in packages {
        if own == Some(id) {
            continue;
        }
        let media = title_id::media_for(id);
        let Some(installed) = titles.iter().find(|title| title.id == id && title.media == Some(media)) else {
            continue;
        };
        match Kind::of(id) {
            Kind::DsiWare => {
                if incoming < installed.version {
                    older_backup = true;
                } else {
                    reinstall_backup = true;
                }
            }
            Kind::Game if installed.media == Some(Media::Sd) => match incoming.cmp(&installed.version) {
                Ordering::Less => older_backup = true,
                Ordering::Equal => reinstall_kept = true,
                Ordering::Greater => update_kept = true,
            },
            _ => {}
        }
    }
    if reinstall_backup {
        SaveHint::ReinstallBackedUp
    } else if older_backup {
        SaveHint::BackedUp
    } else if reinstall_kept {
        SaveHint::ReinstallKept
    } else if update_kept {
        SaveHint::Kept
    } else {
        SaveHint::None
    }
}

impl Counting {
    /// Starts reading the titles of `paths`.
    pub fn start(app: &App, paths: &[String]) -> Counting {
        let counting = Counting::default();
        let wanted: Vec<String> = paths.iter().take(MOST_READ).cloned().collect();
        let is_whole = wanted.len() == paths.len();
        let (open, fs): (_, Arc<dyn Fs>) = (app.installer_opener(), app.storages.clone());
        counting.lane.start(app, move || match open() {
            Ok(installer) => read(&installer, fs.as_ref(), &wanted, is_whole),
            Err(_) => Read { packages: Vec::new(), seeded: 0, has_own: false, is_whole },
        });
        counting
    }

    /// True while package counts or warnings have not settled.
    pub fn is_pending(&self, app: &App) -> bool {
        !self.lane.is_free() || (self.read.is_some() && app.plat.has_titles())
    }

    /// True while read packages wait on the title list.
    pub fn waits_for_titles(&self) -> bool {
        self.read.is_some()
    }

    /// The DSiWare count, once known.
    pub fn count(&self) -> Option<dsiware::Count> {
        self.count
    }

    /// A package older than the installed one, once known.
    pub fn older(&self) -> Option<&str> {
        self.older.as_deref()
    }

    /// What the install will do to existing save data.
    pub fn save(&self) -> SaveHint {
        self.save
    }

    /// Packages read that need a seed to start.
    pub fn seeded(&self) -> usize {
        self.seeded
    }

    /// Whether a package read is this app itself.
    pub fn has_own(&self) -> bool {
        self.has_own
    }

    /// Bits for warnings shown: seed, DSiWare, downgrade, own.
    pub fn warnings(&self, has_older: bool) -> u8 {
        u8::from(self.seeded > 0)
            | (u8::from(self.count.is_some_and(dsiware::Count::needs_warning)) << 1)
            | (u8::from(has_older || self.older.is_some()) << 2)
            | (u8::from(self.has_own) << 3)
    }

    /// Takes a finished reading; true when a count appeared.
    pub fn refresh(&mut self, app: &App) -> bool {
        let fresh = self.lane.take();
        let before = (self.seeded, self.has_own);
        if let Some(read) = &fresh {
            (self.seeded, self.has_own) = (read.seeded, read.has_own);
        }
        let is_told = before != (self.seeded, self.has_own);
        self.read = fresh.or(self.read.take());
        let Some(read) = &self.read else { return is_told };
        let own = app.plat.own_title().map(|(id, _)| id);
        let ids: Vec<u64> = read.packages.iter().map(|(id, _)| *id).collect();
        // Busy or unlisted titles wait for the next frame.
        let Some((count, older, save)) = app.plat.with_titles_now(|titles| {
            (
                dsiware::settled(titles, &ids, read.is_whole),
                older_line(titles, &read.packages),
                save_hint(titles, &read.packages, own),
            )
        }) else {
            return is_told;
        };
        self.read = None;
        let count_changed = std::mem::replace(&mut self.count, count) != count;
        let older_changed = std::mem::replace(&mut self.older, older) != self.older;
        let save_changed = std::mem::replace(&mut self.save, save) != save;
        count_changed || older_changed || save_changed || is_told
    }
}

#[cfg(test)]
pub mod tests;
