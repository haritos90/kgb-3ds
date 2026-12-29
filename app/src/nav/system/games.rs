//! Settings > Games: hardware-aware emulator defaults and per-system overrides.

mod draft;
mod spec;
#[cfg(test)]
mod tests;

use server::emu::prefs::{LaunchTarget, Prefs, SystemOverride};
use server::emu::{ConsoleModel, GlobalDefault, Old3dsTier, core_old3ds_tier, default_plan};
use ui::Label;
use ui::model::{Bottom, Command, Key, Menu, MenuRow, Opens, Picker, Place, SettingHelp, Tone, Top};
use ui::screens::MENU_WINDOW;

use self::draft::PrefsDraft;
use self::spec::{
    DetectedCache, MODES, RowOverride, SYSTEMS, SystemChoice, SystemSpec, choices_for, core_name, core_target,
    is_supported, mode_card_text, mode_option_text, mode_row_text, plan_runner, row_override, selected_choice,
    standalone_name, system_note, system_value,
};
use super::pick::{self, Picked};
use crate::app::App;
use crate::language;
use crate::nav::{Control, Frame, Keys};

/// Heading row inside `Page::Games` separating global mode from systems.
const GAMES_HEADINGS: [usize; 1] = [1];

/// State of `Settings > Games` and its `emu.ini` draft.
pub(super) struct Games {
    place: Place,
    pick: Option<Place>,
    edited: PrefsDraft,
    detected: DetectedCache,
}

impl Default for Games {
    fn default() -> Games {
        Games {
            place: Place::headed(&GAMES_HEADINGS),
            pick: None,
            edited: PrefsDraft::default(),
            detected: DetectedCache::default(),
        }
    }
}

fn help_card(name: String, preview: String, default: Option<String>, needs: Option<String>, note: String) -> Top {
    Top::Setting(SettingHelp {
        group: language::string(Label::SettingGroupGames),
        name,
        preview,
        is_path: false,
        default,
        needs,
        last: None,
        note: Some(note),
    })
}

fn build_picker(
    title: String,
    options: Vec<String>,
    samples: Vec<Option<String>>,
    selected: Option<usize>,
    place: Place,
) -> Picker {
    Picker { title, options, samples, selected, default: Some(0), cursor: place.cursor(), offset: place.offset() }
}

#[optimize(size)]
pub(super) fn mode_picker(current: GlobalDefault, place: Place) -> Picker {
    let options = MODES.iter().map(|mode| mode_option_text(*mode).to_string()).collect();
    let samples = MODES
        .iter()
        .map(|mode| (*mode == GlobalDefault::RomFolder).then(|| language::string(Label::EmuModeRomFoldersSample)))
        .collect();
    let selected = MODES.iter().position(|mode| *mode == current);
    build_picker(language::string(Label::SettingGamesDefaultMode), options, samples, selected, place)
}

pub(super) fn mode_at(index: usize) -> Option<GlobalDefault> {
    MODES.get(index).copied()
}

pub(super) fn mode_opening(current: GlobalDefault) -> usize {
    MODES.iter().position(|mode| *mode == current).unwrap_or(0)
}

pub(super) fn mode_count() -> usize {
    MODES.len()
}

#[optimize(size)]
pub(super) fn default_mode_row(prefs: &Prefs) -> MenuRow {
    MenuRow {
        name: language::string(Label::SettingGamesDefaultMode),
        value: mode_row_text(prefs.global).to_string(),
        note: String::new(),
        tone: Tone::Accent,
        opens: Opens::List,
        is_enabled: true,
    }
}

#[optimize(size)]
pub(super) fn default_mode_card(prefs: &Prefs) -> Top {
    help_card(
        language::string(Label::SettingGamesDefaultMode),
        mode_card_text(prefs.global).to_string(),
        Some(mode_option_text(GlobalDefault::HomeIcon).to_string()),
        None,
        language::string(Label::SettingGamesDefaultModeNote),
    )
}

impl Games {
    /// Starts a fresh draft from persisted preferences.
    pub fn begin(&mut self, app: &App) {
        self.edited.begin(app.emu_prefs.current(), app.emu_prefs.stamp());
        self.pick = None;
    }

