//! The Updates page of the System tab.

use server::config::registry::{PageRow, Spot, UPDATES, Value};
use server::config::{Check, Settings};
use server::state::Checks;
use server::time::Formats;
use ui::Label;
use ui::model::{Bottom, Command, Fact, Key, Menu, MenuRow, Opens, Picker, Place, Readings, Tone, Top};
use ui::screens::{FACT_ROWS, MENU_WINDOW};

use self::checks::{Act, Known, is_gone};
use self::cores::{CoreAct, CoreView};
use super::pick::{self, Picked};
use super::settings::{menu_row, setting_card};
use crate::app::App;
use crate::homebrew::{self, CheckState, Kept};
use crate::language;
use crate::nav::release::Release;
use crate::nav::store::{HomebrewUpdates, OutdatedApp};
use crate::nav::{Ask, Control, Effect, Frame, Keys};

mod checks;
mod cores;

#[cfg(test)]
mod tests;

pub use self::cores::{CoreSourceConfig, CoreUpdates};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Row {
    Install,
    /// One check, asked for by itself.
    Check(Check),
    /// Signed core template updates.
    Cores,
    /// The setting of `UPDATES` at this place.
    Setting(usize),
}

const ROWS: [Row; 8] = [
    Row::Install,
    Row::Check(Check::App),
    Row::Check(Check::List),
    Row::Check(Check::Games),
    Row::Cores,
    Row::Setting(0),
    Row::Setting(1),
    Row::Setting(2),
];
const CHECK_ALL: Label = Label::ControlCheckAll;
/// The setting chosen from a list; the others are switches.
const APP_CHECK: PageRow = UPDATES[0];

/// The visible rows: install first while a release waits.
fn rows(app: &App) -> &'static [Row] {
    &ROWS[usize::from(!app.homebrew.has_ready())..]
}

fn fact(label: Label, value: String, tone: Tone) -> Fact {
    Fact { label: language::string(label), value, tone, mark: None }
}

/// The downloaded release's size and time line.
fn downloaded_value(kept: &Kept, settings: &Settings) -> Option<String> {
    let size = kept.size.map(language::size);
    let at = kept.downloaded.map(|at| language::moment(at, settings.date, settings.time));
    match (size, at) {
        (Some(size), Some(at)) => Some(format!("{size} · {at}")),
        (Some(size), None) => Some(size),
        (None, Some(at)) => Some(at),
        (None, None) => None,
    }
}

/// When `check` last succeeded in full, or why it failed.
fn checked_fact(
    (app, settings): (&App, &Settings),
    (check, label): (Check, Label),
    of: impl FnOnce(String) -> String,
) -> Fact {
    let (value, tone) = match (app.homebrew.check_state(check), app.homebrew.last_checked(check)) {
        (CheckState::Failed(fault), _) => (language::cause(&fault), Tone::Warn),
        (_, Some(at)) => (of(language::moment(at, settings.date, settings.time)), Tone::Plain),
        (_, None) => (language::string(Label::SettingNever), Tone::Muted),
    };
    fact(label, value, tone)
}

/// How many games are listed, and when that was checked.
fn listed(games: u64, at: &str) -> String {
    match games {
        0 => language::fill(Label::ValueCheckedAt, &[at]),
        games => language::counted_with(Label::ValueGamesChecked, games as usize, &[&language::count(games), at]),
    }
}

