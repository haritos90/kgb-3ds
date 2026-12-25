"""Tests that the stack check follows the drop of a trait object.

Run: python3 -I -m unittest discover -s tools -p "test_*.py"
"""
import contextlib
import io
import os
import struct
import sys
import unittest
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import check_stacks
import drops
import elf_read
from call_sites import PAYLOAD_MAKER
from elf_read import Section
from test_call_sites import BOX_DROP, function

ROOT, SITE, MAKER, GLUE, WORK, OTHER = 0x100000, 0x100100, 0x100200, 0x100300, 0x100400, 0x100500
METHOD, OUTER, INNER, PAYLOAD = 0x100600, 0x100700, 0x100800, 0x100900
TABLE, WORK_TABLE, PAYLOAD_TABLE, EMPTY_TABLE = 0x500000, 0x500010, 0x500020, 0x500030
TABLES = {TABLE: (GLUE, METHOD), WORK_TABLE: (WORK, ROOT), PAYLOAD_TABLE: (PAYLOAD, METHOD), EMPTY_TABLE: (0, METHOD)}
STANDING = "<<app::platform::standing::Standing>::pass<x>::{closure#0} as core::ops::function::FnOnce<()>>::call_once::{shim:vtable#0}"
BIG = "sub sp, sp, #16384"


class Image:
    """An ELF with nothing but `.rodata`."""

    def __init__(self, *words):
        self.words = words
        self.sections = {".rodata": Section(".rodata", 1, TABLE, 0, 4 * len(words))}

    def section_bytes(self, name):
        return struct.pack(f"<{len(self.words)}I", *self.words) if name == ".rodata" else None


class Tables(unittest.TestCase):
    def tables(self, *words):
        return drops.read_tables(Image(*words, 0, 0, 0), dict.fromkeys((GLUE, WORK, METHOD)))

    def test_a_table_is_drop_code_a_size_an_alignment_and_methods(self):
        self.assertEqual(self.tables(GLUE, 12, 4, METHOD, METHOD), {TABLE: (GLUE, METHOD)})
        self.assertEqual(self.tables(0, 1, 1, METHOD), {TABLE: (0, METHOD)})
        self.assertEqual(self.tables(7, GLUE, 0, 8, METHOD), {TABLE + 4: (GLUE, METHOD)})

    def test_the_last_method_of_a_table_starts_no_other(self):
        self.assertEqual(self.tables(GLUE, 12, 4, METHOD, 0, 16, 8, WORK), {TABLE: (GLUE, METHOD), TABLE + 16: (0, WORK)})

    def test_other_words_are_no_table(self):
        for words in (
            (GLUE, 12, 3, METHOD), (GLUE, 10, 4, METHOD), (GLUE, 12, 0, METHOD), (GLUE, GLUE, 4, METHOD),
            (0, 12, 4, 7), (GLUE, 256, 128, METHOD),
        ):
            self.assertEqual(self.tables(*words), {}, words)


class Threads(unittest.TestCase):
    def total(self, bodies, names=(), tables=None):
        """The bytes a standing thread needs that only calls `SITE`."""
        code = {ROOT: ("bl 100100 <site>",), SITE: BOX_DROP} | bodies
        funcs = elf_read.parse_disasm("".join(function(*lines, start=at) for at, lines in code.items()))
        known = {at: f"app::f{at:x}" for at in code} | {ROOT: STANDING} | dict(names)
        budgets = {"Main": 0x40000, "Worker::Standing": 0x3000}
        errors, report = check_stacks.analyze(
            funcs, known, {}, budgets, set(), overhead=0, tables=TABLES if tables is None else tables
        )
        needed = int(report[0].split()[1])
        self.assertEqual(bool(errors), needed > 0x2400, errors)
        return needed

    def test_a_drop_runs_the_drop_code_of_every_table(self):
        self.assertEqual(self.total({}), 16)
        self.assertEqual(self.total({GLUE: (BIG,)}), 16 + 16384)
        self.assertEqual(self.total({GLUE: (BIG,)}, tables={}), 16)
        self.assertEqual(self.total({GLUE: ("sub sp, sp, #8", "bl 100500 <other>"), OTHER: (BIG,)}), 24 + 16384)

    def test_a_call_of_a_method_runs_no_drop_code(self):
        self.assertEqual(self.total({SITE: ("ldr r3, [r1, #16]", "blx r3"), GLUE: (BIG,)}), 0)

    def test_an_undecided_call_runs_drop_code_and_methods(self):
        undecided = {SITE: ("ldr r3, [r1]", "blx r3"), GLUE: ("sub sp, sp, #64",), METHOD: ("sub sp, sp, #128",)}
        plat = {METHOD: "<app::plat::Plat as server::platform::fs::Fs>::stat"}
        self.assertEqual(self.total(undecided, plat), 128)
        self.assertEqual(self.total(undecided), 64)

    def test_a_dropped_object_may_hold_another(self):
        nested = {GLUE: ("sub sp, sp, #32", "bl 100100 <site>"), PAYLOAD: ("sub sp, sp, #8", "bl 100100 <site>")}
        self.assertEqual(self.total(nested), 16 + 32 + 8)

    def test_the_work_of_a_thread_is_dropped_where_it_was_made(self):
        work = {WORK: (BIG,), MAKER: ("bx lr", ".word 0x00500010")}
        self.assertEqual(self.total(work), 16)
        self.assertEqual(self.total(work | {ROOT: ("bl 100100 <site>", "bl 100200 <maker>")}), 16 + 16384)
        # The maker is reached only through drop code.
        self.assertEqual(self.total(work | {GLUE: ("bl 100200 <maker>",)}), 16 + 16384)

    def test_an_error_drops_only_what_its_makers_users_hold(self):
        errors = {
            ROOT: ("ldr r1, [r4, #12]", "mov r0, r4", "blx r1"),
            MAKER: ("bx lr", ".word 0x00100700", ".word 0x00100800"),
            OUTER: ("ldmib r4, {r1, r2}", "blx r2"),
            INNER: BOX_DROP,
            OTHER: ("b 100200 <maker>", ".word 0x00500020"),
            PAYLOAD: ("sub sp, sp, #64",),
            GLUE: (BIG,),
        }
        names = {MAKER: PAYLOAD_MAKER}
        self.assertEqual(self.total(errors, names), 16 + 64)
        no_table = {OTHER: ("b 100200 <maker>",)}
        self.assertEqual(self.total(errors | no_table, names), 16 + 16384)
        nothing_to_drop = {OTHER: ("b 100200 <maker>", ".word 0x00500030")}
        self.assertEqual(self.total(errors | nothing_to_drop, names), 16)
        self.assertEqual(self.total(errors), 16384)

    def test_a_binary_with_no_table_is_refused(self):
        for tables, refused in ((TABLES, False), ({}, True)):
            err = io.StringIO()
            with (
                mock.patch("elf_read.read_nm", return_value=({}, {})),
                mock.patch("elf_read.read_objdump", return_value=""),
                mock.patch("elf_read.Elf32", return_value=mock.Mock(stack_sizes=dict)),
                mock.patch("drops.read_tables", return_value=tables),
                contextlib.redirect_stdout(io.StringIO()),
                contextlib.redirect_stderr(err),
            ):
                self.assertEqual(check_stacks.main(["--elf", __file__]), 1)
            self.assertEqual("no trait object's table found" in err.getvalue(), refused)


if __name__ == "__main__":
    unittest.main()
