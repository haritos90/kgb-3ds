//! The Updates page of the System tab.

use server::config::registry::{PageRow, Spot, UPDATES, Value};
use server::config::{Check, Settings};
use server::time::Formats;
use ui::Label;
use ui::model::{Bottom, Fact, Key, Menu, MenuRow, Opens, Picker, Place, Readings, Tone, Top};
use ui::screens::MENU_WINDOW;

use super::pick::{self, Picked};
use super::settings::{menu_row, setting_card};
use crate::app::App;
use crate::homebrew::{CheckState, Kept};
use crate::language;
use crate::nav::release::Release;
use crate::nav::{Ask, Control, Effect, Frame, Keys};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Row {
    Install,
    Check,
    AppCheck,
    HomebrewAtStart,
}

const ROWS: [Row; 4] = [Row::Install, Row::Check, Row::AppCheck, Row::HomebrewAtStart];

/// The visible rows: install first while a release waits.
fn rows(app: &App) -> &'static [Row] {
    &ROWS[usize::from(!app.homebrew.has_ready())..]
}

/// The state shown on the Check for updates row.
enum CheckRow {
    Never,
    Checking,
    Downloading(String, u8),
    Current(u64),
    Newer(String),
    Failed,
    Ready(Option<u64>),
}

/// What the Check for updates row shows right now.
fn check_row(app: &App) -> CheckRow {
    if let Some((version, percent)) = app.downloading_update() {
        return CheckRow::Downloading(version, percent);
    }
    if app.homebrew.is_checking() {
        return CheckRow::Checking;
    }
    let app_state = app.homebrew.check_state(Check::App);
    if matches!(app_state, CheckState::Failed(_)) {
        return CheckRow::Failed;
    }
    let kept = app.homebrew.kept();
    let newer = app
        .homebrew
        .latest()
        .filter(|newest| newest.latest.is_newer_than(server::VERSION))
        .filter(|newest| kept.as_ref().is_none_or(|kept| kept.ready.version != newest.latest.version))
        .map(|newest| newest.latest.version);
    if let Some(version) = newer {
        return CheckRow::Newer(version);
    }
    if matches!(app.homebrew.check_state(Check::List), CheckState::Failed(_)) {
        return CheckRow::Failed;
    }
    let app_checked = app.homebrew.last_checked(Check::App);
    if kept.is_some() || app.homebrew.was_deleted() {
        return CheckRow::Ready(app_checked);
    }
    match app_checked {
        Some(at) => CheckRow::Current(at),
        None => CheckRow::Never,
    }
}

