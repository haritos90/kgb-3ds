"""Tests that the stack check knows who may call each platform trait.

Run: python3 -I -m unittest discover -s tools -p "test_*.py"
"""
import contextlib
import io
import os
import re
import sys
import unittest
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
sys.path.insert(0, HERE)

import check_stacks
import elf_read
import stack_rules
from test_call_sites import function
from test_tables import image


def shipped_functions():
    """Each module of `server` and `app` above the platform, with its code."""
    layers = ("app::plat", "app::platform", "server::platform", "server::host")
    found = []
    for crate in ("server", "app"):
        source = os.path.join(ROOT, crate, "src")
        for folder, _, names in sorted(os.walk(source)):
            for name in sorted(names):
                parts = [crate, *os.path.relpath(os.path.join(folder, name), source).removesuffix(".rs").split(os.sep)]
                module = "::".join(part for part in parts if part not in ("lib", "main", "mod"))
                is_layer = any(module == layer or module.startswith(f"{layer}::") for layer in layers)
                if not name.endswith(".rs") or "tests" in parts or is_layer:
                    continue
                with open(os.path.join(folder, name), encoding="utf-8") as handle:
                    found.append((module, handle.read().split("#[cfg(test)]\nmod ", 1)[0]))
    return found


def functions_in(body):
    """The name and the text of each function of `body`, signature included."""
    return [(re.match(r"\w+", text).group(), text) for text in re.split(r"\bfn (?=\w)", body)[1:]]


def callers_in(body, ask):
    """The functions of `body` whose text matches `ask`."""
    return [name for name, text in functions_in(body) if re.search(ask, text)]


class TraitCallers(unittest.TestCase):
    def test_every_module_may_call_the_card_the_titles_and_the_sockets(self):
        calls = """
00100000 <caller>:
  100000: e24dd010 sub sp, sp, #16
  100004: e12fff33 blx r3
00100100 <callee>:
  100100: e24dd901 sub sp, sp, #4096
"""
        funcs = elf_read.parse_disasm(calls)
        traits = ("titles::Titles", "install::InstallSink", "sockets::Sockets", "console::Console")
        traits += ("fs::FileRead", "fs::FileWrite", "fs::Fs", "threads::Threads")
        missed = []
        for module in sorted({"::".join(module.split("::")[:2]) for module, _ in shipped_functions()}):
            for trait in traits:
                callee = f"<app::plat::Plat as server::platform::{trait}>::x"
                names = {0x100000: f"{module}::x", 0x100100: callee}
                _, found, _, _ = check_stacks.build_callgraph(funcs, names, {}, set())
                if 0x100100 not in found[0x100000]:
                    missed.append(f"{module} calling {trait}")
        self.assertEqual(missed, [])

    def test_every_caller_of_a_costly_trait_is_in_its_list(self):
        asks = {
            " as server::platform::internet::Internet>": r"\.(?:link|fetch|handshake)\([^;{]*\b[Tt]rust\b",
            " as app::platform::Download>": r"\bdyn Download\b",
            " as server::music::player::types::Output>": r"\bdyn Output\b",
            " as server::archive::Target>": r"\bdyn Target\b",
        }
        rules = dict(stack_rules.TRAIT_DISPATCH)
        for marker, ask in asks.items():
            callers = [f"{module}::{name}" for module, body in shipped_functions() for name in callers_in(body, ask)]
            self.assertTrue(callers, marker)
            self.assertEqual([name for name in callers if not rules[marker](name)], [], marker)

    def test_every_reader_of_a_source_is_in_its_list(self):
        may_call = dict(stack_rules.TRAIT_DISPATCH)[" as server::pump::Source>"]
        ask = r"\bdyn (?:\w+::)*Source\b|\bpump::upload|\bPrefix::read|\bput\(runtime|\.install_from\("
        callers = [(module, name) for module, body in shipped_functions() for name in callers_in(body, ask)]
        self.assertGreaterEqual(len(callers), 25)
        missed = [f"{module}::{name}" for module, name in callers if not may_call(f"{module}::{name}") and not may_call(f"<{module}::Installer>::{name}")]
        self.assertEqual(missed, [])

    # Pulls lines of the log.
    NO_SOURCE = "app::nav::system::log_reader::open"

    def test_a_reader_that_holds_its_source_in_a_field_is_in_its_list(self):
        may_call = dict(stack_rules.TRAIT_DISPATCH)[" as server::pump::Source>"]
        # `self.pull` is the type's own; the events of a JSON text take no buffer.
        ask = r"(?<!\bself)\.pull\((?!\))|\.read_now\("
        callers = [f"{module}::{name}" for module, body in shipped_functions() for name in callers_in(body, ask)]
        self.assertGreaterEqual(len(callers), 7)
        self.assertEqual([name for name in callers if not may_call(name)], [self.NO_SOURCE])

    def test_a_body_may_read_from_any_connection(self):
        is_callee, is_caller = next(rule[1:] for rule in stack_rules.dispatch_rules() if rule[0] == "bytes of a connection")
        duplex = "server::net::tls12::hop::Duplex"
        methods = [f"<{stream}<x> as {duplex}>::pull" for stream in stack_rules.HTTPS_STREAMS]
        body = f"<server::homebrew::response::Body<server::homebrew::response::Watched<&mut dyn {duplex}>> as alloc::io::read::Read>::read"
        shim = "::{closure#0} as core::ops::function::FnOnce<(&mut [u8],)>>::call_once::{shim:vtable#0}"
        closures = [f"<server::{name}<x>{shim}" for name in ("homebrew::response::ask_link", "net::https::ask")]
        self.assertEqual([(bool(is_callee(n)), is_caller(n)) for n in methods], [(True, False)] * len(methods))
        self.assertEqual((is_callee(body), is_caller(body)), (False, True))
        self.assertTrue(is_caller("<server::homebrew::response::Arriving as alloc::io::read::Read>::read"))
        self.assertTrue(all(map(is_callee, closures)))

    def test_every_update_worker_may_call_a_download(self):
        may_call = dict(stack_rules.TRAIT_DISPATCH)[" as app::platform::Download>"]
        roots = [root for root, _, _, budget in stack_rules.CLOSURE_RULES if budget == "Worker::UpdateCheck"]
        self.assertTrue(roots)
        self.assertEqual([root for root in roots if not may_call(root)], [])