/// The top screen's facts: installed, latest, downloaded, checks.
#[inline(never)]
#[optimize(size)]
fn facts(frame: &Frame, cores: &CoreView) -> Vec<Fact> {
    let shown = (frame.app, &frame.settings);
    let (app, settings) = shown;
    let installed = fact(
        Label::FactInstalled,
        format!("{} · {}", server::VERSION, language::date(server::BUILT, settings.date)),
        Tone::Plain,
    );
    let kept = app.homebrew.kept();
    let app_failed = matches!(app.homebrew.check_state(Check::App), CheckState::Failed(_));
    let newer = (!app_failed)
        .then(|| app.homebrew.latest())
        .flatten()
        .filter(|newest| newest.latest.is_newer_than(server::VERSION))
        .map(|newest| newest.latest.version)
        .filter(|version| !app.download_fault(version).is_some_and(|fault| is_gone(&fault)))
        .or_else(|| kept.as_ref().map(|kept| kept.ready.version.clone()));
    let latest = newer.map(|version| fact(Label::ReleaseLatest, version, Tone::Good));
    let downloaded = kept
        .as_ref()
        .and_then(|kept| downloaded_value(kept, settings))
        .map(|value| fact(Label::FactDownloaded, value, Tone::Plain));
    let mut out = vec![installed];
    out.extend(latest);
    out.extend(downloaded);
    out.extend([
        checked_fact(shown, (Check::App, Label::FactChecked), |at| at),
        checked_fact(shown, (Check::List, Label::FactHomebrew), |at| language::fill(Label::ValueCheckedAt, &[&at])),
        checked_fact(shown, (Check::Games, Label::FactGames), |at| listed(app.homebrew.library().games(), &at)),
        cores.fact(settings),
    ]);
    out
}

/// Checked time and outdated apps for the Homebrew row.
#[inline(never)]
#[optimize(size)]
fn homebrew_facts(frame: &Frame, apps: &[OutdatedApp]) -> Vec<Fact> {
    let checked = checked_fact((frame.app, &frame.settings), (Check::List, Label::FactHomebrew), |at| {
        language::fill(Label::ValueCheckedAt, &[&at])
    });
    let limit = FACT_ROWS.saturating_sub(1);
    let shown = if apps.len() > limit { limit - 1 } else { apps.len() };
    let mut rows = Vec::with_capacity(1 + shown + usize::from(apps.len() > limit));
    rows.push(checked);
    for app in &apps[..shown] {
        let value = if app.installed.is_empty() || app.latest.is_empty() {
            app.latest.clone()
        } else {
            language::fill(Label::JobVersionChange, &[&app.installed, &app.latest])
        };
        rows.push(Fact { label: app.name.clone(), value, tone: Tone::Good, mark: None });
    }
    if apps.len() > limit {
        let rest = language::count((apps.len() - shown) as u64);
        let label = language::fill(Label::HomeAndMore, &[&rest]);
        rows.push(Fact { label, value: String::new(), tone: Tone::Muted, mark: None });
    }
    rows
}

/// What the Updates page hands back to System.
pub(super) enum Outcome {
    Stay,
    Close,
    Effect(Effect),
}

#[derive(Default)]
pub(super) struct Updates {
    place: Place,
    pick: Option<Place>,
    had_update: bool,
}

impl Updates {
    /// Opens the page at its top row.
    pub(super) fn open(&mut self, has_ready: bool) {
        self.place = Place::default();
        self.pick = None;
        self.had_update = has_ready;
    }

    /// Closes any open value list when leaving the tab.
    pub(super) fn close_pick(&mut self) {
        self.pick = None;
    }

    fn current(&self, app: &App) -> Row {
        let rows = rows(app);
        rows[self.place.cursor().min(rows.len() - 1)]
    }

    fn setting_of(row: Row) -> Option<PageRow> {
        match row {
            Row::Setting(i) => UPDATES.get(i).copied(),
            Row::Install | Row::Check(_) | Row::Cores => None,
        }
    }

    /// Keeps the cursor steady as Install comes or goes.
    pub(super) fn prepare(&mut self, app: &App) {
        app.core_updates.settle();
        let (has_update, total) = (app.homebrew.has_ready(), rows(app).len());
        if std::mem::replace(&mut self.had_update, has_update) == has_update {
            self.place.fit(total, MENU_WINDOW);
        } else {
            self.place.nudge(if has_update { 1 } else { -1 }, total, MENU_WINDOW);
        }
    }

