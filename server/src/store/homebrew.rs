//! The Homebrew section: the kept table's apps, narrowed in memory.

#[cfg(test)]
mod tests;

use std::io;
use std::sync::Arc;

use lang::search::{Terms, name_key};

use super::noted::NotedApps;
use super::sources::standing::Owned;
use super::{Counts, Filter, Section, Sort, SortKey, Standing};
use crate::card::read_kept;
use crate::failure::Failure;
use crate::homebrew::standing::Standing as Age;
use crate::homebrew::{MAX_TABLE_BYTES, Release, Releases, is_former, words};
use crate::platform::Fs;
use crate::storage::RELEASES_FILE;
use crate::time;
use crate::titles::found::{Installed, Proof};
use crate::titles::rows::Row;
use crate::titles::table::KeptTable;

/// What a person chose to see of the apps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub filter: Filter,
    /// As the table writes it; none keeps every category.
    pub category: Option<String>,
    pub sort: Sort,
    pub text: String,
}

impl Default for View {
    fn default() -> View {
        let sort = Sort::first(Section::Homebrew, Filter::All);
        View { filter: Filter::All, category: None, sort, text: String::new() }
    }
}

/// Its standing here, and place among those found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Entry {
    standing: Standing,
    found: Option<u16>,
}

/// Why the table on the card gave no app.
pub fn misread(table: &KeptTable, fs: &dyn Fs) -> Option<io::Error> {
    if !table.releases.releases.is_empty() {
        return None;
    }
    match read_kept(fs, RELEASES_FILE, MAX_TABLE_BYTES as u64) {
        // The next check replaces it, as if there were none.
        Ok(bytes) if is_former(&bytes) => None,
        Ok(_) => Some(Failure::InvalidData.invalid()),
        Err(error) => Some(error).filter(|error| error.kind() != io::ErrorKind::NotFound),
    }
}

/// The kept table's apps as they stand on this console.
#[derive(Clone, Debug, Default)]
pub struct Apps {
    releases: Arc<Releases>,
    found: Vec<Installed>,
    /// One per release, in the table's order.
    entries: Vec<Entry>,
    /// Whether no title was listed to tell them by.
    is_unmarked: bool,
}

impl PartialEq for Apps {
    /// Alike only over one reading of the table.
    fn eq(&self, other: &Apps) -> bool {
        Arc::ptr_eq(&self.releases, &other.releases)
            && self.is_unmarked == other.is_unmarked
            && self.entries == other.entries
            && self.found == other.found
    }
}

impl Eq for Apps {}

/// One app of the table.
#[derive(Clone, Copy, Debug)]
pub struct App<'a> {
    /// Its row in the table.
    pub place: u16,
    pub release: &'a Release,
    pub standing: Standing,
    /// What shows it is here; none when nothing does.
    pub found: Option<&'a Installed>,
}

/// The apps a view keeps, in order, and counts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Narrowed {
    /// Places in the table.
    pub shown: Vec<u16>,
    pub counts: Counts,
    /// The apps kept with no category chosen.
    pub every: usize,
    /// Each category of those, A to Z, and its apps.
    pub categories: Vec<(String, usize)>,
}

/// How an app found here stands.
fn standing(found: &Installed) -> Standing {
    match found.standing {
        Age::Outdated => Standing::Update,
        Age::Current | Age::Unknown => Standing::Installed,
    }
}

/// The category of the apps every console needs.
const ESSENTIAL: &str = "essential";

/// Whether `filter` keeps `app`.
fn keeps(filter: Filter, app: &Listed) -> bool {
    let standing = app.standing;
    match filter {
        Filter::All => true,
        Filter::Installed => matches!(standing, Standing::Installed | Standing::Update | Standing::Ahead),
        Filter::Updates => standing == Standing::Update,
        Filter::New => standing == Standing::New,
        Filter::Essentials => app.release.categories.iter().any(|name| name == ESSENTIAL),
        // Filters of the games; apps are not marked.
        Filter::NotInstalled => matches!(standing, Standing::Absent | Standing::New),
        Filter::PlayLater => false,
    }
}

