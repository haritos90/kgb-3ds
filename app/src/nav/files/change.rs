//! Every Files write; title data and NAND ones wait first.

use std::io;
use std::sync::Arc;

use server::card;
use server::failure::{Failure, Fault};
use server::files::{self as jobs, Job};
use server::lock::LockExt;
use server::paths;
use server::platform::Fs;
use server::state::{self, FinishedJob, Note, Subject};
use server::storage::joined::Storages;
use server::storage::protected;
use server::storage::{Change, Pace, Storage};
use server::text::edit::Over;
use server::titles::forwarder;
use server::toast::Toast;
use server::undo;

use super::queue::Work;
use super::work::Chosen;
use super::{Ask, State, kinds, work};
use crate::app::App;
use crate::nav::Refusals;
use crate::nav::lane::Lane;
use crate::nav::nand;
use crate::nav::unlock::Gate;
use crate::remote::Source;

/// Outcome of a rename, new folder or new file job.
pub(super) struct EntryDone {
    folder: String,
    name: String,
    is_ok: bool,
}

/// A change made at once by a typed name.
#[derive(Clone, Copy)]
pub enum Made {
    Folder,
    File,
    Rename,
}

impl Made {
    fn done(self) -> fn(&str) -> Note {
        match self {
            Made::Folder => Note::folder_made,
            Made::File => Note::file_made,
            Made::Rename => Note::renamed,
        }
    }

    pub fn failed(self) -> fn(&str, Fault) -> Note {
        match self {
            Made::Folder => Note::mkdir_failed,
            Made::File => Note::create_failed,
            Made::Rename => Note::rename_failed,
        }
    }
    /// What the screens say when it fails.
    fn refused(self) -> Toast {
        match self {
            Made::Folder | Made::File => Toast::NotCreated,
            Made::Rename => Toast::NotRenamed,
        }
    }
}

/// Logs a finished rename, new folder or new file job.
fn finish_entry(state: &state::State, refusals: &Refusals, made: Made, name: &str, done: io::Result<()>) -> bool {
    match done {
        Ok(()) => {
            state.log(made.done()(name));
            true
        }
        Err(error) => {
            let fault = Fault::of_io(&error);
            refusals.because(made.refused(), fault.failure);
            state.log(made.failed()(name, fault));
            false
        }
    }
}
/// The line logged when `change` is refused for `fault`.
fn refused(change: &Change, fault: Fault) -> Note {
    match change {
        Change::Delete { paths, .. } => Note::delete_item_failed(&kinds::name_or_count(paths), fault),
        Change::Copy { sources, .. } => Note::copy_item_failed(&kinds::name_or_count(sources), fault),
        Change::Move { sources, .. } => Note::move_item_failed(&kinds::name_or_count(sources), fault),
        Change::Rename { to, .. } => Note::rename_failed(paths::name(to), fault),
        Change::NewFolder { path } => Note::mkdir_failed(paths::name(path), fault),
        Change::NewFile { path } => Note::create_failed(paths::name(path), fault),
        Change::Extract { archive, .. } => Note::extract_failed(paths::name(archive), fault),
        Change::Install { paths, .. } => Note::install_refused(&kinds::name_or_count(paths), fault),
        Change::SaveEdit { path, .. } => Note::save_failed(path, fault),
    }
}

/// Refuses `change` when it takes a secret elsewhere.
pub(super) fn refuses_secret(app: &App, change: &Change) -> bool {
    let Some(why) = change.takes_secret() else { return false };
    let toast = match change {
        Change::Copy { .. } => Toast::NotCopied,
        Change::Rename { .. } => Toast::NotRenamed,
        _ => Toast::NotChanged,
    };
    app.refusals.because(toast, why);
    app.state.log(refused(change, why.into()));
    true
}

impl State {
    /// Makes `change`, or hands back what it waits for first.
    pub fn start(&mut self, app: &App, change: Change) -> Option<Ask> {
        // A delete's own question said so already.
        let icons = match change {
            Change::Delete { .. } => None,
            _ => app.plat.with_titles_now(|titles| forwarder::broken_by(titles, &change)),
        };
        if let Some(icons) = icons.filter(|icons| *icons > 0) {
            return Some(Ask::BreakIcons { change, icons });
        }
        self.after_icons(app, change)
    }

