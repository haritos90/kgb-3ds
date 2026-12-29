"""Source-of-truth budgets, closure rules and allowlists for `check_stacks.py`."""

import os
import re

import call_sites
import read_chains

TRAMPOLINE_OVERHEAD = 2048
DEFAULT_MAX_RATIO = 0.75
DEFAULT_MAX_FRAME = 16384
# An undecided call keeps every edge: more only blur.
MOST_UNDECIDED = 0.12

# After a panic: where std calls the hook, the hook, and what it keeps.
PANIC_HUB = "std::panicking::panic_with_hook"
HOOK = "app::plat::power::hook_panics::{closure#0}"
# Ours is set last, and calls the others on the screen's thread alone.
HOOKS = (HOOK, "ctru::applets::error::set_panic_hook::{closure#0}", "std::panicking::default_hook")
HOOK_SHIM = " as core::ops::function::FnOnce<(&std::panic::PanicHookInfo,)>>::call_once::{shim:vtable#0}"
KEEP = "app::crash::keep::<app::plat::bare::rest, app::plat::bare::add_panic>"
IS_SCREEN = "app::crash::is_screen"
# The unwinder's pointers go to these alone; the file's tables name them.
UNWINDER = ("_Unwind_", "__gnu_Unwind_", "unwind_phase2")
PERSONALITIES = ("rust_eh_personality", "__aeabi_unwind_cpp_pr0", "__aeabi_unwind_cpp_pr1", "__aeabi_unwind_cpp_pr2")
# A formatter is handed its writer second; these write on to the writer they hold.
FORMATTER_RE = re.compile(r" as core::fmt::\w+>::fmt$")
WRITERS = ("<server::dav::props::Escaped as core::fmt::Write>::write_str",)
# Each ends the app, without a hook.
ENDS = ("alloc::alloc::handle_alloc_error", "std::process::abort")
# So does a second panic: after the first, nothing of these counts.
LAST = (
    *ENDS,
    "core::panicking::",
    "core::slice::index::slice_index_fail",
    "alloc::raw_vec::handle_error",
    "std::panicking::begin_panic",
    "std::rt::begin_panic",
    "__rustc::rust_begin_unwind",
    PANIC_HUB,
    "_Unwind_Resume",
)

# Known large frames that run only on 128 KiB or 256 KiB stacks.
FRAME_CEILINGS = {
    "ui::picture::new_jpeg": 32768,
    # The panic hook runs on top of any thread's stack.
    KEEP: 1024,
}

# What `sub sp, sp, rX` takes at most in a function, and which function's comparison bounds it.
# A path of 1,024 units and its end, 2 bytes each, rounded to 8.
DYNAMIC_SP = {"archive_rename": (2056, "archive_utf16path", "#1024")}
# They go to the first thread's own stack and back.
SETS_SP = ("initSystem", "__ctru_exit")

# Allowed callers of low-level thread creation primitives.
ALLOWED_PTHREAD_CREATE = ("app::plat::thread::",)
ALLOWED_THREAD_CREATE = {"pthread_create", "ndspInit", "aptInit", "gspInit"}
ALLOWED_SVC_CREATE_THREAD = {"threadCreate"}
STD_SPAWN_CALLEES = (
    "std::thread::spawn<",
    "std::thread::spawn::",
    "<std::thread::Builder>::spawn",
    "std::thread::Builder::spawn",
    "std::thread::lifecycle::spawn_unchecked<",
)

# Cold panic and unwind paths excluded from normal stack depth and SCC noise.
COLD_PREFIXES = (
    "core::panicking::",
    "std::panicking::",
    "_Unwind_",
    "std::rt::begin_panic",
    "core::slice::index::slice_index_fail",
    "alloc::raw_vec::handle_error",
    "alloc::alloc::handle_alloc_error",
)

