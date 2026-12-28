use std::sync::atomic::Ordering;
use std::time::Instant;

use server::config::{APP_PASSWORD_LETTERS, Settings, WebTheme};
use ui::model::controls::files::NEW_FOLDER;
use ui::model::{Key, Tab, Touch};

use super::*;
use crate::nav::code::tests::{opened_by_a_phone, serving};
use crate::nav::tests::{confirm, enter_text, finish_typing, prompt, typed_line};
use crate::tests::{Bench, answered};

/// The Settings page of a console with `settings`.
fn settings_page(name: &str, settings: &Settings) -> Bench {
    let mut bench = Bench::new(name, Some(settings));
    open_page(&mut bench);
    bench
}

/// Opens the Settings page of the System tab.
fn open_page(bench: &mut Bench) {
    bench.tap(Touch::Tab(Tab::System));
    // Settings sits below Updates.
    bench.press(Key::Down);
    bench.press(Key::A);
}

/// The card under the cursor.
fn card(bench: &mut Bench) -> SettingHelp {
    let (top, _) = bench.screens();
    let Top::Setting(help) = top.body else { panic!("not a setting's card") };
    help
}

/// Moves the cursor down to the row `label` names.
fn go_to(bench: &mut Bench, label: Label) {
    for _ in 0..SETTINGS_ROWS {
        if card(bench).name == language::string(label) {
            return;
        }
        bench.press(Key::Down);
    }
    panic!("no {label:?} row");
}

#[test]
fn app_password_shows_its_letters_once_turned_on_and_new_ones_replace_them() {
    let mut bench = settings_page("settings-app-password", &answered());
    go_to(&mut bench, Label::SettingAppPassword);
    assert_eq!(card(&mut bench).needs, None);
    bench.press(Key::A);
    go_to(&mut bench, Label::SettingNewAppPassword);
    let first = card(&mut bench).preview;
    let letters = first.replace('-', "");
    assert!(
        letters.len() == APP_PASSWORD_LETTERS && letters.bytes().all(|letter| letter.is_ascii_lowercase()),
        "{first}"
    );
    bench.fake.secret_twist.store(1, Ordering::Relaxed);
    bench.press(Key::A);
    let second = card(&mut bench).preview;
    assert!(second != first && second.len() == first.len(), "{second}");
    // Back saves what the card showed.
    bench.press(Key::B);
    let saved = bench.app.state.settings();
    assert!(saved.has_app_password && saved.app_password.is_some_and(|password| password.to_string() == second));
}

#[test]
fn app_password_waits_for_the_pin_and_a_failed_draw_makes_none() {
    let off = Settings { is_pin_enabled: false, ..answered() };
    let mut bench = settings_page("settings-app-password-off", &off);
    go_to(&mut bench, Label::SettingAppPassword);
    assert_eq!(card(&mut bench).needs, Some(language::string(Label::SettingPin)));
    let mut bench = settings_page("settings-app-password-no-random", &answered());
    bench.fake.is_secret_gone.store(true, Ordering::Relaxed);
    go_to(&mut bench, Label::SettingAppPassword);
    bench.press(Key::A);
    go_to(&mut bench, Label::SettingNewAppPassword);
    assert_eq!(card(&mut bench).preview, "");
    bench.press(Key::B);
    assert_eq!(bench.app.state.settings().app_password, None);
}

/// The value on the row `label` names.
fn row_value(bench: &mut Bench, label: Label) -> String {
    let (_, bottom) = bench.screens();
    let Bottom::Menu(menu) = bottom.body else { panic!("not the settings list") };
    let row = menu.rows.rows.into_iter().find(|row| row.name == language::string(label)).expect("the row is in view");
    row.value
}

#[test]
fn sign_out_all_counts_the_browsers_asks_first_then_ends_them() {
    let (mut bench, url) = serving("settings-sign-out-all", &answered());
    for _ in 0..2 {
        let link = bench.app.link(&url, Instant::now()).unwrap();
        assert!(opened_by_a_phone(&bench, link.address()).contains(" 303 "), "a browser signed in");
    }
    open_page(&mut bench);
    go_to(&mut bench, Label::SettingSignOutAll);
    assert_eq!(
        (card(&mut bench).preview, row_value(&mut bench, Label::SettingSignOutAll)),
        ("2 signed in".into(), "2".into())
    );
    bench.press(Key::A);
    assert_eq!(prompt(&mut bench).title, "Sign out all browsers?");
    bench.press(Key::B);
    assert_eq!((bench.nav.ask.is_none(), bench.app.state.signed_in()), (true, 2), "B keeps them");
    bench.press(Key::A);
    confirm(&mut bench);
    assert_eq!((bench.app.state.signed_in(), bench.toast()), (0, Some("Signed out: 2".into())));
    assert_eq!(row_value(&mut bench, Label::SettingSignOutAll), "0");
}

#[test]
fn sign_out_all_waits_for_the_pin() {
    let mut bench = settings_page("settings-sign-out-all-off", &Settings { is_pin_enabled: false, ..answered() });
    go_to(&mut bench, Label::SettingSignOutAll);
    assert_eq!(card(&mut bench).needs, Some(language::string(Label::SettingPin)));
    assert_eq!(row_value(&mut bench, Label::SettingSignOutAll), "");
    bench.press(Key::A);
    assert!(bench.nav.ask.is_none(), "a greyed row asks nothing");
}

#[test]
fn leaving_the_page_keeps_what_changed_elsewhere_meanwhile() {
    let dark = WebTheme::Theme(ui::palette::Theme::Dark);
    let mut bench = settings_page("settings-meanwhile", &answered());
    bench.app.state.change_settings(|settings| settings.web_theme = dark);
    bench.press(Key::B);
    assert_eq!(bench.app.state.settings().web_theme, dark, "nothing was edited here");
    // An edited row goes in beside it.
    bench.press(Key::A);
    let was_debug = bench.app.state.settings().is_debug;
    go_to(&mut bench, Label::SettingDebugOptions);
    bench.press(Key::A);
    bench.app.state.change_settings(|settings| settings.web_theme = WebTheme::default());
    bench.press(Key::B);
    let kept = bench.app.state.settings();
    assert_eq!((kept.web_theme, kept.is_debug), (WebTheme::default(), !was_debug));
}

#[test]
fn the_screenshot_folder_s_chooser_names_a_new_folder_on_the_keys() {
    let mut bench = settings_page("settings-chooser-new", &answered());
    go_to(&mut bench, Label::SettingFolder);
    bench.press(Key::A);
    bench.screens();
    bench.press(NEW_FOLDER.key);
    assert_eq!(typed_line(&bench).map(|(hint, _)| hint), Some("Folder name"));
    let Top::Files(list) = bench.screens().0.body else { panic!("not the chooser") };
    enter_text(&mut bench, "my/shots");
    assert_eq!(bench.toast().as_deref(), Some("Names cannot contain /"));
    finish_typing(&mut bench, "shots");
    assert!(typed_line(&bench).is_none());
    bench.fake.workers.settle();
    let made = list.crumbs.iter().skip(1).map(String::as_str).chain(["shots"]).collect::<Vec<_>>().join("/");
    assert!(bench.app.sd.stat(&format!("/{made}")).is_ok(), "{made}");
}
