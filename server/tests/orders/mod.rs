//! What the screen thread calls in the platform code.

use crate::scan::{find_function_body, mask_worker_closures, strip_comments_and_strings};
use crate::source::sources;
use crate::{INLINE_COMBINATORS, hits};

const PLAT: &str = "app/src/plat/";
const LOOP: &str = "app/src/run";

/// Called at the start, at the exit, or to sleep.
const MAY_WAIT: &[&str] = &["light_at_start", "new", "perform", "release", "sleep_when_asked", "speed_up_at_start"];

/// Handed to other threads by what the loop calls.
const ON_OTHER_THREADS: &[(&str, &str)] = &[("card.rs", "read_ctr"), ("card.rs", "read_twl"), ("mod.rs", "errands")];

/// What an `Arc` answers itself.
const OF_ARC: &[&str] = &["as_ref", "clone"];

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

/// More or fewer flag writes in `path` than its count.
fn flags_written(path: &str, code: &str) -> Vec<String> {
    let found = hits(code, FLAG_PATTERNS);
    let count = FLAG_WRITES.iter().find(|(name, _)| *name == path).map_or(0, |(_, count)| *count);
    if found.len() == count { Vec::new() } else { vec![format!("{path}: {count} flag writes expected: {found:#?}")] }
}

/// Shipped code by path, without comments and strings.
type Code = Vec<(String, String)>;

fn shipped() -> Code {
    let sources = sources();
    let shipped = sources.iter().filter(|source| !source.is_test());
    shipped.map(|source| (source.path.clone(), strip_comments_and_strings(source.shipped()))).collect()
}

/// A function of the platform code.
struct Function<'a> {
    file: &'a str,
    name: &'a str,
    is_method: bool,
    body: &'a str,
}

/// A call: what stands before its name, and how joined.
#[derive(Clone, Copy)]
struct Call<'a> {
    of: &'a str,
    is_path: bool,
    name: &'a str,
}

fn last_word(text: &str) -> &str {
    &text[text.rfind(|letter: char| !letter.is_ascii_alphanumeric() && letter != '_').map_or(0, |at| at + 1)..]
}

/// Every function in `code` that has a body.
fn functions<'a>(file: &'a str, code: &'a str) -> Vec<Function<'a>> {
    let named = code.match_indices("fn ").filter_map(|(at, word)| {
        let rest = &code[at..];
        let end = rest[word.len()..].find(['(', '<'])? + word.len();
        let name = &rest[word.len()..end];
        let (open, close) = find_function_body(rest, name)?;
        let first = rest[..open].split_once('(')?.1.split([',', ')']).next()?;
        Some(Function {
            file,
            name,
            is_method: last_word(first.split(':').next()?.trim()) == "self",
            body: &rest[open..close],
        })
    });
    named.collect()
}

/// Every call in `body`, macros and constructors left out.
fn calls(body: &str) -> Vec<Call<'_>> {
    let called = body.match_indices('(').filter_map(|(at, _)| {
        let name = last_word(&body[..at]);
        let before = body[..at].strip_suffix(name)?;
        if !name.starts_with(|letter: char| letter.is_ascii_lowercase()) || before.ends_with("fn ") {
            return None;
        }
        let (path, field) = (before.strip_suffix("::"), before.trim_end().strip_suffix('.'));
        Some(Call { of: path.or(field).map_or("", last_word), is_path: field.is_none(), name })
    });
    called.collect()
}

/// Module and own name of what `code` imports as `alias`.
fn imported<'a>(code: &'a str, alias: &str) -> Option<(&'a str, &'a str)> {
    let known = format!(" as {alias}");
    let (at, _) = code.match_indices(&known).find(|(at, _)| {
        !code[at + known.len()..].starts_with(|letter: char| letter.is_ascii_alphanumeric() || letter == '_')
    })?;
    let import = code[..at].rsplit(';').next()?.rsplit("use ").next()?;
    let module = import.split("::").find(|part| !["crate", "self", "super"].contains(&part.trim()))?;
    Some((module, last_word(import)))
}

/// The platform code, function by function.
struct Platform<'a> {
    files: Vec<(&'a str, &'a str)>,
    functions: Vec<Function<'a>>,
}

