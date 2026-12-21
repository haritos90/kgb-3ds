//! The link's one-time ticket, in place of the PIN.

use std::time::{Duration, Instant};

use server::config::Settings;
use server::host::HostSystem;
use server::period::LINK_TICKET_LIFE;
use server::state::SignInLink;

use crate::fixture::{Fixture, Response, nand_cookie, session_cookie, wrong_pin};
use crate::nand;

pub(crate) const URL: &str = "http://192.168.1.20";
pub(crate) const HTML: (&str, &str) = ("Accept", "text/html,application/xhtml+xml");
pub(crate) const FORM: (&str, &str) = ("Content-Type", "application/x-www-form-urlencoded");

pub(crate) fn guarded() -> Fixture {
    Fixture::configured(&Settings::default(), HostSystem::default(), None)
}

/// A guarded console whose log holds every line.
pub(crate) fn debugging() -> Fixture {
    let settings = Settings { is_debug: true, ..Settings::default() };
    Fixture::configured(&settings, HostSystem::default(), None)
}

/// A link made from the draw `fill`, as of `now`.
pub(crate) fn made(fixture: &Fixture, fill: u8, now: Instant) -> SignInLink {
    let draw = |bytes: &mut [u8]| {
        bytes.fill(fill);
        Ok(())
    };
    fixture.state.sign_in_link(URL, draw, now).unwrap()
}

/// What a phone asks for: the link without its address.
pub(crate) fn path(link: &SignInLink) -> &str {
    link.address().strip_prefix(URL).unwrap()
}

pub(crate) fn open(fixture: &Fixture, path: &str) -> Response {
    fixture.call("GET", path, &[HTML], b"")
}

pub(crate) fn cookie_of(response: &Response) -> String {
    response.headers["set-cookie"].split(';').next().unwrap().to_string()
}

pub(crate) fn auth_lines(fixture: &Fixture) -> Vec<String> {
    fixture.logged().into_iter().filter(|line| line.starts_with("AUTH ")).collect()
}

/// Whether two answers match, but for the clock.
pub(crate) fn is_same(first: &Response, second: &Response) -> bool {
    let without_date = |response: &Response| {
        let mut headers = response.headers.clone();
        headers.remove("date");
        headers
    };
    first.status == second.status && without_date(first) == without_date(second) && first.body == second.body
}

/// The ticket as the unknown that no draw made.
pub(crate) fn unknown() -> String {
    format!("/?ticket={}", "7e".repeat(16))
}

#[test]
fn a_good_ticket_signs_in_and_the_redirect_drops_it_from_the_address() {
    let fixture = guarded();
    let link = made(&fixture, 1, Instant::now());
    assert!(link.address().starts_with(&format!("{URL}/?ticket=")) && !link.address().contains("123456"));
    let ticket = link.address().rsplit('=').next().unwrap();
    assert_eq!(ticket.len(), 32);
    assert!(ticket.bytes().all(|byte| byte.is_ascii_hexdigit()));
    let signed = open(&fixture, path(&link));
    assert_eq!((signed.status, signed.headers["location"].as_str()), (303, "/"));
    assert_eq!(signed.headers["cache-control"], "no-store");
    assert!(signed.body.is_empty() && !signed.headers.values().any(|value| value.contains(ticket)));
    let set = &signed.headers["set-cookie"];
    assert!(set.contains("HttpOnly") && set.contains("SameSite=Strict") && signed.cookies.len() == 1, "{set}");
    let cookie = cookie_of(&signed);
    assert!(cookie.starts_with(&session_cookie("")) && cookie.len() > 30 && !cookie.contains(ticket));
    let info = fixture.call("GET", "/:api/info", &[("Cookie", &format!("theme=dark; {cookie}"))], b"");
    assert_eq!(info.status, 200);
    assert_eq!(fixture.call("GET", "/:api/info", &[], b"").status, 401);
    assert_eq!(fixture.call("GET", "/:api/info", &[("Cookie", &session_cookie("forged"))], b"").status, 401);
    assert!(auth_lines(&fixture).is_empty());
    fixture.state.sign_out_all();
    assert_eq!(fixture.call("GET", "/:api/info", &[("Cookie", &cookie)], b"").status, 401);
}

