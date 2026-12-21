//! The page PIN: two windows taken, ten expired, then wrong.

use server::config::{Pin, Settings};
use server::host::HostSystem;

use crate::fixture::{Fixture, PAGE_PIN, PIN_WINDOW, base64, realm, wrong_pin};

const HTML: (&str, &str) = ("Accept", "text/html,application/xhtml+xml");
const FORM: (&str, &str) = ("Content-Type", "application/x-www-form-urlencoded");
const EXPIRED_NOTICE: &str = "This PIN has expired. Enter the PIN shown now.";

fn guarded() -> Fixture {
    Fixture::configured(&Settings::default(), HostSystem::default(), None)
}

/// Home shows `pin` `windows` on: time given, not slept.
fn turn(fixture: &Fixture, windows: u32, pin: u32) {
    let shown = fixture.state.page_pin(fixture.in_window(PIN_WINDOW + windows), |bytes| {
        bytes.fill(0);
        bytes[..4].copy_from_slice(&pin.to_be_bytes());
        Ok(())
    });
    assert_eq!(shown.unwrap().map(|shown| shown.pin), Pin::parse(&format!("{pin:06}")));
}

fn basic(pin: &str) -> String {
    format!("Basic {}", base64(format!("x:{pin}").as_bytes()))
}

fn info(fixture: &Fixture, pin: &str) -> crate::fixture::Response {
    fixture.call("GET", "/:api/info", &[("Authorization", &basic(pin))], b"")
}

fn typed(fixture: &Fixture, pin: &str) -> crate::fixture::Response {
    fixture.call("POST", "/", &[HTML, FORM], format!("pin={pin}").as_bytes())
}

fn auth_lines(fixture: &Fixture) -> Vec<String> {
    fixture.logged().into_iter().filter(|line| line.starts_with("AUTH ")).collect()
}

#[test]
fn the_pin_shown_signs_in_for_two_windows_then_expires_then_is_wrong() {
    let fixture = guarded();
    turn(&fixture, 1, 222_222);
    // The one before still signs in.
    let signed = typed(&fixture, PAGE_PIN);
    assert_eq!(signed.status, 303);
    let cookie = signed.headers["set-cookie"].split(';').next().unwrap().to_string();
    assert_eq!(info(&fixture, PAGE_PIN).status, 200);
    turn(&fixture, 2, 333_333);
    let page = typed(&fixture, PAGE_PIN);
    assert_eq!((page.status, page.cookies.len()), (401, 0));
    assert!(page.text().contains(EXPIRED_NOTICE) && !page.text().contains("Wrong PIN"), "{}", page.text());
    let program = info(&fixture, PAGE_PIN);
    assert_eq!((program.status, program.headers["www-authenticate"].as_str()), (401, realm().as_str()));
    let fix = "Enter the PIN shown now, or use the app password";
    assert!(program.text().contains("PIN expired") && program.text().contains(fix), "{}", program.text());
    // A browser signed in stays signed in.
    assert_eq!(fixture.call("GET", "/:api/info", &[("Cookie", &cookie)], b"").status, 200);
    assert_eq!([info(&fixture, "222222").status, info(&fixture, "333333").status], [200; 2]);
    // Ten windows on, the first is no PIN at all.
    turn(&fixture, 12, 444_444);
    let wrong = typed(&fixture, PAGE_PIN);
    assert!(wrong.status == 401 && wrong.text().contains("Wrong PIN"), "{}", wrong.text());
    assert!(!typed(&fixture, "222222").text().contains("Wrong PIN"), "still expired");
}

