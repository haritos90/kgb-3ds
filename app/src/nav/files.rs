//! The Files tab: the folder above, its controls below.

pub mod actions;
mod background;
pub mod card;
mod change;
pub mod chooser;
pub mod clash;
mod convert;
pub mod counting;
mod dump;
pub mod edit;
mod extract;
pub mod kinds;
mod lane;
mod listing;
mod looks;
mod manager;
mod panel;
pub(super) mod places;
pub mod prompts;
mod properties;
mod queue;
mod reading;
mod search;
mod storages;
mod text;
mod typing;
pub(super) mod view;
mod viewer;
mod watching;
mod weighing;
mod work;

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use server::card::{FOLDER_ENTRIES_MAX, dirs};
use server::config::Layout;
use server::file_type::{self, Action, Viewer};
use server::files::{Details, Recent};
use server::paths;
use server::platform::{Entry, SysInfo, Title};
use server::state::Queue;
use server::storage::Storage;
use ui::model::controls;
use ui::model::{Bottom, Key, Top};
use ui::screens::FILE_LIST_ROWS;

use self::background::Rest;
use self::counting::Counting;
use self::lane::Lane;
use self::listing::Listing;
use self::looks::{Item, Looks, Shown, ShownAs};
use self::manager::Manager;
use self::reading::Reading;
use self::storages::Shelf;
use self::watching::Watching;
pub use self::work::note_renames;
use super::{Ask, Effect, Frame, Keys, RowCursor, TextInput};
use crate::nav::lane::Lane as JobLane;
use crate::remote::Source;
use crate::view::Status;

/// The page of the tab on the touch screen.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    List,
    Actions {
        cursor: usize,
        from: Origin,
    },
    View {
        cursor: usize,
        from: Origin,
    },
    Properties {
        from: Origin,
    },
    /// The item under the cursor, alone on the top screen.
    Picture,
    /// The text file under the cursor, on the top screen.
    Text,
    /// The crash dump under the cursor, on the top screen.
    Dump,
    /// The text file being edited, with its keys below.
    Edit,
    /// The storages, above their tops.
    Storages,
    /// Where a cartridge image's CIA goes.
    Convert {
        cursor: usize,
    },
    /// The game card's own actions, over the storage list.
    Card {
        cursor: usize,
    },
}

/// Where Actions was opened from; B goes back there.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    List,
    Picture,
}

impl Origin {
    fn page(self) -> Page {
        match self {
            Origin::List => Page::List,
            Origin::Picture => Page::Picture,
        }
    }
}

impl Page {
    /// The picture is on screen, or is gone back to.
    fn keeps_picture(self) -> bool {
        let from = match self {
            Page::Picture => return true,
            Page::List
            | Page::Text
            | Page::Dump
            | Page::Edit
            | Page::Storages
            | Page::Convert { .. }
            | Page::Card { .. } => return false,
            Page::Actions { from, .. } | Page::View { from, .. } | Page::Properties { from } => from,
        };
        from == Origin::Picture
    }
}

/// The picture on the top screen and what it shows.
struct Viewed {
    item: Item,
    shown: Shown,
}

/// The charge when low for writing `size` bytes.
fn low(status: &Status, size: u64) -> Option<u8> {
    let info = SysInfo { battery: status.battery, is_charging: status.is_charging, ..SysInfo::default() };
    // The installer itself refuses a critical one.
    info.battery_low(size).filter(|_| info.battery_critical().is_none())
}

/// The install prompt, which offers to delete the files after.
fn ask_install(frame: &Frame, paths: Vec<String>, size: u64, skipped: Vec<String>, older: Option<String>) -> Effect {
    let (charge, counts) = (low(frame.status, size), Counting::start(frame.app, &paths));
    Effect::Ask(Ask::Install { paths, deletes_source: false, charge, skipped, older, counts })
}

