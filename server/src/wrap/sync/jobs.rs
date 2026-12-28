//! Activity jobs for wrapper conversions and batch core updates.

use std::io;
use std::sync::{Arc, Mutex};

use super::super::cache_fs::default_kct_path;
use super::super::install::{
    BatchOutcome, BatchUpdate, GameOutcome, GameUpdateResult, InstalledResult, WrapRequest,
    install_wrapped_with_progress, update_core_batch_with_progress,
};
use super::super::kct::Kct;
use super::super::manifest::Manifest;
use super::super::updates::{CoreUpdateBatch, CoreUpdatePlan, InstalledWrapper};
use super::super::{allocate_title_id_with, is_safe_title_id};
use super::{CoreFetcher, CoreRequest, CoreSync, StopCheck, SyncError};
use crate::card;
use crate::emu::prefs::{LaunchTarget, Prefs};
use crate::failure::{Failure, Fault};
use crate::lock::LockExt;
use crate::platform::{FileRead, Fs, InstallMode, Installs, Media, Titles};
use crate::state::{Active, Job, JobEnd, Kind, Note, Reach, State, Subject};
use crate::title_id;

/// SD path storing per-system and per-game launch preferences.
pub const EMU_PREFS_PATH: &str = card::app_path!("/emu.ini");
const MAX_EMU_PREFS_BYTES: u64 = 64 * 1024;
static PREFS_LOCK: Mutex<()> = Mutex::new(());

/// Optional online core template source for verified downloads.
pub struct CoreSource<'a> {
    pub sync: &'a CoreSync,
    pub manifest: &'a Manifest,
    pub fetcher: &'a dyn CoreFetcher,
}

/// Request to uninstall one wrapper title and keep files.
#[derive(Clone, Debug)]
pub struct RemoveWrapperRequest {
    pub title_id: u64,
    pub media: Media,
    pub size: u64,
    pub name: String,
    pub rom_path: String,
    pub target: LaunchTarget,
}

/// Request to build or update one wrapped HOME Menu icon.
pub struct BuildWrapperRequest<'a> {
    pub rom_path: String,
    pub short_name: String,
    pub long_name: String,
    pub publisher: String,
    pub system_key: &'a str,
    pub core_key: &'a str,
    pub existing_title_id: Option<u64>,
    pub icon_rgb8: Option<&'a [u8]>,
    pub is_new_3ds: bool,
    pub cert_chain: &'a [u8],
}

/// Result of a completed wrapper install or core switch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildWrapperOutcome {
    pub installed: InstalledResult,
    pub prefs: Prefs,
}

/// Summary returned by a batch core update job.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CoreUpdateReport {
    pub batches: Vec<BatchOutcome>,
    pub updated: usize,
    pub failed: usize,
    pub cancelled: usize,
}

/// Options for a batch core update job.
pub struct CoreUpdateOptions<'a> {
    pub cert_chain: &'a [u8],
    pub is_new_3ds: bool,
    pub job_name: &'a str,
}

/// Loads `emu.ini`, falling back to defaults when unreadable.
#[inline(never)]
#[optimize(size)]
pub fn load_prefs(fs: &dyn Fs) -> Prefs {
    let Ok(bytes) = card::read_kept(fs, EMU_PREFS_PATH, MAX_EMU_PREFS_BYTES) else { return Prefs::default() };
    String::from_utf8(bytes).map_or_else(|_| Prefs::default(), |text| Prefs::parse(&text))
}

/// Saves `prefs` atomically to `emu.ini`.
#[inline(never)]
#[optimize(size)]
pub fn save_prefs(fs: &dyn Fs, prefs: &Prefs) -> io::Result<()> {
    card::ensure_dirs(fs, card::dirs::APP)?;
    card::write_whole(fs, EMU_PREFS_PATH, prefs.format().as_bytes())
}

/// Updates one game target in `emu.ini`.
#[inline(never)]
#[optimize(size)]
pub fn set_game_pref(fs: &dyn Fs, rom_path: &str, target: LaunchTarget) -> io::Result<Prefs> {
    let _guard = PREFS_LOCK.locked();
    let mut prefs = load_prefs(fs);
    if !prefs.set_game(rom_path, target) {
        return Err(Failure::InvalidRequest.io(io::ErrorKind::InvalidInput));
    }
    save_prefs(fs, &prefs)?;
    Ok(prefs)
}

