//! Added stores through made-up sites, on a stand-in card.

#![expect(clippy::unwrap_used, reason = "a failure here fails the test")]

use super::*;
use crate::files::tripwire::{Act, Moment, Op};
use crate::host::{HostSystem, Site};
use crate::platform::Space;
use crate::state::{Finished, FinishedJob, JobEnd, Kind, Reach, Subject};
use crate::store::note::{Installed, Origin};
use crate::store::tests::{Rig, once, rig_with, wait};
use crate::store::unistore::tests::{entry, own_lines, store};

mod adding;
mod clashes;
mod cuts;
mod failing;
mod first;
mod installing;
mod reading;
mod standings;
mod starting;

const LINK: &str = "https://store.example.org/skins.unistore";
const INFO: &str = "https://store.example.org/info.json";

/// Added stores over a rig's card and sites.
struct Shop {
    rig: Rig,
    sources: Arc<Sources>,
    /// No title, and no `.3dsx` file.
    here: standing::Here,
}

fn shop(test: &str) -> Shop {
    shop_with(test, None, Box::new(|_| None))
}

fn shop_with(test: &str, space: Option<Space>, at: Moment) -> Shop {
    shop_on(test, HostSystem::default(), space, at)
}

fn shop_on(test: &str, system: HostSystem, space: Option<Space>, at: Moment) -> Shop {
    let rig = rig_with(&format!("sources-{test}"), system, space, at);
    let sources = Sources::new(rig.system.clone(), rig.fs.clone(), rig.state.clone());
    Shop { rig, sources: Arc::new(sources), here: standing::Here::default() }
}

/// A shop with `entries` at `LINK`, revision 5.
fn stocked(test: &str, entries: &[&str]) -> (Shop, StoreId) {
    let shop = shop(test);
    let id = shop.stock(entries);
    (shop, id)
}

impl Shop {
    fn serve(&self, link: &str, text: &str) {
        let site = Site::Body { bytes: text.into(), length: Some(text.len() as u64) };
        self.rig.system.sites.serve(link, site);
    }

    fn stock(&self, entries: &[&str]) -> StoreId {
        self.serve(LINK, &store(5, entries));
        self.added(LINK).unwrap()
    }

    /// Adds the store at `link`, to the end.
    fn added(&self, link: &str) -> Result<StoreId> {
        let id = self.sources.add(link, Reach::Anywhere)?;
        self.sources.work();
        match self.last() {
            (_, Some(fault)) => Err(fault),
            _ => Ok(id),
        }
    }

    fn remove(&self, id: StoreId) -> Result<()> {
        self.sources.remove(id, &self.rig.store)
    }

    /// Checks a store and runs it to its end.
    fn refreshed(&self, id: StoreId) -> Result<()> {
        assert!(self.sources.refresh(id, Reach::Anywhere)?);
        self.sources.work();
        self.last().1.map_or(Ok(()), Err)
    }

    fn last_job(&self) -> FinishedJob {
        let finished = self.rig.state.finished();
        let jobs = finished.into_iter().filter_map(|row| if let Finished::Job(job) = row { Some(job) } else { None });
        jobs.max_by_key(|job| job.seq).unwrap()
    }

    /// What the last job counted, of how much.
    fn counted(&self) -> (u64, u64) {
        let last = self.last_job();
        (last.done, last.total)
    }

    /// The last job's kind and why it failed.
    #[expect(clippy::panic, reason = "test helper fails the test")]
    fn last(&self) -> (Kind, Option<Fault>) {
        let last = self.last_job();
        let fault = match last.end {
            JobEnd::Done => None,
            JobEnd::Cancelled => Some(Fault::cancelled()),
            JobEnd::Failed(fault) => Some(fault),
            end => panic!("{end:?}"),
        };
        (last.job.kind, fault)
    }

    fn asked(&self) -> Vec<String> {
        self.rig.system.sites.asked()
    }

    /// Every run noted, each app's newest first.
    fn noted(&self) -> Vec<Installed> {
        self.rig.store.noted().unwrap().installed
    }

    fn names(&self, id: StoreId) -> Vec<String> {
        let catalogue = self.sources.catalogue(id).unwrap();
        catalogue.releases.releases.iter().map(|release| release.name.clone()).collect()
    }

    /// The names in the stores' folder.
    fn files(&self) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(self.rig.root.join("3ds/kgb/stores")) else { return Vec::new() };
        let mut names: Vec<String> =
            entries.map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    fn read(&self, path: &str) -> Vec<u8> {
        std::fs::read(self.rig.root.join(&path[1..])).unwrap()
    }

    /// The stores another start would find.
    fn restarted(&self) -> Sources {
        Sources::new(self.rig.system.clone(), self.rig.fs.clone(), self.rig.state.clone())
    }
}
