use std::time::Duration;

use lang::{Language, NumberFormat};

use super::*;
use crate::config::restart::needs_restart;
use crate::config::{AppPassword, AppUpdates, Check, Folder, LinkLife, Pin};
use crate::message::level::Level;
use crate::state::State;
use crate::time::{DateFormat, Formats, TimeFormat, format_date};

mod levels;
mod needs;
mod notes;
mod samples;
mod updates;

/// The Settings rows as the UI samples draw them.
const BOARD_ROWS: [(&str, &str); 33] = [
    ("Theme", "Dark"),
    ("Web theme", "Follow browser"),
    ("Language", "English"),
    ("Tab animation", "on"),
    ("CPU and RAM in status row", "off"),
    ("PIN", "on"),
    ("QR code access", "3 min"),
    ("Sign out all browsers", ""),
    ("App password", "off"),
    ("New app password", ""),
    ("Auto-start server", "on"),
    ("Web page", "on"),
    ("Port", "80"),
    ("Bonjour", "on"),
    ("NAND access", "off"),
    ("Lid closed", "keep serving"),
    ("Screens off after", "5 min"),
    ("Debounce delay", "0.15 s"),
    ("LED when work ends", "off"),
    ("Editor keys", "Standard"),
    ("Date format", "DD MMM YYYY"),
    ("Time format", "HH:MM"),
    ("Number format", "By language"),
    ("Undo space", "128 MB"),
    ("Server log level", "normal"),
    ("System log level", "normal"),
    ("Screenshot keys", "X + Y"),
    ("Screenshots", "in one file"),
    ("Screenshots folder", "/3ds/kgb/screenshots"),
    ("Music folder", "/music"),
    ("Closed-lid keys", "on"),
    ("Debug options", "off"),
    ("New NAND PIN", ""),
];
const LETTERS: &str = "kmtprvxehwqabzcn";
/// 25 Nov 2026, 14:02 UTC.
const NOW: u64 = 1_795_615_320;

fn card() -> Spot {
    Spot::Card { now: NOW }
}

/// The settings the UI samples show.
fn board() -> Settings {
    Settings { date: DateFormat::DayMonthNameYear, ..Settings::default() }
}

fn entry(key: &str) -> &'static Entry {
    ENTRIES.iter().find(|entry| entry.key == key).unwrap_or_else(|| panic!("no {key}"))
}

/// How `key`'s value in `settings` reads at `spot`.
fn text(key: &str, settings: &Settings, spot: Spot) -> String {
    let entry = entry(key);
    entry.text(entry.value(settings), spot, settings.locale())
}

/// `key`'s list texts with its selected and default places.
fn list(key: &str, settings: &Settings) -> (Vec<String>, Option<usize>, Option<usize>) {
    let entry = entry(key);
    let offer = entry.offer(settings, &Settings::default());
    let texts = offer.values.iter().map(|value| entry.text(*value, Spot::List, settings.locale())).collect();
    (texts, offer.selected, offer.default)
}

#[test]
fn the_page_shows_the_boards_rows_in_order() {
    let rows: Vec<(String, String)> = PAGE
        .iter()
        .map(|page_row| {
            (Language::DEFAULT.text(page_row.row.label).into(), text(page_row.entry.key, &board(), Spot::Row))
        })
        .collect();
    let board_rows: Vec<(String, String)> =
        BOARD_ROWS.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect();
    assert_eq!(rows, board_rows);
    let groups: Vec<&str> = PAGE.iter().map(|page_row| Language::DEFAULT.text(page_row.row.group.label())).collect();
    assert_eq!(groups[..5], ["Display"; 5]);
    assert_eq!(groups[5..11], ["Access", "Access", "Access", "Access", "Access", "Server"]);
    assert_eq!(groups[11..15], ["Require server restart"; 4]);
    assert_eq!(
        groups[15..],
        [
            "Console",
            "Console",
            "Console",
            "Console",
            "Console",
            "Console",
            "Console",
            "Console",
            "System",
            "System",
            "System",
            "Screenshot options",
            "Screenshot options",
            "Screenshot options",
            "Music",
            "Music",
            "Debug",
            "Debug"
        ]
    );
    // Signing out and the secrets' rows act instead of listing.
    let is_action = |i: &usize| matches!(PAGE[*i].entry.kind(), Kind::SignOut | Kind::Pin | Kind::Password);
    let actions: Vec<usize> = (0..PAGE.len()).filter(is_action).collect();
    assert_eq!(actions, [7, 9, 32]);
    let typed: Vec<&str> =
        PAGE.iter().filter(|row| row.entry.kind() == Kind::Folder).map(|row| row.entry.key).collect();
    assert_eq!(typed, ["screenshot_folder", "music_folder"]);
}

