//! The PIN page, and requests from addresses a test chooses.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use super::*;
use crate::config::{AppPassword, WebTheme};
use crate::host::{HostFs, HostSystem};
use crate::http::Deadlines;
use crate::install::Installer;
use crate::period::PIN_TURN;
use crate::platform::{Fs, Random};
use crate::signature::RELEASE_KEY;
use crate::state::State;
use crate::storage::joined::Storages;
use crate::web::{Notice, login};

mod door;
mod mounts;
mod proofs;
mod told;

const LETTERS: &str = "kmtprvxehwqabzcn";
/// The NAND PIN a new runtime shows with NAND access.
const NAND_PIN: u32 = 135_791;

#[test]
fn the_pin_page_signs_in_with_its_realm_field() {
    for realm in Realm::ALL {
        let page = login(realm, Notice::WrongPin, Language::DEFAULT, WebTheme::default());
        let is_filled = !page.contains("<!--") && !page.contains("{{");
        assert!(is_filled && page.contains(&format!("name=\"{}\"", realm.field())), "{page}");
    }
}

/// PIN on, App password on with `LETTERS`.
fn with_apps() -> Settings {
    Settings { has_app_password: true, app_password: AppPassword::parse(LETTERS), ..Settings::default() }
}

/// A server's runtime over its own card, screens lit.
fn runtime(settings: &Settings, name: &str) -> Runtime {
    runtime_on(Arc::default(), settings, name)
}

