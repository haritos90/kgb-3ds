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
from test_call_sites import function
from test_tables import GLUE, METHOD, REAL, image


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