/// Whether changing `entry` alone makes a running server restart.
fn restarts(entry: &Entry) -> bool {
    // NAND access may change; nothing else changes with it.
    let base = Settings { is_debug: true, ..board() };
    let (pin, folder) = (Value::Pin(Pin::parse("123456")), Folder::parse("/pictures").map(Value::Folder));
    let values = entry.offer(&base, &Settings::default()).values.into_iter().chain([pin]).chain(folder);
    values.into_iter().any(|value| {
        let mut after = base;
        entry.set(&mut after, value);
        needs_restart(&base, &after)
    })
}

#[test]
fn the_restart_group_holds_what_restarts_the_server_and_nothing_else() {
    let in_group = |entry: &Entry| entry.row.is_some_and(|row| row.group == Group::Restart);
    let misplaced: Vec<&str> =
        ENTRIES.iter().filter(|entry| in_group(entry) != restarts(entry)).map(|entry| entry.key).collect();
    assert!(misplaced.is_empty(), "in the wrong group for what restarts: {misplaced:?}");
    let group: Vec<&str> =
        PAGE.iter().filter(|page_row| in_group(page_row.entry)).map(|page_row| page_row.entry.key).collect();
    assert_eq!(group, ["web", "port", "mdns", "nand"]);
    // The debug options only lead to NAND access.
    assert!(!restarts(entry("debug")) && !restarts(entry("nand_pin")));
}

#[test]
fn the_list_heads_each_group_with_its_name() {
    let named = |line: &ListRow| match line {
        ListRow::Heading(group) => format!("[{}]", Language::DEFAULT.text(group.label())),
        ListRow::Setting(page_row) => Language::DEFAULT.text(page_row.row.label).to_string(),
    };
    let lines: Vec<String> = LIST.iter().map(named).collect();
    assert_eq!(lines.len(), PAGE.len() + Group::COUNT);
    assert_eq!(
        lines[..7],
        ["[Display]", "Theme", "Web theme", "Language", "Tab animation", "CPU and RAM in status row", "[Access]"]
    );
    let access = ["PIN", "QR code access", "Sign out all browsers", "App password", "New app password", "[Server]"];
    assert_eq!(lines[7..13], access);
    assert_eq!(lines[13..15], ["Auto-start server", "[Require server restart]"]);
    let console =
        ["[Console]", "Lid closed", "Screens off after", "Debounce delay", "LED when work ends", "Editor keys"];
    assert_eq!(lines[19..25], console);
    assert_eq!(lines[25..28], ["Date format", "Time format", "Number format"]);
    assert_eq!(lines[28..32], ["[System]", "Undo space", "Server log level", "System log level"]);
    assert_eq!(lines[32..36], ["[Screenshot options]", "Screenshot keys", "Screenshots", "Screenshots folder"]);
    assert_eq!(lines[36..39], ["[Music]", "Music folder", "Closed-lid keys"]);
    assert_eq!(lines[39..], ["[Debug]", "Debug options", "New NAND PIN"]);
    assert_eq!(HEADINGS, [0, 6, 12, 14, 19, 28, 32, 36, 39]);
    // The settings keep the page's order.
    let keys = |rows: &mut dyn Iterator<Item = PageRow>| rows.map(|row| row.entry.key).collect::<Vec<_>>();
    assert_eq!(keys(&mut LIST.iter().filter_map(|line| line.setting())), keys(&mut PAGE.iter().copied()));
    // A heading stands for the setting under it.
    let at = |row: usize| setting_at(row).entry.key;
    assert_eq!(
        [at(0), at(1), at(6), at(8), at(12), at(14), at(36), at(38), at(39), at(41), at(99)],
        [
            "theme",
            "theme",
            "pin",
            "link_life",
            "autostart",
            "web",
            "music_folder",
            "music_lid_keys",
            "debug",
            "nand_pin",
            "nand_pin"
        ]
    );
}

