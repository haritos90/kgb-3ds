"""Tests of how the stack check finds trait objects' tables in a program.

Run: python3 -I -m unittest discover -s tools -p "test_*.py"
"""
import os
import struct
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import drops
import elf_read
from test_check_binary import build_synthetic_elf

GLUE, WORK, METHOD = 0x100300, 0x100400, 0x100600
FUNCS = dict.fromkeys((GLUE, WORK, METHOD))
CODE, TABLE = 0x100000, 0x500000
REAL = (GLUE, 12, 4, METHOD)
# Words of pixels that, taken for a table, name a function, a size and an alignment.
PIXELS = (GLUE, 0xC300, 2, 0x600E)


def image(*words, starts=(0,), named=(), numbers=(), name=".rodata", kind=elf_read.R_ARM_ABS32, mark="$d", code=(0,)):
    """An ELF with `words` for its data.

    An object starts at each of the words `starts`; `named` tells the first word, the size and the name of some.
    Each function's address is one that the linker wrote, but at the words `numbers`; so is each word `code` of the code."""
    strings, symbols = b"\0", b"\0" * 16
    found = [(at, 0, 0, mark) for at in starts] + [(at, size, elf_read.STT_OBJECT, called) for at, size, called in named]
    for at, size, what, called in found:
        symbols += struct.pack("<IIIBBH", len(strings), TABLE + 4 * at, size, what, 0, 2)
        strings += called.encode() + b"\0"
    addresses = b"".join(
        struct.pack("<II", TABLE + 4 * i, 0x1200 | kind) for i, word in enumerate(words) if word >= min(FUNCS) and i not in numbers
    )
    in_code = b"".join(struct.pack("<II", CODE + 4 * i, 0x1200 | kind) for i in code)
    extra = ((".rel.text", in_code), (f".rel{name}", addresses), (".symtab", symbols), (".strtab", strings))
    data = struct.pack(f"<{len(words)}I", *words)
    return elf_read.Elf32(build_synthetic_elf(data, TABLE, extra_sections=extra, rodata_name=name))


class Tables(unittest.TestCase):
    def tables(self, *words, **told):
        """The tables found, each by its first word's place."""
        found = drops.read_tables(image(*words, **told), FUNCS)
        return {(at - TABLE) // 4: table for at, table in found.items()}

    def test_a_table_is_drop_code_a_size_an_alignment_and_methods(self):
        self.assertEqual(self.tables(*REAL, METHOD), {0: (GLUE, METHOD)})
        self.assertEqual(self.tables(0, 1, 1, METHOD), {0: (0, METHOD)})
        self.assertEqual(self.tables(GLUE, 0x4000, 0x4000, METHOD), {0: (GLUE, METHOD)})

    def test_other_words_are_no_table(self):
        for words in (
            (GLUE, 12, 3, METHOD), (GLUE, 10, 4, METHOD), (GLUE, 12, 0, METHOD), (GLUE, GLUE, 4, METHOD), (GLUE, 0, 0x200000, METHOD),
            (0, 12, 4, 7), (7, 12, 4, METHOD), (METHOD + 4, 12, 4, METHOD),
        ):
            self.assertEqual(self.tables(*words), {}, words)

    def test_every_section_of_data_is_read(self):
        for name in (".rodata", ".data", ".data.rel.ro"):
            self.assertEqual(self.tables(*REAL, name=name), {0: (GLUE, METHOD)}, name)
        self.assertEqual(self.tables(*REAL, name=".tdata"), {})

    def test_pixels_that_look_like_a_table_are_none(self):
        before, after = (0xBF2B00F6,) * 4, (0xFB8862CB,) * 4
        for named in ((), [(0, 48, "ui::font::REGULAR_13")]):
            self.assertEqual(self.tables(*before, *PIXELS, *after, numbers=[4], named=named), {}, named)
        # Not even where an object starts with them.
        self.assertEqual(self.tables(*PIXELS, *after, numbers=[0]), {})
        self.assertEqual(self.tables(*REAL, numbers=[0]), {})
        self.assertEqual(self.tables(0, 12, 4, METHOD, numbers=[3]), {})

    def test_a_table_starts_an_object(self):
        self.assertEqual(self.tables(7, 7, *REAL, 7, starts=(0, 2, 6)), {2: (GLUE, METHOD)})
        # The same words within an object, and at its end.
        for named in ((), [(0, 28, "server::config::registry::ENTRIES")]):
            self.assertEqual(self.tables(7, 7, *REAL, 7, named=named), {}, named)
            self.assertEqual(self.tables(7, 7, 0, 0, 2, METHOD, 2, named=named), {}, named)
            self.assertEqual(self.tables(7, 7, 7, *REAL, starts=(0,), named=named), {}, named)

    def test_a_named_object_may_be_a_table(self):
        self.assertEqual(self.tables(*REAL, named=[(0, 16, "server::x::TABLE")]), {0: (GLUE, METHOD)})

    def test_a_table_may_end_the_section(self):
        self.assertEqual(self.tables(7, *REAL, starts=(0, 1)), {1: (GLUE, METHOD)})
        self.assertEqual(self.tables(7, *REAL[:3], starts=(0, 1)), {1: (GLUE, None)})
        self.assertEqual(self.tables(7, GLUE, 12, starts=(0, 1)), {})

    def test_the_last_method_of_a_table_starts_no_other(self):
        two = (*REAL, 0, 16, 8, WORK)
        self.assertEqual(self.tables(*two, starts=(0, 4)), {0: (GLUE, METHOD), 4: (0, WORK)})
        # The object after it need not be a table.
        self.assertEqual(self.tables(*REAL, 0, 2, 3, starts=(0, 4)), {0: (GLUE, METHOD)})
        self.assertEqual(self.tables(*REAL, 0, 16, 2048, 0, starts=(0, 4)), {0: (GLUE, METHOD)})

    def test_an_object_of_one_or_two_words_is_no_table(self):
        self.assertEqual(self.tables(GLUE, 0, 16, 8, WORK, starts=(0, 1)), {1: (0, WORK)})
        self.assertEqual(self.tables(GLUE, 0, 16, 8, WORK, starts=(0, 2)), {})

    def test_a_table_without_methods_has_none_of_the_next_object(self):
        self.assertEqual(self.tables(*REAL[:3], WORK, starts=(0, 3)), {0: (GLUE, None)})
        self.assertEqual(self.tables(0, 12, 4, WORK, starts=(0, 3)), {})

    def test_a_pointer_tells_of_a_table_without_a_mark(self):
        at = TABLE + 4
        self.assertEqual(self.tables(7, *REAL, 7, starts=(0,)), {})
        self.assertEqual(self.tables(7, *REAL, at, starts=(0,)), {1: (GLUE, METHOD)})
        self.assertEqual(self.tables(7, *REAL, at, starts=(0,), numbers=[5]), {})
        self.assertEqual(self.tables(7, *REAL, at + 1), {})


class Told(unittest.TestCase):
    """What the symbols and the linker tell of the data."""

    def test_only_marks_of_data_tell_where_an_object_starts(self):
        for mark, is_start in (("$d", True), ("$d.12", True), ("$a", False), ("$data", False), ("ui::font::REGULAR_13", False)):
            self.assertEqual(image(*REAL, mark=mark).starts, {TABLE} if is_start else set(), mark)

    def test_only_an_address_as_it_stands_is_a_pointer(self):
        self.assertEqual(image(*REAL, code=()).pointers, {TABLE: GLUE, TABLE + 12: METHOD})
        self.assertEqual(image(*REAL, kind=28).pointers, {})


if __name__ == "__main__":
    unittest.main()
