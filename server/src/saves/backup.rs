//! A game's save data copied into a new backup.

use std::io;
use std::sync::Arc;

use super::hash::{Hash, Tallied};
use super::info::{INFO_BYTES_MAX, Info, Origin, SaveKind, one_line, with_word};
use super::layout::{info_path, locate, locate_dsiware, save_path};
use super::retention::prune;
use super::versions::{Found, backup_of, found_in};
use super::{Backup, Made, PART_MARK, SAVE_JOB, free_name, job, order_of, part_name};
use crate::card;
use crate::failure::Fault;
use crate::files::{self, Ends, FREE_RESERVE_BYTES};
use crate::lock::LockExt;
use crate::paths;
use crate::platform::{Fs, Media, Titles};
use crate::state::{JobEnd, Kind, Note, Reach, State, Transfer};
use crate::storage::saves::Game;
use crate::time;
use crate::undo::{self, Cluster, Room};
use crate::version::Version;

/// The save archive's own root.
pub(super) const ARCHIVE_ROOT: &str = "/";

/// Why and how a backup is made.
pub struct Options<'a> {
    pub origin: Origin,
    /// The console's name; empty when the caller has none.
    pub device: &'a str,
    /// The save's change marker, if the caller read it.
    pub fingerprint: Option<Hash>,
    /// Versions kept once this is made; none keeps all.
    pub keep: Option<usize>,
}

impl Options<'_> {
    /// A backup asked for by hand.
    pub fn manual() -> Options<'static> {
        Options { origin: Origin::Manual, device: "", fingerprint: None, keep: None }
    }
}

/// Backs up `game`'s save by hand, as a job.
#[optimize(size)]
pub fn back_up(system: &dyn Titles, sd: &dyn Fs, state: &Arc<State>, game: &Game) -> io::Result<Backup> {
    back_up_with(system, sd, state, game, &Options::manual()).map(Made::into_backup)
}

/// Backs up `game`'s save as a job, as `options` say.
#[optimize(size)]
pub fn back_up_with(
    system: &dyn Titles,
    sd: &dyn Fs,
    state: &Arc<State>,
    game: &Game,
    options: &Options,
) -> io::Result<Made> {
    let _alone = SAVE_JOB.locked();
    let active = state.begin(job(Kind::Backup, game), 0, Reach::Anywhere);
    let made = copy_out(system, sd, state, game, &active.transfer, options);
    if let (Ok(Made::New(_)), Some(keep)) = (&made, options.keep) {
        prune(sd, state, game, keep);
    }
    let end = match &made {
        Ok(_) => JobEnd::Done,
        Err(_) if active.transfer.is_cancelled() => {
            state.log(Note::save_backup_cancelled(&game.name));
            JobEnd::Cancelled
        }
        Err(error) => {
            state.log(Note::save_backup_failed(&game.name, error));
            JobEnd::Failed(Fault::of_io(error))
        }
    };
    active.end(end);
    made
}

/// Removes halves a stopped backup left in `folder`.
#[optimize(size)]
fn drop_parts(sd: &dyn Fs, folder: &str) {
    let is_part = |name: &str| name.strip_prefix(PART_MARK).and_then(order_of).is_some();
    let parts = card::listed(sd, folder).into_iter().filter(|entry| is_part(&entry.name));
    parts.for_each(|entry| card::discard(sd, &paths::join(folder, &entry.name)));
}

/// Copies the save into `part`'s save folder; its content hash.
#[optimize(size)]
fn fill(archive: &dyn Fs, sd: &dyn Fs, room: &Room<'_>, part: &str, transfer: &Transfer) -> io::Result<Hash> {
    let save = save_path(part);
    sd.mkdir(part)?;
    sd.mkdir(&save)?;
    let tallied = Tallied::new(sd, &save);
    let ends = Ends { source: archive, target: &tallied, room: Some(room) };
    files::copy_contents(ends, ARCHIVE_ROOT, &save, Some(transfer))?;
    Ok(tallied.finish())
}

