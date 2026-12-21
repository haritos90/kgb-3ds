//! A file read off-thread for a page on top.

use std::sync::Arc;

use server::failure::Failure;
use server::platform::Fs;
use server::state::Note;
use server::toast::Toast;
use ui::model::{Key, Window};

use super::looks::Item;
use super::prompts::Blocked;
use super::{Ask, Keys, Page, State};
use crate::app::App;
use crate::nav::lane::Lane;

/// Reads a file's contents for its page.
pub type Reader<T> = fn(&dyn Fs, &server::state::State, &Item) -> Result<T, Blocked>;

/// What reading one file gave, or why it cannot show.
struct Read<T> {
    item: Item,
    shown: Result<T, Blocked>,
}

/// Whether a reading page stays open.
pub enum Step {
    Stay,
    /// Back to the list, showing why when there is one.
    Leave(Option<Ask>),
}

/// Reads one file at a time for its page.
pub struct Reading<T> {
    lane: Lane<Read<T>>,
    /// The file to show until it is read.
    wanted: Option<Item>,
    /// Its read has begun.
    is_started: bool,
    read: Option<Read<T>>,
    /// Pixels scrolled.
    offset: i32,
}

impl<T> Default for Reading<T> {
    fn default() -> Reading<T> {
        Reading { lane: Lane::default(), wanted: None, is_started: false, read: None, offset: 0 }
    }
}

impl<T: Send + 'static> Reading<T> {
    pub fn shown(&self) -> Option<&T> {
        self.read.as_ref().and_then(|read| read.shown.as_ref().ok())
    }

    pub fn shown_mut(&mut self) -> Option<&mut T> {
        self.read.as_mut().and_then(|read| read.shown.as_mut().ok())
    }

    /// Scrolls to `offset` pixels, as another view left it.
    pub fn scroll_to(&mut self, offset: i32) {
        self.offset = offset;
    }

    /// The file shown, and the one being read.
    pub fn items(&self) -> impl Iterator<Item = &Item> {
        self.read.iter().map(|read| &read.item).chain(&self.wanted)
    }

    /// Whether a read has finished.
    pub fn is_read(&self) -> bool {
        self.read.is_some()
    }

    /// Shows `item` from its top once read.
    pub fn open(&mut self, item: Item) {
        self.offset = 0;
        if self.read.as_ref().is_none_or(|read| read.item != item) {
            self.read = None;
            self.wanted = Some(item);
            self.is_started = false;
        }
    }

    /// The file as read, handed over for good.
    pub fn take(&mut self) -> Option<T> {
        self.read.take().and_then(|read| read.shown.ok())
    }

    /// Frees the contents; a read still running is dropped.
    pub fn close(&mut self) {
        self.wanted = None;
        self.read = None;
    }

    /// Keeps the wanted file's read; why it cannot show.
    fn keep(&mut self, read: Read<T>) -> Option<Ask> {
        if self.wanted.as_ref() != Some(&read.item) {
            return None;
        }
        self.wanted = None;
        match read.shown {
            Ok(shown) => {
                self.read = Some(Read { item: read.item, shown: Ok(shown) });
                None
            }
            Err(why) => Some(Ask::Blocked { name: read.item.name().to_string(), why }),
        }
    }

    /// Takes a finished read and starts the wanted one.
    pub fn advance(&mut self, app: &App, is_open: bool, read: Reader<T>) -> Step {
        let done = self.lane.take().filter(|_| is_open);
        if !is_open {
            self.close();
        }
        if let Some(ask) = done.and_then(|done| self.keep(done)) {
            self.close();
            return Step::Leave(Some(ask));
        }
        let Some(item) = self.wanted.clone().filter(|_| !self.is_started && self.lane.is_free()) else {
            return Step::Stay;
        };
        let name = item.name().to_string();
        let (fs, state): (Arc<dyn Fs>, _) = (app.storages.clone(), app.state.clone());
        self.is_started = self.lane.start(app, move || Read { shown: read(fs.as_ref(), &state, &item), item });
        if self.is_started {
            return Step::Stay;
        }
        app.state.log(Note::view_failed(&name, Failure::NoThread));
        app.refusals.because(Toast::NotOpened, Failure::NoThread);
        self.close();
        Step::Leave(None)
    }

    /// The pixels scrolled, within `total` rows.
    pub fn scrolled(&self, window: Window, total: usize) -> i32 {
        window.clamp(self.offset, total)
    }

    /// B leaves; Up, Down step rows, Left, Right pages.
    pub fn input(&mut self, keys: &Keys, window: Window, total: usize) -> Step {
        if keys.is_pressed(Key::B) {
            self.close();
            return Step::Leave(None);
        }
        let by = (keys.up_down + keys.side * window.rows as i32) * window.pitch;
        if by != 0 {
            // Keys land on whole rows.
            let near = (self.scrolled(window, total) + window.pitch / 2) / window.pitch * window.pitch;
            self.offset = window.clamp(near + by, total);
        } else if let Some(offset) = keys.scroll {
            self.offset = window.clamp(offset, total);
        }
        Step::Stay
    }
}

impl State {
    /// Goes back to the list when a reading page leaves.
    pub(super) fn take_step(&mut self, step: Step) -> Option<Ask> {
        match step {
            Step::Stay => None,
            Step::Leave(ask) => {
                self.page = Page::List;
                ask
            }
        }
    }
}