pub struct State {
    /// The folder shown, once listed.
    dir: String,
    entries: Vec<Entry>,
    /// Where pictures sit in `entries`, in order.
    pictures: Vec<usize>,
    /// Whether `entries` hold a listing yet.
    is_listed: bool,
    /// The folder shown is listed again.
    is_stale: bool,
    /// The folder to open next.
    next: Option<String>,
    /// The folder being read.
    listing: Option<Listing>,
    file: RowCursor,
    page: Page,
    /// Marks, clipboard and typing.
    manager: Manager,
    search: search::Narrowed,
    layout: Layout,
    lane: Lane,
    details_lane: JobLane<lane::DetailsDone>,
    details_cancel: Option<Arc<AtomicBool>>,
    details_generation: u64,
    looks: Looks,
    details: Details,
    /// Details of folders left lately.
    recent: Recent,
    rest: Rest,
    /// The item last looked at; not asked again meanwhile.
    asked: Option<Item>,
    /// An archive whose Extract prompt waits for its look.
    pending: Option<Item>,
    /// The picture last asked for, and the one shown.
    viewing: Option<Item>,
    viewed: Option<Viewed>,
    /// How pictures meet the screens; Y switches it.
    shown_as: ShownAs,
    /// The name the cursor goes to after listing.
    select: Option<String>,
    /// The storage list and what it read.
    shelf: Shelf,
    /// The text file on the top screen.
    reading: Reading<text::Shown>,
    /// The crash dump on the top screen.
    dumping: Reading<dump::Shown>,
    /// The text file being read for the editor.
    opening: Reading<edit::Loaded>,
    /// The text file being edited.
    session: Option<edit::Session>,
    /// The delete shown on the top screen.
    watching: Option<Watching>,
    /// Card work waiting behind a long job.
    queue: Queue<queue::Queued>,
    /// The image the Convert page is for.
    converting: Option<convert::Converting>,
    /// SD card folders alone, for one to be chosen.
    is_choosing: bool,
    /// Off-thread rename, folder and file creations.
    entry_lanes: Vec<JobLane<change::EntryDone>>,
    /// Off-thread folder check for GoTo, Convert or chooser.
    folder_lane: JobLane<typing::FolderDone>,
    /// Moves on each new folder check; discards stale results.
    folder_turn: u32,
    /// Whose keys are handled now.
    pub source: Source,
}

impl State {
    /// Shown as `layout` until the View page changes it.
    pub fn new(layout: Layout) -> Box<State> {
        Box::new(State {
            dir: "/".into(),
            entries: Vec::new(),
            pictures: Vec::new(),
            is_listed: false,
            is_stale: false,
            next: Some("/".into()),
            listing: None,
            file: RowCursor::default(),
            page: Page::List,
            manager: Manager::default(),
            search: search::Narrowed::default(),
            layout,
            lane: Lane::default(),
            details_lane: JobLane::default(),
            details_cancel: None,
            details_generation: 0,
            looks: Looks::default(),
            details: Details::default(),
            recent: Recent::default(),
            rest: Rest::now(),
            asked: None,
            pending: None,
            viewing: None,
            viewed: None,
            shown_as: ShownAs::default(),
            select: None,
            shelf: Shelf::default(),
            reading: Reading::default(),
            dumping: Reading::default(),
            opening: Reading::default(),
            session: None,
            watching: None,
            queue: Queue::default(),
            converting: None,
            is_choosing: false,
            entry_lanes: Vec::new(),
            folder_lane: JobLane::default(),
            folder_turn: 0,
            source: Source::Console,
        })
    }

    pub fn layout(&self) -> Layout {
        self.layout
    }

    fn path_of(&self, name: &str) -> String {
        paths::join(&self.dir, name)
    }

    fn cursor_name(&self) -> Option<String> {
        self.entries.get(self.file.cursor()).map(|entry| entry.name.clone())
    }

    fn cursor_item(&self) -> Option<Item> {
        self.entries.get(self.file.cursor()).map(|entry| Item::new(&self.dir, entry))
    }

    /// Puts the cursor on `name` when it is listed.
    fn follow(&mut self, name: Option<String>) {
        if let Some(at) = name.and_then(|name| self.entries.iter().position(|entry| entry.name == name)) {
            self.file.jump(at, self.entries.len(), FILE_LIST_ROWS);
        }
    }

    /// Orders the list again; the cursor stays on its item.
    fn resort(&mut self) {
        let name = self.cursor_name();
        self.order_all();
        self.find_pictures();
        self.follow(name);
    }

