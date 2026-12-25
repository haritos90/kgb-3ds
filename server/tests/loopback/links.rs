//! Links sent to install: guard, sign-in and each verdict.

use std::sync::Arc;
use std::time::Duration;

use server::config::Settings;
use server::host::{HostSystem, Site, Sites};
use server::install::link::{MOST_LINKS, MOST_LINKS_BODY};
use server::state::Unfinished;

use crate::fixture::{Fixture, cia, session_cookie, wait_until, wrong_basic};

const TITLE: u64 = 0x0004_0000_00AB_C000;
const LINK: &str = "http://192.168.1.20/files/app.cia";
/// `user:123456`, as any script or Shortcut sends it.
const RIGHT: (&str, &str) = ("Authorization", "Basic dXNlcjoxMjM0NTY=");
const TEXT: (&str, &str) = ("Content-Type", "text/plain");
const FORM: (&str, &str) = ("Content-Type", "application/x-www-form-urlencoded");
const OWN_HOST: (&str, &str) = ("Host", "192.168.1.30");

/// A console behind the PIN, and the links' site.
fn guarded() -> (Fixture, Arc<Sites>) {
    let system = HostSystem::default();
    let sites = system.sites.clone();
    sites.serve(LINK, Site::Body { bytes: cia(TITLE, 0x400), length: None });
    let settings = Settings::default();
    (Fixture::configured(&settings, system, None), sites)
}

fn installed(fixture: &Fixture, count: u32) {
    wait_until(|| fixture.state.installs_ok() >= count && !fixture.state.is_installing());
}

#[test]
fn links_need_the_pin_as_every_change_does() {
    let (fixture, sites) = guarded();
    let refused = fixture.call("POST", "/:api/install", &[TEXT], LINK.as_bytes());
    assert_eq!(refused.status, 401, "{}", refused.text());
    let wrong = fixture.call("POST", "/:api/install", &[TEXT, ("Authorization", &wrong_basic())], LINK.as_bytes());
    assert_eq!(wrong.status, 401);
    let tries: Vec<String> = fixture.logged().into_iter().filter(|line| line.starts_with("AUTH ")).collect();
    assert_eq!(tries, ["AUTH 127.0.0.1 try 1: wrong PIN"]);
    assert!(sites.asked().is_empty());
    let accepted = fixture.call("POST", "/:api/install", &[TEXT, RIGHT], LINK.as_bytes());
    assert_eq!(accepted.status, 202, "{}", accepted.text());
    assert_eq!(accepted.text(), format!("{{\"queued\":1,\"links\":[{{\"link\":\"{LINK}\",\"queued\":true}}]}}"));
    installed(&fixture, 1);
    assert_eq!(sites.asked(), [LINK]);
}

#[test]
fn the_page_signs_in_with_its_cookie_and_its_own_origin() {
    let (fixture, _) = guarded();
    let signed = fixture.call("POST", "/", &[FORM], b"pin=123456");
    let cookie = signed.headers["set-cookie"].split(';').next().unwrap().to_string();
    assert!(cookie.starts_with(&session_cookie("")));
    let page = [
        TEXT,
        OWN_HOST,
        ("Origin", "http://192.168.1.30"),
        ("Cookie", &cookie),
        ("X-Requested-With", "XMLHttpRequest"),
    ];
    assert_eq!(fixture.call("POST", "/:api/install", &page, LINK.as_bytes()).status, 202);
    installed(&fixture, 1);
}

#[test]
fn another_sites_form_is_refused_before_any_fetch() {
    let (fixture, sites) = guarded();
    let other = [OWN_HOST, ("Origin", "https://some.example"), RIGHT];
    let body = format!("url={LINK}");
    for kind in [TEXT, FORM] {
        let refused = fixture.call("POST", "/:api/install", &[other[0], other[1], other[2], kind], body.as_bytes());
        assert_eq!(refused.status, 403, "{}", refused.text());
        assert!(refused.text().contains("cross_site"));
    }
    let foreign = [OWN_HOST, ("Sec-Fetch-Site", "cross-site"), ("Sec-Fetch-Mode", "navigate"), RIGHT, FORM];
    assert_eq!(fixture.call("POST", "/:api/install", &foreign, body.as_bytes()).status, 403);
    let rebound = [("Host", "files.example.com"), RIGHT, TEXT];
    assert_eq!(fixture.call("POST", "/:api/install", &rebound, LINK.as_bytes()).status, 421);
    assert!(sites.asked().is_empty());
    assert_eq!(fixture.state.installs_ok() + fixture.state.installs_failed(), 0);
}