#[test]
fn keys_are_unique_and_hidden_settings_have_no_row() {
    let mut keys: Vec<&str> = ENTRIES.iter().map(|entry| entry.key).collect();
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(keys.len(), ENTRIES.len());
    let hidden: Vec<&str> = ENTRIES.iter().filter(|entry| entry.row.is_none()).map(|entry| entry.key).collect();
    let expected = ["decimal", "thousands", "files_sort", "files_order", "files_sizes", "files_dates", "files_hidden"];
    assert_eq!(hidden[..7], expected);
    let titles = ["titles_sort", "titles_order", "titles_filter", "titles_parts", "titles_regions", "titles_versions"];
    assert_eq!(hidden[7..13], titles);
    let older = [
        "homebrew_check",
        "update_check",
        "homebrew_list_check",
        "app_check",
        "homebrew_at_start",
        "games_at_start",
        "music_shuffle",
        "music_repeat",
        "music_volume",
        "utc_offset",
        "zone",
    ];
    assert_eq!(hidden[13..16], ["titles_sizes", "reader_size", "store_region"]);
    assert_eq!(hidden[16..27], older);
    let pacing = ["read_size", "write_size", "read_pause", "write_pause", "socket_buffer", "receive_buffer"];
    assert_eq!(hidden[27..33], pacing);
    assert_eq!(hidden[33..35], ["send_buffer", "socket_service"]);
    assert_eq!(hidden[35..], ["answered_app_check", "answered_undo_space", "answered_lid", "retired_pin"]);
    let updates: Vec<&str> = UPDATES.iter().map(|page_row| page_row.entry.key).collect();
    assert_eq!(updates, ["app_check", "homebrew_at_start", "games_at_start"]);
    let read_only = ENTRIES.iter().filter(|entry| matches!(entry.saved, Saved::Never));
    assert!(read_only.clone().all(|entry| entry.row.is_none() && !entry.is_reported));
    let former = ["decimal", "thousands", "homebrew_check", "update_check", "homebrew_list_check", "utc_offset"];
    assert_eq!(read_only.map(|entry| entry.key).collect::<Vec<_>>(), former);
}

#[test]
fn info_reports_switches_the_lid_formats_and_web_theme_never_a_pin() {
    let reported: Vec<&str> = ENTRIES.iter().filter(|entry| entry.is_reported).map(|entry| entry.key).collect();
    assert_eq!(reported, ["pin", "autostart", "web", "lid", "mdns", "date", "time", "web_theme"]);
    assert!(ENTRIES.iter().filter(|entry| entry.kind() == Kind::Pin).all(|entry| !entry.is_reported));
}