    #[optimize(size)]
    pub(super) fn input(&mut self, frame: &Frame, keys: &Keys, defaults: Formats, updates: HomebrewUpdates) -> Outcome {
        if let Some(place) = self.pick {
            self.pick_input(frame, keys, place, defaults);
            return Outcome::Stay;
        }
        let rows = rows(frame.app);
        self.place.step(keys.up_down, rows.len(), MENU_WINDOW);
        self.place.scroll(keys.scroll, rows.len(), MENU_WINDOW);
        if keys.is_pressed(Key::B) {
            return Outcome::Close;
        }
        if keys.is_pressed(Key::X) {
            frame.app.check_updates();
            return Outcome::Stay;
        }
        let mut act = keys.is_pressed(Key::A);
        if let Some(i) = keys.switch {
            self.place.tap(i, rows.len(), MENU_WINDOW);
            act = true;
        } else if let Some(i) = keys.row {
            let is_again = self.place.tap(i, rows.len(), MENU_WINDOW);
            let current = self.current(frame.app);
            let single_tap_cores =
                current == Row::Cores && frame.app.core_updates.view(frame.app).action() == Some(CoreAct::Check);
            if is_again || matches!(current, Row::Install | Row::Check(_)) || single_tap_cores {
                act = true;
            }
        }
        if !act {
            return Outcome::Stay;
        }
        match self.current(frame.app) {
            Row::Install => {
                if let Some(release) = Release::of(frame.app, true) {
                    Outcome::Effect(Effect::Ask(Ask::Release(release)))
                } else {
                    frame.app.install_update();
                    Outcome::Stay
                }
            }
            Row::Check(check) => {
                match Act::on(frame.app, check, updates) {
                    Some(Act::Open) => return Outcome::Effect(Effect::ShowHomebrewUpdates),
                    Some(Act::Download) => frame.app.download_update(),
                    Some(Act::Check) => {
                        Checks::of(|due| due == check).into_iter().for_each(|due| frame.app.check_by_hand(due));
                    }
                    None => {}
                }
                Outcome::Stay
            }
            Row::Cores => {
                match frame.app.core_updates.view(frame.app).action() {
                    Some(CoreAct::Check) => frame.app.check_cores(true),
                    Some(CoreAct::Update) => frame.app.update_cores(),
                    None => {}
                }
                Outcome::Stay
            }
            Row::Setting(_) => {
                self.change(frame, defaults);
                Outcome::Stay
            }
        }
    }

    /// Flips the current switch, or opens its values.
    #[inline(never)]
    #[optimize(size)]
    fn change(&mut self, frame: &Frame, defaults: Formats) {
        let Some(PageRow { entry, .. }) = Self::setting_of(self.current(frame.app)) else { return };
        if let Value::Switch(is_on) = entry.value(&frame.settings) {
            frame.app.update_settings(|settings| entry.set(settings, Value::Switch(!is_on)));
            return;
        }
        let offer = entry.offer(&frame.settings, &Settings::defaults(defaults));
        self.pick = Some(pick::open(offer.opening(), offer.values.len()));
    }

    #[inline(never)]
    #[optimize(size)]
    fn pick_input(&mut self, frame: &Frame, keys: &Keys, mut place: Place, defaults: Formats) {
        let entry = APP_CHECK.entry;
        let offer = entry.offer(&frame.settings, &Settings::defaults(defaults));
        self.pick = match pick::input(&mut place, keys, offer.values.len()) {
            Picked::Stay => Some(place),
            Picked::Close => None,
            Picked::Chosen(i) => {
                if let Some(&value) = offer.values.get(i) {
                    frame.app.update_settings(|settings| entry.set(settings, value));
                }
                None
            }
        };
    }

    #[optimize(size)]
    pub(super) fn controls(&self, frame: &Frame, updates: HomebrewUpdates) -> Vec<Control> {
        if self.pick.is_some() {
            return pick::CONTROLS.to_vec();
        }
        let always = [Control::named(&[Key::X], CHECK_ALL), Control::named(&[Key::B], Label::ControlBack)];
        let action = match self.current(frame.app) {
            Row::Install => frame.app.update_to_install().map(|_| Label::ControlInstall),
            Row::Check(check) => Act::on(frame.app, check, updates).map(Act::label),
            Row::Cores => frame.app.core_updates.view(frame.app).action().map(CoreAct::label),
            Row::Setting(0) => Some(Label::ControlChoose),
            Row::Setting(_) => Some(Label::ControlChange),
        };
        action.map(|label| Control::named(&[Key::A], label)).into_iter().chain(always).collect()
    }

