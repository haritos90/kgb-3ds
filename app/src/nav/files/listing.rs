//! The folder on its way, read off the screen thread.

use std::collections::{BTreeSet, HashSet};
use std::mem;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use server::card::FOLDER_ENTRIES_MAX;
use server::config::Layout;
use server::failure::Failure;
use server::files::{self as jobs, Listed, Progress, Request};
use server::music::folder::is_playable_name;
use server::platform::{Entry, Fs};
use server::state::{FinishedJob, Job, Kind as JobKind, Note, Subject};
use server::storage::Storage;
use server::toast::Toast;
use server::{paths, storage};
use ui::Label;
use ui::model::{self, Bottom, Command, Key, Line, Notice, Tone, Top};

use super::{Frame, Origin, Page, RowCursor, State, kinds, storages, view};
use crate::app::App;
use crate::language;
use crate::nav::stale;
use crate::period::RETRY_PAUSE;

type Lane = crate::nav::lane::Lane<Listed>;

/// A folder being read.
pub struct Listing {
    folder: String,
    /// A folder being opened: progress shows, keys wait.
    opens: bool,
    started: Instant,
    /// Has shown its progress, which stays.
    is_slow: bool,
    progress: Arc<Progress>,
    lane: Lane,
    /// Directory cache epoch captured before listing began.
    dirs_epoch: u64,
    /// When to try again while no thread is free.
    retry: Option<Instant>,
}

impl Listing {
    /// The folder, the entries read so far and Cancel.
    fn notice(&self) -> Notice {
        let read = self.progress.read();
        let lines = vec![
            Line::new(language::string(Label::FilesReading), Tone::Muted),
            Line::new(kinds::items(read as u64), Tone::Muted),
        ];
        let progress = Some(model::Progress { done: read as u64, total: FOLDER_ENTRIES_MAX as u64 });
        Notice { title: title(&self.folder), lines, progress, actions: cancel(), pressed: None }
    }
}

/// The reading of `folder`, for a thread or for here.
fn reader(
    app: &App,
    folder: &str,
    layout: Layout,
    folders_only: bool,
    progress: &Arc<Progress>,
) -> impl FnOnce() -> Listed + Send + use<> {
    let fs: Arc<dyn Fs> = app.storages.clone();
    let (folder, progress) = (folder.to_string(), progress.clone());
    move || {
        let keep = |entry: &Entry| view::shows(layout, entry) && (entry.is_folder || !folders_only);
        let request = Request { folder: &folder, keep: &keep, most: FOLDER_ENTRIES_MAX, is_song: is_playable_name };
        jobs::list(fs.as_ref(), &request, &progress)
    }
}

/// Such as "gba"; a storage's name at its top.
fn title(folder: &str) -> String {
    match storage::locate(folder) {
        Some(found) if found.within == "/" => storages::name(found.storage).to_string(),
        _ => paths::name(folder).to_string(),
    }
}

fn cancel() -> Vec<Command> {
    vec![Command::new(Key::B, language::string(Label::ControlCancel))]
}

impl State {
    /// Lists the folder again; something may have changed.
    pub fn reload(&mut self) {
        self.is_stale = true;
        self.recent.clear();
        self.look_again();
    }

    /// Has the folders on screen counted on the card again.
    fn look_again(&mut self) {
        self.count_rows_again();
        self.count_looks_again(|_| true);
    }

    /// Forgets rows `is_forgotten` picks and lists the folder again.
    pub(super) fn forget_rows(&mut self, is_forgotten: impl Fn(&str) -> bool) {
        self.cancel_details();
        self.is_stale = true;
        self.forget_details(is_forgotten);
    }

    fn count_rows_again(&mut self) {
        self.cancel_details();
        self.details.look_again();
    }

    /// Has the folders `is_changed` picks looked at again.
    fn count_looks_again(&mut self, is_changed: impl Fn(&str) -> bool) {
        self.looks.look_again(|item| is_changed(&item.path));
        self.asked.take_if(|item| item.is_folder && is_changed(&item.path));
    }

