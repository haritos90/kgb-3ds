//! Preserves title save data across reinstalls, updates and downgrades.

use std::io;
use std::sync::Arc;

use super::old_tickets::NewTicket;
use super::prefix::Prefix;
use crate::failure::{Failure, Fault, Result};
use crate::paths;
use crate::platform::{Fs, InstallMode, Media, Package, SaveFormat, System};
use crate::saves::{self, Backup};
use crate::state::{Note, SaveNote, State};
use crate::storage::Storage;
use crate::storage::saves::Game;
use crate::title_id::{self, Kind};

/// Save files AM places in a DSiWare title's data folder.
const DSIWARE_SAVES: [&str; 3] = ["public.sav", "private.sav", "banner.sav"];
/// Cap on automatic backup folder names, in UTF-16 units.
const MAX_BACKUP_NAME_UNITS: usize = 80;

/// How save preservation ended after an install finished.
#[derive(Default)]
pub(super) struct SaveOutcome {
    pub note: SaveNote,
    pub warning: Option<Fault>,
    pub save_backup: Option<String>,
}

struct DsiWareBackup {
    game: Game,
    backup: Backup,
    data_dir: String,
    files: Vec<(&'static str, u64)>,
}

enum Action {
    None,
    Kept,
    SdDowngrade { game: Game, backup: Backup, format: SaveFormat },
    DsiWare(DsiWareBackup),
}

/// The installed version that a package replaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Old {
    /// None there, or kept until the new one is in.
    Safe,
    /// Deleted as the install begins.
    Doomed,
    Gone,
}

/// What a stopped install leaves for its row to tell.
#[derive(Debug, Default)]
pub(super) struct Left {
    /// The save's backup folder on the SD card.
    pub save_backup: Option<String>,
    /// The version it was to replace is no longer installed.
    pub is_old_gone: bool,
}

/// Holds a reinstall's save state until finish or failure.
pub(super) struct SaveGuard {
    action: Action,
    name: String,
    state: Option<Arc<State>>,
    old: Old,
    /// Older tickets go once this one is in.
    pub ticket: Option<NewTicket>,
}

impl SaveGuard {
    fn of(action: Action) -> SaveGuard {
        SaveGuard { action, name: String::new(), state: None, old: Old::Safe, ticket: None }
    }

    pub(super) fn none() -> SaveGuard {
        SaveGuard::of(Action::None)
    }

    /// Whether a stop would leave anything to tell.
    pub(super) fn has_news(&self) -> bool {
        self.old == Old::Gone || matches!(self.action, Action::SdDowngrade { .. } | Action::DsiWare(_))
    }

    /// Notes that the install begins; whether its old version goes.
    pub(super) fn begin(&mut self) -> bool {
        if self.old == Old::Doomed {
            self.old = Old::Gone;
        }
        self.old == Old::Gone
    }

    /// Runs after the CIA finishes installing.
    pub(super) fn finish(mut self, system: &dyn System, sd: &dyn Fs, state: &State, name: &str) -> SaveOutcome {
        let action = std::mem::replace(&mut self.action, Action::None);
        self.state = None;
        if let Some(ticket) = self.ticket {
            ticket.clear_older(system, state);
        }
        match action {
            Action::None => SaveOutcome::default(),
            Action::Kept => {
                state.log(Note::install_save_kept(name));
                SaveOutcome { note: SaveNote::Kept, warning: None, save_backup: None }
            }
            Action::SdDowngrade { game, backup, format } => {
                restore_sd_downgrade(system, sd, state, name, &game, &backup, format)
            }
            Action::DsiWare(saved) => restore_dsiware(system, sd, state, name, &saved),
        }
    }

    /// Adds what a stopped install leaves to `kept`.
    #[optimize(size)]
    pub(super) fn kept_on_failure(mut self, name: &str, kept: &mut Left) {
        let Left { save_backup, is_old_gone } = self.leave(name);
        // An earlier try's backup holds the save itself.
        kept.save_backup = kept.save_backup.take().or(save_backup);
        kept.is_old_gone |= is_old_gone;
    }

    /// Logs what a stopped install leaves, once.
    #[optimize(size)]
    fn leave(&mut self, name: &str) -> Left {
        let save_backup = match std::mem::replace(&mut self.action, Action::None) {
            Action::SdDowngrade { backup, .. } => Some(backup.path),
            Action::DsiWare(saved) => Some(saved.backup.path),
            Action::None | Action::Kept => None,
        };
        let is_old_gone = self.old == Old::Gone;
        if let Some(state) = self.state.take() {
            if is_old_gone {
                state.log(Note::install_old_gone(name));
            }
            if let Some(path) = &save_backup {
                state.log(Note::install_save_backup_kept(name, path));
            }
        }
        Left { save_backup, is_old_gone }
    }
}

impl Drop for SaveGuard {
    fn drop(&mut self) {
        let name = std::mem::take(&mut self.name);
        self.leave(&name);
    }
}

