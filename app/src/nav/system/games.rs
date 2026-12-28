//! Settings > Games: hardware-aware emulator defaults and per-system overrides.

mod spec;
#[cfg(test)]
mod tests;

use server::emu::prefs::{LaunchTarget, Prefs, SystemOverride};
use server::emu::{ConsoleModel, GlobalDefault, default_plan};
use ui::Label;
use ui::model::{Bottom, Command, Key, Menu, MenuRow, Opens, Picker, Place, SettingHelp, Tone, Top};
use ui::screens::MENU_WINDOW;

use self::spec::{
    DetectedCache, MODES, SYSTEMS, SystemChoice, SystemSpec, choices_for, core_name, core_target, is_supported,
    mode_card_text, mode_option_text, mode_row_text, plan_runner, selected_choice, standalone_name, system_note,
    system_value,
};
use super::pick::{self, Picked};
use crate::app::App;
use crate::language;
use crate::nav::{Control, Frame, Keys};

/// Heading row inside `Page::Games` separating global mode from systems.
const GAMES_HEADINGS: [usize; 1] = [1];

/// Draft state for non-Copy `Prefs` edits with undo support.
#[derive(Default)]
struct PrefsDraft {
    opened: Option<Prefs>,
    edited: Option<Prefs>,
}

impl PrefsDraft {
    fn begin(&mut self, saved: Prefs) {
        self.opened = Some(saved);
        self.edited = None;
    }

    fn edit(&mut self, saved: Prefs) -> &mut Prefs {
        let base = self.opened.get_or_insert(saved);
        self.edited.get_or_insert_with(|| base.clone())
    }

    fn edited(&self) -> Option<&Prefs> {
        self.edited.as_ref()
    }

    fn has_changes(&self) -> bool {
        matches!((&self.opened, &self.edited), (Some(opened), Some(edited)) if edited != opened)
    }

    fn discard(&mut self) {
        self.edited = None;
    }

    fn take(&mut self) -> Option<Prefs> {
        let opened = self.opened.take()?;
        self.edited.take().filter(|edited| *edited != opened)
    }
}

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

#[optimize(size)]
pub(super) fn mode_picker(current: GlobalDefault, place: Place) -> Picker {
    let options = MODES.iter().map(|mode| mode_option_text(*mode).to_string()).collect();
    let samples = MODES
        .iter()
        .map(|mode| (*mode == GlobalDefault::RomFolder).then(|| language::string(Label::EmuModeRomFoldersSample)))
        .collect();
    let selected = MODES.iter().position(|mode| *mode == current);
    Picker {
        title: language::string(Label::SettingGamesDefaultMode),
        options,
        samples,
        selected,
        default: Some(0),
        cursor: place.cursor(),
        offset: place.offset(),
    }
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
    Top::Setting(SettingHelp {
        group: language::string(Label::SettingGroupGames),
        name: language::string(Label::SettingGamesDefaultMode),
        preview: mode_card_text(prefs.global).to_string(),
        is_path: false,
        default: Some(mode_option_text(GlobalDefault::HomeIcon).to_string()),
        needs: None,
        last: None,
        note: Some(language::string(Label::SettingGamesDefaultModeNote)),
    })
}

