//! Candidate collection, offload confirmation notice, and background worker.

use std::io;
use std::sync::Arc;

use server::emu::limits::{self, Candidate, Packaging};
use server::emu::prefs::LaunchTarget;
use server::failure::{Failure, Fault};
use server::install::Installer;
use server::platform::{Media, Runner, Title};
use server::state::State;
use server::toast::Toast;
use server::wrap::is_safe_title_id;
use server::wrap::sync::jobs::{RemoveWrapperRequest, is_protected_title, uninstall_wrapper_to_target};
use ui::Label;
use ui::model::{Bottom, Command, Key, Line, Notice, Tone};
use ui::pace::Stamp;

use crate::app::App;
use crate::language;
use crate::nav::Lane;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CandidateKind {
    RomIcon,
    Forwarder,
    DsiWareForwarder,
}

impl CandidateKind {
    pub(super) fn label(self) -> Label {
        match self {
            CandidateKind::RomIcon => Label::LimitsTagRomIcon,
            CandidateKind::Forwarder => Label::LimitsTagForwarder,
            CandidateKind::DsiWareForwarder => Label::LimitsTagDsiware,
        }
    }
}

pub(super) struct CandidateRow {
    pub(super) title_id: u64,
    pub(super) media: Media,
    pub(super) size: u64,
    pub(super) name: String,
    pub(super) kind: CandidateKind,
    pub(super) rom_path: Option<String>,
    pub(super) core: Option<String>,
    pub(super) can_offload: bool,
}

/// Offload confirmation state for one selected ROM icon.
pub(super) struct ConfirmState {
    pub(super) title_id: u64,
    pub(super) media: Media,
    pub(super) size: u64,
    pub(super) name: String,
    pub(super) rom_path: String,
    pub(super) core: Option<String>,
}

/// Result returned when an offload worker finishes.
pub(super) struct OffloadOutcome {
    pub(super) result: Result<(), Fault>,
    pub(super) removed: Option<(u64, Media)>,
}

/// Off-thread wrapper offload lane and confirmation sheet state.
#[derive(Default)]
pub(super) struct Offload {
    pub(super) confirm: Option<ConfirmState>,
    active_title: Option<(u64, Media)>,
    pub(super) lane: Lane<OffloadOutcome>,
}

/// Collects verified offload candidates sorted by name and ID.
#[inline(never)]
#[optimize(size)]
pub(super) fn collect_candidates(titles: &[Title], own_id: Option<u64>) -> Vec<CandidateRow> {
    let mut rows: Vec<CandidateRow> = Vec::new();
    for title in titles {
        let Some(media) = title.media else { continue };
        let packaging = limits::packaging_of(title);
        let starts = title.starts.as_deref();
        let has_backing_rom = starts.is_some_and(|starts| starts.is_there == Some(true));
        if !limits::is_offload_eligible(&Candidate { title, packaging, has_backing_rom }) {
            continue;
        }
        if rows.iter().any(|row| row.title_id == title.id && row.media == media) {
            continue;
        }
        let name = if title.name.is_empty() { format!("{:016X}", title.id) } else { title.name.clone() };
        let kind = if limits::is_dsiware_slot(title) {
            CandidateKind::DsiWareForwarder
        } else if packaging == Packaging::RomOutsideForwarder {
            CandidateKind::Forwarder
        } else {
            CandidateKind::RomIcon
        };
        let rom_path = starts.and_then(|starts| starts.card_path()).map(str::to_string);
        let core = match starts.map(|starts| &starts.runner) {
            Some(Runner::Core(info)) if !info.key.is_empty() => Some(info.key.clone()),
            _ => None,
        };
        let can_offload = kind == CandidateKind::RomIcon
            && media == Media::Sd
            && is_safe_title_id(title.id)
            && !is_protected_title(title.id)
            && own_id != Some(title.id)
            && has_backing_rom
            && rom_path.is_some();
        rows.push(CandidateRow {
            title_id: title.id,
            media,
            size: title.size,
            name,
            kind,
            rom_path,
            core,
            can_offload,
        });
    }
    for mut index in 1..rows.len() {
        while index > 0 {
            let (prev, curr) = (&rows[index - 1], &rows[index]);
            if prev.name.cmp(&curr.name).then(prev.title_id.cmp(&curr.title_id)).is_le() {
                break;
            }
            rows.swap(index - 1, index);
            index -= 1;
        }
    }
    rows
}

/// Runs `work` with the installer slot held.
pub(super) fn run_with_installer_hold(
    state: &State,
    open: impl FnOnce() -> io::Result<Arc<Installer>>,
    work: impl FnOnce() -> OffloadOutcome,
) -> OffloadOutcome {
    if state.is_closing() {
        return OffloadOutcome { result: Ok(()), removed: None };
    }
    let installer = match open() {
        Ok(installer) => installer,
        Err(err) => {
            let result = if state.is_closing() { Ok(()) } else { Err(Fault::of_io(&err)) };
            return OffloadOutcome { result, removed: None };
        }
    };
    if state.is_closing() {
        return OffloadOutcome { result: Ok(()), removed: None };
    }
    // Installs wait until wrapper offload ends.
    let Some(_held) = installer.hold() else {
        let result = if state.is_closing() {
            Ok(())
        } else if state.is_removing_tickets() {
            Err(Failure::SweepRunning.into())
        } else {
            Err(Failure::AlreadyRunning.into())
        };
        return OffloadOutcome { result, removed: None };
    };
    work()
}