#[test]
fn every_listed_value_reads_back_from_its_word() {
    let defaults = Settings::default();
    // NAND access needs the debug options.
    let debugging = Settings { is_debug: true, ..defaults };
    for entry in ENTRIES.iter().filter(|entry| !matches!(entry.saved, Saved::Never)) {
        for value in entry.offer(&debugging, &defaults).values {
            let mut settings = debugging;
            entry.set(&mut settings, value);
            let word = entry.word(&settings);
            assert_eq!(entry.field.read(&word), Some(value), "{} {word}", entry.key);
        }
    }
    let code = entry("nand_pin");
    assert_eq!(code.field.read("012345"), Some(Value::Pin(Pin::parse("012345"))));
    assert_eq!(code.word(&defaults), "");
    let password = entry("app_password");
    let read = password.field.read("KMTP-rvxe-hwqa-bzcn");
    assert_eq!(read, Some(Value::Password(AppPassword::parse("kmtprvxehwqabzcn"))));
    assert_eq!(password.word(&defaults), "");
}

#[test]
fn switch_lists_start_at_the_default() {
    let on_off = || vec!["on".to_string(), "off".to_string()];
    assert_eq!(list("pin", &Settings::default()), (on_off(), Some(0), Some(0)));
    assert_eq!(list("web", &Settings { has_web_page: false, ..Settings::default() }), (on_off(), Some(1), Some(0)));
    assert_eq!(list("homebrew_at_start", &Settings::default()), (on_off(), Some(0), Some(0)));
    let unchecked = Settings { has_list_check: false, ..Settings::default() };
    assert_eq!(list("homebrew_at_start", &unchecked), (on_off(), Some(1), Some(0)));
    assert_eq!(list("games_at_start", &unchecked), (on_off(), Some(0), Some(0)));
    let debugging = list("debug", &Settings { is_debug: true, ..Settings::default() });
    assert_eq!(debugging, (vec!["off".to_string(), "on".to_string()], Some(1), Some(0)));
}

#[test]
fn value_lists_match_the_boards() {
    let ports = ["80", "3000", "5000", "8000", "8080", "8081", "8888"].map(String::from).to_vec();
    assert_eq!(list("port", &board()), (ports, Some(0), Some(0)));
    let (odd, selected, _) = list("port", &Settings { port: 1234, ..board() });
    assert_eq!((odd[1].as_str(), selected), ("1234", Some(1)));
    let dates = ["MM/DD/YYYY", "MMM DD, YYYY", "DD/MM/YYYY", "DD MMM YYYY", "DD.MM.YYYY", "YYYY-MM-DD"];
    assert_eq!(list("date", &board()), (dates.map(String::from).to_vec(), Some(3), Some(0)));
    let updates = ["No automatic updates", "Automatic downloads", "Automatic downloads and install"];
    assert_eq!(list("app_check", &board()), (updates.map(String::from).to_vec(), Some(1), Some(1)));
    let shots = ["Both screens in one file", "Top and bottom separate files"].map(String::from).to_vec();
    assert_eq!(list("screenshots", &board()), (shots, Some(0), Some(0)));
    let keys = ["X + Y", "ZL + ZR"].map(String::from).to_vec();
    let shoulders = Settings { screenshot_keys: ScreenshotKeys::ZlAndZr, ..board() };
    assert_eq!(list("screenshot_keys", &shoulders), (keys, Some(1), Some(0)));
    let lives = ["1 minute", "2 minutes", "3 minutes", "5 minutes", "10 minutes", "15 minutes"];
    assert_eq!(list("link_life", &board()), (lives.map(String::from).to_vec(), Some(2), Some(2)));
    let after = ["Never", "1 minute", "5 minutes", "15 minutes"].map(String::from).to_vec();
    assert_eq!(list("screens_off", &board()), (after, Some(2), Some(2)));
    let delays =
        ["Off", "0.1 s", "0.15 s", "0.2 s", "0.3 s", "0.4 s", "0.5 s", "0.6 s", "0.7 s", "0.8 s", "0.9 s", "1.0 s"];
    assert_eq!(list("touch_delay", &board()), (delays.map(String::from).to_vec(), Some(2), Some(2)));
    let editor = ["Standard", "Vim"].map(String::from).to_vec();
    let vim = Settings { editor_keys: EditorKeys::Vim, ..board() };
    assert_eq!(list("editor_keys", &vim), (editor, Some(1), Some(0)));
    let lid = vec!["keep serving".to_string(), "sleep".to_string()];
    assert_eq!(list("lid", &Settings { serves_with_lid_closed: false, ..board() }), (lid, Some(1), Some(0)));
    let themes = ["Dark", "Light", "Gruvbox", "Catppuccin", "Winamp", "Contrast", "Balatro"].map(String::from);
    assert_eq!(list("theme", &board()).0, themes);
    let web = [vec!["Follow browser".to_string()], themes.to_vec()].concat();
    assert_eq!(list("web_theme", &board()), (web, Some(0), Some(0)));
    let sizes = ["Off", "64 MB", "128 MB", "256 MB", "512 MB", "1 GB", "2 GB"].map(String::from).to_vec();
    assert_eq!(list("undo_space", &board()), (sizes, Some(2), Some(2)));
    let levels = ["Key", "Normal", "Verbose"].map(String::from).to_vec();
    assert_eq!(list("home_log", &board()), (levels.clone(), Some(1), Some(1)));
    assert_eq!(list("system_log", &Settings { is_debug: true, ..board() }), (levels, Some(2), Some(1)));
    assert_eq!(list("language", &board()).0, Language::ALL.map(|language| language.name().to_string()));
    assert!(entry("app_password").offer(&board(), &board()).values.is_empty());
    assert!(entry("screenshot_folder").offer(&board(), &board()).values.is_empty());
}