/// Decides overwrite vs replace and backs up saves before delete.
#[optimize(size)]
pub(super) fn prepare(
    system: &dyn System,
    sd: &dyn Fs,
    state: &Arc<State>,
    prefix: &Prefix,
    name: &str,
) -> Result<(InstallMode, SaveGuard)> {
    if prefix.package != Package::Cia || prefix.is_own(system) {
        return Ok((InstallMode::Replace, SaveGuard::none()));
    }
    let (title, media) = (prefix.title, prefix.media());
    let installed = system.read_version(title, media);
    if matches!(installed, Ok(None)) {
        return Ok((InstallMode::Replace, SaveGuard::none()));
    }
    let installed = installed.ok().flatten();
    if media == Media::Sd {
        let incoming = prefix.version.ok_or_else(|| Fault::from(Failure::InvalidCiaHeader))?;
        // Unread, it may be there and newer: its save matters.
        if incoming >= installed.unwrap_or(u16::MAX) {
            let action = if Kind::of(title) == Kind::Game { Action::Kept } else { Action::None };
            return Ok((InstallMode::Overwrite, SaveGuard::of(action)));
        }
    }
    // It cannot install, and would leave no version at all.
    if prefix.is_short {
        return Err(Failure::InvalidPackageSize.into());
    }
    let action = match Kind::of(title) {
        Kind::Game if media == Media::Sd => prepare_sd(system, sd, state, title, name)?,
        Kind::DsiWare if media == Media::Nand => prepare_dsiware(system, sd, state, title, installed, name)?,
        _ => Action::None,
    };
    let (name, state) = (name.to_string(), Some(state.clone()));
    Ok((InstallMode::Replace, SaveGuard { action, name, state, old: Old::Doomed, ticket: None }))
}

/// Backs up a game's save before its downgrade.
#[optimize(size)]
fn prepare_sd(system: &dyn System, sd: &dyn Fs, state: &Arc<State>, title: u64, name: &str) -> Result<Action> {
    match system.open_save(title, Media::Sd) {
        Ok(archive) => drop(archive),
        Err(error) if matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::Unsupported) => {
            return Ok(Action::None);
        }
        Err(error) => return Err(fail_backup(state, name, &error)),
    }
    let format = system.save_format(title, Media::Sd).map_err(|error| fail_backup(state, name, &error))?;
    let game = game_for(system, title, name);
    let backup =
        saves::back_up_before_install(system, sd, state, &game).map_err(|error| fail_backup(state, name, &error))?;
    Ok(Action::SdDowngrade { game, backup, format })
}

/// Backs up a DSiWare title's save files, if any.
#[optimize(size)]
fn prepare_dsiware(
    system: &dyn System,
    sd: &dyn Fs,
    state: &Arc<State>,
    title: u64,
    installed: Option<u16>,
    name: &str,
) -> Result<Action> {
    let twl = match system.open_twl_nand() {
        Ok(twl) => twl,
        Err(error) if error.kind() == io::ErrorKind::Unsupported => return Ok(Action::None),
        Err(error) => return Err(fail_backup(state, name, &error)),
    };
    let Some(data_dir) = twl_data_dir(title) else { return Ok(Action::None) };
    let mut files = Vec::new();
    for file_name in DSIWARE_SAVES {
        let path = paths::join(&data_dir, file_name);
        match twl.stat(&path) {
            Ok(entry) if !entry.is_folder && entry.size > 0 => files.push((file_name, entry.size)),
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(fail_backup(state, name, &error)),
        }
    }
    if files.is_empty() {
        return Ok(Action::None);
    }
    let game = game_for(system, title, name);
    let backup = saves::back_up_dsiware(twl.as_ref(), sd, state, &game, &data_dir, &files, installed)
        .map_err(|error| fail_backup(state, name, &error))?;
    Ok(Action::DsiWare(DsiWareBackup { game, backup, data_dir, files }))
}

#[optimize(size)]
fn restore_sd_downgrade(
    system: &dyn System,
    sd: &dyn Fs,
    state: &State,
    name: &str,
    game: &Game,
    backup: &Backup,
    format: SaveFormat,
) -> SaveOutcome {
    match saves::restore_after_install(system, sd, state, game, backup, format) {
        Ok(()) => {
            state.log(Note::install_save_restored(name));
            SaveOutcome { note: SaveNote::Restored, warning: None, save_backup: None }
        }
        Err(error) => {
            state.log(Note::install_save_restore_failed(name, &backup.path, &error));
            kept_warning(Failure::SaveNotRestored, &backup.path)
        }
    }
}

