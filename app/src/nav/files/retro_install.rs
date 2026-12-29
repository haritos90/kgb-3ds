//! Off-thread retro ROM placement and HOME Menu icon installation.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use server::emu::ConsoleModel;
use server::emu::install_plan::{RetroInstallPlan, exceeds_home_limit, existing_wrapper_for, plan_retro_install};
use server::emu::prefs::LaunchTarget;
use server::failure::{Failure, Fault};
use server::files::{self as jobs, Job};
use server::install::Installer;
use server::paths;
use server::platform::{Entry, Fs, Media, Title, Worker};
use server::retroarch::System;
use server::state::{self, JobEnd, Note, Reach, State, Subject};
use server::toast::Toast;
use server::wrap::sync::WebCoreFetcher;
use server::wrap::sync::jobs::{
    BuildWrapperOutcome, BuildWrapperRequest, CoreTemplateSource, install_wrapper_with_source,
};
use ui::Label;

use super::work;
use crate::app::App;
use crate::language;
use crate::nav::system::WorkGuard;
use crate::nav::{CoreSourceConfig, Frame, Refusals, Signals};
use crate::platform::Platform;

/// Core template source paired with live network availability.
struct LiveCore {
    source: Box<CoreSourceConfig>,
    has_wifi: bool,
}

/// Releases single-flight gate, work guard, and wakes UI on drop.
struct RunGuard {
    busy: Arc<AtomicBool>,
    signals: &'static Signals,
    work: Option<WorkGuard>,
}

impl Drop for RunGuard {
    fn drop(&mut self) {
        self.busy.store(false, Ordering::Release);
        self.work.take();
        self.signals.mark_finished();
    }
}

/// How a lone retro ROM installs from Files Options.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum RetroTarget {
    /// Installs a HOME Menu icon, copying first if needed.
    HomeMenu,
    /// Copies the ROM into its system folder alone.
    Folder(String),
}

/// Computes the install plan for `entry` against `titles`, without I/O.
#[inline(never)]
#[optimize(size)]
fn plan_for_titles(app: &App, dir: &str, entry: &Entry, titles: &[Title]) -> Option<(System, RetroInstallPlan)> {
    let path = paths::join(dir, &entry.name);
    let system = System::of(&path)?;
    let prefs = app.emu_prefs.current();
    let model = ConsoleModel::from_is_new(app.plat.is_new_3ds());
    let plan = plan_retro_install(&path, system, &prefs, model, titles)?;
    Some((system, plan))
}

/// Computes the install plan for `entry` using live known titles.
#[inline(never)]
#[optimize(size)]
pub(super) fn plan_for_entry(app: &App, dir: &str, entry: &Entry) -> Option<(System, RetroInstallPlan)> {
    match app.plat.with_known_titles_now(|titles, _| plan_for_titles(app, dir, entry, titles)) {
        Some(plan) => plan,
        None => plan_for_titles(app, dir, entry, &[]),
    }
}

/// Summarizes `entry`'s install target for Files Options, without I/O.
#[inline(never)]
#[optimize(size)]
pub(super) fn target_for(app: &App, dir: &str, entry: &Entry) -> Option<RetroTarget> {
    let (_, plan) = plan_for_entry(app, dir, entry)?;
    target_of(&plan)
}

/// Starts a retro ROM install when `entry` is actionable.
#[inline(never)]
#[optimize(size)]
pub(super) fn try_install(frame: &Frame, dir: &str, entry: &Entry, path: &str) -> bool {
    let Some((system, plan)) = plan_for_entry(frame.app, dir, entry) else { return false };
    if !plan.is_actionable() {
        return false;
    }
    install(frame.app, path.to_string(), system, plan, frame.status.has_wifi)
}

/// Summarizes `plan` for the Files Options Install cell.
#[optimize(size)]
fn target_of(plan: &RetroInstallPlan) -> Option<RetroTarget> {
    if !plan.is_actionable() {
        return None;
    }
    if plan.install_home_icon.is_some() && !plan.home_limit_exceeded {
        return Some(RetroTarget::HomeMenu);
    }
    if plan.needs_copy {
        return Some(RetroTarget::Folder(plan.dest_dir.clone()));
    }
    Some(RetroTarget::HomeMenu)
}

