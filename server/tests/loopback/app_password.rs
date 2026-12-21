//! The app password: HTTP Basic for programs, any user name.

use server::config::{AppPassword, Settings};
use server::host::HostSystem;

use crate::fixture::{Fixture, base64, realm, session_cookie};

const LETTERS: &str = "kmtprvxehwqabzcn";
const NEXT_LETTERS: &str = "qwhvbnzsdeklopru";
const FORM: (&str, &str) = ("Content-Type", "application/x-www-form-urlencoded");

/// PIN on, App password on with `LETTERS`.
fn with_apps() -> Settings {
    Settings { has_app_password: true, app_password: AppPassword::parse(LETTERS), ..Settings::default() }
}

/// `password` as Basic, under `name`.
fn basic(name: &str, password: &str) -> String {
    format!("Basic {}", base64(format!("{name}:{password}").as_bytes()))
}

fn info(fixture: &Fixture, authorization: &str) -> u16 {
    fixture.call("GET", "/:api/info", &[("Authorization", authorization)], b"").status
}

#[test]
fn the_app_password_opens_as_basic_whatever_the_user_name_and_its_spelling() {
    let fixture = Fixture::configured(&with_apps(), HostSystem::default(), None);
    for name in ["", "user", "Somebody Else", "finder"] {
        for typed in [LETTERS, "kmtp-rvxe-hwqa-bzcn", "KMTP-RVXE-HWQA-BZCN"] {
            assert_eq!(info(&fixture, &basic(name, typed)), 200, "{name:?} {typed}");
        }
    }
    let listed = fixture.call("PROPFIND", "/", &[("Depth", "1"), ("Authorization", &basic("x", LETTERS))], b"");
    assert_eq!(listed.status, 207);
    // A browser's form takes the PIN only.
    let typed = fixture.call("POST", "/", &[FORM], format!("pin={LETTERS}").as_bytes());
    assert_eq!(typed.status, 401, "{}", typed.text());
}

#[test]
fn the_app_password_opens_nothing_while_its_setting_or_the_pin_is_off() {
    let off = Settings { has_app_password: false, ..with_apps() };
    let fixture = Fixture::configured(&off, HostSystem::default(), None);
    assert_eq!(info(&fixture, &basic("x", LETTERS)), 401);
    // Turned on again, the kept one is back.
    fixture.state.edit_settings(|settings| settings.has_app_password = true);
    assert_eq!(info(&fixture, &basic("x", LETTERS)), 200);
    // Without letters, nothing is the app password.
    fixture.state.edit_settings(|settings| settings.app_password = None);
    assert_eq!(info(&fixture, &basic("x", "")), 401);
    // With PIN off everything is open, password or not.
    let open = Fixture::configured(&Settings { is_pin_enabled: false, ..with_apps() }, HostSystem::default(), None);
    assert_eq!(info(&open, &basic("x", NEXT_LETTERS)), 200);
}

#[test]
fn a_new_app_password_ends_the_old_one_and_signs_no_browser_out() {
    let fixture = Fixture::configured(&with_apps(), HostSystem::default(), None);
    let signed = fixture.call("POST", "/", &[FORM], b"pin=123456");
    let cookie = signed.headers["set-cookie"].split(';').next().unwrap().to_string();
    assert!(cookie.starts_with(&session_cookie("")));
    fixture.state.edit_settings(|settings| settings.app_password = AppPassword::parse(NEXT_LETTERS));
    assert_eq!(info(&fixture, &basic("x", LETTERS)), 401);
    assert_eq!(info(&fixture, &basic("x", NEXT_LETTERS)), 200);
    let browser = fixture.call("GET", "/:api/info", &[("Cookie", &cookie)], b"");
    assert_eq!(browser.status, 200);
}

#[test]
fn signing_every_browser_out_leaves_the_app_password() {
    let fixture = Fixture::configured(&with_apps(), HostSystem::default(), None);
    let signed = fixture.call("POST", "/", &[FORM], b"pin=123456");
    let cookie = signed.headers["set-cookie"].split(';').next().unwrap().to_string();
    assert_eq!(fixture.state.sign_out_all(), 1);
    assert_eq!(fixture.call("GET", "/:api/info", &[("Cookie", &cookie)], b"").status, 401);
    assert_eq!(info(&fixture, &basic("x", LETTERS)), 200);
}

#[test]
fn a_wrong_app_password_counts_no_try_and_is_logged_once_without_letters() {
    let fixture = Fixture::configured(&with_apps(), HostSystem::default(), None);
    // A program left with the old one keeps trying.
    let old = basic("x", NEXT_LETTERS);
    let wrong: Vec<_> = (0..12).map(|_| fixture.call("GET", "/:api/info", &[("Authorization", &old)], b"")).collect();
    assert!(wrong.iter().all(|answer| answer.status == 401 && answer.headers["www-authenticate"] == realm()));
    assert_eq!(info(&fixture, &basic("x", LETTERS)), 200);
    let logged = fixture.logged().join("\n");
    assert!(logged.matches("wrong app password").count() == 1 && !logged.contains("wrong PIN"), "{logged}");
    for letters in [LETTERS, NEXT_LETTERS, "kmtp-rvxe", "qwhv-bnzs"] {
        assert!(!logged.contains(letters) && !wrong[0].text().contains(letters), "{letters}");
    }
    let info = fixture.call("GET", "/:api/info", &[("Authorization", &basic("x", LETTERS))], b"");
    assert!(!info.text().contains(LETTERS) && !info.text().contains("kmtp-"), "{}", info.text());
}
