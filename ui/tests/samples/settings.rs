//! The Settings samples: every setting opens a value list.

use ui::model::{
    Bottom, BottomScreen, Command, Key, Menu, MenuRow, Opens, Picker, Place, SettingHelp, StatusMarks, Switch, Tab,
    Tone, TopScreen,
};
use ui::screens::{MENU_WINDOW, PICKER_WINDOW};

use ui::lang::Label;

use super::{fill, own};

mod access;
mod cards;
mod chooser;
mod lists;
mod number_format;

pub(super) use cards::{card, greyed_card, help, needing, restart_help, switch_card};
use cards::{
    editor_keys_top, folder_top, job_led_top, log_top, qr_life_pin_off_top, qr_life_top, screens_off_top,
    shot_keys_old_top, shot_keys_top, shots_top, status_marks_top, switch_top, touch_delay_comma_top, touch_delay_top,
    undo_top, web_theme_top,
};
pub(super) use lists::ROWS;
use lists::{
    CHOSEN, DATES, EDITOR_KEY_VALUES, LEVELS, LONG_PATH, PORTS, QR_LIVES, SCREENS_OFF_AFTER, SHOT_KEYS, SHOTS,
    TOUCH_DELAYS, TOUCH_DELAYS_COMMA, UNDO_SIZES, WEB_THEMES,
};

/// Whether two names are spelled alike, for the row constants.
const fn is_same(left: &str, right: &str) -> bool {
    let (left, right) = (left.as_bytes(), right.as_bytes());
    let mut at = 0;
    while at < left.len() && at < right.len() && left[at] == right[at] {
        at += 1;
    }
    at == left.len() && at == right.len()
}

/// The row named `name`; an unknown name stops the build.
const fn row(name: &str) -> usize {
    let mut at = 0;
    while !is_same(ROWS[at].0, name) {
        at += 1;
    }
    at
}

/// The groups' headings, in the list's order.
pub(super) const HEADINGS: [usize; 9] = [
    row("Display"),
    row("Access"),
    row("Server"),
    row("Require server restart"),
    row("Console"),
    row("System"),
    row("Screenshot options"),
    row("Music"),
    row("Debug"),
];
/// The Access heading, then its five rows.
const ACCESS: usize = row("Access");
const PIN: usize = row("PIN");
const QR_LIFE: usize = row("QR code access");
const SIGN_OUT_ALL: usize = row("Sign out all browsers");
const APP_PASSWORD: usize = row("App password");
const NEW_APP_PASSWORD: usize = row("New app password");
const AUTO_START: usize = row("Auto-start server");
/// The restart group's heading, then its rows to NAND access.
pub(super) const RESTART: usize = row("Require server restart");
pub(super) const WEB_PAGE: usize = row("Web page");
pub(super) const PORT: usize = row("Port");
pub(super) const BONJOUR: usize = row("Bonjour");
/// NAND access acts only while Debug options are on.
pub(super) const NAND: usize = row("NAND access");
pub(super) const DATE: usize = row("Date format");
const NUMBER_FORMAT: usize = row("Number format");
pub(super) const SCREENSHOTS: usize = row("Screenshots");
/// Only a New 3DS offers another pair.
const SCREENSHOT_KEYS: usize = row("Screenshot keys");
pub(super) const DEBUG_OPTIONS: usize = row("Debug options");
/// The NAND PIN acts only while NAND access is on.
pub(super) const NAND_PIN: usize = row("New NAND PIN");
const LID: usize = row("Lid closed");
const SCREENS_OFF: usize = row("Screens off after");
const TOUCH_DELAY: usize = row("Debounce delay");
const JOB_LED: usize = row("LED when work ends");
const EDITOR_KEYS: usize = row("Editor keys");
const THEME: usize = row("Theme");
const LANGUAGE: usize = row("Language");
const WEB_THEME: usize = row("Web theme");
const TAB_ANIMATION: usize = row("Tab animation");
const STATUS_MARKS: usize = row("CPU and RAM in status row");
const HOME_LOG: usize = row("Home log level");
const SYSTEM_LOG: usize = row("System log level");
pub(super) const UNDO: usize = row("Undo space");
const FOLDER: usize = row("Screenshots folder");
pub(super) const MUSIC_FOLDER: usize = row("Music folder");
pub(super) const MUSIC_LID_KEYS: usize = row("Closed-lid keys");
/// The rows that act at once: signing out, new secrets.
const ACTION_ROWS: [usize; 3] = [SIGN_OUT_ALL, NEW_APP_PASSWORD, NAND_PIN];
/// The switch rows and their defaults.
const SWITCHES: [(usize, bool); 11] = [
    (TAB_ANIMATION, true),
    (STATUS_MARKS, false),
    (JOB_LED, false),
    (PIN, true),
    (APP_PASSWORD, false),
    (AUTO_START, true),
    (WEB_PAGE, true),
    (BONJOUR, true),
    (NAND, false),
    (MUSIC_LID_KEYS, true),
    (DEBUG_OPTIONS, false),
];
/// The scroll that shows `row` as row `place` on screen.
pub(super) const fn top_at(row: usize, place: usize) -> i32 {
    row.saturating_sub(place) as i32 * MENU_WINDOW.pitch
}

