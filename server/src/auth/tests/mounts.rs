//! NAND folders mounted on a PC, request by request.

use super::*;
use crate::card::{dirs, ensure_dirs, write_whole};
use crate::storage::{SETTINGS_FILE, Storage};
use crate::time::Formats;

const PC: [u8; 4] = [192, 168, 1, 33];
const OTHER_PC: [u8; 4] = [192, 168, 1, 34];
const PHONE: [u8; 4] = [192, 168, 1, 50];
const SECRET: &str = "made-up system";
/// The PIN every mount here signs in with.
const MOUNTED: &str = "135791";
/// The windows that outlast every PIN kept: ten minutes.
const LONG: u32 = 20;

/// A runtime whose NAND folders hold one file.
fn mountable(settings: &Settings, name: &str) -> Runtime {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../target/auth-tests")
        .join(format!("{name}-nand-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("notes.dat"), SECRET).unwrap();
    let part = |storage| -> Option<Arc<dyn Fs>> { Some(Arc::new(HostFs::new(&root).unwrap().on(storage))) };
    let bare = runtime(settings, name);
    ensure_dirs(bare.card.as_ref(), dirs::APP).unwrap();
    let storages = Storages::new(bare.card.clone()).with_nand(part(Storage::CtrNand), part(Storage::TwlNand));
    Runtime::new(bare.system.clone(), Arc::new(storages), bare.state.clone(), bare.installer.clone(), 80)
}

/// KGB starts with what `card` holds.
fn started(card: &dyn Fs, name: &str) -> Runtime {
    let stored = Settings::load(card, Formats::default());
    // No PIN is drawn before the retired ones are known.
    let runtime = mountable(&Settings { is_nand_on: false, ..stored.settings }, name);
    runtime.state.recall_nand_pins(stored.retired_nand_pins);
    runtime.state.set_settings(stored.settings);
    show_nand(&runtime, 0, 246_802);
    runtime
}

/// KGB saves its settings, quits and starts again.
fn started_again(runtime: &Runtime, name: &str) -> Runtime {
    assert!(runtime.state.take_unsaved(), "nothing to save");
    let (card, retired) = (runtime.card.as_ref(), runtime.state.retired_nand_pins());
    runtime.state.settings().save_beside(retired, card, Formats::default()).unwrap();
    started(card, name)
}

/// One request of a client, bare or with its PIN.
struct Asked {
    method: &'static str,
    path: &'static str,
    headers: &'static str,
    is_signed: bool,
    /// What a signed-in client gets.
    let_in: u16,
}

const fn bare(method: &'static str, path: &'static str, headers: &'static str) -> Asked {
    Asked { method, path, headers, is_signed: false, let_in: 401 }
}

const fn signed(method: &'static str, path: &'static str, headers: &'static str, let_in: u16) -> Asked {
    Asked { method, path, headers, is_signed: true, let_in }
}

const WINDOWS: &str = "User-Agent: Microsoft-WebDAV-MiniRedir/10.0.19045\r\ntranslate: f\r\nDepth: 0\r\n";
const WINDOWS_LIST: &str = "User-Agent: Microsoft-WebDAV-MiniRedir/10.0.19045\r\ntranslate: f\r\nDepth: 1\r\n";
const MACOS: &str = "User-Agent: WebDAVFS/3.0.0 (03008000) Darwin/24.0.0 (arm64)\r\nDepth: 0\r\n";
const MACOS_LIST: &str = "User-Agent: WebDAVFS/3.0.0 (03008000) Darwin/24.0.0 (arm64)\r\nDepth: 1\r\n";
const MACOS_READ: &str = "User-Agent: WebDAVFS/3.0.0 (03008000) Darwin/24.0.0 (arm64)\r\nRange: bytes=0-\r\n";
const PLAIN: &str = "User-Agent: rclone/v1.68.0\r\nDepth: 1\r\n";

/// Windows asks bare first, and looks at the root.
const FROM_WINDOWS: [Asked; 9] = [
    bare("OPTIONS", "/", WINDOWS),
    signed("OPTIONS", "/", WINDOWS, 200),
    bare("PROPFIND", "/!ctrnand", WINDOWS),
    signed("PROPFIND", "/!ctrnand", WINDOWS, 207),
    signed("PROPFIND", "/", WINDOWS, 207),
    signed("PROPFIND", "/!ctrnand/desktop.ini", WINDOWS, 404),
    signed("PROPFIND", "/!ctrnand/", WINDOWS_LIST, 207),
    bare("GET", "/!ctrnand/notes.dat", WINDOWS),
    signed("GET", "/!ctrnand/notes.dat", WINDOWS, 200),
];

/// macOS looks for its own files and writes one.
const FROM_MACOS: [Asked; 8] = [
    bare("OPTIONS", "/!ctrnand/", MACOS),
    signed("OPTIONS", "/!ctrnand/", MACOS, 200),
    signed("PROPFIND", "/!ctrnand/", MACOS, 207),
    signed("PROPFIND", "/!ctrnand/", MACOS_LIST, 207),
    signed("PROPFIND", "/!ctrnand/.DS_Store", MACOS, 404),
    signed("PROPFIND", "/!ctrnand/._notes.dat", MACOS, 404),
    signed("PUT", "/!ctrnand/.DS_Store", MACOS, 403),
    signed("GET", "/!ctrnand/notes.dat", MACOS_READ, 206),
];

/// A plain client signs every request from the first.
const FROM_PLAIN: [Asked; 3] = [
    signed("PROPFIND", "/!twlnand/", PLAIN, 207),
    signed("HEAD", "/!twlnand/notes.dat", PLAIN, 200),
    signed("GET", "/!twlnand/notes.dat", PLAIN, 200),
];

const CLIENTS: [(&str, &[Asked]); 3] = [("windows", &FROM_WINDOWS), ("macos", &FROM_MACOS), ("plain", &FROM_PLAIN)];

/// What `pc` gets for each request, signed with `pin`.
fn replies(runtime: &Runtime, pc: [u8; 4], asked: &[Asked], pin: &str) -> Vec<String> {
    let password = base64::encode(format!("x:{pin}").as_bytes());
    let head = |Asked { method, path, headers, is_signed, .. }: &Asked| {
        let basic = if *is_signed { format!("Authorization: Basic {password}\r\n") } else { String::new() };
        format!("{method} {path} HTTP/1.1\r\nHost: 192.168.1.20\r\n{headers}{basic}\r\n")
    };
    asked.iter().map(|asked| reply(runtime, pc, &head(asked))).collect()
}

fn statuses(replies: &[String]) -> Vec<u16> {
    replies.iter().map(|reply| reply.split(' ').nth(1).unwrap_or_default().parse().unwrap_or_default()).collect()
}

/// Asserts that every request of `asked` is let in.
fn is_mounted(runtime: &Runtime, pc: [u8; 4], asked: &[Asked], pin: &str, what: &str) {
    let replies = replies(runtime, pc, asked, pin);
    assert_eq!(statuses(&replies), asked.iter().map(|asked| asked.let_in).collect::<Vec<_>>(), "{what}");
    assert!(replies.iter().any(|reply| reply.ends_with(SECRET)), "{what}: no file read");
}

/// Asserts that no request of `asked` opens or tells anything.
fn is_shut_out(runtime: &Runtime, pc: [u8; 4], asked: &[Asked], pin: &str, what: &str) {
    let replies = replies(runtime, pc, asked, pin);
    assert!(statuses(&replies).iter().all(|status| *status == 401), "{what}: {replies:?}");
    assert!(replies.iter().all(|reply| !reply.contains(SECRET) && !reply.contains("notes.dat")), "{what}");
}

fn logged(runtime: &Runtime, text: &str) -> usize {
    let has = |line: &&crate::state::Line| line.text(Language::DEFAULT.locale()).contains(text);
    runtime.state.with_log_since(0, |fresh| fresh.lines.filter(has).count())
}

/// Both PINs turn through `windows`, `each` acting in every one.
fn turn(runtime: &Runtime, windows: impl IntoIterator<Item = u32>, each: impl FnMut(u32)) {
    turn_from(runtime, 200_000, windows, each);
}

/// The same, the NAND PINs counted up from `first`.
fn turn_from(runtime: &Runtime, first: u32, windows: impl IntoIterator<Item = u32>, mut each: impl FnMut(u32)) {
    for window in windows {
        show(runtime, window, 100_000 + window);
        show_nand(runtime, window, first + window);
        each(window);
    }
}

#[test]
fn a_mount_signs_in_once_and_stays_while_the_pin_turns() {
    for (name, asked) in CLIENTS {
        let runtime = mountable(&with_nand(), &format!("mount-{name}"));
        is_mounted(&runtime, PC, asked, MOUNTED, name);
        turn(&runtime, 1..LONG, |window| is_mounted(&runtime, PC, asked, MOUNTED, &format!("{name}, {window}")));
        assert_eq!((logged(&runtime, "wrong PIN"), logged(&runtime, "PIN expired")), (0, 0), "{name}");
        assert_eq!(runtime.state.signed_in(), 1, "{name}");
        // Told once, by its address; its PIN is told nowhere.
        let told =
            ["AUTH 192.168.1.33: app signed in to NAND", "signed in", MOUNTED].map(|text| logged(&runtime, text));
        assert_eq!(told, [1, 1, 0], "{name}");
    }
}

#[test]
fn a_mounts_pin_opens_nothing_from_a_second_address() {
    for (name, asked) in CLIENTS {
        let runtime = mountable(&with_nand(), &format!("mount-second-{name}"));
        is_mounted(&runtime, PC, asked, MOUNTED, name);
        turn(&runtime, 1..LONG, |window| {
            if window >= 2 {
                is_shut_out(&runtime, OTHER_PC, asked, MOUNTED, &format!("{name}, {window}"));
            }
        });
        is_mounted(&runtime, PC, asked, MOUNTED, name);
        assert_eq!((logged(&runtime, "wrong PIN"), logged(&runtime, "192.168.1.34: PIN expired")), (0, 1), "{name}");
    }
}

/// The page's NAND form with `pin`, and its script's post.
fn nand_forms(pin: &str) -> [String; 2] {
    let form = typed(pin).replace("pin=", "nand_pin=").replace("Content-Length: 10", "Content-Length: 15");
    [form.clone(), form.replacen("POST / ", "POST /:api/session ", 1)]
}

#[test]
fn a_nand_pin_read_on_the_network_opens_from_no_second_address() {
    let [form, script] = nand_forms(MOUNTED);
    // A program's PIN stays known, a browser's for five minutes.
    let ways = [("basic", mount(MOUNTED), 207, LONG), ("form", form, 303, 10), ("script", script, 204, 10)];
    for (name, first, let_in, known) in &ways {
        let runtime = mountable(&with_nand(), &format!("mount-read-{name}"));
        assert_eq!(status(&runtime, PC, first), *let_in, "{name}");
        turn(&runtime, 0..*known, |window| {
            for (way, head, ..) in &ways {
                let reply = reply(&runtime, OTHER_PC, head);
                let is_told = reply.starts_with("HTTP/1.1 401") && reply.contains("PIN expired");
                assert!(is_told && !reply.contains("Set-Cookie"), "{name}, {way}, {window}: {reply}");
            }
            is_shut_out(&runtime, OTHER_PC, &FROM_PLAIN, MOUNTED, name);
        });
        let told = [logged(&runtime, "wrong PIN"), logged(&runtime, "192.168.1.34: PIN expired")];
        assert_eq!(told, [0, 1], "{name}");
        assert_eq!(runtime.state.signed_in(), 1, "{name}");
        // The PIN shown since is anybody's.
        is_mounted(&runtime, OTHER_PC, &FROM_PLAIN, &format!("{}", 200_000 + known - 1), name);
    }
}

#[test]
fn a_pin_that_opened_nothing_yet_belongs_to_nobody() {
    let runtime = mountable(&with_nand(), "mount-unused");
    pause(&runtime);
    assert_eq!(status(&runtime, PC, &mount(MOUNTED)), 429, "held, and not judged");
    runtime.state.throttle().clear_all();
    is_mounted(&runtime, OTHER_PC, &FROM_PLAIN, MOUNTED, "first to open");
    is_shut_out(&runtime, PC, &FROM_PLAIN, MOUNTED, "second");
}

#[test]
fn a_nand_cookie_read_on_the_network_opens_from_no_second_address() {
    let runtime = mountable(&with_nand(), "mount-cookie");
    show(&runtime, 0, 100_000);
    let [form, _] = nand_forms(MOUNTED);
    let answers = [reply(&runtime, PC, &form), reply(&runtime, PC, &typed("100000"))];
    let cookies = answers.each_ref().map(|answer| {
        let set =
            answer.lines().find_map(|line| line.strip_prefix("Set-Cookie: ")).unwrap_or_else(|| panic!("{answer}"));
        set.split(';').next().unwrap_or_default()
    });
    let asks = |path: &str| {
        let cookies = cookies.join("; ");
        format!("GET {path} HTTP/1.1\r\nHost: 192.168.1.20\r\nCookie: {cookies}\r\n\r\n")
    };
    for (pc, is_locked, let_in) in [(PC, false, 200), (OTHER_PC, true, 401), (PC, false, 200)] {
        assert_eq!(status(&runtime, pc, &asks("/!ctrnand/notes.dat")), let_in, "{pc:?}");
        // The page's own cookie goes on from any address.
        let told = reply(&runtime, pc, &asks("/:api/info"));
        assert!(told.contains(&format!("\"nand_locked\":{is_locked}")), "{pc:?}: {told}");
    }
    assert_eq!(logged(&runtime, "wrong PIN"), 0);
}

#[test]
fn a_mounts_pin_opens_by_no_form_or_script_once_it_turned() {
    let runtime = mountable(&with_nand(), "mount-form");
    is_mounted(&runtime, PC, &FROM_PLAIN, MOUNTED, "plain");
    turn(&runtime, 1..3, |_| ());
    for head in nand_forms(MOUNTED).into_iter().chain([typed(MOUNTED)]) {
        let reply = reply(&runtime, PC, &head);
        assert!(reply.starts_with("HTTP/1.1 401") && !reply.contains("Set-Cookie"), "{reply}");
        assert!(reply.contains("PIN expired"), "{reply}");
    }
    is_mounted(&runtime, PC, &FROM_PLAIN, MOUNTED, "plain, still");
}

/// What ends every NAND sign-in, and its name.
type End = (&'static str, fn(&Runtime));

#[test]
fn a_mount_ends_with_every_nand_sign_in_and_signs_in_again() {
    let pin_off_and_on = |runtime: &Runtime| {
        runtime.state.edit_settings(|settings| settings.is_pin_enabled = false);
        runtime.state.edit_settings(|settings| settings.is_pin_enabled = true);
    };
    let ends: [End; 3] = [
        ("signed-out", |runtime| _ = runtime.state.sign_out_all()),
        ("nand-moved", move_nand_access),
        ("pin-moved", pin_off_and_on),
    ];
    for (name, asked) in CLIENTS {
        // The mount's PIN is still taken, or turned long ago.
        for ((end, reset), age) in ends.into_iter().flat_map(|end| [(end, 0), (end, 2)]) {
            let what = format!("mount-{name}-{end}-{age}");
            let runtime = mountable(&with_nand(), &what);
            is_mounted(&runtime, PC, asked, MOUNTED, &what);
            turn(&runtime, 1..=age, |_| ());
            reset(&runtime);
            is_shut_out(&runtime, PC, asked, MOUNTED, &what);
            turn(&runtime, age + 1..=LONG, |_| is_shut_out(&runtime, PC, asked, MOUNTED, &what));
            assert_eq!(logged(&runtime, "wrong PIN"), 0, "{what}");
            let told = reply(&runtime, PC, &mount(MOUNTED));
            assert!(told.contains("PIN expired, enter the NAND PIN shown now"), "{what}: {told}");
            let shown = format!("{}", 200_000 + LONG);
            is_mounted(&runtime, PC, asked, &shown, &what);
        }
    }
}

#[test]
fn a_mount_left_while_nand_access_is_off_is_no_guesser() {
    let runtime = mountable(&with_nand(), "mount-nand-off");
    is_mounted(&runtime, PC, &FROM_WINDOWS, MOUNTED, "windows");
    runtime.state.edit_settings(|settings| settings.is_nand_on = false);
    for window in 1..LONG {
        show(&runtime, window, 100_000 + window);
        is_shut_out(&runtime, PC, &FROM_WINDOWS, MOUNTED, "windows");
    }
    assert_eq!(logged(&runtime, "wrong PIN"), 0);
    assert_eq!(status(&runtime, PC, &typed("100019")), 303, "the page PIN from that PC");
}

#[test]
fn mounts_left_across_starts_hold_neither_their_pcs_nor_a_new_phone() {
    for (name, asked) in CLIENTS {
        let mut runtime = mountable(&with_nand(), &format!("mount-left-{name}"));
        let pcs = [(PC, MOUNTED), (OTHER_PC, "200001")];
        is_mounted(&runtime, PC, asked, MOUNTED, name);
        turn(&runtime, 1..2, |_| ());
        is_mounted(&runtime, OTHER_PC, asked, "200001", name);
        for start in 1..=3 {
            let what = format!("mount-left-{name}-{start}");
            runtime = started_again(&runtime, &what);
            let first = 200_000 + start * 100;
            turn_from(&runtime, first, 1..LONG, |_| {
                pcs.iter().for_each(|(pc, pin)| is_shut_out(&runtime, *pc, asked, pin, &what));
            });
            assert_eq!(logged(&runtime, "wrong PIN"), 0, "{what}");
            for from in [PC, OTHER_PC, PHONE] {
                assert_eq!(status(&runtime, from, &typed("100019")), 303, "{what}: {from:?}");
            }
            // A third PC's sign-in keeps the dead PINs known.
            is_mounted(&runtime, PHONE, asked, &format!("{}", first + LONG - 1), &what);
        }
    }
}

#[test]
fn mounts_of_an_older_version_hold_neither_their_pcs_nor_a_new_phone() {
    let before = mountable(&Settings::default(), "mount-older-card");
    write_whole(before.card.as_ref(), SETTINGS_FILE, b"debug=on\nnand=on\nnand_pin=864209\n").unwrap();
    let runtime = started(before.card.as_ref(), "mount-older");
    turn(&runtime, 1..LONG, |_| {
        [PC, OTHER_PC].iter().for_each(|pc| is_shut_out(&runtime, *pc, &FROM_WINDOWS, "864209", "older"));
    });
    for from in [PC, OTHER_PC, PHONE] {
        assert_eq!(status(&runtime, from, &typed("100019")), 303, "{from:?}");
    }
}

#[test]
fn a_dead_pin_still_sent_stays_known_whoever_signs_in_meanwhile() {
    let runtime = mountable(&with_nand(), "mount-many");
    is_mounted(&runtime, PC, &FROM_PLAIN, MOUNTED, "plain");
    _ = runtime.state.sign_out_all();
    turn(&runtime, 1..LONG * 2, |window| {
        is_shut_out(&runtime, PC, &FROM_PLAIN, MOUNTED, "dead");
        is_mounted(&runtime, OTHER_PC, &FROM_PLAIN, &format!("{}", 200_000 + window), "another");
    });
    assert_eq!(logged(&runtime, "wrong PIN"), 0);
}

#[test]
fn a_mount_that_slept_is_no_guesser_whatever_one_script_signed_in_meanwhile() {
    let runtime = mountable(&with_nand(), "mount-slept");
    is_mounted(&runtime, PC, &FROM_PLAIN, MOUNTED, "plain");
    _ = runtime.state.sign_out_all();
    turn(&runtime, 1..LONG * 2, |window| {
        is_mounted(&runtime, OTHER_PC, &FROM_PLAIN, &format!("{}", 200_000 + window), "a script");
    });
    // Its PC wakes, and the mount asks on.
    turn(&runtime, LONG * 2..LONG * 2 + 8, |_| is_shut_out(&runtime, PC, &FROM_PLAIN, MOUNTED, "woken"));
    assert_eq!(logged(&runtime, "wrong PIN"), 0);
    assert_eq!(status(&runtime, PC, &typed(&format!("{}", 100_000 + LONG * 2 + 7))), 303);
}

#[test]
fn a_mount_in_use_keeps_its_standing_beside_many_newer_ones() {
    let runtime = mountable(&with_nand(), "mount-standing");
    is_mounted(&runtime, PC, &FROM_PLAIN, MOUNTED, "plain");
    turn(&runtime, 1..3, |_| ());
    for phone in 110..190 {
        assert_eq!(status(&runtime, [192, 168, 1, phone], &typed("100002")), 303);
        is_mounted(&runtime, PC, &FROM_PLAIN, MOUNTED, "plain");
    }
    pause(&runtime);
    is_mounted(&runtime, PC, &FROM_PLAIN, MOUNTED, "plain, in the pause");
}

/// Two guessers behind the pause for all.
fn pause(runtime: &Runtime) {
    (100..104).for_each(|guesser| guessed(runtime, [192, 168, 1, guesser], 5));
}

#[test]
fn a_mount_passes_a_pause_until_a_wrong_pin_from_its_pc() {
    let runtime = mountable(&with_nand(), "mount-pause");
    is_mounted(&runtime, PC, &FROM_PLAIN, MOUNTED, "plain");
    turn(&runtime, 1..3, |_| ());
    is_mounted(&runtime, PC, &FROM_PLAIN, MOUNTED, "plain, turned");
    pause(&runtime);
    assert_eq!(status(&runtime, PHONE, &mount("200002")), 429, "a new phone");
    is_mounted(&runtime, PC, &FROM_PLAIN, MOUNTED, "plain, in the pause");
    // Its PIN proves its PC once, not with each request.
    let guessed_at = mountable(&with_nand(), "mount-pause-guessed");
    is_mounted(&guessed_at, PC, &FROM_PLAIN, MOUNTED, "plain");
    turn(&guessed_at, 1..3, |_| ());
    assert_eq!(status(&guessed_at, PC, &mount("987650")), 401);
    is_mounted(&guessed_at, PC, &FROM_PLAIN, MOUNTED, "plain, after a guess");
    pause(&guessed_at);
    assert_eq!([mount("987651"), mount(MOUNTED)].map(|head| status(&guessed_at, PC, &head)), [429, 429]);
}

#[test]
fn a_mounts_own_pin_is_no_guess_past_a_pause_whatever_it_asks_for() {
    let runtime = mountable(&with_nand(), "mount-own");
    is_mounted(&runtime, PC, &FROM_PLAIN, MOUNTED, "plain");
    turn(&runtime, 1..4, |_| ());
    // Its PC mistypes in a browser, then types it right.
    assert_eq!(status(&runtime, PC, &typed("987653")), 401);
    assert_eq!(status(&runtime, PC, &typed("100003")), 303);
    pause(&runtime);
    let before = logged(&runtime, "wrong PIN");
    let root = mount(MOUNTED).replace("/!ctrnand", "/");
    for _ in 0..12 {
        assert_eq!([basic(MOUNTED), root.clone()].map(|head| status(&runtime, PC, &head)), [200, 207]);
        // Its page PIN passes no pause into NAND.
        assert_eq!(status(&runtime, PC, &mount(MOUNTED)), 429);
    }
    assert_eq!(logged(&runtime, "wrong PIN"), before);
    assert_eq!(status(&runtime, PC, &typed("100003")), 303, "the page PIN after it");
}

#[test]
fn past_a_pause_a_pin_in_use_answers_as_any_wrong_one() {
    let runtime = mountable(&with_nand(), "mount-oracle");
    is_mounted(&runtime, PC, &FROM_PLAIN, MOUNTED, "plain");
    turn(&runtime, 1..4, |_| ());
    is_mounted(&runtime, OTHER_PC, &FROM_PLAIN, "200003", "plain");
    // Past a pause the page PIN's holder reads no other.
    (60..68).for_each(|n| assert_eq!(status(&runtime, [192, 168, 1, n], &typed("100003")), 303));
    pause(&runtime);
    let answer = |n: u8, head: &str| {
        let before = logged(&runtime, "wrong PIN");
        let reply = reply(&runtime, [192, 168, 1, n], head);
        assert_eq!(logged(&runtime, "wrong PIN"), before + 1, "counted: {reply}");
        reply
    };
    assert!(answer(60, &basic("987650")).starts_with("HTTP/1.1 401"));
    assert_eq!(answer(61, &basic(MOUNTED)), answer(62, &basic("987651")));
    assert_eq!(answer(66, &basic("200003")), answer(67, &basic("987655")), "one still young");
    // One in use nowhere is expired, and free.
    let before = logged(&runtime, "wrong PIN");
    (0..9).for_each(|_| assert!(reply(&runtime, [192, 168, 1, 65], &basic("200001")).contains("PIN expired")));
    assert_eq!(logged(&runtime, "wrong PIN"), before);
    assert_eq!(answer(63, &typed(MOUNTED)), {
        let after = mountable(&with_nand(), "mount-oracle-form");
        reply(&after, PHONE, &typed("987652"))
    });
}

#[test]
fn a_wrong_pin_from_its_pc_ends_no_mount() {
    let runtime = mountable(&with_nand(), "mount-wrong");
    is_mounted(&runtime, PC, &FROM_MACOS, MOUNTED, "macos");
    turn(&runtime, 1..3, |_| ());
    for guess in ["987650", "987651", "987652"] {
        assert_eq!(status(&runtime, PC, &mount(guess)), 401);
        is_mounted(&runtime, PC, &FROM_MACOS, MOUNTED, guess);
    }
    // Locked by three more, its PC waits, the mount too.
    guessed(&runtime, PC, 3);
    assert_eq!(status(&runtime, PC, &mount(MOUNTED)), 429);
}
