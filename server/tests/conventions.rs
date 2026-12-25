//! The project's written rules, checked against every source file.

#![expect(clippy::unwrap_used, reason = "a failure here fails the test")]

mod pages;
#[expect(dead_code, reason = "the rule tests use the rest")]
mod source;

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use pages::{PAGES, WEB, page, page_colours, page_words, parts};
use source::{Source, THIRD_PARTY, calls, root, sources, tracked};

const MAX_FILE_LINES: usize = 500;
/// Code held to it: Rust, the pages and their parts, the tools.
const SIZED: [&str; 6] = ["rs", "html", "css", "js", "py", "sh"];

/// Size each oversized file may not pass.
const LONG_FILES: &[(&str, usize)] = &[];

/// Most `let _ =` outside tests, per crate.
const DISCARDED_RESULTS: &[(&str, usize)] = &[("app", 23), ("lang", 0), ("server", 12), ("ui", 0)];

/// Most uses of real time in a file's tests, and why.
const TIMED: &[(&str, usize, &str)] = &[
    ("app/src/nav/jobs/tests.rs", 1, "allows a countdown what has passed"),
    ("app/src/platform/card/tests.rs", 2, "polls under a limit of its own"),
    ("app/src/platform/lifecycle/tests.rs", 1, "polls under the shared limit"),
    ("server/src/auth/tests/proofs.rs", 3, "lets threads race, at a moment that varies"),
    ("server/src/homebrew/response/tests.rs", 1, "a site that sends slowly"),
    ("server/src/install/errand/tests.rs", 1, "time in which a wrong order would show"),
    ("server/src/install/tests.rs", 1, "lets the queue fall asleep first"),
    ("server/src/net/https/tests.rs", 1, "a line that pauses"),
    ("server/src/net/waits.rs", 3, "sockets that take time, and time that must not count"),
    ("server/src/pump/mod.rs", 1, "a card that writes slowly"),
    ("server/src/pump/upload/tests.rs", 3, "senders that pause, and time in which a wrong flush would show"),
    ("server/src/tests/waiting.rs", 3, "the one sleep, and the one upper bound"),
    ("server/tests/loopback/downloads.rs", 1, "a card that reads slowly"),
    ("server/tests/loopback/net.rs", 3, "lets a connection fall idle first"),
    ("server/tests/loopback/title_room.rs", 1, "an upload at an uneven pace"),
    ("server/tests/nonblocking.rs", 2, "names what it bans"),
    ("ui/tests/qr_console.rs", 1, "prints a time, asserts none"),
    ("ui/tests/qr_hostile.rs", 2, "prints times, asserts none"),
];

/// The console layer and the host stand-in.
const UNSAFE_HOMES: &[&str] = &["app/src/plat/", "server/src/host/ffi.rs"];

/// Unsafe Rust functions that have no safe form.
const UNSAFE_RUST_CALLS: &[&str] = &["TcpListener::from_raw_fd", "TcpStream::from_raw_fd", "Box::from_raw"];

/// What needs care for other threads, and its homes.
const SHARED_WITH_THREADS: [(&str, &[&str]); 6] = [
    ("socInit(", &["app/src/plat/sockets.rs"]),
    ("LinearAllocator::free_space(", &["app/src/plat/linear.rs"]),
    ("LinearAllocator", &["app/src/plat/linear.rs", "app/src/plat/screen.rs"]),
    // One session stays open, so no thread closes the last.
    ("ptmSysmInit", &["app/src/plat/mod.rs"]),
    ("ptmSysmExit", &[]),
    ("PTMSysM::new", &["app/src/plat/power.rs"]),
];

/// The main loop's last fields, in the order they must drop.
const DROPPED_IN_ORDER: [&str; 3] = ["_console", "_sockets", "graphics"];

