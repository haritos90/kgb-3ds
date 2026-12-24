//! Start-up cleanup of leftover SD replace set-asides.

use std::io;
use std::sync::Arc;

use crate::card::{self, dirs};
use crate::failure::{Failure, Fault};
use crate::paths;
use crate::platform::Fs;
use crate::pump;
use crate::state::asides::overlaps;
use crate::state::{self, JobEnd, Kind, Note, Reach, State, Subject, Transfer, UploadClaim};
use crate::storage::{self, ASIDES_FILE, Storage};
use crate::undo;

/// Most bytes the replace-aside journal holds.
const FILE_BYTES_MAX: u64 = 64 << 10;

/// Begins a line whose old is never deleted.
const STRANDED: &str = "back ";

/// Journal lines, and where they were read.
#[derive(Default)]
struct Loaded {
    entries: Vec<String>,
    /// True when read from a cut write's fallback.
    from_fallback: bool,
}

/// Tracks one SD set-aside while `card::replace` runs.
pub(super) struct Guard<'a> {
    fs: &'a dyn Fs,
    state: &'a State,
    path: Option<String>,
    /// Whether the journal names the target.
    is_listed: bool,
}

impl Guard<'_> {
    /// Forgets the target, unless its old still stands aside.
    #[optimize(size)]
    pub(super) fn finish(self, is_stranded: bool) {
        let Some(path) = self.path.as_deref().filter(|_| self.is_listed || is_stranded) else { return };
        let is_gone = matches!(card::metadata(self.fs, &card::aside_path(path)), Ok(None));
        change(self.fs, self.state, |lines| {
            if is_stranded {
                lines.retain(|line| !is_about(line, path));
                lines.push(format!("{STRANDED}{path}"));
            }
            is_stranded || (is_gone && !self.state.asides().has_other_active(path) && forget(lines, path))
        });
    }
}

impl Drop for Guard<'_> {
    fn drop(&mut self) {
        if let Some(path) = &self.path {
            self.state.asides().leave_active(path);
        }
    }
}

/// Marks one target as sweeping; wakes waiting replaces on drop.
struct SweepGuard<'a> {
    state: &'a State,
    path: String,
}

impl<'a> SweepGuard<'a> {
    fn try_enter(state: &'a State, path: &str) -> Option<Self> {
        state.asides().try_enter_sweep(path).then(|| Self { state, path: path.to_string() })
    }
}

impl Drop for SweepGuard<'_> {
    fn drop(&mut self) {
        self.state.asides().leave_sweep(&self.path);
    }
}

/// Holds claims and sweep fence for one candidate.
struct CandidateLock<'a> {
    _path: UploadClaim,
    _aside: UploadClaim,
    // Last: whoever waits for it finds both claims free.
    _sweep: SweepGuard<'a>,
}

/// Whether `path` lies inside the console's title data folder.
fn is_title_data(path: &str) -> bool {
    paths::is_same(path, card::TITLE_DATA) || paths::is_inside(card::TITLE_DATA, path)
}

/// Whether `path` is a plain SD path outside guarded areas.
fn is_plain_sd(path: &str) -> bool {
    Storage::of(path) == Some(Storage::Sd)
        && path != "/"
        && paths::normalize(path).as_deref() == Some(path)
        && !storage::is_undo(path)
        && !storage::holds_undo(path)
        && !storage::is_kept(path)
        && !storage::holds_kept(path)
        && !is_title_data(path)
}

/// Whether `path` and its set-aside may be swept at start.
fn is_cleanable(path: &str) -> bool {
    if !is_plain_sd(path) {
        return false;
    }
    let aside = card::aside_path(path);
    paths::parent(&aside) == paths::parent(path) && !paths::is_same(&aside, path) && is_plain_sd(&aside)
}

/// Whether a held upload or job touches `path` or `aside`.
fn is_busy(state: &State, path: &str, aside: &str, own_id: Option<u32>) -> bool {
    if state.holds_same(path) || state.holds_same(aside) {
        return true;
    }
    let touches = |job: &state::Job| match &job.subject {
        Subject::Path(at) => overlaps(at, path) || overlaps(at, aside),
        Subject::InFolder { folder, .. } => overlaps(folder, path) || overlaps(folder, aside),
        _ => false,
    };
    state.with_transfers(|list| list.iter().any(|row| Some(row.id()) != own_id && touches(row.job())))
}

/// Reserves `path` and `aside` against uploads, jobs and replaces.
fn lock_candidate<'a>(
    state: &'a Arc<State>,
    path: &str,
    aside: &str,
    own_id: Option<u32>,
) -> Option<CandidateLock<'a>> {
    let sweep = SweepGuard::try_enter(state, path)?;
    let path_claim = state.claim(path, None, false)?;
    let aside_claim = state.claim(aside, None, false)?;
    if is_busy(state, path, aside, own_id) {
        return None;
    }
    Some(CandidateLock { _path: path_claim, _aside: aside_claim, _sweep: sweep })
}

