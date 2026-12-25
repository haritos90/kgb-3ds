//! The main screen thread never blocks on I/O or IPC.

#![expect(clippy::unwrap_used, reason = "a failure here fails the test")]

mod scan;
#[expect(dead_code, reason = "the rule tests use the rest")]
mod source;

use std::fs;

use scan::{find_function_body, mask_allowlisted, mask_worker_closures, strip_comments_and_strings};
use source::{Source, root, sources};

/// Whole files under `app/src/` outside the main UI loop.
const SKIPPED_FILES: &[&str] = &[
    "app/src/plat/",
    "app/src/run/close.rs",
    "app/src/homebrew/run.rs",
    "app/src/nav/music/reading.rs",
    "app/src/nav/scan/reading.rs",
    "app/src/app/store/opener.rs",
    "app/src/nav/store/placing.rs",
    "app/src/nav/store/reading.rs",
    "app/src/undo.rs",
    "app/src/whole.rs",
];

/// Startup, shutdown and worker-only functions excluded per file.
const SKIPPED_FUNCTIONS: &[(&str, &str)] = &[
    ("app/src/app.rs", "trusting"),
    ("app/src/app.rs", "shut_down"),
    ("app/src/app.rs", "storages"),
    ("app/src/app/settings.rs", "keep_stored"),
    ("app/src/app/settings.rs", "flush_settings"),
    ("app/src/app/settings.rs", "save"),
    ("app/src/app/settings.rs", "read_views"),
    ("app/src/crash.rs", "tell"),
    ("app/src/done.rs", "restore"),
    ("app/src/done.rs", "keep_done"),
    ("app/src/homebrew.rs", "new"),
    ("app/src/trial.rs", "begin"),
    ("app/src/trial.rs", "finish_sized"),
    ("app/src/platform/lifecycle.rs", "wait_until_back"),
    ("app/src/platform/standing.rs", "work"),
    ("app/src/run.rs", "start"),
    ("app/src/update.rs", "leave_note"),
    ("app/src/nav/jobs/options.rs", "forget_off_thread"),
    ("app/src/nav/system/clocks/work.rs", "apply_change"),
    ("app/src/nav/system/settings.rs", "check_leaving_off_thread"),
    ("app/src/nav/files/chooser.rs", "nearest"),
    ("app/src/nav/files/storages.rs", "undo_bytes"),
    ("app/src/nav/files/typing.rs", "stat_folder"),
    ("app/src/nav/titles/homebrew.rs", "read"),
    ("app/src/nav/titles/played.rs", "reading"),
    ("app/src/nav/titles/launch/retro.rs", "take_back"),
    ("app/src/nav/titles/launch/retro.rs", "flush"),
    ("app/src/nav/titles/launch/retro.rs", "prepared"),
    ("app/src/nav/titles/launch/retro.rs", "prepare_game"),
    ("app/src/nav/titles/launch/retro.rs", "settle"),
    ("app/src/nav/titles/launch/retro.rs", "start_alone"),
    ("app/src/nav/titles/launch/retro.rs", "start"),
    ("app/src/nav/titles/launch/work.rs", "handover"),
    ("app/src/nav/titles/launch/work.rs", "prepare_homebrew"),
    ("app/src/nav/titles/launch/work.rs", "ds_ask"),
    ("app/src/nav/titles/launch/work.rs", "prepare_homebrew_start"),
    ("app/src/nav/titles/launch/work.rs", "prepare_ds_start"),
    ("app/src/nav/titles/launch/work.rs", "apply_rename"),
    ("app/src/nav/titles/launch/work.rs", "run"),
];

/// Impl blocks whose methods run strictly on workers.
const SKIPPED_IMPLS: &[(&str, &str)] = &[("app/src/app.rs", "Launch")];

/// Blocking wait calls banned on the main UI thread.
const WAIT_PATTERNS: &[&str] =
    &["thread::sleep(", ".join()", "wait_timeout(", "wait_locked(", "wait_while(", "std::fs::"];

/// Only dark-idle sleep in the main loop is allowed.
const WAIT_CEILINGS: &[(&str, usize)] = &[("app/src/run.rs", 1)];