/// Who reads a file past `card::read_kept`, and why it may.
const READ_DIRECTLY: &[(&str, &str)] = &[
    ("app/src/nav/files/looks.rs", "a person's pictures"),
    ("app/src/whole.rs", "a note said once at start: an older one would be wrong"),
    ("server/src/api/debug/probe.rs", "its own test file, made a moment before"),
    ("server/src/config/file.rs", "falls back to the file being written"),
    ("server/src/ds/twilight/codes.rs", "the DS launcher's codes, never written"),
    ("server/src/dump.rs", "Luma3DS's dumps, never written"),
    ("server/src/files/asides.rs", "falls back to both files beside it"),
    ("server/src/firm/agb.rs", "Luma3DS's settings, saved as a person's file"),
    ("server/src/firm/patching.rs", "Luma3DS's settings, saved as a person's file"),
    ("server/src/games/", "put back as the app starts, the index made again"),
    ("server/src/homebrew/check.rs", "put back by its table's own check first"),
    ("server/src/install/link/part.rs", "falls back to the file set aside"),
    ("server/src/music/cover.rs", "a person's pictures"),
    ("server/src/music/firmware.rs", "made again from the console's own"),
    ("server/src/music/playlists/loading.rs", "the head of a file too large to read"),
    ("server/src/store/unistore/index.rs", "made again from the store's file"),
    ("server/src/text/edit.rs", "a person's file, put back at start"),
    ("server/src/titles/forwarder.rs", "inside a title"),
    ("server/src/titles/started.rs", "falls back to both files beside it"),
    ("server/src/undo/keep.rs", "a ticket copy, read back to compare"),
    ("server/src/undo/restore.rs", "a ticket copy, written once"),
];
/// Who writes or reads the card's room past `undo::Room`, and why.
const UNCOUNTED: &[(&str, &str)] = &[
    ("app/src/nav/music/playlists.rs", "a playlist, a short list too"),
    ("app/src/view.rs", "shown to a person"),
    ("app/src/whole.rs", "a short note"),
    ("server/src/api/status.rs", "shown to a person"),
    ("server/src/card.rs", "the app's own short lists"),
    ("server/src/dav/props.rs", "shown to a person, and an empty file"),
    ("server/src/files.rs", "a storage that is not the card"),
    ("server/src/files/tripwire.rs", "passes on what its caller counts"),
    ("server/src/homebrew/signed.rs", "a list of 2 MB at most, whose size nobody tells"),
    ("server/src/saves/hash.rs", "passes on what its caller counts"),
    ("server/src/saves/restore.rs", "inside a title's save, or the console's memory"),
    ("server/src/storage/", "passes on what its caller counts; none renames between storages"),
];
/// Ways an address would carry a PIN.
const PIN_IN_ADDRESS: [&str; 4] = ["?pin=", "&pin=", "?nand_pin=", "&nand_pin="];

/// The one network that samples of addresses name.
const SAMPLE_NETWORK: &str = "192.168.1.";

/// The one file that writes out colour values.
const THEME_TABLE: &str = "ui/themes.tsv";
/// Hex digits in a 0xRRGGBB colour, and in each of its channels.
const COLOUR_DIGITS: usize = 6;
const CHANNEL_DIGITS: usize = 2;

/// The one file that writes dates.
const TIME_MODULE: &str = "server/src/time.rs";
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
/// Format arguments that spell a date by hand.
const DATE_PARTS: [&str; 4] = ["{day", "{month", "{year", "format_day"];

fn ceiling(table: &[(&str, usize)], key: &str) -> usize {
    table.iter().find(|(name, _)| *name == key).map_or(0, |(_, most)| *most)
}

/// C functions a file imports or declares.
fn c_names(text: &str) -> HashSet<&str> {
    let mut names = HashSet::new();
    for library in ["use ctru_sys::", "use libc::"] {
        for list in text.split(library).skip(1).filter_map(|rest| rest.split(';').next()) {
            names.extend(list.split([',', '{', '}']).map(str::trim).filter(|name| !name.is_empty()));
        }
    }
    for block in text.split("unsafe extern \"C\" {").skip(1).filter_map(|rest| rest.split("\n}").next()) {
        let declared = block.split("fn ").skip(1).filter_map(|rest| rest.split('(').next());
        names.extend(declared.map(str::trim));
    }
    // A C function handed over as an argument.
    let handed = text.split(": unsafe extern \"C\" fn").filter_map(|before| before.rsplit(['(', ' ', ',']).next());
    names.extend(handed);
    names
}