/// The scroll that shows Access from its heading.
const ACCESS_AT: i32 = top_at(ACCESS, 0);

/// The scroll showing the restart group from its heading.
pub(super) const GROUP_AT: i32 = top_at(RESTART, 0);

/// The switch a row needs on before it acts.
fn needs(row: usize) -> Option<usize> {
    match row {
        QR_LIFE | SIGN_OUT_ALL | APP_PASSWORD => Some(PIN),
        NEW_APP_PASSWORD => Some(APP_PASSWORD),
        NAND => Some(DEBUG_OPTIONS),
        NAND_PIN => Some(NAND),
        _ => None,
    }
}

/// Whether `row` acts: its needs are on and act.
fn acts(row: usize, values: &[(&str, &str)]) -> bool {
    needs(row).is_none_or(|on| values[on].1 == "on" && acts(on, values))
}

/// A greyed row's brackets: the setting it requires.
pub(super) fn requires(name: &str) -> String {
    fill(Label::SettingRequiresNote, &[name])
}

/// Row `i` of `values`: a heading, or a setting.
fn listed(i: usize, values: &[(&str, &str)]) -> MenuRow {
    let (name, value) = values[i];
    if HEADINGS.contains(&i) {
        return MenuRow::heading(own(name), String::new());
    }
    let switch = SWITCHES.iter().find(|(at, _)| *at == i);
    let switch = switch.map(|(_, default)| Switch { is_on: value == "on", default: Some(*default) });
    let opens = match switch {
        Some(switch) => Opens::Switch(switch),
        None if i == FOLDER || i == MUSIC_FOLDER => Opens::Folder,
        None if ACTION_ROWS.contains(&i) => Opens::Nothing,
        None => Opens::List,
    };
    let waited = needs(i).filter(|_| !acts(i, values)).map(|on| values[on].0);
    let value = if switch.is_some() || waited.is_some() { String::new() } else { own(value) };
    // A row under the setting it requires names nothing.
    let note = waited.filter(|_| needs(i) != Some(i - 1)).map_or_default(requires);
    MenuRow { name: own(name), value, note, tone: Tone::Accent, opens, is_enabled: waited.is_none() }
}

/// The rows scrolled `offset` pixels, the cursor on row `cursor`.
pub(super) fn rows(cursor: usize, offset: i32, values: &[(&str, &str)]) -> Menu {
    // The scroll may move the cursor; keep the sample's.
    let mut place = Place::headed(&HEADINGS);
    place.scroll(Some(offset), values.len(), MENU_WINDOW);
    place.jump(cursor, values.len(), MENU_WINDOW);
    Menu {
        title: own("Settings"),
        note: String::new(),
        has_back: true,
        rows: place.list(values.len(), MENU_WINDOW, |i| listed(i, values)),
        shift: place.shift(values.len(), MENU_WINDOW),
        actions: Vec::new(),
        header: None,
        picker: None,
    }
}

fn screen(menu: Menu) -> BottomScreen {
    BottomScreen { tab: Tab::System, body: Bottom::Menu(menu), prompt: None, flow: None, held: None }
}

