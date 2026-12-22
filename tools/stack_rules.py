"""Source-of-truth budgets, closure rules and allowlists for `check_stacks.py`."""

import os
import re

TRAMPOLINE_OVERHEAD = 2048
DEFAULT_MAX_RATIO = 0.75
DEFAULT_MAX_FRAME = 16384

# Known large frames that run only on 128 KiB or 256 KiB stacks.
FRAME_CEILINGS = {
    "ui::picture::new_jpeg": 32768,
}

# Dynamic SP allocation (`sub sp, sp, rX`) allowlist.
ALLOWED_DYNAMIC_SP = {"archive_rename"}

# Allowed callers of low-level thread creation primitives.
ALLOWED_PTHREAD_CREATE = (
    "app::plat::thread::",
    "<lzma_rust2::lzma2_reader_mt::Lzma2ReaderMt<",
)
ALLOWED_THREAD_CREATE = {"pthread_create", "ndspInit", "aptInit", "gspInit"}
ALLOWED_SVC_CREATE_THREAD = {"threadCreate"}
ALLOWED_STD_SPAWN = ("lzma_rust2::lzma2_reader_mt::Lzma2ReaderMt<",)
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
    "server::undo::shed::held_most",
    "server::saves::hash::walk",
    "server::saves::export::walk",
    "server::vfs::walk_below",
    "<server::config::registry::entry::Entry>::is_available",
    "server::auth::authorize",
    "<ui::edit::vim::Vim>::",
)

# Non-thread FnOnce<()> vtable shims (callbacks, CRT hooks, dormant 7z MT).
NON_THREAD_CLOSURES = (
    "<std::rt::lang_start<()>::",
    "<std::sys::personality::gcc::find_eh_action::",
    "<<ctru::services::",
    "<pthread_3ds::thread::pthread_create::",
    "<<app::plat::Plat as server::platform::threads::Threads>::spawn::",
    "<<server::install::Installer>::try_link::",
    "<<app::nav::music::views::scan::ScanJob>::run::",
    "<app::nav::music::resume::queue::build_resume_queue::",
    "<app::nav::lane::mark_finished as core::ops::function::FnOnce<()>>::",
    "<std::thread::lifecycle::spawn_unchecked<<lzma_rust2::lzma2_reader_mt::Lzma2ReaderMt<",
)

# Maps thread closure symbol patterns to (label, budget_key).
CLOSURE_RULES = (
    ("<<app::nav::lane::Lane<", "Screens>::shoot", "Screenshot", "Worker::Screenshot"),
    ("<<app::nav::lane::Lane<", "App>::start", "Server", "Worker::Server"),
    ("<<app::nav::lane::Lane<", "App>::let_go", "Server", "Worker::Server"),
    ("<<app::nav::lane::Lane<", "Exporting>::start", "Copy", "Worker::Copy"),
    ("<<app::nav::lane::Lane<", "Backups>::back_up", "Copy", "Worker::Copy"),
    ("<<app::nav::lane::Lane<", "Backups>::restore", "Copy", "Worker::Copy"),
    ("<<app::nav::lane::Lane<", "", "Lane", "Worker::Lane"),
    ("<app::plat::camera::open::", "", "Camera", "Camera"),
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
    ("<<app::platform::status::StatusSampler>::poll<", "", "Status", "Worker::Lane"),
    ("<<app::platform::status::StatusSampler>::poll_lid<", "", "Lid", "Worker::Lane"),
    ("<<app::plat::Plat>::wake::", "", "Titles", "Worker::Titles"),
    ("<<app::app::App>::tick_done::", "", "Keep", "Worker::Keep"),
    ("<<app::app::App>::delete_update::", "", "Keep", "Worker::Keep"),
    ("<<app::app::App>::decline_update::", "", "Keep", "Worker::Keep"),
    ("<<app::app::App>::let_go::", "", "Keep", "Worker::Keep"),
    ("<<app::app::App>::install_update::", "", "Lane", "Worker::Lane"),
    ("<<app::app::App>::delete_download::", "", "Lane", "Worker::Lane"),
    ("<<app::app::App>::download_update::", "", "UpdateCheck", "Worker::UpdateCheck"),
    ("<<app::app::App>::start_checks::", "", "UpdateCheck", "Worker::UpdateCheck"),
    ("<<app::app::App>::index_games::", "", "UpdateCheck", "Worker::UpdateCheck"),
    ("<<app::nav::titles::launch::retro::NotedJumps>::pump::", "", "Keep", "Worker::Keep"),
    ("<<app::nav::system::clocks::work::Work>::check::", "", "ClockCheck", "Worker::ClockCheck"),
    ("<<app::nav::system::clocks::work::Work>::change::", "", "ClockChange", "Worker::ClockChange"),
    ("<app::old_tickets::clear::", "", "OldTickets", "Worker::OldTickets"),
    ("<app::undo::spawn::", "", "Undo", "Worker::Move"),
    ("<app::nav::link::install::", "", "Lane", "Worker::Lane"),
    ("<app::nav::activity::options::resume::", "", "Lane", "Worker::Lane"),
    ("<app::nav::files::work::install::", "", "Lane", "Worker::Lane"),
    ("<app::nav::files::work::place::", "", "Place", "Worker::Place"),
    ("<app::nav::files::work::paste::", "", "Paste", "Worker::Copy"),
    ("<app::nav::files::work::delete::", "", "Delete", "Worker::Delete"),
    ("<app::nav::files::work::note_renames::", "", "Move", "Worker::Move"),
    ("<app::nav::files::work::extract::", "", "Extract", "Worker::Extract"),
    ("<app::nav::files::work::measure::", "", "Measure", "Worker::Measure"),
    ("<app::nav::files::work::convert::", "", "Convert", "Worker::Convert"),
    ("<app::nav::files::work::copy_ds::", "", "Copy", "Worker::Copy"),
    ("<<server::install::Installer>::wake_worker::", "", "InstallQueue", "Worker::InstallQueue"),
    ("<<server::install::Installer>::start_cleanup::", "", "InstallQueue", "Worker::InstallQueue"),
    ("<server::api::files::extract::", "", "Extract", "Worker::Extract"),
    ("<server::api::debug::probe::internet::", "", "SpeedTest", "Worker::SpeedTest"),
)

