"""Tests that the stack check knows who may call each platform trait.

Run: python3 -I -m unittest discover -s tools -p "test_*.py"
"""
import os
import re
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
sys.path.insert(0, HERE)

import check_stacks
import elf_read
import stack_rules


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


def callers_in(body, ask):
    """The functions of `body` whose text matches `ask`, signature included."""
    functions = re.split(r"\bfn (?=\w)", body)[1:]
    return [re.match(r"\w+", text).group() for text in functions if re.search(ask, text)]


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
        traits += ("fs::FileRead", "fs::FileWrite", "fs::Fs")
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
            " as server::music::player::Output>": r"\bdyn Output\b",
        }
        rules = dict(stack_rules.TRAIT_DISPATCH)
        for marker, ask in asks.items():
            callers = [f"{module}::{name}" for module, body in shipped_functions() for name in callers_in(body, ask)]
            self.assertTrue(callers, marker)
            self.assertEqual([name for name in callers if not rules[marker](name)], [], marker)


class TraitObjectDrops(unittest.TestCase):
    """The compiler keeps any one name of merged functions."""

    CODE = """
00100000 <root>:
  100000: e24dd010 sub sp, sp, #16
  100004: eb00003d bl 100100 <drop>
00100100 <drop>:
  100100: e24dd010 sub sp, sp, #16
  100104: e5911000 ldr r1, [r1]
  100108: e12fff31 blx r1
00100200 <method>:
  100200: e24dd901 sub sp, sp, #16384
"""
    ANY = "dyn core::any::Any + core::marker::Sync + core::marker::Send"
    TRAITS = (ANY, "dyn server::platform::System", "dyn app::platform::Platform", "dyn server::music::player::types::Output")
    SHAPES = (
        "<alloc::rcs::arc::Arc<{}>>::drop_slow",
        "<alloc::rcs::rc::Rc<{}>>::drop_slow",
        "core::ptr::drop_glue::<alloc::boxed::Box<{}>>",
        "core::ptr::drop_glue::<core::option::Option<alloc::boxed::Box<{}>>>",
        "core::ptr::drop_glue::<alloc::rcs::arc::Arc<{}>>",
    )
    METHODS = (
        "<app::plat::Plat as server::platform::titles::Titles>::tickets",
        "<server::music::mp3::Mp3 as server::music::decode::Decoder>::open",
    )

    def verdict(self, name, method):
        """The check's result for a thread that calls `name`."""
        names = {0x100000: f"<<app::platform::standing::Standing>::pass<x>::{ClosureRules.CLOSURE}", 0x100100: name, 0x100200: method}
        funcs = elf_read.parse_disasm(self.CODE)
        return check_stacks.analyze(funcs, names, {}, {"Main": 0x40000, "Worker::Standing": 0x2000}, set())

    def test_the_verdict_is_the_same_under_each_name_of_one_code(self):
        for shape in self.SHAPES:
            for method in self.METHODS:
                verdicts = [self.verdict(shape.format(trait), method) for trait in self.TRAITS]
                self.assertEqual(verdicts[0][0], [], shape)
                self.assertEqual([each for each in verdicts if each != verdicts[0]], [], shape)

    def test_a_drop_with_more_to_run_may_still_call_a_method(self):
        for name in (
            "core::ptr::drop_glue::<server::storage::romfs::RomFs>",
            "<alloc::rcs::arc::Arc<app::plat::poll::Poller>>::drop_slow",
            "core::ptr::drop_glue::<(alloc::boxed::Box<dyn server::platform::fs::FileRead>, app::app::App)>",
        ):
            errors, _ = self.verdict(name, self.METHODS[0])
            self.assertTrue(any("stack budget exceeded: Standing" in error for error in errors), name)


class ClosureRules(unittest.TestCase):
    CLOSURE = "{closure#0} as core::ops::function::FnOnce<()>>::call_once::{shim:vtable#0}"

    def test_the_screenshot_is_measured_against_its_own_stack(self):
        lane = "<<app::nav::lane::Lane<core::result::Result<alloc::vec::Vec<alloc::string::String>, core::io::error::Error>>>"
        name = f"{lane}::start_as<<app::screen::Screens>::save_shot::{{closure#0}}>::{self.CLOSURE}"
        self.assertEqual(stack_rules.classify_closure(name), ("Screenshot", "Worker::Screenshot"))

    def test_a_rule_that_matches_nothing_is_reported(self):
        names = [f"{prefix}{contains}{self.CLOSURE}" for prefix, contains, _, _ in stack_rules.CLOSURE_RULES]
        self.assertEqual(stack_rules.unmatched_rules(names), [])
        gone = stack_rules.CLOSURE_RULES[0]
        errors = stack_rules.unmatched_rules(names[1:])
        self.assertEqual(errors, [f"closure rule matches nothing: {gone[0]} {gone[1]}"])


if __name__ == "__main__":
    unittest.main()