    /// The ticked entries, else the one at the cursor.
    fn targets(&self, from: Origin) -> Vec<&Entry> {
        match from {
            Origin::List => self.manager.targets(&self.entries, self.file.cursor()),
            // Actions on a picture act on it alone.
            Origin::Picture => self.entries.get(self.file.cursor()).into_iter().collect(),
        }
    }

    /// Lists again and forgets what was learnt.
    fn refresh(&mut self) {
        self.cancel_details();
        self.reload();
        self.looks.forget();
        self.details.clear();
        self.asked = None;
    }

    pub fn input(&mut self, frame: &Frame, keys: &Keys) -> Effect {
        // A key meant for a page just closed does nothing.
        if !self.keeps_page(frame) {
            return Effect::None;
        }
        if self.is_watching() {
            return self.watching_input(keys);
        }
        // While a folder opens, B cancels and other keys wait.
        if self.opening().is_some() {
            if keys.is_pressed(Key::B) {
                self.cancel_listing();
            }
            return Effect::None;
        }
        if self.page == Page::Storages {
            return self.shelf_input(frame, keys);
        }
        match self.page {
            Page::List => return self.list_input(frame, keys),
            Page::Card { cursor } => return self.card_input(frame, keys, cursor),
            Page::Actions { cursor, from } => return self.actions_input(frame, keys, cursor, from),
            Page::Convert { cursor } => return self.convert_input(frame, keys, cursor),
            Page::View { cursor, from } => self.view_input(keys, cursor, from),
            Page::Properties { from } if keys.is_pressed(Key::B) => self.page = from.page(),
            Page::Properties { .. } | Page::Storages => {}
            Page::Picture => self.picture_input(keys),
            Page::Text => return self.text_input(frame, keys),
            Page::Dump => self.dump_input(keys),
            Page::Edit => return self.edit_input(frame, keys),
        }
        Effect::None
    }

    /// The pad moves by rows and pages; buttons act.
    fn list_input(&mut self, frame: &Frame, keys: &Keys) -> Effect {
        let total = self.entries.len();
        self.file.step(keys.up_down, total, FILE_LIST_ROWS);
        self.file.page(keys.side, total, FILE_LIST_ROWS);
        if keys.is_pressed(Key::B) {
            if !self.clear_search() {
                self.go_up(frame);
            }
        } else if keys.is_search {
            return self.search_touched();
        } else if keys.is_chord {
            return self.ask_search();
        } else if keys.is_pressed(controls::files::OPTIONS.key) {
            self.page = Page::Actions { cursor: 0, from: Origin::List };
        } else if keys.is_pressed(controls::files::VIEW.key) {
            self.page = Page::View { cursor: 0, from: Origin::List };
        } else if keys.is_pressed(controls::files::SELECT.key) {
            self.manager.toggle(&self.entries, self.file.cursor());
        } else if keys.is_pressed(controls::files::PRIMARY) {
            return self.primary(frame);
        }
        Effect::None
    }

    /// What A does, by the type of item.
    fn primary(&mut self, frame: &Frame) -> Effect {
        let Some(entry) = self.entries.get(self.file.cursor()).cloned() else { return Effect::None };
        let path = self.path_of(&entry.name);
        let viewer = file_type::of(&entry.name).and_then(|known| known.viewer);
        match kinds::action(&entry) {
            Some(Action::Open) if entry.is_folder => self.open_folder(path),
            Some(Action::Open) => match viewer {
                Some(Viewer::Picture) => self.page = Page::Picture,
                Some(Viewer::Text) => self.read_text(Item::new(&self.dir, &entry)),
                Some(Viewer::Dump) => self.read_dump(Item::new(&self.dir, &entry)),
                Some(Viewer::Archive(_)) | None => {}
            },
            Some(Action::Extract) if !self.is_read_only() => return self.extract(frame, Item::new(&self.dir, &entry)),
            Some(Action::Install) if kinds::is_package(&entry.name) && self.installs_here() => {
                let titles = frame.app.plat.titles_now().unwrap_or_default();
                let older = self.older_than_installed(&titles, &entry);
                return ask_install(frame, vec![path], entry.size, Vec::new(), older);
            }
            Some(Action::CopyTo) if kinds::is_homebrew(&entry.name) && self.places_homebrew() => {
                work::place(frame.app, path);
            }
            Some(Action::CopyTo) if self.ds_target(&entry).is_some() => work::copy_ds(frame.app, path),
            Some(Action::Convert) if self.installs_here() => return self.convert(Item::new(&self.dir, &entry)),
            Some(Action::Play) if self.installs_here() => return self.play_audio(&entry.name),
            Some(Action::Install | Action::CopyTo | Action::Extract | Action::Convert | Action::Play) | None => {}
        }
        Effect::None
    }

