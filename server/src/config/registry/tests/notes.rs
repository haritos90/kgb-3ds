//! The notes on the settings' cards.

use super::*;

/// A setting's notes, joined, in the default language.
fn note(key: &str) -> String {
    let page_row = PAGE.iter().find(|page_row| page_row.entry.key == key).unwrap_or_else(|| panic!("no {key}"));
    let sentences: Vec<&str> = page_row.row.notes.iter().map(|label| Language::DEFAULT.text(*label)).collect();
    sentences.join(" ")
}

#[test]
fn every_setting_but_five_carries_a_note() {
    let bare: Vec<&str> = PAGE
        .iter()
        .chain(&UPDATES)
        .filter(|page_row| page_row.row.notes.is_empty())
        .map(|page_row| page_row.entry.key)
        .collect();
    assert_eq!(bare, ["date", "time", "home_log", "system_log", "screenshot_folder"]);
}

#[test]
fn the_app_password_rows_share_one_note_and_undo_space_reads_as_the_first_start_does() {
    let notes = |key: &str| PAGE.iter().find(|page_row| page_row.entry.key == key).map(|page_row| page_row.row.notes);
    assert_eq!(notes("pin"), Some(&[Label::SettingPinNote][..]));
    assert_eq!(notes("apps"), Some(&[Label::SettingAppPasswordNote][..]));
    assert_eq!(notes("app_password"), notes("apps"));
    let first_start = [Label::SetupUndoWhat, Label::SetupUndoScope, Label::SetupUndoFull, Label::SetupUndoLarge];
    assert_eq!(notes("undo_space"), Some(&first_start[..]));
    let text = note("undo_space");
    assert!(
        text.starts_with("Deleted and replaced files are kept there") && text.ends_with("are not cached."),
        "{text}"
    );
}

#[test]
fn the_notes_say_what_each_setting_asked_for() {
    let said = [
        ("theme", "This is the theme of the application UI you see on the console."),
        (
            "web_theme",
            "This is the theme of the application UI you see on the served web page (usually from mobile or a desktop).",
        ),
        ("tab_animation", "Animated smooth switch between different tabs."),
        (
            "status_marks",
            "Shows estimated processor use and total RAM use in the top status row, in place of the date. Processor use is the busiest core the app can measure; the system core is not included.",
        ),
        (
            "pin",
            "When PIN is on, the served web page asks for the PIN shown on the Server tab. It changes every 30 seconds; a browser that signed in stays signed in. Without a PIN anyone who is connected to the same Wi-Fi network can control your console.",
        ),
        (
            "autostart",
            "Start serving the web page when the app is started. The server can be turned on and off on the Server tab.",
        ),
        ("web", "Serves the web page for browsers. When off, the server still shares files as a network drive."),
        (
            "port",
            "Specifies the port to access the served web page. Value 80 allows entering only the IP address or domain without specifying a port (80 is the default port for HTTP).",
        ),
        (
            "mdns",
            "Allows access to the served web page by a .local domain name. When disabled, the served web page can only be accessed with the IP address of the console.",
        ),
        (
            "nand",
            "The NAND PIN, new every 30 seconds, opens the internal NAND storage to the web page, read-only. Changes in Files are unlocked for 30 minutes by keys shown on the console.",
        ),
        ("lid", "Allows the app to continue serving the web page even when the lid is closed."),
        (
            "screens_off",
            "The app will automatically turn off both screens after the specified time. Helps to save battery charge.",
        ),
        (
            "job_led",
            "Blinks green when all background activity items ended successfully, amber if at least one failed, and blue while an install waits for an answer. A press or touch puts it out.",
        ),
        (
            "editor_keys",
            "Standard types with the keys on the touch screen. Vim adds modes and commands and is experimental. A change applies the next time a file opens in the editor.",
        ),
    ];
    for (key, text) in said {
        assert_eq!(note(key), text, "{key}");
    }
}

#[test]
fn a_note_names_a_tab_by_its_row() {
    let text = |label: Label| Language::DEFAULT.text(label);
    assert!(text(Label::SettingAutoStartNote).ends_with(&format!("on the {} tab.", text(Label::TabHome))));
    assert!(text(Label::SettingListAtStartNote).ends_with(&format!("on the {} tab.", text(Label::TabTitles))));
}

#[test]
fn the_nand_note_says_how_long_the_keys_unlock() {
    let minutes = crate::period::NAND_UNLOCK.as_secs() / 60;
    assert!(note("nand").contains(&format!("for {minutes} minutes by keys")));
}

#[test]
fn status_marks_sit_after_tab_animation_in_display() {
    let display: Vec<&str> =
        PAGE.iter().filter(|row| row.row.group == Group::Display).map(|row| row.entry.key).collect();
    assert_eq!(display, ["theme", "web_theme", "language", "tab_animation", "status_marks"]);
}

#[test]
fn status_marks_need_no_debug_or_restart() {
    let found = entry("status_marks");
    let plain = Settings::default();
    assert!(found.is_available(&plain) && found.suits(false) && found.suits(true));
    assert!(!restarts(found) && !found.is_reported);
    let page_row = PAGE.iter().find(|row| row.entry.key == "status_marks").unwrap();
    assert!(!page_row.row.names_default);
}

#[test]
fn status_marks_note_names_the_date_tradeoff_and_cpu_limit() {
    let text = note("status_marks");
    assert_eq!(
        text,
        "Shows estimated processor use and total RAM use in the top status row, in place of the date. Processor use is the busiest core the app can measure; the system core is not included."
    );
}