/// The same, on `system`.
fn runtime_on(system: Arc<HostSystem>, settings: &Settings, name: &str) -> Runtime {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../target/auth-tests")
        .join(format!("{name}-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let card: Arc<dyn Fs> = Arc::new(HostFs::new(&root).unwrap());
    let state = State::new(*settings);
    state.show_screens(true);
    let installer = Installer::start_trusting(system.clone(), card.clone(), state.clone(), RELEASE_KEY).unwrap();
    let runtime = Runtime::new(system, Arc::new(Storages::new(card)), state, installer, 80);
    if settings.has_nand_access() {
        show_nand(&runtime, 0, NAND_PIN);
    }
    runtime
}

/// The status `head` gets when `peer` sends it.
fn status(runtime: &Runtime, peer: [u8; 4], head: &str) -> u16 {
    let reply = reply(runtime, peer, head);
    reply.split_whitespace().nth(1).and_then(|code| code.parse().ok()).unwrap_or_default()
}

/// A client's end and the server's, as `peer`.
fn connected(runtime: &Runtime, peer: [u8; 4]) -> (TcpStream, Connection) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (served, _) = listener.accept().unwrap();
    served.set_nonblocking(true).unwrap();
    let connection =
        Connection::new(Arc::new(served), IpAddr::from(peer), runtime.system.clone(), Deadlines::default());
    (client, connection)
}

/// The whole reply `head` gets when `peer` sends it.
fn reply(runtime: &Runtime, peer: [u8; 4], head: &str) -> String {
    let (mut client, mut connection) = connected(runtime, peer);
    client.write_all(head.as_bytes()).unwrap();
    crate::router::answer(runtime, &mut connection, &|| ());
    drop(connection);
    let mut reply = String::new();
    client.read_to_string(&mut reply).unwrap();
    reply
}

/// A program's request with `password` as HTTP Basic.
fn basic(password: &str) -> String {
    let encoded = base64::encode(format!("x:{password}").as_bytes());
    format!("GET /:api/types HTTP/1.1\r\nHost: 192.168.1.20\r\nAuthorization: Basic {encoded}\r\n\r\n")
}

/// A WebDAV program's request for NAND with `pin` as Basic.
fn mount(pin: &str) -> String {
    let encoded = base64::encode(format!("x:{pin}").as_bytes());
    format!("PROPFIND /!ctrnand HTTP/1.1\r\nHost: 192.168.1.20\r\nDepth: 0\r\nAuthorization: Basic {encoded}\r\n\r\n")
}

/// A browser posting `pin` from the PIN page.
fn typed(pin: &str) -> String {
    let body = format!("pin={pin}");
    let form = "Content-Type: application/x-www-form-urlencoded";
    format!("POST / HTTP/1.1\r\nHost: 192.168.1.20\r\n{form}\r\nContent-Length: {}\r\n\r\n{body}", body.len())
}

/// The middle of `window`.
fn in_window(runtime: &Runtime, window: u32) -> Instant {
    runtime.state.started() + PIN_TURN * window + PIN_TURN / 2
}

/// A draw that spells `pin`.
fn spelling(pin: u32) -> impl FnMut(&mut [u8]) -> std::io::Result<()> {
    move |bytes| {
        bytes.fill(0);
        bytes[..4].copy_from_slice(&pin.to_be_bytes());
        Ok(())
    }
}

/// Home shows `pin` in `window`.
fn show(runtime: &Runtime, window: u32, pin: u32) {
    let drawn = runtime.state.page_pin(in_window(runtime, window), spelling(pin));
    assert_eq!(drawn.unwrap().map(|shown| shown.pin), Pin::parse(&format!("{pin:06}")));
}

/// Home shows `pin` as the NAND PIN in `window`.
fn show_nand(runtime: &Runtime, window: u32, pin: u32) {
    let drawn = runtime.state.nand_pin(in_window(runtime, window), spelling(pin));
    assert_eq!(drawn.unwrap().map(|shown| shown.pin), Pin::parse(&format!("{pin:06}")));
}

/// NAND access goes off and on again.
fn move_nand_access(runtime: &Runtime) {
    runtime.state.edit_settings(|settings| settings.is_nand_on = false);
    runtime.state.edit_settings(|settings| settings.is_nand_on = true);
}

/// The PIN goes off and on again.
fn move_pin(runtime: &Runtime) {
    runtime.state.edit_settings(|settings| settings.is_pin_enabled = false);
    runtime.state.edit_settings(|settings| settings.is_pin_enabled = true);
}

#[test]
fn strangers_guessing_keep_no_program_with_the_app_password_out() {
    let runtime = runtime(&with_apps(), "strangers");
    assert_eq!(status(&runtime, [192, 168, 1, 30], &basic(LETTERS)), 200);
    // Eleven strangers, one wrong PIN each: every new address waits.
    for n in 0..11 {
        assert_eq!(status(&runtime, [192, 168, 1, 100 + n], &basic(&format!("9000{n:02}"))), 401);
    }
    // A program new here sends the right app password.
    assert_eq!(status(&runtime, [192, 168, 1, 31], &basic(LETTERS)), 200);
}

#[test]
fn programs_left_with_an_old_app_password_keep_no_browser_out() {
    let runtime = runtime(&with_apps(), "stale");
    show(&runtime, 0, 100_000);
    assert_eq!(status(&runtime, [192, 168, 1, 41], &typed("100000")), 303);
    // After New app password, three programs send the old one.
    let old = "qwhvbnzsdeklopru";
    for window in 1..=4 {
        show(&runtime, window, 100_000 + window);
        for program in [31, 32, 33] {
            assert!([401, 429].contains(&status(&runtime, [192, 168, 1, program], &basic(old))));
        }
    }
    // A phone new here types the PIN shown now.
    assert_eq!(status(&runtime, [192, 168, 1, 40], &typed("100004")), 303);
}

/// Judged right before `reset`: whether its proof and cookie hold.
fn judged_before(settings: &Settings, pin: &str, realm: Realm, reset: fn(&Runtime)) -> (bool, bool) {
    let runtime = runtime(settings, &format!("judged-before-{realm:?}"));
    show(&runtime, 0, 100_000);
    let phone = IpAddr::from([192, 168, 1, 41]);
    // A sign-in reads its era, then judges the PIN.
    let (era, settings) = (runtime.state.era(), runtime.state.settings());
    assert_eq!(
        proof::by_pin(&runtime, &settings, pin, Realm::Nand, Sender { ip: phone, is_basic: false }),
        Opened::Into(realm)
    );
    reset(&runtime);
    admit(&runtime, phone, realm, &settings, era, By::Person);
    let (_, cookie) = start_session(&runtime, phone, realm, &settings, era).unwrap().unwrap();
    (100..104).for_each(|guesser| guessed(&runtime, [192, 168, 1, guesser], 5));
    let passes = runtime.state.throttle().wait(phone, realm, Instant::now()).is_none();
    (passes, runtime.state.is_session(realm, phone, cookie.split(['=', ';']).nth(1).unwrap()))
}

#[test]
fn a_pin_judged_before_every_browser_is_signed_out_proves_and_opens_nothing() {
    let reset = |runtime: &Runtime| _ = runtime.state.sign_out_all();
    assert_eq!(judged_before(&Settings::default(), "100000", Realm::Normal, reset), (false, false));
}

#[test]
fn a_nand_pin_judged_before_a_reset_proves_and_opens_nothing() {
    let sign_out = |runtime: &Runtime| _ = runtime.state.sign_out_all();
    for reset in [move_nand_access, move_pin, sign_out] {
        assert_eq!(judged_before(&with_nand(), "135791", Realm::Nand, reset), (false, false));
    }
}

#[test]
fn a_nand_pin_that_turned_since_it_was_judged_proves_and_opens_nand() {
    let turn = |runtime: &Runtime| (1..5).for_each(|window| show_nand(runtime, window, 200_000 + window));
    assert_eq!(judged_before(&with_nand(), "135791", Realm::Nand, turn), (true, true));
}

/// Debug and NAND access on.
fn with_nand() -> Settings {
    Settings { is_debug: true, is_nand_on: true, ..Settings::default() }
}

/// `count` wrong PINs from `ip`, past every wait.
fn guessed(runtime: &Runtime, ip: [u8; 4], count: u32) {
    let now = Instant::now();
    (0..count).for_each(|n| _ = runtime.state.throttle().strike(IpAddr::from(ip), &format!("8{n:05}"), 0, now));
}

#[test]
fn a_phone_signed_in_after_a_typo_holds_no_one_beside_a_lone_guesser() {
    let runtime = runtime(&with_nand(), "typo-then-in");
    show(&runtime, 0, 100_000);
    let phone = [192, 168, 1, 41];
    assert_eq!(status(&runtime, phone, &typed("123456")), 401);
    // Proving no NAND, it is still no guesser.
    assert_eq!(status(&runtime, phone, &typed("100000")), 303);
    guessed(&runtime, [192, 168, 1, 99], 14);
    assert_eq!(status(&runtime, [192, 168, 1, 42], &typed("100000")), 303, "a new phone beside a lone guesser");
}

#[test]
fn sign_out_all_at_the_console_lets_every_new_device_in_again() {
    let runtime = runtime(&Settings::default(), "reset");
    show(&runtime, 0, 100_000);
    (100..104).for_each(|guesser| guessed(&runtime, [192, 168, 1, guesser], 5));
    let phone = [192, 168, 1, 42];
    assert_eq!(status(&runtime, phone, &typed("100000")), 429);
    runtime.state.sign_out_all();
    show(&runtime, 0, 222_222);
    assert_eq!(status(&runtime, phone, &typed("222222")), 303);
}

#[test]
fn a_typo_beside_a_lone_guesser_is_retried_and_holds_no_new_phone() {
    let runtime = runtime(&Settings::default(), "typo");
    show(&runtime, 0, 100_000);
    guessed(&runtime, [192, 168, 1, 99], 14);
    assert_eq!(status(&runtime, [192, 168, 1, 40], &typed("100000")), 303, "a lone guesser holds no one else");
    let phone = [192, 168, 1, 41];
    assert_eq!(status(&runtime, phone, &typed("123456")), 401);
    let retried = status(&runtime, phone, &typed("100000"));
    let other = status(&runtime, [192, 168, 1, 42], &typed("100000"));
    assert_eq!((retried, other), (303, 303), "the retry, then a new phone");
}

#[test]
fn a_held_browser_is_told_the_qr_code_signs_in_at_once() {
    let runtime = runtime(&Settings::default(), "held-page");
    show(&runtime, 0, 100_000);
    (100..104).for_each(|guesser| guessed(&runtime, [192, 168, 1, guesser], 5));
    let browser = typed("100000").replacen("\r\n", "\r\nAccept: text/html\r\n", 1);
    let page = reply(&runtime, [192, 168, 1, 42], &browser);
    let told = Language::DEFAULT.text(Label::WebPinHeld);
    assert!(page.starts_with("HTTP/1.1 429") && page.contains(told), "{page}");
}

#[test]
fn programs_left_with_the_hand_set_pin_hold_no_new_phone_in_a_later_run() {
    // A later start reads the PIN the first one saved.
    let runtime = runtime(&Settings { retired_pin: Pin::parse("112233"), ..Settings::default() }, "old-pin-later");
    show(&runtime, 0, 100_000);
    for window in 1..=6 {
        show(&runtime, window, 100_000 + window);
        for program in [31, 32] {
            assert_eq!(status(&runtime, [192, 168, 1, program], &basic("112233")), 401);
        }
    }
    assert_eq!(status(&runtime, [192, 168, 1, 40], &typed("100006")), 303, "a new phone with the PIN shown now");
}

#[test]
fn wrong_app_passwords_from_many_addresses_are_logged_a_few_a_window() {
    let runtime = runtime(&with_apps(), "password-flood");
    guessed(&runtime, [192, 168, 1, 7], 6);
    let told = || {
        let lines = runtime.state.with_log_since(0, |fresh| {
            fresh.lines.map(|line| line.text(Language::DEFAULT.locale())).collect::<Vec<_>>()
        });
        lines.iter().filter(|line| line.contains("wrong app password")).count()
    };
    for _ in 0..3 {
        for n in 150..215 {
            assert_eq!(status(&runtime, [192, 168, 1, n], &basic("qwhvbnzsdeklopru")), 401);
        }
    }
    assert!(told() <= 65, "{} lines for 65 addresses in one window", told());
    assert_eq!(status(&runtime, [192, 168, 1, 7], &typed("100000")), 429, "its lock kept");
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn a_sign_in_reads_the_access_number_before_the_pin_it_judges() {
    let runtime = runtime(&with_nand(), "access-first");
    let peer = [192, 168, 1, 41];
    let (mut client, mut connection) = connected(&runtime, peer);
    client.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let body = "nand_pin=975310";
    let form = "Content-Type: application/x-www-form-urlencoded\r\nExpect: 100-continue";
    let head = format!("POST / HTTP/1.1\r\nHost: 192.168.1.20\r\n{form}\r\nContent-Length: {}\r\n\r\n", body.len());
    client.write_all(head.as_bytes()).unwrap();
    let shared = &runtime;
    let reply = std::thread::scope(|scope| {
        scope.spawn(move || crate::router::answer(shared, &mut connection, &|| ()));
        // The PIN comes only after Sign out all browsers.
        let mut asked = [0; 25];
        client.read_exact(&mut asked).unwrap();
        runtime.state.sign_out_all();
        show_nand(&runtime, 0, 975_310);
        client.write_all(body.as_bytes()).unwrap();
        client.shutdown(std::net::Shutdown::Write).unwrap();
        let mut reply = String::new();
        client.read_to_string(&mut reply).unwrap();
        reply
    });
    let set = reply.lines().find_map(|line| line.strip_prefix("Set-Cookie: ")).unwrap_or_else(|| panic!("{reply}"));
    let token = set.split(['=', ';']).nth(1).unwrap_or_default();
    assert!(!runtime.state.is_session(Realm::Nand, peer.into(), token), "{reply}");
}

/// A locked phone's request: its cookie and a wrong PIN.
fn locked_with_cookie(runtime: &Runtime, phone: [u8; 4]) -> String {
    let era = runtime.state.era();
    let (_, cookie) =
        start_session(runtime, phone.into(), Realm::Normal, &runtime.state.settings(), era).unwrap().unwrap();
    guessed(runtime, phone, 6);
    let cookie = cookie.split(';').next().unwrap_or_default();
    basic("987654").replacen("\r\n\r\n", &format!("\r\nCookie: {cookie}\r\n\r\n"), 1)
}

#[test]
fn a_cookie_enough_alone_leaves_the_password_unread() {
    let runtime = runtime(&Settings::default(), "cookie-alone");
    let phone = [192, 168, 1, 41];
    let request = Request::parse(locked_with_cookie(&runtime, phone).replace("\r\n", "\n")).unwrap();
    let (_client, mut connection) = connected(&runtime, phone);
    assert!(authorize(&runtime, &request, &mut connection, Realm::Normal).is_ok());
}

#[test]
fn a_locked_phone_with_its_cookie_is_let_in_and_counted_no_more() {
    let runtime = runtime(&Settings::default(), "cookie-request");
    let phone = [192, 168, 1, 41];
    assert_eq!(status(&runtime, phone, &locked_with_cookie(&runtime, phone)), 200);
    let next = runtime.state.throttle().strike(IpAddr::from(phone), "000000", 0, Instant::now());
    assert_eq!(next.map(|struck| struck.failures), Some(7));
}

#[test]
fn a_phone_signed_in_before_a_pause_signs_in_again_through_it() {
    let runtime = runtime(&Settings::default(), "proven");
    show(&runtime, 0, 100_000);
    let phone = [192, 168, 1, 41];
    assert_eq!(status(&runtime, phone, &typed("100000")), 303);
    (100..104).for_each(|guesser| guessed(&runtime, [192, 168, 1, guesser], 5));
    assert_eq!(status(&runtime, [192, 168, 1, 42], &typed("100000")), 429, "a new phone");
    assert_eq!(status(&runtime, phone, &typed("100000")), 303, "the phone that proved it");
    assert_eq!(status(&runtime, phone, &typed("987654")), 401);
    assert_eq!(status(&runtime, phone, &typed("100000")), 429, "its proof ended");
}

#[test]
fn the_retired_pin_never_opens_though_a_draw_offers_it() {
    let runtime = runtime(&Settings { retired_pin: Pin::parse("112233"), ..Settings::default() }, "retired-draw");
    let program = [192, 168, 1, 31];
    for window in 0..=3 {
        show(&runtime, window, 100_000 + window);
        assert_eq!(status(&runtime, program, &basic("112233")), 401, "answered expired");
    }
    let at = runtime.state.started() + PIN_TURN * 4;
    let mut offers = [112_233_u32, 445_566].into_iter();
    let drawn = runtime.state.page_pin(at, |bytes| {
        bytes.fill(0);
        bytes[..4].copy_from_slice(&offers.next().unwrap_or_default().to_be_bytes());
        Ok(())
    });
    assert_eq!(status(&runtime, program, &basic("112233")), 401, "the retired PIN opened");
    assert_eq!(drawn.unwrap().map(|shown| shown.pin), Pin::parse("445566"));
}

/// A reset, and what a fresh request then answers.
type Reset = (fn(&Runtime), u16);

#[test]
fn a_nand_proof_outlives_its_pin_and_ends_at_every_reset() {
    let resets: [Reset; 4] = [
        (|_| (), 404),
        (move_nand_access, 429),
        (|runtime| _ = runtime.state.sign_out_all(), 429),
        (
            |runtime| {
                runtime.state.edit_settings(|settings| settings.is_pin_enabled = false);
                runtime.state.edit_settings(|settings| settings.is_pin_enabled = true);
            },
            429,
        ),
    ];
    for (n, (reset, answer)) in resets.into_iter().enumerate() {
        let runtime = runtime(&with_nand(), &format!("nand-program-{n}"));
        let program = [192, 168, 1, 33];
        assert_eq!(status(&runtime, program, &mount("135791")), 404, "let in, no NAND folder here");
        reset(&runtime);
        show_nand(&runtime, 3, 975_310);
        (100..104).for_each(|guesser| guessed(&runtime, [192, 168, 1, guesser], 5));
        assert_eq!(status(&runtime, program, &mount("975310")), answer, "after reset {n}");
    }
}

#[test]
fn a_held_nand_sign_in_keeps_its_page_without_the_qr_code() {
    let runtime = runtime(&with_nand(), "held-nand-page");
    (100..104).for_each(|guesser| guessed(&runtime, [192, 168, 1, guesser], 5));
    let body = "nand_pin=135791";
    let form = "Content-Type: application/x-www-form-urlencoded\r\nAccept: text/html";
    let head =
        format!("POST / HTTP/1.1\r\nHost: 192.168.1.20\r\n{form}\r\nContent-Length: {}\r\n\r\n{body}", body.len());
    let page = reply(&runtime, [192, 168, 1, 62], &head);
    assert!(page.starts_with("HTTP/1.1 429") && page.contains("name=\"nand_pin\""), "{page}");
    assert!(!page.contains("name=\"pin\"") && !page.contains(Language::DEFAULT.text(Label::WebPinHeld)), "{page}");
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn a_proof_judged_across_sign_out_all_is_held_like_a_new_address() {
    let runtime = runtime(&with_nand(), "across");
    let laptop = [192, 168, 1, 41];
    let (mut client, mut connection) = connected(&runtime, laptop);
    client.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let body = "nand_pin=975310";
    let form = "Content-Type: application/x-www-form-urlencoded";
    let head =
        |expect: &str| format!("POST / HTTP/1.1\r\nHost: 192.168.1.20\r\n{form}{expect}\r\nContent-Length: 15\r\n\r\n");
    client.write_all(head("\r\nExpect: 100-continue").as_bytes()).unwrap();
    let shared = &runtime;
    let reply = std::thread::scope(|scope| {
        scope.spawn(move || crate::router::answer(shared, &mut connection, &|| ()));
        // Sign out all falls between the head and the PIN.
        let mut asked = [0; 25];
        client.read_exact(&mut asked).unwrap();
        runtime.state.sign_out_all();
        show_nand(&runtime, 0, 975_310);
        client.write_all(body.as_bytes()).unwrap();
        client.shutdown(std::net::Shutdown::Write).unwrap();
        let mut reply = String::new();
        client.read_to_string(&mut reply).unwrap();
        reply
    });
    assert!(reply.starts_with("HTTP/1.1 303"), "{reply}");
    (100..104).for_each(|guesser| guessed(&runtime, [192, 168, 1, guesser], 5));
    let again = format!("{}{body}", head(""));
    assert_eq!(status(&runtime, [192, 168, 1, 61], &again), 429, "a new address");
    assert_eq!(status(&runtime, laptop, &again), 429, "the laptop");
}
