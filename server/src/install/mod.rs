//! The install queue: packages from the card and from uploads.

use std::io;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::{Duration, Instant};

use crate::card::dirs::QUEUE;
use crate::cia;
use crate::failure::{Failure, Fault, Result};
use crate::files::{self, Replacing};
use crate::lock::{CondvarExt, LockExt};
use crate::paths;
use crate::period::{PARKED_INSTALL_POLL, RECONNECT_PAUSE, REFRESH_LIMIT};
use crate::platform::{Fs, Media, Package, System};
use crate::pump::{self, Reader};
use crate::signature::{Key, RELEASE_KEY, Release};
use crate::state::Note;
use crate::state::{self, Active, Counter, SaveNote, State, Subject, Versions};
use crate::storage::joined::Storages;
use crate::title_id;
use crate::undo::Room;
use crate::{card, card::dirs, undo};

mod crowd;
pub mod errand;
pub(crate) mod http;
pub mod link;
mod old_tickets;
mod park;
mod prefix;
mod run;
mod saves;
mod slot;
mod worker;

use crowd::{Crowd, Warnings};
use errand::Errand;
pub use prefix::Identity;
#[cfg(test)]
pub(crate) use prefix::cia as test_cia;
use prefix::{Check, Prefix, homebrew_target, is_homebrew};
use run::Ended;
use saves::{Left, SaveGuard};
pub use slot::Hold;
use slot::{Queue, Reservation};

fn millis(duration: Duration) -> u32 {
    u32::try_from(duration.as_millis()).unwrap_or(u32::MAX)
}
/// Card packages waiting or running at once.
pub const MOST_CARDS: usize = 128;
/// Where a queued package came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Origin {
    /// On the card; `chosen` is what the console read.
    Card { deletes_source: bool, chosen: Option<Identity> },
    /// A spool file an upload made; it goes whatever happens.
    Spool,
    /// A link, fetched when its turn comes.
    Link,
    /// Another module's work, which finds its own packages.
    Errand,
}
impl Origin {
    fn is_card(self) -> bool {
        matches!(self, Origin::Card { .. })
    }
    /// Whether the file goes after an install that ended `installed`.
    fn removes(self, installed: bool) -> bool {
        match self {
            Origin::Card { deletes_source: remove, .. } => remove && installed,
            Origin::Spool => true,
            Origin::Link | Origin::Errand => false,
        }
    }
}
/// Whether an install's bytes count as traffic of a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Counted {
    Network,
    Local,
}
struct Job {
    path: String,
    name: String,
    origin: Origin,
    active: Active,
    /// What the network sent to vouch for a spool.
    release: Option<Release>,
    crowd: Arc<Crowd>,
    /// What to run instead of installing `path`.
    errand: Option<Box<dyn Errand>>,
}
struct Live {
    name: String,
    total: u64,
    title: u64,
    media: Media,
    active: Active,
    check: Option<Check>,
    seed: Option<cia::SeedWatch>,
    save: SaveGuard,
}
/// A package on the card, read up to its title.
struct Opened {
    reader: Reader,
    prefix: Prefix,
    size: u64,
}
/// What an install put on the console.
pub(crate) struct Installed {
    pub title: u64,
    pub media: Media,
    /// The app replaced itself and is about to start again.
    pub is_restarting: bool,
    /// Why the title list may not show it yet.
    pub stale: Option<Fault>,
    /// DSiWare titles held, when it passed the HOME Menu's room.
    pub dsiware: Option<usize>,
    /// The package asks for a seed to start.
    pub needs_seed: bool,
    /// How a reinstall handled existing save data.
    pub save: SaveNote,
    /// SD backup folder kept when a save could not restore.
    pub save_backup: Option<String>,
}
pub struct Installer {
    /// Itself, for the queue's thread.
    me: Weak<Installer>,
    has_worker: AtomicBool,
    /// Folders were readied and earlier spools dropped.
    is_prepared: Mutex<bool>,
    system: Arc<dyn System>,
    fs: Arc<dyn Fs>,
    state: Arc<State>,
    queue: Mutex<Queue>,
    /// The queue's thread and converted installs wait: wake all.
    wake: Condvar,
    stopped: AtomicBool,
    next: Counter,
    run_prefix: String,
    /// Packages of this app from the network need its signature.
    release_key: Key,
    /// How long a list's refresh is waited for.
    refresh_limit: Duration,
    /// The server's Bonjour name, while it answers to one.
    bonjour: Arc<Mutex<Option<String>>>,
    /// Held while a kept download changes hands.
    downloads: Mutex<()>,
    /// Milliseconds a link first waits before it asks again.
    reconnect_pause: AtomicU32,
}
/// A package ready to enter the install queue.
struct Queued {
    path: String,
    name: String,
    size: u64,
    origin: Origin,
    release: Option<Release>,
    crowd: Arc<Crowd>,
    warnings: Warnings,
}

