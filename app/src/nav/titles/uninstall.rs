//! The uninstall sheet: ticks for parts, or a game file.

use std::io;
use std::sync::Arc;

use server::failure::Failure;
use server::platform::{Fs, Items, Media, Title};
use server::roms::{self, Rom, SaveFile};
use server::state::Note;
use server::title_id::Slot;
use server::titles::homebrew::{self, HomebrewFile};
use server::titles::mods::{Mods, uninstall_with};
use server::titles::rows::Row;
use server::titles::{Family, Removal};
use server::toast::Toast;
use ui::Label;
use ui::model::{Choice, Command, Fact, Icon, Key, Line, Prompt, Tone};

use super::{State, own_id};
use crate::app::App;
use crate::language;
use crate::nav::files::kinds;
use crate::nav::lane::Lane;
use crate::nav::{Ask, Effect, nand};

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
    /// A `.3dsx`'s icon and description files, deleted with it.
    pub beside: Vec<roms::Removal>,
}

impl GameFile {
    /// The bytes the delete frees.
    fn whole(&self) -> u64 {
        self.size + self.beside.iter().map(|file| file.size).sum::<u64>()
    }
}

/// What uninstalling one family or game file would take.
pub struct Sheet {
    pub name: String,
    pub icon: Option<Icon>,
    pub ticks: Vec<Tick>,
    pub game: Option<GameFile>,
    /// HOME Menu icons that start the game file.
    pub icons: usize,
    /// Where an icon's lost game was; asks about the icon.
    pub expected: Option<String>,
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
        Some(Sheet { name: family.name.clone(), icon, ticks, game: None, icons: 0, expected: None })
    }

    /// A game file `icons` start; its save starts kept.
    pub fn of_rom(rom: &Rom, icon: Option<Icon>, icons: usize) -> Sheet {
        let game = GameFile { path: rom.path.clone(), size: rom.size, is_program: false, beside: Vec::new() };
        let ticks = rom.save.iter().map(|save| Tick { target: Target::Save(save.clone()), is_on: false }).collect();
        Sheet { name: rom.name().to_string(), icon, ticks, game: Some(game), icons, expected: None }
    }

    /// A `.3dsx` and its `beside` files; nothing to tick.
    pub fn of_program(file: &HomebrewFile, beside: Vec<roms::Removal>, icon: Option<Icon>) -> Sheet {
        let game = GameFile { path: file.path.clone(), size: file.size, is_program: true, beside };
        let name = file.name().to_string();
        Sheet { name, icon, ticks: Vec::new(), game: Some(game), icons: 0, expected: None }
    }

    /// The icon `family` alone, its game file gone.
    pub fn of_icon(family: &Family, icon: Option<Icon>) -> Option<Sheet> {
        let path = family.starts()?.path.clone();
        let title = family.base.clone()?;
        let ticks = vec![Tick { target: Target::Part { slot: Slot::Game, title }, is_on: true }];
        Some(Sheet { name: family.name.clone(), icon, ticks, game: None, icons: 0, expected: Some(path) })
    }

    /// Ticks for several parts; one part is asked plainly.
    pub fn prompt(&self) -> Prompt {
        let choice = |tick: &Tick| Choice {
            label: label(tick),
            value: language::size(size(tick)),
            tone: Tone::Plain,
            is_on: tick.is_on,
            is_enabled: true,
            key: None,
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
            name: self.name.clone(),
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
            let save_goes = self.ticks.iter().any(|tick| tick.is_on);
            let effect = match self.ticks.is_empty() {
                true => None,
                false if save_goes => Some(Line::new(language::string(Label::UninstallSavesRemoved), Tone::Warn)),
                false => Some(Line::new(language::string(Label::UninstallSaveKept), Tone::Muted)),
            };
            return Prompt {
                facts: vec![size_fact(game.whole())],
                choices: self.ticks.iter().map(choice).collect(),
                alternative: select.filter(|_| !self.ticks.is_empty()),
                lines: effect.into_iter().chain(nand::icons_line(self.icons)).collect(),
                ..asked
            };
        }
        let [only] = self.ticks.as_slice() else {
            let choices = self.ticks.iter().map(choice).collect();
            return Prompt { choices, alternative: select, ..asked };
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
fn remove_game(app: &App, lane: &Lane<io::Result<()>>, name: String, game: GameFile, ticked: Vec<Tick>) -> bool {
    let folder = game.is_program.then(|| homebrew::folder_of(&game.path)).flatten().map(str::to_string);
    let saves = ticked.into_iter().filter_map(|tick| match tick.target {
        Target::Save(save) => Some(roms::Removal { path: save.path, size: save.size }),
        Target::Part { .. } | Target::Mods { .. } => None,
    });
    let program = roms::Removal { path: game.path, size: game.size };
    let files: Vec<roms::Removal> = [program].into_iter().chain(game.beside).chain(saves).collect();
    let (fs, state): (Arc<dyn Fs>, _) = (app.sd.clone(), app.state.clone());
    lane.start(app, move || roms::remove(fs.as_ref(), &state, &name, &files, folder.as_deref()))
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
        remove_game(app, lane, name.clone(), game, ticked)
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
    pub(super) fn uninstall_sheet(&mut self, app: &App) -> Effect {
        let icon = self.card_icon(self.current_look());
        let sheet = match self.current_row() {
            Some(Row::Title { family, .. }) => Sheet::new(family, own_id(app), icon, self.mods.kept(family.id, app)),
            Some(Row::Rom { rom, icons }) => Some(Sheet::of_rom(rom, icon, icons.len())),
            Some(Row::File { file, .. }) => {
                let file = file.clone();
                self.cancel_sheet();
                let turn = self.sheet_turn;
                if self.sheet_lane.is_free() {
                    let sd = app.sd.clone();
                    let job = move || {
                        let path = file.path.clone();
                        let sheet = Sheet::of_program(&file, homebrew::side_files(sd.as_ref(), &path), icon);
                        (turn, path, Ask::Uninstall(sheet))
                    };
                    if !self.sheet_lane.start(app, job) {
                        app.refusals.because(Toast::NotStarted, Failure::NoThread);
                    }
                }
                let ask = self
                    .sheet_lane
                    .take()
                    .filter(|(done, path, _)| *done == turn && self.current_path() == Some(path.as_str()))
                    .map(|(_, _, ask)| ask);
                return ask.map_or(Effect::None, Effect::Ask);
            }
            _ => None,
        };
        sheet.map_or(Effect::None, |sheet| Effect::Ask(Ask::Uninstall(sheet)))
    }

    /// Removes the ticked parts off the screen thread.
    pub fn uninstall(&self, app: &App, sheet: Sheet) {
        run(app, &self.removal, sheet);
    }
}

#[cfg(test)]
mod tests;
