//! The PIN, the session cookie and the throttle.

use std::time::Duration;

use server::config::Settings;
use server::host::HostSystem;
use server::period::PIN_FIRST_LOCK;

use crate::fixture::{
    Fixture, LONG_LOCK, base64, lock_for_long, nand_cookie, pass, realm, session_cookie, wrong_basic,
};
use crate::waiting::at_once;

const RIGHT: (&str, &str) = ("Authorization", "Basic dXNlcjoxMjM0NTY=");
const HTML: (&str, &str) = ("Accept", "text/html,application/xhtml+xml");
const FORM: (&str, &str) = ("Content-Type", "application/x-www-form-urlencoded");

fn guarded() -> Fixture {
    Fixture::configured(&Settings::default(), HostSystem::default(), None)
}

/// The cookie from posting `pin` to the PIN page.
fn signed_in(fixture: &Fixture, pin: &str) -> String {
    let signed = fixture.call("POST", "/", &[FORM], format!("pin={pin}").as_bytes());
    assert_eq!(signed.status, 303, "{}", signed.text());
    signed.headers["set-cookie"].split(';').next().unwrap().to_string()
}

fn auth_lines(fixture: &Fixture) -> Vec<String> {
    fixture.logged().into_iter().filter(|line| line.starts_with("AUTH ")).collect()
}

/// Five free wrong PINs, then the sixth that locks.
fn lock(fixture: &Fixture) {
    for _ in 0..6 {
        assert_eq!(fixture.call("GET", "/:api/info", &[("Authorization", &wrong_basic())], b"").status, 401);
    }
}

#[test]
fn the_pin_opens_whatever_the_user_name() {
    let fixture = guarded();
    for name in ["", "user", "Somebody Else", "3ds"] {
        let sent = format!("Basic {}", base64(format!("{name}:123456").as_bytes()));
        assert_eq!(fixture.call("GET", "/:api/info", &[("Authorization", &sent)], b"").status, 200, "{name:?}");
    }
    assert!(realm().is_ascii() && realm().matches('"').count() == 2);
    let page = fixture.call("GET", "/", &[HTML], b"");
    assert!(page.text().contains("Other apps: any user name, the app password as password"));
}

#[test]
fn requests_without_a_pin_are_no_guesses() {
    let fixture = guarded();
    for _ in 0..12 {
        let response = fixture.call("GET", "/:api/info", &[], b"");
        assert_eq!((response.status, response.headers["www-authenticate"].as_str()), (401, realm().as_str()));
        assert!(response.text().contains("\"error\""));
        assert_eq!(fixture.call("GET", "/favicon.ico", &[HTML], b"").status, 401);
        assert_eq!(fixture.call("PROPFIND", "/", &[("Depth", "1")], b"").status, 401);
        assert_eq!(fixture.call("GET", "/:api/info", &[("Cookie", &session_cookie("stale"))], b"").status, 401);
    }
    assert!(auth_lines(&fixture).is_empty(), "{:?}", auth_lines(&fixture));
    assert_eq!(fixture.call("GET", "/:api/info", &[RIGHT], b"").status, 200);
    let mut client = fixture.connect();
    client.send(b"PUT /denied HTTP/1.1\r\nHost: x\r\nContent-Length: 10\r\nExpect: 100-continue\r\n\r\n");
    assert_eq!(client.response(false).status, 401);
    assert!(!fixture.root.join("denied").exists());
}

#[test]
fn wrong_pins_lock_the_address_for_doubling_times() {
    let fixture = guarded();
    let cookie = signed_in(&fixture, "123456");
    lock(&fixture);
    let locked = fixture.call("GET", "/:api/info", &[("Authorization", &wrong_basic())], b"");
    assert_eq!((locked.status, locked.headers["retry-after"].as_str()), (429, "2"), "{}", locked.text());
    assert!(locked.text().contains("Too many wrong PINs"), "{}", locked.text());
    // While locked no PIN is read, the right one neither.
    assert_eq!(fixture.call("GET", "/:api/info", &[RIGHT], b"").status, 429);
    let page = fixture.call("POST", "/", &[HTML, FORM], b"pin=123456");
    assert_eq!(page.status, 429);
    assert!(page.text().contains("Too many wrong PINs") && page.text().contains("name=\"pin\""), "{}", page.text());
    assert_eq!(fixture.call("GET", "/:api/info", &[], b"").status, 401);
    let last = Duration::from_millis(1);
    pass(&fixture, PIN_FIRST_LOCK.saturating_sub(last));
    assert_eq!(fixture.call("GET", "/:api/info", &[RIGHT], b"").headers["retry-after"], "1");
    pass(&fixture, last);
    assert_eq!(fixture.call("GET", "/:api/info", &[("Authorization", &wrong_basic())], b"").status, 401);
    assert_eq!(
        fixture.call("GET", "/:api/info", &[("Authorization", &wrong_basic())], b"").headers["retry-after"],
        "4"
    );
    // A session carries on, though it proves no PIN.
    assert_eq!(fixture.call("GET", "/:api/info", &[("Cookie", &cookie)], b"").status, 200);
    assert_eq!(fixture.call("GET", "/:api/info", &[("Authorization", &wrong_basic())], b"").status, 429);
    let wrong = |n: u32| format!("AUTH 127.0.0.1 try {n}: wrong PIN");
    let mut lines: Vec<String> = (1..=6).map(wrong).collect();
    lines.extend(["AUTH 127.0.0.1: locked, too many wrong PINs".to_string(), wrong(7)]);
    assert_eq!(auth_lines(&fixture), lines);
}