/// Parses unique newline-terminated target lines from `bytes`.
fn parse(bytes: &[u8]) -> Vec<String> {
    let Some(end) = bytes.iter().rposition(|&byte| byte == b'\n') else {
        return Vec::new();
    };
    let Ok(text) = std::str::from_utf8(&bytes[..end]) else {
        return Vec::new();
    };
    let mut entries: Vec<String> = Vec::new();
    for line in text.split('\n').map(|line| line.trim_end_matches('\r')).filter(|line| !line.is_empty()) {
        if !entries.iter().any(|seen| paths::is_same(seen, line)) {
            entries.push(line.to_string());
        }
    }
    entries
}

/// Reads target paths, or a cut write's fallback.
#[optimize(size)]
fn load(fs: &dyn Fs) -> io::Result<Option<Loaded>> {
    match card::read_capped(fs, ASIDES_FILE, FILE_BYTES_MAX) {
        Ok(bytes) => return Ok(Some(Loaded { entries: parse(&bytes), from_fallback: false })),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    for source in card::part_paths(ASIDES_FILE).into_iter().chain([card::aside_path(ASIDES_FILE)]) {
        match card::read_capped(fs, &source, FILE_BYTES_MAX) {
            Ok(bytes) => {
                let entries = parse(&bytes);
                if !entries.is_empty() {
                    return Ok(Some(Loaded { entries, from_fallback: true }));
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(None)
}

/// Removes save leftovers, then the journal itself.
fn clear_files(fs: &dyn Fs) -> io::Result<()> {
    let kept = [card::aside_path(ASIDES_FILE), ASIDES_FILE.to_string()];
    for path in card::part_paths(ASIDES_FILE).into_iter().chain(kept) {
        if card::metadata(fs, &path)?.is_some() {
            card::remove(fs, &path)?;
        }
    }
    Ok(())
}

/// Writes `entries` to the journal, or removes it when empty.
#[optimize(size)]
fn save(fs: &dyn Fs, entries: &[String]) -> io::Result<()> {
    if entries.is_empty() {
        return clear_files(fs);
    }
    let mut body = String::new();
    for entry in entries {
        body.push_str(entry);
        body.push('\n');
    }
    if body.len() as u64 > FILE_BYTES_MAX {
        return Err(Failure::TooLarge.io(io::ErrorKind::FileTooLarge));
    }
    card::ensure_dirs(fs, dirs::APP)?;
    card::write_whole(fs, ASIDES_FILE, body.as_bytes())?;
    let aside = card::aside_path(ASIDES_FILE);
    if card::metadata(fs, &aside)?.is_some() {
        card::remove(fs, &aside)?;
    }
    Ok(())
}

/// A line's target, and whether it is stranded.
fn target(line: &str) -> (&str, bool) {
    line.strip_prefix(STRANDED).map_or((line, false), |path| (path, true))
}

/// Whether `line` names `path`.
fn is_about(line: &str, path: &str) -> bool {
    paths::is_same(target(line).0, path)
}

/// Drops `path` from `lines`; true when it was there.
fn forget(lines: &mut Vec<String>, path: &str) -> bool {
    let before = lines.len();
    lines.retain(|line| !is_about(line, path));
    lines.len() < before
}

/// Edits the journal under its lock, if `edit` says so.
#[optimize(size)]
fn change(fs: &dyn Fs, state: &State, edit: impl FnOnce(&mut Vec<String>) -> bool) -> bool {
    let changed = {
        let _journal = state.asides().journal();
        load(fs).and_then(|loaded| {
            let Loaded { mut entries, from_fallback } = loaded.unwrap_or_default();
            if edit(&mut entries) || from_fallback { save(fs, &entries) } else { Ok(()) }
        })
    };
    state.log_err(changed, |cause| Note::save_failed(ASIDES_FILE, cause)).is_some()
}

/// Removes `path` from the journal.
fn retire_one(fs: &dyn Fs, state: &State, path: &str) {
    change(fs, state, |lines| forget(lines, path));
}

/// Gives a set-aside old its name, or one beside.
#[optimize(size)]
fn bring_back(fs: &dyn Fs, state: &Arc<State>, path: &str, aside: &str, is_free: bool) {
    let back = if is_free { state.put_back(fs, aside, path) } else { state.put_beside(fs, aside, path) };
    match back {
        Ok(()) => retire_one(fs, state, path),
        // Still listed: the next start tries again.
        Err(error) => state.log(Note::replace_old_kept(path, aside, &error)),
    }
}

/// Removes one leftover aside; stops between files if cancelled.
#[optimize(size)]
fn drop_aside(fs: &dyn Fs, path: &str, transfer: &Transfer) -> io::Result<()> {
    pump::stop_if_cancelled(transfer)?;
    let entry = fs.stat(path)?;
    if !entry.is_folder {
        return fs.remove_file(path);
    }
    let mut names = Vec::new();
    fs.list(path, &mut |child| {
        names.push(child.name);
        true
    })?;
    for name in names {
        match drop_aside(fs, &paths::join(path, &name), transfer) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    pump::stop_if_cancelled(transfer)?;
    fs.remove_dir(path)
}

/// Writes a target down before its old moves.
#[optimize(size)]
pub(super) fn begin<'a>(fs: &'a dyn Fs, state: &'a State, path: &str) -> Guard<'a> {
    if !is_cleanable(path) {
        return Guard { fs, state, path: None, is_listed: false };
    }
    state.asides().enter_active(path);
    let is_listed = change(fs, state, |lines| {
        let is_new = !lines.iter().any(|line| paths::is_same(line, path));
        if is_new {
            lines.push(path.to_string());
        }
        is_new
    });
    Guard { fs, state, path: Some(path.to_string()), is_listed }
}

/// Removes `to_drop` as a writing job, retiring each target.
#[optimize(size)]
fn drop_landed(fs: &dyn Fs, state: &Arc<State>, to_drop: &[(String, String)]) {
    let mut active_job: Option<state::Active> = None;
    let mut first_error = None;
    for (i, (path, aside)) in to_drop.iter().enumerate() {
        if active_job.as_ref().is_some_and(|active| active.transfer.is_cancelled()) {
            break;
        }
        let own_id = active_job.as_ref().map(|active| active.transfer.id());
        let Some(_locked) = lock_candidate(state, path, aside, own_id) else {
            continue;
        };
        // Remove only while the live target sits beside it.
        match card::metadata(fs, path) {
            Ok(Some(_)) => {}
            // Still listed: the next start puts the old back.
            Ok(None) | Err(_) => continue,
        }
        match card::metadata(fs, aside) {
            Ok(Some(_)) => {}
            Ok(None) => {
                retire_one(fs, state, path);
                continue;
            }
            Err(error) => {
                state.log(Note::remove_failed(aside, &error));
                first_error.get_or_insert(Fault::of_io(&error));
                continue;
            }
        }
        let active = active_job.get_or_insert_with(|| {
            let left: Vec<String> = to_drop[i..].iter().map(|(_, old)| old.clone()).collect();
            let job = state::Job::new(Kind::Delete, Subject::of(&left));
            let active = state.begin(job, left.len() as u64, Reach::Anywhere);
            active.transfer.set_counts_items(true);
            active
        });
        match drop_aside(fs, aside, &active.transfer) {
            Ok(()) => {
                active.transfer.add(1);
                retire_one(fs, state, path);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                active.transfer.add(1);
                retire_one(fs, state, path);
            }
            Err(_) if active.transfer.is_cancelled() => break,
            Err(error) => {
                state.log(Note::remove_failed(aside, &error));
                first_error.get_or_insert(Fault::of_io(&error));
            }
        }
    }
    if let Some(active) = active_job {
        let end = match first_error {
            _ if active.transfer.is_cancelled() => {
                state.log(Note::delete_cancelled(active.transfer.job().subject.clone()));
                JobEnd::Cancelled
            }
            Some(fault) => JobEnd::Failed(fault),
            None => JobEnd::Done,
        };
        active.end(end);
    }
}

/// Undoes what a cut stopped, then clears what it left.
pub fn recover(sd: &dyn Fs, fs: &dyn Fs, state: &Arc<State>) {
    sweep(sd, state);
    state.log_err(undo::sweep(fs, state, undo::limit_now(state)), Note::undo_save_failed);
    // Last: a part may be all that is left.
    state.sweep_parts(fs);
}

/// Puts back what a cut set aside, or drops it.
#[inline(never)]
#[optimize(size)]
fn sweep(fs: &dyn Fs, state: &Arc<State>) {
    let loaded = {
        let _journal = state.asides().journal();
        load(fs)
    };
    let Ok(Some(loaded)) = loaded else { return };
    let mut to_drop = Vec::new();
    for line in &loaded.entries {
        let (path, is_stranded) = target(line);
        if !is_cleanable(path) {
            retire_one(fs, state, path);
            continue;
        }
        let aside = card::aside_path(path);
        let Some(_locked) = lock_candidate(state, path, &aside, None) else { continue };
        match (card::metadata(fs, &aside), card::metadata(fs, path)) {
            (Ok(None), _) => retire_one(fs, state, path),
            (Err(error), _) => state.log(Note::remove_failed(&aside, &error)),
            (Ok(Some(_)), Ok(Some(_))) if !is_stranded => to_drop.push((path.to_string(), aside)),
            (Ok(Some(_)), Ok(found)) => bring_back(fs, state, path, &aside, found.is_none()),
            (Ok(Some(_)), Err(_)) => {}
        }
    }
    if !to_drop.is_empty() {
        drop_landed(fs, state, &to_drop);
    }
    // An empty journal goes; a fallback becomes the journal.
    change(fs, state, |lines| lines.is_empty());
}

#[cfg(test)]
mod tests;