/// How many 0xRRGGBB values `text` writes out, grouped or not.
fn colour_literals(text: &str) -> usize {
    let is_word = |character: char| character.is_alphanumeric() || character == '_';
    let is_colour = |(at, _): &(usize, &str)| {
        let literal: String =
            text[at + 2..].chars().take_while(|character| character.is_ascii_hexdigit() || *character == '_').collect();
        let groups: Vec<&str> = literal.split('_').collect();
        let is_paired = groups.len() == 1 || groups.iter().all(|group| group.len() == CHANNEL_DIGITS);
        !text[..*at].ends_with(is_word) && is_paired && groups.concat().len() == COLOUR_DIGITS
    };
    text.match_indices("0x").filter(is_colour).count()
}

/// What is wrong with the `unsafe` before `rest`.
fn unsafe_fault(before: &str, rest: &str, names: &HashSet<&str>) -> Option<String> {
    let rest = rest.trim_start();
    if before.ends_with("#[") || rest.starts_with("extern \"C\"") {
        return None;
    }
    let Some(body) = rest.strip_prefix('{') else {
        return Some(format!("not a block: unsafe {}", rest.lines().next().unwrap_or_default()));
    };
    let body = body.trim_start();
    let call = body.strip_prefix("let _ = ").unwrap_or(body).split('(').next().unwrap_or_default().trim();
    let name = call.rsplit("::").next().unwrap_or_default();
    let is_c = call.starts_with("libc::") || call.starts_with("ctru_sys::") || names.contains(name);
    (!is_c && !UNSAFE_RUST_CALLS.contains(&call)).then(|| format!("not a C call: {call}"))
}