#[test]
fn a_locked_address_is_refused_at_once_however_long_its_lock() {
    let fixture = guarded();
    lock_for_long(&fixture, || fixture.call("GET", "/:api/info", &[("Authorization", &wrong_basic())], b""));
    // The clock stands still: waiting out the lock hangs.
    let refusals = [
        at_once(|| fixture.call("GET", "/:api/info", &[("Authorization", &wrong_basic())], b"")),
        at_once(|| fixture.call("GET", "/:api/info", &[RIGHT], b"")),
        at_once(|| fixture.call("POST", "/", &[HTML, FORM], b"pin=123456")),
    ];
    for refused in refusals {
        assert_eq!((refused.status, refused.headers["retry-after"].as_str()), (429, LONG_LOCK));
    }
}

#[test]
fn a_repeated_wrong_pin_is_counted_and_logged_once() {
    let fixture = guarded();
    let stale = wrong_basic();
    for _ in 0..20 {
        assert_eq!(fixture.call("PROPFIND", "/", &[("Authorization", &stale), ("Depth", "0")], b"").status, 401);
    }
    assert_eq!(auth_lines(&fixture), ["AUTH 127.0.0.1 try 1: wrong PIN"]);
    assert_eq!(fixture.call("GET", "/:api/info", &[RIGHT], b"").status, 200);
}

#[test]
fn a_browser_with_a_stale_password_gets_the_pin_page() {
    let fixture = guarded();
    let page = fixture.call("GET", "/", &[HTML, ("Authorization", &wrong_basic())], b"");
    assert!(page.status == 401 && !page.headers.contains_key("www-authenticate"), "{:?}", page.headers);
    assert!(page.text().contains("name=\"pin\""), "{}", page.text());
    // Other clients are asked for the password again.
    let dav = fixture.call("PROPFIND", "/", &[("Authorization", &wrong_basic()), ("Depth", "0")], b"");
    assert_eq!((dav.status, dav.headers["www-authenticate"].as_str()), (401, realm().as_str()));
}

#[test]
fn only_the_right_pin_typed_in_the_form_starts_the_count_again() {
    let fixture = guarded();
    let wrong = || fixture.call("GET", "/:api/info", &[("Authorization", &wrong_basic())], b"");
    lock(&fixture);
    pass(&fixture, PIN_FIRST_LOCK);
    signed_in(&fixture, "123456");
    lock(&fixture);
    assert_eq!(wrong().headers["retry-after"], "2");
    pass(&fixture, PIN_FIRST_LOCK);
    // A program's right PIN is let in, and forgives nothing.
    assert_eq!(fixture.call("GET", "/:api/info", &[RIGHT], b"").status, 200);
    assert_eq!(wrong().status, 401);
    assert_eq!(wrong().headers["retry-after"], "4");
}