/// The Check for updates row's value and tone.
fn check_value(state: &CheckRow, settings: &Settings) -> (String, Tone) {
    let clock = |at| language::clock(at, settings.time);
    match state {
        CheckRow::Never | CheckRow::Ready(None) => (language::string(Label::ValueNeverChecked), Tone::Muted),
        CheckRow::Checking => (language::string(Label::ClocksChecking), Tone::Muted),
        CheckRow::Downloading(version, percent) => {
            (language::fill(Label::ValueDownloadAt, &[version, &percent.to_string()]), Tone::Accent)
        }
        CheckRow::Current(at) => (language::fill(Label::ValueUpToDate, &[&clock(*at)]), Tone::Muted),
        CheckRow::Newer(version) => (language::fill(Label::ValueAvailable, &[version]), Tone::Good),
        CheckRow::Failed => (language::string(Label::ValueCheckFailed), Tone::Warn),
        CheckRow::Ready(Some(at)) => (language::fill(Label::ValueCheckedAt, &[&clock(*at)]), Tone::Muted),
    }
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

/// The Checked line on top: app check status or time.
fn checked_fact(app: &App, settings: &Settings) -> Fact {
    let (value, tone) = match app.homebrew.check_state(Check::App) {
        CheckState::Running => (language::string(Label::ClocksChecking), Tone::Muted),
        CheckState::Failed(fault) => (language::cause(&fault), Tone::Warn),
        CheckState::Idle | CheckState::Ok => match app.homebrew.last_checked(Check::App) {
            Some(at) => (language::moment(at, settings.date, settings.time), Tone::Plain),
            None => (language::string(Label::SettingNever), Tone::Muted),
        },
    };
    fact(Label::FactChecked, value, tone)
}

/// The Homebrew line: count, up to date, or error.
fn homebrew_fact(app: &App, settings: &Settings, outdated: Option<usize>) -> Fact {
    let (value, tone) = match app.homebrew.check_state(Check::List) {
        CheckState::Running => (language::string(Label::ClocksChecking), Tone::Muted),
        CheckState::Failed(fault) => (language::cause(&fault), Tone::Warn),
        CheckState::Idle | CheckState::Ok => match app.homebrew.last_checked(Check::List) {
            None => (language::string(Label::ValueNeverChecked), Tone::Muted),
            Some(at) => {
                let clock = language::clock(at, settings.time);
                match outdated {
                    Some(count) if count > 0 => (
                        language::counted_with(
                            Label::ValueHomebrewFound,
                            count,
                            &[&language::count(count as u64), &clock],
                        ),
                        Tone::Good,
                    ),
                    Some(0) => (language::fill(Label::ValueUpToDate, &[&clock]), Tone::Plain),
                    Some(_) | None => (language::fill(Label::ValueCheckedAt, &[&clock]), Tone::Plain),
                }
            }
        },
    };
    fact(Label::FactHomebrew, value, tone)
}

/// The top screen's facts: installed, latest, downloaded, checks.
fn facts(frame: &Frame, outdated: Option<usize>) -> Vec<Fact> {
    let (app, settings) = (frame.app, &frame.settings);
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
        .or_else(|| kept.as_ref().map(|kept| kept.ready.version.clone()));
    let latest = newer.map(|version| fact(Label::ReleaseLatest, version, Tone::Good));
    let downloaded = kept
        .as_ref()
        .and_then(|kept| downloaded_value(kept, settings))
        .map(|value| fact(Label::FactDownloaded, value, Tone::Plain));
    [installed]
        .into_iter()
        .chain(latest)
        .chain(downloaded)
        .chain([checked_fact(app, settings), homebrew_fact(app, settings, outdated)])
        .collect()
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
            Row::AppCheck => Some(UPDATES[0]),
            Row::HomebrewAtStart => Some(UPDATES[1]),
            Row::Install | Row::Check => None,
        }
    }

    /// Keeps the cursor steady as Install comes or goes.
    pub(super) fn prepare(&mut self, app: &App) {
        let (has_update, total) = (app.homebrew.has_ready(), rows(app).len());
        if std::mem::replace(&mut self.had_update, has_update) == has_update {
            self.place.fit(total, MENU_WINDOW);
        } else {
            self.place.nudge(if has_update { 1 } else { -1 }, total, MENU_WINDOW);
        }
    }

    pub(super) fn input(&mut self, frame: &Frame, keys: &Keys, defaults: Formats) -> Outcome {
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
        let mut act = keys.is_pressed(Key::A);
        if let Some(i) = keys.switch {
            self.place.tap(i, rows.len(), MENU_WINDOW);
            act = true;
        } else if let Some(i) = keys.row {
            let is_again = self.place.tap(i, rows.len(), MENU_WINDOW);
            if is_again || matches!(self.current(frame.app), Row::Install | Row::Check) {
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
            Row::Check => {
                match check_row(frame.app) {
                    CheckRow::Checking | CheckRow::Downloading(..) => {}
                    CheckRow::Newer(_) if frame.app.can_update() => frame.app.download_update(),
                    _ => frame.app.check_updates(),
                }
                Outcome::Stay
            }
            Row::AppCheck => {
                let entry = UPDATES[0].entry;
                let offer = entry.offer(&frame.settings, &Settings::defaults(defaults));
                self.pick = Some(pick::open(offer.opening(), offer.values.len()));
                Outcome::Stay
            }
            Row::HomebrewAtStart => {
                let entry = UPDATES[1].entry;
                let next = Value::Switch(entry.value(&frame.settings) != Value::Switch(true));
                frame.app.update_settings(|settings| entry.set(settings, next));
                Outcome::Stay
            }
        }
    }

    fn pick_input(&mut self, frame: &Frame, keys: &Keys, mut place: Place, defaults: Formats) {
        let entry = UPDATES[0].entry;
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

    pub(super) fn controls(&self, frame: &Frame) -> Vec<Control> {
        if self.pick.is_some() {
            return pick::CONTROLS.to_vec();
        }
        let back = Control::named(&[Key::B], Label::ControlBack);
        let action = match self.current(frame.app) {
            Row::Install => frame.app.update_to_install().map(|_| Label::ControlInstall),
            Row::Check => match check_row(frame.app) {
                CheckRow::Checking | CheckRow::Downloading(..) => None,
                CheckRow::Newer(_) if frame.app.can_update() => Some(Label::ControlDownload),
                _ => Some(Label::ControlCheck),
            },
            Row::AppCheck => Some(Label::ControlChoose),
            Row::HomebrewAtStart => Some(Label::ControlChange),
        };
        action.map(|label| Control::named(&[Key::A], label)).into_iter().chain([back]).collect()
    }

    pub(super) fn top(&self, frame: &Frame, defaults: Formats, outdated: Option<usize>) -> Top {
        if let Some(page_row) = Self::setting_of(self.current(frame.app)) {
            let defaults = Settings::defaults(defaults);
            return setting_card(frame, page_row, Label::HeadUpdates, &frame.settings, &defaults);
        }
        Top::Readings(Readings { title: language::string(Label::HeadUpdates), rows: facts(frame, outdated) })
    }

    pub(super) fn bottom(&self, frame: &Frame, defaults: Formats) -> Bottom {
        let (rows, settings, defaults) = (rows(frame.app), &frame.settings, Settings::defaults(defaults));
        let is_new_3ds = frame.app.plat.is_new_3ds();
        let update = frame.app.homebrew.ready().map(|ready| (ready.version, frame.app.update_to_install().is_some()));
        let check = check_value(&check_row(frame.app), settings);
        let list = self.place.list(rows.len(), MENU_WINDOW, |i| match rows[i] {
            Row::Install => {
                let (version, is_enabled) = update.clone().unwrap_or_default();
                MenuRow {
                    name: language::string(Label::MenuInstallUpdate),
                    value: version,
                    note: String::new(),
                    tone: Tone::Good,
                    opens: Opens::Nothing,
                    is_enabled,
                }
            }
            Row::Check => MenuRow {
                name: language::string(Label::MenuCheckUpdates),
                value: check.0.clone(),
                note: String::new(),
                tone: check.1,
                opens: Opens::Nothing,
                is_enabled: true,
            },
            Row::AppCheck => menu_row(UPDATES[0], (settings, is_new_3ds, 0), (settings, settings), &defaults),
            Row::HomebrewAtStart => menu_row(UPDATES[1], (settings, is_new_3ds, 0), (settings, settings), &defaults),
        });
        let picker = self.pick.map(|place| {
            let PageRow { entry, row } = UPDATES[0];
            let offer = entry.offer(settings, &defaults);
            let samples = offer.values.iter().map(|value| entry.sample(settings, *value)).collect();
            let words = |value: &Value| entry.text(*value, Spot::List, language::locale());
            Picker { samples, ..pick::picker(language::string(row.label), &offer, place, words) }
        });
        Bottom::Menu(Menu {
            title: language::string(Label::HeadUpdates),
            note: format!("{} {}", server::NAME, server::VERSION),
            has_back: true,
            rows: list,
            shift: self.place.shift(rows.len(), MENU_WINDOW),
            actions: Vec::new(),
            header: None,
            picker,
        })
    }
}