fn can_remove_wrapper(titles: &dyn Titles, id: u64, media: Media) -> bool {
    media != Media::GameCard
        && id != title_id::OWN
        && !title_id::is_system(id)
        && titles.own_title().is_none_or(|(own, _)| own != id)
}

/// Uninstalls the wrapper title, keeps files, and saves prefs.
#[inline(never)]
#[optimize(size)]
pub fn uninstall_wrapper_to_target(
    fs: &dyn Fs,
    titles: &dyn Titles,
    state: &Arc<State>,
    req: &RemoveWrapperRequest,
) -> Result<Prefs, Failure> {
    if !can_remove_wrapper(titles, req.title_id, req.media) {
        return Err(Failure::InvalidTitleId);
    }
    let job = Job::new(Kind::Uninstall, Subject::Title(req.name.clone()));
    let Some(active) = state.begin_unless(job, req.size, Reach::Anywhere, Job::removes_tickets) else {
        state.log(Note::title_uninstall_failed(&req.name, Failure::SweepRunning));
        return Err(Failure::SweepRunning);
    };
    if active.transfer.is_cancelled() {
        state.log(Note::title_uninstall_cancelled(&req.name, 0, 1));
        active.end(JobEnd::Cancelled);
        return Err(Failure::Cancelled);
    }
    if let Err(err) = titles.delete_title(req.title_id, req.media) {
        state.log(Note::title_uninstall_failed(&req.name, &err));
        let fail = Failure::of_io(&err);
        active.end(JobEnd::Failed(Fault::of_io(&err)));
        return Err(fail);
    }
    active.transfer.add_done(req.size);
    state.log(Note::title_uninstalled(&format!("{:016X}", req.title_id)));
    titles.forget_titles();
    match set_game_pref(fs, &req.rom_path, req.target.clone()) {
        Ok(prefs) => {
            active.end(JobEnd::Done);
            Ok(prefs)
        }
        Err(err) => {
            state.log(Note::save_failed(EMU_PREFS_PATH, &err));
            let fail = Failure::of_io(&err);
            active.end(JobEnd::Failed(Fault::of_io(&err)));
            Err(fail)
        }
    }
}

/// Checks that `<core_key>.kct` exists as a regular file on SD.
#[inline(never)]
#[optimize(size)]
pub fn cached_kct_path(fs: &dyn Fs, core_key: &str) -> Result<String, Failure> {
    let path = default_kct_path(core_key).map_err(SyncError::failure)?;
    match card::metadata(fs, &path) {
        Ok(Some(meta)) if !meta.is_folder => Ok(path),
        Ok(Some(_)) => Err(Failure::NotAFile),
        Ok(None) => Err(Failure::CoreMissing),
        Err(err) => Err(Failure::of_io(&err)),
    }
}

#[inline(never)]
#[optimize(size)]
fn resolve_kct_path(
    fs: &dyn Fs,
    state: &State,
    core_key: &str,
    is_new_3ds: bool,
    source: Option<&CoreSource<'_>>,
    stop: StopCheck<'_>,
) -> Result<String, Failure> {
    if let Some(src) = source {
        let req = CoreRequest { manifest: src.manifest, core_key, is_new_3ds };
        return src.sync.ensure_core_kct(fs, state, src.fetcher, &req, stop).map_err(SyncError::failure);
    }
    cached_kct_path(fs, core_key)
}

#[inline(never)]
#[optimize(size)]
fn open_verified_kct(
    fs: &dyn Fs,
    kct_path: &str,
    core_key: &str,
    is_new_3ds: bool,
) -> Result<(Box<Kct>, Box<dyn FileRead>), Failure> {
    let mut file = fs.open(kct_path).map_err(|err| match err.kind() {
        io::ErrorKind::NotFound => Failure::CoreMissing,
        _ => Failure::of_io(&err),
    })?;
    let kct = Box::new(Kct::read_from(file.as_mut()).map_err(|err| Failure::of_io(&err))?);
    if kct.meta.core != core_key {
        return Err(Failure::InvalidData);
    }
    if kct.is_new_3ds_only() && !is_new_3ds {
        return Err(Failure::NeedsNewConsole);
    }
    Ok((kct, file))
}