    /// After the icon warning: the title data one, then NAND's.
    pub fn after_icons(&mut self, app: &App, change: Change) -> Option<Ask> {
        if protected::changes_title_data(&change) {
            return Some(Ask::ChangeTitleData(change));
        }
        self.after_warning(app, change)
    }

    /// After the title data warning; NAND waits for its unlock.
    pub fn after_warning(&mut self, app: &App, change: Change) -> Option<Ask> {
        if !change.changes_nand() {
            // NAND stays read-only for anything not unlocked.
            self.run(app, &app.storages, change, false);
            return None;
        }
        match Gate::of(app, change) {
            Gate::Open(change) => {
                self.confirmed(app, change);
                None
            }
            Gate::Shut(unlock) => Some(Ask::Unlock(unlock)),
        }
    }

    /// Makes a NAND change its PIN or keys let through.
    pub fn confirmed(&mut self, app: &App, change: Change) {
        // Access may have gone while the prompt was open.
        if !app.storages.has_nand() {
            app.state.log(Note::nand_change_refused(&nand::line(&change)));
            app.refusals.because(Toast::NotChanged, Failure::NandOff);
            return;
        }
        self.run(app, &app.storages.with_nand_writes(), change, false);
    }

    /// Deletes `paths` into the undo space, or not at all.
    pub fn delete_kept(&mut self, app: &App, paths: Vec<String>, pace: Pace) {
        self.run(app, &app.storages, Change::Delete { paths, pace }, true);
    }

    fn run(&mut self, app: &App, storages: &Storages, change: Change, is_kept_only: bool) {
        if refuses_secret(app, &change) {
            return;
        }
        let is_from_page = self.source == Source::Page;
        if is_from_page && change.changes_kept() {
            app.refusals.toast(Toast::ConsoleOnly, &[]);
            return;
        }
        // An archive tells its names only as it unpacks.
        let is_sparing = is_from_page && matches!(change, Change::Extract { .. });
        let storages = &if is_sparing { storages.sparing_kept() } else { storages.clone() };
        if change.touches_undo() {
            app.refusals.because(Toast::NotChanged, Failure::UndoPrivate);
            app.state.log(refused(&change, Failure::UndoPrivate.into()));
            return;
        }
        let shared =
            |storage: Option<Storage>| -> Arc<dyn Fs> { Arc::new(storages.toward(storage.unwrap_or(Storage::Sd))) };
        let reach = change.reach();
        match change {
            Change::Delete { paths, pace } => {
                self.clear_marks();
                self.submit(app, Work::Delete { fs: shared(None), paths, pace, reach, is_kept_only });
            }
            // The target's storage tells the room left.
            Change::Copy { sources, target, on_clash } => {
                let fs = shared(Storage::of(&target));
                self.paste(app, Work::Paste { fs, job: Job::Copy, sources, target, on_clash, reach });
            }
            Change::Move { sources, target, on_clash } => {
                let fs = shared(Storage::of(&target));
                self.paste(app, Work::Paste { fs, job: Job::Move, sources, target, on_clash, reach });
            }
            Change::Rename { from, to } => {
                let (storages, undo_fs) = (storages.clone(), app.storages.clone());
                let (plat, state, refusals) = (app.plat.clone(), app.state.clone(), app.refusals.clone());
                let (folder, name) = (paths::parent(&to).to_string(), paths::name(&to).to_string());
                let logged = name.clone();
                self.start_entry(app, Made::Rename, folder, &name, move || {
                    let done = jobs::rename(&storages, &state, &from, &to);
                    if done.is_ok() {
                        if undo::covers(&from) && undo::limit_now(&state) > 0 {
                            jobs::note_renames(undo_fs.as_ref(), &state, &[(from, to)]);
                        } else {
                            let job = state::Job::new(state::Kind::Rename, Subject::Path(from.clone()));
                            state.finish_job(FinishedJob::done_moved(job, vec![(from, to)]));
                        }
                        plat.recheck_games();
                    }
                    finish_entry(&state, &refusals, Made::Rename, &logged, done)
                });
            }
            Change::NewFolder { path } => {
                let storages = storages.clone();
                let (state, refusals) = (app.state.clone(), app.refusals.clone());
                let (folder, name) = (paths::parent(&path).to_string(), paths::name(&path).to_string());
                let logged = name.clone();
                self.start_entry(app, Made::Folder, folder, &name, move || {
                    let done = storages.mkdir(&path);
                    if done.is_ok() {
                        let job = state::Job::new(state::Kind::NewFolder, Subject::Path(path));
                        state.finish_job(FinishedJob::done(job));
                    }
                    finish_entry(&state, &refusals, Made::Folder, &logged, done)
                });
            }
            Change::NewFile { path } => {
                let storages = storages.clone();
                let (state, refusals) = (app.state.clone(), app.refusals.clone());
                let (folder, name) = (paths::parent(&path).to_string(), paths::name(&path).to_string());
                let logged = name.clone();
                self.start_entry(app, Made::File, folder, &name, move || {
                    let done = card::create_empty(&storages, &path);
                    if done.is_ok() {
                        let job = state::Job::new(state::Kind::Upload, Subject::Path(path));
                        state.finish_job(FinishedJob::done(job));
                    }
                    finish_entry(&state, &refusals, Made::File, &logged, done)
                });
            }
            Change::Extract { archive, how } => {
                self.submit(app, Work::Extract { fs: shared(Storage::of(&archive)), archive, how, reach });
            }
            Change::SaveEdit { path, is_replacing } => {
                let over = if is_replacing { Over::Changed } else { Over::Unchanged };
                self.run_save(app, storages, path, over, reach);
            }
            Change::Install { mut paths, deletes_source: remove } => {
                // What stays out stays marked.
                work::refuse_beyond_queue(app, &mut paths);
                self.unmark(&paths);
                for path in paths {
                    let chosen = if is_from_page { Chosen::ByPage } else { Chosen::Now };
                    self.submit(app, Work::Install { path, deletes_source: remove, chosen });
                }
            }
        }
    }