#[test]
fn each_browser_has_its_own_session_and_signs_out_alone() {
    let fixture = guarded();
    let post = || fixture.call("POST", "/", &[FORM], b"pin=123456");
    let signed = [post(), post()];
    let set = &signed[0].headers["set-cookie"];
    assert!(set.contains("HttpOnly") && set.contains("SameSite=Strict"), "{set}");
    let [first, second] = signed.map(|response| response.headers["set-cookie"].split(';').next().unwrap().to_string());
    assert_ne!(first, second);
    let ended = fixture.call("POST", "/:api/session/end", &[("Cookie", &first)], b"");
    assert_eq!(ended.status, 204);
    let mut cleared: Vec<&str> = ended.cookies.iter().map(|value| value.split(';').next().unwrap()).collect();
    cleared.sort_unstable();
    assert_eq!(cleared, [session_cookie(""), nand_cookie("")]);
    assert!(ended.cookies.iter().all(|value| value.contains("Max-Age=0")), "{:?}", ended.cookies);
    let info = |cookie: &str| fixture.call("GET", "/:api/info", &[("Cookie", cookie)], b"").status;
    assert_eq!((info(&first), info(&second)), (401, 200));
    // Signing out needs no PIN; other sites may not ask.
    assert_eq!(fixture.call("POST", "/:api/session/end", &[], b"").status, 204);
    let other = [("Cookie", second.as_str()), ("Origin", "https://some.example")];
    assert_eq!(fixture.call("POST", "/:api/session/end", &other, b"").status, 403);
    assert_eq!(info(&second), 200);
    // Signing every browser out spends the PIN shown too.
    assert_eq!(fixture.state.signed_in(), 1);
    assert_eq!(fixture.state.sign_out_all(), 1);
    assert_eq!((info(&second), fixture.state.signed_in()), (401, 0));
    assert_eq!(post().status, 401);
    fixture.show_pin("654321");
    assert_eq!(fixture.call("POST", "/", &[FORM], b"pin=654321").status, 303);
}

#[test]
fn the_pin_travels_in_a_posted_body_not_in_the_address() {
    let fixture = guarded();
    let page = fixture.call("GET", "/sub/", &[HTML], b"");
    assert!(page.text().contains("<form method=\"post\">"), "{}", page.text());
    let wrong = fixture.call("POST", "/sub/", &[HTML, FORM], b"pin=000000");
    assert_eq!(wrong.status, 401);
    assert!(
        wrong.text().contains("Wrong PIN")
            && !wrong.cookies.iter().any(|cookie| cookie.starts_with(&session_cookie("")))
    );
    let signed = fixture.call("POST", "/sub/", &[HTML, FORM], b"pin=123456");
    assert_eq!((signed.status, signed.headers["location"].as_str()), (303, "/sub/"));
    let cookie = signed.headers["set-cookie"].split(';').next().unwrap().to_string();
    assert_eq!(fixture.call("GET", "/:api/info", &[("Cookie", &cookie)], b"").status, 200);
    // The page's script gets a cookie and no page.
    let script = fixture.call("POST", "/:api/session", &[FORM], b"pin=123456");
    assert_eq!(script.status, 204);
    assert!(script.headers["set-cookie"].starts_with(&session_cookie("")) && !script.headers.contains_key("location"));
    let refused = fixture.call("POST", "/:api/session", &[FORM], b"pin=000000");
    assert_eq!(refused.status, 401);
    assert!(refused.text().contains("\"error\"") && refused.cookies.is_empty());
    let other = [FORM, ("Origin", "https://some.example")];
    assert_eq!(fixture.call("POST", "/:api/session", &other, b"pin=123456").status, 403);
    assert_eq!(fixture.call("POST", "/:api/session", &[FORM], &[b'1'; 300]).status, 400);
    assert_eq!(auth_lines(&fixture).len(), 2, "{:?}", auth_lines(&fixture));
}

/// Asserts the headers against sniffing and leaked addresses.
fn is_guarded(response: &crate::fixture::Response, what: &str) {
    assert_eq!(response.headers.get("x-content-type-options").map(String::as_str), Some("nosniff"), "{what}");
    assert_eq!(response.headers.get("referrer-policy").map(String::as_str), Some("no-referrer"), "{what}");
}

#[test]
fn pages_carry_a_policy_and_refusals_guard_headers() {
    let fixture = Fixture::configured(
        &Settings { is_pin_enabled: false, is_debug: true, ..Settings::default() },
        HostSystem::default(),
        None,
    );
    for path in ["/", "/:api/debug/speed"] {
        let page = fixture.call("GET", path, &[HTML, ("Accept-Encoding", "gzip")], b"");
        assert_eq!(page.status, 200, "{path}");
        is_guarded(&page, path);
        let policy = &page.headers["content-security-policy"];
        assert!(policy.contains("frame-ancestors 'none'") && policy.contains("default-src 'none'"), "{policy}");
        assert!(policy.contains("script-src 'sha256-") && policy.contains("style-src 'sha256-"), "{policy}");
    }
    let index = fixture.call("GET", "/", &[HTML], b"");
    let (index_policy, page) = (&index.headers["content-security-policy"], String::from_utf8(index.body).unwrap());
    let script = between(&page, "<script>", "</script>");
    assert!(index_policy.contains(&format!("script-src 'sha256-{}'", sha256_base64(script))), "{index_policy}");
    let login = guarded().call("GET", "/", &[HTML], b"");
    assert_eq!(login.status, 401);
    is_guarded(&login, "PIN page");
    let policy = &login.headers["content-security-policy"];
    assert!(policy.contains("script-src 'none'") && policy.contains("form-action 'self'"), "{policy}");
    is_guarded(&fixture.call("GET", "/:api/nothing", &[], b""), "JSON refusal");
    is_guarded(&fixture.call("GET", "/missing.txt", &[], b""), "text refusal");
}