/// The page with the cursor's row at its sample values.
pub(super) fn page(cursor: usize, offset: i32) -> BottomScreen {
    screen(rows(cursor, offset, &ROWS))
}

/// `values` for Debug options, NAND access, NAND PIN; `cursor` shown.
pub(super) fn debug_rows(cursor: usize, values: [&str; 3]) -> BottomScreen {
    let mut all = ROWS;
    [DEBUG_OPTIONS, NAND, NAND_PIN].into_iter().zip(values).for_each(|(at, value)| all[at].1 = value);
    let offset = if cursor < DEBUG_OPTIONS { GROUP_AT } else { MENU_WINDOW.end(all.len()) };
    screen(rows(cursor, offset, &all))
}

/// The log rows' scroll: both rows and the three above.
const LOG_ROWS_AT: i32 = top_at(HOME_LOG, 3);

/// Debugging, Home at Key: the log screen shows verbose lines.
fn debugging(cursor: usize) -> BottomScreen {
    let mut values = ROWS;
    values[HOME_LOG].1 = "key";
    values[SYSTEM_LOG].1 = "verbose";
    values[DEBUG_OPTIONS].1 = "on";
    screen(rows(cursor, LOG_ROWS_AT, &values))
}

/// The page with console and pages in other themes.
fn themed(theme: &'static str, web: &'static str) -> BottomScreen {
    let mut values = ROWS;
    (values[THEME].1, values[WEB_THEME].1) = (theme, web);
    // Tab animation selected: both theme rows show their values.
    screen(rows(TAB_ANIMATION, 0, &values))
}

/// An old 3DS: the keys row greyed, naming why.
fn old_3ds() -> BottomScreen {
    let mut menu = rows(SCREENSHOT_KEYS, top_at(SCREENSHOT_KEYS, 4), &ROWS);
    let at = SCREENSHOT_KEYS - menu.rows.first;
    let greyed =
        MenuRow { value: String::new(), note: requires("New 3DS"), is_enabled: false, ..menu.rows.rows[at].clone() };
    menu.rows.rows[at] = greyed;
    screen(menu)
}

/// The top of the list, the PIN off.
fn pin_off(cursor: usize) -> BottomScreen {
    let mut values = ROWS;
    values[PIN].1 = "off";
    screen(rows(cursor, ACCESS_AT, &values))
}

/// The Theme list, open on the table's last theme.
fn theme_list() -> BottomScreen {
    let themes = &WEB_THEMES[1..];
    picked(themed(themes[themes.len() - 1], WEB_THEMES[0]), "Theme", themes, themes.len() - 1, 0)
}

/// The page with `row` at `value`.
fn valued(cursor: usize, offset: i32, (row, value): (usize, &str)) -> Menu {
    let mut values = ROWS;
    values[row].1 = value;
    rows(cursor, offset, &values)
}

/// The page with the cursor on `row`, which holds `value`.
fn valued_page(row: usize, value: &str) -> BottomScreen {
    screen(valued(row, top_at(row, 4), (row, value)))
}

/// The page with `row` changed to `value`: Undo changes shows.
fn edited(cursor: usize, offset: i32, changed: (usize, &str)) -> BottomScreen {
    screen(Menu { header: Some(Command::new(Key::X, own("Undo changes"))), ..valued(cursor, offset, changed) })
}

/// The page with a row's values open on `at`.
pub(super) fn picked(page: BottomScreen, title: &str, options: &[&str], at: usize, default: usize) -> BottomScreen {
    let Bottom::Menu(menu) = page.body else { panic!("a menu") };
    let place = Place::at(at, options.len(), PICKER_WINDOW);
    let picker = Picker {
        title: own(title),
        options: options.iter().map(|option| own(option)).collect(),
        selected: Some(at),
        default: Some(default),
        cursor: place.cursor(),
        offset: place.offset(),
        samples: Vec::new(),
    };
    screen(Menu { picker: Some(picker), ..menu })
}