class TraitObjectDrops(unittest.TestCase):
    """The compiler keeps any one name of merged functions."""

    ENTRY = "  100104: e5911000 ldr r1, [r1]\n"
    CODE = f"""
00100000 <root>:
  100000: e24dd010 sub sp, sp, #16
  100004: eb00003d bl 100100 <drop>
00100100 <drop>:
  100100: e5914004 ldr r4, [r1, #4]
{ENTRY}  10010c: e3510000 cmp r1, #0
  100110: 112fff31 blxne r1
00100200 <method>:
  100200: e24dd901 sub sp, sp, #16384
"""
    ANY = "dyn core::any::Any + core::marker::Sync + core::marker::Send"
    TRAITS = (ANY, "dyn server::platform::System", "dyn app::platform::Platform", "dyn server::music::player::types::Output")
    SHAPES = (
        "<alloc::rcs::arc::Arc<{}>>::drop_slow",
        "<alloc::rcs::rc::Rc<{}>>::drop_slow",
        "core::ptr::drop_glue::<alloc::boxed::Box<{}>>",
        "core::ptr::drop_glue::<alloc::boxed::Box<{}, app::plat::Pool>>",
        "core::ptr::drop_glue::<core::option::Option<alloc::boxed::Box<{}>>>",
        "core::ptr::drop_glue::<core::option::Option<core::option::Option<alloc::boxed::Box<{}>>>>",
        "core::ptr::drop_glue::<alloc::rcs::arc::Arc<{}>>",
        "core::ptr::drop_glue::<alloc::rcs::rc::Rc<{}>>",
    )
    WRITE = "core::ptr::drop_glue::<alloc::boxed::Box<dyn server::platform::fs::FileWrite>>"
    # Names of code that may do more than drop a trait object.
    OTHER_NAMES = (
        "core::ptr::drop_glue::<server::storage::romfs::RomFs>",
        "<alloc::rcs::arc::Arc<app::plat::poll::Poller>>::drop_slow",
        "core::ptr::drop_glue::<(alloc::boxed::Box<dyn server::platform::fs::FileRead>, app::app::App)>",
        "core::ptr::drop_glue::<alloc::boxed::Box<server::state::State>>",
        "core::ptr::drop_glue::<core::pin::Pin<alloc::boxed::Box<dyn server::platform::fs::FileRead>>>",
        "core::ptr::drop_glue::<alloc::rcs::arc::Weak<dyn server::platform::fs::Fs>>",
        "core::ptr::drop_glue::<core::result::Result<alloc::boxed::Box<dyn server::platform::fs::FileRead>, ()>>",
        "<alloc::boxed::Box<dyn core::ops::function::FnOnce<(server::http::reply::Out,)>> as core::ops::function::FnOnce<(server::http::reply::Out,)>>::call_once",
        f"{WRITE} [clone .cold]",
        f"<{WRITE} as server::Job>::run",
    )
    METHODS = (
        "<app::plat::Plat as server::platform::titles::Titles>::tickets",
        "<server::music::mp3::Mp3 as server::music::decode::Decoder>::open",
    )
    # Bodies that call something else than a table's first entry.
    OTHER_CODE = (
        "  100104: e591101c ldr r1, [r1, #28]\n",
        "  100104: e59d1000 ldr r1, [sp]\n",
        "  100104: e591101c ldr r1, [r1, #28]\n  100108: 15941000 ldrne r1, [r4]\n",
        *(
            f"  100104: e5911000 ldr r1, [r1]\n  100108: {change}\n"
            for change in (
                "e594100c ldr r1, [r4, #12]",
                "e8940007 ldm r4, {r0-r2}",
                "e1c400d0 ldrd r0, [r4]",
                "e0810392 umull r0, r1, r2, r3",
                "eb00007c bl 100300 <other>",
            )
        ),
    )

    def names(self, name, method):
        return {0x100000: f"<<app::platform::standing::Standing>::pass<x>::{ClosureRules.CLOSURE}", 0x100100: name, 0x100200: method}

    def verdict(self, name, method, code=CODE):
        """The check's result for a thread that calls `name`."""
        budgets = {"Main": 0x40000, "Worker::Standing": 0x3000}
        return check_stacks.analyze(elf_read.parse_disasm(code), self.names(name, method), {}, budgets, set(), coders=1)

    def assert_over_budget(self, name, code):
        errors, _ = self.verdict(name, self.METHODS[0], code)
        self.assertTrue(any("stack budget exceeded: Standing" in error for error in errors), (name, code))

    def test_the_verdict_is_the_same_under_each_name_of_one_code(self):
        named = [shape.format(trait) for shape in self.SHAPES for trait in self.TRAITS]
        for method in self.METHODS:
            for name in (*named, *self.OTHER_NAMES):
                self.assertEqual(self.verdict(name, method)[0], [], name)

    def test_a_call_of_a_method_counts_under_the_name_of_a_drop(self):
        for name in (self.WRITE, self.OTHER_NAMES[0]):
            for lines in self.OTHER_CODE:
                self.assert_over_budget(name, self.CODE.replace(self.ENTRY, lines))
            for call in ("blx r3", "blxeq r3", "blx lr", "bx r3"):
                more = f"  100114: e594{'e' if 'lr' in call else '3'}00c ldr {call.split()[1]}, [r4, #12]\n  100118: e12fff33 {call}\n"
                self.assert_over_budget(name, self.CODE.replace("00100200 <", f"{more}00100200 <"))

    def test_a_drops_name_over_other_code_is_noted(self):
        other = self.CODE.replace(self.ENTRY, self.OTHER_CODE[0])
        for name in [shape.format(trait) for shape in self.SHAPES for trait in self.TRAITS]:
            for code, noted in ((self.CODE, []), (other, [name])):
                found = stack_rules.misnamed_drops(elf_read.parse_disasm(code), self.names(name, "x"))
                self.assertEqual(found, noted, name)
        for name in self.OTHER_NAMES:
            self.assertEqual(stack_rules.misnamed_drops(elf_read.parse_disasm(other), self.names(name, "x")), [], name)

    def test_the_note_needs_no_option(self):
        for code, noted in ((self.CODE, False), (self.CODE.replace(self.ENTRY, self.OTHER_CODE[0]), True)):
            out = io.StringIO()
            with (
                mock.patch("elf_read.read_nm", return_value=(self.names(self.WRITE, self.METHODS[0]), {})),
                mock.patch("elf_read.read_objdump", return_value=code),
                mock.patch("elf_read.Elf32", return_value=image()),
                contextlib.redirect_stdout(out),
                contextlib.redirect_stderr(io.StringIO()),
            ):
                check_stacks.main(["--elf", __file__])
            self.assertEqual(f"note: not the drop its name says: {self.WRITE}" in out.getvalue(), noted)


