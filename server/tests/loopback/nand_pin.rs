//! The NAND PIN alone opens NAND, whatever the normal PIN.

use lang::Language;
use server::config::Settings;
use server::period::PIN_FIRST_LOCK;

use crate::fixture::{
    Ask, Fixture, LONG_LOCK, NAND_PIN, Response, ask, lock_for_long, nand_cookie, nand_realm, pass, realm,
    session_cookie, wrong_basic, wrong_pin,
};
use crate::nand::{KEY, NAND_BASIC, SECRET, call, console, open};
use crate::waiting::at_once;

const NORMAL_BASIC: (&str, &str) = ("Authorization", "Basic eDoxMjM0NTY=");
const NEXT_NAND_PIN: &str = "135791";
const NEXT_NAND_BASIC: (&str, &str) = ("Authorization", "Basic eDoxMzU3OTE=");
const HTML: (&str, &str) = ("Accept", "text/html,application/xhtml+xml");
const FORM: (&str, &str) = ("Content-Type", "application/x-www-form-urlencoded");
const PAGE: (&str, &str) = ("X-Requested-With", "XMLHttpRequest");

/// The normal PIN on, beside NAND access.
fn guarded() -> Settings {
    Settings { is_pin_enabled: true, ..open() }
}

/// Requests that reach into NAND, each its own way.
const INTO_NAND: [Ask<'static>; 17] = [
    ask("GET", KEY, &[], b""),
    ask("HEAD", KEY, &[], b""),
    ask("GET", KEY, &[("Range", "bytes=8-")], b""),
    ask("GET", "/%21ctrnand/rw/sys/notes.dat", &[], b""),
    ask("GET", "//!ctrnand/./rw/sys/notes.dat", &[], b""),
    ask("GET", "/!ctrnand/rw/sys/notes.dat?dl=1", &[], b""),
    ask("PROPFIND", "/!ctrnand", &[("Depth", "1")], b""),
    ask("PROPFIND", "/!twlnand/rw/sys/notes.dat", &[("Depth", "0")], b""),
    ask("OPTIONS", "/!ctrnand", &[], b""),
    ask("GET", "/:api/ls?path=/!ctrnand/rw/sys", &[], b""),
    ask("GET", "/:api/tree?path=/!twlnand", &[], b""),
    ask("GET", "/:api/hash?path=/!ctrnand/rw/sys/notes.dat", &[], b""),
    ask("GET", "/:api/part?path=/%21ctrnand/rw/sys/notes.dat", &[], b""),
    ask("POST", "/:api/part?path=/%21ctrnand/rw/sys/notes.dat", &[], b""),
    ask("COPY", KEY, &[("Destination", "/stolen")], b""),
    ask("MOVE", "/a.txt", &[("Destination", "/!ctrnand/a.txt")], b""),
    ask("COPY", "/a.txt", &[("Destination", "http://localhost/%21twlnand/a.txt")], b""),
];

/// Asserts a refusal asking for the NAND PIN, showing nothing.
fn asks_nand_pin(response: &Response, what: &str) {
    assert_eq!(response.status, 401, "{what}: {}", response.text());
    // Requests with a cookie come from the web page.
    let header =
        if response.headers.contains_key("www-authenticate") { "www-authenticate" } else { "x-www-authenticate" };
    assert_eq!(response.headers.get(header).map(String::as_str), Some(nand_realm().as_str()), "{what}");
    assert!(!response.body.windows(SECRET.len()).any(|w| w == SECRET), "{what}");
}

/// Asserts a refusal for the normal PIN, naming no NAND.
fn asks_normal_pin(response: &Response, what: &str) {
    assert_eq!(response.status, 401, "{what}: {}", response.text());
    let header =
        if response.headers.contains_key("www-authenticate") { "www-authenticate" } else { "x-www-authenticate" };
    assert_eq!(response.headers.get(header).map(String::as_str), Some(realm().as_str()), "{what}");
    assert!(!response.text().contains("NAND") && !response.body.windows(SECRET.len()).any(|w| w == SECRET), "{what}");
}

fn cookie_of(response: &Response) -> String {
    response.headers["set-cookie"].split(';').next().unwrap().to_string()
}

fn auth_failures(fixture: &Fixture) -> usize {
    let is_failure = |line: &&server::state::Line| {
        let text = line.text(Language::DEFAULT.locale());
        text.starts_with("AUTH ") && text.contains(": wrong PIN")
    };
    fixture.state.with_log_since(0, |fresh| fresh.lines.filter(is_failure).count())
}

