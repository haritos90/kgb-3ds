//! Work behind the list: looks, pictures, details; one at once.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use server::browse::{Viewport, give_way_until_cancelled};
use server::config::SortKey;
use server::failure::Failure;
use server::files as jobs;
use server::music::folder::is_playable_name;
use server::platform::Fs;
use server::state::Note;
use server::toast::Toast;
use ui::model::FileKind;
use ui::screens::FILE_LIST_ROWS;

use super::lane::{DetailsDone, Done};
use super::looks::{self, Found, Item, Look, Shown, Unshown};
use super::prompts::Blocked;
use super::{Ask, Frame, Page, State, Viewed, kinds};
use crate::app::App;
use crate::period::CURSOR_REST;

/// Cap on synchronous inline detail drain steps in tests.
const INLINE_DETAILS_MAX: usize = 64;

/// A waited-for item's line: an image's, else an archive's.
fn awaited(name: &str, image: fn(&str) -> Note, archive: fn(&str) -> Note) -> Note {
    if kinds::needs_conversion(name) { image(name) } else { archive(name) }
}

/// Since when the cursor has stayed on an item.
pub(super) struct Rest {
    item: Option<Item>,
    since: Instant,
}

impl Rest {
    /// No item yet, from now.
    pub(super) fn now() -> Rest {
        Rest { item: None, since: Instant::now() }
    }
}

impl State {
    /// Whether a listing or finished detail batch moves on screen.
    pub fn is_moving(&self) -> bool {
        self.listing.is_some() || self.details_lane.has_result()
    }

    /// Whether background detail enrichment is active for this folder.
    pub(super) fn is_enriching_details(&self, app: &App) -> bool {
        !self.details_lane.is_free()
            || (self.is_listed
                && self.opening().is_none()
                && !self.is_on_shelf()
                && self.details.has_pending(&self.dir, &self.entries, self.layout.wanted(), self.viewport(), &app.dirs))
    }

    fn viewport(&self) -> Viewport {
        Viewport { cursor: self.file.cursor(), first: self.file.first(), visible: FILE_LIST_ROWS }
    }

    /// When the resting cursor's item is read.
    pub fn until(&self) -> Option<Instant> {
        let item = self.rest.item.as_ref().filter(|_| !self.is_on_shelf() && !self.page.keeps_picture())?;
        let is_unread = self.looks.is_due(item) && self.asked.as_ref() != Some(item);
        (is_unread && self.lane.is_free()).then_some(self.rest.since + CURSOR_REST)
    }

    /// Lists, takes finished work, starts more; may raise a prompt.
    pub fn prepare(&mut self, frame: &Frame) -> Option<Ask> {
        let folder = self.take_pending(frame.app);
        self.keep_in_reach(frame);
        self.sync(frame.app);
        self.take_counted(frame.app);
        if self.is_on_shelf() {
            self.shelf.fit(frame);
            return folder;
        }
        self.file.fit(self.entries.len(), FILE_LIST_ROWS);
        let on_picture =
            self.entries.get(self.file.cursor()).is_some_and(|entry| kinds::of(entry) == FileKind::Picture);
        if self.page.keeps_picture() && !on_picture {
            // The picture went from the folder meanwhile.
            self.page = Page::List;
        }
        if !self.page.keeps_picture() {
            self.viewing = None;
            self.viewed = None;
        }
        if let Some(why) = self.unshown().filter(|_| self.page == Page::Picture) {
            self.page = Page::List;
            let name = self.cursor_name().unwrap_or_default();
            return Some(Ask::Blocked { name, why: Blocked::from(why) });
        }
        self.note_rest(frame.now);
        let raised = self.lane.take().and_then(|done| self.pick_up(frame, done));
        if self.lane.is_free() && self.opening().is_none() {
            self.schedule(frame.app, frame.now);
        }
        self.pump_details(frame.app, frame.now);
        let text = self.text_prepare(frame.app);
        let dump = self.dump_prepare(frame.app);
        let edit = self.edit_prepare(frame);
        folder.or(raised).or(text).or(dump).or(edit)
    }

