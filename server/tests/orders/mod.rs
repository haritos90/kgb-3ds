//! What the screen thread calls in the platform code.

use std::fs;

use crate::hits;
use crate::scan::{find_function_body, strip_comments_and_strings};
use crate::source::{root, sources};

const PLAT: &str = "app/src/plat/";

/// Called by the loop, which must never wait in them.
const ORDERING_FUNCTIONS: &[(&str, &[&str])] = &[
    ("card.rs", &["watch_card"]),
    ("contract.rs", &["io"]),
    ("diag.rs", &["sample"]),
    ("info.rs", &["relaunches"]),
    ("keys.rs", &["buttons", "keys_repeating", "repeat_keys"]),
    (
        "mod.rs",
        &[
            "cached_status",
            "connect_soon",
            "dismiss",
            "is_dismissing",
            "is_lid_open",
            "is_status_busy",
            "lid_since",
            "pass",
            "poll_lid",
            "poll_status",
            "take_notes",
            "take_power",
            "take_relisten",
            "take_status",
        ],
    ),
    (
        "power.rs",
        &[
            "hook_apt",
            "is_close_ordered",
            "is_home_asked",
            "order_light",
            "order_speed",
            "take_home_rejected",
            "take_light_answer",
            "take_resumed",
            "take_woke",
        ],
    ),
    ("sound.rs", &["has_headphones", "resume", "take_held"]),
    ("titles.rs", &["load_titles"]),
];

/// Called at the start, at the exit, or to sleep.
const MAY_WAIT: &[&str] = &["light_at_start", "perform", "release", "sleep_when_asked", "speed_up_at_start"];

/// Service calls, and the functions around them.
const SERVICE_PATTERNS: &[&str] = &[
    "ACU_",
    "FSUSER_",
    "GSPLCD_",
    "HIDUSER_",
    "MCUHWC_",
    "NDMU_",
    "PTMU_",
    "gethostid",
    "osSetSpeedupEnable",
    "wifi::",
    "card::slot",
    "led::follow",
    "battery(",
    "battery_heat(",
    "ip()",
    "mcu_state(",
    "volume()",
    "read_pad(",
    "with_lcd(",
    " light(",
    ".send(",
    "send_light(",
    "send_speed(",
    "read_status(",
];

/// Writes of libctru's flags, which no lock guards.
const FLAG_PATTERNS: &[&str] = &[
    "aptSetHomeAllowed",
    "aptSetSleepAllowed",
    "JumpToHomeMenu",
    "set_home_allowed(",
    "apt.set_sleep_allowed(",
    "jump_to_home_menu(",
];

/// How often the main loop writes them, and where.
const FLAG_WRITES: &[(&str, usize)] = &[("app/src/run/close.rs", 2), ("app/src/run/light.rs", 3)];

/// Service calls in the loop's functions in `path`.
fn services_called(path: &str, code: &str) -> Vec<String> {
    let listed = path.strip_prefix(PLAT).and_then(|file| ORDERING_FUNCTIONS.iter().find(|(name, _)| *name == file));
    let mut faults = Vec::new();
    for name in listed.map_or(&[][..], |(_, names)| names) {
        let Some((open, end)) = find_function_body(code, name) else {
            faults.push(format!("{path}: no `{name}`"));
            continue;
        };
        let found = hits(&code[open..end], SERVICE_PATTERNS);
        faults.extend(found.iter().map(|(_, call)| format!("{path}: `{name}` waits for a service: {call}")));
    }
    faults
}

/// More or fewer flag writes in `path` than its count.
fn flags_written(path: &str, code: &str) -> Vec<String> {
    let found = hits(code, FLAG_PATTERNS);
    let count = FLAG_WRITES.iter().find(|(name, _)| *name == path).map_or(0, |(_, count)| *count);
    if found.len() == count { Vec::new() } else { vec![format!("{path}: {count} flag writes expected: {found:#?}")] }
}

type Check = fn(&str, &str) -> Vec<String>;

/// What `check` finds in all shipped code.
fn faults(check: Check) -> Vec<String> {
    let sources = sources();
    let shipped = sources.iter().filter(|source| !source.is_test());
    shipped.flat_map(|source| check(&source.path, &strip_comments_and_strings(source.shipped()))).collect()
}

#[test]
fn the_screen_thread_orders_service_calls_and_makes_none() {
    let found = faults(services_called);
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn only_the_main_loop_writes_the_applet_flags() {
    let found = faults(flags_written);
    assert!(found.is_empty(), "{found:#?}");
}

/// Names called right after `prefix` in `code`.
fn called<'a>(code: &'a str, prefix: &str) -> Vec<&'a str> {
    let after = code.match_indices(prefix).map(|(at, _)| &code[at + prefix.len()..]);
    let name = |rest: &'a str| {
        let end = rest.find(|letter: char| !letter.is_ascii_alphanumeric() && letter != '_')?;
        rest[end..].starts_with('(').then(|| &rest[..end])
    };
    after.filter_map(name).collect()
}

#[test]
fn every_platform_function_the_loop_calls_is_listed() {
    let sources = sources();
    let code_in = |folder: &str| -> String {
        let inside = sources.iter().filter(|source| !source.is_test() && source.path.starts_with(folder));
        inside.map(|source| strip_comments_and_strings(source.shipped())).collect()
    };
    let (main_loop, plat) = (code_in("app/src/run"), code_in(PLAT));
    let is_listed =
        |name: &&str| MAY_WAIT.contains(name) || ORDERING_FUNCTIONS.iter().any(|(_, names)| names.contains(name));
    let names: Vec<&str> = ["plat::", "plat."].iter().flat_map(|prefix| called(&main_loop, prefix)).collect();
    assert!(MAY_WAIT.iter().all(|name| names.contains(name)), "{names:?}");
    let unlisted: Vec<&&str> =
        names.iter().filter(|name| !is_listed(name) && find_function_body(&plat, name).is_some()).collect();
    assert!(unlisted.is_empty(), "neither listed nor excepted: {unlisted:?}");
}

/// Each is put at the start of a function, alone.
const FAULTS: &[(Check, &str, &str, &str)] = &[
    (services_called, "app/src/plat/mod.rs", "poll_status", "power::send_light();"),
    (services_called, "app/src/plat/mod.rs", "poll_status", "wifi::stay_connected(true);"),
    (services_called, "app/src/plat/mod.rs", "poll_status", "drop(wifi::ip());"),
    (services_called, "app/src/plat/mod.rs", "poll_status", "drop(card::slot());"),
    (services_called, "app/src/plat/mod.rs", "poll_status", "FSUSER_CardSlotIsInserted(slot);"),
    (services_called, "app/src/plat/mod.rs", "connect_soon", "power::send_light();"),
    (services_called, "app/src/plat/mod.rs", "dismiss", "power::send_light();"),
    (flags_written, "app/src/plat/power.rs", "hook_apt", "aptJumpToHomeMenu();"),
    (flags_written, "app/src/plat/power.rs", "hook_apt", "aptSetHomeAllowed(true);"),
    (flags_written, "app/src/run/light.rs", "guard_work", "self.apt.set_home_allowed(true);"),
];

#[test]
fn a_service_call_or_a_flag_write_out_of_place_is_found() {
    for (check, path, name, fault) in FAULTS {
        let code = strip_comments_and_strings(&fs::read_to_string(root().join(path)).unwrap());
        let (open, _) = find_function_body(&code, name).expect(name);
        assert!(check(path, &code).is_empty());
        let (before, after) = code.split_at(open + 1);
        assert!(!check(path, &format!("{before} {fault} {after}")).is_empty(), "{fault} in `{name}`");
    }
}