/// What the version's `backup.ini` says, after `before`.
#[optimize(size)]
fn describe(system: &dyn Titles, game: &Game, options: &Options, before: &[Found], content: Hash) -> Info {
    let newest = before.iter().find_map(|found| found.info.as_ref());
    let device = one_line(options.device);
    Info {
        id: game.id,
        name: one_line(&game.name),
        kind: SaveKind::Game3ds,
        version: system.installed_version(game.id, Media::Sd).map(|packed| Version::of_title(packed).to_string()),
        seq: newest.map_or(1, |info| info.seq.saturating_add(1)),
        content,
        fingerprint: options.fingerprint.clone(),
        parent: newest.map(|info| info.content.clone()),
        origin: options.origin,
        device: Some(device).filter(|device| !device.is_empty()),
        is_kept: false,
    }
}

/// Copies `game`'s 3DS save before an install replaces it.
#[optimize(size)]
pub fn back_up_before_install(system: &dyn Titles, sd: &dyn Fs, state: &State, game: &Game) -> io::Result<Backup> {
    let _alone = SAVE_JOB.locked();
    let transfer = state.unlisted(job(Kind::Backup, game));
    let options = Options { origin: Origin::BeforeInstall, device: "", fingerprint: None, keep: None };
    copy_out(system, sd, state, game, &transfer, &options).map(Made::into_backup)
}

/// Copies listed TWL NAND save files into a DSiWare backup.
#[optimize(size)]
pub fn back_up_dsiware(
    twl: &dyn Fs,
    sd: &dyn Fs,
    state: &State,
    game: &Game,
    data_dir: &str,
    files: &[(&str, u64)],
    installed_version: Option<u16>,
) -> io::Result<Backup> {
    let _alone = SAVE_JOB.locked();
    let total: u64 = files.iter().map(|(_, size)| *size).fold(0, u64::saturating_add);
    // Its own folder, and one inside for the save.
    let held = Cluster::of(sd).all(&mut files.iter().map(|(_, size)| Some(*size)).chain([None, None]));
    let room = Room::plan(sd, state, held, FREE_RESERVE_BYTES).map_err(undo::sd_full)?;
    let folder = locate_dsiware(sd, game);
    card::ensure_dirs(sd, &folder)?;
    drop_parts(sd, &folder);
    let before = found_in(sd, &folder);
    let now = time::now();
    let name = free_name(sd, &folder, now)?;
    let (part, path) = (paths::join(&folder, &part_name(&name)), paths::join(&folder, &name));
    let landed = fill_dsiware([twl, sd], &room, data_dir, files, &part).and_then(|content| {
        let newest = before.iter().find_map(|found| found.info.as_ref());
        let info = Info {
            id: game.id,
            name: one_line(&game.name),
            kind: SaveKind::DsiWare,
            version: installed_version.map(|packed| Version::of_title(packed).to_string()),
            seq: newest.map_or(1, |info| info.seq.saturating_add(1)),
            content,
            fingerprint: None,
            parent: newest.map(|info| info.content.clone()),
            origin: Origin::BeforeInstall,
            device: None,
            is_kept: false,
        };
        card::write_whole(sd, &info_path(&part), info.text().as_bytes())?;
        sd.rename(&part, &path)?;
        state.log(Note::save_backed_up(&game.name, total));
        Ok(Backup { path, made: now, bytes: total, info: Some(Box::new(info)) })
    });
    landed.inspect_err(|_| card::discard(sd, &part))
}

/// Copies `files` from `data_dir` into `part`'s save folder.
#[optimize(size)]
fn fill_dsiware(
    [twl, sd]: [&dyn Fs; 2],
    room: &Room<'_>,
    data_dir: &str,
    files: &[(&str, u64)],
    part: &str,
) -> io::Result<Hash> {
    let save = save_path(part);
    sd.mkdir(part)?;
    sd.mkdir(&save)?;
    let tallied = Tallied::new(sd, &save);
    for (file_name, _) in files {
        let (from, to) = (paths::join(data_dir, file_name), paths::join(&save, file_name));
        let mut reader = twl.open(&from)?;
        let size = reader.size();
        let mut writer = room.open(&tallied, &to, 0, size)?;
        copy_stream(reader.as_mut(), writer.as_mut(), size)?;
        writer.finish()?;
    }
    Ok(tallied.finish())
}

