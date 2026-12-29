//! The Options grid, the same for every item.

use server::ds;
use server::file_type::{self, Viewer};
use server::files::Weight;
use server::paths::{self, MAX_NAME_UNITS};
use server::platform::{Entry, Title};
use server::retroarch::system::{self, System};
use server::storage::{Change, OnClash, Storage};
use server::undo::{self, Kind};
use ui::Label;
use ui::model::{Bottom, Cell, Grid, Key, LineField};
use ui::screens::{self, NameRoom};

use super::change::refuses_secret;
use super::clash::pasting;
use super::looks::{Found, Item};
use super::manager::{Clipboard, Typing};
use super::prompts::{Undone, Unweighed};
use super::retro_install::{self, RetroTarget};
use super::{Ask, Effect, Frame, Keys, Origin, Page, State, kinds};
use crate::nav::nand;
use crate::nav::titles::Launch;

use crate::language;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Copy,
    Move,
    Paste,
    Rename,
    Delete,
    Properties,
    Open,
    Install,
    Extract,
    New,
    GoTo,
    Refresh,
    SelectAll,
    UnselectAll,
    Undo,
    Edit,
}

/// Two columns, row by row.
const ACTIONS: [Action; 16] = [
    Action::Properties,
    Action::Open,
    Action::Copy,
    Action::Move,
    Action::Delete,
    Action::Paste,
    Action::Install,
    Action::Extract,
    Action::Rename,
    Action::New,
    Action::GoTo,
    Action::Refresh,
    Action::SelectAll,
    Action::UnselectAll,
    Action::Undo,
    Action::Edit,
];
const COLUMNS: usize = 2;

impl Action {
    /// Whether it writes where it acts; a read-only folder refuses.
    fn writes(self) -> bool {
        matches!(
            self,
            Action::Move
                | Action::Delete
                | Action::Paste
                | Action::Rename
                | Action::New
                | Action::Extract
                | Action::Undo
                | Action::Edit
        )
    }

    /// Whether it asks a further question.
    fn opens_more(self, scope: &Scope) -> bool {
        match self {
            Action::Install => !scope.copies() && !scope.installs_retro(),
            _ => matches!(self, Action::Extract | Action::New),
        }
    }

    fn label(self, scope: &Scope) -> &'static str {
        language::text(match self {
            Action::Copy => Label::ActionCopy,
            Action::Move => Label::ActionMove,
            Action::Paste => Label::ActionPaste,
            Action::Rename => Label::ActionRename,
            Action::Delete => Label::ActionDelete,
            Action::Properties => Label::ActionProperties,
            Action::Open if scope.launches() => Label::ActionLaunch,
            Action::Open if scope.sole == Some(Sole::Audio { is_playing: true }) => Label::ActionPlaying,
            Action::Open if matches!(scope.sole, Some(Sole::Audio { .. })) => Label::ActionPlay,
            Action::Open => Label::ActionOpen,
            Action::Install if scope.is_homebrew() => Label::ActionCopyTo3ds,
            Action::Install if scope.copies() => Label::ActionCopyTo,
            Action::Install => Label::ActionInstall,
            Action::Extract if scope.sole == Some(Sole::Image) => Label::ActionConvert,
            Action::Extract => Label::ActionExtract,
            Action::New => Label::ActionNew,
            Action::GoTo => Label::ActionGoTo,
            Action::Refresh => Label::ActionRefresh,
            Action::SelectAll => Label::ActionSelectAll,
            Action::UnselectAll => Label::ActionUnselectAll,
            Action::Undo => Label::ActionUndo,
            Action::Edit => Label::ActionEdit,
        })
    }
}

/// Where `action` sits in the grid.
pub fn position(action: Action) -> usize {
    ACTIONS.iter().position(|each| *each == action).unwrap_or(0)
}