#[inline(never)]
#[optimize(size)]
fn choose_title_id(
    titles: &dyn Titles,
    core_key: &str,
    rom_path: &str,
    existing: Option<u64>,
) -> Result<(u64, InstallMode, Option<u64>), Failure> {
    if let Some(id) = existing.filter(|&id| is_safe_title_id(id)) {
        return Ok((id, InstallMode::Overwrite, None));
    }
    let listed = titles.titles(false).map_err(|err| Failure::of_io(&err))?;
    let id = allocate_title_id_with(core_key, rom_path, |candidate| listed.iter().any(|title| title.id == candidate))
        .ok_or(Failure::Failed)?;
    Ok((id, InstallMode::Replace, existing))
}

#[inline(never)]
#[optimize(size)]
fn end_install_job(
    state: &State,
    active: Active,
    name: &str,
    result: Result<BuildWrapperOutcome, Failure>,
) -> Result<BuildWrapperOutcome, Failure> {
    match result {
        Ok(outcome) => {
            state.log(Note::install_done(name, outcome.installed.total_bytes));
            active.end(JobEnd::Done);
            Ok(outcome)
        }
        Err(Failure::Cancelled) => {
            state.log(Note::install_cancelled(name, active.transfer.done()));
            active.end(JobEnd::Cancelled);
            Err(Failure::Cancelled)
        }
        Err(failure) => {
            state.log(Note::install_failed(name, active.transfer.done(), failure));
            active.end(JobEnd::Failed(failure.into()));
            Err(failure)
        }
    }
}

/// Streams a wrapped icon into title manager as a job.
#[inline(never)]
#[optimize(size)]
pub fn install_wrapper_job(
    fs: &dyn Fs,
    installs: &dyn Installs,
    titles: &dyn Titles,
    state: &Arc<State>,
    req: &BuildWrapperRequest<'_>,
    source: Option<&CoreSource<'_>>,
) -> Result<BuildWrapperOutcome, Failure> {
    let job = Job::new(Kind::Install, Subject::Title(req.short_name.clone()));
    let Some(active) = state.begin_unless(job, 0, Reach::Anywhere, Job::removes_tickets) else {
        state.log(Note::install_failed(&req.short_name, 0, Failure::SweepRunning));
        return Err(Failure::SweepRunning);
    };
    let transfer = active.transfer.clone();
    let stop = || transfer.is_cancelled();
    let result = (|| -> Result<BuildWrapperOutcome, Failure> {
        let kct_path = resolve_kct_path(fs, state, req.core_key, req.is_new_3ds, source, &stop)?;
        let (kct, mut kct_file) = open_verified_kct(fs, &kct_path, req.core_key, req.is_new_3ds)?;
        if stop() {
            return Err(Failure::Cancelled);
        }
        let (title_id, mode, old_non_safe) =
            choose_title_id(titles, req.core_key, &req.rom_path, req.existing_title_id)?;
        let wrap_req = WrapRequest {
            title_id,
            rom_path: req.rom_path.clone(),
            short_name: req.short_name.clone(),
            long_name: req.long_name.clone(),
            publisher: req.publisher.clone(),
            icon_rgb8: req.icon_rgb8,
            system_hint: req.system_key,
            mode,
            is_new_3ds: req.is_new_3ds,
            cert_chain: req.cert_chain,
        };
        let last_done = Mutex::new(0u64);
        let on_progress = |done: u64, total: u64| {
            transfer.set_total(total);
            let mut prev = last_done.locked();
            let delta = done.saturating_sub(*prev);
            if delta > 0 {
                transfer.add_done(delta);
                *prev = done;
            }
        };
        let installed =
            install_wrapped_with_progress(fs, installs, &kct, kct_file.as_mut(), &wrap_req, &stop, &on_progress)?;
        if let Some(old_id) = old_non_safe.filter(|&id| id != title_id && can_remove_wrapper(titles, id, Media::Sd))
            && let Err(err) = titles.delete_title(old_id, Media::Sd)
        {
            state.log(Note::title_uninstall_failed(&req.short_name, &err));
        }
        titles.forget_titles();
        let target = LaunchTarget::HomeIcon { core: Some(req.core_key.to_string()) };
        let prefs = set_game_pref(fs, &req.rom_path, target).map_err(|err| Failure::of_io(&err))?;
        Ok(BuildWrapperOutcome { installed, prefs })
    })();
    end_install_job(state, active, &req.short_name, result)
}

