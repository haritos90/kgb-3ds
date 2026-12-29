//! Titles Options Launch as picker, budget warning, and jobs.

pub mod options;
#[cfg(test)]
mod tests;

use server::emu::ConsoleModel;
use server::emu::limits::{self, Incoming};
use server::emu::prefs::LaunchTarget;
use server::failure::{Failure, Fault};
use server::toast::Toast;
use server::wrap::install::rgb565_to_rgb888;
use server::wrap::sync::WebCoreFetcher;
use server::wrap::sync::jobs::{
    BuildWrapperRequest, CoreTemplateSource, RemoveWrapperRequest, install_wrapper_with_source, set_game_pref,
    uninstall_wrapper_to_target,
};
use server::wrap::{self, is_safe_title_id};
use ui::Label;
use ui::model::{Bottom, Command, Key, Line, MenuRow, Notice, Opens, Picker, Place, SettingHelp, Tone, Top};
use ui::screens::PICKER_WINDOW;

use self::options::{EmulatedRow, Offer, emu_system_key, emulated_row, mode_label, options_for, save_note};
use super::{Page, State};
use crate::app::App;
use crate::language;
use crate::nav::lane::Lane;
use crate::nav::{Effect, Frame, Keys};

/// Open Launch as vertical picker state.
struct PickState {
    emulated: EmulatedRow,
    offer: Offer,
    place: Place,
    icon_rgb8: Option<Vec<u8>>,
}

/// HOME Menu icon build paused on the 300-title warning.
struct LimitState {
    emulated: EmulatedRow,
    core_key: String,
    icon_rgb8: Option<Vec<u8>>,
    after: usize,
    limit: usize,
}

/// Background conversion job dispatched on one shared lane.
enum ConvertJob {
    Build { emulated: EmulatedRow, core_key: String, icon_rgb8: Option<Vec<u8>>, is_new_3ds: bool, has_wifi: bool },
    Remove(RemoveWrapperRequest),
    SavePref { rom_path: String, target: LaunchTarget },
}

/// Result returned when a Launch as worker finishes.
struct ConvertOutcome {
    result: Result<(), Fault>,
    relist_titles: bool,
}

/// Background lane and sheet state for Launch as conversions.
#[derive(Default)]
pub struct LaunchAs {
    pick: Option<PickState>,
    limit: Option<LimitState>,
    lane: Lane<ConvertOutcome>,
}

impl LaunchAs {
    pub fn is_busy(&self) -> bool {
        !self.lane.is_free()
    }

    pub(super) fn clear_sheets(&mut self) {
        self.pick = None;
        self.limit = None;
    }
}

impl State {
    #[cfg(test)]
    pub(super) fn is_launch_as_idle(&self) -> bool {
        self.launch_as.lane.is_free()
    }

    /// Emulated row and concrete options under the cursor, if eligible.
    #[inline(never)]
    #[optimize(size)]
    fn current_offer(&self, app: &App) -> Option<(EmulatedRow, Offer)> {
        let row = self.current_row()?;
        let model = ConsoleModel::from_is_new(app.plat.is_new_3ds());
        let prefs = app.emu_prefs.current();
        app.plat.with_known_titles_now(|titles, _| {
            let emulated = emulated_row(row, titles)?;
            let offer = options_for(&emulated, titles, &prefs, model)?;
            Some((emulated, offer))
        })?
    }

    /// Whether the current row supports Launch as.
    #[optimize(size)]
    pub(super) fn has_launch_as(&self, app: &App) -> bool {
        self.current_offer(app).is_some()
    }

    /// Whether a Launch as change may start now.
    pub(super) fn can_launch_as(&self) -> bool {
        !self.launch_as.is_busy()
    }

    /// Options row showing the game's effective concrete launch mode.
    #[inline(never)]
    #[optimize(size)]
    pub(super) fn launch_as_row(&self, frame: &Frame, is_enabled: bool) -> MenuRow {
        let value = self
            .current_offer(frame.app)
            .map_or_else(String::new, |(emulated, offer)| mode_label(&offer.active, emulated.system));
        MenuRow {
            name: language::string(Label::TitleLaunchAs),
            value,
            note: String::new(),
            tone: Tone::Accent,
            opens: Opens::List,
            is_enabled,
        }
    }