/// Moves a grid cursor, wrapping within rows and columns.
pub fn step(cursor: usize, total: usize, columns: usize, down: i32, right: i32) -> usize {
    let (total, columns) = (total.max(1), columns.max(1));
    let rows = total.div_ceil(columns) as i32;
    let row = ((cursor / columns) as i32 + down).rem_euclid(rows) as usize;
    let column = ((cursor % columns) as i32 + right).rem_euclid(columns as i32) as usize;
    (row * columns + column).min(total - 1)
}

fn is_package(entry: &Entry) -> bool {
    !entry.is_folder && kinds::is_package(&entry.name)
}

/// The one target, by what it allows.
#[derive(Clone, PartialEq, Eq)]
enum Sole {
    /// A `.3dsx`, and whether it may be copied or launched.
    Homebrew {
        is_placeable: bool,
        is_on_sd: bool,
    },
    /// A game file or save, and its allowed folder.
    Ds {
        folder: Option<String>,
        /// A DS game on the SD card.
        starts: bool,
    },
    /// An older system's game on the SD card.
    Retro(Option<RetroTarget>),
    Archive,
    /// A cartridge image, where it may be converted.
    Image,
    /// A folder, picture, text or dump, opened from the list.
    Openable,
    /// A playable audio file on the SD card.
    Audio {
        is_playing: bool,
    },
    Other,
}

/// What the targets and the folder allow.
struct Scope {
    targets: usize,
    packages: usize,
    sole: Option<Sole>,
    has_clipboard: bool,
    marked: usize,
    total: usize,
    /// The folder is on a read-only storage.
    is_read_only: bool,
    /// The undo space is on; the folder is the card's.
    can_undo: bool,
    /// Targets the editor opens: text files.
    texts: usize,
}

impl Scope {
    fn is_homebrew(&self) -> bool {
        matches!(self.sole, Some(Sole::Homebrew { .. }))
    }

    /// Whether Open launches the one `.3dsx` or game.
    fn launches(&self) -> bool {
        matches!(
            self.sole,
            Some(Sole::Homebrew { is_on_sd: true, .. } | Sole::Ds { starts: true, .. } | Sole::Retro(_))
        )
    }

    /// Whether Install copies the one target into its folder.
    fn copies(&self) -> bool {
        matches!(self.sole, Some(Sole::Homebrew { .. } | Sole::Ds { .. } | Sole::Retro(Some(RetroTarget::Folder(_)))))
    }

    /// Whether Install acts on a lone retro ROM.
    fn installs_retro(&self) -> bool {
        matches!(self.sole, Some(Sole::Retro(Some(_))))
    }

    /// Value shown in the Install cell for one game.
    fn install_value(&self) -> String {
        match &self.sole {
            Some(Sole::Ds { folder: Some(folder), .. } | Sole::Retro(Some(RetroTarget::Folder(folder)))) => {
                folder.clone()
            }
            Some(Sole::Retro(Some(RetroTarget::HomeMenu))) => language::string(Label::FlagHomeMenu),
            _ => String::new(),
        }
    }

    /// A write the read-only folder refuses.
    fn refuses(&self, action: Action) -> bool {
        self.is_read_only && action.writes()
    }

    fn allows(&self, action: Action) -> bool {
        if self.refuses(action) {
            return false;
        }
        match action {
            Action::Copy | Action::Move | Action::Delete | Action::Properties => self.targets > 0,
            Action::Paste => self.has_clipboard,
            Action::Rename => self.targets == 1,
            Action::Open => matches!(self.sole, Some(Sole::Openable | Sole::Audio { .. })) || self.launches(),
            Action::Install => {
                self.packages > 0
                    || matches!(self.sole, Some(Sole::Homebrew { is_placeable: true, .. }))
                    || matches!(self.sole, Some(Sole::Ds { folder: Some(_), .. }))
                    || self.installs_retro()
            }
            Action::Extract => matches!(self.sole, Some(Sole::Archive | Sole::Image)),
            Action::New | Action::GoTo | Action::Refresh => true,
            Action::SelectAll => self.marked < self.total,
            Action::UnselectAll => self.marked > 0,
            Action::Undo => self.can_undo,
            Action::Edit => self.targets == 1 && self.texts == 1,
        }
    }
}

