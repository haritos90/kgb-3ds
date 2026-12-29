//! Work the Files tab starts: installs, file jobs, extracting, converting.

use std::sync::{Arc, Mutex, OnceLock};
use std::{io, mem};

use server::archive;
use server::card;
use server::cci::{self, Output};
use server::ds;
use server::failure::{Failure, Fault};
use server::files::{self as jobs, Job};
use server::install::{Identity, MOST_CARDS};
use server::lock::LockExt;
use server::paths;
use server::platform::{Fs, Worker};
use server::state::Note;
use server::state::{self, Active, Reach, State, Subject, Transfer};
use server::storage::{self, OnClash, Pace, Storage, Unpack};
use server::toast::Toast;
use server::undo;

use super::clash::Clash;
use super::manager::Measured;
use super::prompts::Blocked;
use super::{Ask, kinds};
use crate::app::App;
use crate::nav::Refusals;

/// Logs why `name` cannot use the installer; `why` says so.
fn refuse_install(state: &State, refusals: &Refusals, name: &str, fault: Fault, why: fn(Failure) -> Blocked) {
    refusals.block(name, why(fault.failure));
    state.log(Note::install_refused(name, fault));
}

/// Runs `run` off the screen thread, else logs `job`.
fn background(app: &App, worker: Worker, job: &state::Job, run: Box<dyn FnOnce() + Send>) -> bool {
    let started = app.plat.spawn(worker, run);
    if let Err(error) = &started {
        app.state.log(Note::job_not_started(job, error));
    }
    started.is_ok()
}

/// Runs a pressed job on a worker; says why not.
pub(super) fn begin(app: &App, worker: Worker, job: &state::Job, run: Box<dyn FnOnce() + Send>) -> bool {
    let started = background(app, worker, job, run);
    if !started {
        app.refusals.because(Toast::NotStarted, Failure::NoThread);
    }
    started
}

/// A package to install.
pub struct Package {
    pub path: String,
    pub deletes_source: bool,
    pub chosen: Chosen,
}

impl Package {
    /// Its row until the installer lists it.
    pub fn job(&self) -> state::Job {
        state::Job::new(state::Kind::Install, Subject::Name(paths::name(&self.path).into()))
    }
}

/// Packages in order, each with its row.
pub type Line = Vec<(Active, Package)>;

/// Who chose a package to install.
pub enum Chosen {
    /// A page, which never vouches for this app's own.
    ByPage,
    /// The console, just now.
    Now,
    /// The console, before a wait; what it was then.
    Before(Arc<OnceLock<Identity>>),
}

impl Chosen {
    /// Reads `paths` off the screen thread, before their installs wait.
    pub fn before(app: &App, paths: &[String]) -> Option<Vec<Chosen>> {
        let read: Vec<Arc<OnceLock<Identity>>> = paths.iter().map(|_| Arc::default()).collect();
        let (open, seen, sources) = (app.installer_opener(), read.clone(), paths.to_vec());
        let run = Box::new(move || {
            let Ok(installer) = open() else { return };
            for (seen, source) in seen.iter().zip(&sources) {
                if let Ok(package) = installer.inspect(source) {
                    seen.set(package).ok();
                }
            }
        });
        begin(app, Worker::Lane, &queuing(paths), run).then(|| read.into_iter().map(Chosen::Before).collect())
    }
}

/// The job that puts `paths` into the install queue.
fn queuing(paths: &[String]) -> state::Job {
    state::Job::new(state::Kind::Queued, Subject::Name(kinds::name_or_count(paths)))
}

/// Takes off `paths` what the queue has no room for.
pub fn refuse_beyond_queue(app: &App, paths: &mut Vec<String>) {
    let is_held = |row: &Transfer| row.is_queued() && !row.is_cancelled() && row.job().kind == state::Kind::Install;
    let held = app.state.with_transfers(|rows| rows.iter().filter(|row| is_held(row)).count());
    let room = app.running_installer().map_or(MOST_CARDS, |installer| installer.card_room()).saturating_sub(held);
    let left = paths.split_off(room.min(paths.len()));
    if !left.is_empty() {
        let fault = Failure::InstallsWaiting.into();
        refuse_install(&app.state, &app.refusals, &kinds::name_or_count(&left), fault, Blocked::Install);
    }
}

