//! Titles Options Launch as picker, budget warning, and jobs.

pub mod options;
#[cfg(test)]
mod tests;

use std::collections::HashSet;

use server::card;
use server::emu::ConsoleModel;
use server::emu::limits::{self, Incoming};
use server::emu::prefs::{LaunchTarget, Prefs};
use server::failure::Failure;
use server::state::{Job, JobEnd, Kind, Note, Reach, Subject};
use server::toast::Toast;
use server::wrap::install::ICON_RGB8_BYTES;
use server::wrap::sync::jobs::{
    BuildWrapperRequest, RemoveWrapperRequest, install_wrapper_job, set_game_pref, uninstall_wrapper_to_target,
};
use server::wrap::sync::{CoreCacheFs, SyncError};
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

/// Result returned when a Launch as worker finishes.
struct ConvertOutcome {
    prefs: Result<Prefs, Failure>,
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
}

/// Converts a 48x48 RGB565 card icon into RGB888 bytes.
fn rgb565_to_rgb888(pixels: &[u16]) -> Option<Vec<u8>> {
    if pixels.len() * 3 != ICON_RGB8_BYTES {
        return None;
    }
    let mut rgb = Vec::with_capacity(ICON_RGB8_BYTES);
    for &px in pixels {
        let red = ((px >> 11) & 0x1F) as u8;
        let green = ((px >> 5) & 0x3F) as u8;
        let blue = (px & 0x1F) as u8;
        rgb.push((red << 3) | (red >> 2));
        rgb.push((green << 2) | (green >> 4));
        rgb.push((blue << 3) | (blue >> 2));
    }
    Some(rgb)
}

impl State {
    #[cfg(test)]
    pub(super) fn is_launch_as_idle(&self) -> bool {
        self.launch_as.lane.is_free()
    }

    /// Emulated row under the cursor, if eligible.
    pub(super) fn emulated_target(&self, app: &App) -> Option<EmulatedRow> {
        let row = self.current_row()?;
        app.plat.with_listed(|titles| emulated_row(row, titles))
    }

    /// Whether the current row supports Launch as.
    pub(super) fn has_launch_as(&self, app: &App) -> bool {
        let Some(emulated) = self.emulated_target(app) else { return false };
        let model = ConsoleModel::from_is_new(app.plat.is_new_3ds());
        app.plat.with_listed(|titles| options_for(&emulated, titles, &self.cached.emu_prefs, model).is_some())
    }

    /// Whether a Launch as change may start now.
    pub(super) fn can_launch_as(&self) -> bool {
        !self.launch_as.is_busy()
    }