#[test]
fn a_script_or_shortcut_sends_links_in_the_query_a_form_or_lines() {
    let (fixture, sites) = guarded();
    let encoded = LINK.replace(':', "%3A").replace('/', "%2F");
    let by_query = fixture.call("POST", &format!("/:api/install?url={encoded}"), &[RIGHT], b"");
    assert_eq!(by_query.status, 202, "{}", by_query.text());
    installed(&fixture, 1);
    let form = format!("url={encoded}&other=x&url={encoded}");
    let by_form = fixture.call("POST", "/:api/install", &[RIGHT, FORM], form.as_bytes());
    assert!(by_form.text().starts_with("{\"queued\":2,"), "{}", by_form.text());
    installed(&fixture, 3);
    let lines = format!("{LINK}\r\n\r\n{LINK}\n");
    let by_lines = fixture.call("POST", "/:api/install", &[RIGHT, TEXT], lines.as_bytes());
    assert!(by_lines.text().starts_with("{\"queued\":2,"), "{}", by_lines.text());
    installed(&fixture, 5);
    assert_eq!(sites.asked().len(), 5);
}

#[test]
fn bad_links_are_refused_one_by_one() {
    let (fixture, sites) = guarded();
    let body =
        format!("ftp://files.example.com/a.cia\nhttp://127.0.0.1/b.cia\nhttp://user:pin@files.example.com/c\n{LINK}");
    let mixed = fixture.call("POST", "/:api/install", &[RIGHT, TEXT], body.as_bytes());
    assert_eq!(mixed.status, 202, "{}", mixed.text());
    let text = mixed.text();
    assert!(text.starts_with("{\"queued\":1,"), "{text}");
    for code in ["\"code\":\"link_unsupported\"", "\"code\":\"link_to_console\"", "\"code\":\"link_credentials\""] {
        assert!(text.contains(code), "{code} in {text}");
    }
    assert!(text.contains("\"error\":\"Link is not http or https\",\"fix\":\"Check the link\""), "{text}");
    assert!(text.contains("\"link\":\"http://files.example.com/c\""), "{text}");
    assert!(!text.contains("user:pin"), "{text}");
    installed(&fixture, 1);
    let all_bad = fixture.call("POST", "/:api/install", &[RIGHT, TEXT], b"ftp://files.example.com/a.cia");
    assert_eq!(all_bad.status, 400);
    assert!(
        all_bad.text().contains("\"queued\":0,")
            && all_bad.text().ends_with(
                "\"code\":\"link_unsupported\",\"error\":\"Link is not http or https\",\"fix\":\"Check the link\"}"
            ),
        "{}",
        all_bad.text()
    );
    let empty = fixture.call("POST", "/:api/install", &[RIGHT, TEXT], b" \n ");
    assert!(empty.status == 400 && empty.text().contains("missing_link"), "{}", empty.text());
    let many = vec![LINK; MOST_LINKS + 1].join("\n");
    let too_many = fixture.call("POST", "/:api/install", &[RIGHT, TEXT], many.as_bytes());
    assert!(too_many.status == 400 && too_many.text().contains("too_many_links"), "{}", too_many.text());
    let huge = vec![b'\n'; MOST_LINKS_BODY + 1];
    let too_big = fixture.call("POST", "/:api/install", &[RIGHT, TEXT], &huge);
    assert!(too_big.status == 400 && too_big.text().contains("too_many_links"), "{}", too_big.text());
    assert_eq!(sites.asked(), [LINK]);
}