#[test]
fn a_ticket_never_opens_nand() {
    let settings = Settings { is_pin_enabled: true, ..nand::open() };
    let fixture = Fixture::configured(&settings, HostSystem::default(), None);
    let signed = open(&fixture, path(&made(&fixture, 2, Instant::now())));
    assert_eq!(signed.status, 303);
    let cookie = cookie_of(&signed);
    assert!(cookie.starts_with(&session_cookie("")) && !cookie.starts_with(&nand_cookie("")));
    assert_eq!(fixture.call("GET", "/a.txt", &[("Cookie", &cookie)], b"").status, 404);
    assert_eq!(fixture.call("GET", nand::KEY, &[("Cookie", &cookie)], b"").status, 401);
}

#[test]
fn used_expired_and_unknown_tickets_answer_alike_and_say_nothing_else() {
    let fixture = debugging();
    let used = made(&fixture, 3, Instant::now());
    assert_eq!(open(&fixture, path(&used)).status, 303);
    let mut asked = vec![path(&used).to_string(), unknown()];
    // A machine started minutes ago has no such past.
    if let Some(long_ago) = Instant::now().checked_sub(LINK_TICKET_LIFE + Duration::from_secs(1)) {
        asked.push(path(&made(&fixture, 4, long_ago)).to_string());
    }
    let answers: Vec<Response> = asked.iter().map(|path| open(&fixture, path)).collect();
    let plain = open(&fixture, "/");
    for answer in &answers {
        assert_eq!(answer.status, 401);
        assert!(answer.cookies.is_empty() && !answer.headers.contains_key("location"));
        assert!(answer.text().contains("name=\"pin\"") && !answer.text().contains("Wrong PIN"));
    }
    assert!(answers[1..].iter().all(|answer| is_same(answer, &answers[0])));
    // The page a stranger meets at the plain address.
    assert!(is_same(&plain, &answers[0]) && plain.status == 401);
    // One line a window: not a wrong PIN, no ticket.
    assert_eq!(auth_lines(&fixture), ["AUTH 127.0.0.1: link not accepted"]);
}

#[test]
fn badly_made_tickets_are_unknown_ones_and_leave_a_live_one_alone() {
    let ticket = "ab".repeat(16);
    let wrong = [
        "/?ticket=".to_string(),
        "/?ticket".to_string(),
        format!("/?ticket={}", &ticket[1..]),
        format!("/?ticket={ticket}0"),
        format!("/?ticket={}", ticket.to_uppercase()),
        format!("/?ticket=%20{ticket}"),
        format!("/?ticket={}", "0".repeat(300)),
    ];
    let baseline = open(&guarded(), &unknown());
    assert_eq!(baseline.status, 401);
    for asked in &wrong {
        let fixture = guarded();
        let live = made(&fixture, 0xab, Instant::now());
        assert!(live.address().ends_with(&ticket));
        assert!(is_same(&open(&fixture, asked), &baseline), "{asked}");
        assert_eq!(open(&fixture, path(&live)).status, 303, "{asked}");
    }
}

#[test]
fn wrong_tickets_use_none_of_the_wrong_pin_budget() {
    let fixture = debugging();
    let good = made(&fixture, 0xaa, Instant::now());
    for n in 1..=40u8 {
        let answer = open(&fixture, &format!("/?ticket={}", format!("{n:02x}").repeat(16)));
        assert_eq!(answer.status, 401, "{n}");
    }
    assert_eq!(auth_lines(&fixture).len(), 1);
    assert!(auth_lines(&fixture).iter().all(|line| !line.contains("wrong PIN") && !line.contains("locked")));
    // The right PIN and the good ticket both still work.
    assert_eq!(fixture.call("POST", "/", &[HTML, FORM], b"pin=123456").status, 303);
    assert_eq!(open(&fixture, path(&good)).status, 303);
    // The first wrong PIN after them is the first.
    let wrong = format!("pin={}", wrong_pin());
    assert_eq!(fixture.call("POST", "/", &[HTML, FORM], wrong.as_bytes()).status, 401);
    assert_eq!(auth_lines(&fixture).last().unwrap(), "AUTH 127.0.0.1 try 1: wrong PIN");
}

