//! The cards above Settings' value lists.

use server::config::registry::{LIST, ListRow, UPDATES};
use ui::lang::{Label, Language};
use ui::model::{Key, SettingHelp, StatusMarks, Top, TopScreen};

use super::super::{own, text, top};
use super::{LEVELS, QR_LIVES, ROWS, SCREENS_OFF_AFTER, SHOT_KEYS, SHOTS, TOUCH_DELAYS, UNDO_SIZES, WEB_THEMES};

/// The note the app gives the setting named `name`.
pub(in super::super) fn noted(name: &str) -> Option<String> {
    let rows = LIST.iter().copied().filter_map(ListRow::setting).chain(UPDATES);
    let row = rows.map(|page_row| page_row.row).find(|row| Language::DEFAULT.text(row.label) == name)?;
    let sentences: Vec<String> = row.notes.iter().map(|label| text(*label)).collect();
    (!sentences.is_empty()).then(|| sentences.join(" "))
}

pub(super) fn undo_top(preview: &str) -> TopScreen {
    card(SettingHelp { default: Some(own(UNDO_SIZES[2])), ..help("System", "Undo space", preview) })
}

pub(super) fn shots_top(preview: &str) -> TopScreen {
    card(SettingHelp { default: Some(own(SHOTS[0])), ..help("Screenshot options", "Screenshots", preview) })
}

/// The screenshot keys' card, `preview` chosen.
pub(super) fn shot_keys_top(preview: &str) -> TopScreen {
    card(SettingHelp { default: Some(own(SHOT_KEYS[0])), ..help("Screenshot options", "Screenshot keys", preview) })
}

/// An old 3DS: the keys wait for a New 3DS.
pub(super) fn shot_keys_old_top() -> TopScreen {
    let help = help("Screenshot options", "Screenshot keys", SHOT_KEYS[0]);
    greyed_card(SettingHelp { needs: Some(own("New 3DS")), ..help })
}

/// The folder's card, `path` chosen.
pub(super) fn folder_top(path: &str) -> TopScreen {
    let help = SettingHelp {
        is_path: true,
        default: Some(own("/3ds/kgb/screenshots")),
        ..help("Screenshot options", "Screenshots folder", path)
    };
    top(Top::Setting(help), &[(&[Key::A], "Change"), (&[Key::B], "Back")])
}

/// The number format's card: a sample number.
pub(super) fn number_format_top(preview: &str) -> TopScreen {
    card(SettingHelp { default: Some(own("By language")), ..help("Console", "Number format", preview) })
}

/// The QR code access card, `preview` chosen.
fn qr_life_help(preview: &str) -> SettingHelp {
    SettingHelp { default: Some(own(QR_LIVES[2])), ..help("Access", "QR code access", preview) }
}

pub(super) fn qr_life_top(preview: &str) -> TopScreen {
    card(qr_life_help(preview))
}

/// The greyed row's card, the PIN off.
pub(super) fn qr_life_pin_off_top(needs: usize) -> TopScreen {
    greyed_card(needing(SettingHelp { default: None, ..qr_life_help(QR_LIVES[2]) }, needs))
}

pub(super) fn screens_off_top(preview: &str) -> TopScreen {
    card(SettingHelp { default: Some(own(SCREENS_OFF_AFTER[2])), ..help("Console", "Screens off after", preview) })
}

/// The touch delay's card, `preview` chosen.
pub(super) fn touch_delay_top(preview: &str) -> TopScreen {
    card(SettingHelp { default: Some(own(TOUCH_DELAYS[2])), ..help("Console", "Debounce delay", preview) })
}

/// The editor keys' card, `preview` chosen.
pub(super) fn editor_keys_top(preview: &str) -> TopScreen {
    card(SettingHelp { default: Some(own("Standard")), ..help("Console", "Editor keys", preview) })
}

/// The touch delay's card with a decimal comma.
pub(super) fn touch_delay_comma_top() -> TopScreen {
    let delay = "0,15 s";
    card(SettingHelp { default: Some(own(delay)), ..help("Console", "Debounce delay", delay) })
}

/// The LED switch's card: its note says what shows.
pub(super) fn job_led_top(preview: &str) -> TopScreen {
    switch_card(help("Console", "LED when work ends", preview))
}

/// The status-marks card, optionally showing live marks in the bar.
pub(super) fn status_marks_top(preview: &str, marks: Option<StatusMarks>) -> TopScreen {
    let mut screen = switch_card(help("Display", "CPU and RAM in status row", preview));
    screen.status.marks = marks;
    screen
}

pub(super) fn web_theme_top(preview: &str) -> TopScreen {
    card(SettingHelp { default: Some(own(WEB_THEMES[0])), ..help("Display", "Web theme", preview) })
}

pub(super) fn log_top(name: &str, preview: &str) -> TopScreen {
    card(SettingHelp { default: Some(own(LEVELS[1])), ..help("System", name, preview) })
}

pub(super) fn switch_top(preview: &str) -> TopScreen {
    switch_card(restart_help("Web page", preview))
}

/// The top card with the line the Settings page names.
pub(in super::super) fn card(body: SettingHelp) -> TopScreen {
    top(Top::Setting(body), &[(&[Key::A], "Choose"), (&[Key::B], "Back")])
}

/// The top card of a switch, which A flips.
pub(in super::super) fn switch_card(body: SettingHelp) -> TopScreen {
    top(Top::Setting(body), &[(&[Key::A], "Change"), (&[Key::B], "Back")])
}

/// A greyed row's card: it takes no change.
pub(in super::super) fn greyed_card(body: SettingHelp) -> TopScreen {
    top(Top::Setting(body), &[(&[Key::B], "Back")])
}

/// A card without default or last run, with its note.
pub(in super::super) fn help(group: &str, name: &str, preview: &str) -> SettingHelp {
    SettingHelp {
        group: own(group),
        name: own(name),
        preview: own(preview),
        is_path: false,
        default: None,
        needs: None,
        last: None,
        note: noted(name),
    }
}

/// A restart group row's card, which names the group.
pub(in super::super) fn restart_help(name: &str, preview: &str) -> SettingHelp {
    help(&text(Label::SettingGroupRestart), name, preview)
}

/// A greyed row's card, naming the setting it needs.
pub(in super::super) fn needing(help: SettingHelp, setting: usize) -> SettingHelp {
    SettingHelp { needs: Some(own(ROWS[setting].0)), ..help }
}
