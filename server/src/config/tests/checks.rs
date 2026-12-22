//! The checks' words, switch and former keys.

use super::*;

/// The app's updates and the homebrew check in `settings`.
fn checks(settings: &Settings) -> (AppUpdates, bool) {
    (settings.app_check, settings.has_list_check)
}

/// The homebrew check after reading `text` over `before`.
fn list_check_after(text: &str, before: bool) -> bool {
    registry::read(text, Settings { has_list_check: before, ..Settings::default() }).has_list_check
}

#[test]
fn each_check_reads_back_and_keeps_its_default_on_garbage() {
    for (app, list) in AppUpdates::ALL.into_iter().zip([true, false, true]) {
        let settings = Settings { app_check: app, has_list_check: list, ..Settings::default() };
        assert_eq!(checks(&parse(&serialize(&settings))), (app, list));
    }
    let defaults = "\napp_check=download\nhomebrew_at_start=on\ngames_at_start=on\n";
    assert!(serialize(&Settings::default()).contains(defaults));
    assert_eq!(checks(&parse("app_check=off")), (AppUpdates::Off, true));
    assert_eq!(checks(&parse(" homebrew_at_start = off ")), (AppUpdates::Download, false));
    for text in
        ["app_check=hourly", "app_check=", "app_check=Install", "homebrew_at_start=maybe", "homebrew_at_start=Off", ""]
    {
        assert_eq!(checks(&parse(text)), (AppUpdates::Download, true), "{text:?}");
    }
    let both = Settings { app_check: AppUpdates::Off, ..Settings::default() };
    assert_eq!(Check::ALL.map(|check| both.is_checked_at_start(check)), [false, true, true]);
    let install = Settings { app_check: AppUpdates::Install, ..Settings::default() };
    assert!(install.is_checked_at_start(Check::App));
}

#[test]
fn the_homebrew_switch_reads_every_switch_word() {
    for word in ["on", "true", "1", "yes"] {
        assert!(list_check_after(&format!("homebrew_at_start={word}"), false), "{word}");
    }
    for word in ["off", "false", "0", "no"] {
        assert!(!list_check_after(&format!("homebrew_at_start={word}"), true), "{word}");
    }
}

#[test]
fn the_games_switch_is_its_own() {
    let off = parse("games_at_start=off");
    assert_eq!(Check::ALL.map(|check| off.is_checked_at_start(check)), [true, true, false]);
    let kept = parse("update_check=off\nhomebrew_at_start=off\n");
    assert_eq!(Check::ALL.map(|check| kept.is_checked_at_start(check)), [false, false, true]);
    assert!(serialize(&off).contains("\nhomebrew_at_start=on\ngames_at_start=off\n"));
}

#[test]
fn a_former_list_check_of_off_reads_as_the_switch_off() {
    assert!(!list_check_after("homebrew_list_check=off", true));
}

#[test]
fn a_former_list_check_at_start_reads_as_the_switch_on() {
    assert!(list_check_after("homebrew_list_check=start", false));
}

#[test]
fn a_former_daily_list_check_reads_as_the_switch_on() {
    assert!(list_check_after("homebrew_list_check=daily", false));
}

#[test]
fn a_former_weekly_list_check_reads_as_the_switch_on() {
    assert!(list_check_after("homebrew_list_check=weekly", false));
}

#[test]
fn a_former_list_check_with_a_bad_word_changes_nothing() {
    for word in ["Off", "hourly", "", "never"] {
        let text = format!("homebrew_list_check={word}");
        assert!(list_check_after(&text, true) && !list_check_after(&text, false), "{word:?}");
    }
}

#[test]
fn the_switch_of_its_own_wins_over_a_former_list_check() {
    assert!(!list_check_after("homebrew_at_start=off\nhomebrew_list_check=daily", true));
    assert!(list_check_after("homebrew_at_start=on\nhomebrew_list_check=off", false));
}

#[test]
fn an_old_file_written_back_holds_only_the_new_key() {
    for (old, new) in [("weekly", "on"), ("daily", "on"), ("start", "on"), ("off", "off")] {
        let saved = serialize(&parse(&format!("app_check=download\nhomebrew_list_check={old}\n")));
        assert!(saved.contains(&format!("\napp_check=download\nhomebrew_at_start={new}\n")), "{old}: {saved}");
        assert!(!saved.contains("list_check") && !saved.contains("daily") && !saved.contains("weekly"), "{saved}");
    }
}

#[test]
fn former_check_words_read_as_the_nearest_update_value() {
    let read = |word: &str| parse(&format!("app_check={word}")).app_check;
    assert_eq!(read("off"), AppUpdates::Off);
    for word in ["start", "daily", "weekly", "download"] {
        assert_eq!(read(word), AppUpdates::Download, "{word}");
    }
    assert_eq!(read("install"), AppUpdates::Install);
    let saved = serialize(&parse("app_check=weekly"));
    assert!(saved.contains("\napp_check=download\n") && !saved.contains("weekly"), "{saved}");
    assert!(serialize(&parse("app_check=install")).contains("\napp_check=install\n"));
}

#[test]
fn a_former_single_check_gives_its_value_to_both() {
    let old = |text: &str| checks(&parse(text));
    let off = (AppUpdates::Off, false);
    assert_eq!(old("update_check=off"), off);
    assert_eq!(old("update_check=weekly"), (AppUpdates::Download, true));
    assert_eq!(old("homebrew_check=daily"), (AppUpdates::Download, true));
    assert_eq!(old("homebrew_check=off"), off);
    assert_eq!(old("homebrew_check=weekly\nupdate_check=off"), off);
    // A word the older key never had is skipped.
    assert_eq!(old("homebrew_check=off\nhomebrew_check=start"), off);
    assert_eq!(old("update_check=start"), (AppUpdates::Download, true));
    // A key of its own wins over a former one.
    assert_eq!(old("app_check=start\nupdate_check=off"), (AppUpdates::Download, false));
    assert_eq!(old("update_check=off\nhomebrew_list_check=daily"), (AppUpdates::Off, true));
    assert_eq!(old("update_check=daily\nhomebrew_at_start=off"), (AppUpdates::Download, false));
    let saved = serialize(&parse("update_check=off"));
    assert!(saved.contains("\napp_check=off\nhomebrew_at_start=off\n"), "{saved}");
    assert!(!saved.contains("update_check") && !saved.contains("homebrew_check"));
}