#[test]
fn nand_needs_its_pin_whether_the_normal_pin_is_on_or_off() {
    for settings in [open(), guarded()] {
        let fixture = console(&settings);
        for Ask { method, path, headers, body } in INTO_NAND {
            let what = format!("{method} {path} pin {}", settings.is_pin_enabled);
            let bare = fixture.call(method, path, headers, body);
            if settings.is_pin_enabled {
                asks_normal_pin(&bare, &what);
                let normal: Vec<(&str, &str)> = headers.iter().copied().chain([NORMAL_BASIC]).collect();
                asks_nand_pin(&fixture.call(method, path, &normal, body), &what);
            } else {
                asks_nand_pin(&bare, &what);
            }
        }
        let whole = call(&fixture, "GET", KEY, &[], b"");
        assert_eq!((whole.status, whole.body.as_slice()), (200, SECRET));
        assert_eq!(call(&fixture, "GET", "/:api/ls?path=/!ctrnand/rw/sys", &[], b"").status, 200);
        assert_eq!(call(&fixture, "MOVE", "/a.txt", &[("Destination", "/!ctrnand/a.txt")], b"").status, 403);
        assert!(fixture.root.join("a.txt").exists() && !fixture.root.join("stolen").exists());
        // Credential-free probes are not guesses.
        assert_eq!(auth_failures(&fixture), 0);
    }
}

#[test]
fn the_nand_pin_also_opens_the_card_and_the_normal_pin_never_nand() {
    let fixture = console(&guarded());
    let card = fixture.call("GET", "/a.txt", &[], b"");
    assert_eq!((card.status, card.headers["www-authenticate"].as_str()), (401, realm().as_str()));
    assert_eq!(call(&fixture, "GET", "/a.txt", &[], b"").body, b"card");
    assert_eq!(call(&fixture, "GET", "/:api/info", &[], b"").status, 200);
    assert_eq!(call(&fixture, "PUT", "/made.txt", &[], b"made").status, 201);
    let root = call(&fixture, "PROPFIND", "/", &[("Depth", "1")], b"");
    assert!(root.status == 207 && root.text().contains("<D:href>/!ctrnand/</D:href>"), "{}", root.text());
    assert_eq!(fixture.call("GET", "/a.txt", &[NORMAL_BASIC], b"").body, b"card");
    let listed = fixture.call("GET", "/:api/ls?path=/", &[NORMAL_BASIC], b"").text().to_string();
    assert!(listed.contains("\"name\":\"!ctrnand\""), "{listed}");
    asks_nand_pin(&fixture.call("GET", KEY, &[NORMAL_BASIC], b""), "normal PIN");
}

#[test]
fn walks_from_above_list_nand_but_never_enter_it() {
    let fixture = console(&open());
    for answer in
        [fixture.call("GET", "/:api/tree?path=/", &[], b""), call(&fixture, "GET", "/:api/tree?path=/", &[], b"")]
    {
        assert!(answer.text().contains("{\"path\":\"/!ctrnand\",\"dir\":true}"), "{}", answer.text());
        assert!(!answer.text().contains("notes.dat") && !answer.text().contains("/!ctrnand/"), "{}", answer.text());
    }
    let inside = call(&fixture, "GET", "/:api/tree?path=/!ctrnand", &[], b"");
    assert!(inside.text().contains("\"path\":\"/!ctrnand/rw/sys/notes.dat\",\"size\":14"), "{}", inside.text());
}

#[test]
fn a_wrong_pin_at_sign_in_is_a_counted_guess_whoever_asks() {
    // Open but for NAND: its PIN is no free guess.
    let fixture = console(&open());
    let guess = || fixture.call("POST", "/", &[HTML, FORM], format!("pin={}", wrong_pin()).as_bytes());
    let wrong = (0..7).map(|_| guess()).collect::<Vec<_>>();
    assert!(wrong.iter().all(|response| !response.headers.contains_key("set-cookie")));
    assert_eq!(wrong.iter().map(|response| response.status).collect::<Vec<_>>(), [401, 401, 401, 401, 401, 401, 429]);
    // A proven normal PIN buys no free guesses either.
    let fixture = console(&guarded());
    let normal = cookie_of(&fixture.call("POST", "/", &[HTML, FORM], b"pin=123456"));
    let wrong = fixture.call("POST", "/", &[HTML, FORM, ("Cookie", &normal)], b"pin=000000");
    assert!(wrong.status == 401 && !wrong.headers.contains_key("set-cookie"), "{}", wrong.status);
    assert!(fixture.logged().iter().any(|line| line.starts_with("AUTH ")), "{:?}", fixture.logged());
}