impl Apps {
    /// The apps of `releases` at `now`; `found` are here.
    pub fn new(releases: &Arc<Releases>, now: u64, found: Vec<Installed>) -> Apps {
        let absent = |release: &Release| if release.is_new(now) { Standing::New } else { Standing::Absent };
        let mut entries: Vec<Entry> =
            (releases.releases.iter()).map(|release| Entry { standing: absent(release), found: None }).collect();
        for (at, installed) in (0..).zip(&found).filter(|(_, installed)| !installed.is_shared) {
            if let Some(entry) = entries.get_mut(installed.release) {
                *entry = Entry { standing: standing(installed), found: Some(at) };
            }
        }
        Apps { releases: releases.clone(), found, entries, is_unmarked: false }
    }

    /// The kept `table`, as `rows` and `noted` show its apps.
    pub fn noted(table: &KeptTable, noted: &NotedApps, rows: &[Row]) -> Apps {
        let (found, ahead) = noted.corrected(|is_free| table.installed(rows, is_free), &table.look(rows));
        Apps::new(&table.releases, table.read_at, found).with_ahead(&ahead)
    }

    /// An added store's apps, of which `owned` are here.
    pub fn added(releases: &Arc<Releases>, owned: Vec<Owned>) -> Apps {
        let ahead: Vec<usize> = owned.iter().filter(|app| app.is_ahead).map(|app| app.found.release).collect();
        let found = owned.into_iter().map(|app| app.found).collect();
        Apps::new(releases, 0, found).with_ahead(&ahead)
    }

    /// The apps of `releases` while no title is listed.
    pub fn unmarked(releases: &Arc<Releases>) -> Apps {
        let entry = Entry { standing: Standing::Unknown, found: None };
        let entries = vec![entry; releases.releases.len()];
        Apps { releases: releases.clone(), found: Vec::new(), entries, is_unmarked: true }
    }

    /// Whether no app can tell if it is here.
    pub fn is_unmarked(&self) -> bool {
        self.is_unmarked
    }

    /// The table they were made from.
    pub fn releases(&self) -> &Arc<Releases> {
        &self.releases
    }

    /// Whether they were made from `releases`.
    pub fn is_of(&self, releases: &Arc<Releases>) -> bool {
        Arc::ptr_eq(&self.releases, releases)
    }

    /// Marks `places` that are here as ahead of the table.
    pub(super) fn with_ahead(mut self, places: &[usize]) -> Apps {
        for place in places {
            if let Some(entry) = self.entries.get_mut(*place).filter(|entry| entry.found.is_some()) {
                entry.standing = Standing::Ahead;
            }
        }
        self
    }

    /// The same apps; those `is_partial` tells read as not installed.
    pub fn without(&self, is_partial: impl Fn(&str, &Installed) -> bool) -> Apps {
        let mut apps = self.clone();
        for (release, entry) in self.releases.releases.iter().zip(&mut apps.entries) {
            let found = entry.found.and_then(|at| self.found.get(usize::from(at)));
            if found.is_some_and(|found| is_partial(&release.name, found)) {
                *entry = Entry { standing: Standing::Absent, found: None };
            }
        }
        apps
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// The bytes held beside the table's own rows.
    pub fn bytes(&self) -> usize {
        self.entries.capacity() * size_of::<Entry>() + self.found.capacity() * size_of::<Installed>()
    }

    /// Whether no table is kept.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The app at `place` of the table.
    pub fn app(&self, place: u16) -> Option<App<'_>> {
        let at = usize::from(place);
        let (release, entry) = (self.releases.releases.get(at)?, self.entries.get(at)?);
        let found = entry.found.and_then(|found| self.found.get(usize::from(found)));
        Some(App { place, release, standing: entry.standing, found })
    }

    /// Card paths that the apps here list, but for `name`.
    pub fn paths_beside(&self, name: &str) -> Vec<String> {
        let here = self.releases.releases.iter().zip(&self.entries).filter(|(_, entry)| entry.found.is_some());
        let others = here.filter(|(release, _)| release.name != name);
        others.flat_map(|(release, _)| &release.files).filter_map(|file| words::card_path(file)).collect()
    }