/// The date list, the pad one row past the value.
pub(super) fn date_list() -> BottomScreen {
    let BottomScreen { body: Bottom::Menu(menu), .. } =
        picked(page(DATE, top_at(DATE, 5)), "Date format", &DATES, 3, 0)
    else {
        panic!("a menu")
    };
    let picker = menu.picker.map(|picker| Picker { cursor: 4, ..picker });
    screen(Menu { picker, ..menu })
}

/// Every top screen of the Settings samples, by file name.
pub fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![
        ("settings-undo", undo_top(UNDO_SIZES[2])),
        ("settings-undo-list", super::picking(undo_top(UNDO_SIZES[2]))),
        ("settings-screenshot-keys", shot_keys_top(SHOT_KEYS[0])),
        ("settings-screenshot-keys-list", super::picking(shot_keys_top(SHOT_KEYS[0]))),
        ("settings-screenshot-keys-old", shot_keys_old_top()),
        ("settings-screenshot-keys-shoulders", shots_top(SHOTS[0])),
        ("settings-screenshots-list", super::picking(shots_top(SHOTS[0]))),
        ("settings-screenshots-apart", shots_top(SHOTS[1])),
        ("settings-folder", folder_top("/3ds/kgb/screenshots")),
        ("settings-folder-chosen", folder_top(CHOSEN)),
        ("settings-folder-long", folder_top(LONG_PATH)),
        ("settings-switch", switch_top("on")),
        ("settings-edited", switch_top("off")),
        ("settings-port-list", super::picking(card(restart_help("Port", "80")))),
        ("settings-restart", card(restart_help("Port", "80"))),
        ("settings-restart-nand", greyed_card(needing(restart_help("NAND access", "off"), DEBUG_OPTIONS))),
        ("settings-top", card(SettingHelp { default: Some(own("Dark")), ..help("Display", "Theme", "Dark") })),
        (
            "settings-language",
            card(SettingHelp { default: Some(own("English")), ..help("Display", "Language", "English") }),
        ),
        ("settings-tab-animation", switch_card(help("Display", "Tab animation", "on"))),
        ("settings-tab-animation-off", switch_card(help("Display", "Tab animation", "off"))),
        ("settings-status-marks-off", status_marks_top("off", None)),
        ("settings-status-marks-on", status_marks_top("on", Some(StatusMarks::from_percents(Some(42), Some(63))))),
        ("settings-access", switch_card(help("Access", "PIN", "on"))),
        ("settings-auto-start", switch_card(help("Server", "Auto-start server", "on"))),
        ("settings-qr-life", qr_life_top(QR_LIVES[2])),
        ("settings-qr-life-list", super::picking(qr_life_top(QR_LIVES[2]))),
        ("settings-qr-life-one", qr_life_top(QR_LIVES[0])),
        ("settings-qr-life-ten", qr_life_top(QR_LIVES[4])),
        ("settings-qr-life-pin-off", qr_life_pin_off_top(PIN)),
        ("settings-first-in-group", card(help("Console", "Lid closed", "Keep serving"))),
        ("settings-screens-off", screens_off_top(SCREENS_OFF_AFTER[2])),
        ("settings-screens-off-list", super::picking(screens_off_top(SCREENS_OFF_AFTER[2]))),
        ("settings-screens-off-never", screens_off_top(SCREENS_OFF_AFTER[0])),
        ("settings-screens-off-one", screens_off_top(SCREENS_OFF_AFTER[1])),
        ("settings-screens-off-fifteen", screens_off_top(SCREENS_OFF_AFTER[3])),
        ("settings-touch-delay", touch_delay_top(TOUCH_DELAYS[2])),
        ("settings-touch-delay-list", super::picking(touch_delay_top(TOUCH_DELAYS[2]))),
        ("settings-touch-delay-off", touch_delay_top(TOUCH_DELAYS[0])),
        ("settings-touch-delay-comma", touch_delay_comma_top()),
        ("settings", editor_keys_top(EDITOR_KEY_VALUES[0])),
        ("settings-editor-keys-list", super::picking(editor_keys_top(EDITOR_KEY_VALUES[0]))),
        ("settings-editor-keys-vim", editor_keys_top(EDITOR_KEY_VALUES[1])),
        ("settings-job-led", job_led_top("off")),
        ("settings-job-led-on", job_led_top("on")),
        ("settings-web-theme", web_theme_top(WEB_THEMES[0])),
        ("settings-web-theme-list", super::picking(web_theme_top(WEB_THEMES[0]))),
        ("settings-web-theme-light", web_theme_top(WEB_THEMES[2])),
        ("settings-home-log", log_top("Home log level", LEVELS[1])),
        ("settings-home-log-list", super::picking(log_top("Home log level", LEVELS[1]))),
        ("settings-home-log-key", log_top("Home log level", LEVELS[0])),
        ("settings-system-log", log_top("System log level", LEVELS[2])),
        ("settings-system-log-list", super::picking(log_top("System log level", LEVELS[2]))),
    ]
    .into_iter()
    .chain(access::tops())
    .chain(chooser::tops())
    .chain(number_format::tops())
    .collect()
}