impl Offload {
    /// Whether a background offload job runs or awaits harvest.
    pub(super) fn is_busy(&self) -> bool {
        !self.lane.is_free()
    }

    /// Whether `title_id` on `media` is currently offloading.
    pub(super) fn is_active(&self, title_id: u64, media: Media) -> bool {
        self.is_busy() && self.active_title == Some((title_id, media))
    }

    /// Whether the confirmation notice is currently open.
    pub(super) fn is_confirming(&self) -> bool {
        self.confirm.is_some()
    }

    /// Closes any open confirmation modal.
    pub(super) fn close_confirm(&mut self) {
        self.confirm = None;
    }

    /// Adds live offload and modal state to the stamp.
    pub(super) fn stamp(&self, shown: Stamp) -> Stamp {
        shown.with_flag(self.is_busy()).with_flag(self.lane.has_result()).with_flag(self.confirm.is_some())
    }

    /// Opens the confirmation notice for actionable candidate `row`.
    #[inline(never)]
    #[optimize(size)]
    pub(super) fn open_confirm(&mut self, row: &CandidateRow) {
        if self.is_busy() || !row.can_offload {
            return;
        }
        let Some(rom_path) = row.rom_path.clone() else { return };
        self.confirm = Some(ConfirmState {
            title_id: row.title_id,
            media: row.media,
            size: row.size,
            name: row.name.clone(),
            rom_path,
            core: row.core.clone(),
        });
    }

    /// Clears the confirm notice if its candidate changed.
    pub(super) fn reconcile(&mut self, candidates: &[CandidateRow]) {
        let Some(confirm) = &self.confirm else { return };
        let still_valid = candidates.iter().any(|row| {
            row.can_offload
                && row.title_id == confirm.title_id
                && row.media == confirm.media
                && row.size == confirm.size
                && row.name == confirm.name
                && row.rom_path.as_deref() == Some(confirm.rom_path.as_str())
                && row.core == confirm.core
        });
        if !still_valid {
            self.confirm = None;
        }
    }

    /// Harvests a finished offload; returns removed title if any.
    #[inline(never)]
    #[optimize(size)]
    pub(super) fn harvest(&mut self, app: &App) -> Option<(u64, Media)> {
        if let Some(done) = self.lane.take() {
            self.active_title = None;
            if done.removed.is_some() {
                app.plat.recheck_games();
            }
            match done.result {
                Ok(()) => {}
                Err(fault) if fault.is_cancelled() => {}
                Err(fault) => app.refusals.because(Toast::NotStarted, fault),
            }
            return done.removed;
        }
        if self.lane.is_free() {
            self.active_title = None;
        }
        None
    }

    /// Spawns a background offload job for `confirm`.
    #[inline(never)]
    #[optimize(size)]
    pub(super) fn spawn(&mut self, app: &App, confirm: ConfirmState) {
        if self.is_busy() {
            app.refusals.because(Toast::NotStarted, Failure::AlreadyRunning);
            return;
        }
        let req = RemoveWrapperRequest {
            title_id: confirm.title_id,
            media: Media::Sd,
            size: confirm.size,
            name: confirm.name,
            rom_path: confirm.rom_path,
            target: LaunchTarget::RomFolder { core: confirm.core },
        };
        let active = (req.title_id, req.media);
        let (sd, plat, state, emu_sync, open) =
            (app.sd.clone(), app.plat.clone(), app.state.clone(), app.emu_prefs.sync_handle(), app.installer_opener());
        let work_guard = emu_sync.begin_work();
        let started = self.lane.start(app, move || {
            let _guard = work_guard;
            run_with_installer_hold(&state, open, || {
                let turn_before = emu_sync.save_turn();
                match uninstall_wrapper_to_target(sd.as_ref(), plat.as_ref(), &state, &req) {
                    Ok(prefs) => {
                        emu_sync.merge_game(sd.as_ref(), &state, &req.rom_path, req.target, &prefs, turn_before);
                        OffloadOutcome { result: Ok(()), removed: Some(active) }
                    }
                    Err(err) => OffloadOutcome {
                        result: Err(err.failure.into()),
                        removed: err.titles_changed.then_some(active),
                    },
                }
            })
        });
        if started {
            self.active_title = Some(active);
        } else {
            app.refusals.because(Toast::NotStarted, Failure::NoThread);
        }
    }

    /// Confirmation notice card for moving an icon off HOME.
    #[inline(never)]
    #[optimize(size)]
    pub(super) fn confirm_bottom(&self) -> Option<Bottom> {
        let confirm = self.confirm.as_ref()?;
        Some(Bottom::Notice(Notice {
            title: language::string(Label::LimitsOffloadTitle),
            lines: vec![
                Line::alone(confirm.name.clone(), Tone::Plain),
                Line::alone(language::string(Label::LimitsOffloadIconOnly), Tone::Muted),
                Line::alone(language::string(Label::LimitsOffloadKeeps), Tone::Muted),
            ],
            progress: None,
            actions: vec![
                Command::new(Key::B, language::string(Label::ButtonCancel)),
                Command::new(Key::Y, language::string(Label::ButtonMoveToRomFolder)),
            ],
            pressed: None,
        }))
    }
}