# Bounded recursive functions allowed in Tarjan SCC checks.
ALLOWED_SCC_PREFIXES = (
    "core::",
    "std::",
    "alloc::",
    "<core::",
    "<std::",
    "<alloc::",
    "sevenz_rust2::",
    "<sevenz_rust2::",
    # Vorbis codebook codeword lengths are 5-bit (1..=32), bounding stack to <= 2.5 KiB.
    "<lewton::huffman_tree::HuffTree>::insert_rec",
    "<lewton::huffman_tree::VorbisHuffmanTree>::load_from_array::traverse",
    "<lewton::huffman_tree::VorbisHuffmanTree>::load_from_array::uroll_traverse",
    "__sbprintf",
    "_vfiprintf_r",
    "<server::x509::path::Search>::above",
    "server::card::tree_bytes",
    "server::card::remove_tree",
    "server::files::weigh_folder",
    "server::files::copying::copy_counted",
    "server::files::asides::drop_aside",
    "<server::files::erase::Eraser>::erase",
    "server::music::folder::count_in",
    "server::undo::index::bytes_under",
    "server::undo::shed::held",
    "server::saves::hash::walk",
    "server::saves::export::walk",
    "server::vfs::walk_below",
    "<server::config::registry::entry::Entry>::is_available",
    "server::auth::authorize",
    "<ui::edit::vim::Vim>::",
)

# Non-thread FnOnce<()> vtable shims (callbacks, CRT hooks).
NON_THREAD_CLOSURES = (
    "<std::rt::lang_start<()>::",
    "<std::sys::personality::gcc::find_eh_action::",
    "<<ctru::services::",
    "<pthread_3ds::thread::pthread_create::",
    "<<app::plat::Plat as server::platform::threads::Threads>::spawn::",
    "<<server::install::Installer>::try_link::",
    "<<server::store::fetch::Web>::get::",
    "<server::store::catalog::sync::loader::stop_on::",
    "<server::net::waits::never as core::ops::function::FnOnce<()>>::",
    "<app::homebrew::run::newest::",
    "<<app::homebrew::run::Bring>::run::",
    "<<app::homebrew::run::TablesRun>::table::",
    "<<app::nav::store::placing::Source>::fetched::",
    "<<app::nav::music::views::scan::ScanJob>::run::",
    "<app::nav::music::resume::queue::build_resume_queue::",
    "<app::nav::lane::mark_finished as core::ops::function::FnOnce<()>>::",
    "<server::wrap::sync::web::stop_check::",
)