    /// Opens the per-system page at its first row.
    pub fn open_page(&mut self) {
        self.place = Place::headed(&GAMES_HEADINGS);
        self.pick = None;
    }

    /// Closes any open picker on the per-system page.
    pub fn close_pick(&mut self) {
        self.pick = None;
    }

    /// Whether any emulator preference has unsaved edits.
    pub fn has_changes(&self) -> bool {
        self.edited.has_changes()
    }

    /// Drops unsaved emulator preference edits.
    pub fn discard(&mut self) {
        self.edited.discard();
        self.pick = None;
    }

    /// Merges edited global/system deltas into live preferences off-thread.
    #[optimize(size)]
    pub fn apply_edited(&mut self, app: &App) {
        if let Some(delta) = self.edited.take() {
            app.emu_prefs.update(app, |live| {
                if let Some(mode) = delta.global {
                    live.global = mode;
                }
                for (key, setting) in delta.systems {
                    if setting == SystemOverride::Auto {
                        live.clear_system(key);
                    } else {
                        live.set_system(key, setting);
                    }
                }
            });
            self.edited.sync(app);
        }
    }

    /// Refreshes standalone detection and live preference state without blocking.
    pub fn prepare(&mut self, app: &App) {
        self.detected.prepare(app);
        self.edited.sync(app);
    }

    /// Preferences currently displayed, borrowing the active draft.
    pub fn shown(&self) -> &Prefs {
        self.edited.shown()
    }

    /// Updates global default mode inside the active draft.
    pub fn set_global(&mut self, mode: GlobalDefault) {
        self.edited.set_global(mode);
    }

    #[optimize(size)]
    fn set_system(&mut self, spec: &SystemSpec, choice: SystemChoice) {
        let global = self.shown().global;
        let setting = match choice {
            SystemChoice::Auto => SystemOverride::Auto,
            SystemChoice::Standalone(emu) => SystemOverride::Concrete(LaunchTarget::Standalone(emu)),
            SystemChoice::Core(core) => SystemOverride::Concrete(core_target(global, spec.keys[0], core)),
            SystemChoice::RomFolder => SystemOverride::Concrete(LaunchTarget::RomFolder { core: None }),
            SystemChoice::Off => SystemOverride::Off,
        };
        for &key in spec.keys {
            self.edited.set_system_key(key, setting.clone());
        }
        self.edited.rebuild();
    }

    /// Summary row inside `Page::Settings` that opens `Page::Games`.
    #[optimize(size)]
    pub fn settings_systems_row(&self) -> MenuRow {
        let custom = self.shown().custom_system_count();
        let value = if custom == 0 {
            language::string(Label::SettingGamesAutoTag)
        } else {
            language::fill(Label::SettingGamesCustomCount, &[&language::count(custom as u64)])
        };
        let tone = if custom == 0 { Tone::Muted } else { Tone::Accent };
        MenuRow {
            name: language::string(Label::SettingGamesSystems),
            value,
            note: String::new(),
            tone,
            opens: Opens::Page,
            is_enabled: true,
        }
    }

    /// Help card for the `Per-system defaults` row in `Page::Settings`.
    #[optimize(size)]
    pub fn settings_systems_card(&self, frame: &Frame) -> Top {
        let preview =
            if frame.app.plat.is_new_3ds() { Label::SettingGamesModelNewCard } else { Label::SettingGamesModelOldCard };
        let detected = match self.detected.names() {
            None => language::string(Label::SettingGamesUnreadNote),
            Some(names) if names.is_empty() => language::string(Label::SettingGamesNoneDetected),
            Some(names) => language::fill(Label::SettingGamesDetected, &[&names.join(", ")]),
        };
        let note = format!("{} {detected}", language::text(Label::SettingGamesSystemsNote));
        help_card(language::string(Label::SettingGamesSystems), language::string(preview), None, None, note)
    }

    fn total_rows() -> usize {
        SYSTEMS.len() + 2
    }

