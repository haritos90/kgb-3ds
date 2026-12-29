//! Activity jobs for wrapper conversions and batch core updates.

mod updates;

use std::io;
use std::sync::Arc;

pub use updates::{CoreUpdateOptions, CoreUpdateReport, collect_installed_wrappers, run_core_updates};

use super::super::cache_fs::{CoreGuard, default_kct_path};
use super::super::install::{
    BatchHooks, GameOutcome, GameUpdateResult, InstalledResult, StopRef, WrapHooks, WrapRequest, install_with_hooks,
    open_manifest_kct,
};
use super::super::kct::Kct;
use super::super::manifest::Manifest;
use super::super::romfs;
use super::super::{allocate_title_id_with, is_safe_title_id};
use super::{CoreFetcher, CoreRequest, CoreSync, SyncError};
use crate::card;
use crate::catalog;
use crate::emu::StandaloneEmu;
pub use crate::emu::prefs::PREFS_FILE as EMU_PREFS_PATH;
use crate::emu::prefs::{self, LaunchTarget, PREFS_FILE, Prefs};
use crate::failure::{Failure, Fault};
use crate::paths;
use crate::platform::{FileRead, Fs, InstallMode, Installs, Media, Title, Titles};
use crate::retroarch::System;
use crate::state::{Active, Job, JobEnd, Kind, Note, Reach, State, Subject, Transfer};
use crate::title_id;

const TWILIGHT_TITLE: u64 = 0x0004_8004_5352_4C41;
const RETROARCH_UNIQUE_START: u32 = 0xBAC00;
const RETROARCH_UNIQUE_END: u32 = 0xBACFF;

/// Error from a wrapper conversion, tracking AM mutation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConvertError {
    pub failure: Failure,
    pub titles_changed: bool,
}

impl From<Failure> for ConvertError {
    fn from(failure: Failure) -> ConvertError {
        ConvertError { failure, titles_changed: false }
    }
}

/// Optional online core template source for verified downloads.
pub struct CoreSource<'a> {
    pub sync: &'a CoreSync,
    pub manifest: &'a Manifest,
    pub fetcher: &'a dyn CoreFetcher,
}

/// Template resolution mode for wrapper installation jobs.
pub enum CoreTemplateSource<'a> {
    LocalCache,
    Manifest(&'a CoreSource<'a>),
    Live { sync: &'a CoreSync, fetcher: &'a dyn CoreFetcher, allow_network: bool },
}

/// Shared cancellation check backed by an active job transfer.
pub fn transfer_stopped(transfer: &Transfer) -> impl Fn() -> bool + Sync + '_ {
    move || transfer.is_cancelled()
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

pub(super) struct TransferHooks<'a> {
    pub(super) transfer: &'a Transfer,
    pub(super) tracks_bytes: bool,
}

impl WrapHooks for TransferHooks<'_> {
    fn is_stopped(&self) -> bool {
        self.transfer.is_cancelled()
    }

    fn stop_ref(&self) -> StopRef<'_> {
        StopRef::Atomic(self.transfer.cancel_flag())
    }

    #[optimize(size)]
    fn on_total(&self, total: u64) {
        if self.tracks_bytes {
            self.transfer.set_total(total);
        }
    }

    #[optimize(size)]
    fn on_advance(&self, delta: u64, _written: u64, _total: u64) {
        if self.tracks_bytes && delta > 0 {
            self.transfer.add_done(delta);
        }
    }
}

impl BatchHooks for TransferHooks<'_> {
    #[optimize(size)]
    fn on_game(&self, res: &GameUpdateResult) {
        if !matches!(res.outcome, GameOutcome::SkippedCancelled | GameOutcome::Failed(Failure::Cancelled)) {
            self.transfer.add_done(1);
        }
    }
}

/// Loads `emu.ini`, falling back to defaults when unreadable.
#[inline(never)]
#[optimize(size)]
pub fn load_prefs(fs: &dyn Fs) -> Prefs {
    prefs::load(fs).unwrap_or_default()
}

