//! Strangers, other sites and races against a link's ticket.

use std::sync::{Arc, Barrier};
use std::time::Instant;

use server::config::{Pin, Settings};
use server::host::HostSystem;
use server::state::SignInLink;

use crate::fixture::{Client, Fixture, wrong_pin};
use crate::nand;
use crate::tickets::{FORM, HTML, auth_lines, cookie_of, debugging, guarded, is_same, made, open, path, unknown};

/// What a foreign image sends: no Origin, no Sec-Fetch.
const IMAGE: [(&str, &str); 2] =
    [("Accept", "image/avif,image/webp,image/apng,*/*;q=0.8"), ("Referer", "http://some.example/")];
const RACERS: usize = 12;

fn info(fixture: &Fixture, cookie: &str) -> u16 {
    fixture.call("GET", "/:api/info", &[("Cookie", cookie)], b"").status
}

fn form(fixture: &Fixture, pin: &str) -> u16 {
    fixture.call("POST", "/", &[HTML, FORM], format!("pin={pin}").as_bytes()).status
}

/// A ticket no draw made, one for each `n`.
fn guess(n: u8) -> String {
    format!("/?ticket={}", format!("{n:02x}").repeat(16))
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn twelve_requests_at_once_with_one_ticket_sign_in_once() {
    let fixture = guarded();
    let port = fixture.server.port();
    for round in 1..=10u8 {
        let asked = path(&made(&fixture, round, Instant::now())).to_string();
        let gate = Arc::new(Barrier::new(RACERS));
        let racers: Vec<_> = (0..RACERS)
            .map(|_| {
                let (gate, asked) = (gate.clone(), asked.clone());
                std::thread::spawn(move || {
                    let mut client = Client::new(port);
                    gate.wait();
                    let answer = client.request("GET", &asked, &[HTML], b"");
                    (answer.status, answer.cookies.len())
                })
            })
            .collect();
        let answers: Vec<(u16, usize)> = racers.into_iter().map(|racer| racer.join().unwrap()).collect();
        let signed = answers.iter().filter(|&&(status, cookies)| status == 303 && cookies == 1).count();
        // A busy server turns some away; none sign in.
        let turned = answers.iter().filter(|&&(status, cookies)| matches!(status, 401 | 503) && cookies == 0).count();
        assert_eq!((signed, turned), (1, RACERS - 1), "round {round}: {answers:?}");
    }
}

#[test]
fn a_page_on_another_site_cannot_lock_the_user_out() {
    let fixture = debugging();
    let good = made(&fixture, 0xaa, Instant::now());
    let page = [HTML, ("Referer", "http://some.example/")];
    for n in 1..=40u8 {
        assert_eq!(fixture.call("GET", &guess(n), &IMAGE, b"").status, 401, "{n}");
        assert_eq!(fixture.call("GET", &guess(n), &page, b"").status, 401, "{n}");
    }
    // Written once a window for one address.
    let lines = auth_lines(&fixture);
    assert_eq!(lines, ["AUTH 127.0.0.1: link not accepted"]);
    // The user's own browser, from the same address.
    assert_eq!(form(&fixture, "123456"), 303);
    assert_eq!(open(&fixture, path(&good)).status, 303);
    // The count starts at the first wrong PIN.
    assert_eq!(form(&fixture, &wrong_pin()), 401);
    assert_eq!(auth_lines(&fixture).last().unwrap(), "AUTH 127.0.0.1 try 1: wrong PIN");
}

#[test]
fn a_good_ticket_signs_in_while_the_address_is_locked() {
    let fixture = debugging();
    let (good, spare) = (made(&fixture, 0xaa, Instant::now()), made(&fixture, 0xbb, Instant::now()));
    assert!((0..6).all(|_| form(&fixture, &wrong_pin()) == 401));
    let locked = fixture.call("POST", "/", &[HTML, FORM], format!("pin={}", wrong_pin()).as_bytes());
    assert_eq!((locked.status, locked.headers["retry-after"].as_str()), (429, "2"), "{}", locked.text());
    assert_eq!(form(&fixture, "123456"), 429);
    // A bad ticket gets the stranger's page, not 429.
    let stranger = open(&fixture, "/");
    assert_eq!(stranger.status, 401);
    for bad in [unknown(), guess(9), format!("{}0", path(&spare))] {
        assert!(is_same(&open(&fixture, &bad), &stranger), "{bad}");
    }
    // Only the link's own request reads tickets.
    let asked = path(&good);
    let ticket = asked.strip_prefix("/").unwrap();
    assert_eq!(fixture.call("HEAD", asked, &[HTML], b"").status, 401);
    assert_eq!(open(&fixture, &format!("/sub/{ticket}")).status, 401);
    assert_eq!(fixture.call("POST", asked, &[HTML, FORM], b"").status, 401);
    assert_eq!(fixture.call("GET", "/:api/info", &[], b"").status, 401);
    let basic = format!("Basic {}", crate::fixture::base64(b"x:123456"));
    assert_eq!(fixture.call("GET", "/:api/info", &[("Authorization", &basic)], b"").status, 429);
    // The ticket signs in: the refusals spent none.
    let signed = open(&fixture, asked);
    assert_eq!((signed.status, signed.cookies.len()), (303, 1));
    assert_eq!(info(&fixture, &cookie_of(&signed)), 200);
    // Like the right PIN, it ends the address's lock.
    assert_eq!(form(&fixture, "123456"), 303);
    assert!(fixture.logged().iter().all(|line| !line.contains(ticket)));
}

#[test]
fn a_good_ticket_does_not_end_the_lock_on_the_pin_while_nand_has_its_own() {
    let settings = Settings { is_pin_enabled: true, ..nand::open() };
    let fixture = Fixture::configured(&settings, HostSystem::default(), None);
    let good = made(&fixture, 0xaa, Instant::now());
    assert!((0..7).all(|_| form(&fixture, &wrong_pin()) != 303));
    assert_eq!(form(&fixture, "123456"), 429);
    let signed = open(&fixture, path(&good));
    assert_eq!((signed.status, signed.cookies.len()), (303, 1));
    assert_eq!(info(&fixture, &cookie_of(&signed)), 200);
    // The PIN stays held back: the lock guards guesses.
    assert_eq!(form(&fixture, "123456"), 429);
}

#[test]
fn a_ticket_dies_when_the_pin_is_switched_off_and_on() {
    let fixture = guarded();
    let link = made(&fixture, 0x42, Instant::now());
    fixture.state.edit_settings(|settings| settings.is_pin_enabled = false);
    let free = open(&fixture, path(&link));
    assert!(free.status == 303 && free.cookies.is_empty());
    fixture.state.edit_settings(|settings| settings.is_pin_enabled = true);
    let back = open(&fixture, path(&link));
    assert_eq!((back.status, back.cookies.len()), (401, 0));
    assert_eq!(fixture.state.link_left(&link, Instant::now()), None);
    // A link made after is good.
    assert_eq!(open(&fixture, path(&made(&fixture, 0x46, Instant::now()))).status, 303);
}

#[test]
fn a_ticket_dies_when_every_browser_is_signed_out() {
    let fixture = guarded();
    let (first, second) = (made(&fixture, 0x43, Instant::now()), made(&fixture, 0x44, Instant::now()));
    fixture.state.sign_out_all();
    assert_eq!(open(&fixture, path(&first)).status, 401);
    assert_eq!(open(&fixture, path(&second)).status, 401);
    assert_eq!(open(&fixture, path(&made(&fixture, 0x45, Instant::now()))).status, 303);
}

#[test]
fn changes_that_leave_the_pin_on_leave_the_tickets_alone() {
    let fixture = guarded();
    let link = made(&fixture, 0x47, Instant::now());
    fixture.state.edit_settings(|settings| settings.is_debug = true);
    fixture.state.edit_settings(|settings| (settings.nand_pin, settings.is_nand_on) = (Pin::parse("246810"), true));
    fixture.state.edit_settings(|settings| settings.has_app_password = true);
    assert!(fixture.state.link_left(&link, Instant::now()).is_some());
    assert_eq!(open(&fixture, path(&link)).status, 303);
}

#[test]
fn only_the_first_ticket_key_is_read_and_other_spellings_are_not_ones() {
    let code = "ab".repeat(16);
    let other = "cd".repeat(16);
    let escaped = format!("%{:02x}{}", code.as_bytes()[0], &code[1..]);
    // What each asks for, and whether it spends the ticket.
    let cases = [
        (format!("/?ticket={code}&ticket={other}"), true),
        (format!("/?ticket={other}&ticket={code}"), false),
        (format!("/?ticket=%zz&ticket={code}"), true),
        (format!("/?ticket={code}&TICKET={other}"), true),
        (format!("/?TICKET={code}"), false),
        (format!("/?Ticket={code}"), false),
        (format!("/?tickets={code}"), false),
        (format!("/?%74icket={code}"), true),
        (format!("/?ticket={escaped}"), true),
        (format!("/?ticket={code}%00"), false),
        (format!("/?ticket={}", code.to_uppercase()), false),
        (format!("/?ticket=+{code}"), false),
    ];
    let stranger = open(&guarded(), "/");
    for (asked, is_spent) in &cases {
        let fixture = guarded();
        let live = made(&fixture, 0xab, Instant::now());
        assert!(live.address().ends_with(&code));
        let answer = open(&fixture, asked);
        if *is_spent {
            assert_eq!((answer.status, answer.cookies.len()), (303, 1), "{asked}");
        } else {
            assert!(is_same(&answer, &stranger), "{asked}: {}", answer.status);
        }
        let later = open(&fixture, path(&live)).status;
        assert_eq!(later, if *is_spent { 401 } else { 303 }, "{asked}");
    }
}

#[test]
fn a_ticket_beside_a_session_cookie_is_read_alone() {
    let fixture = guarded();
    let signed = open(&fixture, path(&made(&fixture, 0x51, Instant::now())));
    let old = cookie_of(&signed);
    assert_eq!(info(&fixture, &old), 200);
    // A live ticket signs in anew; old session stays.
    let link = made(&fixture, 0x52, Instant::now());
    let both = fixture.call("GET", path(&link), &[HTML, ("Cookie", &old)], b"");
    assert_eq!((both.status, both.cookies.len()), (303, 1));
    let new = cookie_of(&both);
    assert!(new != old && info(&fixture, &new) == 200 && info(&fixture, &old) == 200);
    // A dead one gets the PIN page; sessions stay.
    let dead = fixture.call("GET", path(&link), &[HTML, ("Cookie", &old)], b"");
    assert!(dead.status == 401 && dead.cookies.is_empty());
    assert!(is_same(&dead, &open(&fixture, &unknown())));
    assert!(info(&fixture, &new) == 200 && info(&fixture, &old) == 200);
}

#[test]
fn no_log_line_names_a_ticket() {
    let fixture = debugging();
    let links: Vec<SignInLink> = (0x61..=0x63).map(|fill| made(&fixture, fill, Instant::now())).collect();
    let codes: Vec<String> = links.iter().map(|link| path(link)["/?ticket=".len()..].to_string()).collect();
    assert_eq!(open(&fixture, path(&links[0])).status, 303);
    assert_eq!(open(&fixture, path(&links[0])).status, 401);
    assert!((1..=7).all(|n| open(&fixture, &guess(n)).status == 401));
    assert_eq!(open(&fixture, path(&links[1])).status, 303);
    // Cut connection, broken line: both carry a ticket.
    let mut cut = fixture.connect();
    cut.send(format!("GET {} HTTP/1.1\r\nHost: localhost\r\n", path(&links[2])).as_bytes());
    drop(cut);
    let mut broken = fixture.connect();
    broken.send(format!("GET {} HTTP/9.9\r\n\r\n", path(&links[2])).as_bytes());
    let _ = broken.response(false);
    let lines = fixture.logged_at_rest();
    assert!(lines.iter().any(|line| line.contains("link not accepted")));
    for code in &codes {
        assert!(lines.iter().all(|line| !line.contains(code.as_str())), "{code} in {lines:#?}");
    }
}
