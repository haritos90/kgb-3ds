//! The Settings page of the System tab.

mod layout;

use server::config::registry::{Entry, Kind, ListRow, PageRow, Spot, Value, is_under_its_need};
use server::config::{Check, Settings};
use server::state::Note;
use server::time;
use server::toast::Toast;
use server::undo;
use ui::Label;
use ui::model::{Bottom, Command, Key, Menu, MenuRow, Opens, Picker, Place, SettingHelp, Switch, Tone, Top};
use ui::screens::MENU_WINDOW;

pub(super) use self::layout::row_at;
pub(crate) use self::layout::{SETTINGS_HEADINGS, SETTINGS_ROWS};
use self::layout::{SettingRow, setting_row};
use super::games;
use super::pick::{self, Picked};
use super::{Page, State};
use crate::app::App;
use crate::language;
use crate::nav::{Ask, Control, Effect, Frame, Keys};

/// Whether A opens its values in a list.
fn opens_list(entry: &Entry) -> bool {
    matches!(entry.kind(), Kind::Choice | Kind::Number)
}

/// Settings as the page starts from: any waiting restart applied.
pub(super) fn saved(frame: &Frame) -> Settings {
    frame.app.wanted(&frame.settings)
}

/// What a greyed `entry` waits for, unless right under it.
fn needed(entry: &Entry, shown: &Settings, is_new_3ds: bool) -> Option<String> {
    if !entry.suits(is_new_3ds) {
        return Some(language::string(Label::SettingNew3ds));
    }
    let row = entry.need().filter(|_| !entry.is_available(shown) && !is_under_its_need(entry))?.row?;
    Some(language::string(row.label))
}

/// Whether `entry`'s row acts on `shown`, on this console.
fn is_open(entry: &Entry, shown: &Settings, is_new_3ds: bool) -> bool {
    entry.is_available(shown) && entry.suits(is_new_3ds)
}

/// A row of `shown`, marked while it waits on something.
#[optimize(size)]
pub(super) fn menu_row(
    PageRow { entry, row }: PageRow,
    (shown, is_new_3ds, signed_in): (&Settings, bool, usize),
    (saved, current): (&Settings, &Settings),
    defaults: &Settings,
) -> MenuRow {
    let waits = entry.value(shown) == entry.value(saved) && entry.value(saved) != entry.value(current);
    let needed = needed(entry, shown, is_new_3ds);
    let (value, opens) = match (entry.value(shown), entry.value(defaults)) {
        (Value::Switch(is_on), Value::Switch(default)) => {
            (String::new(), Opens::Switch(Switch { is_on, default: Some(default) }))
        }
        (value, _) => {
            let opens = match entry.kind() {
                Kind::Choice | Kind::Number => Opens::List,
                Kind::Folder => Opens::Folder,
                _ => Opens::Nothing,
            };
            let text = match entry.kind() {
                // Not a setting: the browsers it would sign out.
                Kind::SignOut => language::count(signed_in as u64),
                _ => entry.text(value, Spot::Row, language::locale()),
            };
            // A greyed row's value is not in effect.
            let words = if needed.is_some() {
                String::new()
            } else if waits {
                language::fill(Label::SettingValueAfterRestart, &[&text])
            } else {
                text
            };
            (words, opens)
        }
    };
    let note = match needed {
        Some(name) => language::fill(Label::SettingRequiresNote, &[&name]),
        None if waits && matches!(opens, Opens::Switch(_)) => language::string(Label::SettingAfterRestart),
        None => String::new(),
    };
    let tone = if waits { Tone::Warn } else { Tone::Accent };
    let is_enabled = is_open(entry, shown, is_new_3ds);
    MenuRow { name: language::string(row.label), value, note, tone, opens, is_enabled }
}

/// Result of a background undo-shrink check.
pub(super) struct ShrinkCheck {
    turn: u32,
    entry: &'static Entry,
    value: Value,
    name: String,
    leaving: Option<undo::Leaving>,
}

/// Checks undo overflow off-thread when no snapshot is cached.
fn check_leaving_off_thread(
    storages: &dyn server::platform::Fs,
    state: &server::state::State,
    limit: u64,
) -> Option<undo::Leaving> {
    undo::leaving(storages, state, limit).ok()
}

/// Builds a ShrinkUndo prompt when `leaving` drops entries.
fn shrink_ask(entry: &'static Entry, value: Value, name: String, leaving: Option<undo::Leaving>) -> Option<Ask> {
    let leaving = leaving.filter(|leaving| leaving.entries > 0)?;
    Some(Ask::ShrinkUndo { entry, value, name, leaving })
}