# Maps thread closure symbol patterns to (label, budget_key).
CLOSURE_RULES = (
    ("<<app::nav::lane::Lane<", "Screens>::save_shot", "Screenshot", "Worker::Screenshot"),
    ("<<app::nav::lane::Lane<", "App>::start", "Server", "Worker::Server"),
    ("<<app::nav::lane::Lane<", "App>::pass_leaving", "Server", "Worker::Server"),
    ("<<app::nav::lane::Lane<", "Exporting>::start", "Copy", "Worker::Copy"),
    ("<<app::nav::lane::Lane<", "Backups>::back_up", "Copy", "Worker::Copy"),
    ("<<app::nav::lane::Lane<", "Backups>::restore", "Copy", "Worker::Copy"),
    ("<<app::nav::lane::Lane<", "", "Lane", "Worker::Lane"),
    ("<app::plat::camera::start::", "", "Camera", "Camera"),
    ("<<app::plat::load::Load>::start::", "", "LoadSampler", "Sampler"),
    ("<<app::plat::Plat>::start::", "", "Poll", "Worker::Poll"),
    ("<<server::mdns::Responder>::start::", "", "Mdns", "Worker::Mdns"),
    ("<<server::net::Server>::start_with::", "", "Accept", "Worker::Accept"),
    ("<server::net::hire::", "", "Connection", "Worker::Connection"),
    ("<server::pump::download::spawn_loader::", "", "DownloadIo", "Worker::DownloadIo"),
    ("<server::pump::upload::spawn_writer<", "", "UploadIo", "Worker::UploadIo"),
    ("<<app::nav::scan::Scan>::open::", "", "Scan", "Worker::Scan"),
    ("<app::music::start::", "", "Music", "Worker::Music"),
    ("<<app::platform::card::CardWatcher>::watch<", "", "Card", "Worker::Card"),
    ("<<app::platform::standing::Standing>::pass<", "", "Standing", "Worker::Standing"),
    ("<<app::plat::Plat>::wake::", "", "Titles", "Worker::Titles"),
    ("<<app::app::App>::tick_done::", "", "Keep", "Worker::Keep"),
    ("<<app::app::App>::delete_update::", "", "Keep", "Worker::Keep"),
    ("<<app::app::App>::decline_update::", "", "Keep", "Worker::Keep"),
    ("<<app::app::App>::install_update::", "", "Lane", "Worker::Lane"),
    ("<<app::app::App>::delete_download::", "", "Lane", "Worker::Lane"),
    ("<<app::app::App>::download_update::", "", "UpdateCheck", "Worker::UpdateCheck"),
    ("<<app::homebrew::run::AppRun>::start::", "", "UpdateCheck", "Worker::UpdateCheck"),
    ("<<app::homebrew::tables::Tables>::start::", "", "UpdateCheck", "Worker::UpdateCheck"),
    ("<<app::nav::titles::launch::retro::NotedJumps>::pump::", "", "Keep", "Worker::Keep"),
    ("<<app::nav::system::clocks::work::Work>::check::", "", "ClockCheck", "Worker::ClockCheck"),
    ("<<app::nav::system::clocks::work::Work>::change::", "", "ClockChange", "Worker::ClockChange"),
    ("<app::old_tickets::clear::", "", "OldTickets", "Worker::OldTickets"),
    ("<app::trial::drop_kept_verdict::", "", "Keep", "Worker::Keep"),
    ("<app::crash::tell::", "", "Keep", "Worker::Keep"),
    ("<app::nav::system::test_crash::crash_worker::", "", "Lane", "Worker::Lane"),
    ("<app::undo::spawn::", "", "Undo", "Worker::Move"),
    ("<app::nav::link::install::", "", "Lane", "Worker::Lane"),
    ("<app::nav::jobs::options::resume::", "", "Lane", "Worker::Lane"),
    ("<app::nav::store::orders::install::", "", "Lane", "Worker::Lane"),
    ("<app::nav::store::orders::remove::", "", "Delete", "Worker::Delete"),
    ("<app::nav::store::orders::forget::", "", "Delete", "Worker::Delete"),
    ("<app::nav::files::work::install::", "", "Lane", "Worker::Lane"),
    ("<<app::nav::files::work::Chosen>::before::", "", "Lane", "Worker::Lane"),
    ("<app::nav::files::work::place::", "", "Place", "Worker::Place"),
    ("<app::nav::files::work::paste::", "", "Paste", "Worker::Copy"),
    ("<app::nav::files::work::delete::", "", "Delete", "Worker::Delete"),
    ("<app::nav::files::work::note_renames::", "", "Move", "Worker::Move"),
    ("<app::nav::files::work::extract::", "", "Extract", "Worker::Extract"),
    ("<app::nav::files::work::measure::", "", "Measure", "Worker::Measure"),
    ("<app::nav::files::work::convert::", "", "Convert", "Worker::Convert"),
    ("<app::nav::files::work::copy_ds::", "", "Copy", "Worker::Copy"),
    ("<app::nav::files::retro_install::install::", "", "Copy", "Worker::Copy"),
    ("<<server::install::Installer>::wake_worker::", "", "InstallQueue", "Worker::InstallQueue"),
    ("<<server::install::Installer>::start_cleanup::", "", "InstallQueue", "Worker::InstallQueue"),
    ("<server::api::files::extract::", "", "Extract", "Worker::Extract"),
    ("<server::api::debug::probe::internet::", "", "SpeedTest", "Worker::SpeedTest"),
)

# Platform traits any code of ours may reach through a pointer.
SHARED_TRAITS = (
    "titles::Titles",
    "install::InstallSink",
    "sockets::Sockets",
    "console::Console",
    "fs::FileRead",
    "fs::FileWrite",
    "fs::Fs",
    "threads::Threads",
)


# Identical code merges under any one trait's name.
TRAIT_OBJECT_DROP_RE = re.compile(
    r"<alloc::rcs::(?:arc::Arc|rc::Rc)<dyn .+>>::drop_slow"
    r"|core::ptr::drop_glue::<(?:core::option::Option<)*alloc::(?:boxed::Box|rcs::arc::Arc|rcs::rc::Rc)<dyn .+>"
)


def misnamed_drops(funcs, names):
    """The functions named as a trait object's drop whose code calls something else."""
    named = [(name, funcs[addr]) for addr, name in sorted(names.items()) if addr in funcs and TRAIT_OBJECT_DROP_RE.fullmatch(name)]
    return [name for name, fn in named if any(kinds != {call_sites.DROP} for _, kinds, _ in call_sites.sites(fn, funcs))]