#[test]
fn an_expired_pin_is_no_wrong_try_and_is_logged_once_without_its_digits() {
    let fixture = guarded();
    turn(&fixture, 2, 222_222);
    for _ in 0..12 {
        assert_eq!(info(&fixture, PAGE_PIN).status, 401);
        assert_eq!(typed(&fixture, PAGE_PIN).status, 401);
    }
    assert_eq!(auth_lines(&fixture), ["AUTH 127.0.0.1: PIN expired"]);
    // Twelve lock nothing; a wrong PIN is a wrong try.
    let guess = wrong_pin();
    assert_eq!(info(&fixture, &guess).status, 401);
    assert_eq!(auth_lines(&fixture).last().unwrap(), "AUTH 127.0.0.1 try 1: wrong PIN");
    let answers = [info(&fixture, PAGE_PIN), typed(&fixture, PAGE_PIN), info(&fixture, &guess)];
    let logged = fixture.logged().join("\n");
    for pin in [PAGE_PIN, "222222", &guess] {
        assert!(!logged.contains(pin), "{pin} in the log");
        assert!(answers.iter().all(|answer| !answer.text().contains(pin)), "{pin} in an answer");
    }
    assert_eq!(info(&fixture, "222222").status, 200);
}

#[test]
fn a_nand_pin_that_is_also_the_pin_shown_opens_no_nand() {
    let fixture = guarded();
    let nand = Pin::parse(PAGE_PIN);
    fixture
        .state
        .edit_settings(|settings| (settings.is_debug, settings.is_nand_on, settings.nand_pin) = (true, true, nand));
    assert_eq!(info(&fixture, PAGE_PIN).status, 200);
    let nand = || fixture.call("POST", "/", &[FORM], format!("nand_pin={PAGE_PIN}").as_bytes()).status;
    assert_eq!(nand(), 401);
    // Once the page PIN turned, it is the NAND PIN.
    turn(&fixture, 2, 222_222);
    assert_eq!(nand(), 303);
}

#[test]
fn a_session_outlives_any_number_of_windows_and_ends_only_with_sign_out_all() {
    let fixture = guarded();
    let signed = typed(&fixture, PAGE_PIN);
    let cookie = signed.headers["set-cookie"].split(';').next().unwrap().to_string();
    let session = |fixture: &Fixture| fixture.call("GET", "/:api/info", &[("Cookie", &cookie)], b"").status;
    // A day of windows, each with its own PIN.
    for windows in [1, 2, 100, 2880] {
        turn(&fixture, windows, 200_000 + windows);
        assert_eq!(session(&fixture), 200, "{windows} windows on");
    }
    fixture.state.edit_settings(|settings| settings.is_debug = true);
    assert_eq!(session(&fixture), 200);
    fixture.state.sign_out_all();
    assert_eq!(session(&fixture), 401);
}

#[test]
fn a_pin_typed_as_home_spells_it_signs_in() {
    let fixture = guarded();
    let field = fixture.call("GET", "/", &[HTML], b"").text().to_string();
    assert!(field.contains(r#"pattern="[0-9]{3} ?[0-9]{3}" maxlength="7""#), "{field}");
    let spaced = format!("{} {}", &PAGE_PIN[..3], &PAGE_PIN[3..]);
    for sent in [spaced.replace(' ', "+"), spaced.replace(' ', "%20")] {
        let signed = typed(&fixture, &sent);
        assert_eq!(signed.status, 303, "{sent}: {}", signed.text());
    }
}

#[test]
fn a_pin_shown_before_every_browser_was_signed_out_is_expired_and_never_counted() {
    let fixture = guarded();
    fixture.state.sign_out_all();
    for _ in 0..7 {
        let page = typed(&fixture, PAGE_PIN);
        assert_eq!(page.status, 401);
        assert!(page.text().contains(EXPIRED_NOTICE), "{}", page.text());
    }
    assert_eq!(auth_lines(&fixture), ["AUTH 127.0.0.1: PIN expired"]);
}

#[test]
fn a_repeated_wrong_pin_counts_again_in_each_new_window() {
    let fixture = guarded();
    let guess = wrong_pin();
    for _ in 0..5 {
        assert_eq!(info(&fixture, &guess).status, 401);
    }
    turn(&fixture, 1, 222_222);
    for _ in 0..5 {
        assert_eq!(info(&fixture, &guess).status, 401);
    }
    let tries = ["AUTH 127.0.0.1 try 1: wrong PIN", "AUTH 127.0.0.1 try 2: wrong PIN"];
    assert_eq!(auth_lines(&fixture), tries);
}