class NewThreads(unittest.TestCase):
    """Who pays for the code between a thread's start and its work."""

    START, BODY = "<app::plat::Plat as server::platform::threads::Threads>::spawn", stack_rules.THREAD_BASE[5]
    ENTRY = "app::plat::thread::entry"

    def verdict(self, work=16, begun=16, entry=16, body=16, after=16, spawn=16, job=0, late="server::net::x"):
        """The errors for two threads: Standing runs `work`, Lane starts it."""
        bodies = (
            ("<app::nav::link::install::{closure#0} as core::ops::function::FnOnce<()>>::call_once::{shim:vtable#0}", begun, "ldr r3, [r1, #16]", "blx r3"),
            (self.START, spawn), (self.BODY, body, "bl 100400 <late>"), (self.ENTRY, entry), (late, after, "ldr r3, [r1, #12]", "blx r3"),
            (f"<<app::platform::standing::Standing>::pass<x>::{ClosureRules.CLOSURE}", work),
            ("<app::plat::Plat as server::platform::titles::Titles>::tickets", 12000), ("app::main", 16), (stack_rules.RUN_JOB, job),
        )
        places = {0x100000 + 0x100 * i: body for i, body in enumerate(bodies)}
        code = "".join(function(f"sub sp, sp, #{size}", *lines, start=at) for at, (_, size, *lines) in places.items())
        budgets = {"Main": 6000, "Worker::Standing": 0x3000, "Worker::Lane": 0x5000}
        return check_stacks.analyze(elf_read.parse_disasm(code), {at: name for at, (name, *_) in places.items()}, {}, budgets, set(), coders=1)[0]

    def test_a_start_is_not_charged_for_what_the_new_thread_runs(self):
        # Lane may use 15,360 B: 2,048 for its start, 12,016 for its deepest call.
        self.assertEqual(self.verdict(late="alloc::x"), [])
        self.assertEqual(self.verdict(body=1900, late="alloc::x"), [])
        exceeded = self.verdict(spawn=14000, late="alloc::x")
        self.assertEqual([error.split(" (")[0] for error in exceeded], ["stack budget exceeded: Lane"])

    def test_a_thread_is_charged_for_what_runs_after_its_work(self):
        exceeded = self.verdict(after=7200, late="alloc::x")
        self.assertEqual([error.split(" (")[0] for error in exceeded], ["stack budget exceeded: Standing"])
        # Code of ours may call a title's method.
        self.assertEqual([error.split(" (")[0] for error in self.verdict()], ["stack budget exceeded: Standing"])
        self.assertEqual(self.verdict(late="server::net::panic_text"), [])

    def test_the_start_of_a_thread_fits_in_what_is_counted_for_it(self):
        # The call of a job stands there twice.
        self.assertEqual(self.verdict(entry=1016, body=1016, job=8, late="alloc::x"), [])
        errors = self.verdict(entry=1024, body=1016, job=8, late="alloc::x")
        self.assertEqual(errors, ["a new thread's stack holds 2056 B under its work, more than the 2048 B counted for it"])

    def test_code_said_to_hold_no_platform_is_given_none(self):
        bodies = {f"{module}::{name}": text for module, body in shipped_functions() for name, text in functions_in(body)}
        for name in stack_rules.WITHOUT_PLATFORM:
            self.assertEqual(re.findall(r"\b(?:dyn|impl|self|static)\b[^,)]*", bodies[name].split("\n}")[0]), ["dyn std::any::Any + Send"], name)