impl State {
    /// Whether `entry` is an older system's game a core starts.
    fn is_retro(&self, entry: &Entry) -> bool {
        let path = paths::join(&self.dir, &entry.name);
        let look = || self.looks.get(&Item::new(&self.dir, entry)).map(|look| &look.found);
        // An ending text shares waits until the file is read.
        let is_game = || !system::is_shared(&path) || matches!(look(), Some(Found::Game));
        !entry.is_folder && !entry.is_concealed() && System::of(&path).is_some() && is_game()
    }

    /// Where a game file here goes; none when already there.
    pub(super) fn ds_target(&self, entry: &Entry) -> Option<String> {
        if entry.is_folder || !self.installs_here() {
            return None;
        }
        let found = match self.looks.get(&Item::new(&self.dir, entry)).map(|look| &look.found) {
            Some(Found::Ds(folder)) => folder.clone(),
            _ => None,
        };
        found.filter(|folder| !ds::holds(folder, &self.dir))
    }

    fn scope(&self, frame: &Frame, titles: Option<&[Title]>, from: Origin) -> Scope {
        let targets = self.targets(from);
        let sole = |one: &Entry| match kinds::action(one) {
            _ if self.installs_here() && self.is_retro(one) => {
                Sole::Retro(retro_install::target_for(frame.app, &self.dir, one, titles))
            }
            Some(file_type::Action::CopyTo) if kinds::is_homebrew(&one.name) => {
                Sole::Homebrew { is_placeable: self.places_homebrew(), is_on_sd: self.installs_here() }
            }
            Some(file_type::Action::CopyTo) => {
                Sole::Ds { folder: self.ds_target(one), starts: self.installs_here() && kinds::is_ds_game(&one.name) }
            }
            Some(file_type::Action::Extract) => Sole::Archive,
            Some(file_type::Action::Convert) if self.installs_here() => Sole::Image,
            Some(file_type::Action::Open) if from == Origin::List => Sole::Openable,
            Some(file_type::Action::Play) if from == Origin::List && self.installs_here() => {
                let path = self.path_of(&one.name);
                let is_playing = frame.app.music.live_path().as_deref().is_some_and(|live| paths::is_same(live, &path));
                Sole::Audio { is_playing }
            }
            _ => Sole::Other,
        };
        let here = self.installs_here();
        let is_text = |one: &Entry| {
            !one.is_folder && matches!(file_type::of(&one.name).and_then(|known| known.viewer), Some(Viewer::Text))
        };
        Scope {
            targets: targets.len(),
            packages: if here { targets.iter().filter(|entry| is_package(entry)).count() } else { 0 },
            sole: if let [one] = targets.as_slice() { Some(sole(one)) } else { None },
            has_clipboard: self.manager.clipboard.is_some(),
            marked: self.manager.marked.len(),
            total: self.entries.len(),
            is_read_only: self.is_read_only(),
            can_undo: undo::limit(&frame.settings) > 0 && Storage::of(&self.dir) == Some(Storage::Sd),
            texts: targets.iter().filter(|one| is_text(one)).count(),
        }
    }

    fn value(&self, action: Action, scope: &Scope) -> String {
        match action {
            // A greyed write names why.
            _ if scope.refuses(action) => language::string(Label::FilesReadOnly),
            Action::Paste => self.manager.clipboard.as_ref().map_or_default(Clipboard::label),
            Action::Install if scope.packages > 1 => kinds::packages(scope.packages as u64),
            Action::Install => scope.install_value(),
            _ => String::new(),
        }
    }

