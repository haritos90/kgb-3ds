//! The updates settings, spelled on their rows and cards.

use lang::Label;

use super::super::field::{Choice, OFF, Spelled, Switch, Texts};
use super::super::updates::FormerCheck;
use super::super::{AppUpdates, Check, Settings};
use super::{ENTRIES, Entry, Group, PageRow, Row, Saved};

/// Whether two keys are equal at compile time.
const fn is_same(left: &str, right: &str) -> bool {
    let (left, right) = (left.as_bytes(), right.as_bytes());
    let mut at = 0;
    while at < left.len() && at < right.len() && left[at] == right[at] {
        at += 1;
    }
    at == left.len() && at == right.len()
}

/// The entry in `ENTRIES` with key `key`.
const fn entry(key: &str) -> &'static Entry {
    let mut at = 0;
    while !is_same(ENTRIES[at].key, key) {
        at += 1;
    }
    &ENTRIES[at]
}

/// A former single check's value, given to both.
fn both_checks(settings: &mut Settings, check: FormerCheck) {
    (settings.app_check, settings.has_list_check) = (AppUpdates::of_check(check), check.is_on());
}

/// The homebrew check as a former key held it.
fn former_list_check(settings: &Settings) -> FormerCheck {
    if settings.has_list_check { FormerCheck::Start } else { FormerCheck::Off }
}

/// The app's updates on their row, list, card and question.
fn spelled_updates(updates: AppUpdates) -> Spelled {
    match updates {
        AppUpdates::Off => {
            Spelled { list: Label::SettingListNoUpdates, long: Some(Label::SettingListNoUpdates), ..OFF }
        }
        AppUpdates::Download => Spelled {
            row: Label::ValueDownload,
            list: Label::SettingListDownloads,
            card: Label::SettingPreviewDownload,
            long: Some(Label::SettingLongDownloads),
        },
        AppUpdates::Install => Spelled {
            row: Label::ValueInstall,
            list: Label::SettingListInstalls,
            card: Label::SettingPreviewInstall,
            long: Some(Label::SettingLongInstalls),
        },
    }
}

pub(super) const HOMEBREW_CHECK: Entry = Entry::new(
    "homebrew_check",
    &Choice::new(former_list_check, both_checks).allowing(|check| check != FormerCheck::Start),
)
.saved(Saved::Never);

pub(super) const UPDATE_CHECK: Entry =
    Entry::new("update_check", &Choice::new(former_list_check, both_checks)).saved(Saved::Never);

pub(super) const HOMEBREW_LIST_CHECK: Entry = Entry::new(
    "homebrew_list_check",
    &Choice::new(former_list_check, |settings, check| settings.has_list_check = check.is_on()),
)
.saved(Saved::Never);

pub(super) const APP_CHECK: Entry = Entry::new(
    "app_check",
    &Choice::new(|settings| settings.app_check, |settings, updates| settings.app_check = updates)
        .texts(Texts::Labels(spelled_updates)),
);

pub(super) const HOMEBREW_AT_START: Entry = Entry::new(
    "homebrew_at_start",
    &Switch { get: |settings| settings.has_list_check, set: |settings, on| settings.has_list_check = on },
);

pub(super) const GAMES_AT_START: Entry = Entry::new(
    "games_at_start",
    &Switch { get: |settings| settings.has_games_check, set: |settings, on| settings.has_games_check = on },
);

/// The update settings, drawn on the Updates page.
pub static UPDATES: [PageRow; 3] = [
    PageRow {
        entry: entry("app_check"),
        row: Row::new(Group::System, Label::SettingAppCheck)
            .naming_default()
            .naming_last_run(Check::App)
            .noting(&[Label::SettingAppCheckNote]),
    },
    PageRow {
        entry: entry("homebrew_at_start"),
        row: Row::new(Group::System, Label::SettingListAtStart)
            .naming_last_run(Check::List)
            .noting(&[Label::SettingListAtStartNote]),
    },
    PageRow {
        entry: entry("games_at_start"),
        row: Row::new(Group::System, Label::SettingGamesAtStart)
            .naming_last_run(Check::Games)
            .noting(&[Label::SettingGamesAtStartNote]),
    },
];