fn unsafe_faults(source: &Source) -> Vec<String> {
    let names = c_names(&source.text);
    let code: String =
        source.text.lines().filter(|line| !line.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
    let mut faults = Vec::new();
    let mut parts = code.split("unsafe");
    let mut before = parts.next().unwrap_or_default();
    for rest in parts {
        let is_word = !rest.starts_with(|character: char| character.is_alphanumeric() || character == '_')
            && !before.ends_with(|character: char| character.is_alphanumeric() || character == '_');
        if is_word {
            faults.extend(unsafe_fault(before, rest, &names).map(|fault| format!("{}: {fault}", source.path)));
        }
        before = rest;
    }
    faults
}

#[test]
fn files_stay_small() {
    let is_sized = |path: &String| {
        Path::new(path).extension().is_some_and(|extension| SIZED.iter().any(|kind| extension == *kind))
    };
    let too_long = |path: String| {
        let lines = fs::read_to_string(root().join(&path)).ok()?.lines().count();
        let most = ceiling(LONG_FILES, &path).max(MAX_FILE_LINES);
        (lines > most).then(|| format!("{path} has {lines} lines, over {most}; split it by job"))
    };
    let is_ours = |path: &String| !path.starts_with(THIRD_PARTY);
    let faults: Vec<String> = tracked().into_iter().filter(is_ours).filter(is_sized).filter_map(too_long).collect();
    assert!(faults.is_empty(), "{faults:#?}");
}

#[test]
fn results_are_not_discarded() {
    let sources = sources();
    let over = |(name, most): &(&str, usize)| {
        let shipped = sources.iter().filter(|source| source.crate_name() == *name && !source.is_test());
        let found: usize = shipped.map(|source| source.shipped().matches("let _ =").count()).sum();
        (found > *most).then(|| format!("{name}: {found} discarded results, the ceiling is {most}"))
    };
    let faults: Vec<String> = DISCARDED_RESULTS.iter().filter_map(over).collect();
    assert!(faults.is_empty(), "{faults:#?}");
}

#[test]
fn unsafe_wraps_single_c_calls_in_its_homes() {
    let sources = sources();
    let outside = |source: &&Source| !UNSAFE_HOMES.iter().any(|home| source.path.starts_with(home));
    let strays: Vec<&str> = sources
        .iter()
        .filter(outside)
        .filter(|source| {
            source.text.contains("unsafe {") || source.text.contains("unsafe impl") || source.text.contains("unsafe fn")
        })
        .map(|source| source.path.as_str())
        .collect();
    assert!(strays.is_empty(), "unsafe outside its homes: {strays:?}");
    let faults: Vec<String> = sources.iter().filter(|source| !outside(source)).flat_map(unsafe_faults).collect();
    assert!(faults.is_empty(), "{faults:#?}");
}

#[test]
fn services_shared_with_threads_stay_in_their_homes() {
    let sources = sources();
    for (name, homes) in SHARED_WITH_THREADS {
        let users: Vec<&str> = sources
            .iter()
            .filter(|source| !source.is_test() && source.shipped().contains(name))
            .map(|source| source.path.as_str())
            .collect();
        assert_eq!(users, homes, "{name} is used outside its homes, or no longer in one");
    }
}

#[test]
fn a_thread_that_waits_for_a_lock_lets_lower_ones_run() {
    const SLEEP: &str = "svcSleepThread(";
    let is_rust = |path: &String| Path::new(path).extension().is_some_and(|extension| extension == "rs");
    // This test names what it bans.
    let rust = |path: &String| is_rust(path) && !path.ends_with("tests/conventions.rs");
    let read = |path: String| (fs::read_to_string(root().join(&path)).unwrap(), path);
    let sleepers: Vec<(String, String)> =
        tracked().into_iter().filter(rust).map(read).filter(|(text, _)| text.contains(SLEEP)).collect();
    assert!(sleepers.iter().any(|(_, path)| path.starts_with(THIRD_PARTY)), "std's yield is not read");
    // A zero sleep passes the core only to equal threads.
    let is_spinning = |(text, _): &&(String, String)| calls(text, SLEEP).any(|time| time.trim() == "0");
    let spinning: Vec<&String> = sleepers.iter().filter(is_spinning).map(|(_, path)| path).collect();
    assert!(spinning.is_empty(), "a lower thread that holds the lock never runs: {spinning:?}");
}

#[test]
fn the_main_loop_lets_go_of_the_console_before_its_services() {
    let text = fs::read_to_string(root().join("app/src/run.rs")).unwrap();
    let (_, rest) = text.split_once("pub struct Loop {").unwrap();
    let (fields, _) = rest.split_once("\n}").unwrap();
    let names = fields.lines().filter_map(|line| line.trim().split_once(": ").map(|(name, _)| name));
    let found: Vec<&str> = names.filter(|name| DROPPED_IN_ORDER.contains(name)).collect();
    assert_eq!(found, DROPPED_IN_ORDER, "fields drop in the order they stand");
}

#[test]
fn shipped_code_keeps_to_plain_names_and_stays_quiet() {
    let banned = ["fn get_", "println!", "eprintln!", "dbg!(", "todo!(", ".lock().unwrap()"];
    let fault = |source: &Source| {
        banned.iter().find(|word| source.shipped().contains(**word)).map(|word| format!("{}: {word}", source.path))
    };
    let faults: Vec<String> = sources().iter().filter(|source| !source.is_test()).filter_map(fault).collect();
    assert!(faults.is_empty(), "{faults:#?}");
}

#[test]
fn colours_are_written_only_in_the_theme_table() {
    assert_eq!(colour_literals("0x0E151C 0xFFFF 0x1F_FF_FF 0x12345678 x0xABCDEF 0x40_0000 0x2_0000"), 2);
    let fault =
        |source: &Source| (!source.is_test() && colour_literals(source.shipped()) > 0).then(|| source.path.clone());
    let faults: Vec<String> = sources().iter().filter_map(fault).collect();
    assert!(faults.is_empty(), "colours outside {THEME_TABLE}: {faults:#?}");
}

/// What in `line` writes a date by hand.
fn hand_written_date(line: &str) -> Option<String> {
    let digit_before =
        |at: usize| line[..at].trim_end_matches(' ').ends_with(|character: char| character.is_ascii_digit());
    let digit_after =
        |end: usize| line[end..].trim_start_matches(' ').starts_with(|character: char| character.is_ascii_digit());
    let month = MONTHS.iter().find_map(|month| {
        let quoted = line.contains(&format!("\"{month}\""));
        let is_word = |at: usize| line[at..].starts_with(|character: char| character.is_ascii_alphabetic());
        let spelled = |(at, _): (usize, &str)| {
            !is_word(at + month.len()) && !line[..at].ends_with(|character: char| character.is_ascii_alphabetic())
        };
        let beside = line.match_indices(month).filter(|found| spelled(*found));
        let beside = beside.into_iter().any(|(at, _)| digit_before(at) || digit_after(at + month.len()));
        (quoted || beside).then(|| (*month).to_string())
    });
    let part = DATE_PARTS.iter().find(|part| line.contains(**part)).map(|part| (*part).to_string());
    let bytes = line.as_bytes();
    let numeric = (0..bytes.len().saturating_sub(9)).find_map(|at| {
        let ten = &bytes[at..at + 10];
        let is_day_first = ten.iter().enumerate().all(|(i, byte)| match i {
            2 | 5 => matches!(byte, b'/' | b'.'),
            _ => byte.is_ascii_digit(),
        });
        is_day_first.then(|| String::from_utf8_lossy(ten).into_owned())
    });
    month.or(part).or(numeric)
}

#[test]
fn dates_are_written_only_in_the_time_module() {
    assert_eq!(hand_written_date("format!(\"{day:02}\")").as_deref(), Some("{day"));
    assert_eq!(hand_written_date("let d = \"26 Nov 2026\";").as_deref(), Some("Nov"));
    assert_eq!(hand_written_date("[\"Jan\", \"Feb\"]").as_deref(), Some("Jan"));
    assert_eq!(hand_written_date("\"Sep 30, 2013\"").as_deref(), Some("Sep"));
    assert_eq!(hand_written_date("on 27.05.2052 at noon").as_deref(), Some("27.05.2052"));
    assert_eq!(hand_written_date("Mark the Decision on May Day, 2026-11-27 and 192.168.1.20"), None);
    let fault = |source: &Source| {
        let code = source.text.lines().enumerate().filter(|(_, line)| !line.trim_start().starts_with("//"));
        let line = code.into_iter().find_map(|(at, line)| Some((at + 1, hand_written_date(line)?)))?;
        Some(format!("{}:{}: {}", source.path, line.0, line.1))
    };
    let faults: Vec<String> = sources().iter().filter(|source| source.path != TIME_MODULE).filter_map(fault).collect();
    assert!(faults.is_empty(), "dates written outside {TIME_MODULE}: {faults:#?}");
}

#[test]
fn pages_take_their_colours_from_the_theme_table() {
    let sample = "a { color: #fff; background: #10203088 } #add-1 &#8230; white-space: pre; b { color: white }";
    assert_eq!(page_colours(sample), ["#fff", "#10203088", "white"]);
    let colours = |name: &&str| {
        page_colours(&page(name)).into_iter().map(|colour| format!("{name}: {colour}")).collect::<Vec<_>>()
    };
    let faults: Vec<String> = PAGES.iter().flat_map(colours).collect();
    assert!(faults.is_empty(), "colours outside {THEME_TABLE}: {faults:#?}");
}

#[test]
fn pages_mark_their_words() {
    assert_eq!(page_words("<p>{{t.tab_files}} · 3</p><b title=\"Size\">x</b>"), ["x", "Size"]);
    let script =
        "<script>\n  // It's \"Spelled\".\n  a(\"x-requested-with\", 'Cancel', \"Not found\", \"Wait…\")</script>";
    assert_eq!(page_words(script), ["Cancel", "Not found", "Wait…"]);
    let words =
        |name: &&str| page_words(&page(name)).into_iter().map(|word| format!("{name}: {word}")).collect::<Vec<_>>();
    let faults: Vec<String> = PAGES.iter().flat_map(words).collect();
    assert!(faults.is_empty(), "words not taken from the text table: {faults:#?}");
}

#[test]
fn every_web_file_is_a_page_or_a_part() {
    let read = |name: &&str| fs::read_to_string(root().join(WEB).join(name)).unwrap();
    let pages: Vec<String> = PAGES.iter().map(read).collect();
    let named: HashSet<&str> = PAGES.into_iter().chain(pages.iter().flat_map(|page| parts(page))).collect();
    let folder = format!("{WEB}/");
    let tracked = tracked();
    let strays: Vec<&str> = tracked
        .iter()
        .filter_map(|path| path.strip_prefix(folder.as_str()))
        .filter(|name| !named.contains(name))
        .collect();
    assert!(strays.is_empty(), "files in {WEB} that no page puts in: {strays:?}");
}

#[test]
fn no_address_the_app_builds_or_the_pages_send_carries_a_pin() {
    let carries = |text: &str| PIN_IN_ADDRESS.iter().find(|spelled| text.contains(**spelled));
    assert_eq!(carries("format!(\"{url}/?pin={pin}\")"), Some(&"?pin="));
    assert_eq!(carries("fetch(\"/?x=1&nand_pin=\" + pin)"), Some(&"&nand_pin="));
    assert_eq!(carries("{url}/?ticket={ticket}\", body: \"pin=\" + pin"), None);
    let in_code = |source: &Source| {
        let spelled = carries(source.shipped())?;
        Some(format!("{}: {spelled}", source.path))
    };
    let faults: Vec<String> = sources().iter().filter(|source| !source.is_test()).filter_map(in_code).collect();
    assert!(faults.is_empty(), "a PIN in an address: {faults:#?}");
    let in_page = |name: &&str| carries(&page(name)).map(|spelled| format!("{name}: {spelled}"));
    let faults: Vec<String> = PAGES.iter().filter_map(in_page).collect();
    assert!(faults.is_empty(), "a PIN in an address: {faults:#?}");
}

/// How `text` reads a file without one set aside.
fn direct_read(text: &str) -> Option<String> {
    let by_name = |argument: &str| argument.ends_with("_FILE").then(|| format!("open({argument})"));
    let whole = ["read_capped(", ".read_all("].into_iter().find(|call| text.contains(call)).map(String::from);
    whole.or_else(|| calls(text, ".open(").find_map(by_name))
}

#[test]
fn kept_files_are_read_with_the_one_a_stopped_save_set_aside() {
    assert_eq!(direct_read("card::read_kept(fs, DONE_FILE, MOST)"), None);
    assert_eq!(direct_read("fs.open(path)?; fs.open(DONE_FILE)?").as_deref(), Some("open(DONE_FILE)"));
    let direct: Vec<(String, String)> = sources()
        .iter()
        .filter(|source| !source.is_test() && source.path != "server/src/card.rs")
        .filter(|source| !source.shipped().contains("card::put_back("))
        .filter_map(|source| Some((source.path.clone(), direct_read(source.shipped())?)))
        .collect();
    let excused = || READ_DIRECTLY.iter().map(|(path, _)| *path);
    let is_known = |path: &str| excused().any(|known| path.starts_with(known));
    let strays: Vec<&(String, String)> = direct.iter().filter(|(path, _)| !is_known(path)).collect();
    assert!(strays.is_empty(), "read through card::read_kept, or listed with a reason: {strays:#?}");
    let idle: Vec<&str> = excused().filter(|known| !direct.iter().any(|(path, _)| path.starts_with(known))).collect();
    assert!(idle.is_empty(), "listed, but read nothing directly: {idle:?}");
}

/// What the pages and their tests may hold: 192.168.1.x and bare schemes.
fn outside_address(text: &str) -> Option<&str> {
    let hosts = ["http://", "https://"].into_iter().flat_map(|scheme| text.split(scheme).skip(1));
    let host = |rest| {
        str::split(rest, |character: char| !character.is_alphanumeric() && !".-{}$[]_".contains(character)).next()
    };
    let is_ours = |host: &&str| host.is_empty() || host.starts_with(SAMPLE_NETWORK) || host.starts_with(['{', '$']);
    hosts.filter_map(host).find(|host| !is_ours(host))
}

#[test]
fn the_pages_name_no_site() {
    assert_eq!(outside_address("[{ address: \"https://games.example/{name}\" }]"), Some("games.example"));
    assert_eq!(outside_address("https:// \"http://\" + host http://192.168.1.30/{code} http://{name}/"), None);
    let covered = [WEB, "lang/", "server/failures.tsv", "server/messages.tsv", "tools/test_web_"];
    let holds = |path: &String| covered.iter().any(|start| path.starts_with(start));
    let fault = |path: String| {
        let text = fs::read_to_string(root().join(&path)).ok()?;
        outside_address(&text).map(|host| format!("{path}: {host}"))
    };
    let faults: Vec<String> = tracked().into_iter().filter(holds).filter_map(fault).collect();
    assert!(faults.is_empty(), "outside addresses: {faults:#?}");
}

/// How `text` writes to the card without a share of its room.
fn uncounted(text: &str) -> Option<&'static str> {
    let is_file = |call: &str| calls(text, call).any(|arguments| arguments.contains(','));
    let by_call = [".create(", ".append("].into_iter().find(|call| is_file(call));
    by_call.or_else(|| [".space()", "room: None", "(self, None,"].into_iter().find(|mark| text.contains(mark)))
}

