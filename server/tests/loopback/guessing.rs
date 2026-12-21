//! Guessing PINs, and what each proof opens.

use server::config::{AppPassword, Pin, Settings};
use server::host::HostSystem;
use server::net::{Server, Timeouts};

use crate::fixture::{Client, Fixture, PAGE_PIN, Response, base64, wrong_basic};

const FORM: (&str, &str) = ("Content-Type", "application/x-www-form-urlencoded");
const NAND_PIN: &str = "135791";
const LETTERS: &str = "kmtprvxehwqabzcn";
/// A PIN set by hand in an older version.
const OLD_PIN: &str = "112233";

#[test]
fn a_server_started_again_keeps_the_lock_it_set() {
    let fixture = Fixture::configured(&Settings::default(), HostSystem::default(), None);
    for _ in 0..6 {
        assert_eq!(fixture.call("GET", "/:api/info", &[("Authorization", &wrong_basic())], b"").status, 401);
    }
    assert_eq!(fixture.call("GET", "/:api/info", &[("Authorization", &wrong_basic())], b"").status, 429);
    // Wi-Fi drops and returns: the app starts the server again.
    fixture.server.stop();
    let again = Server::start_with(
        fixture.system.clone(),
        fixture.storages.clone(),
        fixture.state.clone(),
        fixture.installer.clone(),
        0,
        Timeouts::default(),
    )
    .unwrap();
    let answer = Client::new(again.port()).request("GET", "/:api/info", &[("Authorization", &wrong_basic())], b"");
    again.stop();
    assert_eq!(answer.status, 429, "the new start forgot the lock");
}

#[test]
fn the_app_password_opens_no_nand() {
    let settings = Settings {
        has_app_password: true,
        app_password: AppPassword::parse(LETTERS),
        is_debug: true,
        is_nand_on: true,
        nand_pin: Pin::parse(NAND_PIN),
        ..Settings::default()
    };
    let fixture = Fixture::configured(&settings, HostSystem::default(), None);
    let basic = format!("Basic {}", base64(format!("x:{LETTERS}").as_bytes()));
    let info = fixture.call("GET", "/:api/info", &[("Authorization", &basic)], b"");
    assert!(info.status == 200 && info.text().contains("\"nand_locked\":true"), "{}", info.text());
    let nand = fixture.call("PROPFIND", "/!ctrnand", &[("Authorization", &basic), ("Depth", "0")], b"");
    assert_eq!(nand.status, 401, "{}", nand.text());
}

#[test]
fn turning_the_pin_off_and_on_signs_every_browser_out() {
    let fixture = Fixture::configured(&Settings::default(), HostSystem::default(), None);
    let cookie = signed_in(&fixture);
    assert_eq!(fixture.call("GET", "/:api/info", &[("Cookie", &cookie)], b"").status, 200);
    fixture.state.edit_settings(|settings| settings.is_pin_enabled = false);
    fixture.state.edit_settings(|settings| settings.is_pin_enabled = true);
    assert_eq!(fixture.call("GET", "/:api/info", &[("Cookie", &cookie)], b"").status, 401);
}

#[test]
fn a_pin_set_by_hand_before_is_answered_as_expired_and_never_counted() {
    let fixture = Fixture::configured(&Settings::default(), HostSystem::default(), None);
    fixture.state.edit_settings(|settings| settings.retired_pin = Pin::parse(OLD_PIN));
    let old = format!("Basic {}", base64(format!("x:{OLD_PIN}").as_bytes()));
    let answers: Vec<_> = (0..12).map(|_| fixture.call("GET", "/:api/info", &[("Authorization", &old)], b"")).collect();
    let is_retired = |answer: &&Response| answer.status == 401 && answer.text().contains("use the app password");
    assert!(answers.iter().all(|answer| is_retired(&answer)), "{}", answers[11].text());
    let signed = fixture.call("POST", "/", &[FORM], format!("pin={PAGE_PIN}").as_bytes());
    assert_eq!(signed.status, 303);
    let logged = fixture.logged().join("\n");
    assert!(logged.matches("PIN expired").count() == 1 && !logged.contains("wrong PIN"), "{logged}");
}

/// A browser signed in with the page PIN: its cookie.
fn signed_in(fixture: &Fixture) -> String {
    let signed = fixture.call("POST", "/", &[FORM], format!("pin={PAGE_PIN}").as_bytes());
    signed.headers["set-cookie"].split(';').next().unwrap().to_string()
}

#[test]
fn a_signed_in_browser_cannot_try_nand_pins_uncounted() {
    let settings = Settings { is_debug: true, is_nand_on: true, nand_pin: Pin::parse(NAND_PIN), ..Settings::default() };
    let fixture = Fixture::configured(&settings, HostSystem::default(), None);
    let cookie = signed_in(&fixture);
    let tried = |method: &str, path: &str, pin: &str| {
        let basic = format!("Basic {}", base64(format!("x:{pin}").as_bytes()));
        fixture.call(method, path, &[("Cookie", &cookie), ("Authorization", &basic), ("Depth", "0")], b"")
    };
    // Beside the cookie no password is read: no answer tells.
    let pins = (0..8).map(|n| format!("{}", 900_000 + n)).chain([NAND_PIN.to_string()]);
    let answers: Vec<_> = pins.map(|pin| tried("GET", "/:api/info", &pin)).collect();
    let told: Vec<_> =
        answers.iter().map(|answer| (answer.status, answer.text().contains("\"nand_locked\":true"))).collect();
    assert!(told.iter().all(|answer| *answer == (200, true)), "{told:?}");
    // For NAND, a wrong NAND PIN counts, cookie or not.
    let wrong: Vec<_> = (0..8).map(|n| tried("PROPFIND", "/!ctrnand", &format!("{}", 910_000 + n))).collect();
    let counted = fixture.logged().iter().filter(|line| line.starts_with("AUTH ")).count();
    let locked = wrong.iter().any(|answer| answer.status == 429);
    assert!(
        counted >= 5 && locked,
        "{counted} counted, {:?}",
        wrong.iter().map(|answer| answer.status).collect::<Vec<_>>()
    );
}

#[test]
fn a_stale_password_beside_a_good_cookie_locks_no_browser_out() {
    let fixture = Fixture::configured(&Settings::default(), HostSystem::default(), None);
    let cookie = signed_in(&fixture);
    let stale = format!("Basic {}", base64(b"x:654321"));
    let info = || fixture.call("GET", "/:api/info", &[("Cookie", &cookie), ("Authorization", &stale)], b"").status;
    assert!((0..12).all(|_| info() == 200));
    assert!(fixture.logged().iter().all(|line| !line.starts_with("AUTH ")), "{:?}", fixture.logged());
    // Even once its address is locked by other wrong PINs.
    (0..6).for_each(|_| _ = fixture.call("GET", "/:api/info", &[("Authorization", &wrong_basic())], b""));
    assert_eq!(fixture.call("GET", "/:api/info", &[("Authorization", &wrong_basic())], b"").status, 429);
    assert_eq!(info(), 200);
}