/// Says once that no thread was free for `paths`.
pub fn refuse_start(app: &App, paths: &[String]) {
    app.state.log(Note::job_not_started(&queuing(paths), Failure::NoThread.io(io::ErrorKind::Other)));
    app.refusals.because(Toast::NotStarted, Failure::NoThread);
}

/// Queues `line` on one thread; back when none is free.
pub fn install(app: &App, line: Line) -> Result<(), Line> {
    let (open, state, refusals) = (app.installer_opener(), app.state.clone(), app.refusals.clone());
    let left = Arc::new(Mutex::new(line));
    let taken = left.clone();
    let run = Box::new(move || {
        let installer = open();
        for (row, Package { path, deletes_source, chosen }) in mem::take(&mut *taken.locked()) {
            if row.transfer.is_cancelled() {
                row.end_unstarted();
                continue;
            }
            let name = paths::name(&path);
            let queued = installer.as_ref().map_err(Fault::of_io).and_then(|installer| {
                if installer.has_card(&path) {
                    state.log(Note::install_already_queued(name));
                    refusals.toast(Toast::QueuedAlready, &[name]);
                    return Ok(());
                }
                let chosen = match chosen {
                    Chosen::Now => return installer.install_file(&path, name, deletes_source),
                    Chosen::Before(read) => read.get().copied(),
                    Chosen::ByPage => None,
                };
                installer.install_chosen(&path, name, deletes_source, chosen)
            });
            // The installer's own row is listed first.
            row.hand_over();
            if let Err(fault) = queued {
                refuse_install(&state, &refusals, name, fault, Blocked::Install);
            }
        }
    });
    app.plat.spawn(Worker::Lane, run).map_err(|_| mem::take(&mut *left.locked()))
}

/// Refuses reading out of or writing into the undo space.
pub(super) fn refuses_undo(app: &App, places: &[&str], toast: Toast, note: fn(&str, Failure) -> Note) -> bool {
    let Some(kept) = places.iter().find(|place| storage::is_undo(place)) else { return false };
    app.refusals.because(toast, Failure::UndoPrivate);
    app.state.log(note(paths::name(kept), Failure::UndoPrivate));
    true
}

/// Says why `path` was not copied into `/3ds`.
fn refuse_copy(state: &State, refusals: &Refusals, path: &str, fault: Fault) {
    refusals.because(Toast::NotCopied, fault.failure);
    state.log(Note::install_refused(paths::name(path), fault));
}

/// Copies a `.3dsx` into `/3ds` off the screen thread.
pub fn place(app: &App, path: String) {
    if refuses_undo(app, &[&path], Toast::NotCopied, Note::copy_item_failed) {
        return;
    }
    let (open, state, refusals) = (app.installer_opener(), app.state.clone(), app.refusals.clone());
    let job = jobs::job(Job::Copy, std::slice::from_ref(&path));
    let run = Box::new(move || {
        let placed = open().map_err(Fault::from).and_then(|installer| {
            if let Some(old) = installer.loses_homebrew(&path)? {
                refusals.ask(Ask::Clash(Clash::ending(path.clone(), &old)));
                return Ok(());
            }
            installer.place_homebrew(&path).map(drop)
        });
        if let Err(fault) = placed
            && !fault.is_cancelled()
        {
            refuse_copy(&state, &refusals, &path, fault);
        }
    });
    begin(app, Worker::Place, &job, run);
}

/// Copies a DS file to its TWiLight Menu++ folder.
pub fn copy_ds(app: &App, path: String) {
    if refuses_undo(app, &[&path], Toast::NotCopied, Note::copy_item_failed) {
        return;
    }
    let fs: Arc<dyn Fs> = app.storages.clone();
    let state = app.state.clone();
    let job = jobs::job(Job::Copy, std::slice::from_ref(&path));
    let run = Box::new(move || ds::copy_to_folder(fs.as_ref(), &state, &path));
    begin(app, Worker::Copy, &job, run);
}