#[test]
fn who_writes_to_the_card_holds_a_share_of_its_room() {
    assert_eq!(uncounted("room.open(fs, path, 0, size)?; names.append(&mut more)"), None);
    assert_eq!(uncounted("fs.create(path, Some(size))?"), Some(".create("));
    assert_eq!(uncounted("if fs.space()?.free < size {"), Some(".space()"));
    let is_apart =
        |path: &str| ["server/src/undo", "server/src/state/rooms.rs"].iter().any(|own| path.starts_with(own));
    let direct: Vec<(String, &str)> = sources()
        .iter()
        .filter(|source| !source.is_test() && !source.path.starts_with("ui/") && !is_apart(&source.path))
        .filter_map(|source| Some((source.path.clone(), uncounted(source.shipped())?)))
        .collect();
    let excused = || UNCOUNTED.iter().map(|(path, _)| *path);
    let strays: Vec<_> = direct.iter().filter(|(path, _)| !excused().any(|known| path.starts_with(known))).collect();
    assert!(strays.is_empty(), "write through undo::Room, or listed with a reason: {strays:#?}");
    let idle: Vec<&str> = excused().filter(|known| !direct.iter().any(|(path, _)| path.starts_with(known))).collect();
    assert!(idle.is_empty(), "listed, but writes nothing directly: {idle:?}");
}