    /// Marks and the measured size go once a job starts.
    fn clear_marks(&mut self) {
        self.manager.marked.clear();
        *self.manager.measured.locked() = None;
    }

    /// The clipboard is used up once pasted.
    fn paste(&mut self, app: &App, paste: Work) {
        self.manager.clipboard.take_if(|clip| matches!(&paste, Work::Paste { sources, .. } if *sources == clip.paths));
        self.clear_marks();
        self.submit(app, paste);
    }

    /// Runs a typed change off the screen thread.
    fn start_entry(
        &mut self,
        app: &App,
        made: Made,
        folder: String,
        name: &str,
        work: impl FnOnce() -> bool + Send + 'static,
    ) {
        self.clear_marks();
        let lane = Lane::default();
        let selected = name.to_string();
        let started = lane.start(app, move || EntryDone { folder, name: selected, is_ok: work() });
        if !started {
            let fault = Fault::from(Failure::NoThread);
            app.refusals.because(made.refused(), fault.failure);
            app.state.log(made.failed()(name, fault));
            return;
        }
        self.entry_lanes.push(lane);
        self.take_entries();
    }

    /// Picks up finished rename, folder and file jobs.
    pub(super) fn take_entries(&mut self) {
        let mut i = 0;
        while i < self.entry_lanes.len() {
            if let Some(done) = self.entry_lanes[i].take() {
                self.entry_lanes.swap_remove(i);
                let changed = paths::join(&done.folder, &done.name);
                self.recent.forget_file(&changed);
                if paths::is_same(&self.dir, &done.folder) {
                    self.details.forget_name(&done.name);
                    if done.is_ok {
                        self.select = Some(done.name);
                    }
                }
                self.is_stale = true;
            } else if self.entry_lanes[i].is_free() {
                self.entry_lanes.swap_remove(i);
            } else {
                i += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests;