# Code of ours that is handed nothing of the platform.
WITHOUT_PLATFORM = ("server::net::panic_text",)


def is_above_platform(name):
    """Whether `name` is code of ours, no layer of the platform itself."""
    return ("server::" in name or "app::" in name) and " as server::platform::" not in name and name not in WITHOUT_PLATFORM


# What the first thread runs, one after another.
ON_MAIN = ("initSystem", "app::main", "exit", "aptExitProcess")
# The part of a closure's name that makes it a thread's work.
THREAD_WORK = "FnOnce<()>>::call_once::{shim:vtable#0}"
# On a new thread's stack under its work, in order; no starter runs them.
RUN_JOB = "<alloc::boxed::Box<dyn core::ops::function::FnOnce<(), Output = ()> + core::marker::Send> as core::ops::function::FnOnce<()>>::call_once"
THREAD_BASE = (
    "_thread_begin",
    "pthread_3ds::thread::pthread_create::thread_start",
    "<pthread_3ds::thread::pthread_create::{closure#0} as core::ops::function::FnOnce<()>>::call_once::{shim:vtable#0}",
    "app::plat::thread::entry",
    RUN_JOB,
    "<<app::plat::Plat as server::platform::threads::Threads>::spawn::{closure#0} as core::ops::function::FnOnce<()>>::call_once::{shim:vtable#0}",
    RUN_JOB,
)


# What reads a `dyn Source` or hands one on, each under `server`.
SOURCE_READERS = ("cci::", "dav::", "homebrew::update::", "install::Installer>", "install::errand::", "install::http::", "install::link::going::")
SOURCE_READERS += ("install::link::read_head", "install::link::start::", "install::prefix::", "install::run::", "pump::", "store::fetch::")
SOURCE_READERS += ("store::run::", "upload::")

# Non-chaining dynamic-dispatch rules: (trait_marker, caller_predicate).
# The costly traits list their callers; a test finds those left out.
TRAIT_DISPATCH = (
    (
        " as server::music::decode::Decoder>",
        lambda n: ("server::music::player" in n or "server::music::link" in n or "app::music::start::{closure" in n)
        and "Decoder>" not in n,
    ),
    (
        " as server::music::player::types::Output>",
        lambda n: ("server::music::player" in n or "server::music::link" in n or "app::music::start::{closure" in n)
        and "Output>" not in n,
    ),
    (" as server::x509::verify::Verify>", lambda n: "server::x509::" in n and "Verify>" not in n),
    (" as server::pump::Source>", lambda n: is_above_platform(n) and any(f"server::{k}" in n for k in SOURCE_READERS)),
    (" as server::archive::Target>", lambda n: any(f"server::archive::{k}" in n for k in ("rar::extract", "sevenz::extract", "zip::extract", "unpack", "wants"))),
    (
        " as app::platform::Download>",
        lambda n: any(
            k in n
            for k in (
                "app::homebrew::run",
                "app::homebrew::tables",
                "app::homebrew::update",
                "app::nav::store::placing::",
                "download_update",
                "start_checks",
            )
        )
        and "Download>" not in n,
    ),
    (
        " as server::platform::internet::Internet>",
        lambda n: any(
            k in n
            for k in (
                "server::install::link::fetch",
                "Installer>::fetch_link",
                "server::store::fetch::",
                "server::store::catalog::sync::web::",
                "server::wrap::sync::web::",
                "server::api::debug::probe::fetch",
                "server::api::debug::probe::measure",
                "server::api::debug::probe::internet::{closure",
            )
        )
        and "Internet>" not in n,
    ),
    *((f" as server::platform::{trait}>", is_above_platform) for trait in SHARED_TRAITS),
)


HTTPS_STREAMS = ("server::net::https::Stream", "server::net::tls12::connection::Tls12", "app::plat::http::plain::Plain")
DUPLEX = "server::net::tls12::hop::Duplex"
# A body behind the one reader of all bodies: a closure that reads it.
ARRIVING = "server::homebrew::response::Arriving"
BODY_RE = re.compile(r"<server::(?:homebrew::response::ask_link|net::https::ask)<.*\(&mut \[u8\],\)>>::call_once")


