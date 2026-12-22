//! Start-up cleanup of leftover SD replace set-asides.

use std::cell::Cell;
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

/// Most bytes the replace-aside journal holds.
const FILE_BYTES_MAX: u64 = 64 << 10;

/// Target paths loaded from the journal or a fallback.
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
    recorded: Cell<bool>,
}

impl Guard<'_> {
    /// Persists the target after its replacement lands.
    #[optimize(size)]
    pub(super) fn record_landed(&self) {
        let Some(path) = self.path.as_deref() else { return };
        let failed = {
            let _journal = self.state.asides().journal();
            match load(self.fs) {
                Ok(loaded) => {
                    let (mut entries, from_fallback) = match loaded {
                        Some(loaded) => (loaded.entries, loaded.from_fallback),
                        None => (Vec::new(), false),
                    };
                    if entries.iter().any(|entry| paths::is_same(entry, path)) {
                        self.recorded.set(true);
                        if from_fallback { save(self.fs, &entries).err() } else { None }
                    } else {
                        entries.push(path.to_string());
                        match save(self.fs, &entries) {
                            Ok(()) => {
                                self.recorded.set(true);
                                None
                            }
                            Err(error) => Some(error),
                        }
                    }
                }
                Err(error) => Some(error),
            }
        };
        if let Some(error) = failed {
            self.state.log(Note::remove_failed(ASIDES_FILE, &error));
        }
    }

    /// Ends tracking; `dropped` retires this replace's journal entry.
    #[optimize(size)]
    pub(super) fn finish(mut self, dropped: bool) {
        let Some(path) = self.path.as_deref() else { return };
        let failed = if dropped && self.recorded.get() {
            let _journal = self.state.asides().journal();
            let failed = if self.state.asides().has_other_active(path) { None } else { retire_locked(self.fs, path) };
            self.state.asides().leave_active(path);
            self.path = None;
            failed
        } else {
            if let Some(path) = self.path.take() {
                self.state.asides().leave_active(&path);
            }
            None
        };
        if let Some(error) = failed {
            self.state.log(Note::remove_failed(ASIDES_FILE, &error));
        }
    }
}

impl Drop for Guard<'_> {
    fn drop(&mut self) {
        if let Some(path) = self.path.take() {
            self.state.asides().leave_active(&path);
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
fn load(fs: &dyn Fs) -> io::Result<Option<Loaded>> {
    match card::read_capped(fs, ASIDES_FILE, FILE_BYTES_MAX) {
        Ok(bytes) => return Ok(Some(Loaded { entries: parse(&bytes), from_fallback: false })),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    for source in [card::part_path(ASIDES_FILE), card::aside_path(ASIDES_FILE)] {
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
    for path in [card::part_path(ASIDES_FILE), card::aside_path(ASIDES_FILE), ASIDES_FILE.to_string()] {
        if card::metadata(fs, &path)?.is_some() {
            card::remove(fs, &path)?;
        }
    }
    Ok(())
}

/// Writes `entries` to the journal, or removes it when empty.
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

/// Removes `path` from the journal; caller holds the journal lock.
fn retire_locked(fs: &dyn Fs, path: &str) -> Option<io::Error> {
    let Ok(Some(mut loaded)) = load(fs) else { return None };
    let before = loaded.entries.len();
    loaded.entries.retain(|entry| !paths::is_same(entry, path));
    if loaded.entries.len() == before && !loaded.from_fallback {
        return None;
    }
    save(fs, &loaded.entries).err()
}

/// Removes `path` from the journal under the journal lock.
fn retire_one(fs: &dyn Fs, state: &State, path: &str) {
    let failed = {
        let _journal = state.asides().journal();
        retire_locked(fs, path)
    };
    if let Some(error) = failed {
        state.log(Note::remove_failed(ASIDES_FILE, &error));
    }
}

/// Removes one leftover aside; stops between files if cancelled.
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

/// Marks an SD target in flight before replacing it.
#[optimize(size)]
pub(super) fn begin<'a>(fs: &'a dyn Fs, state: &'a State, path: &str) -> Guard<'a> {
    if !is_cleanable(path) {
        return Guard { fs, state, path: None, recorded: Cell::new(false) };
    }
    state.asides().enter_active(path);
    Guard { fs, state, path: Some(path.to_string()), recorded: Cell::new(false) }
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
            Ok(None) => {
                state.log(Note::replace_old_kept(path, aside, Failure::NotFound));
                retire_one(fs, state, path);
                continue;
            }
            Err(_) => continue,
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

/// Removes leftover SD set-asides whose replacement already landed.
#[inline(never)]
#[optimize(size)]
pub fn sweep(fs: &dyn Fs, state: &Arc<State>) {
    let loaded = {
        let _journal = state.asides().journal();
        load(fs)
    };
    let Ok(Some(loaded)) = loaded else { return };
    if loaded.entries.is_empty() {
        let failed = {
            let _journal = state.asides().journal();
            match load(fs) {
                Ok(Some(current)) if current.entries.is_empty() => clear_files(fs).err(),
                _ => None,
            }
        };
        if let Some(error) = failed {
            state.log(Note::remove_failed(ASIDES_FILE, &error));
        }
        return;
    }
    let mut to_drop = Vec::new();
    for path in loaded.entries {
        if !is_cleanable(&path) {
            retire_one(fs, state, &path);
            continue;
        }
        let aside = card::aside_path(&path);
        let Some(_locked) = lock_candidate(state, &path, &aside, None) else { continue };
        match card::metadata(fs, &aside) {
            Ok(None) => retire_one(fs, state, &path),
            Err(error) => state.log(Note::remove_failed(&aside, &error)),
            Ok(Some(_)) => match card::metadata(fs, &path) {
                Ok(Some(_)) => to_drop.push((path, aside)),
                Ok(None) => {
                    // Interrupted mid-swap: keep the old aside safe.
                    state.log(Note::replace_old_kept(&path, &aside, Failure::NotFound));
                    retire_one(fs, state, &path);
                }
                Err(_) => {}
            },
        }
    }
    if !to_drop.is_empty() {
        drop_landed(fs, state, &to_drop);
    }
    if loaded.from_fallback {
        let failed = {
            let _journal = state.asides().journal();
            match load(fs) {
                Ok(Some(current)) if current.from_fallback => save(fs, &current.entries).err(),
                _ => None,
            }
        };
        if let Some(error) = failed {
            state.log(Note::remove_failed(ASIDES_FILE, &error));
        }
    }
}

#[cfg(test)]
mod tests;
