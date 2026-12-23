//! Adding and refreshing stores: queued, then run in turn.

use std::collections::VecDeque;
use std::io;

use super::fetch::ask_info;
use super::identity::{StoreId, address, own_info, refuse_covered, shown};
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
use crate::store::unistore::{Apps, Info, index};
use crate::store::words::named;
use crate::time;

/// A store to add or refresh, listed as it waits.
pub(super) struct Ask {
    id: StoreId,
    /// For a store never fetched yet.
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

/// What a store is called before its file is read.
fn called(link: &str) -> String {
    let Ok(address) = Address::parse(link) else { return String::new() };
    let name = address.file_name().map(|name| named(&name));
    name.filter(|name| !name.is_empty()).unwrap_or(address.host)
}

impl Sources {
    /// Lists the store at `text`; `work` fetches it.
    pub fn add(&self, text: &str, reach: Reach) -> Result<StoreId> {
        let link = address(text)?;
        refuse_covered(&link)?;
        let id = StoreId::of(&link);
        let mut asks = self.asks.locked();
        let listed = self.list();
        let source = match listed.iter().find(|source| source.id == id) {
            // One that failed is tried again.
            Some(source) if source.is_new && !self.is_asked(&asks, id) => source.clone(),
            Some(_) => return Err(Failure::StoreListed.into()),
            None if listed.len() < MOST_STORES => {
                let source = source(link, id, Info::default());
                self.show(id, Some(source.clone()));
                source
            }
            None => return Err(Failure::StoresFull.into()),
        };
        asks.push_back(self.ask(&source, reach));
        Ok(id)
    }

    /// Queues a listed store's fetch, unless one is under way.
    pub fn refresh(&self, id: StoreId, reach: Reach) -> Result<bool> {
        let mut asks = self.asks.locked();
        let listed = self.list();
        let source = listed.iter().find(|source| source.id == id).ok_or_else(changed)?;
        if self.is_asked(&asks, id) {
            return Ok(false);
        }
        asks.push_back(self.ask(source, reach));
        Ok(true)
    }

    /// Lists a store's fetch among the jobs.
    fn ask(&self, source: &Source, reach: Reach) -> Ask {
        let (kind, name) =
            if source.is_new { (Kind::Download, shown(&source.link)) } else { (Kind::Check, source.title.clone()) };
        let row = self.state.queue(Job::new(kind, Subject::Title(name)), reach);
        Ask { id: source.id, is_new: source.is_new, reach, row }
    }

    /// Whether a fetch of `id` waits in `asks`, or runs.
    fn is_asked(&self, asks: &VecDeque<Ask>, id: StoreId) -> bool {
        let running = self.running.locked();
        let runs = || running.as_ref().is_some_and(|(running, transfer)| *running == id && !transfer.is_cancelled());
        asks.iter().any(|ask| ask.waits_for(id)) || runs()
    }

    /// Whether `work` has something to do.
    pub fn is_waiting(&self) -> bool {
        !self.asks.locked().is_empty()
    }

    /// Whether a store waits for its fetch, or runs.
    pub fn is_fetching(&self, id: StoreId) -> bool {
        self.is_asked(&self.asks.locked(), id)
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
        let Ask { id, is_new, reach, row } = ask;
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
        let result =
            if active.transfer.is_cancelled() { Err(Fault::cancelled()) } else { self.renew(&web, id, is_new) };
        let result = match result {
            // A cancel outranks the failure it causes.
            Err(_) if active.transfer.is_cancelled() => Err(Fault::cancelled()),
            result => result,
        };
        if let Err(fault) = &result {
            self.note(id, is_new, fault);
        }
        *self.running.locked() = None;
        if is_check {
            active.transfer.add_done(1);
        }
        active.close(&result);
    }

    /// Fetches a listed store, and lists what came.
    fn renew(&self, web: &Web<'_>, id: StoreId, is_new: bool) -> Result<()> {
        let listed = self.load()?.iter().find(|source| source.id == id).cloned();
        let old = match listed {
            // The card held it before anyone read it.
            Some(old) if is_new && !old.is_new => return Err(Failure::StoreListed.into()),
            Some(old) => old,
            None if is_new => return Err(Failure::StoresFull.into()),
            None => return Err(Fault::cancelled()),
        };
        let apps = self.newer(web, &old)?;
        let _held = self.card.locked();
        // A removal cancels, then waits for the lock.
        if web.transfer.is_cancelled() {
            card::discard(web.fs, &part_path(&id.file()));
            return Err(Fault::cancelled());
        }
        let now = match apps {
            Some(apps) => {
                self.land(id, &apps)?;
                source(old.link, id, apps.info)
            }
            None => Source { checked: time::now(), fault: None, ..old },
        };
        let kept = self.keep(id, Some(now));
        if is_new {
            return Ok(kept.inspect_err(|_| self.discard(id))?);
        }
        self.log_list(kept);
        Ok(())
    }

    /// Notes why a fetch failed; cancelled first ones leave nothing.
    fn note(&self, id: StoreId, is_new: bool, fault: &Fault) {
        let _held = self.card.locked();
        let listed = self.list();
        let Some(old) = listed.iter().find(|source| source.id == id && source.is_new == is_new) else { return };
        if !fault.is_cancelled() {
            let now = Source { checked: time::now(), fault: Some(fault.clone()), ..old.clone() };
            if is_new { self.show(id, Some(now)) } else { self.log_list(self.keep(id, Some(now))) }
        } else if is_new && old.fault.is_none() {
            let asks = self.asks.locked();
            // Added again meanwhile, it stays.
            if !asks.iter().any(|ask| ask.waits_for(id)) {
                self.show(id, None);
            }
        }
    }

    /// The store at its address, if its revision differs.
    fn newer(&self, web: &Web<'_>, old: &Source) -> Result<Option<Apps>> {
        // A kept file that cannot be read is fetched again.
        let known = (!old.is_new && self.catalogue(old.id).is_ok()).then_some(old.revision);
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

/// The entry of a store; without a title, never fetched.
fn source(link: String, id: StoreId, info: Info) -> Source {
    let is_new = info.title.is_empty();
    Source {
        id,
        is_new,
        title: if is_new { called(&link) } else { info.title },
        author: info.author,
        revision: info.revision,
        info_link: info.info_link.and_then(|info| own_info(&link, info)),
        checked: if is_new { 0 } else { time::now() },
        fault: None,
        link,
    }
}