/// Direct card, storage, settings and undo calls banned on UI.
const FS_PATTERNS: &[&str] = &[
    ".sd.as_ref()",
    ".storages.as_ref()",
    ".sd.space(",
    ".sd.read_all(",
    ".sd.write_all(",
    ".sd.mkdirs(",
    ".sd.stat(",
    ".sd.list(",
    ".sd.open(",
    ".sd.create(",
    ".sd.rename(",
    ".sd.remove_file(",
    ".sd.remove_dir(",
    "storages.stat(",
    "storages.space_of(",
    "storages.rename(",
    "storages.mkdir(",
    "storages.list(",
    "storages.open(",
    "storages.create(",
    "storages.remove_file(",
    "storages.remove_dir(",
    "card::write_whole(",
    "card::read_kept(",
    "card::remove_kept(",
    "card::put_back(",
    "card::create_empty(",
    "card::ensure_dir(",
    "settings.save(",
    ".save_beside(",
    "Settings::save(",
    "views::read(",
    "views::write(",
    "self.save(",
    "undo::entries(",
    "undo::leaving(",
    "undo_lock(",
    "state.reap_abandoned(",
    "declined::read(",
    "declined::keep(",
    "release::discard(",
    "has_import(",
    "side_files(",
    "Taken::read(",
    "Releases::kept(",
    "Placed::read(",
    "Launcher::read(",
    "KeptTable::read(",
    "twilight::prepare(",
    "retroarch::prepare(",
    "started::note(",
    "started::take_back(",
    "started::settle(",
    "handover.write(",
    "rename.apply(",
    "games::find(",
    "games::build(",
    "games::lookup(",
    "games::glance(",
    "games::check(",
    "check::check(",
    "reindex(",
    "KeptGames::read(",
    "Facts::read(",
    "check_facts(",
    "play_later::add(",
    "play_later::remove(",
    "play_later::entries(",
    "play_later::ids(",
    "play_later::listing(",
    "later::add(",
    "browse(",
    ".shelf().games(",
    "shelf.games(",
    "shelf.marks(",
    "shelf.listed(",
    "rows.window(",
    "rows.read(",
];

/// Direct card, storage, settings or undo calls stay zero.
const FS_CEILINGS: &[(&str, usize)] = &[];

/// Blocking console and installer calls banned on UI.
const PLATFORM_PATTERNS: &[&str] = &[
    "light_at_start(",
    "speed_up_at_start(",
    "send_light(",
    "send_speed(",
    "read_pad(",
    ".sample_lid(",
    "HOME.hold(",
    "plat::is_wifi_up(",
    "plat::connect_wifi(",
    "plat::stay_connected(",
    "live::network(",
    ".stay_connected(",
    ".open_storage(",
    ".nand_space(",
    ".battery(",
    ".fixed(",
    "plat.read_slow(",
    ".read_clocks(",
    ".open_camera(",
    ".play_history(",
    ".tell_homebrew_loader(",
    ".set_led(",
    ".system.info()",
    ".plat.info()",
    "installer.last_links(",
    "installer.install_links(",
    "installer.delete_download(",
    "installer.install_file(",
    "installer.install_chosen(",
    "installer.install_release(",
    "Installer::last_links(",
    "Installer::install_links(",
    "Installer::delete_download(",
    "Installer::install_file(",
    "Installer::install_chosen(",
    "Installer::install_release(",
    "store.install(",
    "store.noted(",
    "store.remove(",
    "opener.open(",
    "opener.noted(",
    "Removal::noted(",
    "Removal::listed(",
    "sources.load(",
    "sources.work(",
    "sources.remove(",
    "sources.catalogue(",
    "sources.open(",
    "sources.install(",
    "stores.load(",
    "stores.work(",
    "stores.remove(",
    "stores.catalogue(",
    "stores.open(",
    "stores.install(",
    "standing::owned(",
    "standing::claimed(",
    ".clash(",
    ".script_clash(",
    "self.installer().",
    "app.installer().",
];

/// Functions of `app/src/plat/` that the screen thread calls each frame.
const ORDERING_FUNCTIONS: &[(&str, &str)] = &[
    ("diag.rs", "sample"),
    ("mod.rs", "pass"),
    ("mod.rs", "poll_status"),
    ("mod.rs", "poll_lid"),
    ("mod.rs", "lid_since"),
    ("power.rs", "order_light"),
    ("power.rs", "order_speed"),
    ("power.rs", "take_light_answer"),
];