    /// Restarts the rest when the cursor's item changed.
    fn note_rest(&mut self, now: Instant) {
        let item = self.cursor_item();
        if item != self.rest.item {
            if self.pending != item {
                self.pending = None;
            }
            self.rest = Rest { item, since: now };
        }
    }

    /// The page or prompt A waited for.
    fn waited_for(&mut self, frame: &Frame, item: &Item) -> Option<Ask> {
        if kinds::needs_conversion(item.name()) { self.convert_open(item) } else { self.extract_ask(frame, item) }
    }

    fn pick_up(&mut self, frame: &Frame, done: Done) -> Option<Ask> {
        match done {
            Done::Look { item, look } => {
                self.looks.keep(item.clone(), look);
                if self.asked.as_ref() != Some(&item) {
                    // A job changed the folder after it was counted.
                    self.looks.look_again(|kept| *kept == item);
                }
                let is_awaited = self.pending.as_ref() == Some(&item);
                if is_awaited {
                    self.pending = None;
                }
                (is_awaited && self.page == Page::List).then(|| self.waited_for(frame, &item)).flatten()
            }
            Done::Picture { item, shown } => {
                self.picture_done(item, shown);
                None
            }
        }
    }

    /// Why the picture at the cursor cannot be shown.
    fn unshown(&self) -> Option<Unshown> {
        match self.looks.get(&self.cursor_item()?).map(|look| &look.found) {
            Some(Found::Picture(Err(why))) => Some(*why),
            _ => None,
        }
    }

    /// Shows a decoded picture; keeps a failure with the looks.
    fn picture_done(&mut self, item: Item, shown: Result<Shown, Unshown>) {
        match shown {
            Ok(shown) if self.page.keeps_picture() && self.cursor_item().as_ref() == Some(&item) => {
                self.viewing = Some(item.clone());
                self.viewed = Some(Viewed { item, shown });
            }
            Ok(_) => {}
            Err(why) => {
                let mtime = self.looks.get(&item).and_then(|look| look.mtime);
                self.looks.keep(item, Look { mtime, found: Found::Picture(Err(why)) });
            }
        }
    }

    /// Starts the next job: a picture, or a resting look.
    fn schedule(&mut self, app: &App, now: Instant) {
        let Some(item) = self.cursor_item() else { return };
        if self.page.keeps_picture() {
            if self.viewing.as_ref() != Some(&item) || !self.is_shown_as_wanted() {
                self.view(app, item);
            }
            return;
        }
        let is_awaited = self.pending.as_ref() == Some(&item);
        let is_due = is_awaited || now.saturating_duration_since(self.rest.since) >= CURSOR_REST;
        let is_deferred = || self.looks.get(&item).is_some_and(Look::is_deferred);
        let is_unread = self.looks.is_due(&item) || (is_awaited && is_deferred());
        if is_due && is_unread {
            if self.asked.as_ref() != Some(&item) {
                return self.look_at(app, item);
            }
            if self.pending.take().is_some() {
                app.state.log(awaited(item.name(), Note::convert_unreadable, Note::extract_unreadable));
                app.refusals.block(item.name(), Blocked::Unreadable);
            }
        }
    }

    fn view(&mut self, app: &App, item: Item) {
        self.viewing = Some(item.clone());
        // The picture held goes before another is decoded.
        self.viewed.iter_mut().for_each(|viewed| viewed.shown.release());
        let name = item.name().to_string();
        let fs: Arc<dyn Fs> = app.storages.clone();
        let state = app.state.clone();
        let (wanted, partner) = (self.shown_as, self.partner_of(&item));
        if !self.lane.start(app, move || looks::show(fs.as_ref(), &state, item, partner, wanted)) {
            app.state.log(Note::view_failed(&name, Failure::NoThread));
            app.refusals.because(Toast::NotOpened, Failure::NoThread);
            self.page = Page::List;
        }
    }