#[test]
fn credentials_stay_out_of_install_log_and_activity_answers() {
    let (fixture, sites) = guarded();
    let direct = "http://direct-user:direct-pass@files.example.com/direct.cia?token=direct-query";
    let refused = fixture.call("POST", "/:api/install", &[RIGHT, TEXT], direct.as_bytes());
    assert_eq!(refused.status, 400, "{}", refused.text());
    assert!(refused.text().contains("\"link\":\"http://files.example.com/direct.cia\""), "{}", refused.text());
    assert!(refused.text().contains("\"code\":\"link_credentials\""), "{}", refused.text());

    let redirected = "http://redirect-user:redirect-pass@files.example.com/redirected.cia?token=redirect-query";
    sites.serve(LINK, Site::Moved(redirected.into()));
    let accepted = fixture.call("POST", "/:api/install", &[RIGHT, TEXT], LINK.as_bytes());
    assert_eq!(accepted.status, 202, "{}", accepted.text());
    wait_until(|| fixture.state.installs_failed() == 1 && !fixture.state.is_installing());
    let transfers = fixture.call("GET", "/:api/transfers", &[RIGHT], b"");
    let recent = fixture.call("GET", "/:api/recent", &[RIGHT], b"");
    let log = fixture.call("GET", "/:api/log", &[RIGHT], b"");
    let answers = [refused.text(), accepted.text(), transfers.text(), recent.text(), log.text()].join("\n");
    for secret in ["direct-user", "direct-pass", "direct-query", "redirect-user", "redirect-pass", "redirect-query"] {
        assert!(!answers.contains(secret), "{secret} in {answers}");
    }
    assert!(recent.text().contains("http://files.example.com/redirected.cia"), "{}", recent.text());
    assert!(recent.text().contains("\"code\":\"link_credentials\""), "{}", recent.text());
    assert!(log.text().contains("http://files.example.com/redirected.cia"), "{}", log.text());
    assert_eq!(sites.asked(), [LINK]);
}

#[test]
fn a_mistyped_link_hides_its_password_from_every_answer() {
    let (fixture, sites) = guarded();
    let links = [
        "https://user:left/right@files.example.com/a.cia",
        "https:/user:leftright@files.example.com/a.cia",
        "https://user:left?right@files.example.com/a.cia",
        "https://user:left#right@files.example.com/a.cia",
        "https//user:left/right@files.example.com",
        "https://user:80/right@files.example.com",
        "https://left/right@files.example.com",
        "https://left/right@files.example.com/b.cia",
    ];
    // A part nobody asked for, so its answer is refused.
    let wire = b"HTTP/1.1 206 \r\nContent-Length: 4\r\n\r\nnope".to_vec();
    sites.serve(links[7], Site::Dripped { wire, every: Duration::ZERO });
    let sent = fixture.call("POST", "/:api/install", &[RIGHT, TEXT], links.join("\n").as_bytes());
    assert_eq!(sent.status, 202, "{}", sent.text());
    wait_until(|| fixture.state.installs_failed() == 4 && !fixture.state.is_installing());
    let moved = "https://user:left/right@files.example.com/moved.cia";
    sites.serve(LINK, Site::Moved(moved.into()));
    fixture.call("POST", "/:api/install", &[RIGHT, TEXT], LINK.as_bytes());
    wait_until(|| fixture.state.installs_failed() == 5 && !fixture.state.is_installing());
    let read = |what: &str| fixture.call("GET", &format!("/:api/{what}"), &[RIGHT], b"").text().to_string();
    let answers = [sent.text(), &read("transfers"), &read("recent"), &read("log")].join("\n");
    for part in ["left", "right"] {
        assert!(!answers.contains(part), "{part} in {answers}");
    }
    assert!(answers.contains("\"link\":\"https://***@files.example.com/a.cia\""), "{answers}");
    assert!(answers.contains("QUEUE http://***@files.example.com and 3 more"), "{answers}");
    for status in [404, 206] {
        assert!(answers.contains(&format!("*** answered an error ({status})")), "{answers}");
    }
    assert!(read("recent").contains("\"name\":\"***@files.example.com\""), "{}", read("recent"));
    assert!(read("recent").contains("https://***@files.example.com/moved.cia"), "{}", read("recent"));
    let link = links[5].to_string();
    let kept = Unfinished { id: "A1".into(), full: None, link, name: "a".into(), held: 1, total: 2, size: 2 };
    fixture.state.list_unfinished(kept);
    let kept = read("downloads");
    assert!(kept.contains("\"link\":\"https://***@files.example.com\"") && !kept.contains("right"), "{kept}");
    // What is asked for stays as it was sent.
    assert_eq!(sites.asked(), [&format!("http://{}", links[4]), links[5], links[6], links[7], LINK]);
}