/// Every touch screen of the Settings samples, by file name.
pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    vec![
        // System group without the two update rows.
        ("settings-undo", page(UNDO, top_at(UNDO, 2))),
        ("settings-undo-list", picked(page(UNDO, top_at(UNDO, 2)), "Undo space", &UNDO_SIZES, 2, 2)),
        ("settings-screenshot-keys", page(SCREENSHOT_KEYS, top_at(SCREENSHOT_KEYS, 4))),
        (
            "settings-screenshot-keys-list",
            picked(page(SCREENSHOT_KEYS, top_at(SCREENSHOT_KEYS, 4)), "Screenshot keys", &SHOT_KEYS, 0, 0),
        ),
        ("settings-screenshot-keys-old", old_3ds()),
        // ZL + ZR chosen, then the next row.
        (
            "settings-screenshot-keys-shoulders",
            edited(SCREENSHOTS, top_at(SCREENSHOT_KEYS, 4), (SCREENSHOT_KEYS, SHOT_KEYS[1])),
        ),
        ("settings-screenshots-list", picked(page(SCREENSHOTS, top_at(SCREENSHOTS, 5)), "Screenshots", &SHOTS, 0, 0)),
        (
            "settings-screenshots-apart",
            // Folder selected: the row shows its value, not a pill.
            screen(valued(FOLDER, top_at(SCREENSHOTS, 4), (SCREENSHOTS, "separate files"))),
        ),
        ("settings-folder", page(FOLDER, top_at(FOLDER, 4))),
        // Back from the chooser: the new folder waits.
        ("settings-folder-chosen", edited(FOLDER, top_at(FOLDER, 4), (FOLDER, CHOSEN))),
        ("settings-folder-long", edited(FOLDER, top_at(FOLDER, 4), (FOLDER, LONG_PATH))),
        ("settings-switch", page(WEB_PAGE, top_at(WEB_PAGE, 3))),
        ("settings-edited", edited(WEB_PAGE, top_at(WEB_PAGE, 3), (WEB_PAGE, "off"))),
        // Half a row up: part rows at both edges.
        ("settings-scrolled", page(LID, top_at(LID, 3) + MENU_WINDOW.pitch / 2)),
        ("settings-port-list", picked(page(PORT, top_at(PORT, 3)), "Port", &PORTS, 0, 0)),
        ("settings-restart", page(PORT, GROUP_AT)),
        ("settings-restart-nand", page(NAND, GROUP_AT)),
        // As Settings opens: Display first, on Theme.
        ("settings-top", page(THEME, 0)),
        ("settings-language", page(LANGUAGE, 0)),
        ("settings-tab-animation", page(TAB_ANIMATION, 0)),
        // Turned off: Undo changes shows until applied.
        ("settings-tab-animation-off", edited(TAB_ANIMATION, 0, (TAB_ANIMATION, "off"))),
        ("settings-status-marks-off", page(STATUS_MARKS, 0)),
        // Turned on: Undo changes shows while previewing marks.
        ("settings-status-marks-on", edited(STATUS_MARKS, 0, (STATUS_MARKS, "on"))),
        ("settings-access", page(PIN, ACCESS_AT)),
        ("settings-auto-start", page(AUTO_START, ACCESS_AT)),
        ("settings-qr-life-pin-off", pin_off(QR_LIFE)),
        ("settings-qr-life", page(QR_LIFE, ACCESS_AT)),
        ("settings-qr-life-list", picked(page(QR_LIFE, ACCESS_AT), "QR code access", &QR_LIVES, 2, 2)),
        // Ten minutes chosen: Undo changes shows until applied.
        ("settings-qr-life-ten", edited(QR_LIFE, ACCESS_AT, (QR_LIFE, "10 min"))),
        // Lid closed on top: its heading pulls the list.
        ("settings-first-in-group", page(LID, top_at(LID, 0))),
        ("settings-screens-off", page(SCREENS_OFF, top_at(SCREENS_OFF, 4))),
        (
            "settings-screens-off-list",
            picked(page(SCREENS_OFF, top_at(SCREENS_OFF, 4)), "Screens off after", &SCREENS_OFF_AFTER, 2, 2),
        ),
        ("settings-touch-delay", page(TOUCH_DELAY, top_at(TOUCH_DELAY, 4))),
        (
            "settings-touch-delay-list",
            picked(page(TOUCH_DELAY, top_at(TOUCH_DELAY, 4)), "Debounce delay", &TOUCH_DELAYS, 2, 2),
        ),
        // Off chosen, then the next row.
        ("settings-touch-delay-off", edited(DATE, top_at(TOUCH_DELAY, 4), (TOUCH_DELAY, "off"))),
        ("settings-touch-delay-comma", valued_page(TOUCH_DELAY, TOUCH_DELAYS_COMMA[2])),
        (
            "settings-touch-delay-comma-list",
            picked(valued_page(TOUCH_DELAY, TOUCH_DELAYS_COMMA[2]), "Debounce delay", &TOUCH_DELAYS_COMMA, 2, 2),
        ),
        // The Console heading first; the cursor on the last row.
        ("settings", page(EDITOR_KEYS, top_at(EDITOR_KEYS, 5))),
        (
            "settings-editor-keys-list",
            picked(page(EDITOR_KEYS, top_at(EDITOR_KEYS, 5)), "Editor keys", &EDITOR_KEY_VALUES, 0, 0),
        ),
        // Vim chosen, then the next row.
        ("settings-editor-keys-vim", edited(DATE, top_at(EDITOR_KEYS, 4), (EDITOR_KEYS, EDITOR_KEY_VALUES[1]))),
        ("settings-job-led", page(JOB_LED, top_at(JOB_LED, 3))),
        // Switched on: Undo changes shows until applied.
        ("settings-job-led-on", edited(JOB_LED, top_at(JOB_LED, 3), (JOB_LED, "on"))),
        ("settings-web-theme", page(WEB_THEME, 0)),
        ("settings-web-theme-list", picked(page(WEB_THEME, 0), "Web theme", &WEB_THEMES, 0, 0)),
        ("settings-theme-gruvbox", themed(WEB_THEMES[3], WEB_THEMES[4])),
        ("settings-theme-winamp", themed(WEB_THEMES[5], WEB_THEMES[0])),
        ("settings-theme-contrast", themed(WEB_THEMES[6], WEB_THEMES[7])),
        ("settings-theme-list", theme_list()),
        ("settings-web-theme-light", edited(WEB_THEME, 0, (WEB_THEME, WEB_THEMES[2]))),
        // The console stays dark while the pages turn light.
        ("settings-web-theme-apart", edited(THEME, 0, (WEB_THEME, WEB_THEMES[2]))),
        ("settings-home-log", page(HOME_LOG, LOG_ROWS_AT)),
        ("settings-home-log-list", picked(page(HOME_LOG, LOG_ROWS_AT), "Home log level", &LEVELS, 1, 1)),
        ("settings-home-log-key", debugging(HOME_LOG)),
        ("settings-system-log", debugging(SYSTEM_LOG)),
        ("settings-system-log-list", picked(debugging(SYSTEM_LOG), "System log level", &LEVELS, 2, 1)),
    ]
    .into_iter()
    .chain(access::bottoms())
    .chain(chooser::bottoms())
    .chain(number_format::bottoms())
    .collect()
}
