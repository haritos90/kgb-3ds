//! A game's save data pages, its backups read aside.

use std::io;
use std::time::Instant;

use server::failure::Failure;
use server::paths;
use server::platform::Worker;
use server::saves::{self, Backup};
use server::state::Note;
use server::storage::Storage;
use server::storage::saves::{Game, games};
use ui::Label;
use ui::model::{Bottom, Command, Fact, Icon, Key, Line, Menu, MenuRow, Opens, Place, Prompt, Tone};
use ui::screens::MENU_WINDOW;

use super::panel::PENDING;
use super::{Page, State};
use crate::app::App;
use crate::language;
use crate::nav::lane::Lane;
use crate::nav::{Ask, Effect, Frame, Keys};
use crate::period::RETRY_PAUSE;

#[cfg(test)]
mod tests;

/// The Save data page's rows, top to bottom.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Row {
    BackUp,
    /// Leads to the backups, with their count.
    Restore,
    ShowInFiles,
}

const ROWS: [Row; 3] = [Row::BackUp, Row::Restore, Row::ShowInFiles];

/// A game's backups, once read.
struct Read {
    game: u64,
    backups: Vec<Backup>,
}

/// A restore to ask about, named for its prompt.
pub struct Restore {
    game: Game,
    backup: Backup,
    /// When the backup was made, as the settings write it.
    made: String,
    icon: Option<Icon>,
}

impl Restore {
    #[cfg(test)]
    pub(in crate::nav) fn for_hint_test() -> Restore {
        let game = Game { id: 0, name: String::new(), folder: String::new() };
        let backup = Backup { path: String::new(), made: 0, bytes: 0, info: None };
        Restore { game, backup, made: String::new(), icon: None }
    }

    pub fn prompt(&self) -> Prompt {
        let fact = |label, value| Fact { label: language::string(label), value, tone: Tone::Plain, mark: None };
        let facts =
            vec![fact(Label::FactBackup, self.made.clone()), fact(Label::FactSize, language::size(self.backup.bytes))];
        Prompt {
            title_warning: None,
            subtitle: String::new(),
            title: language::string(Label::PromptRestoreTitle),
            name: self.game.name.clone(),
            lines: vec![
                Line::new(language::string(Label::PromptRestoreReplaces), Tone::Warn),
                Line::new(language::string(Label::PromptRestoreKept), Tone::Muted),
            ],
            cancel: Command::new(Key::B, language::string(Label::ButtonKeep)),
            facts,
            choices: Vec::new(),
            cursor: 0,
            alternative: None,
            icon: self.icon.clone(),
            confirm: Some(Command::new(Key::A, language::string(Label::ButtonRestore))),
            is_dangerous: true,
            hint: String::new(),
        }
    }
}

#[derive(Default)]
pub struct Backups {
    /// The game the pages act on, set as they open.
    game: Option<Game>,
    lane: Lane<Read>,
    known: Option<Read>,
    /// A job ended since the list was read.
    is_stale: bool,
    /// The earliest the next reading starts.
    pause: Option<Instant>,
    /// The back up or restore running; failures are logged.
    job: Lane<io::Result<Backup>>,
    row: Place,
    backup: Place,
}

impl Backups {
    pub fn game_id(&self) -> Option<u64> {
        self.game.as_ref().map(|game| game.id)
    }

    /// The game's backups, newest first, once read.
    fn listed(&self) -> Option<&[Backup]> {
        let known = self.known.as_ref().filter(|read| Some(read.game) == self.game_id());
        known.map(|read| read.backups.as_slice())
    }

    fn has_backups(&self) -> bool {
        self.listed().is_some_and(|listed| !listed.is_empty())
    }

    /// No back up or restore runs.
    fn is_idle(&self) -> bool {
        self.job.is_free()
    }

