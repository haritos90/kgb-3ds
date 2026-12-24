//! While held, no uncounted PIN tells whether it was right.

use super::*;

const PAGE_PIN: u32 = 100_000;
/// Shown once the first NAND PIN has turned.
const NEXT_NAND_PIN: u32 = 246_802;
const WRONG: &str = "987654";
/// An address that never sent a PIN.
const STRANGER: [u8; 4] = [192, 168, 1, 61];
const PRESENTER: [u8; 4] = [192, 168, 1, 50];

/// A form posting `pin` in `field` to `path`.
fn posted(path: &str, field: &str, pin: &str, cookie: &str) -> String {
    let body = format!("{field}={pin}");
    let form = "Content-Type: application/x-www-form-urlencoded";
    let length = body.len();
    format!("POST {path} HTTP/1.1\r\nHost: 192.168.1.20\r\n{cookie}{form}\r\nContent-Length: {length}\r\n\r\n{body}")
}

/// `method` on `path`, with `pin` as HTTP Basic.
fn sent(method: &str, path: &str, pin: &str, cookie: &str) -> String {
    let basic = base64::encode(format!("x:{pin}").as_bytes());
    format!(
        "{method} {path} HTTP/1.1\r\nHost: 192.168.1.20\r\n{cookie}Depth: 0\r\nAuthorization: Basic {basic}\r\n\r\n"
    )
}

/// One way a PIN is presented, and its realm.
struct Way {
    name: &'static str,
    realm: Realm,
    head: fn(&str, &str) -> String,
}

fn ways() -> [Way; 8] {
    let way = |name, realm, head: fn(&str, &str) -> String| Way { name, realm, head };
    [
        way("form", Realm::Normal, |pin, cookie| posted("/", "pin", pin, cookie)),
        way("form for NAND", Realm::Nand, |pin, cookie| posted("/", "nand_pin", pin, cookie)),
        way("script", Realm::Normal, |pin, cookie| posted("/:api/session", "pin", pin, cookie)),
        way("script for NAND", Realm::Nand, |pin, cookie| posted("/:api/session", "nand_pin", pin, cookie)),
        way("Basic", Realm::Normal, |pin, cookie| sent("GET", "/:api/types", pin, cookie)),
        way("Basic for NAND", Realm::Nand, |pin, cookie| sent("GET", "/:api/ls?path=/!ctrnand", pin, cookie)),
        way("WebDAV", Realm::Normal, |pin, cookie| sent("PROPFIND", "/", pin, cookie)),
        way("WebDAV for NAND", Realm::Nand, |pin, cookie| sent("PROPFIND", "/!ctrnand", pin, cookie)),
    ]
}

/// Four addresses guess until every new one waits.
fn pause(runtime: &Runtime) {
    (100..104).for_each(|guesser| guessed(runtime, [192, 168, 1, guesser], 5));
    assert_eq!(status(runtime, STRANGER, &typed(&page())), 429, "no pause");
}

/// The cookie header a sign-in's reply sets.
fn signed_in(runtime: &Runtime, head: &str) -> String {
    let reply = reply(runtime, PRESENTER, head);
    let set = reply.lines().find_map(|line| line.strip_prefix("Set-Cookie: ")).unwrap_or_else(|| panic!("{reply}"));
    format!("Cookie: {}\r\n", set.split(';').next().unwrap_or_default())
}

/// Where the presenter stands, and the cookie it sends.
struct Situation {
    name: &'static str,
    build: fn() -> (Runtime, String),
}

/// The PIN Home shows, as typed.
fn page() -> String {
    format!("{PAGE_PIN:06}")
}

/// The NAND PIN Home shows, as typed.
fn nand(runtime: &Runtime) -> String {
    let shown = runtime.state.nand_pin(in_window(runtime, 0), |_| Err(std::io::ErrorKind::Unsupported.into()));
    shown.unwrap().unwrap().pin.to_string()
}