#[test]
fn the_web_page_signs_in_to_nand_with_a_cookie_of_its_own() {
    let fixture = console(&guarded());
    let signed = fixture.call("POST", "/!ctrnand/rw/", &[HTML, FORM], b"nand_pin=246810");
    assert_eq!((signed.status, signed.headers["location"].as_str()), (303, "/!ctrnand/rw/"));
    assert!(signed.headers["set-cookie"].contains("HttpOnly"));
    let nand = cookie_of(&signed);
    assert!(nand.starts_with(&nand_cookie("")) && nand.len() > 40, "{nand}");
    let with_nand = [("Cookie", nand.as_str())];
    assert_eq!(fixture.call("GET", KEY, &with_nand, b"").body, SECRET);
    assert_eq!(fixture.call("GET", "/:api/ls?path=/!twlnand", &with_nand, b"").status, 200);
    assert_eq!(fixture.call("GET", "/:api/info", &with_nand, b"").status, 200);
    // The NAND PIN at the normal sign-in opens NAND.
    assert!(cookie_of(&fixture.call("POST", "/", &[HTML, FORM], b"pin=246810")).starts_with(&nand_cookie("")));
    let normal = cookie_of(&fixture.call("POST", "/", &[HTML, FORM], b"pin=123456"));
    assert!(
        normal.starts_with(&session_cookie(""))
            && fixture.call("GET", "/a.txt", &[("Cookie", &normal)], b"").status == 200
    );
    let page = [("Cookie", normal.as_str()), PAGE];
    let refused = fixture.call("GET", "/:api/ls?path=/!ctrnand", &page, b"");
    assert_eq!(
        (refused.status, refused.text()),
        (401, "{\"code\":\"nand_pin_needed\",\"error\":\"NAND PIN needed\",\"fix\":\"Enter the NAND PIN shown now\"}")
    );
    assert_eq!(refused.headers["x-www-authenticate"], nand_realm());
    assert!(!refused.headers.contains_key("www-authenticate"));
    let opened = fixture.call("GET", "/!ctrnand/", &[HTML, ("Cookie", &normal)], b"");
    assert_eq!(opened.status, 401);
    assert!(opened.text().contains("name=\"nand_pin\"") && opened.text().contains("NAND PIN"), "{}", opened.text());
    assert!(!opened.text().contains("Wrong") && !opened.headers.contains_key("www-authenticate"));
    let wrong = fixture.call("POST", "/!ctrnand/", &[HTML, FORM], b"nand_pin=000000");
    let asks_again = wrong.text().contains("name=\"nand_pin\"") && wrong.text().contains("Wrong PIN");
    assert!(wrong.status == 401 && asks_again, "{}", wrong.text());
    let normal_as_nand = fixture.call("POST", "/", &[FORM, PAGE], b"nand_pin=123456");
    assert_eq!(
        (normal_as_nand.status, normal_as_nand.headers["x-www-authenticate"].as_str()),
        (401, nand_realm().as_str())
    );
    assert_eq!(fixture.call("GET", KEY, &[("Cookie", &nand_cookie("forged"))], b"").status, 401);
    for away in ["//evil.example/", "/\\evil.example/"] {
        assert_eq!(fixture.call("POST", away, &[FORM], b"nand_pin=246810").headers["location"], "/", "{away}");
    }
    let both = format!("{normal}; {}", nand_cookie("forged"));
    asks_nand_pin(&fixture.call("GET", KEY, &[("Cookie", &both)], b""), "forged NAND cookie");
}

#[test]
fn the_nand_pin_is_posted_by_the_page_and_its_script() {
    let fixture = console(&guarded());
    let normal = cookie_of(&fixture.call("POST", "/", &[HTML, FORM], b"pin=123456"));
    let asked = fixture.call("GET", "/!ctrnand/", &[HTML, ("Cookie", &normal)], b"");
    assert!(asked.text().contains("name=\"nand_pin\"") && asked.text().contains("method=\"post\""));
    let signed = fixture.call("POST", "/!ctrnand/", &[HTML, FORM, ("Cookie", &normal)], b"nand_pin=246810");
    assert_eq!((signed.status, signed.headers["location"].as_str()), (303, "/!ctrnand/"));
    assert_eq!(fixture.call("GET", KEY, &[("Cookie", &cookie_of(&signed))], b"").body, SECRET);
    let script = fixture.call("POST", "/:api/session", &[FORM, PAGE], b"nand_pin=246810");
    assert_eq!(script.status, 204);
    assert!(cookie_of(&script).starts_with(&nand_cookie("")));
    let normal_as_nand = fixture.call("POST", "/:api/session", &[FORM, PAGE], b"nand_pin=123456");
    assert_eq!(
        (normal_as_nand.status, normal_as_nand.headers["x-www-authenticate"].as_str()),
        (401, nand_realm().as_str())
    );
}