    /// Takes ended work; reads the backups while `is_wanted`.
    pub fn prepare(&mut self, app: &App, is_wanted: bool) {
        self.is_stale |= self.job.take().is_some();
        if let Some(read) = self.lane.take() {
            self.known = Some(read);
            self.backup.fit(self.listed().map_or(0, <[_]>::len), MENU_WINDOW);
        }
        let Some(game) = self.game.as_ref().filter(|_| is_wanted) else { return };
        let is_paused = self.pause.is_some_and(|until| Instant::now() < until);
        let is_due = self.listed().is_none() || self.is_stale;
        if !is_due || is_paused || !self.lane.is_free() || !self.is_idle() {
            return;
        }
        self.is_stale = false;
        let (sd, game) = (app.sd.clone(), game.clone());
        let read = move || Read { game: game.id, backups: saves::backups(sd.as_ref(), &game) };
        self.pause = (!self.lane.start(app, read)).then(|| Instant::now() + RETRY_PAUSE);
    }

    /// Backs up the game's save as a job.
    fn back_up(&mut self, app: &App) {
        let Some(game) = self.game.clone() else { return };
        let (plat, sd, state) = (app.plat.clone(), app.sd.clone(), app.state.clone());
        let name = game.name.clone();
        if !self.job.start_as(app, Worker::Copy, move || saves::back_up(plat.as_ref(), sd.as_ref(), &state, &game)) {
            app.state.log(Note::save_backup_failed(&name, Failure::NoThread));
        }
    }

    /// Writes the chosen backup over the save, as a job.
    fn restore(&mut self, app: &App, restore: Restore) {
        let Restore { game, backup, .. } = restore;
        let (plat, sd, state) = (app.plat.clone(), app.sd.clone(), app.state.clone());
        let name = game.name.clone();
        let job = move || saves::restore(plat.as_ref(), sd.as_ref(), &state, &game, &backup);
        if !self.job.start_as(app, Worker::Copy, job) {
            app.state.log(Note::save_restore_failed(&name, Failure::NoThread));
        }
    }
}

/// A menu of `total` rows, titled by the game.
fn menu(title: String, note: Label, place: Place, total: usize, row: impl FnMut(usize) -> MenuRow) -> Bottom {
    Bottom::Menu(Menu {
        title,
        note: language::string(note),
        has_back: true,
        rows: place.list(total, MENU_WINDOW, row),
        shift: place.shift(total, MENU_WINDOW),
        actions: Vec::new(),
        header: None,
        picker: None,
    })
}

/// Moves `place` by keys, in view; whether one was chosen.
fn chosen(place: &mut Place, keys: &Keys, total: usize) -> bool {
    place.step(keys.up_down, total, MENU_WINDOW);
    place.scroll(keys.scroll, total, MENU_WINDOW);
    let tapped = keys.row.inspect(|i| {
        place.tap(*i, total, MENU_WINDOW);
    });
    tapped.is_some() || keys.is_pressed(Key::A)
}

/// When a backup was made, in the set formats.
fn made(frame: &Frame, backup: &Backup) -> String {
    let settings = &frame.settings;
    let (date, clock) = (language::date(backup.made, settings.date), language::clock(backup.made, settings.time));
    language::fill(Label::TimeMomentTight, &[&date, &clock])
}

impl State {
    /// Opens the Save data page on the selected game.
    pub(super) fn open_save_data(&mut self, app: &App) {
        let Some(id) = self.current().and_then(|family| family.base.as_ref()).map(|game| game.id) else { return };
        // Named as the Saves storage names it.
        let of_id = |all: &[_], _| games(all).into_iter().find(|game| game.id == id);
        let found = app.plat.with_known_titles_now(of_id).flatten();
        let Some(game) = found else { return };
        if self.backups.game_id() != Some(id) {
            self.backups.known = None;
        }
        self.backups.game = Some(game);
        self.backups.row = Place::default();
        self.page = Page::SaveData;
    }

    /// Whether the selected row is no longer the pages' game.
    pub(super) fn is_save_game_gone(&self) -> bool {
        self.current().and_then(|family| family.base.as_ref()).map(|game| game.id) != self.backups.game_id()
    }

    fn save_row(&self) -> Row {
        ROWS[self.backups.row.cursor().min(ROWS.len() - 1)]
    }

