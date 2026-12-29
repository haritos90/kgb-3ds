//! The uninstall sheet: ticks for parts, or a game file.

use std::io;
use std::sync::Arc;

use server::failure::Failure;
use server::paths;
use server::platform::{Fs, Items, Media, Title};
use server::roms::{self, Rom, SaveFile};
use server::state::Note;
use server::title_id::Slot;
use server::titles::homebrew::HomebrewFile;
use server::titles::mods::{Mods, uninstall_with};
use server::titles::rows::Row;
use server::titles::taken::{Taken, app_of};
use server::titles::{Family, Removal};
use server::toast::Toast;
use ui::Label;
use ui::model::{Choice, Command, Fact, Icon, Key, Line, Prompt, Tone};
use ui::screens::{NameRoom, leaving, naming_files, staying};

use super::launch::asked_name;
use super::{Page, State, own_id};
use crate::app::App;
use crate::language;
use crate::nav::ctx::UndoRoom;
use crate::nav::files::kinds;
use crate::nav::files::prompts::Undone;
use crate::nav::lane::Lane;
use crate::nav::{Ask, Effect, Frame, nand};

/// What a tick removes.
pub enum Target {
    Part {
        slot: Slot,
        title: Title,
    },
    /// A game file's save.
    Save(SaveFile),
    /// The game's mods folder on the card.
    Mods {
        path: String,
        bytes: u64,
    },
}

/// A part or save, and whether it goes.
pub struct Tick {
    pub target: Target,
    pub is_on: bool,
}

/// A game file or program that goes whatever is ticked.
pub struct GameFile {
    pub path: String,
    pub size: u64,
    /// A `.3dsx`: asked as a delete, its folder tidied.
    pub is_program: bool,
    /// What goes with a `.3dsx`, and what stays.
    pub taken: Taken,
    pub undo_room: UndoRoom,
}

impl GameFile {
    /// The bytes the delete frees.
    fn whole(&self) -> u64 {
        self.size + self.taken.files().map(|file| file.size).sum::<u64>()
    }

    /// Whether the question lists the files one by one.
    fn is_listed(&self) -> bool {
        !self.taken.listed.is_empty()
    }

    /// Listed files that stay on the card.
    fn left(&self) -> Vec<&str> {
        self.taken.left.iter().map(String::as_str).collect()
    }

    /// Paths the question names; side files go unnamed.
    fn named(&self) -> Vec<&str> {
        let mut out = Vec::with_capacity(1 + self.taken.listed.len());
        out.push(self.path.as_str());
        out.extend(self.taken.listed.iter().map(|file| file.path.as_str()));
        out
    }

    /// All that goes, the game first; `ticks` add saves.
    fn files(&self, ticks: &[Tick]) -> Vec<roms::Removal> {
        let mut out = vec![roms::Removal { path: self.path.clone(), size: self.size }];
        out.extend(self.taken.files().cloned());
        for tick in ticks {
            if tick.is_on
                && let Target::Save(save) = &tick.target
            {
                out.push(roms::Removal { path: save.path.clone(), size: save.size });
            }
        }
        out
    }

    fn undone(&self, files: &[roms::Removal]) -> Undone {
        Undone::whole(self.undo_room, roms::undo_keeps(self.undo_room.limit, files))
    }
}

/// What uninstalling one family or game file would take.
pub struct Sheet {
    pub name: String,
    pub icon: Option<Icon>,
    pub ticks: Vec<Tick>,
    pub game: Option<GameFile>,
    /// HOME Menu icons whose files go; none until read.
    pub icons: Option<usize>,
    /// Where an icon's lost game was; asks about the icon.
    pub expected: Option<String>,
}

/// The program last asked about, until its question opens.
pub(super) struct Wanted {
    path: String,
    /// The lane reads for it, not for an earlier one.
    is_started: bool,
}