/// Copies `rom_path` into `dest_dir`; returns false to abort installation.
#[inline(never)]
#[optimize(size)]
fn copy_rom_step(sd: &dyn Fs, state: &Arc<State>, refusals: &Refusals, rom_path: &str, dest_dir: &str) -> bool {
    match jobs::copy_into_checked(sd, state, rom_path, dest_dir, Reach::Anywhere) {
        JobEnd::Done => true,
        JobEnd::Failed(fault) | JobEnd::Dropped(fault) | JobEnd::Warned(fault) => {
            if !state.is_closing() {
                refusals.because(Toast::NotCopied, fault.failure);
            }
            false
        }
        JobEnd::Cancelled | JobEnd::Newer(_) | JobEnd::Ready => false,
    }
}

/// Checks live titles against existing wrappers and the 300-title cap.
#[inline(never)]
#[optimize(size)]
fn allow_wrapper_build(
    plat: &dyn Platform,
    state: &State,
    refusals: &Refusals,
    game_name: &str,
    core_key: &str,
    dest_path: &str,
) -> bool {
    let live_titles = match plat.titles(false) {
        Ok(titles) => titles,
        Err(err) => {
            if !state.is_closing() {
                state.log(Note::install_refused(game_name, Fault::of_io(&err)));
                refusals.because(Toast::NotStarted, Failure::of_io(&err));
            }
            return false;
        }
    };
    if state.is_closing() {
        return false;
    }
    if existing_wrapper_for(&live_titles, dest_path).is_some() {
        return false;
    }
    if live_titles.iter().any(|title| title.media == Some(Media::Sd) && title.is_reading()) {
        state.log(Note::install_refused(game_name, Failure::TitlesUnread));
        refusals.because(Toast::NotStarted, Failure::TitlesUnread);
        return false;
    }
    if exceeds_home_limit(&live_titles, core_key, dest_path) {
        let reason = language::string(Label::PromptHomeLimitTitle);
        state.log(Note::install_refused(
            game_name,
            Fault { failure: Failure::StorageFull, detail: Some(reason.clone()) },
        ));
        refusals.toast(Toast::NotStarted, &[&reason]);
        return false;
    }
    true
}

/// Logs and toasts a wrapper refusal, rechecking if copied.
#[inline(never)]
#[optimize(size)]
fn refuse_wrapper(
    plat: &dyn Platform,
    state: &State,
    refusals: &Refusals,
    game_name: &str,
    fault: Fault,
    copied_rom: bool,
) {
    if state.is_closing() {
        return;
    }
    let failure = fault.failure;
    state.log(Note::install_refused(game_name, fault));
    refusals.because(Toast::NotStarted, failure);
    if copied_rom {
        plat.recheck_games();
    }
}

/// Opens the installer for a wrapper, refusing errors.
#[inline(never)]
#[optimize(size)]
fn open_wrapper_installer(
    plat: &dyn Platform,
    state: &State,
    refusals: &Refusals,
    game_name: &str,
    copied_rom: bool,
    open: impl FnOnce() -> io::Result<Arc<Installer>>,
) -> Option<Arc<Installer>> {
    if state.is_closing() {
        return None;
    }
    match open() {
        Ok(installer) if !state.is_closing() => Some(installer),
        Ok(_) => None,
        Err(err) => {
            refuse_wrapper(plat, state, refusals, game_name, Fault::of_io(&err), copied_rom);
            None
        }
    }
}

/// Runs the wrapper install and reports any failure.
#[inline(never)]
#[optimize(size)]
fn install_wrapper_step(
    sd: &dyn Fs,
    plat: &dyn Platform,
    state: &Arc<State>,
    refusals: &Refusals,
    core: &LiveCore,
    req: &BuildWrapperRequest<'_>,
    copied_rom: bool,
) -> Option<BuildWrapperOutcome> {
    let sync = match core.source.sync() {
        Ok(sync) => sync,
        Err(fail) => {
            refuse_wrapper(plat, state, refusals, &req.short_name, fail.into(), copied_rom);
            return None;
        }
    };
    let fetcher = WebCoreFetcher::new(plat);
    let template_source = match sync.as_ref() {
        Some(sync) => CoreTemplateSource::Live { sync, fetcher: &fetcher, allow_network: core.has_wifi },
        None => CoreTemplateSource::LocalCache,
    };
    match install_wrapper_with_source(sd, plat, plat, state, req, &template_source, || plat.cert_chain()) {
        Ok(outcome) => Some(outcome),
        Err(err) => {
            // Keep any copied ROM intact when wrapper building fails.
            if err.failure != Failure::Cancelled && !state.is_closing() {
                refusals.because(Toast::NotStarted, err.fault);
            }
            if (copied_rom || err.titles_changed) && !state.is_closing() {
                plat.recheck_games();
            }
            None
        }
    }
}