#[test]
fn the_number_format_lists_by_language_then_each_format_as_its_sample() {
    let spaced = ["1\u{a0}234\u{a0}567,8", "1\u{2019}234\u{2019}567.8", "1\u{a0}234\u{a0}567.8"];
    let formats = [&["By language", "1,234,567.8", "1.234.567,8"][..], &spaced, &["1234567.8", "1234567,8"]].concat();
    let listed = formats.iter().map(|format| (*format).to_string()).collect();
    assert_eq!(list("number_format", &board()), (listed, Some(0), Some(0)));
    let space_comma = Settings { number_format: NumberFormat::SpaceComma, ..board() };
    assert_eq!(list("number_format", &space_comma).1, Some(3));
    assert_eq!(text("number_format", &board(), Spot::Row), "By language");
    assert_eq!(text("number_format", &space_comma, Spot::Row), spaced[0]);
    assert_eq!(text("number_format", &board(), card()), "1,234,567.8");
    assert_eq!(text("number_format", &space_comma, card()), spaced[0]);
}

#[test]
fn the_touch_delay_writes_its_seconds_in_the_decimal_mark() {
    let comma = Settings { number_format: NumberFormat::PointComma, ..board() };
    let (point, with_comma) = (list("touch_delay", &board()), list("touch_delay", &comma));
    assert_eq!(point.0[..4], ["Off", "0.1 s", "0.15 s", "0.2 s"]);
    assert_eq!(with_comma.0[..4], ["Off", "0,1 s", "0,15 s", "0,2 s"]);
    assert_eq!((point.0[11].as_str(), with_comma.0[11].as_str()), ("1.0 s", "1,0 s"));
    assert_eq!((point.1, with_comma.1), (Some(2), Some(2)));
    for spot in [Spot::Row, Spot::List, card()] {
        assert_eq!(text("touch_delay", &board(), spot), "0.15 s");
        assert_eq!(text("touch_delay", &comma, spot), "0,15 s");
    }
    // Space and apostrophe groupings leave seconds alone.
    let spaced = Settings { number_format: NumberFormat::SpaceComma, ..comma };
    assert_eq!(text("touch_delay", &spaced, Spot::Row), "0,15 s");
}