    /// Options row showing the game's effective concrete launch mode.
    #[optimize(size)]
    pub(super) fn launch_as_row(&self, frame: &Frame, is_enabled: bool) -> MenuRow {
        let value = self
            .emulated_target(frame.app)
            .and_then(|emulated| {
                let model = ConsoleModel::from_is_new(frame.app.plat.is_new_3ds());
                let offer = frame
                    .app
                    .plat
                    .with_listed(|titles| options_for(&emulated, titles, &self.cached.emu_prefs, model))?;
                Some(mode_label(&offer.targets[offer.current], emulated.system))
            })
            .unwrap_or_default();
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
    #[optimize(size)]
    pub(super) fn open_launch_as(&mut self, app: &App) {
        let Some(emulated) = self.emulated_target(app) else { return };
        let model = ConsoleModel::from_is_new(app.plat.is_new_3ds());
        let Some(offer) = app.plat.with_listed(|titles| options_for(&emulated, titles, &self.cached.emu_prefs, model))
        else {
            return;
        };
        let place = Place::at(offer.current, offer.targets.len(), PICKER_WINDOW);
        let icon_rgb8 = self.card_icon(self.current_look()).and_then(|icon| rgb565_to_rgb888(&icon));
        self.launch_as.pick = Some(PickState { emulated, offer, place, icon_rgb8 });
        self.page = Page::LaunchAs;
    }

    /// Top screen help card while picking a Launch as target.
    #[optimize(size)]
    pub(super) fn launch_as_top(&self, app: &App) -> Top {
        let Some(pick) = &self.launch_as.pick else {
            return Top::Setting(SettingHelp {
                group: String::new(),
                name: language::string(Label::TitleLaunchAs),
                preview: String::new(),
                is_path: false,
                default: None,
                needs: None,
                last: None,
                note: None,
            });
        };
        let model = ConsoleModel::from_is_new(app.plat.is_new_3ds());
        let at = pick.place.cursor().min(pick.offer.targets.len().saturating_sub(1));
        let chosen = &pick.offer.targets[at];
        let current = &pick.offer.targets[pick.offer.current];
        let default = pick.offer.default.map(|idx| mode_label(&pick.offer.targets[idx], pick.emulated.system));
        let note = save_note(&pick.emulated, current, chosen, model);
        Top::Setting(SettingHelp {
            group: pick.emulated.name.clone(),
            name: language::string(Label::TitleLaunchAs),
            preview: mode_label(chosen, pick.emulated.system),
            is_path: false,
            default,
            needs: None,
            last: None,
            note: Some(note),
        })
    }

    /// Bottom screen menu overlaid with the Launch as picker card.
    #[optimize(size)]
    pub(super) fn launch_as_bottom(&self, frame: &Frame) -> Bottom {
        let picker = self.launch_as.pick.as_ref().map(|pick| Picker {
            title: language::string(Label::TitleLaunchAs),
            options: pick.offer.targets.iter().map(|target| mode_label(target, pick.emulated.system)).collect(),
            selected: Some(pick.offer.current),
            default: pick.offer.default,
            cursor: pick.place.cursor(),
            offset: pick.place.offset(),
            samples: Vec::new(),
        });
        self.menu_bottom_with(frame, picker)
    }

    /// Handles keys and touch while the picker is open.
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
        if idx == pick.offer.current {
            self.page = Page::Menu;
            return Effect::None;
        }
        let target = pick.offer.targets[idx].clone();
        self.apply_launch_as(frame.app, pick.emulated, target, pick.icon_rgb8);
        Effect::None
    }