class ClosureRules(unittest.TestCase):
    CLOSURE = "{closure#0} as core::ops::function::FnOnce<()>>::call_once::{shim:vtable#0}"

    def test_the_screenshot_is_measured_against_its_own_stack(self):
        lane = "<<app::nav::lane::Lane<core::result::Result<alloc::vec::Vec<alloc::string::String>, core::io::error::Error>>>"
        name = f"{lane}::start_as<<app::screen::Screens>::save_shot::{{closure#0}}>::{self.CLOSURE}"
        self.assertEqual(stack_rules.classify_closure(name), ("Screenshot", "Worker::Screenshot"))

    def test_a_rule_that_matches_nothing_is_reported(self):
        names = [f"{prefix}{contains}{self.CLOSURE}" for prefix, contains, _, _ in stack_rules.CLOSURE_RULES]
        ceilings = [*stack_rules.FRAME_CEILINGS, *self.DISPATCH, *stack_rules.THREAD_BASE]
        self.assertEqual(stack_rules.unmatched_rules(iter(names + ceilings)), [])
        gone = stack_rules.CLOSURE_RULES[0]
        errors = stack_rules.unmatched_rules(names[1:] + ceilings)
        self.assertEqual(errors, [f"closure rule matches nothing: {gone[0]} {gone[1]}"])
        errors = stack_rules.unmatched_rules(names + [f"{name}::<x>" for name in ceilings])
        rules = [("frame ceiling", stack_rules.FRAME_CEILINGS), ("start of a thread", dict.fromkeys(stack_rules.THREAD_BASE))]
        self.assertEqual(errors, [f"{rule} matches nothing: {name}" for rule, gone in rules for name in gone])

    # A callee of every trait rule, then a caller of each that names its own.
    DISPATCH = (
        *(f"<app::plat::Plat as server::platform::{trait}>::x" for trait in stack_rules.SHARED_TRAITS),
        "<server::music::mp3::Mp3 as server::music::decode::Decoder>::open",
        "<app::plat::sound::Sound as server::music::player::types::Output>::play",
        "<server::x509::rsa::Key as server::x509::verify::Verify>::verify",
        "<app::plat::http::Downloads as app::platform::Download>::get",
        "<app::plat::Plat as server::platform::internet::Internet>::open",
        "<app::plat::fs::Archive as server::platform::fs::Fs>::stat",
        "<sevenz_rust2::reader::BoundedReader<x> as alloc::io::read::Read>::read",
        "<server::net::https::Stream<x> as alloc::io::read::Read>::read",
        "server::music::player::run",
        "server::x509::path::walk",
        "app::homebrew::run::go",
        "<server::vfs::Served as server::platform::fs::Fs>::stat",
        "<server::http::connection::Connection as server::pump::Source>::pull",
        "server::pump::upload::fill_block",
        "<server::archive::Destination as server::archive::Target>::file",
        "server::archive::unpack",
        "server::archive::zip::extract::{closure#2}",
        "server::archive::write_file::{closure#0}",
        "server::homebrew::response::ask",
    )

    def test_a_trait_rule_without_a_callee_or_a_caller_is_reported(self):
        named = [f"{prefix}{contains}{self.CLOSURE}" for prefix, contains, _, _ in stack_rules.CLOSURE_RULES] + [*stack_rules.FRAME_CEILINGS, *stack_rules.THREAD_BASE]
        for gone, error in (
            ("<app::plat::sound::Sound as server::music::player::types::Output>::play", "no callee: server::music::player::types::Output"),
            ("<app::plat::Plat as server::platform::threads::Threads>::x", "no callee: server::platform::threads::Threads"),
            ("<sevenz_rust2::reader::BoundedReader<x> as alloc::io::read::Read>::read", "no callee: reads of an archive"),
            ("server::archive::zip::extract::{closure#2}", "no callee: members of an archive"),
            ("server::x509::path::walk", "no caller: server::x509::verify::Verify"),
        ):
            errors = stack_rules.unmatched_rules([*named, *(name for name in self.DISPATCH if name != gone)])
            self.assertEqual(errors, [f"trait rule with {error}"], gone)


if __name__ == "__main__":
    unittest.main()
