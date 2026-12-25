//! What proves an address, and what forgets the proof.

use std::collections::BTreeSet;

use super::*;
use crate::tests::waiting::{PATIENCE, linger};
use std::time::Instant;

/// Two guessers behind the pause for all.
fn pause(runtime: &Runtime) {
    (100..104).for_each(|guesser| guessed(runtime, [192, 168, 1, guesser], 5));
}

/// A browser posting `pin` as the NAND PIN.
fn nand(pin: &str) -> String {
    typed(pin).replace("pin=", "nand_pin=").replace("Content-Length: 10", "Content-Length: 15")
}

/// The page's script posting `pin` as the NAND PIN.
fn script(pin: &str) -> String {
    nand(pin).replacen("POST / ", "POST /:api/session ", 1)
}

#[test]
fn a_nand_program_forgives_no_guesser_at_its_address() {
    let shared = runtime(&with_nand(), "shared");
    let guesser = [192, 168, 1, 40];
    let guess = |runtime: &Runtime, n: u32| status(runtime, guesser, &basic(&format!("{:06}", 500_000 + n)));
    // The program's request follows each of the guesser's.
    let (guesses, program): (Vec<u16>, Vec<u16>) =
        (0..7).map(|n| (guess(&shared, n), status(&shared, guesser, &mount("135791")))).unzip();
    let alone = runtime(&with_nand(), "alone");
    assert_eq!(guesses, (0..7).map(|n| guess(&alone, n)).collect::<Vec<_>>(), "held as an address alone");
    assert_eq!(program, [404, 404, 404, 404, 404, 429, 429], "let in until its address is locked");
}

/// Settings, a right sign-in, its answer, and whether it forgives.
type Way = (Settings, fn(&Runtime) -> String, u16, bool);

#[test]
fn only_a_sign_in_a_person_makes_forgives_the_wrong_pins_before_it() {
    let ticket = |runtime: &Runtime| {
        let draw = |bytes: &mut [u8]| {
            bytes.fill(5);
            Ok(())
        };
        let link = runtime.state.sign_in_link("http://192.168.1.20", draw, Instant::now()).unwrap();
        let path = link.address().trim_start_matches("http://192.168.1.20");
        format!("GET {path} HTTP/1.1\r\nHost: 192.168.1.20\r\nAccept: text/html\r\n\r\n")
    };
    let ways: [Way; 4] = [
        (with_nand(), |_| nand("135791"), 303, true),
        (Settings::default(), ticket, 303, true),
        (with_nand(), |_| script("135791"), 204, false),
        (with_nand(), |_| mount("135791"), 404, false),
    ];
    for (n, (settings, way, signed_in, forgives)) in ways.into_iter().enumerate() {
        let runtime = runtime(&settings, &format!("forgives-{n}"));
        let guess = |n: u32| status(&runtime, [192, 168, 1, 41], &basic(&format!("{:06}", 900_000 + n)));
        assert!((0..5).all(|n| guess(n) == 401));
        assert_eq!(status(&runtime, [192, 168, 1, 41], &way(&runtime)), signed_in, "way {n}");
        // Forgiven, five are free again; else the seventh is held.
        assert_eq!([guess(5), guess(6)], if forgives { [401, 401] } else { [401, 429] }, "way {n}");
    }
}

#[test]
fn a_page_pin_proof_ends_at_every_move_of_the_access_number() {
    let resets: [fn(&Runtime); 2] = [
        |runtime| _ = runtime.state.sign_out_all(),
        |runtime| {
            runtime.state.edit_settings(|settings| settings.is_pin_enabled = false);
            runtime.state.edit_settings(|settings| settings.is_pin_enabled = true);
        },
    ];
    for (n, reset) in resets.into_iter().enumerate() {
        let runtime = runtime(&Settings::default(), &format!("move-{n}"));
        let phone = [192, 168, 1, 41];
        show(&runtime, 0, 100_000);
        assert_eq!(status(&runtime, phone, &typed("100000")), 303);
        reset(&runtime);
        show(&runtime, 1, 200_000);
        pause(&runtime);
        assert_eq!(status(&runtime, phone, &typed("200000")), 429, "held like a new address: {n}");
    }
}

#[test]
fn the_app_password_proves_nothing() {
    let runtime = runtime(&with_apps(), "apps-prove-nothing");
    let program = [192, 168, 1, 30];
    show(&runtime, 0, 100_000);
    assert_eq!(status(&runtime, program, &basic(LETTERS)), 200);
    pause(&runtime);
    assert_eq!(status(&runtime, program, &basic("100000")), 429);
    assert_eq!(status(&runtime, program, &basic(LETTERS)), 200, "never held itself");
}