    /// Opens the vertical Launch as picker for the selected game.
    #[inline(never)]
    #[optimize(size)]
    pub(super) fn open_launch_as(&mut self, app: &App) {
        let Some((emulated, offer)) = self.current_offer(app) else { return };
        let place = Place::at(offer.current.unwrap_or(0), offer.targets.len(), PICKER_WINDOW);
        let icon_rgb8 = self.card_icon(self.current_look()).and_then(|icon| rgb565_to_rgb888(&icon));
        self.launch_as.pick = Some(PickState { emulated, offer, place, icon_rgb8 });
        self.page = Page::LaunchAs;
    }

    /// Top screen help card while picking a Launch as target.
    #[inline(never)]
    #[optimize(size)]
    pub(super) fn launch_as_top(&self, app: &App) -> Option<Top> {
        let pick = self.launch_as.pick.as_ref()?;
        let model = ConsoleModel::from_is_new(app.plat.is_new_3ds());
        let at = pick.place.cursor().min(pick.offer.targets.len().saturating_sub(1));
        let chosen = &pick.offer.targets[at];
        let default = pick.offer.default.map(|idx| mode_label(&pick.offer.targets[idx], pick.emulated.system));
        let note = save_note(&pick.emulated, &pick.offer.active, chosen, model);
        Some(Top::Setting(SettingHelp {
            group: pick.emulated.name.clone(),
            name: language::string(Label::TitleLaunchAs),
            preview: mode_label(chosen, pick.emulated.system),
            is_path: false,
            default,
            needs: None,
            last: None,
            note: Some(note),
        }))
    }

    /// Bottom screen menu overlaid with the Launch as picker card.
    #[inline(never)]
    #[optimize(size)]
    pub(super) fn launch_as_bottom(&self, frame: &Frame) -> Bottom {
        let picker = self.launch_as.pick.as_ref().map(|pick| Picker {
            title: language::string(Label::TitleLaunchAs),
            options: pick.offer.targets.iter().map(|target| mode_label(target, pick.emulated.system)).collect(),
            selected: pick.offer.current,
            default: pick.offer.default,
            cursor: pick.place.cursor(),
            offset: pick.place.offset(),
            samples: Vec::new(),
        });
        self.menu_bottom_with(frame, picker)
    }

    /// Handles keys and touch while the picker is open.
    #[inline(never)]
    #[optimize(size)]
    pub(super) fn launch_as_input(&mut self, frame: &Frame, keys: &Keys) -> Effect {
        let Some(count) = self.launch_as.pick.as_ref().map(|pick| pick.offer.targets.len()) else {
            self.page = Page::Menu;
            return Effect::None;
        };
        if keys.is_pressed(Key::B) {
            self.launch_as.pick = None;
            self.page = Page::Menu;
            return Effect::None;
        }
        let chosen_idx = if let Some(i) = keys.row.filter(|i| *i < count) {
            Some(i)
        } else if keys.is_pressed(Key::A) && count > 0 {
            self.launch_as.pick.as_ref().map(|pick| pick.place.cursor().min(count - 1))
        } else {
            if let Some(pick) = &mut self.launch_as.pick {
                pick.place.scroll(keys.scroll, count, PICKER_WINDOW);
                pick.place.nudge(keys.up_down, count, PICKER_WINDOW);
            }
            None
        };
        let Some(idx) = chosen_idx else { return Effect::None };
        let Some(pick) = self.launch_as.pick.take() else { return Effect::None };
        if pick.offer.current == Some(idx) {
            self.page = Page::Menu;
            return Effect::None;
        }
        let target = pick.offer.targets[idx].clone();
        self.apply_launch_as(frame, pick.emulated, target, pick.icon_rgb8);
        Effect::None
    }