    fn look_at(&mut self, app: &App, item: Item) {
        self.asked = Some(item.clone());
        let is_awaited = self.pending.as_ref() == Some(&item);
        let name = item.name().to_string();
        // The job's thread reads the package.
        let needs_installer = !item.is_folder && kinds::is_package(&name);
        let open = app.installer_opener();
        let fs: Arc<dyn Fs> = app.storages.clone();
        let language = app.plat.icon_language();
        let job = move || {
            let installer = needs_installer.then(|| open().ok()).flatten();
            let means = looks::Means { installer: installer.as_deref(), language, is_thorough: is_awaited };
            looks::look(fs.as_ref(), &means, item)
        };
        if !self.lane.start(app, job) && is_awaited {
            self.pending = None;
            let image = |name: &str| Note::convert_failed(name, Failure::NoThread);
            app.state.log(awaited(&name, image, |name| Note::extract_failed(name, Failure::NoThread)));
            app.refusals.because(Toast::NotOpened, Failure::NoThread);
        }
    }

    /// Takes finished detail batches and launches the next visible-first batch.
    fn pump_details(&mut self, app: &App, now: Instant) {
        for _ in 0..INLINE_DETAILS_MAX {
            self.take_details();
            if !self.is_listed || self.opening().is_some() || app.state.is_writing() {
                break;
            }
            if !self.details_lane.is_free() {
                break;
            }
            if !self.fetch_details(app, now) {
                break;
            }
            if !self.details_lane.has_result() {
                break;
            }
        }
        self.take_details();
    }

    fn take_details(&mut self) {
        let Some(done) = self.details_lane.take() else { return };
        self.details_cancel = None;
        if done.generation != self.details_generation || done.folder != self.dir {
            return;
        }
        self.details.merge(done.found, done.wanted, &self.entries);
        self.apply_details();
        if self.layout.order.key == SortKey::Date {
            self.resort();
        }
    }

    fn fetch_details(&mut self, app: &App, now: Instant) -> bool {
        let wanted = self.layout.wanted();
        let viewport = self.viewport();
        let Some(asks) = self.details.missing_visible(&self.dir, &self.entries, wanted, viewport, &app.dirs, now)
        else {
            return false;
        };
        let generation = self.details_generation;
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let fs: Arc<dyn Fs> = app.storages.clone();
        let (state, dirs) = (app.state.clone(), app.dirs.clone());
        let folder = self.dir.clone();
        let job = move || {
            let pause = || give_way_until_cancelled(&state, &stop);
            let read = jobs::DetailRead {
                folder: &folder,
                wanted,
                dirs: &dirs,
                is_song: is_playable_name,
                cancel: &stop,
                give_way: &pause,
            };
            let found = jobs::read_details_cancellable(fs.as_ref(), asks, &read);
            DetailsDone { generation, folder, found, wanted }
        };
        if self.details_lane.start(app, job) {
            self.details_cancel = Some(cancel);
            true
        } else {
            self.details.fail(now);
            app.state.log(Note::date_failed(&self.dir, Failure::NoThread));
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use ui::model::{Key, Tab, Touch};
    use ui::pace::Pace;

    use crate::nav::tests::on;
    use crate::period::CURSOR_REST;
    use crate::whole::FsExt;

    fn pace_until(bench: &crate::tests::Bench) -> Option<Instant> {
        let Pace::Still { until, .. } = bench.nav.pace(&bench.app, &bench.view) else { panic!("Files is moving") };
        until
    }

    #[test]
    fn cursor_rest_deadline_clears_once_the_item_is_measured() {
        let mut bench = on("files-until-measured", Tab::Home);
        bench.app.sd.write_all("/alpha.txt", b"a").unwrap();
        bench.app.sd.write_all("/beta.txt", b"b").unwrap();
        bench.tap(Touch::Tab(Tab::Files));
        let start = Instant::now();
        bench.screens_at(start);
        assert_eq!(pace_until(&bench), Some(start + CURSOR_REST));
        let due = start + CURSOR_REST;
        bench.screens_at(due);
        assert_eq!(pace_until(&bench), None, "in-flight look drops the rest deadline");
        bench.screens_at(due + Duration::from_millis(20));
        assert_eq!(pace_until(&bench), None, "measured item keeps no rest deadline");
        bench.press(Key::Down);
        let moved = due + Duration::from_millis(40);
        bench.screens_at(moved);
        assert_eq!(pace_until(&bench), Some(moved + CURSOR_REST), "unread item starts a new rest");
        bench.press(Key::Up);
        bench.screens_at(moved + Duration::from_millis(20));
        assert_eq!(pace_until(&bench), None, "returning to measured item needs no rest");
    }
}