/// Saves `prefs` atomically to `emu.ini`.
#[inline(never)]
#[optimize(size)]
pub fn save_prefs(fs: &dyn Fs, prefs: &Prefs) -> io::Result<()> {
    prefs::save(fs, prefs)
}

/// Updates one game target in `emu.ini`.
#[inline(never)]
#[optimize(size)]
pub fn set_game_pref(fs: &dyn Fs, rom_path: &str, target: LaunchTarget) -> io::Result<Prefs> {
    prefs::set_game(fs, rom_path, target)
}

/// Whether `id` is a protected system, app, or emulator title.
#[optimize(size)]
pub fn is_protected_title(id: u64) -> bool {
    let unique = (title_id::low(id) >> 8) & 0x000F_FFFF;
    let is_retroarch = title_id::high(id) == title_id::GAME
        && ((RETROARCH_UNIQUE_START..=RETROARCH_UNIQUE_END).contains(&unique)
            || System::ALL.iter().flat_map(|sys| sys.cores()).any(|core| core.title_id() == id));
    id == title_id::OWN
        || id == TWILIGHT_TITLE
        || title_id::high(id) != title_id::GAME
        || title_id::is_system(id)
        || catalog::is_system_app(id)
        || StandaloneEmu::ALL.iter().any(|emu| emu.matches_id(id))
        || is_retroarch
}

#[optimize(size)]
fn verify_backing_rom(fs: &dyn Fs, rom_path: &str) -> Result<(), Failure> {
    romfs::format_path_txt(rom_path).map_err(|err| Failure::of_io(&err))?;
    match card::metadata(fs, rom_path) {
        Ok(Some(meta)) if !meta.is_folder => Ok(()),
        Ok(Some(_)) => Err(Failure::NotAFile),
        Ok(None) => Err(Failure::NotFound),
        Err(err) => Err(Failure::of_io(&err)),
    }
}

#[optimize(size)]
fn check_game_pref(fs: &dyn Fs, rom_path: &str, target: &LaunchTarget) -> Result<(), Failure> {
    let mut prefs = load_prefs(fs);
    if prefs.set_game(rom_path, target.clone()) { Ok(()) } else { Err(Failure::InvalidRequest) }
}

/// Verifies `id` is an SD wrapper backing `rom_path` and removable.
#[inline(never)]
#[optimize(size)]
fn verify_removable_in(
    listed: &[Title],
    own: Option<(u64, Media)>,
    id: u64,
    media: Media,
    rom_path: &str,
) -> Result<(), Failure> {
    if media != Media::Sd || is_protected_title(id) || own.is_some_and(|(own_id, _)| own_id == id) {
        return Err(Failure::InvalidTitleId);
    }
    let title =
        listed.iter().find(|entry| entry.id == id && entry.media == Some(Media::Sd)).ok_or(Failure::UnknownTitle)?;
    match title.starts.as_deref() {
        Some(starts) => {
            let matches_rom =
                starts.is_there == Some(true) && starts.card_path().is_some_and(|path| paths::is_same(path, rom_path));
            if matches_rom { Ok(()) } else { Err(Failure::InvalidTitleId) }
        }
        None => {
            if is_safe_title_id(id) {
                Ok(())
            } else {
                Err(Failure::InvalidTitleId)
            }
        }
    }
}

