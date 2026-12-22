use lang::Label;

use super::*;
use crate::config::{ScreensOff, Theme};

/// A running server's settings: debug options and NAND on.
fn served() -> Settings {
    Settings { is_debug: true, is_nand_on: true, ..Settings::default() }
}

/// Edits the Settings page makes to `served()`, one each.
fn edits() -> Vec<Settings> {
    let settings = served();
    vec![
        Settings { port: 8080, ..settings },
        Settings { has_mdns: false, ..settings },
        Settings { has_web_page: false, ..settings },
        Settings { is_nand_on: false, ..settings },
        Settings { is_debug: false, is_nand_on: false, ..settings },
        Settings { is_pin_enabled: false, ..settings },
        Settings { has_app_password: true, ..settings },
        Settings { has_autostart: false, ..settings },
        Settings { theme: Theme::Light, ..settings },
        Settings { screens_off: ScreensOff::Never, ..settings },
        Settings { port: 8000, theme: Theme::Light, ..settings },
    ]
}

#[test]
fn only_what_a_server_reads_as_it_starts_restarts_it() {
    let settings = served();
    let restarts: Vec<bool> = edits().iter().map(|edited| needs_restart(&settings, edited)).collect();
    let expected = [true, true, true, true, true, false, false, false, false, false, true];
    assert_eq!(restarts, expected);
    let off = Settings::default();
    assert!(!needs_restart(&off, &Settings { is_debug: true, ..off }), "debug options alone do not");
}

#[test]
fn an_edit_without_a_restart_applies_whole_at_once() {
    let edited = Settings { theme: Theme::Light, is_pin_enabled: false, ..served() };
    assert_eq!(split(&served(), &edited), Split { now: edited, restart: None });
}

#[test]
fn what_restarts_waits_and_the_rest_applies_now() {
    let edited = Settings { port: 8000, theme: Theme::Light, ..served() };
    let Split { now, restart } = split(&served(), &edited);
    assert_eq!(now, Settings { theme: Theme::Light, ..served() });
    assert_eq!(restart, Some(edited));
}

#[test]
fn every_edit_splits_into_a_live_part_and_its_restart() {
    for edited in edits() {
        let Split { now, restart } = split(&served(), &edited);
        let is_closing = !edited.has_nand_access();
        assert_eq!(needs_restart(&served(), &now), is_closing, "{edited:?}: only closing NAND is live too");
        assert_eq!(restart.is_some(), needs_restart(&served(), &edited));
        let after = restart.map_or(now, |restart| restarted(&now, &restart));
        assert_eq!(after, edited, "the restart brings the edit whole");
    }
}

#[test]
fn nand_access_closes_at_once_and_only_the_restart_waits() {
    let port = Settings { port: 8080, ..served() };
    for edited in [Settings { is_nand_on: false, ..port }, Settings { is_debug: false, ..port }] {
        let Split { now, restart } = split(&served(), &edited);
        assert!(!now.has_nand_access() && now.is_debug == edited.is_debug, "{edited:?}");
        assert_eq!((now.port, restart), (served().port, Some(edited)));
    }
}

#[test]
fn a_change_taken_back_opens_only_the_nand_access_it_closed() {
    let off = Settings { is_debug: false, theme: Theme::Light, ..served() };
    assert_eq!(with_nand_back(&off, &served()), Settings { theme: Theme::Light, ..served() });
    let never = Settings { is_nand_on: false, ..served() };
    assert_eq!(with_nand_back(&off, &never), off, "closed before");
    let port = Settings { port: 8080, ..served() };
    assert_eq!(with_nand_back(&port, &served()), port, "still open");
}

#[test]
fn debug_options_apply_at_once_while_nand_access_waits() {
    let off = Settings::default();
    let edited = Settings { is_debug: true, is_nand_on: true, ..off };
    let Split { now, restart } = split(&off, &edited);
    assert!(now.is_debug && !now.has_nand_access());
    assert_eq!(restart.map(|restart| restarted(&now, &restart)), Some(edited));
}

#[test]
fn a_waiting_restart_keeps_what_changed_since() {
    let waiting = Settings { port: 8080, ..served() };
    let current = Settings { theme: Theme::Light, ..served() };
    assert_eq!(restarted(&current, &waiting), Settings { port: 8080, theme: Theme::Light, ..served() });
}

#[test]
fn changed_rows_name_the_settings_in_page_order() {
    let labels = |after: &Settings| changed_rows(&served(), after).map(|row| row.row.label).collect::<Vec<Label>>();
    assert_eq!(
        labels(&Settings { has_mdns: false, port: 8080, ..served() }),
        [Label::SettingPort, Label::SettingBonjour]
    );
    let off = Settings { is_debug: false, is_nand_on: false, ..served() };
    assert_eq!(labels(&off), [Label::SettingNandAccess, Label::SettingDebugOptions]);
    assert!(labels(&served()).is_empty());
}