/// Tells of a secret the random source could not make.
fn not_made(frame: &Frame, made: std::io::Result<()>) {
    frame.app.state.log_err(made, |fault| {
        frame.app.refusals.because(Toast::PasswordNotMade, fault.failure);
        Note::password_not_made(fault)
    });
}

/// The `Last` line: when `check` last succeeded.
fn last_run(app: &App, settings: &Settings, check: Check) -> String {
    let never = || language::string(Label::SettingNever);
    app.homebrew.last_checked(check).map_or_else(never, |at| language::moment(at, settings.date, settings.time))
}

/// The top-screen help card for `page_row` under `group`.
#[optimize(size)]
pub(super) fn setting_card(
    frame: &Frame,
    PageRow { entry, row }: PageRow,
    group: Label,
    settings: &Settings,
    defaults: &Settings,
) -> Top {
    let text = |of: &Settings, spot: Spot| entry.text(entry.value(of), spot, settings.locale());
    let preview = match entry.kind() {
        Kind::SignOut => {
            let signed_in = language::count(frame.app.state.signed_in() as u64);
            language::fill(Label::ValueSignedIn, &[&signed_in])
        }
        _ => text(settings, Spot::Card { now: time::now() }),
    };
    Top::Setting(SettingHelp {
        group: language::string(group),
        name: language::string(row.label),
        preview,
        is_path: entry.kind() == Kind::Folder,
        default: row.names_default.then(|| text(defaults, Spot::List)),
        needs: needed(entry, settings, frame.app.plat.is_new_3ds()),
        last: row.last_run.map(|check| last_run(frame.app, settings, check)),
        note: (!row.notes.is_empty()).then(|| {
            let sentences: Vec<String> = row.notes.iter().map(|label| language::string(*label)).collect();
            sentences.join(" ")
        }),
    })
}

impl State {
    #[optimize(size)]
    pub(super) fn settings_input(&mut self, frame: &Frame, keys: &Keys) -> Effect {
        if let Some(effect) = self.chooser_input(frame, keys) {
            return effect;
        }
        if let Some(place) = self.pick {
            return self.pick_input(frame, keys, place);
        }
        let total = SETTINGS_ROWS;
        self.setting.step(keys.up_down, total, MENU_WINDOW);
        self.setting.scroll(keys.scroll, total, MENU_WINDOW);
        let mut is_chosen = keys.is_pressed(Key::A);
        // A first tap selects; a second one chooses the row.
        if keys.row.is_some_and(|i| self.setting.tap(i, total, MENU_WINDOW)) {
            is_chosen = true;
        }
        // A switch flips at the first tap.
        if let Some(i) = keys.switch {
            self.setting.tap(i, total, MENU_WINDOW);
            is_chosen = true;
        }
        if keys.is_pressed(Key::B) {
            self.cancel_shrink();
            self.page = Page::Menu;
            return Effect::ApplySettings;
        }
        let saved = saved(frame);
        if keys.is_pressed(Key::X) && (self.edited.has_changes() || self.games.has_changes()) {
            self.cancel_shrink();
            self.edited.discard();
            self.games.discard();
            self.page = Page::Menu;
            return Effect::None;
        }
        if !is_chosen {
            return Effect::None;
        }
        match setting_row(self.setting.cursor()) {
            SettingRow::GamesDefaultMode => {
                let current = self.games.shown().global;
                self.pick = Some(pick::open(games::mode_opening(current), games::mode_count()));
                return Effect::None;
            }
            SettingRow::GamesSystems => {
                self.games.open_page();
                self.page = Page::Games;
                return Effect::None;
            }
            SettingRow::GamesHeading | SettingRow::Registry(ListRow::Heading(_)) => return Effect::None,
            SettingRow::Registry(ListRow::Setting(page_row)) => {
                let entry = page_row.entry;
                if !is_open(entry, self.edited.shown(&saved), frame.app.plat.is_new_3ds()) {
                    return Effect::None;
                }
                match entry.kind() {
                    Kind::Switch => {
                        let effect = self.flip(&saved, entry);
                        // Turned on, App password shows its letters at once.
                        let made = self.edited.edit(saved).fill_secrets(|bytes| frame.app.plat.secret(bytes));
                        not_made(frame, made);
                        return effect;
                    }
                    Kind::Password => {
                        let renewed = entry.renew(self.edited.edit(saved), &mut |bytes| frame.app.plat.secret(bytes));
                        not_made(frame, renewed);
                    }
                    Kind::SignOut => return Effect::Ask(Ask::SignOutAll),
                    Kind::Folder => {
                        if let Value::Folder(folder) = entry.value(self.edited.shown(&saved)) {
                            self.choose_folder(frame, &folder);
                        }
                    }
                    Kind::Choice | Kind::Number => {
                        let offer = entry.offer(self.edited.shown(&saved), &self.default_settings());
                        self.pick = Some(pick::open(offer.opening(), offer.values.len()));
                    }
                    // No row holds a PIN; Clocks lists the zones.
                    Kind::Pin | Kind::Zone => {}
                }
            }
        }
        Effect::None
    }