#[test]
fn cards_preview_the_value_and_name_some_defaults() {
    let card = card();
    assert_eq!(text("date", &board(), card), format_date(NOW, DateFormat::DayMonthNameYear, Language::DEFAULT));
    assert_eq!(text("time", &Settings { time: TimeFormat::TwelveHour, ..board() }, card), "2:02 PM");
    let secrets = Settings { nand_pin: Pin::parse("112233"), app_password: AppPassword::parse(LETTERS), ..board() };
    assert_eq!(text("nand_pin", &secrets, card), "112 233");
    assert_eq!(text("nand_pin", &Settings::default(), card), "");
    assert_eq!(text("app_password", &secrets, card), "kmtp-rvxe-hwqa-bzcn");
    assert_eq!(
        (text("app_password", &secrets, Spot::Row), text("app_password", &secrets, Spot::List)),
        (String::new(), String::new())
    );
    assert_eq!(text("app_password", &Settings::default(), card), "");
    assert_eq!(text("lid", &board(), card), "Keep serving");
    assert_eq!(text("lid", &Settings { serves_with_lid_closed: false, ..board() }, card), "Sleep");
    assert_eq!(text("app_check", &board(), card), "Download");
    assert_eq!(
        text("app_check", &Settings { app_check: AppUpdates::Install, ..board() }, card),
        "Download and install"
    );
    assert_eq!(text("homebrew_at_start", &Settings { has_list_check: false, ..board() }, card), "off");
    assert_eq!(text("games_at_start", &board(), card), "on");
    assert_eq!(text("link_life", &board(), card), "3 minutes");
    assert_eq!(text("link_life", &board(), Spot::Row), "3 min");
    assert_eq!(text("link_life", &Settings { link_life: LinkLife::ALL[0], ..board() }, card), "1 minute");
    assert_eq!(text("link_life", &Settings { link_life: LinkLife::ALL[5], ..board() }, Spot::Row), "15 min");
    assert_eq!(text("screens_off", &board(), card), "5 minutes");
    assert_eq!(text("screens_off", &Settings { screens_off: ScreensOff::Never, ..board() }, Spot::Row), "never");
    assert_eq!(text("touch_delay", &board(), card), "0.15 s");
    assert_eq!(text("touch_delay", &Settings { touch_delay: TouchDelay::OFF, ..board() }, Spot::Row), "off");
    assert_eq!(text("web", &board(), card), "on");
    assert_eq!(text("port", &board(), card), "80");
    let named: Vec<&str> = PAGE.iter().filter(|page_row| page_row.row.names_default).map(|row| row.entry.key).collect();
    let formats = [
        "theme",
        "web_theme",
        "language",
        "link_life",
        "screens_off",
        "touch_delay",
        "editor_keys",
        "date",
        "time",
        "number_format",
    ];
    let checks = ["undo_space"];
    let others = ["home_log", "system_log", "screenshot_keys", "screenshots", "screenshot_folder", "music_folder"];
    assert_eq!(named, [formats.as_slice(), &checks, &others].concat());
    assert!(UPDATES[0].row.names_default && !UPDATES[1].row.names_default && !UPDATES[2].row.names_default);
    assert_eq!(text("home_log", &Settings { home_log: Level::Key, ..board() }, card), "Key");
    let console = Settings::defaults(Formats { date: DateFormat::DayMonthYear, time: TimeFormat::TwentyFourHour });
    assert_eq!(text("date", &console, Spot::List), "DD/MM/YYYY");
    assert_eq!(text("debug", &Settings::default(), Spot::List), "off");
}

#[test]
fn choosing_a_value_changes_only_its_setting() {
    let nand = Settings { is_debug: true, is_nand_on: true, ..board() };
    let mut off = nand;
    entry("debug").set(&mut off, Value::Switch(false));
    // NAND access goes with the debug options.
    assert_eq!(off, Settings { is_debug: false, is_nand_on: false, ..nand });
    let mut on = off;
    entry("debug").set(&mut on, Value::Switch(true));
    assert_eq!(on, Settings { is_debug: true, ..off });
    let mut unchecked = board();
    entry("homebrew_at_start").set(&mut unchecked, Value::Switch(false));
    assert_eq!(unchecked, Settings { has_list_check: false, ..board() });
    entry("games_at_start").set(&mut unchecked, Value::Switch(false));
    assert_eq!(unchecked, Settings { has_list_check: false, has_games_check: false, ..board() });
    let mut port = board();
    entry("port").set(&mut port, Value::Number(Some(8080)));
    assert_eq!(port.port, 8080);
    entry("port").set(&mut port, Value::Switch(true));
    assert_eq!(port, Settings { port: 8080, ..board() });
}