    /// Whether `row` may act now.
    fn can_save(&self, row: Row) -> bool {
        match row {
            Row::BackUp => self.backups.is_idle(),
            Row::Restore => self.backups.is_idle() && self.backups.has_backups(),
            Row::ShowInFiles => true,
        }
    }

    /// Whether A acts on the open save page.
    pub(super) fn can_choose_save(&self) -> bool {
        match self.page {
            Page::Backups => self.backups.is_idle() && self.backups.has_backups(),
            _ => self.can_save(self.save_row()),
        }
    }

    /// A chooses, B goes back; a tap chooses its row.
    pub(super) fn save_data_input(&mut self, frame: &Frame, keys: &Keys) -> Effect {
        if keys.is_pressed(Key::B) {
            self.page = Page::Menu;
            return Effect::None;
        }
        let act = chosen(&mut self.backups.row, keys, ROWS.len());
        let row = self.save_row();
        if !act || !self.can_save(row) {
            return Effect::None;
        }
        match row {
            Row::BackUp => self.backups.back_up(frame.app),
            Row::Restore => {
                self.page = Page::Backups;
                self.backups.backup = Place::default();
            }
            Row::ShowInFiles => {
                self.page = Page::Panel;
                let folder = self.backups.game.as_ref().map(|game| paths::join(Storage::Saves.root(), &game.folder));
                return folder.map_or(Effect::None, Effect::ShowFile);
            }
        }
        Effect::None
    }

    /// A or a tap asks about restoring; B goes back.
    pub(super) fn backups_input(&mut self, frame: &Frame, keys: &Keys) -> Effect {
        if keys.is_pressed(Key::B) {
            self.page = Page::SaveData;
            return Effect::None;
        }
        let total = self.backups.listed().map_or(0, <[_]>::len);
        let act = chosen(&mut self.backups.backup, keys, total);
        let at = self.backups.backup.cursor();
        let picked = self.backups.listed().and_then(|listed| listed.get(at)).cloned();
        let (Some(game), Some(backup)) = (self.backups.game.clone(), picked) else { return Effect::None };
        if !act || !self.backups.is_idle() {
            return Effect::None;
        }
        let icon = self.card_icon(self.current_look()).filter(|icon| !icon.is_empty());
        Effect::Ask(Ask::Restore(Restore { made: made(frame, &backup), game, backup, icon }))
    }

    /// Starts the restore asked for; Save data follows it.
    pub fn restore(&mut self, app: &App, restore: Restore) {
        self.backups.restore(app, restore);
        self.page = Page::SaveData;
    }

    fn save_title(&self) -> String {
        self.backups.game.as_ref().map_or_default(|game| game.name.clone())
    }

    pub(super) fn save_data_bottom(&self) -> Bottom {
        let backups = &self.backups;
        let busy = if backups.is_idle() { String::new() } else { PENDING.to_string() };
        let count = backups.listed().map_or_else(|| PENDING.to_string(), |listed| language::count(listed.len() as u64));
        let row = |i: usize| {
            let (name, value, tone, opens) = match ROWS[i] {
                Row::BackUp => (Label::SaveBackUp, busy.clone(), Tone::Muted, Opens::Nothing),
                Row::Restore => (Label::SaveRestore, count.clone(), Tone::Muted, Opens::Page),
                Row::ShowInFiles => (Label::TitleShowInFiles, String::new(), Tone::Plain, Opens::Page),
            };
            let is_enabled = self.can_save(ROWS[i]);
            MenuRow { name: language::string(name), value, note: String::new(), tone, opens, is_enabled }
        };
        menu(self.save_title(), Label::HeadSaveData, backups.row, ROWS.len(), row)
    }

    pub(super) fn backups_bottom(&self, frame: &Frame) -> Bottom {
        let listed = self.backups.listed().unwrap_or_default();
        let is_enabled = self.backups.is_idle();
        let row = |i: usize| MenuRow {
            name: made(frame, &listed[i]),
            value: language::size(listed[i].bytes),
            note: String::new(),
            tone: Tone::Muted,
            opens: Opens::Nothing,
            is_enabled,
        };
        menu(self.save_title(), Label::HeadBackups, self.backups.backup, listed.len(), row)
    }
}