    #[optimize(size)]
    fn apply_launch_as(&mut self, app: &App, emulated: EmulatedRow, target: LaunchTarget, icon_rgb8: Option<Vec<u8>>) {
        match target {
            LaunchTarget::HomeIcon { core } | LaunchTarget::SharedCoreIcon { core } => {
                let Some(core_key) = core else {
                    self.page = Page::Menu;
                    return;
                };
                let existing_safe =
                    emulated.wrapper.as_ref().map(|icon| icon.title_id).filter(|&id| is_safe_title_id(id));
                let budget = app.plat.with_listed(|titles| {
                    let candidate = existing_safe.or_else(|| {
                        let occupied: HashSet<u64> = titles.iter().map(|title| title.id).collect();
                        wrap::allocate_title_id(&core_key, &emulated.rom_path, &occupied)
                    });
                    candidate.map(|id| limits::budget(titles, &[Incoming::Title(id)]))
                });
                if let Some(budget) = budget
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
                self.spawn_build_wrapper(app, emulated, core_key, icon_rgb8);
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
    #[optimize(size)]
    pub(super) fn launch_as_limit_input(&mut self, frame: &Frame, keys: &Keys) -> Effect {
        if keys.is_pressed(Key::B) {
            self.launch_as.limit = None;
            self.page = Page::Menu;
        } else if keys.is_pressed(Key::Y) {
            if let Some(limit) = self.launch_as.limit.take() {
                self.spawn_build_wrapper(frame.app, limit.emulated, limit.core_key, limit.icon_rgb8);
            }
            self.page = Page::Panel;
        }
        Effect::None
    }

    #[optimize(size)]
    fn spawn_build_wrapper(&self, app: &App, emulated: EmulatedRow, core_key: String, icon_rgb8: Option<Vec<u8>>) {
        let (sd, plat, state) = (app.sd.clone(), app.plat.clone(), app.state.clone());
        let publisher = language::string(emulated.system.name());
        let system_key = emu_system_key(emulated.system, &emulated.rom_path);
        let existing_title_id = emulated.wrapper.as_ref().map(|icon| icon.title_id);
        let is_new_3ds = plat.is_new_3ds();
        let started = self.launch_as.lane.start(app, move || {
            let kct_ready =
                CoreCacheFs::default_root().kct_path(&core_key).map_err(SyncError::failure).and_then(|path| {
                    match card::metadata(sd.as_ref(), &path) {
                        Ok(Some(meta)) if !meta.is_folder => Ok(()),
                        Ok(Some(_)) => Err(Failure::NotAFile),
                        Ok(None) => Err(Failure::CoreMissing),
                        Err(err) => Err(Failure::of_io(&err)),
                    }
                });
            let cert_chain = match kct_ready.and_then(|()| plat.cert_chain().map_err(|err| Failure::of_io(&err))) {
                Ok(chain) => chain,
                Err(fail) => {
                    let active =
                        state.begin(Job::new(Kind::Install, Subject::Title(emulated.name.clone())), 0, Reach::Anywhere);
                    state.log(Note::install_failed(&emulated.name, 0, fail));
                    active.end(JobEnd::Failed(fail.into()));
                    return ConvertOutcome { prefs: Err(fail), relist_titles: false };
                }
            };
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
                cert_chain: &cert_chain,
            };
            match install_wrapper_job(sd.as_ref(), plat.as_ref(), plat.as_ref(), &state, &req, None) {
                Ok(outcome) => ConvertOutcome { prefs: Ok(outcome.prefs), relist_titles: true },
                Err(fail) => ConvertOutcome { prefs: Err(fail), relist_titles: false },
            }
        });
        if !started {
            app.refusals.because(Toast::NotStarted, Failure::NoThread);
        }
    }

    #[optimize(size)]
    fn spawn_remove_wrapper(&self, app: &App, emulated: EmulatedRow, target: LaunchTarget) {
        let Some(wrapper) = emulated.wrapper else { return };
        let (sd, plat, state) = (app.sd.clone(), app.plat.clone(), app.state.clone());
        let req = RemoveWrapperRequest {
            title_id: wrapper.title_id,
            media: wrapper.media,
            size: wrapper.size,
            name: emulated.name,
            rom_path: emulated.rom_path,
            target,
        };
        let started = self.launch_as.lane.start(app, move || {
            match uninstall_wrapper_to_target(sd.as_ref(), plat.as_ref(), &state, &req) {
                Ok(prefs) => ConvertOutcome { prefs: Ok(prefs), relist_titles: true },
                Err(fail) => ConvertOutcome { prefs: Err(fail), relist_titles: false },
            }
        });
        if !started {
            app.refusals.because(Toast::NotStarted, Failure::NoThread);
        }
    }

    #[optimize(size)]
    fn spawn_save_pref(&self, app: &App, rom_path: String, target: LaunchTarget) {
        let sd = app.sd.clone();
        let started = self.launch_as.lane.start(app, move || {
            let prefs = set_game_pref(sd.as_ref(), &rom_path, target).map_err(|err| Failure::of_io(&err));
            ConvertOutcome { prefs, relist_titles: false }
        });
        if !started {
            app.refusals.because(Toast::NotStarted, Failure::NoThread);
        }
    }

    /// Harvests completed Launch as conversion results.
    #[optimize(size)]
    pub(super) fn prepare_launch_as(&mut self, app: &App) {
        if let Some(done) = self.launch_as.lane.take() {
            match done.prefs {
                Ok(prefs) => {
                    self.cached.emu_prefs = prefs;
                    self.homebrew.note_prefs_saved();
                    if done.relist_titles {
                        self.reload();
                        app.plat.recheck_games();
                    }
                }
                Err(Failure::Cancelled) => {}
                Err(fail) => app.refusals.because(Toast::NotStarted, fail),
            }
        }
    }
}