    /// Looks again at folders around what `job` changed.
    fn note_changed_looks(&mut self, job: &Job) {
        let is_local = matches!(
            job.kind,
            JobKind::Upload | JobKind::Replace | JobKind::Delete | JobKind::NewFolder | JobKind::Rename
        );
        let place = match &job.subject {
            Subject::Path(path) if is_local => Some(path),
            Subject::InFolder { folder, .. } if is_local => Some(folder),
            _ => None,
        };
        self.count_looks_again(|folder| {
            place.is_none_or(|place| {
                paths::is_same(folder, place) || paths::is_inside(folder, place) || paths::is_inside(place, folder)
            })
        });
    }

    /// Refreshes the open folder on tab entry without wiping `recent`.
    pub fn enter(&mut self) {
        self.is_stale = true;
        self.look_again();
    }

    /// Whether `path` is known in memory as a folder.
    pub fn is_known_folder(&self, path: &str) -> bool {
        if paths::is_same(&self.dir, path) || self.recent.has(path) {
            return true;
        }
        paths::is_same(&self.dir, paths::parent(path))
            && self.listed().iter().any(|entry| entry.is_folder && paths::is_same(&entry.name, paths::name(path)))
    }

    /// Cancels any in-flight detail enrichment batch.
    pub(super) fn cancel_details(&mut self) {
        if let Some(cancel) = self.details_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.details_generation = self.details_generation.wrapping_add(1);
    }

    /// Applies one finished job surgically to cached details.
    pub fn on_job_ended(&mut self, ended: &FinishedJob) {
        self.note_job_change(&ended.job);
        self.forget_moved(&ended.moved);
    }

    /// Forgets what was read at names that changed hands.
    fn forget_moved(&mut self, moved: &[(String, String)]) {
        if moved.is_empty() {
            return;
        }
        let both = || moved.iter().flat_map(|(from, to)| [from.as_str(), to.as_str()]);
        for path in both() {
            self.recent.forget_file(path);
            self.looks.forget_at(path);
            self.asked.take_if(|item| item.is_at(path));
        }
        let holds_open = |path: &str| paths::is_same(path, &self.dir) || paths::is_inside(path, &self.dir);
        if both().any(holds_open) {
            return self.forget_rows(|_| true);
        }
        let folded = |name: &str| -> String { paths::folded(name).collect() };
        let is_here = |path: &&str| paths::is_same(&self.dir, paths::parent(path));
        let names: HashSet<String> = both().filter(is_here).map(|path| folded(paths::name(path))).collect();
        if !names.is_empty() {
            self.forget_rows(|name| names.contains(&folded(name)));
        }
    }

    /// Surgically invalidates single-file changes; bulk ops mark affected folders.
    fn note_job_change(&mut self, job: &Job) {
        if !stale::is_changer(job.kind) {
            return;
        }
        self.note_changed_looks(job);
        match job.kind {
            JobKind::Upload | JobKind::Replace | JobKind::Delete | JobKind::NewFolder => match &job.subject {
                Subject::Path(path) => {
                    self.recent.forget_file(path);
                    let parent = paths::parent(path);
                    if paths::is_same(&self.dir, parent) {
                        self.forget_rows(|name| paths::is_same(name, paths::name(path)));
                    } else if paths::is_same(&self.dir, paths::parent(parent)) {
                        self.cancel_details();
                        self.details.forget_folder_items(paths::name(parent));
                    } else if paths::is_same(&self.dir, path) || paths::is_inside(path, &self.dir) {
                        self.cancel_details();
                        self.is_stale = true;
                    }
                }
                Subject::InFolder { folder, .. } => {
                    self.recent.forget(folder);
                    if paths::is_same(&self.dir, folder)
                        || paths::is_inside(&self.dir, folder)
                        || paths::is_inside(folder, &self.dir)
                    {
                        self.count_rows_again();
                        self.is_stale = true;
                    }
                }
                _ => self.reload(),
            },
            JobKind::Rename => match &job.subject {
                Subject::Path(path) => {
                    let parent = paths::parent(path);
                    self.recent.forget(parent);
                    if paths::is_same(&self.dir, parent)
                        || paths::is_inside(&self.dir, parent)
                        || paths::is_inside(parent, &self.dir)
                    {
                        self.count_rows_again();
                        self.is_stale = true;
                    }
                }
                Subject::InFolder { folder, .. } => {
                    self.recent.forget(folder);
                    if paths::is_same(&self.dir, folder)
                        || paths::is_inside(&self.dir, folder)
                        || paths::is_inside(folder, &self.dir)
                    {
                        self.count_rows_again();
                        self.is_stale = true;
                    }
                }
                _ => self.reload(),
            },
            _ => self.reload(),
        }
    }

