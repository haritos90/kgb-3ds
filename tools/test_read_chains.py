"""Tests that the stack check counts every reader of an archive that stands on another.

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
import read_chains
import stack_rules
from test_call_sites import function
from test_tables import image

BOX = "alloc::boxed::Box<dyn sevenz_rust2::reader::Pull>"
READ = "as sevenz_rust2::reader::Pull>"
FILE = "alloc::io::buffered::bufreader::BufReader<server::archive::sevenz::Stream>"
# Held by value in another reader, never behind a pointer.
INNER = {"CountingReader", "OutputBoundReader"}


def program(*functions):
    """The code and names of functions, each `(name, frame, calls)`; `None` calls through a pointer."""
    text, names = [], {}
    for i, (name, frame, calls) in enumerate(functions):
        start = 0x100000 + 0x100 * i
        code = [f"sub sp, sp, #{frame}"]
        for to in calls:
            called = next((0x100000 + 0x100 * at for at, each in enumerate(functions) if each[0] == to), None)
            code += [f"bl {called:x} <f>"] if called else ["ldr r3, [r1, #12]", "blx r3"]
        text.append(function(*code, start=start))
        names[start] = name
    return elf_read.parse_disasm("".join(text)), names


def need(coders, *functions):
    """The most bytes that the first of `functions` needs."""
    funcs, names = program(*functions)
    frames, calls, direct, _ = check_stacks.build_callgraph(funcs, names, {}, set())
    root = min(funcs)
    return check_stacks.worst_stack(root, *read_chains.unfold(root, frames, calls, direct, names, coders))[0]


DECODER = f"<sevenz_rust2::decoder::Decoder<{BOX}> {READ}::pull"
NEXT_BYTE = f"<lzma_rust2::lzma_reader::ReaderInput<{BOX}>>::next_byte"
PROPS = f"<lzma_rust2::lzma2_reader::Lzma2Reader<{BOX}>>::decode_props"
BOUNDED = f"<sevenz_rust2::reader::BoundedReader<&mut {FILE}> {READ}::pull"
CHECKED = f"<sevenz_rust2::reader::Crc32VerifyingReader<{BOX}> {READ}::pull"
SIZED = f"<sevenz_rust2::reader::DeclaredSizeReader<{BOX}> {READ}::pull"


class Chains(unittest.TestCase):
    LOOK = ("server::archive::inspect", 8, [None])
    CHAIN = ((DECODER, 200, [PROPS]), (PROPS, 1000, [None]), (BOUNDED, 32, []), (CHECKED, 64, [None]), (SIZED, 24, [None]))
    # The readers above the decoders and the one below them.
    AROUND = 64 + 24 + 64 + 32

    def test_a_sum_is_checked_on_both_sides_of_the_size(self):
        for readers, needed in (((CHECKED, SIZED), 64 + 24 + 64), ((SIZED,), 24)):
            chain = [each for each in self.CHAIN if each[0] in (*readers, BOUNDED)]
            self.assertEqual(need(4, self.LOOK, *chain), 8 + needed + 32)

    def test_a_decoder_counts_once_for_each_in_a_row(self):
        for coders in (1, 2, 4):
            self.assertEqual(need(coders, self.LOOK, *self.CHAIN), 8 + self.AROUND + coders * 1200)

    def test_a_decoder_reads_the_one_below_while_it_is_made(self):
        making = (f"sevenz_rust2::decoder::add_decoder::<{BOX}>", 500, [f"<lzma_rust2::lzma_reader::LzmaReader<{BOX}>>::construct1"])
        begins = (f"<lzma_rust2::lzma_reader::LzmaReader<{BOX}>>::construct1", 300, [NEXT_BYTE])
        look = ("server::archive::inspect", 8, [making[0]])
        self.assertEqual(need(2, look, making, begins, (NEXT_BYTE, 40, [None]), *self.CHAIN), 8 + 500 + 300 + 40 + self.AROUND + 2 * 1200)

    def test_what_builds_the_chain_counts_once_for_each_coder(self):
        opens, builds = (f"<sevenz_rust2::reader::ArchiveReader<{FILE}>>::get_in_stream{end}" for end in ("", "2"))
        look = ("server::archive::unpack", 8, [builds])
        self.assertEqual(need(3, look, (builds, 1000, [opens]), (opens, 40, [builds])), 8 + 3 * 1040)

    def test_a_reader_is_reached_once_from_each_level(self):
        funcs, names = program(self.LOOK, *self.CHAIN)
        frames, calls, direct, _ = check_stacks.build_callgraph(funcs, names, {}, set())
        _, _, unfolded = read_chains.unfold(min(funcs), frames, calls, direct, names, 3)
        self.assertEqual([list(unfolded.values()).count(name) for name in (DECODER, CHECKED, SIZED, BOUNDED)], [3, 2, 1, 1])

    CONNECTION = "<server::net::hire::{closure#0} as core::ops::function::FnOnce<()>>::call_once::{shim:vtable#0}"

    def test_the_connection_is_charged_for_the_whole_chain(self):
        funcs, names = program((self.CONNECTION, 8, [self.LOOK[0]]), self.LOOK, *((name, 16 * frame, calls) for name, frame, calls in self.CHAIN))
        budgets = {"Main": 0x40000, "Worker::Connection": 0x10000}
        for coders, is_enough in ((2, True), (4, False)):
            errors, _ = check_stacks.analyze(funcs, names, {}, budgets, set(), coders=coders)
            self.assertEqual(not any("stack budget exceeded: Connection" in error for error in errors), is_enough, coders)

    def checked(self, coders, tables=None):
        """What the check prints, and its errors, for a source that accepts `coders` in a row."""
        funcs, names = program((self.CONNECTION, 8, [self.LOOK[0]]), self.LOOK, *self.CHAIN)
        out, err = io.StringIO(), io.StringIO()
        with (
            mock.patch("elf_read.read_nm", return_value=(names | (tables or {}), {})),
            mock.patch("elf_read.read_objdump", return_value=""),
            mock.patch("elf_read.parse_disasm", return_value=funcs),
            mock.patch("elf_read.Elf32", return_value=image()),
            mock.patch("drops.read_tables", return_value={n: (0, method) for n, method in enumerate(tables or {})}),
            mock.patch("stack_rules.parse_const_usize", side_effect=self.constant(coders)),
            contextlib.redirect_stdout(out),
            contextlib.redirect_stderr(err),
        ):
            check_stacks.main(["--elf", __file__, "--verbose"])
        return out.getvalue(), err.getvalue()

    @staticmethod
    def constant(coders):
        """Reads the constants of the source, but for the most coders."""
        real = stack_rules.parse_const_usize
        return lambda text, name: coders if name == "MAX_CODERS_IN_A_ROW" else real(text, name)

    def test_the_check_counts_as_many_coders_as_the_source_accepts(self):
        for coders in (1, 4, 6):
            needed = stack_rules.TRAMPOLINE_OVERHEAD + 16 + self.AROUND + coders * 1200
            self.assertRegex(self.checked(coders)[0], rf"\bConnection +{needed} /")


class Names(unittest.TestCase):
    def test_every_reader_of_the_7z_crate_has_its_place(self):
        found = set()
        for file in ("reader.rs", "decoder.rs"):
            with open(os.path.join(ROOT, "vendor/sevenz-rust2/src", file), encoding="utf-8") as handle:
                code = handle.read().split("#[cfg(test)]\nmod ")[0]
            module = f"sevenz_rust2::{file.removesuffix('.rs')}"
            found |= {(module, name) for name in re.findall(r"^impl<.*\bRead for (\w+)<", code, re.MULTILINE)}
        self.assertGreaterEqual(len(found), 9)
        missed = {name for module, name in found if not read_chains.is_reader(f"<{module}::{name}<{BOX}> {READ}::pull")}
        self.assertEqual(missed, INNER)

    def test_code_that_reads_through_a_pointer_is_a_caller(self):
        std = f"alloc::io::read::default_read_to_end::<core::io::util::Take<&mut {BOX}>>"
        for name in (DECODER, NEXT_BYTE, PROPS, CHECKED, std, "server::archive::unpack"):
            self.assertTrue(read_chains.is_caller(name), name)

    def test_a_reader_without_a_place_is_reported(self):
        names = {0x10: "<sevenz_rust2::codec::lz4::Lz4Decoder<x> as alloc::io::read::Read>::read", 0x20: BOUNDED, 0x30: "<&[u8] as alloc::io::read::Read>::read"}
        errors = read_chains.unlisted(names, {n: (0, method) for n, method in enumerate(names)})
        self.assertEqual(errors, [f"a reader of an archive that read_chains.py does not place: {names[0x10]}"])


    def test_the_bound_is_the_one_in_the_source(self):
        coders = stack_rules.most_coders(ROOT)
        with open(os.path.join(ROOT, "vendor/sevenz-rust2/src/reader.rs"), encoding="utf-8") as handle:
            self.assertIn("for _ in 0..MAX_CODERS_IN_A_ROW {", handle.read())
        self.assertIn(coders, range(2, 9))


if __name__ == "__main__":
    unittest.main()