impl Installer {
    /// Readies the queue; its thread starts once work waits.
    pub fn start(system: Arc<dyn System>, sd: Arc<dyn Fs>, state: Arc<State>) -> io::Result<Arc<Self>> {
        Self::start_trusting(system, sd, state, RELEASE_KEY)
    }
    /// Like `start`, with releases signed by `key`.
    pub fn start_trusting(
        system: Arc<dyn System>,
        sd: Arc<dyn Fs>,
        state: Arc<State>,
        key: Key,
    ) -> io::Result<Arc<Self>> {
        Ok(Self::start_waiting(system, sd, state, key, REFRESH_LIMIT))
    }

    /// Like `start_trusting`, waiting `refresh_limit` for a list to refresh.
    #[optimize(size)]
    fn start_waiting(
        system: Arc<dyn System>,
        sd: Arc<dyn Fs>,
        state: Arc<State>,
        key: Key,
        refresh_limit: Duration,
    ) -> Arc<Self> {
        let fs: Arc<dyn Fs> = Arc::new(Storages::new(sd));
        let mut token = [0u8; 4];
        system.random(&mut token);
        let service = Arc::new_cyclic(|me| Self {
            me: me.clone(),
            has_worker: AtomicBool::new(false),
            is_prepared: Mutex::new(false),
            system,
            fs,
            state,
            queue: Mutex::new(Queue::new()),
            wake: Condvar::new(),
            stopped: AtomicBool::new(false),
            next: Counter::new(1),
            run_prefix: format!("{:08x}", u32::from_ne_bytes(token)),
            release_key: key,
            refresh_limit,
            bonjour: Arc::default(),
            downloads: Mutex::new(()),
            reconnect_pause: AtomicU32::new(millis(RECONNECT_PAUSE)),
        });
        // Folders and earlier spools are handled off-thread.
        service.start_cleanup();
        service
    }