/// Uses of real time that a slow machine can fail.
fn timed(text: &str) -> usize {
    let is_bound = |rest: &str| !rest.trim_start().starts_with('>');
    let bounds = text.split(".elapsed()").skip(1).filter(|rest| is_bound(rest)).count();
    let waits = ["thread::sleep", "linger(", "Instant::now() < "].map(|wait| text.matches(wait).count());
    bounds + waits.iter().sum::<usize>()
}

#[test]
fn no_test_depends_on_how_fast_the_machine_is() {
    assert_eq!(timed("assert!(asked.elapsed() < LIMIT); std::thread::sleep(PAUSE); linger(PAUSE)"), 3);
    assert_eq!(timed("wait_until(|| is_done(), \"it\"); assert!(asked.elapsed() >= PAUSE)"), 0);
    let start = |source: &Source| if source.is_test() { 0 } else { source.shipped().len() };
    let is_example = |source: &&Source| source.path.contains("/examples/");
    let all = sources();
    let of_tests = all.iter().filter(|source| !is_example(source));
    let found: Vec<_> = of_tests.map(|source| (&source.path, timed(&source.text[start(source)..]))).collect();
    let most = |path: &str| TIMED.iter().find(|(known, ..)| *known == path).map_or(0, |(_, most, _)| *most);
    let faults: Vec<_> = found.iter().filter(|(path, uses)| *uses != most(path)).collect();
    assert!(faults.is_empty(), "hold a gate, count, or pass the time in; TIMED only goes down: {faults:#?}");
}