    /// Whether the Homebrew row currently shows outdated app facts.
    pub(super) fn shows_homebrew_outdated(&self, app: &App, updates: HomebrewUpdates) -> bool {
        self.current(app) == Row::Check(Check::List)
            && matches!(Known::of(app, Check::List, updates.count), Known::Outdated(..))
    }

    #[inline(never)]
    #[optimize(size)]
    pub(super) fn top(
        &self,
        frame: &Frame,
        defaults: Formats,
        updates: HomebrewUpdates,
        outdated_apps: &[OutdatedApp],
    ) -> Top {
        if let Some(page_row) = Self::setting_of(self.current(frame.app)) {
            let defaults = Settings::defaults(defaults);
            return setting_card(frame, page_row, Label::HeadUpdates, &frame.settings, &defaults);
        }
        let cores = frame.app.core_updates.view(frame.app);
        let rows = if self.shows_homebrew_outdated(frame.app, updates) {
            homebrew_facts(frame, outdated_apps)
        } else if self.current(frame.app) == Row::Cores && cores.shows_breakdown() {
            cores.breakdown_facts(frame)
        } else {
            facts(frame, &cores)
        };
        Top::Readings(Readings { title: language::string(Label::HeadUpdates), rows })
    }

    /// `updates` gives the homebrew count and openability.
    #[inline(never)]
    #[optimize(size)]
    pub(super) fn bottom(&self, frame: &Frame, defaults: Formats, updates: HomebrewUpdates) -> Bottom {
        let (rows, settings, defaults) = (rows(frame.app), &frame.settings, Settings::defaults(defaults));
        let is_new_3ds = frame.app.plat.is_new_3ds();
        let update = frame.app.homebrew.ready().map(|ready| (ready.version, frame.app.update_to_install().is_some()));
        let cores = frame.app.core_updates.view(frame.app);
        let plain = |name: String, (value, tone): (String, Tone), opens: Opens, is_enabled: bool| MenuRow {
            name,
            value,
            note: String::new(),
            tone,
            opens,
            is_enabled,
        };
        let list = self.place.list(rows.len(), MENU_WINDOW, |i| match rows[i] {
            Row::Install => {
                let (version, is_enabled) = update.clone().unwrap_or_default();
                plain(language::string(Label::MenuInstallUpdate), (version, Tone::Good), Opens::Nothing, is_enabled)
            }
            Row::Check(check) => {
                let opens =
                    if Act::on(frame.app, check, updates) == Some(Act::Open) { Opens::Page } else { Opens::Nothing };
                plain(homebrew::name(check), Known::of(frame.app, check, updates.count).value(settings), opens, true)
            }
            Row::Cores => cores.row(settings),
            Row::Setting(i) => menu_row(UPDATES[i], (settings, is_new_3ds, 0), (settings, settings), &defaults),
        });
        let picker = self.pick.map(|place| {
            let PageRow { entry, row } = APP_CHECK;
            let offer = entry.offer(settings, &defaults);
            let samples = offer.values.iter().map(|value| entry.sample(settings, *value)).collect();
            let words = |value: &Value| entry.text(*value, Spot::List, language::locale());
            Picker { samples, ..pick::picker(language::string(row.label), &offer, place, words) }
        });
        Bottom::Menu(Menu {
            title: language::string(Label::HeadUpdates),
            note: String::new(),
            has_back: true,
            rows: list,
            shift: self.place.shift(rows.len(), MENU_WINDOW),
            actions: Vec::new(),
            header: Some(Command::new(Key::X, language::string(CHECK_ALL))),
            picker,
        })
    }
}
