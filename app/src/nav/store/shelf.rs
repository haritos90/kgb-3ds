//! An added store's apps, read off the screen thread.

use std::sync::Arc;

use server::homebrew::Releases;
use server::platform::Fs;
use server::state::{Kind, State};
use server::store::homebrew::Apps;
use server::store::note::Noted;
use server::store::sources::Source;
use server::store::sources::Sources;
use server::store::sources::identity::StoreId;
use server::store::sources::standing::{Clash, Console, Here, claimed, owned};
use server::store::unistore::Catalogue;
#[cfg(test)]
use server::{homebrew::Release, store::unistore::Mark};

/// An added store's apps, as they stand on this console.
#[derive(Debug, PartialEq, Eq)]
pub struct Shelf {
    pub id: StoreId,
    pub catalogue: Arc<Catalogue>,
    pub apps: Arc<Apps>,
    /// The signed table, which some of its apps copy.
    pub signed: Arc<Releases>,
    /// Rows that Homebrew has too, and their places there.
    twins: Vec<(u16, u16)>,
}

/// What a shelf is read from; a change reads again.
#[derive(Clone)]
pub struct Basis {
    pub id: StoreId,
    /// The store's file, by its last good look.
    file: (i64, u64),
    signed: Arc<Releases>,
    /// None while no title is listed.
    here: Option<Arc<Here>>,
    /// Moves with what the note tells.
    noted: u32,
}

impl PartialEq for Basis {
    fn eq(&self, other: &Basis) -> bool {
        self.is_file_of(other)
            && self.noted == other.noted
            && Arc::ptr_eq(&self.signed, &other.signed)
            && self.here.as_ref().map(Arc::as_ptr) == other.here.as_ref().map(Arc::as_ptr)
    }
}

impl Basis {
    pub fn new(source: &Source, signed: Arc<Releases>, here: Option<Arc<Here>>, noted: u32) -> Basis {
        Basis { id: source.id, file: (source.revision, source.checked), signed, here, noted }
    }

    /// Whether both read one state of one store's file.
    pub fn is_file_of(&self, other: &Basis) -> bool {
        (self.id, self.file) == (other.id, other.file)
    }

    /// The apps of `catalogue` beside the card; for a worker.
    #[optimize(size)]
    pub fn shelf(&self, stores: &Sources, catalogue: Arc<Catalogue>, (fs, state): (&dyn Fs, &State)) -> Shelf {
        let releases = &catalogue.releases;
        let claims = claimed(&self.signed.releases, &releases.releases).into_iter();
        // Sharing a file makes no two apps the same.
        let is_twin = |by: Clash| matches!(by, Clash::Name | Clash::Title);
        let twins = (0..).zip(claims).filter_map(|(row, claim)| {
            let claim = claim.filter(|claim| is_twin(claim.by))?;
            Some((row, u16::try_from(claim.signed).ok()?))
        });
        let twins = twins.collect();
        let apps = match &self.here {
            None => Apps::unmarked(releases),
            Some(here) => {
                let console = Console { fs, here, notes: &Noted::seen(fs), signed: &self.signed.releases };
                let job = state.unlisted(Kind::TitleScan.into());
                Apps::added(releases, owned(stores, self.id, &catalogue, &console, &job))
            }
        };
        Shelf { id: self.id, apps: Arc::new(apps), signed: self.signed.clone(), catalogue, twins }
    }
}

impl Shelf {
    /// The Homebrew app that the one in `row` stands beside.
    pub fn twin(&self, row: u16) -> Option<&str> {
        let at = self.twins.binary_search_by_key(&row, |(own, _)| *own).ok()?;
        self.signed.releases.get(usize::from(self.twins[at].1)).map(|release| release.name.as_str())
    }

    /// Whether the app in `row` offers a download.
    pub fn has_scripts(&self, row: u16) -> bool {
        self.catalogue.marks.get(usize::from(row)).is_some_and(|mark| mark.scripts > 0)
    }

    /// The bytes held beside the signed table.
    #[cfg(test)]
    pub fn bytes(&self) -> usize {
        let items = |items: &Vec<String>| {
            items.capacity() * size_of::<String>() + items.iter().map(String::capacity).sum::<usize>()
        };
        let row = |own: &Release| {
            let words = [&own.name, &own.version, &own.released, &own.author, &own.licence, &own.description, &own.app];
            words.iter().map(|word| word.capacity()).sum::<usize>()
                + own.ids.capacity() * size_of::<u64>()
                + items(&own.files)
                + items(&own.categories)
        };
        let Catalogue { releases, marks, .. } = self.catalogue.as_ref();
        let rows: usize = releases.releases.iter().map(row).sum();
        let marks =
            marks.capacity() * size_of::<Mark>() + marks.iter().map(|mark| items(&mark.consoles)).sum::<usize>();
        let rows = rows + releases.releases.capacity() * size_of::<Release>();
        rows + marks + self.apps.bytes() + self.twins.capacity() * size_of::<(u16, u16)>()
    }
}