impl Games {
    /// Starts a fresh draft from persisted preferences.
    pub fn begin(&mut self, saved: Prefs) {
        self.edited.begin(saved);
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

    /// Applies edited emulator preferences off-thread if changed.
    pub fn apply_edited(&mut self, app: &App) {
        if let Some(edited) = self.edited.take() {
            app.emu_prefs.apply(app, edited);
        }
    }

    /// Refreshes standalone emulator detection cache without blocking.
    pub fn prepare(&mut self, app: &App) {
        self.detected.prepare(app);
    }

    /// Preferences currently displayed, including draft edits.
    pub fn shown(&self, app: &App) -> Prefs {
        self.edited.edited().cloned().unwrap_or_else(|| app.emu_prefs.current())
    }

    /// Updates global default mode inside the active draft.
    pub fn set_global(&mut self, app: &App, mode: GlobalDefault) {
        let saved = app.emu_prefs.current();
        self.edited.edit(saved).global = mode;
    }

    fn set_system(&mut self, app: &App, spec: &SystemSpec, choice: SystemChoice) {
        let saved = app.emu_prefs.current();
        let draft = self.edited.edit(saved);
        let global = draft.global;
        let setting = match choice {
            SystemChoice::Auto => SystemOverride::Auto,
            SystemChoice::Standalone(emu) => SystemOverride::Concrete(LaunchTarget::Standalone(emu)),
            SystemChoice::Core(core) => SystemOverride::Concrete(core_target(global, spec.keys[0], core)),
            SystemChoice::RomFolder => SystemOverride::Concrete(LaunchTarget::RomFolder { core: None }),
            SystemChoice::Off => SystemOverride::Off,
        };
        for &key in spec.keys {
            if setting == SystemOverride::Auto {
                draft.clear_system(key);
            } else {
                draft.set_system(key, setting.clone());
            }
        }
    }

    /// Summary row inside `Page::Settings` that opens `Page::Games`.
    #[optimize(size)]
    pub fn settings_systems_row(&self, app: &App) -> MenuRow {
        let prefs = self.shown(app);
        let custom = SYSTEMS.iter().filter(|spec| prefs.system(spec.keys[0]) != SystemOverride::Auto).count();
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
        Top::Setting(SettingHelp {
            group: language::string(Label::SettingGroupGames),
            name: language::string(Label::SettingGamesSystems),
            preview: language::string(preview),
            is_path: false,
            default: None,
            needs: None,
            last: None,
            note: Some(note),
        })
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
            if cursor == 0 {
                self.pick = match pick::input(&mut place, keys, mode_count()) {
                    Picked::Stay => Some(place),
                    Picked::Close => None,
                    Picked::Chosen(index) => {
                        if let Some(mode) = mode_at(index) {
                            self.set_global(frame.app, mode);
                        }
                        None
                    }
                };
            } else if let Some(spec) = SYSTEMS.get(cursor.saturating_sub(2)) {
                let choices = choices_for(spec);
                self.pick = match pick::input(&mut place, keys, choices.len()) {
                    Picked::Stay => Some(place),
                    Picked::Close => None,
                    Picked::Chosen(index) => {
                        if let Some(&choice) = choices.get(index) {
                            self.set_system(frame.app, spec, choice);
                        }
                        None
                    }
                };
            }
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
        let prefs = self.shown(frame.app);
        if cursor == 0 {
            self.pick = Some(pick::open(mode_opening(prefs.global), mode_count()));
        } else if let Some(spec) = SYSTEMS.get(cursor.saturating_sub(2))
            && is_supported(spec, model)
        {
            let choices = choices_for(spec);
            let opening = selected_choice(&choices, &prefs.system(spec.keys[0])).unwrap_or(0);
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

    #[optimize(size)]
    pub fn top(&self, frame: &Frame) -> Top {
        let prefs = self.shown(frame.app);
        let cursor = self.place.cursor();
        if cursor == 0 {
            return default_mode_card(&prefs);
        }
        let Some(spec) = SYSTEMS.get(cursor.saturating_sub(2)) else {
            return default_mode_card(&prefs);
        };
        let model = ConsoleModel::from_is_new(frame.app.plat.is_new_3ds());
        let supported = is_supported(spec, model);
        let current = prefs.system(spec.keys[0]);
        let preview = if !supported {
            language::string(Label::EmuValueNew3dsOnly)
        } else if current == SystemOverride::Off {
            language::string(Label::EmuValueOffCard)
        } else {
            system_value(spec, &prefs, model)
        };
        let default = (supported && current != SystemOverride::Auto)
            .then(|| default_plan(spec.keys[0], model, prefs.global).map(|plan| plan_runner(&plan).into_owned()))
            .flatten();
        let needs = (!supported).then(|| language::string(Label::SettingNew3ds));
        Top::Setting(SettingHelp {
            group: language::string(Label::SettingGroupGames),
            name: spec.name.text(),
            preview,
            is_path: false,
            default,
            needs,
            last: None,
            note: Some(system_note(spec, &prefs, model, &self.detected)),
        })
    }

    #[optimize(size)]
    fn system_picker(&self, spec: &SystemSpec, prefs: &Prefs, model: ConsoleModel, place: Place) -> Picker {
        let choices = choices_for(spec);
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
                SystemChoice::RomFolder => Some(language::string(Label::EmuModeRomFoldersSample)),
                SystemChoice::Core(_) | SystemChoice::Off => None,
            })
            .collect();
        let selected = selected_choice(&choices, &prefs.system(spec.keys[0]));
        Picker {
            title: spec.name.text(),
            options,
            samples,
            selected,
            default: Some(0),
            cursor: place.cursor(),
            offset: place.offset(),
        }
    }

    #[optimize(size)]
    pub fn bottom(&self, frame: &Frame) -> Bottom {
        let prefs = self.shown(frame.app);
        let model = ConsoleModel::from_is_new(frame.app.plat.is_new_3ds());
        let total = Self::total_rows();
        let model_badge = language::string(if model == ConsoleModel::New3ds {
            Label::SettingGamesModelNew
        } else {
            Label::SettingGamesModelOld
        });
        let rows = self.place.list(total, MENU_WINDOW, |index| {
            if index == 0 {
                return default_mode_row(&prefs);
            }
            if index == 1 {
                return MenuRow::heading(language::string(Label::SettingGamesHeadingSystems), model_badge.clone());
            }
            let spec = &SYSTEMS[index - 2];
            let supported = is_supported(spec, model);
            let value = if supported {
                system_value(spec, &prefs, model)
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
                SYSTEMS.get(cursor.saturating_sub(2)).map(|spec| self.system_picker(spec, &prefs, model, place))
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
