"""Tests of what the stack check reads from a program's data.

Run: python3 -I -m unittest discover -s tools -p "test_*.py"
"""
import contextlib
import io
import os
import sys
import unittest
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import check_stacks
import elf_read
import objects
from test_call_sites import function
from test_tables import CODE, FUNCS, GLUE, METHOD, REAL, TABLE, WORK, image


class Functions(unittest.TestCase):
    """The functions that an object of the data leads to."""

    def led_to(self, *words, **told):
        """What each of the `words` of the data leads to."""
        found = objects.Objects(image(*words, **told), FUNCS)
        return [found.functions(TABLE + 4 * i) for i in range(len(words))]

    def test_all_of_an_object_counts_and_nothing_of_the_next(self):
        self.assertEqual(self.led_to(7, GLUE, 0, METHOD, WORK, 7, starts=(0, 4)), [{GLUE, METHOD}] * 4 + [{WORK}] * 2)
        self.assertEqual(self.led_to(*REAL, GLUE, starts=(0, 4)), [{GLUE, METHOD}] * 4 + [{GLUE}])
        self.assertEqual(self.led_to(7, 7), [set()] * 2)

    def test_an_object_leads_to_those_that_it_holds(self):
        self.assertEqual(self.led_to(TABLE + 8, 7, TABLE + 16, METHOD, WORK, starts=(0, 2, 4)), [{METHOD, WORK}] * 4 + [{WORK}])
        # Each holds the other.
        self.assertEqual(self.led_to(TABLE + 12, GLUE, TABLE, METHOD, starts=(0, 2)), [{GLUE, METHOD}] * 4)

    def test_a_number_and_a_place_in_the_code_lead_nowhere(self):
        self.assertEqual(self.led_to(GLUE, METHOD, numbers=[0]), [{METHOD}] * 2)
        self.assertEqual(self.led_to(METHOD + 4, WORK), [{WORK}] * 2)
        found = objects.Objects(image(*REAL), FUNCS)
        self.assertEqual([found.functions(at) for at in (0, CODE, TABLE - 4, TABLE + 16)], [set()] * 4)

    def test_every_section_but_the_code_and_the_threads_places_is_data(self):
        for name, is_read in ((".data", True), (".init_array", True), (".text", False), (".tbss", False)):
            sections = {name: elf_read.Section(name, 1, TABLE, 0, 8)}
            elf = mock.Mock(pointers={TABLE + 4: GLUE}, starts=set(), sections=sections)
            self.assertEqual(objects.Objects(elf, FUNCS).functions(TABLE), {GLUE} if is_read else set(), name)

    def test_a_section_ends_an_object(self):
        sections = {name: elf_read.Section(name, 1, at, 0, 8) for name, at in ((".rodata", TABLE), (".data", TABLE + 8))}
        found = objects.Objects(mock.Mock(pointers={TABLE + 4: GLUE, TABLE + 12: WORK}, starts={TABLE}, sections=sections), FUNCS)
        self.assertEqual([found.functions(TABLE + at) for at in (0, 4, 8, 12, 16)], [{GLUE}, {GLUE}, {WORK}, {WORK}, set()])


class Untold(unittest.TestCase):
    """A file that lacks what the check rests on."""

    def printed(self, elf):
        """The errors of the check for a program whose code panics."""
        code, err = function("push {r4, lr}", f"bl {METHOD:x} <hook>", start=GLUE) + function("bx lr", start=METHOD), io.StringIO()
        with (
            mock.patch("elf_read.read_nm", return_value=({GLUE: "app::main", METHOD: "std::panicking::panic_with_hook"}, {})) as names,
            mock.patch("elf_read.read_objdump", return_value=code),
            mock.patch("elf_read.Elf32", return_value=elf),
            contextlib.redirect_stdout(io.StringIO()),
            contextlib.redirect_stderr(err),
        ):
            self.assertEqual(check_stacks.main(["--elf", __file__]), 1)
        return err.getvalue().splitlines(), names.called

    def test_a_file_without_the_linkers_addresses_is_refused_at_once(self):
        nowhere = range(len(REAL))
        for told, where in (
            ({"code": (), "numbers": nowhere}, ".text, .rodata"), ({"kind": 28}, ".text, .rodata"), ({"code": ()}, ".text"), ({"numbers": nowhere}, ".rodata"),
            ({"numbers": nowhere, "name": ".data"}, ".data"),
        ):
            error = f"check_stacks: FAIL: the linker lists no address in {where}: link with --emit-relocs"
            self.assertEqual(self.printed(image(*REAL, **told)), ([error], False), told)

    def test_a_file_without_the_compilers_marks_is_refused_at_once(self):
        error = "check_stacks: FAIL: no $d symbol marks an object in .rodata: do not strip the file"
        self.assertEqual(self.printed(image(*REAL, starts=())), ([error], False))

    def test_a_file_that_tells_both_is_checked(self):
        for elf in (image(*REAL), image()):
            errors, is_checked = self.printed(elf)
            self.assertTrue(is_checked)
            self.assertEqual([error for error in errors if "--emit-relocs" in error or "$d" in error], [])


if __name__ == "__main__":
    unittest.main()