impl<'a> Platform<'a> {
    fn of(code: &'a Code) -> Platform<'a> {
        let files: Vec<(&str, &str)> =
            code.iter().filter_map(|(path, code)| Some((path.strip_prefix(PLAT)?, code.as_str()))).collect();
        let functions = files.iter().flat_map(|(file, code)| functions(file, code)).collect();
        Platform { files, functions }
    }

    fn named(&self, name: &str, is_wanted: impl Fn(&Function<'a>) -> bool) -> Vec<&Function<'a>> {
        self.functions.iter().filter(|function| function.name == name && is_wanted(function)).collect()
    }

    /// What `call` in `file` runs here; none for foreign code.
    fn reached(&self, file: &str, call: Call<'_>) -> Vec<&Function<'a>> {
        let Call { of, is_path, name } = call;
        let is_own = ["self", "Self", "Plat"].contains(&of);
        let is_bare = is_path && ["", "super", "plat"].contains(&of);
        if !is_own && !is_bare && is_path {
            let is_type = of.starts_with(|letter: char| letter.is_ascii_uppercase());
            let is_in = |function: &Function<'_>| match function.file.strip_prefix(of) {
                Some(rest) => rest == ".rs" || rest.starts_with('/'),
                None => is_type && function.file == file,
            };
            return self.named(name, |function| is_in(function) && (is_type || !function.is_method));
        }
        let is_kind =
            |function: &Function<'_>| if is_bare { !function.is_method } else { function.is_method || is_path };
        let near = self.named(name, |function| function.file == file && is_kind(function));
        let found = if near.is_empty() { self.named(name, is_kind) } else { near };
        if !found.is_empty() {
            return found;
        }
        // Known here under another name than its own.
        let code = self.files.iter().find(|(known, _)| *known == file).and_then(|(_, code)| imported(code, name));
        code.map_or_else(Vec::new, |(of, name)| self.reached(file, Call { of, is_path: true, name }))
    }
}

/// Service calls the loop reaches, and exceptions it met.
fn followed(code: &Code) -> (Vec<String>, Vec<String>) {
    let platform = Platform::of(code);
    let (mut faults, mut excepted) = (Vec::new(), Vec::new());
    let mut next = Vec::new();
    for (path, code) in code.iter().filter(|(path, _)| path.starts_with(LOOP)) {
        for call in calls(code).into_iter().filter(|call| ["plat", "Plat"].contains(&call.of)) {
            let found = platform.reached("mod.rs", call);
            if MAY_WAIT.contains(&call.name) {
                excepted.push(call.name.to_string());
            } else if found.is_empty() && !OF_ARC.contains(&call.name) {
                faults.push(format!("{path}: `{}` has no body in {PLAT}", call.name));
            } else {
                next.extend(found.into_iter().map(|function| (function, call.name.to_string())));
            }
        }
    }
    let mut seen: Vec<*const Function<'_>> = Vec::new();
    while let Some((function, trail)) = next.pop() {
        if ON_OTHER_THREADS.contains(&(function.file, function.name)) {
            excepted.push(function.name.to_string());
            continue;
        }
        if seen.contains(&std::ptr::from_ref(function)) {
            continue;
        }
        seen.push(function);
        let found = hits(function.body, SERVICE_PATTERNS);
        faults.extend(found.iter().map(|(_, call)| format!("{trail} ({}) waits for a service: {call}", function.file)));
        for call in calls(&mask_worker_closures(function.body, INLINE_COMBINATORS)) {
            let reached = platform.reached(function.file, call);
            next.extend(reached.into_iter().map(|function| (function, format!("{trail} > {}", call.name))));
        }
    }
    (faults, excepted)
}

fn services_called(code: &Code) -> Vec<String> {
    followed(code).0
}

fn flags_written_anywhere(code: &Code) -> Vec<String> {
    code.iter().flat_map(|(path, code)| flags_written(path, code)).collect()
}

#[test]
fn the_screen_thread_orders_service_calls_and_makes_none() {
    let (faults, excepted) = followed(&shipped());
    assert!(faults.is_empty(), "{faults:#?}");
    let exceptions = MAY_WAIT.iter().chain(ON_OTHER_THREADS.iter().map(|(_, name)| name));
    let idle: Vec<_> = exceptions.filter(|name| !excepted.iter().any(|met| met == *name)).collect();
    assert!(idle.is_empty(), "exceptions the loop never meets: {idle:?}");
}

#[test]
fn only_the_main_loop_writes_the_applet_flags() {
    let faults = flags_written_anywhere(&shipped());
    assert!(faults.is_empty(), "{faults:#?}");
}

type Check = fn(&Code) -> Vec<String>;

/// Each is put at the start of a function, alone.
const FAULTS: &[(Check, &str, &str, &str)] = &[
    (services_called, "app/src/plat/mod.rs", "poll_status", "power::send_light();"),
    (services_called, "app/src/plat/mod.rs", "poll_status", "wifi::stay_connected(true);"),
    (services_called, "app/src/plat/mod.rs", "poll_status", "drop(wifi::ip());"),
    (services_called, "app/src/plat/mod.rs", "poll_status", "drop(card::slot());"),
    (services_called, "app/src/plat/mod.rs", "poll_status", "FSUSER_CardSlotIsInserted(slot);"),
    (services_called, "app/src/plat/mod.rs", "connect_soon", "power::send_light();"),
    (services_called, "app/src/plat/mod.rs", "dismiss", "power::send_light();"),
    // In a helper, in another file, and behind another name.
    (services_called, "app/src/plat/mod.rs", "poll_status", "self.asks(); } fn asks(&self) { ACU_GetStatus(status);"),
    (services_called, "app/src/plat/led.rs", "take_failure", "PTMU_GetBatteryLevel(level);"),
    (services_called, "app/src/plat/clock.rs", "system_time", "PTMU_GetBatteryLevel(level);"),
    (services_called, "app/src/plat/sound.rs", "take_held", "PTMU_GetBatteryLevel(level);"),
    (services_called, "app/src/plat/sound.rs", "close", "PTMU_GetBatteryLevel(level);"),
    // A name the check cannot follow.
    (services_called, "app/src/run/light.rs", "guard_work", "plat::nobody_knows();"),
    (flags_written_anywhere, "app/src/plat/power.rs", "hook_apt", "aptJumpToHomeMenu();"),
    (flags_written_anywhere, "app/src/plat/power.rs", "hook_apt", "aptSetHomeAllowed(true);"),
    (flags_written_anywhere, "app/src/run/light.rs", "guard_work", "self.apt.set_home_allowed(true);"),
];

#[test]
fn a_service_call_or_a_flag_write_out_of_place_is_found() {
    let shipped = shipped();
    for (check, path, name, fault) in FAULTS {
        let mut code = shipped.clone();
        let (_, text) = code.iter_mut().find(|(known, _)| known == path).unwrap();
        let (open, _) = find_function_body(text, name).unwrap();
        text.insert_str(open + 1, &format!(" {fault} "));
        assert!(!check(&code).is_empty(), "{fault} in `{name}`");
    }
}
