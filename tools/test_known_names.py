"""Tests that a function with several names is known by the one that the rules ask for.

Run: python3 -I -m unittest discover -s tools -p "test_*.py"
"""
import contextlib
import io
import os
import sys
import unittest
from itertools import permutations
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import check_binary
import check_stacks
import known_names
import stack_rules
from call_sites import PAYLOAD_MAKER
from test_call_sites import BOX_DROP, function
from test_tables import image

CODE, OTHER = 0x100000, 0x100100
ROUTES = {"server::api::files::list"}


class Settles(unittest.TestCase):
    def settled(self, *names, settle=check_stacks.settle_names, args=(ROUTES,), kind="T"):
        """The name that one function gets, whichever of `names` it had and in whatever order they come, and the errors."""
        found = set()
        for order in permutations(names):
            for chosen in names:
                known = {CODE: chosen, OTHER: "other"}
                errors = settle(known, {name: [(CODE, kind)] for name in order} | {"other": [(OTHER, "T")]}, *args)
                self.assertEqual(known[OTHER], "other")
                found.add((known[CODE], len(errors)))
        return found

    def test_the_name_that_a_rule_asks_for_wins(self):
        for name, twin in (
            ("_Unwind_Resume", "___Unwind_Resume"), ("_Unwind_Backtrace", "___Unwind_Backtrace"), ("_Unwind_x", "___Unwind_x"), ("exit", "exit_zz"), ("bsearch", "__bsearch"), ("svcCreateThread", "zz"),
            # Rules that are a function, or a part of the name.
            ("server::api::files::list", "server::api::files::zz"), ("x::core::panicking::y", "x::z"), ("a_Unwind_b", "zz"), ("<x as server::platform::fs::Fs>::open", "zz"),
            (PAYLOAD_MAKER, "alloc::io::error::zz"), ("server::router::answer", "server::router::zz"),
            ("<a::{closure#0} as core::ops::function::FnOnce<()>>::call_once::{shim:vtable#0}", "<a::{closure#0} as core::ops::function::FnOnce<()>>::call_once"),
            ("server::music::player::x", "server::music::zz"), (f"<x{stack_rules.HOOK_SHIM}", "<x as zz>"),
        ):
            self.assertEqual(self.settled(name, twin), {(name, 0)}, name)

    def test_two_names_that_the_rules_tell_apart_are_an_error(self):
        for names in (("exit", "bsearch"), ("core::panicking::x", "app::main"), ("_Unwind_Resume", "rust_eh_personality", "zz")):
            self.assertEqual({count for _, count in self.settled(*names)}, {1}, names)
        known = {CODE: "exit"}
        errors = check_stacks.settle_names(known, {"exit": [(CODE, "T")], "bsearch": [(CODE, "W")]}, ())
        self.assertRegex(errors[0], "^the rules know one function by two names: (exit and bsearch|bsearch and exit)$")

    def test_a_name_that_no_rule_asks_for_stays_as_it_is(self):
        for one, other in (("aa", "zz"), ("__aeabi_memclr4", "__aeabi_memclr8"), ("__restore_core_regs", "restore_core_regs")):
            self.assertEqual(self.settled(one, other), {(one, 0), (other, 0)})
        # Only the code has functions.
        self.assertEqual(self.settled("exit", "zz", kind="D"), {("exit", 0), ("zz", 0)})

    def test_a_pattern_is_asked_too(self):
        rules = known_names.Rules(mock.Mock(spec=(), KNOWN=known_names.re.compile("^mem"), LISTED={"a": ("b", 1)}, other="zz"))
        self.assertEqual(self.settled("memcpy", "copy", settle=rules.settle, args=()), {("memcpy", 0)})
        for name in ("a", "b"):
            self.assertEqual(self.settled(name, "zz", settle=rules.settle, args=()), {(name, 0)})

    def test_the_other_check_asks_its_own_rules(self):
        self.assertEqual(self.settled("svcControlMemory", "zz", settle=known_names.Rules(check_binary).settle, args=()), {("svcControlMemory", 0)})

    def test_both_checks_tell_of_two_names(self):
        for check, name, other in ((check_stacks, "exit", "bsearch"), (check_binary, "svcControlMemory", "userAppExit")):
            for twin, is_told in ((other, True), ("zz", False)):
                every, err = {name: [(CODE, "T")], twin: [(CODE, "T")]}, io.StringIO()
                with (
                    mock.patch("elf_read.read_nm", return_value=({CODE: name}, every)),
                    mock.patch("elf_read.read_objdump", return_value=function(*BOX_DROP)),
                    mock.patch("elf_read.Elf32", return_value=image()),
                    contextlib.redirect_stdout(io.StringIO()),
                    contextlib.redirect_stderr(err),
                ):
                    self.assertEqual(check.main(["--elf", __file__]), 1)
                self.assertEqual("the rules know one function by two names" in err.getvalue(), is_told, name)


if __name__ == "__main__":
    unittest.main()