    /// Turns a switch over; turning NAND access on asks first.
    fn flip(&mut self, saved: &Settings, entry: &Entry) -> Effect {
        let value = Value::Switch(entry.value(self.edited.shown(saved)) != Value::Switch(true));
        if entry.asks_first && value == Value::Switch(true) {
            return Effect::Ask(Ask::EnableNand);
        }
        entry.set(self.edited.edit(*saved), value);
        Effect::None
    }

    /// Up and Down move, A or a tap picks.
    #[optimize(size)]
    fn pick_input(&mut self, frame: &Frame, keys: &Keys, mut place: Place) -> Effect {
        if matches!(setting_row(self.setting.cursor()), SettingRow::GamesDefaultMode) {
            self.pick = match pick::input(&mut place, keys, games::mode_count()) {
                Picked::Stay => Some(place),
                Picked::Close => None,
                Picked::Chosen(index) => {
                    if let Some(mode) = games::mode_at(index) {
                        self.games.set_global(mode);
                    }
                    None
                }
            };
            return Effect::None;
        }
        let (entry, saved) = (row_at(self.setting.cursor()).entry, saved(frame));
        let offer = entry.offer(self.edited.shown(&saved), &self.default_settings());
        self.pick = match pick::input(&mut place, keys, offer.values.len()) {
            Picked::Stay => Some(place),
            Picked::Close => None,
            Picked::Chosen(i) => {
                let shown = *self.edited.shown(&saved);
                let value = offer.values.get(i).copied().filter(|value| *value != entry.value(&shown));
                self.pick = None;
                if let Some(value) = value {
                    return self.choose_setting(frame, &saved, &shown, entry, value);
                }
                None
            }
        };
        Effect::None
    }

    /// Applies `value`, checking undo overflow without blocking UI.
    fn choose_setting(
        &mut self,
        frame: &Frame,
        saved: &Settings,
        shown: &Settings,
        entry: &'static Entry,
        value: Value,
    ) -> Effect {
        let mut tried = *shown;
        entry.set(&mut tried, value);
        self.cancel_shrink();
        let turn = self.shrink_turn;
        let limit = undo::limit(&tried);
        if limit >= undo::limit(shown) {
            entry.set(self.edited.edit(*saved), value);
            return Effect::None;
        }
        let name = if limit == 0 { String::new() } else { entry.text(value, Spot::List, language::locale()) };
        if let Some(entries) = frame.app.state.undo_snapshot() {
            let leaving = undo::leaving_from(&entries, limit);
            if leaving.entries > 0 {
                return Effect::Ask(Ask::ShrinkUndo { entry, value, name, leaving });
            }
            entry.set(self.edited.edit(*saved), value);
            return Effect::None;
        }
        if self.shrink_lane.is_free() {
            let (storages, state) = (frame.app.storages.clone(), frame.app.state.clone());
            self.shrink_lane.start(frame.app, move || ShrinkCheck {
                turn,
                entry,
                value,
                name,
                leaving: check_leaving_off_thread(storages.as_ref(), &state, limit),
            });
        }
        self.take_shrink(frame).map_or(Effect::None, Effect::Ask)
    }

    /// Harvests a finished background undo-shrink check.
    pub(super) fn take_shrink(&mut self, frame: &Frame) -> Option<Ask> {
        let ShrinkCheck { turn, entry, value, name, leaving } = self.shrink_lane.take()?;
        if self.page != Page::Settings || turn != self.shrink_turn {
            return None;
        }
        if let Some(ask) = shrink_ask(entry, value, name, leaving) {
            return Some(ask);
        }
        let saved = saved(frame);
        entry.set(self.edited.edit(saved), value);
        None
    }

    /// Sets the value a question waited on.
    pub fn set_asked(&mut self, saved: &Settings, entry: &Entry, value: Value) {
        entry.set(self.edited.edit(*saved), value);
    }