/// Uninstalls the wrapper title, keeps files, and saves prefs.
#[inline(never)]
#[optimize(size)]
pub fn uninstall_wrapper_to_target(
    fs: &dyn Fs,
    titles: &dyn Titles,
    state: &Arc<State>,
    req: &RemoveWrapperRequest,
) -> Result<Prefs, ConvertError> {
    verify_backing_rom(fs, &req.rom_path)?;
    check_game_pref(fs, &req.rom_path, &req.target)?;
    let listed = titles.titles(false).map_err(|err| Failure::of_io(&err))?;
    verify_removable_in(&listed, titles.own_title(), req.title_id, req.media, &req.rom_path)?;

    let job = Job::new(Kind::Uninstall, Subject::Title(req.name.clone()));
    let Some(active) = state.begin_unless(job, req.size, Reach::Anywhere, Job::removes_tickets) else {
        state.log(Note::title_uninstall_failed(&req.name, Failure::SweepRunning));
        return Err(Failure::SweepRunning.into());
    };
    if active.transfer.is_cancelled() {
        state.log(Note::title_uninstall_cancelled(&req.name, 0, 1));
        active.end(JobEnd::Cancelled);
        return Err(Failure::Cancelled.into());
    }
    if let Err(err) = titles.delete_title(req.title_id, req.media) {
        state.log(Note::title_uninstall_failed(&req.name, &err));
        let fail = Failure::of_io(&err);
        active.end(JobEnd::Failed(Fault::of_io(&err)));
        return Err(fail.into());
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
            state.log(Note::save_failed(PREFS_FILE, &err));
            let fail = Failure::of_io(&err);
            active.end(JobEnd::Failed(Fault::of_io(&err)));
            Err(ConvertError { failure: fail, titles_changed: true })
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

/// Opened verified template paired with its optional cache guard.
struct OpenedKct {
    kct: Box<Kct>,
    file: Box<dyn FileRead>,
    _guard: Option<CoreGuard>,
}

#[inline(never)]
#[optimize(size)]
fn open_from_source(
    fs: &dyn Fs,
    state: &State,
    core_key: &str,
    is_new_3ds: bool,
    src: &CoreSource<'_>,
    hooks: &TransferHooks<'_>,
) -> Result<OpenedKct, Failure> {
    let stop = transfer_stopped(hooks.transfer);
    let req = CoreRequest { manifest: src.manifest, core_key, is_new_3ds };
    let (path, guard) =
        src.sync.ensure_core_kct_guarded(fs, state, src.fetcher, &req, &stop).map_err(SyncError::failure)?;
    let entry = src.manifest.core(core_key).ok_or(Failure::CoreMissing)?;
    let (kct, file) = open_manifest_kct(fs, &path, entry, is_new_3ds, hooks)?;
    Ok(OpenedKct { kct, file, _guard: Some(guard) })
}

#[inline(never)]
#[optimize(size)]
fn open_job_kct(
    fs: &dyn Fs,
    state: &State,
    core_key: &str,
    is_new_3ds: bool,
    source: &CoreTemplateSource<'_>,
    hooks: &TransferHooks<'_>,
) -> Result<OpenedKct, Failure> {
    match source {
        CoreTemplateSource::Manifest(src) => open_from_source(fs, state, core_key, is_new_3ds, src, hooks),
        CoreTemplateSource::Live { sync, fetcher, allow_network } => {
            let stop = transfer_stopped(hooks.transfer);
            let manifest = sync
                .resolve_manifest_for_core(fs, *fetcher, core_key, *allow_network, &stop)
                .map_err(SyncError::failure)?;
            let src = CoreSource { sync, manifest: &manifest, fetcher: *fetcher };
            open_from_source(fs, state, core_key, is_new_3ds, &src, hooks)
        }
        CoreTemplateSource::LocalCache => {
            let path = cached_kct_path(fs, core_key)?;
            let (kct, file) = open_verified_kct(fs, &path, core_key, is_new_3ds)?;
            Ok(OpenedKct { kct, file, _guard: None })
        }
    }
}

#[inline(never)]
#[optimize(size)]
fn choose_title_id(
    titles: &dyn Titles,
    core_key: &str,
    rom_path: &str,
    existing: Option<u64>,
) -> Result<(u64, InstallMode, Option<u64>), Failure> {
    let listed = titles.titles(false).map_err(|err| Failure::of_io(&err))?;
    if let Some(old_id) = existing {
        verify_removable_in(&listed, titles.own_title(), old_id, Media::Sd, rom_path)?;
        if is_safe_title_id(old_id) {
            return Ok((old_id, InstallMode::Overwrite, None));
        }
    }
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
    result: Result<BuildWrapperOutcome, ConvertError>,
) -> Result<BuildWrapperOutcome, ConvertError> {
    match result {
        Ok(outcome) => {
            state.log(Note::install_done(name, outcome.installed.total_bytes));
            active.end(JobEnd::Done);
            Ok(outcome)
        }
        Err(err) if err.failure == Failure::Cancelled => {
            state.log(Note::install_cancelled(name, active.transfer.done()));
            active.end(JobEnd::Cancelled);
            Err(err)
        }
        Err(err) => {
            state.log(Note::install_failed(name, active.transfer.done(), err.failure));
            active.end(JobEnd::Failed(err.failure.into()));
            Err(err)
        }
    }
}

/// Streams a wrapped icon with template source and certs.
#[inline(never)]
#[optimize(size)]
pub fn install_wrapper_with_source<F: FnOnce() -> io::Result<Vec<u8>>>(
    fs: &dyn Fs,
    installs: &dyn Installs,
    titles: &dyn Titles,
    state: &Arc<State>,
    req: &BuildWrapperRequest<'_>,
    source: &CoreTemplateSource<'_>,
    load_certs: F,
) -> Result<BuildWrapperOutcome, ConvertError> {
    let job = Job::new(Kind::Install, Subject::Title(req.short_name.clone()));
    let Some(active) = state.begin_unless(job, 0, Reach::Anywhere, Job::removes_tickets) else {
        state.log(Note::install_failed(&req.short_name, 0, Failure::SweepRunning));
        return Err(Failure::SweepRunning.into());
    };
    let transfer = active.transfer.clone();
    let hooks = TransferHooks { transfer: &transfer, tracks_bytes: true };
    let preverify_code = matches!(source, CoreTemplateSource::LocalCache);
    let result = (|| -> Result<BuildWrapperOutcome, ConvertError> {
        let OpenedKct { kct, file: mut kct_file, _guard: _core_guard } =
            open_job_kct(fs, state, req.core_key, req.is_new_3ds, source, &hooks)?;
        if hooks.is_stopped() {
            return Err(Failure::Cancelled.into());
        }
        verify_backing_rom(fs, &req.rom_path)?;
        let target = LaunchTarget::HomeIcon { core: Some(req.core_key.to_string()) };
        check_game_pref(fs, &req.rom_path, &target)?;
        let (title_id, mode, old_non_safe) =
            choose_title_id(titles, req.core_key, &req.rom_path, req.existing_title_id)?;
        let loaded_certs =
            if req.cert_chain.is_empty() { Some(load_certs().map_err(|err| Failure::of_io(&err))?) } else { None };
        let cert_chain = loaded_certs.as_deref().unwrap_or(req.cert_chain);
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
            cert_chain,
        };
        let installed = install_with_hooks(fs, installs, &kct, kct_file.as_mut(), &wrap_req, &hooks, preverify_code)?;
        if let Some(old_id) = old_non_safe.filter(|&id| id != title_id)
            && let Err(err) = titles.delete_title(old_id, Media::Sd)
        {
            state.log(Note::title_uninstall_failed(&req.short_name, &err));
        }
        titles.forget_titles();
        let prefs = set_game_pref(fs, &req.rom_path, target)
            .map_err(|err| ConvertError { failure: Failure::of_io(&err), titles_changed: true })?;
        Ok(BuildWrapperOutcome { installed, prefs })
    })();
    end_install_job(state, active, &req.short_name, result)
}

/// Streams a wrapped icon using a deferred cert chain loader.
#[inline(never)]
#[optimize(size)]
pub fn install_wrapper_with_certs<F: FnOnce() -> io::Result<Vec<u8>>>(
    fs: &dyn Fs,
    installs: &dyn Installs,
    titles: &dyn Titles,
    state: &Arc<State>,
    req: &BuildWrapperRequest<'_>,
    source: Option<&CoreSource<'_>>,
    load_certs: F,
) -> Result<BuildWrapperOutcome, ConvertError> {
    let mode = source.map_or(CoreTemplateSource::LocalCache, CoreTemplateSource::Manifest);
    install_wrapper_with_source(fs, installs, titles, state, req, &mode, load_certs)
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
) -> Result<BuildWrapperOutcome, ConvertError> {
    install_wrapper_with_certs(fs, installs, titles, state, req, source, || {
        Err(Failure::CertificatesMissing.io(io::ErrorKind::InvalidInput))
    })
}