def is_stream(name, kinds=("read::Read", "Read", "write::Write", "Write")):
    return any(f"::io::{kind}>" in name for kind in kinds)


# What unpacks a member, handed to where the member goes.
UNPACK_RE = re.compile(r"server::archive::\w+::extract(?:::\{closure#\d+\})+(?:::<.+>)?$")
UNPACK_SHIM = " as core::ops::function::FnOnce<(&mut server::archive::Output,)>>::call_once::{shim:vtable#0}"


# Calls through a wrapper: (what for, callee, caller).
STREAM_DISPATCH = (
    (
        "files of a storage",
        lambda n: "<app::plat::fs::Archive as server::platform::fs::Fs>" in n,
        lambda n: " as server::platform::fs::Fs>" in n and "app::plat::fs::Archive" not in n,
    ),
    ("reads of an archive", read_chains.is_reader, read_chains.is_caller),
    (
        "members of an archive",
        lambda n: UNPACK_RE.match(n) or n.startswith("<server::archive::") and n.endswith(UNPACK_SHIM),
        lambda n: "server::archive::write_file" in n or " as server::archive::Target>" in n,
    ),
    (
        "bytes of a connection",
        lambda n: BODY_RE.match(n) or any(stream in n for stream in HTTPS_STREAMS) and (is_stream(n) or f" as {DUPLEX}>" in n),
        # A body reads through a pointer although it is a reader itself.
        lambda n: any(name in n for name in (f"dyn {DUPLEX}", ARRIVING))
        or ("server::homebrew::response" in n or "app::plat::http::" in n)
        and not any(own in n for own in (" as core::io::", " as alloc::io::", f" as {DUPLEX}>")),
    ),
)


def dispatch_rules():
    """Every rule for a call through a trait: `(label, is_callee, is_caller)`."""
    marked = [(marker.removeprefix(" as ").removesuffix(">"), lambda n, m=marker: m in n and n not in THREAD_BASE, is_caller) for marker, is_caller in TRAIT_DISPATCH]
    return (*marked, *STREAM_DISPATCH)


def parse_const_usize(text, name):
    """Parses a `const NAME: usize = ...;` or `static NAME: usize = ...;` value."""
    pat = re.compile(rf"\b(?:const|static)\s+{re.escape(name)}\s*:\s*usize\s*=\s*(0x[0-9A-Fa-f_]+|\d[\d_]*)\s*;")
    match = pat.search(text)
    if not match:
        raise ValueError(f"{name} not found")
    return int(match.group(1).replace("_", ""), 0)


def most_coders(root):
    """The most coders in a row that the 7z reader accepts."""
    with open(os.path.join(root, "vendor/sevenz-rust2/src/reader.rs"), encoding="utf-8") as handle:
        return parse_const_usize(handle.read(), "MAX_CODERS_IN_A_ROW")


def parse_worker_roles(text):
    """Parses `Worker::role` arms from `server/src/platform/worker.rs`."""
    match = re.search(r"pub\s+fn\s+role\s*\(\s*self\s*\)\s*->\s*Role\s*\{(.*?)\n\s*\}", text, re.DOTALL)
    if not match:
        raise ValueError("Worker::role not found")
    mapping = {}
    for arm in re.finditer(r"((?:Worker::\w+(?:\s*\|\s*)?)+)\s*=>\s*Role::(\w+)", match.group(1)):
        role = arm.group(2)
        for worker in re.findall(r"Worker::\w+", arm.group(1)):
            mapping[worker] = role
    if not mapping:
        raise ValueError("no Worker::role arms parsed")
    return mapping