    /// Shows `dir` once read; marks belong to the folder left.
    pub(super) fn open_folder(&mut self, dir: String) {
        self.folder_turn = self.folder_turn.wrapping_add(1);
        let is_opening = |listing: &Listing| listing.opens && listing.folder == dir;
        let is_coming = self.next.as_ref() == Some(&dir) || self.listing.as_ref().is_some_and(is_opening);
        if !is_coming {
            self.cancel_details();
            self.cancel_listing();
            self.next = Some(dir);
        }
    }

    /// Stops the folder on its way; the one shown stays.
    pub(super) fn cancel_listing(&mut self) {
        self.cancel_details();
        if let Some(listing) = self.listing.take() {
            listing.progress.cancel();
        }
        self.next = None;
        self.select = None;
    }

    /// The listing that opens a folder, while it runs.
    pub(super) fn opening(&self) -> Option<&Listing> {
        self.listing.as_ref().filter(|listing| listing.opens || !self.is_listed)
    }

    fn slow_opening(&self) -> Option<&Listing> {
        self.opening().filter(|listing| listing.is_slow)
    }

    /// Whether the screens show a folder being read.
    pub(super) fn shows_progress(&self) -> bool {
        self.slow_opening().is_some()
    }

    pub(super) fn listing_top(&self) -> Option<Top> {
        self.slow_opening().map(|listing| Top::Notice(listing.notice()))
    }

    /// Cancel alone; the top screen shows the progress.
    pub(super) fn listing_bottom(&self) -> Option<Bottom> {
        let keys =
            || Notice { title: String::new(), lines: Vec::new(), progress: None, actions: cancel(), pressed: None };
        self.slow_opening().map(|_| Bottom::Notice(keys()))
    }

    /// Follows card and folder; false once an item's page closed.
    pub(super) fn keeps_page(&mut self, frame: &Frame) -> bool {
        let (page, is_acting) = (self.page, self.acts_from().is_some());
        self.poll_pending(frame.app);
        self.follow_card(frame.app);
        self.keep_in_reach(frame);
        self.sync(frame.app);
        !is_acting || self.page == page
    }

    /// Whose items the open page acts on, if it does.
    fn acts_from(&self) -> Option<Origin> {
        match self.page {
            Page::Actions { from, .. } | Page::Properties { from } => Some(from),
            Page::Picture | Page::View { from: Origin::Picture, .. } => Some(Origin::Picture),
            _ => None,
        }
    }

    /// The names of those items.
    fn acted_on(&self) -> Option<BTreeSet<String>> {
        let targets = self.targets(self.acts_from()?);
        Some(targets.into_iter().map(|entry| entry.name.clone()).collect())
    }

    /// Takes a finished listing and starts the one due.
    pub(super) fn sync(&mut self, app: &App) {
        self.end_watching(app);
        self.retry_listing(app);
        self.take_listed(app);
        let started = match self.next.take() {
            Some(folder) => self.start_listing(app, folder, true),
            None if self.is_stale && self.listing.is_none() => self.start_listing(app, self.dir.clone(), false),
            None => false,
        };
        if started && !self.is_listed {
            self.take_listed(app);
        }
        let (now, is_listed) = (Instant::now(), self.is_listed);
        if let Some(listing) = &mut self.listing {
            let is_waiting = listing.retry.is_some();
            listing.is_slow |= !is_listed || is_waiting || listing.progress.is_slow(listing.started, now);
        }
    }