#[inline(never)]
#[optimize(size)]
fn skipped_batch(batch: &CoreUpdateBatch, template_error: Option<Failure>, outcome: &GameOutcome) -> BatchOutcome {
    let results =
        batch.games.iter().map(|game| GameUpdateResult { title_id: game.title_id, outcome: outcome.clone() }).collect();
    BatchOutcome { core: batch.core.clone(), target_ver: batch.target_ver, template_error, results }
}

/// Plans, fetches each `.kct` once, and overwrites outdated wrappers.
#[inline(never)]
#[optimize(size)]
pub fn run_core_updates(
    fs: &dyn Fs,
    installs: &dyn Installs,
    titles: &dyn Titles,
    state: &Arc<State>,
    source: &CoreSource<'_>,
    installed: &[InstalledWrapper],
    options: &CoreUpdateOptions<'_>,
) -> Result<CoreUpdateReport, Failure> {
    let plan = CoreUpdatePlan::build(installed, source.manifest, options.is_new_3ds);
    if plan.is_empty() {
        return Ok(CoreUpdateReport::default());
    }
    let total_games = plan.game_count() as u64;
    let job = Job::new(Kind::Install, Subject::Title(options.job_name.into()));
    let Some(active) = state.begin_unless(job, total_games, Reach::Anywhere, Job::removes_tickets) else {
        state.log(Note::install_failed(options.job_name, 0, Failure::SweepRunning));
        return Err(Failure::SweepRunning);
    };
    active.transfer.set_counts_items(true);
    let transfer = active.transfer.clone();
    let stop = || transfer.is_cancelled();

    let mut report = CoreUpdateReport::default();
    let mut total_bytes = 0u64;
    let mut first_failure: Option<Failure> = None;
    let mut stopped = false;

    for batch in &plan.batches {
        if stopped || stop() {
            stopped = true;
            let outcome = skipped_batch(batch, None, &GameOutcome::SkippedCancelled);
            report.cancelled += outcome.cancelled_count();
            report.batches.push(outcome);
            continue;
        }
        let req = CoreRequest { manifest: source.manifest, core_key: &batch.core, is_new_3ds: options.is_new_3ds };
        let kct_path = match source.sync.ensure_core_kct(fs, state, source.fetcher, &req, &stop) {
            Ok(path) => path,
            Err(err) if err.failure() == Failure::Cancelled => {
                stopped = true;
                let outcome = skipped_batch(batch, None, &GameOutcome::SkippedCancelled);
                report.cancelled += outcome.cancelled_count();
                report.batches.push(outcome);
                continue;
            }
            Err(err) => {
                let fail = err.failure();
                first_failure.get_or_insert(fail);
                let outcome = skipped_batch(batch, Some(fail), &GameOutcome::Failed(fail));
                report.failed += outcome.failed_count();
                report.batches.push(outcome);
                continue;
            }
        };
        let on_game = |res: &GameUpdateResult| {
            if !matches!(res.outcome, GameOutcome::SkippedCancelled | GameOutcome::Failed(Failure::Cancelled)) {
                transfer.add_done(1);
            }
        };
        let update =
            BatchUpdate { kct_path: &kct_path, batch, cert_chain: options.cert_chain, is_new_3ds: options.is_new_3ds };
        let outcome = update_core_batch_with_progress(fs, installs, &update, &stop, &on_game);
        for item in &outcome.results {
            match &item.outcome {
                GameOutcome::Updated(done) => total_bytes = total_bytes.saturating_add(done.total_bytes),
                GameOutcome::Failed(Failure::Cancelled) | GameOutcome::SkippedCancelled => stopped = true,
                GameOutcome::Failed(fail) => {
                    first_failure.get_or_insert(*fail);
                }
            }
        }
        report.updated += outcome.updated_count();
        report.failed += outcome.failed_count();
        report.cancelled += outcome.cancelled_count();
        report.batches.push(outcome);
    }

    if report.updated > 0 {
        titles.forget_titles();
    }
    if stopped || stop() {
        state.log(Note::install_cancelled(options.job_name, total_bytes));
        active.end(JobEnd::Cancelled);
    } else if let Some(fail) = first_failure {
        state.log(Note::install_failed(options.job_name, total_bytes, fail));
        active.end(JobEnd::Failed(fail.into()));
    } else {
        state.log(Note::install_done(options.job_name, total_bytes));
        active.end(JobEnd::Done);
    }
    Ok(report)
}
