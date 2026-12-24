//! Adding and refreshing stores: queued, then run in turn.

use std::io;

use super::fetch::ask_info;
use super::identity::{StoreId, address, own_info, refuse_covered, shown};
use super::list::{self, Listed};
use super::{Source, Sources, changed};
use crate::archive::members::Load;
use crate::card::{self, dirs, part_path};
use crate::config::Check;
use crate::failure::{Failure, Fault, Result};
use crate::homebrew::schedule::{Moment, is_due};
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
    /// Of the check at start, which nobody waits for.
    is_at_start: bool,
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

/// Queues a person's ask before those of the start.
fn put_first(asks: &mut Vec<Ask>, ask: Ask) {
    let at = asks.iter().position(|waiting| waiting.is_at_start);
    asks.insert(at.unwrap_or(asks.len()), ask);
}

/// What a store is called before its file is read.
fn called(link: &str) -> String {
    let Ok(address) = Address::parse(link) else { return String::new() };
    let name = address.file_name().map(|name| named(&name));
    name.filter(|name| !name.is_empty()).unwrap_or(address.host)
}

/// `text` as the address of a store that may join.
fn joinable(text: &str) -> Result<String> {
    let link = address(text)?;
    refuse_covered(&link)?;
    Ok(link)
}

impl Sources {
    /// Lists the store at `text`; `work` fetches it.
    pub fn add(&self, text: &str, reach: Reach) -> Result<StoreId> {
        let link = joinable(text)?;
        let mut asks = self.asks.locked();
        let source = self.joining(&asks, link)?;
        let id = source.id;
        if !self.list().iter().any(|listed| listed.id == id) {
            self.show(id, Some(source.clone()));
        }
        put_first(&mut asks, self.ask(&source, reach));
        Ok(id)
    }

    /// The address `text` gives, or why `add` would refuse it.
    pub fn check(&self, text: &str) -> Result<String> {
        let link = joinable(text)?;
        self.joining(&self.asks.locked(), link).map(|source| source.link)
    }

    /// The entry for the store at `link`, unless listed.
    fn joining(&self, asks: &[Ask], link: String) -> Result<Source> {
        let id = StoreId::of(&link);
        match self.list().iter().find(|source| source.id == id) {
            // One that failed is tried again.
            Some(listed) if listed.is_new && !self.is_asked(asks, id) => Ok(listed.clone()),
            Some(_) => Err(Failure::StoreListed.into()),
            None if self.has_room() => Ok(source(link, id, Info::default())),
            None => Err(Failure::StoresFull.into()),
        }
    }

    /// Queues a listed store's fetch, unless one is under way.
    pub fn refresh(&self, id: StoreId, reach: Reach) -> Result<bool> {
        let mut asks = self.asks.locked();
        let listed = self.list();
        let source = listed.iter().find(|source| source.id == id).ok_or_else(changed)?;
        if self.is_asked(&asks, id) {
            return Ok(false);
        }
        put_first(&mut asks, self.ask(source, reach));
        Ok(true)
    }

    /// Queues every store's check, once the Homebrew list's is due.
    pub fn check_at_start(&self, moment: &Moment) -> bool {
        let is_on = self.state.settings().is_checked_at_start(Check::List);
        let mut asks = self.asks.locked();
        let mut list = self.list.locked();
        // Before the card is read, there is nothing to ask.
        if !is_on || !list.is_read || !is_due(&Moment { has_run: list.has_checked, ..*moment }) {
            return false;
        }
        list.has_checked = true;
        let listed = list.sources.clone();
        drop(list);
        let count = asks.len();
        for source in listed.iter() {
            if !self.is_asked(&asks, source.id) {
                asks.push(Ask { is_at_start: true, ..self.ask(source, Reach::Anywhere) });
            }
        }
        asks.len() > count
    }

    /// Lists a store's fetch among the jobs.
    fn ask(&self, source: &Source, reach: Reach) -> Ask {
        let (kind, name) = if source.is_new {
            (Kind::Download, shown(&source.link))
        } else {
            (Kind::Check, super::called(&self.list(), source, self.state.settings().language))
        };
        let row = self.state.queue(Job::new(kind, Subject::Title(name)), reach);
        Ask { id: source.id, is_new: source.is_new, is_at_start: false, reach, row }
    }

    /// Whether a fetch of `id` waits in `asks`, or runs.
    fn is_asked(&self, asks: &[Ask], id: StoreId) -> bool {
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
        self.save();
    }

    /// Takes the next one that waits, from then on running.
    fn next(&self) -> Option<Ask> {
        let mut asks = self.asks.locked();
        let waiting = asks.first()?;
        *self.running.locked() = Some((waiting.id, waiting.row.transfer.clone()));
        Some(asks.remove(0))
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

    #[optimize(size)]
    fn run(&self, ask: Ask) {
        let Ask { id, is_new, reach, row, .. } = ask;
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
        let (system, load) = (self.system.as_ref(), Load::of(bounds::FILES, bounds::BYTES));
        let web = Web { system, fs: &self.fs, state: &self.state, transfer: &active.transfer, load: &load };
        // Those queued while closing come after its cancel.
        let is_over = active.transfer.is_cancelled() || self.state.is_closing();
        let result = if is_over { Err(Fault::cancelled()) } else { self.renew(&web, id, is_new) };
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
    #[optimize(size)]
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
            card::discard(web.fs.as_ref(), &part_path(&id.file()));
            return Err(Fault::cancelled());
        }
        let now = match apps {
            Some(apps) => {
                self.land(id, &apps)?;
                source(old.link, id, apps.info)
            }
            None => Source { checked: time::now(), fault: None, ..old },
        };
        if is_new {
            return Ok(self.keep(id, Some(now)).inspect_err(|_| self.discard(id))?);
        }
        self.show(id, Some(now));
        Ok(())
    }

    /// Notes why a fetch failed; cancelled first ones leave nothing.
    fn note(&self, id: StoreId, is_new: bool, fault: &Fault) {
        let _held = self.card.locked();
        let listed = self.list();
        let Some(old) = listed.iter().find(|source| source.id == id && source.is_new == is_new) else { return };
        if !fault.is_cancelled() {
            self.show(id, Some(Source { fault: Some(fault.clone()), ..old.clone() }));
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