    /// Pad moves; A or a tap chooses an enabled cell.
    pub(super) fn actions_input(&mut self, frame: &Frame, keys: &Keys, cursor: usize, from: Origin) -> Effect {
        if keys.is_pressed(Key::B) {
            self.page = from.page();
            return Effect::None;
        }
        let cursor = step(cursor, ACTIONS.len(), COLUMNS, keys.up_down, keys.side);
        self.page = Page::Actions { cursor, from };
        let scope = self.scope(frame, None, from);
        let is_open = |i: &usize| ACTIONS.get(*i).is_some_and(|action| scope.allows(*action));
        let chosen = keys.row.filter(is_open).or(keys.is_pressed(Key::A).then_some(cursor).filter(is_open));
        let Some(i) = chosen else { return Effect::None };
        self.page = Page::Actions { cursor: i, from };
        self.act(frame, ACTIONS[i], from)
    }

    /// The question before `targets`, at `paths`, go.
    fn ask_delete(&mut self, frame: &Frame, targets: &[Entry], paths: Vec<String>) -> Ask {
        let folders = targets.iter().filter(|entry| entry.is_folder).count();
        let bytes = targets.iter().filter(|entry| !entry.is_folder).map(|entry| entry.size).sum();
        let count = targets.len() as u64;
        let measured = self.weight_of(&paths);
        let weight = measured.unwrap_or(Weight { bytes, items: count });
        let item =
            |(entry, path): (&Entry, &String)| undo::Item::stored(Kind::Deleted, path, entry.is_folder, entry.size);
        let (room, items) = (frame.undo_room(), targets.iter().zip(&paths).map(item).collect::<Vec<_>>());
        let undone = Undone::of(room, items.clone(), measured);
        // Only a light weight betters what the question says.
        let is_waiting = measured.is_none() && undone != Undone::of(room, items.clone(), Some(Weight::default()));
        let unweighed =
            is_waiting.then(|| Unweighed { weighing: self.weigh(frame.app, targets, paths.clone()), items, room });
        let may_start = targets.iter().zip(&paths).any(|(entry, path)| entry.is_folder || kinds::is_game_file(path));
        let icons = nand::icons_now(frame.app, &paths).or((!may_start).then_some(0));
        Ask::Delete { paths, folders, weight, undone, unweighed, icons }
    }

    fn act(&mut self, frame: &Frame, action: Action, from: Origin) -> Effect {
        let targets: Vec<Entry> = self.targets(from).into_iter().cloned().collect();
        let paths: Vec<String> = targets.iter().map(|entry| self.path_of(&entry.name)).collect();
        let stay = Page::Actions { cursor: position(action), from };
        self.page = Page::List;
        match action {
            Action::Copy | Action::Move => {
                let is_moving = action == Action::Move;
                // Refused now, no clipboard is left to paste.
                if !refuses_secret(frame.app, &pasting(paths.clone(), self.dir.clone(), is_moving, OnClash::Fail)) {
                    let is_folder = targets.iter().map(|entry| entry.is_folder).collect();
                    self.manager.clipboard = Some(Clipboard { paths, is_folder, is_moving });
                    self.manager.marked.clear();
                }
            }
            // Kept until the paste runs, should a prompt be cancelled.
            Action::Paste => return self.paste_here(frame.app).map_or(Effect::None, Effect::Ask),
            Action::Rename => {
                if let ([entry], [path]) = (targets.as_slice(), paths.as_slice())
                    && !refuses_secret(frame.app, &Change::Rename { from: path.clone(), to: path.clone() })
                {
                    let line = if entry.is_folder { LineField::new } else { LineField::file };
                    let line = line(&entry.name, language::text(Label::KeyboardName), MAX_NAME_UNITS);
                    return self.type_for(Typing::Rename(path.clone()), line);
                }
            }
            Action::Delete => return Effect::Ask(self.ask_delete(frame, &targets, paths)),
            Action::Properties => {
                self.page = Page::Properties { from };
                self.measure(frame.app, &targets, paths);
            }
            Action::Open
                if let [path] = paths.as_slice()
                    && kinds::is_homebrew(path) =>
            {
                return Launch::homebrew(frame.app, path, paths::name(path).to_string(), None);
            }
            Action::Open
                if let [path] = paths.as_slice()
                    && kinds::is_ds_game(path) =>
            {
                return Launch::ds_file(frame.app, path);
            }
            Action::Open
                if let ([entry], [path]) = (targets.as_slice(), paths.as_slice())
                    && self.installs_here()
                    && self.is_retro(entry) =>
            {
                return Launch::retro_file(frame.app, path);
            }
            Action::Open => {
                self.follow(targets.first().map(|entry| entry.name.clone()));
                return self.primary(frame);
            }
            Action::Install => return self.install(frame, &targets, &paths),
            Action::Extract => {
                if let Some(entry) = targets.first() {
                    let item = Item::new(&self.dir, entry);
                    return if kinds::needs_conversion(&entry.name) {
                        self.convert(item)
                    } else {
                        self.extract(frame, item)
                    };
                }
            }
            Action::New => return Effect::Ask(Ask::New { folder: self.dir.clone() }),
            Action::GoTo => {
                let folder = self.dir.clone();
                return self.type_folder(Typing::GoTo, &folder);
            }
            Action::Refresh => self.refresh(),
            Action::SelectAll => {
                self.manager.marked = self.entries.iter().map(|entry| entry.name.clone()).collect();
                self.page = stay;
            }
            Action::UnselectAll => {
                self.manager.marked.clear();
                self.page = stay;
            }
            Action::Undo => crate::undo::restore_in(frame.app, self.dir.clone()),
            Action::Edit => {
                if let Some(entry) = targets.first()
                    && let Some(ask) = self.begin_edit(frame.app, Item::new(&self.dir, entry))
                {
                    return Effect::Ask(ask);
                }
            }
        }
        Effect::None
    }