    /// Builds a sibling audio queue in memory without disk I/O.
    fn play_audio(&self, selected: &str) -> Effect {
        let files: Vec<(String, u64, u64)> = self
            .listed()
            .iter()
            .filter(|entry| {
                !entry.is_folder
                    && kinds::is_playable_audio(&entry.name)
                    && (!entry.is_concealed() || entry.name == selected)
            })
            .map(|entry| (entry.name.clone(), entry.size, entry.mtime.unwrap_or(0)))
            .collect();
        let Some(first) = files.iter().position(|(name, _, _)| name == selected) else {
            return Effect::None;
        };
        Effect::PlayAudio { folder: self.dir.clone(), files, first }
    }

    /// Unticks the items at `paths`, once acted on.
    pub fn unmark(&mut self, paths: &[String]) {
        for path in paths {
            self.manager.marked.remove(paths::name(path));
        }
    }

    /// Whether the storage list stays above the page.
    fn is_on_shelf(&self) -> bool {
        matches!(self.page, Page::Storages | Page::Card { .. })
    }

    /// Whether packages here can be installed.
    fn installs_here(&self) -> bool {
        Storage::of(&self.dir) == Some(Storage::Sd)
    }

    /// Whether nothing in the folder shown may change.
    fn is_read_only(&self) -> bool {
        Storage::of(&self.dir).is_some_and(Storage::is_read_only)
    }

    /// Whether a `.3dsx` here may be copied into `/3ds`.
    fn places_homebrew(&self) -> bool {
        let is_placed = self.dir == dirs::HOMEBREW || paths::is_inside(dirs::HOMEBREW, &self.dir);
        self.installs_here() && !is_placed
    }

    /// Opens the folder holding `path`, the cursor on it.
    pub fn show(&mut self, path: &str) {
        self.open_folder(paths::parent(path).to_string());
        self.select = Some(paths::name(path).to_string());
    }

    /// Whether a full-screen picture hides the status bar.
    pub fn is_viewing_picture(&self) -> bool {
        self.listing_top().is_none()
            && self.watching_top().is_none()
            && self.viewed.is_some()
            && self.page.keeps_picture()
    }

    pub fn top(&self, frame: &Frame) -> Top {
        if let Some(top) = self.listing_top().or_else(|| self.watching_top()) {
            return top;
        }
        match &self.viewed {
            Some(viewed) if self.page.keeps_picture() => Top::Picture(viewed.shown.on_top()),
            _ if self.is_on_shelf() => Top::Files(self.shelf_list(frame)),
            _ if self.page == Page::Text => self.text_top(),
            _ if self.page == Page::Dump => self.dump_top(),
            _ if self.page == Page::Edit => self.edit_top(frame),
            _ => Top::Files(self.list(frame)),
        }
    }

    /// `titles` are the installed ones, for a package's facts.
    pub fn bottom(&self, frame: &Frame, titles: &[Title]) -> Bottom {
        if let Some(bottom) = self.listing_bottom().or_else(|| self.watching_bottom()) {
            return bottom;
        }
        match self.page {
            Page::List => Bottom::FilePanel(self.panel(frame, titles)),
            Page::Actions { cursor, from } => self.actions_bottom(frame, cursor, from),
            Page::View { cursor, .. } => self.view_bottom(cursor),
            Page::Properties { from } => self.properties_bottom(frame, titles, from),
            Page::Picture => self.picture_bottom(),
            Page::Text => self.text_bottom(),
            Page::Dump => self.dump_bottom(frame),
            Page::Edit => self.edit_bottom(frame, titles),
            Page::Storages => Bottom::FilePanel(self.shelf_panel(frame)),
            Page::Card { cursor } => card::bottom(frame.app, cursor),
            Page::Convert { cursor } => {
                self.convert_bottom(cursor).unwrap_or_else(|| Bottom::FilePanel(self.panel(frame, titles)))
            }
        }
    }
}