/// Such as "DLC · 12 of 14".
fn label(tick: &Tick) -> String {
    let (slot, title) = match &tick.target {
        Target::Part { slot, title } => (*slot, title),
        Target::Save(_) => return language::string(Label::FactSaveData),
        Target::Mods { .. } => return language::string(Label::UninstallMods),
    };
    match (slot, title.items) {
        (Slot::Game, _) => language::string(Label::UninstallBaseWithSaves),
        (Slot::Update, _) => language::string(Label::FilesPartUpdate),
        (Slot::Dlc, Some(Items { installed, total: Some(total) })) => language::fill(
            Label::UninstallDlcOf,
            &[&language::count(u64::from(installed)), &language::count(u64::from(total))],
        ),
        (Slot::Dlc, Some(items)) => {
            language::fill(Label::UninstallDlcItems, &[&kinds::items(u64::from(items.installed))])
        }
        (Slot::Dlc, None) => language::string(Label::FilesPartDlc),
    }
}

fn size(tick: &Tick) -> u64 {
    match &tick.target {
        Target::Part { title, .. } => title.size,
        Target::Save(save) => save.size,
        Target::Mods { bytes, .. } => *bytes,
    }
}

/// The family's name, and the part when not the game.
fn named(family: &str, slot: Slot) -> String {
    match slot {
        Slot::Game => family.to_string(),
        Slot::Update => language::fill(Label::UninstallNameUpdate, &[family]),
        Slot::Dlc => language::fill(Label::UninstallNameDlc, &[family]),
    }
}

fn size_fact(bytes: u64) -> Fact {
    Fact { label: language::string(Label::FactSize), value: language::size(bytes), tone: Tone::Plain, mark: None }
}

impl Sheet {
    /// None when nothing of `family` may go; `mods` starts kept.
    pub fn new(family: &Family, own: Option<u64>, icon: Option<Icon>, mods: Option<&Mods>) -> Option<Sheet> {
        let tick = |pick: server::titles::Pick| {
            let title = family.part(pick.slot)?.clone();
            Some(Tick { target: Target::Part { slot: pick.slot, title }, is_on: pick.is_on })
        };
        let mut ticks: Vec<Tick> = family.picks(own).into_iter().filter_map(tick).collect();
        if ticks.is_empty() {
            return None;
        }
        let folder = |mods: &Mods| Target::Mods { path: mods.path.clone(), bytes: mods.bytes };
        ticks.extend(mods.map(|mods| Tick { target: folder(mods), is_on: false }));
        Some(Sheet { name: family.name.clone(), icon, ticks, game: None, icons: Some(0), expected: None })
    }

    /// A game file `icons` start; its save starts kept.
    pub fn of_rom(rom: &Rom, icon: Option<Icon>, icons: Option<usize>, undo_room: UndoRoom) -> Sheet {
        let taken = Taken::default();
        let game = GameFile { path: rom.path.clone(), size: rom.size, is_program: false, taken, undo_room };
        let ticks = rom.save.iter().map(|save| Tick { target: Target::Save(save.clone()), is_on: false }).collect();
        Sheet { name: rom.name().to_string(), icon, ticks, game: Some(game), icons, expected: None }
    }

    /// A `.3dsx` and what it takes along; nothing to tick.
    pub fn of_program(file: &HomebrewFile, taken: Taken, icon: Option<Icon>, undo_room: UndoRoom) -> Sheet {
        let game = GameFile { path: file.path.clone(), size: file.size, is_program: true, taken, undo_room };
        let name = file.name().to_string();
        Sheet { name, icon, ticks: Vec::new(), game: Some(game), icons: Some(0), expected: None }
    }

    /// The icon `family` alone, its game file gone.
    pub fn of_icon(family: &Family, icon: Option<Icon>) -> Option<Sheet> {
        let path = family.starts()?.card_path()?.to_string();
        let title = family.base.clone()?;
        let ticks = vec![Tick { target: Target::Part { slot: Slot::Game, title }, is_on: true }];
        Some(Sheet { name: family.name.clone(), icon, ticks, game: None, icons: Some(0), expected: Some(path) })
    }