/// Service calls, and the functions around them.
const SERVICE_PATTERNS: &[&str] = &[
    "MCUHWC_",
    "HIDUSER_",
    "PTMU_",
    "GSPLCD_",
    "osSetSpeedupEnable",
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
const FLAG_PATTERNS: &[&str] =
    &["aptSetHomeAllowed", "aptSetSleepAllowed", "set_home_allowed(", "apt.set_sleep_allowed(", "jump_to_home_menu("];

/// What `Sources` answers from memory, on any thread.
const STORES_IN_MEMORY: [&str; 9] =
    ["list", "is_read", "has_room", "is_fetching", "is_waiting", "check", "add", "refresh", "check_at_start"];

/// Blocking platform or installer calls on UI stay zero.
const PLATFORM_CEILINGS: &[(&str, usize)] = &[];

/// Synchronous combinators whose `move ||` closures run inline.
const INLINE_COMBINATORS: &[&str] = &[
    ".map(",
    ".map_or_else(",
    ".and_then(",
    ".or_else(",
    ".ok_or_else(",
    ".unwrap_or_else(",
    ".filter(",
    ".then(",
    ".get_or_insert_with(",
];

fn ceiling(table: &[(&str, usize)], key: &str) -> usize {
    table.iter().find(|(name, _)| *name == key).map_or(0, |(_, most)| *most)
}

fn is_main_ui_file(source: &Source) -> bool {
    source.path.starts_with("app/src/")
        && !source.is_test()
        && !SKIPPED_FILES.iter().any(|skip| source.path.starts_with(skip))
}

/// Code of `source` that runs on the main UI thread.
fn main_ui_code(source: &Source) -> String {
    let stripped = strip_comments_and_strings(source.shipped());
    let masked = mask_allowlisted(&stripped, &source.path, SKIPPED_IMPLS, SKIPPED_FUNCTIONS);
    mask_worker_closures(&masked, INLINE_COMBINATORS)
}

/// Counts matches of `patterns` in `code`, returning line details.
fn hits(code: &str, patterns: &[&str]) -> Vec<(usize, String)> {
    let mut found = Vec::new();
    for (line, text) in code.lines().enumerate() {
        for &pattern in patterns {
            for _ in text.match_indices(pattern) {
                found.push((line + 1, format!("{pattern} ({})", text.trim())));
            }
        }
    }
    found
}

/// Asserts main-UI files stay within per-file pattern ceilings.
fn check_main_ui(patterns: &[&str], ceilings: &[(&str, usize)], label: &str) {
    let mut faults = Vec::new();
    for source in sources().iter().filter(|source| is_main_ui_file(source)) {
        let found = hits(&main_ui_code(source), patterns);
        let most = ceiling(ceilings, &source.path);
        if found.len() > most {
            let sample: Vec<String> = found.iter().map(|(line, text)| format!("L{line}: {text}")).collect();
            faults.push(format!("{}: {} {label} hits (ceiling {most}): {sample:?}", source.path, found.len()));
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
}

#[test]
fn scanner_masks_worker_closures_and_keeps_inline_calls() {
    let sample = r#"
        fn screen() {
            lane.start(app, move || app.sd.space());
            plat.spawn(Worker::Keep, Box::new(move || {
                thread::sleep(pause);
            }));
            let x = opt.ok_or_else(move || app.sd.read_all("/a"));
            let y = app.storages.stat("/b");
        }
    "#;
    let code = mask_worker_closures(&strip_comments_and_strings(sample), INLINE_COMBINATORS);
    assert!(hits(&code, WAIT_PATTERNS).is_empty());
    let fs_hits = hits(&code, FS_PATTERNS);
    assert_eq!(fs_hits.len(), 2, "{fs_hits:?}");
}

#[test]
fn every_skip_names_something() {
    let sources = sources();
    let has_match = |path: &str, impls: &[(&str, &str)], functions: &[(&str, &str)]| {
        sources.iter().filter(|source| source.path == path).any(|source| {
            let code = strip_comments_and_strings(source.shipped());
            mask_allowlisted(&code, path, impls, functions) != code
        })
    };
    let files = SKIPPED_FILES.iter().filter(|skip| !sources.iter().any(|source| source.path.starts_with(**skip)));
    let impls = SKIPPED_IMPLS.iter().filter(|skip| !has_match(skip.0, &[**skip], &[]));
    let functions = SKIPPED_FUNCTIONS.iter().filter(|skip| !has_match(skip.0, &[], &[**skip]));
    let mut idle: Vec<String> = files.map(ToString::to_string).collect();
    idle.extend(impls.chain(functions).map(|(path, name)| format!("{path}: {name}")));
    assert!(idle.is_empty(), "skips that match nothing: {idle:#?}");
}

#[test]
fn main_ui_never_sleeps_joins_or_waits() {
    check_main_ui(WAIT_PATTERNS, WAIT_CEILINGS, "wait");
}

#[test]
fn main_ui_does_not_call_fs_directly() {
    check_main_ui(FS_PATTERNS, FS_CEILINGS, "fs");
}

#[test]
fn main_ui_does_not_call_blocking_platform_or_installer_methods() {
    check_main_ui(PLATFORM_PATTERNS, PLATFORM_CEILINGS, "platform");
    let live = strip_comments_and_strings(&fs::read_to_string(root().join("app/src/plat/live.rs")).unwrap());
    let (open, end) = find_function_body(&live, "readings").expect("Plat::readings");
    let live_ipc = ["ACU_", "PTMU_", "MCUHWC_", "NDMU_", "gethostid", "wifi::ip", "wifi::is_up", "wifi::connect"];
    let live_hits = hits(&live[open..end], &live_ipc);
    assert!(live_hits.is_empty(), "blocking IPC in Plat::readings: {live_hits:#?}");
    let link = strip_comments_and_strings(&fs::read_to_string(root().join("server/src/install/link.rs")).unwrap());
    let (open, end) = find_function_body(&link, "own").expect("Installer::own");
    assert!(!link[open..end].contains(".info()"), "Installer::own must use cached_ip");
    let park = strip_comments_and_strings(&fs::read_to_string(root().join("server/src/install/park.rs")).unwrap());
    let (open, end) = find_function_body(&park, "expire_cancelled").expect("Installer::expire_cancelled");
    assert!(!park[open..end].contains("self.expire("), "expire_cancelled must wake InstallQueue");
}

#[test]
fn the_screen_thread_orders_service_calls_and_makes_none() {
    for (file, name) in ORDERING_FUNCTIONS {
        let code = fs::read_to_string(root().join("app/src/plat").join(file)).unwrap();
        let code = strip_comments_and_strings(&code);
        let (open, end) = find_function_body(&code, name).expect(name);
        let found = hits(&code[open..end], SERVICE_PATTERNS);
        assert!(found.is_empty(), "{file}: `{name}` waits for a service: {found:#?}");
    }
}

#[test]
fn only_the_main_loop_writes_the_applet_flags() {
    let sources = sources();
    let shipped = sources.iter().filter(|source| !source.is_test());
    let writers: Vec<&str> = shipped
        .filter(|source| !hits(&strip_comments_and_strings(source.shipped()), FLAG_PATTERNS).is_empty())
        .map(|source| source.path.as_str())
        .collect();
    assert_eq!(writers, ["app/src/run/close.rs", "app/src/run/light.rs"]);
}

#[test]
fn title_listing_recheck_stays_lock_free() {
    let listing = strip_comments_and_strings(&fs::read_to_string(root().join("server/src/titles/listing.rs")).unwrap());
    let (open, end) = find_function_body(&listing, "recheck").expect("Listing::recheck");
    let locks = listing[open..end].matches(".locked()").count();
    assert_eq!(locks, 0, "Listing::recheck locks {locks} times, expected 0");
    let install = strip_comments_and_strings(&fs::read_to_string(root().join("server/src/install/mod.rs")).unwrap());
    let (open, end) = find_function_body(&install, "start_waiting").expect("Installer::start_waiting");
    let io_calls = hits(&install[open..end], &["ensure_dir(", "has_leftovers("]).len();
    assert_eq!(io_calls, 0, "Installer::start_waiting has {io_calls} card calls, expected 0");
}

/// The code that keeps the added stores.
fn added_stores() -> String {
    let files = ["server/src/store/sources.rs", "server/src/store/sources/work.rs"];
    files.map(|file| strip_comments_and_strings(&fs::read_to_string(root().join(file)).unwrap())).concat()
}

#[test]
fn added_stores_are_asked_for_from_memory() {
    let code = added_stores();
    let card = [".fs", ".system", "card.", "working.", "loaded(", ".load(", ".keep(", ".save(", ".sweep(", ".work("];
    for name in STORES_IN_MEMORY.iter().chain(&["ask", "is_asked", "show"]) {
        let (open, end) = find_function_body(&code, name).expect(name);
        let found = hits(&code[open..end], &card);
        assert!(found.is_empty(), "Sources::{name} reaches the card: {found:#?}");
    }
}

#[test]
fn every_call_of_the_added_stores_is_from_memory_or_banned() {
    let code = added_stores();
    let calls = code.lines().filter_map(|line| line.trim().strip_prefix("pub fn ")?.split_once("(&self"));
    let names: Vec<&str> = calls.map(|(name, _)| name).collect();
    let is_banned =
        |name: &str| ["sources", "stores"].iter().all(|of| PLATFORM_PATTERNS.contains(&&*format!("{of}.{name}(")));
    let unsorted: Vec<_> = names.iter().filter(|name| STORES_IN_MEMORY.contains(*name) == is_banned(name)).collect();
    assert!(unsorted.is_empty(), "neither from memory nor banned, or both: {unsorted:?}");
    assert!(STORES_IN_MEMORY.iter().all(|name| names.contains(name)), "{names:?}");
}