/// Copies or moves `sources` on `fs` as a job.
pub fn paste(
    app: &App,
    fs: Arc<dyn Fs>,
    job: Job,
    sources: Vec<String>,
    target: String,
    on_clash: OnClash,
    reach: Reach,
) {
    let (state, listed) = (app.state.clone(), jobs::job(job, &sources));
    let run = Box::new(move || {
        let active = jobs::begin(&state, job, &sources, reach);
        jobs::run_as(active, fs.as_ref(), &state, job, &sources, &target, on_clash);
    });
    let worker = match job {
        Job::Copy => Worker::Copy,
        Job::Move => Worker::Move,
        Job::Delete => Worker::Delete,
    };
    begin(app, worker, &listed, run);
}

/// Deletes `sources` as a job; a long one holds others.
pub fn delete(
    app: &App,
    fs: Arc<dyn Fs>,
    sources: Vec<String>,
    pace: Pace,
    reach: Reach,
    is_kept_only: bool,
) -> Option<Arc<Transfer>> {
    let state = app.state.clone();
    let active = jobs::begin(&state, Job::Delete, &sources, reach);
    active.transfer.set_long(pace != Pace::Short);
    let transfer = active.transfer.clone();
    let run = Box::new(move || {
        if is_kept_only {
            return jobs::delete_kept(active, fs.as_ref(), &state, &sources);
        }
        jobs::run_as(active, fs.as_ref(), &state, Job::Delete, &sources, "", OnClash::Fail);
    });
    begin(app, Worker::Delete, transfer.job(), run).then_some(transfer)
}

/// Lists renames as one undo change, off the screen thread.
pub fn note_renames(app: &App, fs: Arc<dyn Fs>, mut renames: Vec<(String, String)>) {
    renames.retain(|(from, _)| undo::covers(from));
    let Some((named, _)) = renames.last() else { return };
    if undo::limit_now(&app.state) == 0 {
        return;
    }
    let (state, job) = (app.state.clone(), state::Job::new(state::Kind::Rename, Subject::Path(named.clone())));
    let run = Box::new(move || jobs::note_renames(fs.as_ref(), &state, &renames));
    background(app, Worker::Move, &job, run);
}

/// Unpacks `path` on `fs` as `how` says, as a job.
pub fn extract(app: &App, fs: Arc<dyn Fs>, path: String, how: Unpack, reach: Reach) {
    let (sd, state, job) = (app.sd.clone(), app.state.clone(), archive::job(&path));
    let run = Box::new(move || archive::extract(fs.as_ref(), sd.as_ref(), &state, &path, how, reach));
    begin(app, Worker::Extract, &job, run);
}

/// Adds up `paths` into `answer`; false when not started.
pub fn measure(app: &App, paths: Vec<String>, answer: Arc<Mutex<Option<Measured>>>) -> bool {
    let fs: Arc<dyn Fs> = app.storages.clone();
    let (state, job) = (app.state.clone(), jobs::measure_job(&paths));
    let run = Box::new(move || {
        let is_asked = |slot: &Option<Measured>| slot.as_ref().is_some_and(|measured| measured.paths == paths);
        // Closed before this began, a question needs no weight.
        if !is_asked(&answer.locked()) {
            return;
        }
        let weight = jobs::measure(fs.as_ref(), &state, &paths);
        let mut slot = answer.locked();
        // A newer question owns the slot meanwhile.
        if is_asked(&slot) {
            *slot = weight.map(|weight| Measured { paths, weight: Some(weight) });
        }
    });
    background(app, Worker::Measure, &job, run)
}

/// Where a converted image goes.
pub enum Converted {
    /// A new CIA file at this path.
    File(String),
    /// Straight into the installer, as the console `chosen` it.
    Install { name: String, chosen: Option<Identity> },
}