    /// Where its question names it.
    fn room(&self) -> NameRoom<'static> {
        NameRoom::beside(self.icon.is_some())
    }

    /// The question that lists each file that goes.
    fn listing(&self, game: &GameFile, asked: Prompt) -> Prompt {
        let files = game.named();
        let is_lost = !game.undone(&game.files(&[])).is_promised();
        let forever = || language::counted(Label::PromptModsForever, files.len());
        let lost = is_lost.then(|| Line::alone(forever(), Tone::Bad));
        let button = if is_lost { Label::ActionForget } else { Label::ButtonDelete };
        let mut warnings = Vec::new();
        warnings.extend(lost);
        warnings.extend(nand::icons_line(self.icons));
        let size = language::size(game.whole());
        let summary = [self.name.as_str(), &size];
        Prompt {
            title: language::counted(Label::PromptDeleteMany, files.len()),
            name: if self.name == paths::name(&game.path) {
                naming_files(Label::FilesSummary, &summary, self.room(), language::current())
            } else {
                language::fill(Label::FilesSummary, &summary)
            },
            lines: leaving(warnings, &files, &game.left(), language::locale()),
            confirm: Some(Command::new(Key::A, language::string(button))),
            ..asked
        }
    }

    /// Ticks for several parts; one part is asked plainly.
    pub fn prompt(&self) -> Prompt {
        let choices = || {
            let mut out = Vec::with_capacity(self.ticks.len());
            for tick in &self.ticks {
                out.push(Choice {
                    label: label(tick),
                    value: language::size(size(tick)),
                    tone: Tone::Plain,
                    is_on: tick.is_on,
                    is_enabled: true,
                    key: None,
                });
            }
            out
        };
        let is_program = self.game.as_ref().is_some_and(|game| game.is_program);
        let (title, confirm) = if is_program {
            (Label::PromptDeleteTitle, Label::ButtonDelete)
        } else {
            (Label::UninstallTitle, Label::ButtonUninstall)
        };
        let asked = Prompt {
            title_warning: None,
            subtitle: String::new(),
            title: language::string(title),
            name: match &self.game {
                Some(game) => asked_name(&self.name, &game.path, self.room()),
                None => self.name.clone(),
            },
            lines: Vec::new(),
            cancel: Command::new(Key::B, language::string(Label::ButtonKeep)),
            facts: Vec::new(),
            choices: Vec::new(),
            cursor: 0,
            alternative: None,
            icon: self.icon.clone(),
            confirm: Some(Command::new(Key::A, language::string(confirm))),
            is_dangerous: true,
            hint: String::new(),
        };
        if let Some(path) = &self.expected {
            let lines = vec![
                Line::alone(language::string(Label::UninstallExpectedAt), Tone::Muted),
                Line::path(path.clone()),
                Line::alone(language::string(Label::UninstallRemovedOnPurpose), Tone::Plain),
            ];
            return Prompt { lines, ..asked };
        }
        let select = Some(Command::new(Key::Select, language::string(Label::ButtonSelect)));
        if let Some(game) = &self.game {
            if game.is_listed() {
                return self.listing(game, asked);
            }
            let save_goes = self.ticks.iter().any(|tick| tick.is_on);
            let effect = match self.ticks.is_empty() {
                true => None,
                false if save_goes => Some(Line::new(language::string(Label::UninstallSavesRemoved), Tone::Warn)),
                false => Some(Line::new(language::string(Label::UninstallSaveKept), Tone::Muted)),
            };
            let undone = game.undone(&game.files(&self.ticks)).line(1 + usize::from(save_goes));
            let mut lines = Vec::new();
            lines.extend(effect);
            lines.extend(undone);
            lines.extend(nand::icons_line(self.icons));
            lines.extend(staying(&game.left(), language::locale()));
            return Prompt {
                facts: vec![size_fact(game.whole())],
                choices: choices(),
                alternative: select.filter(|_| !self.ticks.is_empty()),
                lines,
                ..asked
            };
        }
        let [only] = self.ticks.as_slice() else {
            return Prompt { choices: choices(), alternative: select, ..asked };
        };
        let is_game = matches!(only.target, Target::Part { slot: Slot::Game, .. });
        let saves = is_game.then(|| Line::new(language::string(Label::UninstallSavesRemoved), Tone::Warn));
        Prompt { facts: vec![size_fact(size(only))], lines: saves.into_iter().collect(), ..asked }
    }

    pub fn flip(&mut self, row: usize) {
        if let Some(tick) = self.ticks.get_mut(row) {
            tick.is_on = !tick.is_on;
        }
    }

    /// Counts the icons once every title is read; true then.
    pub fn refresh(&mut self, app: &App) -> bool {
        let Some(game) = self.game.as_ref().filter(|_| self.icons.is_none()) else { return false };
        self.icons = nand::icons_now(app, &game.named().into_iter().map(str::to_string).collect::<Vec<_>>());
        self.icons.is_some()
    }

    pub fn has_ticks(&self) -> bool {
        self.game.is_some() || self.ticks.iter().any(|tick| tick.is_on)
    }

    /// Drops parts no longer listed; false when none is left.
    pub fn keep_installed(&mut self, all: &[Title]) -> bool {
        let is_listed = |tick: &Tick| match &tick.target {
            Target::Part { title, .. } => all.iter().any(|listed| listed.id == title.id),
            Target::Save(_) | Target::Mods { .. } => true,
        };
        self.ticks.retain(is_listed);
        self.game.is_some() || self.ticks.iter().any(|tick| !matches!(tick.target, Target::Mods { .. }))
    }

    /// Drops parts gone meanwhile; false when none is left.
    pub fn keeps(&mut self, app: &App) -> bool {
        app.plat.with_titles_now(|all| self.keep_installed(all)).unwrap_or(true)
    }
}