#[test]
fn an_expired_page_pin_sent_as_the_nand_pin_is_counted() {
    let runtime = runtime(&with_nand(), "expired-as-nand");
    show(&runtime, 0, 111_111);
    show(&runtime, 2, 100_000);
    assert_eq!(status(&runtime, [192, 168, 1, 44], &nand("111111")), 401);
    let lines = runtime
        .state
        .with_log_since(0, |fresh| fresh.lines.map(|line| line.text(Language::DEFAULT.locale())).collect::<Vec<_>>());
    assert!(lines.iter().any(|line| line == "AUTH 192.168.1.44 try 1: wrong PIN"), "{lines:?}");
}

/// The log's lines, in English.
fn logged(runtime: &Runtime) -> Vec<String> {
    runtime.state.with_log_since(0, |fresh| fresh.lines.map(|line| line.text(Language::DEFAULT.locale())).collect())
}

#[test]
fn an_expired_nand_pin_is_answered_as_expired_and_counted_nowhere() {
    let resets: [fn(&Runtime); 4] = [
        |runtime| show_nand(runtime, 2, 246_802),
        |runtime| show_nand(runtime, 11, 246_802),
        |runtime| _ = runtime.state.sign_out_all(),
        |runtime| _ = runtime.state.edit_settings(|settings| settings.is_nand_on = false),
    ];
    for (n, reset) in resets.into_iter().enumerate() {
        let runtime = runtime(&with_nand(), &format!("expired-nand-{n}"));
        reset(&runtime);
        let asker = [192, 168, 1, 44];
        for head in [mount("135791"), basic("135791"), nand("135791"), typed("135791"), script("135791")] {
            let reply = reply(&runtime, asker, &head);
            assert!(reply.starts_with("HTTP/1.1 401") && !reply.contains("Set-Cookie"), "{n}: {reply}");
            assert!(reply.contains(Language::DEFAULT.text(Label::ErrorPinExpired)), "{n}: {reply}");
        }
        let lines = logged(&runtime);
        assert!(!lines.iter().any(|line| line.contains("wrong PIN") || line.contains("135791")), "{lines:?}");
        assert_eq!(lines.iter().filter(|line| *line == "AUTH 192.168.1.44: PIN expired").count(), 1, "{lines:?}");
        // Held, it is answered as any other PIN is.
        pause(&runtime);
        assert_eq!([nand("135791"), nand("987654")].map(|head| status(&runtime, asker, &head)), [429, 429], "{n}");
    }
}

#[test]
fn two_nand_pins_open_nand_and_four_beside_two_programs() {
    let pc = [192, 168, 1, 33];
    // Every PIN drawn, and values from all over the range.
    let typed: BTreeSet<u32> = (0..1_000_000).step_by(97).chain(200_000..200_020).chain([100_000, NAND_PIN]).collect();
    for (n, (ip, is_basic, open, expired)) in
        [(pc, false, 2, 10), ([192, 168, 1, 34], true, 2, 10), (pc, true, 4, 8)].into_iter().enumerate()
    {
        let runtime = runtime(&with_nand(), &format!("nand-odds-{n}"));
        show(&runtime, 0, 100_000);
        assert_eq!(status(&runtime, pc, &mount("135791")), 404, "no NAND folder here");
        show_nand(&runtime, 1, 200_001);
        assert_eq!(status(&runtime, pc, &mount("200001")), 404);
        (2..12).for_each(|window| show_nand(&runtime, window, 200_000 + window));
        let (settings, program) = (runtime.state.settings(), Sender { ip: ip.into(), is_basic });
        let opened = |typed: &u32| proof::by_pin(&runtime, &settings, &format!("{typed:06}"), Realm::Nand, program);
        let told: Vec<Opened> = typed.iter().map(opened).filter(|opened| *opened != Opened::Wrong).collect();
        let of = |wanted: Opened| told.iter().filter(|opened| **opened == wanted).count();
        let counts = (of(Opened::Into(Realm::Nand)) + of(Opened::Kept), of(Opened::Expired(Realm::Nand)));
        assert_eq!(counts, (open, expired), "{program:?}");
        assert_eq!((of(Opened::Into(Realm::Normal)), of(Opened::Expired(Realm::Normal))), (0, 1));
        // Used, they open for nobody else.
        let next = Sender { ip: [192, 168, 1, 35].into(), is_basic };
        let opened = |typed: &u32| proof::by_pin(&runtime, &settings, &format!("{typed:06}"), Realm::Nand, next);
        assert!(typed.iter().all(|typed| opened(typed).realm().is_none()), "{program:?}");
    }
}

