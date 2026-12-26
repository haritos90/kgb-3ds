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
from test_check_stacks import sample_budgets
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
            (("subs sp, sp, #16",), 16), (("stmfd sp!, {r4-r7, lr}",), 20), (("add sp, sp, #-16", "sub.w sp, sp, #8"), 24), (("str r0, [sp], #-8", "ldr r0, [sp, #-8]!"), 16),
            (("strb r0, [sp, #-1]!", "strh r0, [sp, #-2]!", "vstr d8, [sp, #-8]!"), 11), (("vstmdb sp!, {d8-d9}",), 16),
            # Under a condition it can take as much.
            (("pushne {r4, lr}", "stmdbne sp!, {r4, lr}", "vpushne {d8}", "strne r0, [sp, #-8]!", "subne sp, sp, #16", "bicne sp, sp, #7"), 52),
            # Each of these gives some back.
            (("push {r4, fp, lr}", "sub sp, fp, #12", "pop {r4, fp, pc}", "popne {r4, pc}", "vpop {d8}", "vldm sp!, {d8}", "ldm sp!, {r4}", "add sp, sp, #8", "ldr r4, [sp], #4", "strd r4, [sp, #8]!"), 12),
            (("push {fp, sp, lr}", "ldm sp, {fp, sp, lr}", "mov r3, sp", "add r3, sp, r3", "cmp sp, r3", "str sp, [r3]", "msr CPSR_f, r3", "stmdb r3!, {r4, sp}"), 12),
        ):
            (found,) = elf_read.parse_disasm(function(*lines, "bx lr", start=TABLE)).values()
            self.assertEqual((found.frame_bytes, found.dynamic_sp), (size, []), lines)

    def test_a_change_of_the_stack_that_tells_no_size_is_kept(self):
        for line in (
            "sub sp, sp, r3", "subs sp, sp, r3", "subne sp, sp, r3", "sub sp, sp, r3, lsl #2", "add sp, sp, r3", "sub sp, r2, r3", "rsb sp, r3, sp", "mov sp, r3", "movs sp, r3", "ldr sp, [r2]",
            "ldr sp, [sp], #4", "str r0, [sp, -r1]!", "sub sp, r3, #16", "bic sp, r3, #31", "and sp, sp, #-32", "ldm r3, {r4, sp}", "stmda sp!, {r4, lr}", "stmed sp!, {r4, lr}", "fstmdbx sp!, {d8}",
            "ldmda sp!, {r4}", "msr CPSR_c, #19", "msr CPSR_fc, r0", "cps #19", "rfeia r0",
            # Below all that the function took.
            "sub sp, fp, #12",
        ):
            (found,) = elf_read.parse_disasm(function("push {fp, lr}", line, "bx lr", start=TABLE)).values()
            self.assertEqual((found.frame_bytes, len(found.dynamic_sp)), (8, 1), line)

    def test_a_part_of_the_stack_that_a_register_tells_counts_with_its_bound(self):
        path = "00100000 <a>:\n  100000: e24dd010 sub sp, sp, #16\n  100004: eb000010 bl 100100 <b>\n  100008: e04dd003 sub sp, sp, r3\n00100100 <b>:\n  100100: e3530b01 {}\n"
        names = {0x100000: "archive_rename", 0x100100: "archive_utf16path"}
        for bound, by, size in (("cmp r3, #1024", {}, 16 + 2056), ("cmp r3, #2048", {}, 16), ("mov r3, #1024", {}, 16), ("cmp r3, #1024", {0x100100: "other"}, 16), ("cmp r3, #1024", {0x100000: "x"}, 16)):
            funcs = elf_read.parse_disasm(path.format(bound))
            self.assertEqual(check_stacks.build_callgraph(funcs, names | by, {}, set())[0][0x100000], size, bound)
            errors, _ = check_stacks.analyze(funcs, names | by, {}, sample_budgets(), set(), coders=1)
            self.assertEqual(any("dynamic SP allocation" in error for error in errors), size == 16, bound)
        twice = path.replace("bl 100100 <b>\n", "bl 100100 <b>\n  100010: e04dd003 sub sp, sp, r4\n").format("cmp r3, #1024")
        errors, _ = check_stacks.analyze(elf_read.parse_disasm(twice), names, {}, sample_budgets(), set(), coders=1)
        self.assertTrue(any("dynamic SP allocation" in error for error in errors))
        # The first thread is given its own stack by a register.
        for name, wrong in (("initSystem", 0), ("__ctru_exit", 0), ("other", 1)):
            errors, _ = check_stacks.analyze(elf_read.parse_disasm("00100000 <a>:\n  100000: e592d000 ldr sp, [r2]\n"), {0x100000: name}, {}, sample_budgets(), set(), coders=1)
            self.assertEqual(sum("dynamic SP allocation" in error for error in errors), wrong, name)


if __name__ == "__main__":
    unittest.main()