    /// Handles `Page::Games` input; returns false on Back.
    #[optimize(size)]
    pub fn input(&mut self, frame: &Frame, keys: &Keys) -> bool {
        let model = ConsoleModel::from_is_new(frame.app.plat.is_new_3ds());
        if let Some(mut place) = self.pick {
            let cursor = self.place.cursor();
            let len = if cursor == 0 {
                mode_count()
            } else {
                SYSTEMS.get(cursor.saturating_sub(2)).map_or(0, |spec| choices_for(spec, model).len())
            };
            self.pick = match pick::input(&mut place, keys, len) {
                Picked::Stay => Some(place),
                Picked::Close => None,
                Picked::Chosen(index) => {
                    if cursor == 0 {
                        if let Some(mode) = mode_at(index) {
                            self.set_global(mode);
                        }
                    } else if let Some(spec) = SYSTEMS.get(cursor.saturating_sub(2))
                        && let Some(&choice) = choices_for(spec, model).get(index)
                    {
                        self.set_system(spec, choice);
                    }
                    None
                }
            };
            return true;
        }
        let total = Self::total_rows();
        self.place.step(keys.up_down, total, MENU_WINDOW);
        self.place.scroll(keys.scroll, total, MENU_WINDOW);
        let mut is_chosen = keys.is_pressed(Key::A);
        if keys.row.is_some_and(|row| self.place.tap(row, total, MENU_WINDOW)) {
            is_chosen = true;
        }
        if keys.is_pressed(Key::B) {
            return false;
        }
        if keys.is_pressed(Key::X) && self.edited.has_changes() {
            self.discard();
            return true;
        }
        if !is_chosen {
            return true;
        }
        let cursor = self.place.cursor();
        if cursor == 0 {
            let opening = mode_opening(self.shown().global);
            self.pick = Some(pick::open(opening, mode_count()));
        } else if let Some(spec) = SYSTEMS.get(cursor.saturating_sub(2))
            && is_supported(spec, model)
        {
            let prefs = self.shown();
            let choices = choices_for(spec, model);
            let opening = match row_override(spec, prefs) {
                RowOverride::Unified(ref current) => {
                    selected_choice(&choices, current, prefs.global, spec.keys[0]).unwrap_or(0)
                }
                RowOverride::Mixed => 0,
            };
            self.pick = Some(pick::open(opening, choices.len()));
        }
        true
    }

    #[optimize(size)]
    pub fn controls(&self, frame: &Frame) -> Vec<Control> {
        if self.pick.is_some() {
            return pick::CONTROLS.to_vec();
        }
        let back = Control::named(&[Key::B], Label::ControlBack);
        let cursor = self.place.cursor();
        let model = ConsoleModel::from_is_new(frame.app.plat.is_new_3ds());
        let is_open =
            cursor == 0 || SYSTEMS.get(cursor.saturating_sub(2)).is_some_and(|spec| is_supported(spec, model));
        if is_open { vec![Control::named(&[Key::A], Label::ControlChoose), back] } else { vec![back] }
    }

    #[inline(never)]
    #[optimize(size)]
    pub fn top(&self, frame: &Frame) -> Top {
        let prefs = self.shown();
        let cursor = self.place.cursor();
        if cursor == 0 {
            return default_mode_card(prefs);
        }
        let Some(spec) = SYSTEMS.get(cursor.saturating_sub(2)) else {
            return default_mode_card(prefs);
        };
        let model = ConsoleModel::from_is_new(frame.app.plat.is_new_3ds());
        let supported = is_supported(spec, model);
        let state = row_override(spec, prefs);
        let preview = if supported {
            match state {
                RowOverride::Mixed => language::string(Label::EmuValueMixedCard),
                RowOverride::Unified(SystemOverride::Off) => language::string(Label::EmuValueOffCard),
                RowOverride::Unified(_) => system_value(spec, prefs, model),
            }
        } else {
            language::string(Label::EmuValueNew3dsOnly)
        };
        let default = (supported && state != RowOverride::Unified(SystemOverride::Auto))
            .then(|| default_plan(spec.keys[0], model, prefs.global).map(|plan| plan_runner(&plan).into_owned()))
            .flatten();
        let needs = (!supported).then(|| language::string(Label::SettingNew3ds));
        help_card(spec.name.text(), preview, default, needs, system_note(spec, prefs, model, &self.detected))
    }