    #[inline(never)]
    #[optimize(size)]
    fn apply_launch_as(
        &mut self,
        frame: &Frame,
        emulated: EmulatedRow,
        target: LaunchTarget,
        icon_rgb8: Option<Vec<u8>>,
    ) {
        let app = frame.app;
        match target {
            LaunchTarget::HomeIcon { core } | LaunchTarget::SharedCoreIcon { core } => {
                let Some(core_key) = core else {
                    self.page = Page::Menu;
                    return;
                };
                let existing_safe =
                    emulated.wrapper.as_ref().map(|icon| icon.title_id).filter(|&id| is_safe_title_id(id));
                let Some(budget) = app.plat.with_known_titles_now(|titles, _| {
                    let candidate = existing_safe.or_else(|| {
                        wrap::allocate_title_id_with(&core_key, &emulated.rom_path, |id| {
                            titles.iter().any(|title| title.id == id)
                        })
                    });
                    candidate.map(|id| limits::budget(titles, &[Incoming::Title(id)]))
                }) else {
                    app.refusals.because(Toast::NotStarted, Failure::TitlesUnread);
                    self.page = Page::Menu;
                    return;
                };
                if let Some(budget) = budget
                    && budget.home.after > budget.home.now
                    && budget.home.exceeds()
                {
                    self.launch_as.limit = Some(LimitState {
                        emulated,
                        core_key,
                        icon_rgb8,
                        after: budget.home.after,
                        limit: budget.home.limit,
                    });
                    self.page = Page::LaunchAsLimit;
                    return;
                }
                self.spawn_build_wrapper(frame, emulated, core_key, icon_rgb8);
                self.page = Page::Panel;
            }
            target @ (LaunchTarget::RomFolder { .. } | LaunchTarget::Standalone(_)) => {
                if emulated.wrapper.is_some() {
                    self.spawn_remove_wrapper(app, emulated, target);
                } else {
                    self.spawn_save_pref(app, emulated.rom_path, target);
                }
                self.page = Page::Panel;
            }
        }
    }

    /// 300-title HOME Menu full warning notice.
    #[inline(never)]
    #[optimize(size)]
    pub(super) fn launch_as_limit_bottom(&self) -> Bottom {
        let (after, limit) = self
            .launch_as
            .limit
            .as_ref()
            .map_or((limits::HOME_MENU_LIMIT + 1, limits::HOME_MENU_LIMIT), |state| (state.after, state.limit));
        let after_text = language::count(after as u64);
        let limit_text = language::count(limit as u64);
        Bottom::Notice(Notice {
            title: language::string(Label::PromptHomeLimitTitle),
            lines: vec![
                Line::alone(language::fill(Label::PromptHomeLimitCount, &[&after_text, &limit_text]), Tone::Warn),
                Line::alone(language::fill(Label::PromptHomeLimitMax, &[&limit_text]), Tone::Muted),
                Line::alone(language::string(Label::PromptLaunchAsKeeps), Tone::Muted),
            ],
            progress: None,
            actions: vec![
                Command::new(Key::B, language::string(Label::ButtonKeepInFolder)),
                Command::new(Key::Y, language::string(Label::ButtonBuildAnyway)),
            ],
            pressed: None,
        })
    }

    /// Handles Keep in folder (B) vs Build anyway (Y).
    #[inline(never)]
    #[optimize(size)]
    pub(super) fn launch_as_limit_input(&mut self, frame: &Frame, keys: &Keys) -> Effect {
        if keys.is_pressed(Key::B) {
            self.launch_as.limit = None;
            self.page = Page::Menu;
        } else if keys.is_pressed(Key::Y) {
            if let Some(limit) = self.launch_as.limit.take() {
                self.spawn_build_wrapper(frame, limit.emulated, limit.core_key, limit.icon_rgb8);
            }
            self.page = Page::Panel;
        }
        Effect::None
    }

    #[optimize(size)]
    fn spawn_build_wrapper(&self, frame: &Frame, emulated: EmulatedRow, core_key: String, icon_rgb8: Option<Vec<u8>>) {
        let is_new_3ds = frame.app.plat.is_new_3ds();
        let has_wifi = frame.status.has_wifi;
        self.spawn_convert(frame.app, ConvertJob::Build { emulated, core_key, icon_rgb8, is_new_3ds, has_wifi });
    }

    #[optimize(size)]
    fn spawn_remove_wrapper(&self, app: &App, emulated: EmulatedRow, target: LaunchTarget) {
        let Some(wrapper) = emulated.wrapper else { return };
        self.spawn_convert(
            app,
            ConvertJob::Remove(RemoveWrapperRequest {
                title_id: wrapper.title_id,
                media: wrapper.media,
                size: wrapper.size,
                name: emulated.name,
                rom_path: emulated.rom_path,
                target,
            }),
        );
    }

    #[optimize(size)]
    fn spawn_save_pref(&self, app: &App, rom_path: String, target: LaunchTarget) {
        self.spawn_convert(app, ConvertJob::SavePref { rom_path, target });
    }