/// The part's own word, such as "Update".
fn part_word(slot: Slot) -> &'static str {
    language::text(match slot {
        Slot::Game => Label::FilesPartBase,
        Slot::Update => Label::FilesPartUpdate,
        Slot::Dlc => Label::FilesPartDlc,
    })
}

/// Deletes the game and ticked save; false without a thread.
fn remove_game(app: &App, lane: &Lane<io::Result<()>>, name: String, game: GameFile, ticked: &[Tick]) -> bool {
    let files = game.files(ticked);
    // Only a question that said so may lose files.
    let is_kept_only = game.undone(&files).is_promised();
    let (fs, state): (Arc<dyn Fs>, _) = (app.sd.clone(), app.state.clone());
    lane.start(app, move || {
        let folders = if game.is_program { game.taken.folders(&game.path) } else { Vec::new() };
        roms::remove_all(fs.as_ref(), &state, &name, &files, &folders, is_kept_only)
    })
}

/// Uninstalls ticked parts, then mods; false without a thread.
fn remove_parts(app: &App, lane: &Lane<io::Result<()>>, name: &str, ticked: Vec<Tick>) -> bool {
    let (mut parts, mut mods): (Vec<(Slot, Title)>, _) = (Vec::new(), None);
    for tick in ticked {
        match tick.target {
            Target::Part { slot, title } => parts.push((slot, title)),
            Target::Mods { path, .. } => mods = Some(path),
            Target::Save(_) => {}
        }
    }
    let words: Vec<&str> = parts.iter().map(|(slot, _)| part_word(*slot)).collect();
    let job_name = language::fill(Label::FilesSummary, &[name, &language::current().join(Label::ListPair, &words)]);
    let removal = |(slot, title): &(Slot, Title)| Removal {
        id: title.id,
        media: title.media.unwrap_or(Media::Sd),
        size: title.size,
        name: named(name, *slot),
    };
    let parts: Vec<Removal> = parts.iter().map(removal).collect();
    let (plat, fs, state): (_, Arc<dyn Fs>, _) = (app.plat.clone(), app.storages.clone(), app.state.clone());
    lane.start(app, move || uninstall_with(plat.as_ref(), fs.as_ref(), &state, &job_name, &parts, mods.as_deref()))
}

/// Removes the ticked parts or the game as one job.
pub fn run(app: &App, lane: &Lane<io::Result<()>>, sheet: Sheet) {
    let Sheet { name, ticks, game, .. } = sheet;
    if game.is_none() && app.state.is_removing_tickets() {
        return app.refusals.because(Toast::NotStarted, Failure::SweepRunning);
    }
    let ticked: Vec<Tick> = ticks.into_iter().filter(|tick| tick.is_on).collect();
    let started = if let Some(game) = game {
        remove_game(app, lane, name.clone(), game, &ticked)
    } else {
        remove_parts(app, lane, &name, ticked)
    };
    if !started {
        app.state.log(Note::title_uninstall_failed(&name, Failure::NoThread));
        app.refusals.because(Toast::NotStarted, Failure::NoThread);
    }
}