#[test]
fn only_secrets_are_made_anew() {
    let mut drawn = [5u32, 6].into_iter();
    let mut random = |bytes: &mut [u8]| {
        bytes.fill(0);
        bytes[..4].copy_from_slice(&drawn.next().unwrap_or(7).to_be_bytes());
        Ok(())
    };
    let mut settings = Settings { nand_pin: Pin::parse("000004"), ..board() };
    entry("nand_pin").renew(&mut settings, &[], &mut random).unwrap();
    assert_eq!(settings.nand_pin, Pin::parse("000005"));
    entry("app_password").renew(&mut settings, &[], &mut random).unwrap();
    assert_eq!(settings.app_password.map(|password| password.to_string()), Some("aaag-aaaa-aaaa-aaaa".into()));
    let before = settings;
    entry("web").renew(&mut settings, &[], &mut random).unwrap();
    assert_eq!(settings, before);
}

#[test]
fn new_nand_pin_skips_the_old_one_the_retired_pin_and_kept_page_pins() {
    let mut settings = Settings { nand_pin: Pin::parse("135791"), retired_pin: Pin::parse("112233"), ..board() };
    let state = State::new(settings);
    state.show_screens(true);
    let draw = |seconds: u64, number: u32| {
        let at = state.started() + Duration::from_secs(seconds);
        state
            .page_pin(at, |bytes| {
                bytes.fill(0);
                bytes[..4].copy_from_slice(&number.to_be_bytes());
                Ok(())
            })
            .unwrap();
    };
    draw(1, 482_913);
    draw(31, 246_802);
    let mut offers = [135_791_u32, 112_233, 482_913, 246_802, 975_310].into_iter();
    let mut random = |bytes: &mut [u8]| {
        bytes.fill(0);
        bytes[..4].copy_from_slice(&offers.next().unwrap_or_default().to_be_bytes());
        Ok(())
    };
    entry("nand_pin").renew(&mut settings, &state.kept_page_pins(), &mut random).unwrap();
    assert_eq!(settings.nand_pin, Pin::parse("975310"));
}

#[test]
fn a_question_shows_a_long_value_where_one_is_given() {
    let asked = Spot::Question { now: NOW };
    assert_eq!(text("app_check", &board(), asked), "Automatic downloads when app is launched");
    let install = Settings { app_check: AppUpdates::Install, ..board() };
    assert_eq!(text("app_check", &install, asked), "Automatic downloads and install when app is launched");
    let off = Settings { app_check: AppUpdates::Off, ..board() };
    assert_eq!(text("app_check", &off, asked), "No automatic updates");
    assert_eq!(text("lid", &board(), asked), "Keep serving the web\u{a0}page when the lid is closed");
    // Else the card's words; lists keep the short ones.
    assert_eq!(text("lid", &Settings { serves_with_lid_closed: false, ..board() }, asked), "Sleep");
    assert_eq!(text("undo_space", &board(), asked), text("undo_space", &board(), card()));
    let nand = Settings { nand_pin: Pin::parse("112233"), ..board() };
    assert_eq!(text("nand_pin", &nand, asked), "112 233");
    assert_eq!(text("date", &board(), asked), format_date(NOW, DateFormat::DayMonthNameYear, Language::DEFAULT));
    assert_eq!(
        (text("app_check", &board(), Spot::List), text("app_check", &board(), Spot::Row)),
        ("Automatic downloads".into(), "download".into())
    );
}