    #[optimize(size)]
    fn spawn_convert(&self, app: &App, job: ConvertJob) {
        if app.state.is_closing() {
            return;
        }
        if self.launch_as.is_busy() {
            app.refusals.because(Toast::NotStarted, Failure::AlreadyRunning);
            return;
        }
        let (sd, plat, state, emu_sync, core_source) =
            (app.sd.clone(), app.plat.clone(), app.state.clone(), app.emu_prefs.sync_handle(), app.core_source.clone());
        let work = emu_sync.begin_work();
        let started = self.launch_as.lane.start(app, move || {
            let _work = work;
            if state.is_closing() {
                return ConvertOutcome { result: Err(Failure::Cancelled.into()), relist_titles: false };
            }
            let turn_before = emu_sync.save_turn();
            match job {
                ConvertJob::Build { emulated, core_key, icon_rgb8, is_new_3ds, has_wifi } => {
                    let sync = match core_source.sync() {
                        Ok(sync) => sync,
                        Err(fail) => return ConvertOutcome { result: Err(fail.into()), relist_titles: false },
                    };
                    let fetcher = WebCoreFetcher::new(plat.as_ref());
                    let template_source = match sync.as_ref() {
                        Some(sync) => CoreTemplateSource::Live { sync, fetcher: &fetcher, allow_network: has_wifi },
                        None => CoreTemplateSource::LocalCache,
                    };
                    let publisher = language::string(emulated.system.name());
                    let system_key = emu_system_key(emulated.system, &emulated.rom_path);
                    let existing_title_id = emulated.wrapper.as_ref().map(|icon| icon.title_id);
                    let rom_path = emulated.rom_path.clone();
                    let target = LaunchTarget::HomeIcon { core: Some(core_key.clone()) };
                    let req = BuildWrapperRequest {
                        rom_path: emulated.rom_path,
                        short_name: emulated.name.clone(),
                        long_name: emulated.name,
                        publisher,
                        system_key,
                        core_key: &core_key,
                        existing_title_id,
                        icon_rgb8: icon_rgb8.as_deref(),
                        is_new_3ds,
                        cert_chain: &[],
                    };
                    match install_wrapper_with_source(
                        sd.as_ref(),
                        plat.as_ref(),
                        plat.as_ref(),
                        &state,
                        &req,
                        &template_source,
                        || plat.cert_chain(),
                    ) {
                        Ok(outcome) => {
                            emu_sync.merge_game(sd.as_ref(), &state, &rom_path, target, &outcome.prefs, turn_before);
                            ConvertOutcome { result: Ok(()), relist_titles: true }
                        }
                        Err(err) => ConvertOutcome { result: Err(err.fault), relist_titles: err.titles_changed },
                    }
                }
                ConvertJob::Remove(req) => {
                    match uninstall_wrapper_to_target(sd.as_ref(), plat.as_ref(), &state, &req) {
                        Ok(prefs) => {
                            emu_sync.merge_game(sd.as_ref(), &state, &req.rom_path, req.target, &prefs, turn_before);
                            ConvertOutcome { result: Ok(()), relist_titles: true }
                        }
                        Err(err) => ConvertOutcome { result: Err(err.fault), relist_titles: err.titles_changed },
                    }
                }
                ConvertJob::SavePref { rom_path, target } => {
                    match set_game_pref(sd.as_ref(), &rom_path, target.clone()) {
                        Ok(prefs) => {
                            emu_sync.merge_game(sd.as_ref(), &state, &rom_path, target, &prefs, turn_before);
                            ConvertOutcome { result: Ok(()), relist_titles: false }
                        }
                        Err(err) => ConvertOutcome { result: Err(Fault::of_io(&err)), relist_titles: false },
                    }
                }
            }
        });
        if !started {
            app.refusals.because(Toast::NotStarted, Failure::NoThread);
        }
    }

    /// Harvests completed Launch as conversion results.
    #[inline(never)]
    #[optimize(size)]
    pub fn prepare_launch_as(&mut self, app: &App) -> bool {
        let Some(done) = self.launch_as.lane.take() else { return false };
        if done.relist_titles {
            self.reload();
            app.plat.recheck_games();
        }
        match done.result {
            Ok(()) => {}
            Err(fault) if fault.is_cancelled() => {}
            Err(fault) => app.refusals.because(Toast::NotStarted, fault),
        }
        true
    }
}