impl State {
    /// Asks what of the selected family or game file goes.
    pub(super) fn uninstall_sheet(&mut self, frame: &Frame) -> Effect {
        let app = frame.app;
        let icon = self.card_icon(self.current_look());
        let sheet = match self.current_row() {
            Some(Row::Title { family, .. }) => Sheet::new(family, own_id(app), icon, self.mods.kept(family.id, app)),
            Some(Row::Rom { rom, .. }) => {
                let icons = nand::icons_now(app, std::slice::from_ref(&rom.path));
                Some(Sheet::of_rom(rom, icon, icons, frame.undo_room()))
            }
            Some(Row::File { file, .. }) => {
                let path = file.path.clone();
                // Asked again, the running reading keeps its turn.
                let is_read = |wanted: &Wanted| wanted.is_started && wanted.path == path && !self.sheet_lane.is_free();
                if !self.wanted_sheet.as_ref().is_some_and(is_read) {
                    self.wanted_sheet = Some(Wanted { path, is_started: false });
                }
                return self.next_sheet(frame).map_or(Effect::None, Effect::Ask);
            }
            _ => None,
        };
        sheet.map_or(Effect::None, |sheet| Effect::Ask(Ask::Uninstall(sheet)))
    }

    /// The wanted program's question; an outdated reading ends first.
    pub(super) fn next_sheet(&mut self, frame: &Frame) -> Option<Ask> {
        let mut done = self.sheet_lane.take();
        if !self.wanted_sheet.as_ref()?.is_started {
            if !self.sheet_lane.is_free() || !self.read_sheet(frame) {
                return None;
            }
            done = self.sheet_lane.take();
        }
        let ask = done?;
        let wanted = self.wanted_sheet.take()?;
        (self.page == Page::Panel && self.current_path() == Some(wanted.path.as_str())).then_some(ask)
    }

    /// Reads what the wanted program takes along; false when refused.
    fn read_sheet(&mut self, frame: &Frame) -> bool {
        let app = frame.app;
        let Some(Row::File { file, .. }) = self.current_row() else { return false };
        let (file, icon) = (file.clone(), self.card_icon(self.current_look()));
        let releases = &self.cached.table.releases.releases;
        let programs = self.every.iter().filter_map(Row::file);
        let listed_by = app_of(releases, &file, programs).cloned();
        let (sd, plat, state) = (app.sd.clone(), app.plat.clone(), app.state.clone());
        let undo_room = frame.undo_room();
        let (opener, apps) = (app.store_opener(), self.apps.clone());
        let job = move || {
            let (noted, app) = (|| opener.noted(), listed_by.as_ref());
            let others = apps.zip(app).map_or_default(|(apps, app)| apps.paths_beside(&app.name));
            let taken = Taken::read(sd.as_ref(), plat.as_ref(), &state, &file.path, app, &others, noted);
            let paths: Vec<String> = taken.listed.iter().map(|file| file.path.clone()).collect();
            let may_start = paths.iter().any(|path| kinds::is_game_file(path));
            let icons = nand::icons_known(plat.as_ref(), &paths)
                .or_else(|| if may_start { nand::icons_read(plat.as_ref(), &paths) } else { Some(0) });
            // The app's name stands for all its files.
            let named = listed_by.filter(|_| !taken.listed.is_empty());
            let sheet = Sheet::of_program(&file, taken, icon, undo_room);
            let name = named.map_or(sheet.name, |app| app.name);
            Ask::Uninstall(Sheet { name, icons, ..sheet })
        };
        let is_started = self.sheet_lane.start(app, job);
        if !is_started {
            app.refusals.because(Toast::NotStarted, Failure::NoThread);
        }
        self.wanted_sheet =
            self.wanted_sheet.take().filter(|_| is_started).map(|wanted| Wanted { is_started, ..wanted });
        is_started
    }

    /// Removes the ticked parts off the screen thread.
    pub fn uninstall(&self, app: &App, sheet: Sheet) {
        run(app, &self.removal, sheet);
    }
}

#[cfg(test)]
mod tests;
