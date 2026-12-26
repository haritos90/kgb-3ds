"""Tests of the tools that read a program, and of the frames in its code.

Run: python3 -I -m unittest discover -s tools -p "test_*.py"
"""
import os
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import check_binary
import check_stacks
import elf_read
from test_call_sites import function
from test_check_binary import build_synthetic_elf
from test_tables import REAL, TABLE, image

CROSS = ("arm-none-eabi-nm", "arm-none-eabi-objdump")


class Tools(unittest.TestCase):
    """The programs that list a file's names and code."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = folder.name

    def tool(self, *place):
        """A program at `place` that prints a line of names and of code."""
        path = os.path.join(self.root, *place)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w", encoding="utf-8") as handle:
            handle.write('#!/bin/sh\necho "00100000 00000004 T main"\necho "00100000 <main>:"\n')
        os.chmod(path, 0o755)
        return path

    def test_no_other_tool_stands_in_for_the_consoles(self):
        for name in ("nm", "objdump", "llvm-nm", "llvm-objdump"):
            self.tool("bin", name)
        program = os.path.join(self.root, "app.elf")
        with open(program, "wb") as handle:
            handle.write(build_synthetic_elf())
        path = os.path.join(self.root, "bin")
        for env in ({"PATH": path}, {"PATH": path, "DEVKITARM": self.root}, {"PATH": path, "DEVKITPRO": self.root}):
            with mock.patch.dict(os.environ, env, clear=True), mock.patch("elf_read.Elf32", return_value=image(*REAL)):
                for read, name in (
                    (lambda: elf_read.read_nm(program), CROSS[0]), (lambda: elf_read.read_objdump(program), CROSS[1]),
                    (lambda: check_stacks.main(["--elf", program]), CROSS[0]), (lambda: check_binary.main(["--elf", program]), CROSS[0]),
                ):
                    # The text of such an exit is printed, and the code is 1.
                    with self.assertRaisesRegex(SystemExit, f"^FAIL: {name} is missing"):
                        read()

    def test_the_consoles_tools_come_from_its_folders_or_the_path(self):
        for folder, env in (
            (("arm", "bin"), {"DEVKITARM": os.path.join(self.root, "arm")}), (("pro", "devkitARM", "bin"), {"DEVKITPRO": os.path.join(self.root, "pro")}),
            (("bin",), {"PATH": os.path.join(self.root, "bin")}),
        ):
            made = [self.tool(*folder, name) for name in CROSS]
            with mock.patch.dict(os.environ, {"PATH": ""} | env, clear=True):
                self.assertEqual([elf_read.find_tool(name) for name in CROSS], made)
        with mock.patch.dict(os.environ, {"PATH": os.path.join(self.root, "bin") + ":/bin"}, clear=True):
            self.assertEqual(elf_read.read_nm("app.elf")[0], {0x100000: "main"})
            self.assertEqual(list(elf_read.parse_disasm(elf_read.read_objdump("app.elf"))), [0x100000])


class Names(unittest.TestCase):
    def test_one_address_has_one_name_in_any_order(self):
        for names in (("_Unwind_Resume", "___Unwind_Resume"), ("memclr8", "memclr4"), ("b", "_b", "__c")):
            for order in (names, names[::-1]):
                code, every = elf_read.parse_nm("".join(f"00100544 00000024 T {name}\n" for name in order))
                self.assertEqual(code, {0x100544: names[0]})
                self.assertEqual(sorted(every), sorted(names))


class Frames(unittest.TestCase):
    """How far a function's own code moves the stack."""

    def test_everything_that_a_function_pushes_counts(self):
        for lines, size in (
            (("push {r5}", "push {r4}"), 8), (("push {r1, r2, r3}", "push {r4, r5, lr}", "sub sp, sp, #8"), 32), (("str r5, [sp, #-4]!", "str r4, [sp, #-0x4]!"), 8),
            (("strd r4, [sp, #-16]!", "strd r6, [sp, #8]"), 16), (("stmdb sp!, {r4, lr}", "vpush {d8-d9}", "vpush {s16}"), 28), (("stmdb r0!, {r4, lr}",), 0),
            # Aligning to 32 bytes skips up to 28.
            (("push {fp, lr}", "bic sp, sp, #31"), 36), (("bics sp, sp, #0x7",), 4), (("bic r0, r0, #31", "bic r0, sp, #31"), 0),
        ):
            (found,) = elf_read.parse_disasm(function(*lines, "bx lr", start=TABLE)).values()
            self.assertEqual(found.frame_bytes, size, lines)


if __name__ == "__main__":
    unittest.main()