#[test]
fn only_a_browser_opening_the_root_spends_a_ticket() {
    let fixture = guarded();
    let link = made(&fixture, 7, Instant::now());
    let asked = path(&link);
    let ticket = asked.strip_prefix("/").unwrap();
    // These spend nothing: HEAD, other pages, forms, other sites.
    assert_eq!(fixture.call("HEAD", asked, &[HTML], b"").status, 401);
    assert_eq!(open(&fixture, &format!("/sub/{ticket}")).status, 401);
    assert_eq!(open(&fixture, &format!("//{ticket}")).status, 401);
    assert_eq!(fixture.call("POST", asked, &[HTML, FORM], b"").status, 401);
    let other = [("Sec-Fetch-Site", "cross-site"), ("Sec-Fetch-Mode", "navigate")];
    assert_eq!(fixture.call("GET", asked, &other, b"").status, 403);
    let wrong_host = [("Host", "some.example")];
    assert_eq!(fixture.call("GET", asked, &wrong_host, b"").status, 421);
    assert!(auth_lines(&fixture).is_empty(), "{:?}", auth_lines(&fixture));
    // Other query parts do not matter.
    let signed = open(&fixture, &format!("{asked}&a=b/c"));
    assert_eq!((signed.status, signed.headers["location"].as_str()), (303, "/"));
}

#[test]
fn only_a_few_tickets_live_and_the_newest_stays() {
    let fixture = guarded();
    let links: Vec<SignInLink> = (1..=20).map(|fill| made(&fixture, fill, Instant::now())).collect();
    assert_eq!(open(&fixture, path(&links[0])).status, 401);
    assert_eq!(open(&fixture, path(links.last().unwrap())).status, 303);
    assert!(links.iter().any(|link| fixture.state.link_left(link, Instant::now()).is_some()));
    let alive = links.iter().filter(|link| fixture.state.link_left(link, Instant::now()).is_some()).count();
    assert!((1..=4).contains(&alive), "{alive} tickets live");
}

#[test]
fn no_pin_in_any_address_signs_in() {
    let settings = Settings { is_pin_enabled: true, ..nand::open() };
    let fixture = Fixture::configured(&settings, HostSystem::default(), None);
    for asked in ["/?pin=123456", "/?nand_pin=246810", "/sub/?pin=123456", "/?pin=123456&nand_pin=246810"] {
        let answer = open(&fixture, asked);
        assert!(answer.status == 401 && answer.cookies.is_empty(), "{asked}: {}", answer.status);
        assert!(!answer.text().contains("Wrong PIN") && !answer.headers.contains_key("location"), "{asked}");
        assert_eq!(fixture.call("GET", asked, &[], b"").status, 401, "{asked}");
    }
    // Nothing was read, so nothing was guessed.
    assert!(auth_lines(&fixture).is_empty());
    let signed = fixture.call("POST", "/?pin=000000", &[HTML, FORM], b"pin=123456");
    assert_eq!((signed.status, signed.headers["location"].as_str()), (303, "/"));
}

#[test]
fn without_a_pin_the_link_is_the_plain_address() {
    let fixture = Fixture::new();
    let link = made(&fixture, 8, Instant::now());
    assert_eq!(link.address(), format!("{URL}/"));
    assert_eq!(fixture.state.link_left(&link, Instant::now()), Some(Duration::MAX));
    // A stale ticket just opens the plain address.
    let answer = open(&fixture, &unknown());
    assert_eq!((answer.status, answer.headers["location"].as_str()), (303, "/"));
    assert!(answer.cookies.is_empty() && auth_lines(&fixture).is_empty());
    assert_eq!(open(&fixture, "/").status, 200);
    fixture.state.edit_settings(|settings| settings.is_pin_enabled = true);
    assert_eq!(fixture.state.link_left(&link, Instant::now()), None);
}

#[test]
fn a_ticket_ends_when_every_browser_is_signed_out() {
    let fixture = guarded();
    let link = made(&fixture, 9, Instant::now());
    assert!(fixture.state.link_left(&link, Instant::now()).is_some_and(|left| left <= LINK_TICKET_LIFE));
    fixture.state.sign_out_all();
    assert_eq!(fixture.state.link_left(&link, Instant::now()), None);
    assert_eq!(open(&fixture, path(&link)).status, 401);
}
