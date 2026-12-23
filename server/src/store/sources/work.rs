//! Adding and refreshing stores: queued, then run in turn.

use std::io;

use super::fetch::ask_info;
use super::identity::{StoreId, address, own_info, refuse_covered};
use super::list::{self, Listed};
use super::{MOST_STORES, Source, Sources, changed};
use crate::archive::members::Load;
use crate::card::{self, dirs, part_path};
use crate::failure::{Failure, Fault, Result};
use crate::install::link::Address;
use crate::lock::LockExt;
use crate::paths;
use crate::state::{Active, Job, Kind, Reach, Subject};
use crate::store::bounds;
use crate::store::fetch::Web;
use crate::store::unistore::{Apps, index};
use crate::store::words::named;
use crate::time;

/// A store to add or refresh, listed as it waits.
pub(super) struct Ask {
    id: StoreId,
    link: String,
    is_new: bool,
    reach: Reach,
    row: Active,
}

impl Ask {
    /// Whether it is `id`'s and still to run.
    fn waits_for(&self, id: StoreId) -> bool {
        self.id == id && self.is_wanted()
    }

    /// Whether nothing cancelled it.
    fn is_wanted(&self) -> bool {
        !self.row.transfer.is_cancelled()
    }
}

/// What an address is called before its store is read.
fn shown(link: &str) -> String {
    let Ok(address) = Address::parse(link) else { return String::new() };
    let name = address.file_name().map(|name| named(&name));
    name.filter(|name| !name.is_empty()).unwrap_or(address.host)
}

/// Refuses one store more than are kept.
fn refuse_full(count: usize) -> Result<()> {
    if count < MOST_STORES { Ok(()) } else { Err(Failure::StoresFull.into()) }
}

fn listed_already() -> Fault {
    Failure::StoreListed.into()
}

impl Sources {
    /// Queues the store at `text`; `work` fetches it.
    pub fn add(&self, text: &str, reach: Reach) -> Result<StoreId> {
        let link = address(text)?;
        refuse_covered(&link)?;
        let id = StoreId::of(&link);
        let listed = self.list();
        let mut asks = self.asks.locked();
        let waiting = asks.iter().filter(|ask| ask.is_new && ask.is_wanted()).count();
        if listed.iter().any(|source| source.id == id) || asks.iter().any(|ask| ask.waits_for(id)) {
            return Err(listed_already());
        }
        refuse_full(listed.len() + waiting)?;
        let row = self.state.queue(Job::new(Kind::Download, Subject::Title(shown(&link))), reach);
        asks.push_back(Ask { id, link, is_new: true, reach, row });
        Ok(id)
    }

    /// Queues a listed store's check; false when one waits already.
    pub fn refresh(&self, id: StoreId, reach: Reach) -> Result<bool> {
        let listed = self.list();
        let source = listed.iter().find(|source| source.id == id).ok_or_else(changed)?;
        let mut asks = self.asks.locked();
        if asks.iter().any(|ask| ask.waits_for(id)) {
            return Ok(false);
        }
        let row = self.state.queue(Job::new(Kind::Check, Subject::Title(source.title.clone())), reach);
        asks.push_back(Ask { id, link: source.link.clone(), is_new: false, reach, row });
        Ok(true)
    }

    /// Whether `work` has something to do.
    pub fn is_waiting(&self) -> bool {
        !self.asks.locked().is_empty()
    }

    /// Whether a store waits for its fetch, or runs.
    pub fn is_fetching(&self, id: StoreId) -> bool {
        let asks = self.asks.locked();
        let running = self.running.locked();
        let runs = || running.as_ref().is_some_and(|(running, transfer)| *running == id && !transfer.is_cancelled());
        asks.iter().any(|ask| ask.waits_for(id)) || runs()
    }

    /// Runs what waits, in turn, on the caller's thread.
    pub fn work(&self) {
        let _one = self.working.locked();
        self.sweep();
        while let Some(ask) = self.next() {
            self.run(ask);
        }
    }

    /// Takes the next one that waits, from then on running.
    fn next(&self) -> Option<Ask> {
        let mut asks = self.asks.locked();
        let ask = asks.pop_front()?;
        *self.running.locked() = Some((ask.id, ask.row.transfer.clone()));
        Some(ask)
    }

    /// Stops what waits or runs for a store.
    pub(super) fn forget(&self, id: StoreId) {
        self.asks.locked().iter().filter(|ask| ask.id == id).for_each(|ask| ask.row.transfer.cancel());
        if let Some((_, transfer)) = self.running.locked().as_ref().filter(|(running, _)| *running == id) {
            transfer.cancel();
        }
    }

    /// Deletes what power cuts left; listed stores keep theirs.
    fn sweep(&self) {
        let (_held, fs) = (self.card.locked(), self.fs.as_ref());
        // A missing or damaged list cannot tell whose they are.
        let Ok(Listed { sources, is_whole: true }) = list::read(fs, &self.state) else { return };
        if !sources.iter().all(|source| card::put_back(fs, &source.id.file()).is_ok()) {
            return;
        }
        let is_kept = |path: &str| {
            let is_its =
                |source: &Source| [source.id.file(), source.id.index()].iter().any(|own| paths::is_same(own, path));
            sources.iter().any(is_its)
        };
        let mut left = Vec::new();
        let listed = fs.list(dirs::STORES, &mut |entry| {
            left.push(paths::join(dirs::STORES, &entry.name));
            true
        });
        if listed.is_ok() {
            left.iter().filter(|path| !is_kept(path)).for_each(|path| card::discard(fs, path));
        }
    }