def load_budgets(root):
    """Loads source-of-truth stack sizes and worker-to-budget mappings from Rust sources."""
    with open(os.path.join(root, "app/src/plat/mod.rs"), encoding="utf-8") as handle:
        plat_mod = handle.read()
    with open(os.path.join(root, "app/src/plat/camera.rs"), encoding="utf-8") as handle:
        camera_rs = handle.read()
    with open(os.path.join(root, "app/src/plat/load.rs"), encoding="utf-8") as handle:
        load_rs = handle.read()
    with open(os.path.join(root, "server/src/platform/worker.rs"), encoding="utf-8") as handle:
        worker_rs = handle.read()

    role_bytes = {
        "Listen": parse_const_usize(plat_mod, "LISTEN_STACK_BYTES"),
        "Net": parse_const_usize(plat_mod, "NET_STACK_BYTES"),
        "Io": parse_const_usize(plat_mod, "IO_STACK_BYTES"),
        "Service": parse_const_usize(plat_mod, "SERVICE_STACK_BYTES"),
        "Sound": parse_const_usize(plat_mod, "SOUND_STACK_BYTES"),
        "Standing": parse_const_usize(plat_mod, "STANDING_STACK_BYTES"),
    }
    worker_roles = parse_worker_roles(worker_rs)
    budgets = {
        "Main": parse_const_usize(plat_mod, "__stacksize__"),
        "Camera": parse_const_usize(camera_rs, "STACK_BYTES"),
        "Sampler": parse_const_usize(load_rs, "SAMPLER_STACK_BYTES"),
    }
    for worker, role in worker_roles.items():
        if role not in role_bytes:
            raise ValueError(f"unknown Role::{role} for {worker}")
        budgets[worker] = role_bytes[role]
    return budgets


def parse_route_handlers(routes_rs_path):
    """Parses HTTP route handler paths from `server/src/routes.rs`."""
    with open(routes_rs_path, encoding="utf-8") as handle:
        text = handle.read()
    api_mods = set()
    for match in re.finditer(r"use\s+crate::api::(\{[^}]+\}|\w+)\s*;", text):
        raw = match.group(1).strip("{}")
        api_mods.update(part.strip() for part in raw.split(",") if part.strip())
    handlers = set()
    for match in re.finditer(r"(?:Route::api\([^,]+,\s*[^,]+,\s*|Run::Handler\()([a-zA-Z0-9_:]+)\)", text):
        ref = match.group(1)
        if "::" not in ref:
            continue
        head = ref.split("::", 1)[0]
        handlers.add(f"server::api::{ref}" if head in api_mods else f"server::{ref}")
    return handlers


def check_sevenz_single_thread(sevenz_rs_path):
    """Verifies every `ArchiveReader` in `sevenz.rs` enforces `set_thread_count(1)`."""
    with open(sevenz_rs_path, encoding="utf-8") as handle:
        text = handle.read()
    errors = []
    code = "\n".join(line.split("//", 1)[0] for line in text.splitlines())
    readers = len(re.findall(r"\bArchiveReader::", code))
    ones = len(re.findall(r"\.set_thread_count\s*\(\s*1\s*\)", code))
    bad = re.findall(r"\.set_thread_count\s*\(\s*(?!1\s*\))([^)]+)\)", code)
    if bad:
        errors.append(f"sevenz.rs calls set_thread_count with non-1 values: {bad}")
    if readers > 0 and ones < readers:
        errors.append(f"sevenz.rs constructs {readers} ArchiveReader(s) but calls set_thread_count(1) {ones} time(s)")
    return errors


def closure_rule(name):
    """The first rule that thread closure `name` matches, or None."""
    return next((rule for rule in CLOSURE_RULES if name.startswith(rule[0]) and rule[1] in name), None)


def unmatched_rules(names):
    """An error for each rule no symbol of `names` matches: its function moved or went."""
    names = set(names)
    used = {closure_rule(name) for name in names if "FnOnce<()>>::call_once::{shim:vtable#0}" in name}
    gone = [f"closure rule matches nothing: {rule[0]} {rule[1]}" for rule in CLOSURE_RULES if rule not in used]
    gone += [f"frame ceiling matches nothing: {name}" for name in FRAME_CEILINGS if name not in names]
    gone += [f"start of a thread matches nothing: {name}" for name in dict.fromkeys(THREAD_BASE) if name not in names]
    for label, is_callee, is_caller in dispatch_rules():
        gone += [f"trait rule with no {side}: {label}" for side, is_one in (("callee", is_callee), ("caller", is_caller)) if not any(map(is_one, names))]
    return gone


def classify_closure(name):
    """Maps a `FnOnce<()>>::call_once::{shim:vtable#0}` symbol to (label, budget_key) or None if unknown."""
    if any(name.startswith(prefix) for prefix in NON_THREAD_CLOSURES):
        return ("non-thread", None)
    rule = closure_rule(name)
    return rule and rule[2:]


def is_cold(name):
    return any(prefix in name for prefix in COLD_PREFIXES)