#[test]
fn links_past_the_waiting_bound_are_refused_whole() {
    let (fixture, sites) = guarded();
    let held = "http://192.168.1.20/held.3dsx";
    let mut program = b"3DSX".to_vec();
    program.resize(0x4000, 0);
    sites.serve(held, Site::Paused { bytes: program, at: 0x1000, go: Arc::default() });
    let first = fixture.call("POST", "/:api/install", &[RIGHT, TEXT], held.as_bytes());
    assert_eq!(first.status, 202, "{}", first.text());
    let full = vec![LINK; MOST_LINKS].join("\n");
    let refused = fixture.call("POST", "/:api/install", &[RIGHT, TEXT], full.as_bytes());
    assert_eq!(refused.status, 409, "{}", refused.text());
    let wanted =
        "\"code\":\"links_waiting\",\"error\":\"Too many links waiting\",\"fix\":\"Wait until some links end\"}";
    assert!(refused.text().ends_with(wanted), "{}", refused.text());
    let room = vec![LINK; MOST_LINKS - 1].join("\n");
    assert_eq!(fixture.call("POST", "/:api/install", &[RIGHT, TEXT], room.as_bytes()).status, 202);
    assert_eq!(fixture.state.transfers().len(), MOST_LINKS);
    fixture.state.cancel_all();
    wait_until(|| !fixture.state.is_installing());
}

/// A console with the PIN off, and the links' site.
fn open() -> (Fixture, Arc<Sites>) {
    let system = HostSystem::default();
    let sites = system.sites.clone();
    sites.serve(LINK, Site::Body { bytes: cia(TITLE, 0x400), length: None });
    (Fixture::configured(&Settings { is_pin_enabled: false, ..Settings::default() }, system, None), sites)
}

#[test]
fn with_the_pin_off_other_sites_still_send_no_links() {
    let (fixture, sites) = open();
    let others = [
        vec![OWN_HOST, ("Origin", "null"), TEXT],
        vec![OWN_HOST, ("Origin", "http://192.168.1.30:8080"), TEXT],
        vec![OWN_HOST, ("Sec-Fetch-Site", "same-site"), ("Sec-Fetch-Mode", "no-cors"), TEXT],
        vec![OWN_HOST, ("Sec-Fetch-Site", "cross-site"), ("Sec-Fetch-Mode", "navigate"), TEXT],
        vec![("Host", "kgb.local.files.example.com"), TEXT],
    ];
    for other in others {
        let refused = fixture.call("POST", "/:api/install", &other, LINK.as_bytes());
        assert!(matches!(refused.status, 403 | 421), "{other:?}: {} {}", refused.status, refused.text());
    }
    assert!(sites.asked().is_empty());
    // As curl sends: neither Origin nor Sec-Fetch headers.
    let bare = fixture.call("POST", "/:api/install", &[OWN_HOST, TEXT], LINK.as_bytes());
    assert_eq!(bare.status, 202, "{}", bare.text());
    installed(&fixture, 1);
    assert_eq!(sites.asked(), [LINK]);
}

#[test]
fn a_path_still_names_a_file_on_the_card_and_fetches_nothing() {
    let (fixture, sites) = guarded();
    let encoded = LINK.replace(':', "%3A").replace('/', "%2F");
    let both = format!("/:api/install?path=/apps/none.cia&url={encoded}");
    let both = fixture.call("POST", &both, &[RIGHT, TEXT], LINK.as_bytes());
    assert_eq!(both.status, 404, "{}", both.text());
    let empty_path = fixture.call("POST", &format!("/:api/install?path=&url={encoded}"), &[RIGHT, TEXT], b"");
    assert_ne!(empty_path.status, 202, "{}", empty_path.text());
    let octets = ("Content-Type", "application/octet-stream");
    let small = fixture.call("POST", "/:api/install", &[RIGHT, octets], &cia(TITLE, 0x400));
    assert_eq!(small.status, 400, "a package without a path reads as links: {}", small.text());
    let large = fixture.call("POST", "/:api/install", &[RIGHT, octets], &cia(TITLE, MOST_LINKS_BODY));
    assert!(large.status == 400 && large.text().contains("too_many_links"), "{}", large.text());
    assert!(sites.asked().is_empty());
}