fn situations() -> Vec<Situation> {
    let situation = |name, build: fn() -> (Runtime, String)| Situation { name, build };
    vec![
        situation("a stranger", || {
            let runtime = runtime(&with_nand(), "door-stranger");
            show(&runtime, 0, PAGE_PIN);
            pause(&runtime);
            (runtime, String::new())
        }),
        situation("a guest signed out by Sign out all", || {
            let runtime = runtime(&with_nand(), "door-guest");
            show(&runtime, 0, 222_222);
            assert_eq!(status(&runtime, PRESENTER, &typed("222222")), 303);
            runtime.state.sign_out_all();
            show(&runtime, 0, PAGE_PIN);
            show_nand(&runtime, 0, NEXT_NAND_PIN);
            pause(&runtime);
            (runtime, String::new())
        }),
        situation("an address seen while PIN was off", || {
            let runtime = runtime(&Settings { is_pin_enabled: false, ..with_nand() }, "door-off");
            assert_eq!(status(&runtime, PRESENTER, &basic("000000")), 200);
            runtime.state.edit_settings(|settings| settings.is_pin_enabled = true);
            show(&runtime, 0, PAGE_PIN);
            show_nand(&runtime, 0, NEXT_NAND_PIN);
            pause(&runtime);
            (runtime, String::new())
        }),
        situation("a NAND PIN's prover after NAND access moved", || {
            let runtime = runtime(&with_nand(), "door-nand-moved");
            show(&runtime, 0, PAGE_PIN);
            assert_eq!(status(&runtime, PRESENTER, &posted("/", "nand_pin", &nand(&runtime), "")), 303);
            move_nand_access(&runtime);
            show_nand(&runtime, 0, NEXT_NAND_PIN);
            pause(&runtime);
            (runtime, String::new())
        }),
        situation("a NAND PIN's prover once it turned", || {
            let runtime = runtime(&with_nand(), "door-nand-turned");
            assert_eq!(status(&runtime, PRESENTER, &posted("/", "nand_pin", &nand(&runtime), "")), 303);
            show_nand(&runtime, 2, NEXT_NAND_PIN);
            show(&runtime, 2, PAGE_PIN);
            pause(&runtime);
            (runtime, String::new())
        }),
        situation("a NAND program whose PIN turned beside a guesser", || {
            let runtime = runtime(&with_nand(), "door-program-turned");
            let head = sent("PROPFIND", "/!ctrnand", &nand(&runtime), "");
            assert_eq!(status(&runtime, PRESENTER, &head), 404, "no NAND folder here");
            show_nand(&runtime, 2, NEXT_NAND_PIN);
            show(&runtime, 2, PAGE_PIN);
            guessed(&runtime, PRESENTER, 1);
            assert_eq!(status(&runtime, PRESENTER, &head), 404, "still let in");
            pause(&runtime);
            (runtime, String::new())
        }),
        situation("an address signed in", || {
            let runtime = runtime(&with_nand(), "door-signed-in");
            show(&runtime, 0, PAGE_PIN);
            assert_eq!(status(&runtime, PRESENTER, &typed(&page())), 303);
            pause(&runtime);
            (runtime, String::new())
        }),
        situation("an address signed in to NAND", || {
            let runtime = runtime(&with_nand(), "door-nand");
            show(&runtime, 0, PAGE_PIN);
            assert_eq!(status(&runtime, PRESENTER, &posted("/", "nand_pin", &nand(&runtime), "")), 303);
            pause(&runtime);
            (runtime, String::new())
        }),
        situation("a browser beside its cookie", || {
            let runtime = runtime(&with_nand(), "door-cookie");
            show(&runtime, 0, PAGE_PIN);
            let cookie = signed_in(&runtime, &typed(&page()));
            pause(&runtime);
            (runtime, cookie)
        }),
        situation("a typo beside a lone guesser", || {
            let runtime = runtime(&with_nand(), "door-typo");
            show(&runtime, 0, PAGE_PIN);
            guessed(&runtime, [192, 168, 1, 99], 14);
            assert_eq!(status(&runtime, PRESENTER, &typed("123456")), 401);
            assert_eq!(status(&runtime, STRANGER, &typed(&page())), 429, "no pause");
            (runtime, String::new())
        }),
        situation("an address locked by its own wrong PINs", || {
            let runtime = runtime(&with_nand(), "door-locked");
            show(&runtime, 0, PAGE_PIN);
            guessed(&runtime, PRESENTER, 15);
            assert_eq!(status(&runtime, PRESENTER, &typed(&page())), 429, "not locked");
            (runtime, String::new())
        }),
    ]
}

/// Wrong PINs counted so far: one log line each.
fn counted(runtime: &Runtime) -> usize {
    let is_count = |line: &&crate::state::Line| line.text(Language::DEFAULT.locale()).contains("wrong PIN");
    runtime.state.with_log_since(0, |fresh| fresh.lines.filter(is_count).count())
}

#[test]
fn while_held_a_wrong_pin_is_counted_or_answered_as_the_right_one() {
    let mut told = Vec::new();
    for situation in situations() {
        for way in ways() {
            let (runtime, cookie) = (situation.build)();
            let before = counted(&runtime);
            let wrong = status(&runtime, PRESENTER, &(way.head)(WRONG, &cookie));
            if counted(&runtime) > before {
                continue;
            }
            // Right now, or once shown: no answer may differ.
            let shown = [nand(&runtime), format!("{NAND_PIN:06}"), page()];
            let is_nand = way.realm == Realm::Nand;
            for right in shown.iter().take(if is_nand { 2 } else { 3 }) {
                let (runtime, cookie) = (situation.build)();
                let answer = status(&runtime, PRESENTER, &(way.head)(right, &cookie));
                if answer != wrong {
                    told.push(format!("{}, {}: {wrong} uncounted, {right} {answer}", situation.name, way.name));
                }
            }
        }
    }
    assert!(told.is_empty(), "{}", told.join("\n"));
}