#[optimize(size)]
fn restore_dsiware(system: &dyn System, sd: &dyn Fs, state: &State, name: &str, saved: &DsiWareBackup) -> SaveOutcome {
    let backup = &saved.backup;
    let from_dir = match saves::checked_dsiware(sd, &saved.game, backup) {
        Ok(path) => path,
        Err(error) => {
            state.log(Note::install_save_restore_failed(name, &backup.path, &error));
            return kept_warning(Failure::SaveNotRestored, &backup.path);
        }
    };
    let twl = match system.open_twl_nand() {
        Ok(twl) => twl,
        Err(error) => {
            state.log(Note::install_save_restore_failed(name, &backup.path, &error));
            return kept_warning(Failure::SaveNotRestored, &backup.path);
        }
    };
    let (mut check_error, mut size_changed, mut missing) = (None, false, false);
    for (file_name, expected_size) in &saved.files {
        let source = paths::join(&from_dir, file_name);
        match sd.stat(&source) {
            Ok(entry) if !entry.is_folder && entry.size == *expected_size => {}
            Ok(_) => {
                check_error.get_or_insert_with(|| io::Error::from(io::ErrorKind::InvalidData));
            }
            Err(error) => {
                check_error.get_or_insert(error);
            }
        }
        let target = paths::join(&saved.data_dir, file_name);
        match twl.stat(&target) {
            Ok(entry) if !entry.is_folder && entry.size == *expected_size => {}
            Ok(entry) if !entry.is_folder && entry.size > 0 => size_changed = true,
            Ok(_) => missing = true,
            Err(error) if error.kind() == io::ErrorKind::NotFound => missing = true,
            Err(error) => {
                check_error.get_or_insert(error);
            }
        }
    }
    if let Some(error) = check_error {
        drop(twl);
        state.log(Note::install_save_restore_failed(name, &backup.path, &error));
        return kept_warning(Failure::SaveNotRestored, &backup.path);
    }
    if size_changed {
        drop(twl);
        state.log(Note::install_save_size_changed(name, &backup.path));
        return kept_warning(Failure::SaveSizeChanged, &backup.path);
    }
    if missing {
        drop(twl);
        state.log(Note::install_save_missing(name, &backup.path));
        return kept_warning(Failure::SaveMissing, &backup.path);
    }
    let mut write_error = None;
    for (file_name, expected_size) in &saved.files {
        let source = paths::join(&from_dir, file_name);
        let target = paths::join(&saved.data_dir, file_name);
        if let Err(error) = saves::write_dsiware_file(sd, twl.as_ref(), &source, &target, *expected_size) {
            write_error.get_or_insert(error);
        }
    }
    drop(twl);
    if let Some(error) = write_error {
        state.log(Note::install_save_restore_failed(name, &backup.path, &error));
        return kept_warning(Failure::SaveNotRestored, &backup.path);
    }
    state.log(Note::install_save_restored(name));
    SaveOutcome { note: SaveNote::Restored, warning: None, save_backup: None }
}

fn kept_warning(failure: Failure, path: &str) -> SaveOutcome {
    SaveOutcome {
        note: SaveNote::BackupKept,
        warning: Some(Fault { failure, detail: Some(path.to_string()) }),
        save_backup: Some(path.to_string()),
    }
}

fn fail_backup(state: &State, name: &str, error: &io::Error) -> Fault {
    state.log(Note::save_backup_failed(name, error));
    if Failure::carried(error) == Some(Failure::SdFull) || error.kind() == io::ErrorKind::StorageFull {
        return Failure::SdFull.into();
    }
    Failure::SaveBackupFailed.into()
}

/// A DSiWare (`00048004`) title's TWL NAND data folder path.
pub(crate) fn twl_data_dir(title: u64) -> Option<String> {
    (Kind::of(title) == Kind::DsiWare)
        .then(|| format!("{}/title/00030004/{:08x}/data", Storage::TwlNand.root(), title_id::low(title)))
}

/// Shortens `text` to at most `limit` UTF-16 code units.
fn cap_utf16(text: &str, limit: usize) -> String {
    let mut out = String::new();
    let mut units = 0;
    for character in text.chars() {
        let len = character.len_utf16();
        if units + len > limit {
            break;
        }
        out.push(character);
        units += len;
    }
    out.trim_end_matches([' ', '.']).to_string()
}

#[optimize(size)]
fn game_for(system: &dyn System, title: u64, package_name: &str) -> Game {
    let mut listed = None;
    system.listed(&mut |all| {
        listed = all.iter().find(|entry| entry.id == title && !entry.name.is_empty()).map(|entry| entry.name.clone());
    });
    let fallback = || {
        let stem = paths::stem(package_name);
        if stem.is_empty() { title_id::hex(title).to_string() } else { stem.to_string() }
    };
    let raw = listed.unwrap_or_else(fallback);
    let bounded = cap_utf16(&paths::clean_name(&raw), MAX_BACKUP_NAME_UNITS);
    let hex = title_id::hex(title).to_string();
    let name = if paths::is_valid_name(&bounded) { bounded } else { hex.clone() };
    Game { id: title, name: name.clone(), folder: name }
}

#[cfg(test)]
mod tests;