/// Copies a retro ROM and builds its HOME Menu icon.
#[inline(never)]
#[optimize(size)]
pub(super) fn install(app: &App, rom_path: String, system: System, plan: RetroInstallPlan, has_wifi: bool) -> bool {
    if !plan.is_actionable() || app.state.is_closing() {
        return false;
    }
    if work::refuses_undo(app, &[&rom_path, &plan.dest_path], Toast::NotCopied, Note::copy_item_failed) {
        return false;
    }
    let file_name = paths::name(&plan.dest_path);
    let stem = paths::stem(file_name);
    let game_name = if stem.is_empty() { file_name.to_string() } else { stem.to_string() };
    if app.retro_install_busy.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_err() {
        app.state.log(Note::install_refused(&game_name, Failure::AlreadyRunning));
        app.refusals.because(Toast::NotStarted, Failure::AlreadyRunning);
        return false;
    }
    let (sd, plat, state, refusals, emu_sync, open_installer) = (
        app.sd.clone(),
        app.plat.clone(),
        app.state.clone(),
        app.refusals.clone(),
        app.emu_prefs.sync_handle(),
        app.installer_opener(),
    );
    let live_core = LiveCore { source: app.core_source.clone(), has_wifi };
    let guard =
        RunGuard { busy: app.retro_install_busy.clone(), signals: app.signals, work: Some(emu_sync.begin_work()) };
    let is_new_3ds = app.plat.is_new_3ds();
    let publisher = language::string(system.name());
    let job = if plan.needs_copy {
        jobs::job(Job::Copy, std::slice::from_ref(&rom_path))
    } else {
        state::Job::new(state::Kind::Install, Subject::Title(game_name.clone()))
    };
    let run = Box::new(move || {
        let _guard = guard;
        let mut copied_rom = false;
        if plan.needs_copy {
            if state.is_closing() {
                return;
            }
            if !copy_rom_step(sd.as_ref(), &state, &refusals, &rom_path, &plan.dest_dir) {
                return;
            }
            copied_rom = true;
        }
        let Some(core_key) = plan.install_home_icon.as_deref() else {
            if copied_rom && !state.is_closing() {
                plat.recheck_games();
            }
            return;
        };
        let Some(installer) =
            open_wrapper_installer(plat.as_ref(), &state, &refusals, &game_name, copied_rom, open_installer)
        else {
            return;
        };
        // Installs wait until wrapper installation ends.
        let Some(_held) = installer.hold() else {
            let failure = if state.is_removing_tickets() { Failure::SweepRunning } else { Failure::AlreadyRunning };
            refuse_wrapper(plat.as_ref(), &state, &refusals, &game_name, failure.into(), copied_rom);
            return;
        };
        if !allow_wrapper_build(plat.as_ref(), &state, &refusals, &game_name, core_key, &plan.dest_path) {
            if copied_rom && !state.is_closing() {
                plat.recheck_games();
            }
            return;
        }
        if state.is_closing() {
            return;
        }
        let turn_before = emu_sync.save_turn();
        let target = LaunchTarget::HomeIcon { core: Some(core_key.to_string()) };
        let req = BuildWrapperRequest {
            rom_path: plan.dest_path.clone(),
            short_name: game_name.clone(),
            long_name: game_name,
            publisher,
            system_key: plan.emu_key,
            core_key,
            existing_title_id: None,
            icon_rgb8: None,
            is_new_3ds,
            cert_chain: &[],
        };
        if let Some(outcome) =
            install_wrapper_step(sd.as_ref(), plat.as_ref(), &state, &refusals, &live_core, &req, copied_rom)
        {
            emu_sync.merge_game(sd.as_ref(), &state, &plan.dest_path, target, &outcome.prefs, turn_before);
            plat.recheck_games();
        }
    });
    work::begin(app, Worker::Copy, &job, run)
}

#[cfg(test)]
mod tests;