/// Copies `size` bytes from `reader` into `writer` in chunks.
pub(super) fn copy_stream(
    reader: &mut dyn crate::platform::FileRead,
    writer: &mut dyn crate::platform::FileWrite,
    size: u64,
) -> io::Result<()> {
    let mut buffer = crate::pump::Buffer::default();
    let mut at = 0u64;
    while at < size {
        let want = usize::try_from(size - at).unwrap_or(buffer.len()).min(buffer.len());
        card::read_exact_at(reader, at, &mut buffer[..want])?;
        writer.write(&buffer[..want])?;
        at += want as u64;
    }
    Ok(())
}

/// Copies the save into a hidden folder, named once whole.
#[optimize(size)]
pub(super) fn copy_out(
    system: &dyn Titles,
    sd: &dyn Fs,
    state: &State,
    game: &Game,
    transfer: &Transfer,
    options: &Options,
) -> io::Result<Made> {
    let archive = system.open_save(game.id, Media::Sd)?;
    let (cluster, root) = (Cluster::of(sd), [ARCHIVE_ROOT.to_string()]);
    let (weight, held) = files::weigh_copies(archive.as_ref(), state, root.iter(), transfer, cluster);
    transfer.add_total(weight.bytes);
    // Beside the save's folder, its own.
    let held = held.saturating_add(cluster.folder());
    let room = Room::plan(sd, state, held, FREE_RESERVE_BYTES).map_err(undo::sd_full)?;
    let folder = locate(sd, game);
    card::ensure_dirs(sd, &folder)?;
    drop_parts(sd, &folder);
    let before = found_in(sd, &folder);
    let now = time::now();
    let name = free_name(sd, &folder, now)?;
    let (part, path) = (paths::join(&folder, &part_name(&name)), paths::join(&folder, &name));
    let landed = fill(archive.as_ref(), sd, &room, &part, transfer).and_then(|content| {
        if let Some(newest) = equal_newest(&before, options, &content) {
            note_fingerprint(sd, &newest.path, options.fingerprint.as_ref())?;
            return Ok(Made::Same(backup_of(sd, newest)));
        }
        let info = describe(system, game, options, &before, content);
        card::write_whole(sd, &info_path(&part), info.text().as_bytes())?;
        sd.rename(&part, &path)?;
        state.log(Note::save_backed_up(&game.name, weight.bytes));
        Ok(Made::New(Backup { path, made: now, bytes: weight.bytes, info: Some(Box::new(info)) }))
    });
    let made = landed.inspect_err(|_| card::discard(sd, &part))?;
    if matches!(made, Made::Same(_)) {
        card::discard(sd, &part);
    }
    Ok(made)
}

/// The newest version, when an automatic copy equals it.
fn equal_newest<'a>(before: &'a [Found], options: &Options, content: &Hash) -> Option<&'a Found> {
    let newest = before.first().filter(|_| options.origin == Origin::Auto)?;
    newest.info.as_ref().filter(|info| info.content == *content).map(|_| newest)
}

/// Records `fingerprint` in the notes of `version`.
fn note_fingerprint(sd: &dyn Fs, version: &str, fingerprint: Option<&Hash>) -> io::Result<()> {
    let Some(fingerprint) = fingerprint else { return Ok(()) };
    let path = info_path(version);
    let text = String::from_utf8_lossy(&card::read_kept(sd, &path, INFO_BYTES_MAX)?).into_owned();
    card::write_whole(sd, &path, with_word(&text, "fingerprint", Some(fingerprint.as_str())).as_bytes())
}