    /// Turns NAND access on in the settings being edited.
    pub fn allow_nand(&mut self, saved: &Settings) {
        let draft = self.edited.edit(*saved);
        draft.is_nand_on = draft.is_debug;
    }

    /// Settings as they stand when none is set.
    fn default_settings(&self) -> Settings {
        Settings::defaults(self.defaults)
    }

    #[optimize(size)]
    pub(super) fn setting_controls(&self, frame: &Frame) -> Vec<Control> {
        if let Some(controls) = self.chooser_controls() {
            return controls;
        }
        if self.pick.is_some() {
            return pick::CONTROLS.to_vec();
        }
        let back = Control::named(&[Key::B], Label::ControlBack);
        match setting_row(self.setting.cursor()) {
            SettingRow::GamesDefaultMode => vec![Control::named(&[Key::A], Label::ControlChoose), back],
            SettingRow::GamesSystems => vec![Control::named(&[Key::A], Label::ControlOpen), back],
            SettingRow::GamesHeading | SettingRow::Registry(ListRow::Heading(_)) => vec![back],
            SettingRow::Registry(ListRow::Setting(page_row)) => {
                let entry = page_row.entry;
                // A greyed row takes no change.
                if !is_open(entry, self.edited.shown(&saved(frame)), frame.app.plat.is_new_3ds()) {
                    return vec![back];
                }
                let act = if opens_list(entry) { Label::ControlChoose } else { Label::ControlChange };
                vec![Control::named(&[Key::A], act), back]
            }
        }
    }

    #[inline(never)]
    #[optimize(size)]
    pub(super) fn setting_top(&self, frame: &Frame) -> Top {
        if let Some(top) = self.chooser_top(frame) {
            return top;
        }
        match setting_row(self.setting.cursor()) {
            SettingRow::GamesDefaultMode => return games::default_mode_card(self.games.shown()),
            SettingRow::GamesSystems => return self.games.settings_systems_card(frame),
            SettingRow::GamesHeading | SettingRow::Registry(_) => {}
        }
        let (page_row, saved) = (row_at(self.setting.cursor()), saved(frame));
        let settings = self.edited.shown(&saved);
        setting_card(frame, page_row, page_row.row.group.label(), settings, &self.default_settings())
    }

    #[inline(never)]
    #[optimize(size)]
    pub(super) fn setting_bottom(&self, frame: &Frame) -> Bottom {
        if let Some(bottom) = self.chooser_bottom(frame) {
            return bottom;
        }
        let saved = saved(frame);
        let settings = self.edited.shown(&saved);
        let emu_prefs = self.games.shown();
        let locale = language::locale();
        let (total, defaults) = (SETTINGS_ROWS, self.default_settings());
        let console = (settings, frame.app.plat.is_new_3ds(), frame.app.state.signed_in());
        let rows = self.setting.list(total, MENU_WINDOW, |i| match setting_row(i) {
            SettingRow::Registry(ListRow::Heading(group)) => {
                MenuRow::heading(language::string(group.label()), String::new())
            }
            SettingRow::Registry(ListRow::Setting(row)) => menu_row(row, console, (&saved, &frame.settings), &defaults),
            SettingRow::GamesHeading => MenuRow::heading(language::string(Label::SettingGroupGames), String::new()),
            SettingRow::GamesDefaultMode => games::default_mode_row(emu_prefs),
            SettingRow::GamesSystems => self.games.settings_systems_row(),
        });
        let picker = self.pick.map(|place| {
            if matches!(setting_row(self.setting.cursor()), SettingRow::GamesDefaultMode) {
                return games::mode_picker(emu_prefs.global, place);
            }
            let PageRow { entry, row } = row_at(self.setting.cursor());
            let offer = entry.offer(settings, &self.default_settings());
            let samples = offer.values.iter().map(|value| entry.sample(settings, *value)).collect();
            let words = |value: &Value| entry.text(*value, Spot::List, locale);
            Picker { samples, ..pick::picker(language::string(row.label), &offer, place, words) }
        });
        let undo = Command::new(Key::X, language::string(Label::ControlUndoChanges));
        let has_changes = self.edited.has_changes() || self.games.has_changes();
        Bottom::Menu(Menu {
            title: language::string(Label::HeadSettings),
            note: String::new(),
            has_back: true,
            rows,
            shift: self.setting.shift(total, MENU_WINDOW),
            actions: Vec::new(),
            header: has_changes.then_some(undo),
            picker,
        })
    }
}

#[cfg(test)]
mod tests;