    /// Installs packages; places a lone `.3dsx`, DS or retro file.
    fn install(&mut self, frame: &Frame, targets: &[Entry], paths: &[String]) -> Effect {
        if let ([entry], [path]) = (targets, paths)
            && !entry.is_folder
        {
            let handled = (self.installs_here()
                && self.is_retro(entry)
                && retro_install::try_install(frame.app, &self.dir, entry, path))
                || if kinds::is_homebrew(&entry.name) {
                    super::work::place(frame.app, path.clone());
                    true
                } else if self.ds_target(entry).is_some() {
                    super::work::copy_ds(frame.app, path.clone());
                    true
                } else {
                    false
                };
            if handled {
                self.unmark(paths);
                return Effect::None;
            }
        }
        let chosen = targets.iter().zip(paths).filter(|(entry, _)| is_package(entry));
        let packages: Vec<String> = chosen.map(|(_, path)| path.clone()).collect();
        let size = targets.iter().filter(|entry| is_package(entry)).map(|entry| entry.size).sum();
        let skipped: Vec<String> =
            targets.iter().filter(|entry| !is_package(entry)).map(|entry| entry.name.clone()).collect();
        let titles = frame.app.plat.titles_now().unwrap_or_default();
        let older = targets.iter().find_map(|entry| self.older_than_installed(&titles, entry));
        super::ask_install(frame, packages, size, skipped, older)
    }

    pub(super) fn actions_bottom(&self, frame: &Frame, titles: &[Title], cursor: usize, from: Origin) -> Bottom {
        let scope = self.scope(frame, Some(titles), from);
        let note = match (from, self.manager.marked.len()) {
            (Origin::List, 0) | (Origin::Picture, _) => self
                .entries
                .get(self.file.cursor())
                .map_or_default(|entry| screens::file_name(&entry.name, NameRoom::Note)),
            (Origin::List, marked) => language::fill(Label::FilesSelected, &[&language::count(marked as u64)]),
        };
        let cell = |action: &Action| Cell {
            label: action.label(&scope).to_string(),
            value: self.value(*action, &scope),
            is_enabled: scope.allows(*action),
            is_current: false,
            opens_more: action.opens_more(&scope),
            switch: None,
        };
        let cells = ACTIONS.iter().map(cell).collect();
        Bottom::Grid(Grid { title: language::string(Label::HeadOptions), note, columns: COLUMNS, cells, cursor })
    }
}

#[cfg(test)]
mod tests;