/// The text between `open` and `close`.
fn between<'a>(text: &'a str, open: &str, close: &str) -> &'a str {
    let start = text.find(open).unwrap() + open.len();
    &text[start..start + text[start..].find(close).unwrap()]
}

/// A SHA-256 in base64.
fn sha256_base64(text: &str) -> String {
    use sha2::Digest;
    base64(&sha2::Sha256::digest(text.as_bytes()))
}

#[test]
fn browsers_get_a_pin_page_instead_of_a_prompt() {
    let fixture = Fixture::configured(&Settings::default(), HostSystem::default(), None);
    let html = [("Accept", "text/html,application/xhtml+xml")];
    let page = fixture.call("GET", "/", &html, b"");
    assert_eq!(page.status, 401);
    assert!(!page.headers.contains_key("www-authenticate"));
    assert!(page.text().contains("name=\"pin\"") && !page.text().contains("Wrong PIN"));
    let wrong = fixture.call("POST", "/", &[html[0], FORM], b"pin=000000");
    assert!(wrong.text().contains("Wrong PIN") && !wrong.headers.contains_key("www-authenticate"));
    let stale = fixture.call("GET", "/:api/info", &[("Cookie", &session_cookie("old"))], b"");
    assert_eq!(stale.status, 401);
    assert!(!stale.headers.contains_key("www-authenticate"));
    let dav = fixture.call("PROPFIND", "/", &[("Depth", "1")], b"");
    assert_eq!(dav.headers["www-authenticate"], realm());
    assert!(fixture.call("GET", "/", &[], b"").headers.contains_key("www-authenticate"));
    fixture.state.edit_settings(|settings| settings.has_web_page = false);
    assert!(fixture.call("GET", "/", &html, b"").headers.contains_key("www-authenticate"));
}

#[test]
fn requests_another_site_started_are_refused() {
    let fixture = Fixture::new();
    fixture.call("PUT", "/a.txt", &[], b"kept");
    // A name an outsider can point at the console.
    let rebound = fixture.call("GET", "/:api/ls?path=/", &[("Host", "some.example")], b"");
    assert_eq!(rebound.status, 421, "{}", rebound.text());
    for host in ["192.168.1.20", "kgb.local:8080", "localhost", "[::1]:80"] {
        assert_eq!(fixture.call("GET", "/:api/info", &[("Host", host)], b"").status, 200, "{host}");
    }
    // A form or script on another site.
    let own = [("Host", "192.168.1.20"), ("Origin", "http://192.168.1.20")];
    let other = [("Host", "192.168.1.20"), ("Origin", "https://some.example")];
    assert_eq!(fixture.call("POST", "/:api/cancel", &own, b"").status, 200);
    assert_eq!(fixture.call("POST", "/:api/cancel", &other, b"").status, 403);
    assert_eq!(fixture.call("DELETE", "/a.txt", &other, b"").status, 403);
    assert_eq!(fixture.call("DELETE", "/a.txt", &[("Origin", "null")], b"").status, 403);
    // A link, an image or a frame on another site.
    let image = [("Sec-Fetch-Site", "cross-site"), ("Sec-Fetch-Mode", "no-cors")];
    let link = [("Sec-Fetch-Site", "cross-site"), ("Sec-Fetch-Mode", "navigate")];
    assert_eq!(fixture.call("GET", "/:api/tree?path=/", &image, b"").status, 403);
    assert_eq!(fixture.call("GET", "/:api/tree?path=/", &link, b"").status, 403);
    assert_eq!(fixture.call("GET", "/a.txt", &image, b"").status, 403);
    let ticket = format!("/?ticket={}", "0".repeat(32));
    assert_eq!(fixture.call("GET", &ticket, &link, b"").status, 403);
    assert_eq!(fixture.call("GET", "/a.txt", &link, b"").body, b"kept");
    let own_page = [("Sec-Fetch-Site", "same-origin"), ("Sec-Fetch-Mode", "cors")];
    assert_eq!(fixture.call("GET", "/:api/ls?path=/", &own_page, b"").status, 200);
    assert_eq!(fixture.call("GET", "/a.txt", &[], b"").body, b"kept");
}