# Scoped non-chaining dynamic-dispatch rules: (trait_marker, caller_predicate).
TRAIT_DISPATCH = (
    (
        " as server::music::decode::Decoder>",
        lambda n: ("server::music::player" in n or "server::music::link" in n or "app::music::start::{closure" in n)
        and "Decoder>" not in n,
    ),
    (
        " as server::music::player::Output>",
        lambda n: ("server::music::player" in n or "server::music::link" in n or "app::music::start::{closure" in n)
        and "Output>" not in n,
    ),
    (" as server::x509::verify::Verify>", lambda n: "server::x509::" in n and "Verify>" not in n),
    (
        " as app::platform::Download>",
        lambda n: any(
            k in n for k in ("app::homebrew::run", "app::homebrew::update", "download_update", "start_checks")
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
                "server::api::debug::probe::fetch",
                "server::api::debug::probe::tls",
                "server::api::debug::probe::internet::{closure",
            )
        )
        and "Internet>" not in n,
    ),
    (
        " as server::platform::titles::Titles>",
        lambda n: any(
            m in n
            for m in (
                "server::storage::saves",
                "server::install::prefix",
                "server::music::firmware",
                "server::saves::",
                "server::undo::",
                "server::titles::",
                "app::nav::titles::",
                "app::nav::system::sweep::",
                "server::api::titles::",
                "server::api::backups::",
            )
        )
        and " as server::platform::" not in n,
    ),
    (
        " as server::platform::install::InstallSink>",
        lambda n: ("server::install::" in n or "server::pump::" in n) and " as server::platform::" not in n,
    ),
    (
        " as server::platform::sockets::Sockets>",
        lambda n: any(m in n for m in ("server::net::", "server::http::", "server::mdns::", "app::plat::http::"))
        and " as server::platform::" not in n,
    ),
    (
        " as server::platform::console::Console>",
        lambda n: ("server::api::" in n or "server::state::" in n) and " as server::platform::" not in n,
    ),
    (
        " as server::platform::fs::FileRead>",
        lambda n: any(
            m in n
            for m in (
                "server::archive::",
                "server::pump::download",
                "server::music::",
                "server::dav::",
                "server::install::",
                "server::titles::",
                "server::files::",
                "server::roms::",
                "server::saves::",
            )
        )
        and " as server::platform::" not in n,
    ),
    (
        " as server::platform::fs::FileWrite>",
        lambda n: any(
            m in n
            for m in (
                "server::archive::",
                "server::pump::upload",
                "server::dav::",
                "server::install::",
                "server::files::",
                "server::saves::",
            )
        )
        and " as server::platform::" not in n,
    ),
    (
        " as server::platform::fs::Fs>",
        lambda n: any(
            m in n
            for m in (
                "server::archive::",
                "server::browse::",
                "server::files::",
                "server::saves::",
                "server::dav::",
                "server::api::",
                "server::install::",
                "server::titles::",
                "server::undo::",
                "server::roms::",
                "server::vfs::",
                "server::card::",
                "server::music::",
                "app::nav::",
            )
        )
        and " as server::platform::" not in n,
    ),
)


def parse_const_usize(text, name):
    """Parses a `const NAME: usize = ...;` or `static NAME: usize = ...;` value."""
    pat = re.compile(rf"\b(?:const|static)\s+{re.escape(name)}\s*:\s*usize\s*=\s*(0x[0-9A-Fa-f_]+|\d[\d_]*)\s*;")
    match = pat.search(text)
    if not match:
        raise ValueError(f"{name} not found")
    return int(match.group(1).replace("_", ""), 0)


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


def classify_closure(name):
    """Maps a `FnOnce<()>>::call_once::{shim:vtable#0}` symbol to (label, budget_key) or None if unknown."""
    if any(name.startswith(prefix) for prefix in NON_THREAD_CLOSURES):
        return ("non-thread", None)
    for prefix, contains, label, budget_key in CLOSURE_RULES:
        if name.startswith(prefix) and (not contains or contains in name):
            return (label, budget_key)
    return None


def is_cold(name):
    return any(prefix in name for prefix in COLD_PREFIXES)