    /// Reads `folder` on a thread; true when one was free.
    fn start_listing(&mut self, app: &App, folder: String, opens: bool) -> bool {
        self.is_stale = false;
        let progress = Arc::new(Progress::default());
        let started = Instant::now();
        let lane = Lane::default();
        let dirs_epoch = app.dirs.epoch();
        self.launch(app, Listing { folder, opens, started, is_slow: false, progress, lane, dirs_epoch, retry: None })
    }

    /// Starts the reading; without a free thread, waits a pause.
    fn launch(&mut self, app: &App, mut listing: Listing) -> bool {
        listing.dirs_epoch = app.dirs.epoch();
        let read = reader(app, &listing.folder, self.layout, self.is_choosing, &listing.progress);
        let is_started = listing.lane.start(app, read);
        if !is_started && listing.retry.is_none() {
            app.state.log(Note::list_failed(&listing.folder, Failure::NoThread));
        }
        listing.retry = (!is_started).then(|| Instant::now() + RETRY_PAUSE);
        self.listing = Some(listing);
        is_started
    }

    /// Tries a waiting listing again once its pause is over.
    fn retry_listing(&mut self, app: &App) {
        let now = Instant::now();
        if let Some(listing) = self.listing.take_if(|listing| listing.retry.is_some_and(|at| at <= now)) {
            self.launch(app, listing);
        }
    }

    fn take_listed(&mut self, app: &App) {
        let Some(listing) = self.listing.as_ref().filter(|listing| listing.retry.is_none()) else { return };
        let listed = listing.lane.take();
        // The job ended without a result.
        let is_lost = listed.is_none() && listing.lane.is_free();
        if let Some(listed) = listed
            && let Some(listing) = self.listing.take()
        {
            self.arrive(app, listing, listed);
        } else if is_lost {
            self.listing = None;
        }
    }

    /// Shows what `listing` found; the folder left keeps its details.
    fn arrive(&mut self, app: &App, listing: Listing, listed: Listed) {
        let Listed { mut entries, error, direct_items, direct_songs, has_subfolders, is_capped } = listed;
        // What was read before the failure is still shown.
        if let Some(error) = error {
            app.state.log(Note::list_failed(&listing.folder, &error));
            if listing.opens {
                app.refusals.because(Toast::FolderNotRead, Failure::of_io(&error));
            }
        } else if !is_capped && !listing.progress.is_cancelled() && Storage::of(&listing.folder) == Some(Storage::Sd) {
            app.dirs.reconcile_direct(&listing.folder, direct_songs, direct_items, has_subfolders, listing.dirs_epoch);
        }
        let is_shown = self.is_listed && listing.folder == self.dir;
        let details =
            if is_shown { mem::take(&mut self.details) } else { self.recent.take(&listing.folder).unwrap_or_default() };
        let left = mem::replace(&mut self.details, details);
        if !is_shown {
            self.look_again();
        }
        if self.is_listed && !is_shown {
            self.recent.keep(mem::take(&mut self.dir), left);
        }
        self.details.apply(&mut entries);
        self.layout.order.apply(&mut entries);
        let is_relisted = is_shown && !listing.opens;
        let acted_on = self.acted_on().filter(|_| is_relisted);
        // The cursor stays on what an open page acts on.
        let selected = self.select.take().filter(|_| acted_on.is_none());
        let name = selected.or_else(|| is_relisted.then(|| self.cursor_name()).flatten());
        if !is_relisted {
            self.file = RowCursor::default();
            self.manager.marked.clear();
            // The editor keeps its text whatever happens to the folder.
            if self.page != Page::Edit {
                self.page = Page::List;
            }
        }
        self.manager.keep_marks(&entries);
        if !is_relisted {
            self.drop_search();
        }
        self.dir = listing.folder;
        self.take_listing(entries);
        self.find_pictures();
        self.is_listed = true;
        self.follow(name);
        if acted_on.is_some() && acted_on != self.acted_on() {
            self.page = Page::List;
        }
        self.note_room(app);
    }
}

#[cfg(test)]
mod tests;