#[test]
fn a_nand_pin_that_turned_expires_and_its_cookie_stays_until_nand_access_moves() {
    let fixture = console(&open());
    let cookie = cookie_of(&fixture.call("POST", "/", &[FORM], b"nand_pin=246810"));
    let with_cookie = || fixture.call("GET", KEY, &[("Cookie", &cookie)], b"");
    let is_expired = |answer: &Response| answer.text().contains("PIN expired");
    // Taken in its window and the next.
    fixture.show_nand_pin(1, NEXT_NAND_PIN);
    assert_eq!(fixture.call("POST", "/:api/session", &[FORM, PAGE], b"nand_pin=246810").status, 204);
    fixture.show_nand_pin(2, "975310");
    let late = fixture.call("GET", KEY, &[NAND_BASIC], b"");
    asks_nand_pin(&late, "turned twice");
    let script = fixture.call("POST", "/:api/session", &[FORM, PAGE], b"nand_pin=246810");
    asks_nand_pin(&script, "turned twice, from a script");
    assert!(is_expired(&late) && script.text().contains("\"code\":\"pin_expired\""), "{}", script.text());
    assert_eq!(fixture.call("GET", KEY, &[NEXT_NAND_BASIC], b"").body, SECRET);
    assert_eq!(with_cookie().body, SECRET);
    // NAND access off ends the cookie and spends the PINs.
    fixture.state.edit_settings(|settings| settings.is_nand_on = false);
    fixture.state.edit_settings(|settings| settings.is_nand_on = true);
    asks_nand_pin(&with_cookie(), "cookie across NAND access");
    assert!(is_expired(&fixture.call("GET", KEY, &[NEXT_NAND_BASIC], b"")));
    // No expired PIN was a guess.
    assert_eq!(auth_failures(&fixture), 0);
}

#[test]
fn a_program_goes_on_with_its_nand_pin_until_nand_access_moves() {
    let fixture = console(&guarded());
    let listed = || call(&fixture, "PROPFIND", "/!ctrnand/rw/sys", &[("Depth", "1")], b"");
    assert_eq!(listed().status, 207);
    // Saved: a later start answers it as expired.
    assert!(fixture.state.take_unsaved());
    for window in 1..15 {
        fixture.show_nand_pin(window, &format!("{}", 975_310 + window));
        assert!(
            listed().text().contains("notes.dat") && call(&fixture, "GET", KEY, &[], b"").body == SECRET,
            "{window}"
        );
    }
    assert!(!fixture.state.take_unsaved(), "saved once");
    // Expired for every other way in.
    let script = fixture.call("POST", "/:api/session", &[FORM, PAGE], b"nand_pin=246810");
    asks_nand_pin(&script, "from a script");
    fixture.state.edit_settings(|settings| settings.is_nand_on = false);
    fixture.state.edit_settings(|settings| settings.is_nand_on = true);
    for _ in 0..10 {
        let ended = call(&fixture, "GET", KEY, &[], b"");
        asks_nand_pin(&ended, "ended");
        assert_eq!(ended.text(), "PIN expired, enter the NAND PIN shown now (nand_pin)");
    }
    assert_eq!(auth_failures(&fixture), 0);
}

#[test]
fn no_log_line_or_status_tells_a_nand_pin() {
    let fixture = console(&guarded());
    // One signs in, turns and expires; another is wrong.
    assert_eq!(fixture.call("POST", "/", &[FORM], b"nand_pin=246810").status, 303);
    fixture.show_nand_pin(2, NEXT_NAND_PIN);
    assert_eq!(fixture.call("GET", KEY, &[NAND_BASIC], b"").status, 401);
    assert_eq!(fixture.call("POST", "/", &[FORM], b"nand_pin=975310").status, 401);
    let logged = fixture.logged().join("\n");
    assert!(logged.contains("PIN expired") && logged.contains("wrong PIN"), "{logged}");
    let answers = ["/:api/log", "/:api/info"].map(|path| {
        let answer = fixture.call("GET", path, &[NEXT_NAND_BASIC], b"");
        assert_eq!(answer.status, 200, "{path}");
        answer.text().replace(' ', "")
    });
    for told in answers.iter().chain([&logged.replace(' ', "")]) {
        for pin in [NAND_PIN, NEXT_NAND_PIN, "975310"] {
            assert!(!told.contains(pin), "{pin} in {told}");
        }
    }
}