#[test]
fn a_right_nand_pin_that_meets_nand_access_going_off_is_expired_and_no_guess() {
    let runtime = runtime(&with_nand(), "nand-going-off");
    let pc = [192, 168, 1, 33];
    assert_eq!(status(&runtime, pc, &mount("135791")), 404, "no NAND folder here");
    show_nand(&runtime, 0, 246_802);
    // The settings are off, and the PINs not yet spent.
    let off = Settings { is_nand_on: false, ..runtime.state.settings() };
    for (typed, is_basic) in [("135791", true), ("135791", false), ("246802", true), ("246802", false)] {
        let opened = proof::by_pin(&runtime, &off, typed, Realm::Nand, Sender { ip: pc.into(), is_basic });
        assert_eq!(opened, Opened::Expired(Realm::Nand), "{typed}, {is_basic}");
        assert!(!Realm::ALL.into_iter().any(|asked| opened.is_guess(asked)));
    }
    assert_eq!(runtime.state.used_nand_pins(), 1, "none was used by it");
}

#[test]
fn a_normal_proof_typing_the_nand_pin_in_a_pause_is_held_and_kept() {
    let runtime = runtime(&with_nand(), "normal-asks-nand");
    let phone = [192, 168, 1, 41];
    show(&runtime, 0, 100_000);
    assert_eq!(status(&runtime, phone, &typed("100000")), 303);
    pause(&runtime);
    assert_eq!(status(&runtime, phone, &nand("135791")), 429);
    assert_eq!(status(&runtime, phone, &typed("100000")), 303, "its proof kept");
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn a_sign_in_judged_across_sign_out_all_pushes_out_no_session_since() {
    let (runtime, phone) = (runtime(&with_nand(), "stale-session"), [192, 168, 1, 41]);
    let (mut client, mut connection) = connected(&runtime, phone);
    client.set_read_timeout(Some(PATIENCE)).unwrap();
    let head = nand("975310").replace("\r\n\r\n", "\r\nExpect: 100-continue\r\n\r\n");
    let (head, body) = head.split_once("\r\n\r\n").unwrap();
    client.write_all(format!("{head}\r\n\r\n").as_bytes()).unwrap();
    let shared = &runtime;
    let tokens = std::thread::scope(|scope| {
        scope.spawn(move || crate::router::answer(shared, &mut connection, &|| ()));
        let mut asked = [0; 25];
        client.read_exact(&mut asked).unwrap();
        runtime.state.sign_out_all();
        show_nand(&runtime, 0, 975_310);
        // As many sessions as are kept, all opened since.
        let tokens: Vec<String> = (0..16).map(|_| signed_in(&runtime, phone, &nand("975310"))).collect();
        client.write_all(body.as_bytes()).unwrap();
        client.shutdown(std::net::Shutdown::Write).unwrap();
        client.read_to_string(&mut String::new()).unwrap();
        tokens
    });
    assert!(tokens.iter().all(|token| runtime.state.is_session(Realm::Nand, phone.into(), token)));
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper threads")]
fn requests_of_one_program_at_the_turn_all_get_one_answer() {
    let request = Request::parse(mount("135791").replace("\r\n", "\n")).unwrap();
    for round in 0..200u64 {
        let runtime = runtime(&with_nand(), "one-answer");
        let mut ends = [0; 8].map(|_| connected(&runtime, [192, 168, 1, 33]));
        let (shared, asked) = (&runtime, &request);
        let start = &std::sync::Barrier::new(9);
        let is_in = std::thread::scope(|scope| {
            let asking = ends.each_mut().map(|(_, connection)| {
                scope.spawn(move || {
                    start.wait();
                    authorize(shared, asked, connection, Realm::Nand).is_ok()
                })
            });
            start.wait();
            linger(Duration::from_micros(round % 23));
            show_nand(shared, 2, 246_802);
            asking.map(|asking| asking.join().unwrap())
        });
        assert!(is_in.iter().all(|one| *one == is_in[0]), "round {round}: {is_in:?}");
    }
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper threads")]
fn requests_in_flight_open_nothing_after_an_end_and_none_is_a_guess() {
    let sign_out = |runtime: &Runtime| _ = runtime.state.sign_out_all();
    let nand_off = |runtime: &Runtime| _ = runtime.state.edit_settings(|settings| settings.is_nand_on = false);
    let request = Request::parse(mount("135791").replace("\r\n", "\n")).unwrap();
    for (n, end) in [sign_out, move_nand_access, move_pin, nand_off].into_iter().cycle().take(120).enumerate() {
        let runtime = runtime(&with_nand(), "in-flight");
        let mut ends = [0; 4].map(|_| connected(&runtime, [192, 168, 1, 33]));
        ends.iter_mut().for_each(|(_, connection)| authorize(&runtime, &request, connection, Realm::Nand).unwrap());
        let (shared, asked, is_over) = (&runtime, &request, &std::sync::atomic::AtomicBool::new(false));
        std::thread::scope(|scope| {
            for (_, connection) in &mut ends {
                scope.spawn(move || {
                    while !is_over.load(Ordering::Acquire) {
                        _ = authorize(shared, asked, connection, Realm::Nand);
                    }
                });
            }
            linger(Duration::from_micros(200 + 97 * (n as u64 % 11)));
            end(shared);
            linger(Duration::from_micros(300));
            is_over.store(true, Ordering::Release);
        });
        let mut after = ends.iter_mut().map(|(_, connection)| authorize(&runtime, &request, connection, Realm::Nand));
        assert!(after.all(|answer| answer.is_err()) && runtime.state.signed_in() == 0, "end {n}");
        assert!(logged(&runtime).iter().all(|line| !line.contains("wrong PIN")), "end {n}: {:?}", logged(&runtime));
    }
}

/// The session token `head` from `peer` gets.
fn signed_in(runtime: &Runtime, peer: [u8; 4], head: &str) -> String {
    let reply = reply(runtime, peer, head);
    let set = reply.lines().find_map(|line| line.strip_prefix("Set-Cookie: ")).unwrap_or_else(|| panic!("{reply}"));
    set.split(['=', ';']).nth(1).unwrap_or_default().to_string()
}

/// Sends a PIN; the right one's answer, free and held.
type Try = (fn(&str) -> String, u16, u16);

#[test]
fn the_page_pin_after_every_guess_buys_no_guess_at_the_nand_pin() {
    // Through a pause the page's form reads page PINs alone.
    let tries: [Try; 3] = [(nand, 303, 429), (mount, 404, 429), (typed, 303, 401)];
    for (n, (way, opened, held)) in tries.into_iter().enumerate() {
        let runtime = runtime(&with_nand(), &format!("informed-{n}"));
        show(&runtime, 0, 100_000);
        assert_eq!(status(&runtime, [192, 168, 1, 41], &way("135791")), opened, "way {n}");
        let from = |tried: u32| [10, 0, 0, 1 + (tried % 70) as u8];
        let judged = (0..250).filter(|tried| {
            let guess = status(&runtime, from(*tried), &way(&format!("{:06}", 300_000 + tried)));
            status(&runtime, from(*tried), &typed("100000"));
            guess == 401
        });
        let judged = judged.count();
        assert!(held == 401 || (10..=20).contains(&judged), "way {n}: {judged} of 250 judged");
        assert_eq!(status(&runtime, from(200), &way("135791")), held, "way {n}: the right one opens nothing");
    }
}

#[test]
fn a_nand_typo_beside_a_lone_guesser_is_retried_with_the_page_pin_between() {
    for (name, has_page_pin) in [("nand-typo", false), ("nand-typo-page", true)] {
        let runtime = runtime(&with_nand(), name);
        show(&runtime, 0, 100_000);
        guessed(&runtime, [192, 168, 1, 99], 14);
        let phone = [192, 168, 1, 41];
        assert_eq!(status(&runtime, phone, &nand("123456")), 401);
        if has_page_pin {
            assert_eq!(status(&runtime, phone, &typed("100000")), 303);
        }
        assert_eq!(status(&runtime, phone, &nand("135791")), 303, "{name}: not held");
        show_nand(&runtime, 0, 246_802);
        assert_eq!(status(&runtime, [192, 168, 1, 42], &nand("246802")), 303, "{name}: nor is a new phone");
    }
}

#[test]
fn without_random_numbers_no_secret_is_made_and_no_sign_in_opens() {
    let system = Arc::new(HostSystem::default());
    let runtime = runtime_on(system.clone(), &with_nand(), "no-random");
    let draw = |bytes: &mut [u8]| system.secret(bytes);
    show(&runtime, 0, 100_000);
    let link = runtime.state.sign_in_link("http://192.168.1.20", draw, Instant::now()).unwrap();
    let ticket = link.address().trim_start_matches("http://192.168.1.20").to_string();
    system.fail_random.store(true, Ordering::Release);
    let opened = format!("GET {ticket} HTTP/1.1\r\nHost: 192.168.1.20\r\nAccept: text/html\r\n\r\n");
    let phone = [192, 168, 1, 41];
    for head in [typed("100000"), nand("135791"), script("135791"), opened] {
        let reply = reply(&runtime, phone, &head);
        assert!(reply.starts_with("HTTP/1.1 5") && !reply.contains("Set-Cookie"), "{reply}");
    }
    assert_eq!(runtime.state.signed_in(), 0);
    let zeros = "0".repeat(32);
    assert!(Realm::ALL.into_iter().all(|realm| !runtime.state.is_session(realm, phone.into(), &zeros)));
    let later = Instant::now() + PIN_TURN * 5;
    assert!(runtime.state.page_pin(later, draw).is_err(), "no page PIN");
    assert!(runtime.state.sign_in_link("http://192.168.1.20", draw, later).is_err(), "no ticket");
    assert!(Pin::new_besides(&[], draw).is_err() && AppPassword::new(draw).is_err(), "no NAND PIN or password");
}