    /// Where all apps but `name` are listed or found.
    pub fn paths_of_others(&self, name: &str) -> Vec<String> {
        let mut paths = Vec::new();
        let others = self.releases.releases.iter().zip(&self.entries).filter(|(release, _)| release.name != name);
        for (release, entry) in others {
            paths.extend(release.files.iter().filter_map(|file| words::card_path(file)));
            let found = entry.found.and_then(|at| self.found.get(usize::from(at)));
            paths.extend(found.iter().flat_map(|found| &found.proofs).filter_map(|proof| match proof {
                Proof::Scanned(path) | Proof::Path(path) => Some(path.clone()),
                Proof::Title(_) | Proof::Running => None,
            }));
        }
        paths
    }

    /// The apps `view` keeps, with every filter's count.
    #[optimize(size)]
    pub fn narrow(&self, view: &View) -> Narrowed {
        let terms = Terms::of(&view.text);
        self.narrow_by(view, |release| terms.matches(&[&release.name, &release.author]))
    }

    /// The same, `is_found` asked once for each app.
    #[optimize(size)]
    fn narrow_by(&self, view: &View, is_found: impl Fn(&Release) -> bool) -> Narrowed {
        let mut kept: Vec<Listed> = self.listed().filter(|app| is_found(app.release)).collect();
        let has_category = |app: &Listed| {
            view.category.as_ref().is_none_or(|wanted| app.release.categories.iter().any(|own| own == wanted))
        };
        let counts = Counts::by(|filter| kept.iter().filter(|app| has_category(app) && keeps(filter, app)).count());
        kept.retain(|app| keeps(view.filter, app));
        let mut counts_by_cat: Vec<(&str, usize)> = Vec::new();
        for app in &kept {
            for name in &app.release.categories {
                match counts_by_cat.binary_search_by_key(&name.as_str(), |(key, _)| *key) {
                    Ok(at) => counts_by_cat[at].1 += 1,
                    Err(at) => counts_by_cat.insert(at, (name.as_str(), 1)),
                }
            }
        }
        let mut categories = Vec::with_capacity(counts_by_cat.len());
        for (name, count) in counts_by_cat {
            categories.push((name.to_string(), count));
        }
        let every = kept.len();
        kept.retain(has_category);
        order(&mut kept, view.sort);
        Narrowed { shown: kept.iter().map(|app| app.place).collect(), counts, every, categories }
    }

    /// Whether an app is in `category`, or none is listed.
    pub fn has_category(&self, category: &str) -> bool {
        let releases = &self.releases.releases;
        releases.is_empty() || releases.iter().any(|app| app.categories.iter().any(|own| own == category))
    }

    fn listed(&self) -> impl Iterator<Item = Listed<'_>> {
        let apps = (0..).zip(self.releases.releases.iter().zip(&self.entries));
        apps.map(|(place, (release, entry))| Listed { place, release, standing: entry.standing })
    }
}

/// An app while its list is made.
struct Listed<'a> {
    place: u16,
    release: &'a Release,
    standing: Standing,
}

/// Sorts by `value`, read once; those without come last.
fn rank(apps: &mut [Listed], is_descending: bool, value: impl Fn(&Release) -> Option<u64>) {
    let key = |value: u64| if is_descending { !value } else { value };
    apps.sort_by_cached_key(|app| value(app.release).map_or((true, 0), |value| (false, key(value))));
}

/// Sorts `apps`; equals stay A to Z whichever way.
fn order(apps: &mut [Listed], Sort { key, is_descending }: Sort) {
    apps.sort_by_cached_key(|app| (name_key(&app.release.name), app.place));
    match key {
        SortKey::Stars => rank(apps, is_descending, |release| release.stars.map(u64::from)),
        SortKey::Newest => rank(apps, is_descending, |release| time::parse_day(&release.released)),
        _ if is_descending => apps.reverse(),
        _ => {}
    }
}