#[test]
fn closed_nand_answers_as_a_missing_folder_behind_the_normal_pin() {
    let fixture = console(&Settings { is_nand_on: false, ..guarded() });
    let bare = fixture.call("GET", KEY, &[], b"");
    assert_eq!((bare.status, bare.headers["www-authenticate"].as_str()), (401, realm().as_str()));
    assert_eq!(fixture.call("GET", KEY, &[NORMAL_BASIC], b"").status, 404);
    assert_eq!(fixture.call("GET", "/:api/ls?path=/!ctrnand", &[NORMAL_BASIC], b"").status, 404);
    // The NAND PIN opens nothing while NAND access is off.
    assert_eq!(fixture.call("GET", "/a.txt", &[NAND_BASIC], b"").status, 401);
    assert_eq!(fixture.call("POST", "/", &[FORM], b"nand_pin=246810").status, 401);
}

#[test]
fn wrong_nand_pins_share_the_lock_that_the_normal_pin_leaves() {
    let fixture = console(&guarded());
    for _ in 0..5 {
        asks_normal_pin(&fixture.call("GET", KEY, &[("Authorization", &wrong_basic())], b""), "wrong NAND PIN");
    }
    assert_eq!(auth_failures(&fixture), 5);
    asks_normal_pin(&fixture.call("GET", KEY, &[("Authorization", &wrong_basic())], b""), "sixth guess");
    assert_eq!(fixture.call("GET", KEY, &[NAND_BASIC], b"").status, 429);
    pass(&fixture, PIN_FIRST_LOCK);
    // The normal PIN leaves guesses at the NAND PIN counted.
    assert_eq!(fixture.call("GET", "/a.txt", &[NORMAL_BASIC], b"").status, 200);
    let card = fixture.call("GET", "/a.txt", &[("Authorization", &wrong_basic())], b"");
    assert_eq!((card.status, card.headers["www-authenticate"].as_str()), (401, realm().as_str()));
    assert_eq!(fixture.call("GET", KEY, &[NAND_BASIC], b"").headers["retry-after"], "4");
}

#[test]
fn a_locked_address_is_refused_the_nand_at_once() {
    let fixture = console(&guarded());
    lock_for_long(&fixture, || fixture.call("GET", KEY, &[("Authorization", &wrong_basic())], b""));
    let typed = format!("nand_pin={NAND_PIN}");
    let refusals = [
        at_once(|| fixture.call("GET", KEY, &[NAND_BASIC], b"")),
        at_once(|| fixture.call("POST", "/", &[FORM], typed.as_bytes())),
    ];
    for refused in refusals {
        assert_eq!((refused.status, refused.headers["retry-after"].as_str()), (429, LONG_LOCK));
    }
}

#[test]
fn only_the_nand_pin_typed_in_the_form_starts_the_count_again() {
    let fixture = console(&guarded());
    let wrong = || fixture.call("GET", KEY, &[("Authorization", &wrong_basic())], b"");
    (0..6).for_each(|_| asks_normal_pin(&wrong(), "wrong NAND PIN"));
    pass(&fixture, PIN_FIRST_LOCK);
    let typed = format!("nand_pin={NAND_PIN}");
    assert_eq!(fixture.call("POST", "/", &[FORM], typed.as_bytes()).status, 303);
    (0..6).for_each(|_| asks_normal_pin(&wrong(), "after the NAND PIN"));
    pass(&fixture, PIN_FIRST_LOCK);
    // A program's NAND PIN is let in, and forgives nothing.
    assert_eq!(call(&fixture, "GET", KEY, &[], b"").body, SECRET);
    asks_normal_pin(&wrong(), "counted, and locked again");
    assert_eq!(fixture.call("GET", KEY, &[NAND_BASIC], b"").headers["retry-after"], "4");
    assert_eq!(auth_failures(&fixture), 13);
}

#[test]
fn requests_without_a_nand_pin_are_no_guesses() {
    let fixture = console(&open());
    for _ in 0..12 {
        asks_nand_pin(&fixture.call("GET", KEY, &[], b""), "no PIN");
        asks_nand_pin(&fixture.call("GET", "/:api/ls?path=/!ctrnand", &[PAGE], b""), "page");
    }
    assert_eq!(auth_failures(&fixture), 0);
    let page = fixture.call("GET", "/:api/ls?path=/!ctrnand", &[PAGE], b"");
    assert_eq!(page.headers["x-www-authenticate"], nand_realm());
    assert!(!page.headers.contains_key("www-authenticate"));
}