/// Converts the image at `path` to `to`, as a job.
pub fn convert(app: &App, path: String, to: Converted) {
    let target = if let Converted::File(target) = &to { target.as_str() } else { "" };
    if refuses_undo(app, &[&path, target], Toast::NotConverted, Note::convert_failed) {
        return;
    }
    let (name, job) = (paths::name(&path).to_string(), cci::job(paths::name(&path)));
    if app.state.with_transfers(|list| list.iter().any(|transfer| *transfer.job() == job)) {
        let busy = Failure::AlreadyRunning.io(io::ErrorKind::ResourceBusy);
        app.state.log(Note::convert_failed(&name, &busy));
        app.refusals.because(Toast::NotConverted, Failure::AlreadyRunning);
        return;
    }
    let fs: Arc<dyn Fs> = Arc::new(app.storages.toward(Storage::Sd));
    let (plat, state, refusals, open) =
        (app.plat.clone(), app.state.clone(), app.refusals.clone(), app.installer_opener());
    let run = Box::new(move || {
        let installer = match &to {
            Converted::File(target) => {
                if let Err(error) = card::refuse_taken(fs.as_ref(), target) {
                    let target_name = paths::name(target);
                    refusals.block(target_name, Blocked::Image(Failure::of_io(&error)));
                    return state.log(Note::convert_failed(target_name, &error));
                }
                None
            }
            Converted::Install { .. } => match open() {
                Ok(installer) => Some(installer),
                Err(error) => return refuse_install(&state, &refusals, &name, Fault::from(error), Blocked::Image),
            },
        };
        let chain = match plat.cert_chain() {
            Ok(chain) => chain,
            Err(error) => {
                refusals.block(&name, Blocked::Image(Failure::CertificatesMissing));
                return state.log(Note::convert_failed(&name, &error));
            }
        };
        let output = match (&to, &installer) {
            (Converted::File(target), _) => Output::File(target),
            (Converted::Install { name, chosen }, Some(installer)) => {
                Output::Install { installer, name, chosen: *chosen }
            }
            (Converted::Install { .. }, None) => return,
        };
        cci::convert_image(fs.as_ref(), &state, &path, &chain, output);
    });
    begin(app, Worker::Convert, &job, run);
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    use server::host::HostFs;
    use server::lock::LockExt;
    use server::platform::{Entry, FileRead, FileWrite, Fs, Space};
    use server::state::{Finished, JobEnd, State};

    use super::place;
    use crate::tests::Bench;
    use crate::whole::FsExt;

    /// Card wrapper that cancels active jobs on creating `target`.
    struct CancelOnCreate {
        inner: HostFs,
        state: Mutex<Option<Arc<State>>>,
        target: &'static str,
    }

    impl Fs for CancelOnCreate {
        fn stat(&self, path: &str) -> io::Result<Entry> {
            self.inner.stat(path)
        }
        fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
            self.inner.list(path, each)
        }
        fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
            self.inner.open(path)
        }
        fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
            if path == self.target
                && let Some(state) = self.state.locked().as_ref()
            {
                state.with_transfers(|list| list.iter().for_each(|transfer| transfer.cancel()));
            }
            self.inner.create(path, size)
        }
        fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
            self.inner.append(path, size)
        }
        fn mkdir(&self, path: &str) -> io::Result<()> {
            self.inner.mkdir(path)
        }
        fn remove_file(&self, path: &str) -> io::Result<()> {
            self.inner.remove_file(path)
        }
        fn remove_dir(&self, path: &str) -> io::Result<()> {
            self.inner.remove_dir(path)
        }
        fn rename(&self, from: &str, to: &str) -> io::Result<()> {
            self.inner.rename(from, to)
        }
        fn space(&self) -> io::Result<Space> {
            self.inner.space()
        }
    }

    #[test]
    fn cancelled_homebrew_place_raises_no_not_copied_toast() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/app-work-unit/place-cancel");
        let _ = std::fs::remove_dir_all(&root);
        let inner = HostFs::new(&root).unwrap();
        inner.mkdirs("/apps").unwrap();
        inner.mkdirs("/3ds").unwrap();
        inner.write_all("/apps/tool.3dsx", b"new build").unwrap();
        inner.write_all("/3ds/tool.3dsx", b"old build").unwrap();
        let sd = Arc::new(CancelOnCreate { inner, state: Mutex::new(None), target: "/3ds/.tool.3dsx.kgb-copy" });
        let bench = Bench::on(sd.clone());
        *sd.state.locked() = Some(bench.app.state.clone());

        place(&bench.app, "/apps/tool.3dsx".into());

        assert!(bench.app.refusals.take_toast().is_none(), "cancelled place stays quiet");
        assert!(matches!(
            bench.app.state.finished().as_slice(),
            [Finished::Job(ended)] if ended.end == JobEnd::Cancelled
        ));

        // A real failure still raises a NotCopied refusal toast.
        place(&bench.app, "/apps/missing.3dsx".into());
        assert!(bench.app.refusals.take_toast().is_some());
    }
}