    #[cfg(test)]
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
        self.state.cancel_installs(true);
        self.wake.notify_all();
    }
    /// How long a link first waits before it asks again.
    fn reconnect_pause(&self) -> Duration {
        Duration::from_millis(u64::from(self.reconnect_pause.load(Ordering::Relaxed)))
    }
    #[cfg(test)]
    pub fn set_reconnect_pause(&self, pause: Duration) {
        self.reconnect_pause.store(millis(pause), Ordering::Relaxed);
    }
    /// A resumable upload's spool; the run prefix spares it cleanup.
    fn part_spool(&self, name: &str) -> String {
        paths::join(QUEUE, &card::spare_name(&format!("{}-part-", self.run_prefix), name, ""))
    }
    /// A fresh queue file name for a whole package.
    fn queue_file(&self, name: &str) -> String {
        let seq = self.next.add(1);
        paths::join(QUEUE, &card::spare_name(&format!("{}-{seq}-", self.run_prefix), name, ""))
    }
    fn is_closing(&self) -> bool {
        self.stopped.load(Ordering::Acquire) || self.state.is_closing()
    }
    /// Wakes the queue after a closing that was called off.
    pub fn resume(&self) {
        // Taken, so nobody is between a look and a wait.
        drop(self.queue.locked());
        self.wake.notify_all();
    }
    fn enqueue(&self, item: Queued) -> Result<usize> {
        self.wake_worker()?;
        self.push(&mut self.queue.locked(), item)
    }
    /// Queues a card package unless it waits or runs already.
    fn enqueue_card(&self, item: Queued) -> Result<()> {
        self.wake_worker()?;
        let mut queue = self.queue.locked();
        if let Some(first) = queue.card(&self.state, &item.path) {
            // Nothing would delete the file as this one asks.
            if item.origin.removes(true) && !first.removes(true) {
                return Err(Failure::AlreadyRunning.into());
            }
            drop(queue);
            self.state.log(Note::install_already_queued(&item.name));
            return Ok(());
        }
        if queue.cards() >= MOST_CARDS {
            return Err(Failure::InstallsWaiting.into());
        }
        let source = item.path.clone();
        self.push(&mut queue, item)?;
        drop(queue);
        self.state.log(Note::install_queued(&source));
        Ok(())
    }
    fn push(&self, queue: &mut Queue, item: Queued) -> Result<usize> {
        if self.is_closing() {
            return Err(Fault::closing());
        }
        let active = self.state.begin_queued(&item.name, item.size);
        item.warnings.apply(&active.transfer);
        let job = Job {
            path: item.path,
            name: item.name,
            origin: item.origin,
            active,
            release: item.release,
            crowd: item.crowd,
            errand: None,
        };
        queue.jobs.push_back(job);
        let position = queue.jobs.len();
        self.wake.notify_all();
        Ok(position)
    }
    /// Queues a package on the card the console chose now.
    pub fn install_file(&self, source: &str, name: &str, deletes_source: bool) -> Result<()> {
        self.install_file_admitted(source, name, Crowd::silent(), |prefix| {
            Ok(Origin::Card { deletes_source, chosen: Some(prefix.identity()) })
        })
        .map(drop)
    }
    /// Queues one `chosen` earlier; none from a page.
    pub fn install_chosen(
        &self,
        source: &str,
        name: &str,
        deletes_source: bool,
        chosen: Option<Identity>,
    ) -> Result<()> {
        self.install_file_admitted(source, name, Crowd::silent(), |prefix| {
            self.admit(prefix.identity(), chosen)?;
            Ok(Origin::Card { deletes_source, chosen })
        })
        .map(drop)
    }
    /// Whether `package` is this app itself.
    pub fn is_ours(&self, package: Identity) -> bool {
        package.is_ours(self.system.as_ref())
    }
    /// Refuses this app's own `package` unless the console chose it.
    pub(crate) fn admit(&self, package: Identity, chosen: Option<Identity>) -> Result<()> {
        match chosen {
            _ if !self.is_ours(package) => Ok(()),
            Some(chosen) if chosen == package => Ok(()),
            Some(_) => Err(Failure::ReleaseMismatch.into()),
            None => Err(Failure::UnsignedRelease.into()),
        }
    }
    /// Queues this app's release from the card, removed once installed.
    pub fn install_release(&self, source: &str, name: &str, line: &str, signature: &[u8]) -> Result<()> {
        let release = Release::vouched(&self.release_key, line, signature)
            .ok_or_else(|| Fault::from(Failure::ReleaseSignatureWrong))?;
        self.install_file_admitted(source, name, Crowd::silent(), |prefix| {
            if !prefix.is_own(self.system.as_ref()) {
                return Err(Fault::from(Failure::ReleaseMismatch));
            }
            prefix.release = Some(release);
            Ok(Origin::Card { deletes_source: true, chosen: None })
        })
        .map(drop)
    }
    /// Queues a card package once `admit` lets it in.
    #[optimize(size)]
    fn install_file_admitted(
        &self,
        source: &str,
        name: &str,
        crowd: Arc<Crowd>,
        admit: impl FnOnce(&mut Prefix) -> Result<Origin>,
    ) -> Result<Warnings> {
        if self.fs.stat(source)?.is_folder {
            return Err(Fault::from(Failure::InstallNeedsFile));
        }
        let Opened { mut prefix, size, .. } = self.open_package(source, name)?;
        prefix.validate(self.system.as_ref(), self.fs.as_ref(), &self.state, Some(size))?;
        let origin = admit(&mut prefix)?;
        self.state.aim_update(prefix.update_target(self.system.as_ref()));
        let versions = prefix.versions(self.system.as_ref());
        let warnings = Warnings {
            dsiware: self.dsiware_past(prefix.title, versions),
            needs_seed: prefix.package == Package::Cia
                && !title_id::is_dsiware(prefix.title)
                && (prefix.needs_seed() || cia::needs_seed_file(self.fs.as_ref(), source)),
        };
        self.enqueue_card(Queued {
            path: source.into(),
            name: name.into(),
            size,
            origin,
            release: prefix.release.clone(),
            crowd,
            warnings,
        })?;
        Ok(warnings)
    }
    /// The program that placing `source` would end for good.
    pub fn loses_homebrew(&self, source: &str) -> Result<Option<String>> {
        let target = homebrew_target(self.fs.as_ref(), paths::name(source))?;
        let old = card::metadata(self.fs.as_ref(), &target)?.filter(|_| !paths::is_same(&target, source));
        let is_lost = old.is_some_and(|old| {
            let item = undo::Item::stored(undo::Kind::Replaced, &target, old.is_folder, old.size);
            !undo::would_keep(undo::limit_now(&self.state), &[item])
        });
        Ok(is_lost.then_some(target))
    }
    /// Copies a `.3dsx` to where the Homebrew Launcher looks.
    #[optimize(size)]
    pub fn place_homebrew(&self, source: &str) -> Result<String> {
        let name = paths::name(source);
        if !is_homebrew(name) {
            return Err(Fault::from(Failure::UnsupportedPackage));
        }
        let target = homebrew_target(self.fs.as_ref(), name)?;
        if paths::is_same(&target, source) {
            return Err(Fault::from(Failure::AlreadyInPlace));
        }
        let entry = self.fs.stat(source)?;
        if entry.is_folder {
            return Err(Fault::from(Failure::InstallNeedsFile));
        }
        let claim = self.state.claim(&target, None, false).filter(|_| !self.state.holds_same(&target));
        let _claim = claim.ok_or_else(|| Fault::from(Failure::UploadRunning))?;
        let made = card::ensure_dir(self.fs.as_ref(), dirs::HOMEBREW);
        self.state.log_err(made, |cause| Note::create_failed(dirs::HOMEBREW, cause));
        let fs = self.fs.as_ref();
        let job = state::Job::new(state::Kind::Copy, Subject::Path(source.into()));
        let active = self.state.begin(job, entry.size, state::Reach::Anywhere);
        let at = Replacing { fs, card: Some(fs), state: &self.state, transfer: &active.transfer, moved_from: None };
        let copies = self.state.copies_in(fs, dirs::HOMEBREW);
        // An older copy stays until the new one is whole.
        let copied = Room::plan(fs, &self.state, entry.size, 0)
            .and_then(|room| files::copy_over(&at, Some(&room), source, &target, &mut 0))
            .map_err(|error| if active.transfer.is_cancelled() { Fault::cancelled() } else { Fault::from(error) });
        copies.end(copied.is_ok());
        match &copied {
            Ok(()) => self.state.log(Note::homebrew_placed(&target)),
            Err(fault) if fault.is_cancelled() => {
                self.state.log(Note::copy_cancelled(Subject::Path(source.into()), entry.size, 0));
            }
            Err(_) => {}
        }
        active.close(&copied);
        copied.map(|()| target)
    }
    /// Installs `name` from `reader` when the queue frees; records it.
    pub fn install_from(&self, reader: &mut dyn pump::Source, name: &str, size: u64) {
        let started = Instant::now();
        let (mut versions, mut left) = (Versions::default(), Left::default());
        let result = self.install_now(reader, name, size, &mut versions, &mut left);
        let ended = Ended { name, size, versions, took: started.elapsed(), result, left };
        self.record_ended(ended, &Crowd::silent());
    }
    /// Waits as a queued item, then installs holding the slot.
    #[optimize(size)]
    fn install_now(
        &self,
        reader: &mut dyn pump::Source,
        name: &str,
        size: u64,
        versions: &mut Versions,
        kept: &mut Left,
    ) -> Result<Installed> {
        let waiting = self.state.begin_queued(name, size);
        let _slot = loop {
            if let Some(slot) = self.reserve() {
                break slot;
            }
            if self.is_closing() || waiting.transfer.is_cancelled() {
                return Err(Fault::cancelled());
            }
            let queue = self.queue.locked();
            drop(self.wake.wait_timeout_while_locked(queue, PARKED_INSTALL_POLL, |queue| !queue.is_idle()));
        };
        let mut prefix = Prefix::read(reader, name)?;
        prefix.validate(self.system.as_ref(), self.fs.as_ref(), &self.state, Some(size))?;
        *versions = prefix.versions(self.system.as_ref());
        let running = self.state.begin_install(None, name, size, *versions);
        self.mark_transfer(&running.transfer, &prefix, *versions);
        if waiting.transfer.is_cancelled() {
            running.transfer.cancel();
        }
        drop(waiting);
        self.consume(reader, prefix, &running, name, Counted::Local, kept)
    }
    /// What a package on the card would install.
    pub fn inspect(&self, source: &str) -> Result<Identity> {
        Ok(self.open_package(source, paths::name(source))?.prefix.identity())
    }
    /// Opens a package on the card and reads its head.
    fn open_package(&self, path: &str, name: &str) -> Result<Opened> {
        let file = self.fs.open(path)?;
        let size = file.size();
        let mut reader = Reader { file, offset: 0, remaining: size };
        let prefix = Prefix::read(&mut reader, name)?;
        Ok(Opened { reader, prefix, size })
    }
}

#[cfg(all(test, not(target_os = "horizon")))]
mod tests;