    #[optimize(size)]
    fn system_picker(&self, spec: &SystemSpec, prefs: &Prefs, model: ConsoleModel, place: Place) -> Picker {
        let choices = choices_for(spec, model);
        let auto_name = default_plan(spec.keys[0], model, prefs.global).map(|plan| plan_runner(&plan).into_owned());
        let options = choices
            .iter()
            .map(|choice| match choice {
                SystemChoice::Auto => language::string(Label::EmuValueAuto),
                SystemChoice::Standalone(emu) => standalone_name(*emu).to_string(),
                SystemChoice::Core(key) => core_name(key).into_owned(),
                SystemChoice::RomFolder => language::string(Label::EmuModeRomFolders),
                SystemChoice::Off => language::string(Label::EmuValueOff),
            })
            .collect();
        let samples = choices
            .iter()
            .map(|choice| match choice {
                SystemChoice::Auto => auto_name.clone(),
                SystemChoice::Standalone(emu) => self.detected.status(*emu).map(|is_installed| {
                    language::string(if is_installed {
                        Label::EmuStatusInstalled
                    } else {
                        Label::EmuStatusNotInstalled
                    })
                }),
                SystemChoice::Core(key)
                    if model == ConsoleModel::Old3ds && core_old3ds_tier(key) == Old3dsTier::Slow =>
                {
                    Some(language::string(Label::EmuStatusSlowOld))
                }
                SystemChoice::RomFolder => Some(language::string(Label::EmuModeRomFoldersSample)),
                SystemChoice::Core(_) | SystemChoice::Off => None,
            })
            .collect();
        let selected = match row_override(spec, prefs) {
            RowOverride::Unified(ref current) => selected_choice(&choices, current, prefs.global, spec.keys[0]),
            RowOverride::Mixed => None,
        };
        build_picker(spec.name.text(), options, samples, selected, place)
    }

    #[inline(never)]
    #[optimize(size)]
    pub fn bottom(&self, frame: &Frame) -> Bottom {
        let prefs = self.shown();
        let model = ConsoleModel::from_is_new(frame.app.plat.is_new_3ds());
        let total = Self::total_rows();
        let model_badge = language::string(if model == ConsoleModel::New3ds {
            Label::SettingGamesModelNew
        } else {
            Label::SettingGamesModelOld
        });
        let rows = self.place.list(total, MENU_WINDOW, |index| {
            if index == 0 {
                return default_mode_row(prefs);
            }
            if index == 1 {
                return MenuRow::heading(language::string(Label::SettingGamesHeadingSystems), model_badge.clone());
            }
            let spec = &SYSTEMS[index - 2];
            let supported = is_supported(spec, model);
            let value = if supported {
                system_value(spec, prefs, model)
            } else {
                language::string(Label::EmuNoteUnsupportedOld)
            };
            MenuRow {
                name: spec.name.text(),
                value,
                note: String::new(),
                tone: if supported { Tone::Accent } else { Tone::Muted },
                opens: if supported { Opens::List } else { Opens::Nothing },
                is_enabled: supported,
            }
        });
        let picker = self.pick.and_then(|place| {
            let cursor = self.place.cursor();
            if cursor == 0 {
                Some(mode_picker(prefs.global, place))
            } else {
                SYSTEMS.get(cursor.saturating_sub(2)).map(|spec| self.system_picker(spec, prefs, model, place))
            }
        });
        let undo = Command::new(Key::X, language::string(Label::ControlUndoChanges));
        Bottom::Menu(Menu {
            title: language::string(Label::HeadGames),
            note: String::new(),
            has_back: true,
            rows,
            shift: self.place.shift(total, MENU_WINDOW),
            actions: Vec::new(),
            header: self.edited.has_changes().then_some(undo),
            picker,
        })
    }
}