    fn run(&self, ask: Ask) {
        let Ask { id, link, is_new, reach, row } = ask;
        let job = row.transfer.job().clone();
        let is_check = !job.kind.can_count_bytes();
        let active = self.state.begin(job, u64::from(is_check), reach);
        active.transfer.set_counts_items(is_check);
        {
            // A removal cancels the one it finds here.
            let mut running = self.running.locked();
            active.transfer.carry_cancel(&row.transfer);
            *running = Some((id, active.transfer.clone()));
        }
        row.hand_over();
        let (system, fs, load) = (self.system.as_ref(), self.fs.as_ref(), Load::of(bounds::FILES, bounds::BYTES));
        let web = Web { system, fs, state: &self.state, transfer: &active.transfer, load: &load };
        let result = match is_new {
            _ if active.transfer.is_cancelled() => Err(Fault::cancelled()),
            true => self.fetch_new(&web, &link, id),
            false => self.fetch_newer(&web, id),
        };
        *self.running.locked() = None;
        let result = match result {
            // A cancel outranks the failure it causes.
            Err(_) if active.transfer.is_cancelled() => Err(Fault::cancelled()),
            result => result,
        };
        if is_check {
            active.transfer.add_done(1);
        }
        active.close(&result);
    }

    /// Fetches a store and lists it.
    fn fetch_new(&self, web: &Web<'_>, link: &str, id: StoreId) -> Result<()> {
        let apps = self.fetch(web, link, id, None)?.ok_or(Failure::InvalidReply)?;
        let landed = self.land_new(web, link, id, &apps);
        if landed.is_err() {
            card::discard(web.fs, &part_path(&id.file()));
        }
        landed
    }

    fn land_new(&self, web: &Web<'_>, link: &str, id: StoreId, apps: &Apps) -> Result<()> {
        let _held = self.card.locked();
        // A removal cancels, then waits for the lock.
        if web.transfer.is_cancelled() {
            return Err(Fault::cancelled());
        }
        let mut sources = self.loaded()?.to_vec();
        if sources.iter().any(|source| source.id == id) {
            return Err(listed_already());
        }
        refuse_full(sources.len())?;
        self.land(id, apps)?;
        sources.push(source(link, id, apps));
        self.keep(sources).inspect_err(|_| self.discard(id))?;
        Ok(())
    }

    /// Refreshes a store, and notes how that went.
    fn fetch_newer(&self, web: &Web<'_>, id: StoreId) -> Result<()> {
        let found = self.load()?.iter().find(|source| source.id == id).cloned();
        let old = found.ok_or_else(Fault::cancelled)?;
        let fetched = self.newer(web, &old);
        let _held = self.card.locked();
        let mut sources = self.loaded()?.to_vec();
        // A removal cancels, then waits for the lock.
        let listed = sources.iter_mut().find(|source| source.id == id).filter(|_| !web.transfer.is_cancelled());
        let Some(listed) = listed else {
            card::discard(web.fs, &part_path(&id.file()));
            return Err(Fault::cancelled());
        };
        let landed = fetched.and_then(|apps| {
            let Some(apps) = apps else { return Ok(()) };
            self.land(id, &apps)?;
            *listed = source(&old.link, id, &apps);
            Ok(())
        });
        listed.checked = time::now();
        listed.fault = landed.clone().err();
        self.log_list(self.keep(sources));
        landed
    }

    /// The store at its address, if its revision differs.
    fn newer(&self, web: &Web<'_>, old: &Source) -> Result<Option<Apps>> {
        // A kept file that cannot be read is fetched again.
        let known = self.catalogue(old.id).is_ok().then_some(old.revision);
        if let (Some(known), Some(link)) = (known, &old.info_link) {
            // Without an answer the store's own file tells.
            match ask_info(web, link) {
                Ok(info) if info.revision == known => return Ok(None),
                _ if web.transfer.is_cancelled() => return Err(Fault::cancelled()),
                _ => {}
            }
        }
        self.fetch(web, &old.link, old.id, known)
    }

    /// Puts a fetched store and its index in place.
    fn land(&self, id: StoreId, apps: &Apps) -> io::Result<()> {
        let (fs, path) = (self.fs.as_ref(), id.file());
        let part = part_path(&path);
        card::replace_with(fs, &part, &path).inspect_err(|_| card::discard(fs, &part))?;
        if let Some(stamp) = index::Stamp::of(fs, &path)? {
            self.keep_index(id, stamp, apps);
        }
        Ok(())
    }
}

/// The list's entry of a store just read.
fn source(link: &str, id: StoreId, apps: &Apps) -> Source {
    let info = apps.info.clone();
    Source {
        id,
        link: link.into(),
        title: info.title,
        author: info.author,
        revision: info.revision,
        info_link: info.info_link.and_then(|info| own_info(link, info)),
        checked: time::now(),
        fault: None,
    }
}
