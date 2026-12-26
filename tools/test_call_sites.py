"""Tests that a call through a pointer is told by the code before it.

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
from call_sites import CODE, DROP, ERROR, METHOD, PAYLOAD_MAKER, UNKNOWN, Walk, sites
from test_tables import image


def function(*lines, start=0x100000, name="f"):
    """The disassembly of one function, an instruction or `.word` a line."""
    listed = [f"  {start + 4 * i:x}: e1a00000 {line}" for i, line in enumerate(lines)]
    return "\n".join([f"{start:08x} <{name}>:", *listed, ""])


def kinds(*lines):
    """The kinds of each call through a pointer in the function `lines`."""
    return [found for _, found, _ in sites(elf_read.parse_disasm(function(*lines))[0x100000], ())]


BOX_DROP = (
    "push {r4, r5, r6, lr}", "mov r5, r1", "ldr r1, [r1]", "mov r4, r0", "cmp r1, #0", "beq 100020 <f+0x20>",
    "mov r0, r4", "blx r1", "ldr r0, [r5, #4]", "pop {r4, r5, r6, pc}",
)
ARC_DROP = (
    "mov r4, r1", "ldr r1, [r1]", "cmp r1, #0", "beq 10001c <f+0x1c>", "ldr r0, [r4, #8]", "add r0, r5, r0",
    "blx r1", "b 100100 <free>",
)


class Kinds(unittest.TestCase):
    def test_the_first_entry_of_a_table_is_a_drop(self):
        self.assertEqual(kinds(*BOX_DROP), [{DROP}])
        self.assertEqual(kinds(*ARC_DROP), [{DROP}])

    def test_a_first_word_with_no_sign_of_a_table_stays_undecided(self):
        self.assertEqual(kinds("ldr r1, [r4]", "blx r1"), [{UNKNOWN}])
        self.assertEqual(kinds("ldr r1, [r4]", "cmp r1, #0", "blxne r1"), [{UNKNOWN}])
        self.assertEqual(kinds("ldr r1, [r4]", "blx r1", "ldr r0, [r4, #4]"), [{UNKNOWN}])

    def test_a_callback_beside_its_data_stays_undecided(self):
        callback = ("ldr r1, [r4]", "cmp r1, #0", "beq 100014 <f+0x14>", "ldr r0, [r4, #4]", "blx r1", "bx lr")
        self.assertEqual(kinds(*callback), [{UNKNOWN}])
        self.assertEqual(kinds("ldrd r0, [r4]", "cmp r0, #0", "mov r2, r0", "mov r0, r1", "blxne r2"), [{UNKNOWN}])

    def test_a_later_word_is_no_drop(self):
        for offset in (4, 8, 12, 40):
            self.assertEqual(kinds("ldr r2, [r1, #4]", f"ldr r3, [r1, #{offset}]", "cmp r3, #0", "blx r3"), [{METHOD}], offset)
        self.assertEqual(kinds("add r5, r4, #8", "ldr r3, [r5, #4]", "blx r3"), [{METHOD}])
        self.assertEqual(kinds("ldm r4, {r0-r3}", "blx r3"), [{METHOD}])
        self.assertEqual(kinds("ldmib r4, {r1, r2}", "blx r1"), [{METHOD}])
        self.assertEqual(kinds("ldrd r2, [r4, #8]", "blx r3"), [{METHOD}])
        self.assertEqual(kinds("ldr r3, [r4, #8]!", "blx r3"), [{METHOD}])
        self.assertEqual(kinds("ldrd r2, [r4], #8", "blx r3"), [{METHOD}])

    def test_a_function_of_an_array_stays_undecided(self):
        for start in ("ldr r5, [pc, #20]", "mov r5, r0"):
            for steps in (("ldr r3, [r5, #4]!",), ("ldr r3, [r5, #-4]!",), ("ldr r3, [r5, #4]", "add r5, r5, #4"), ("add r5, r5, #4", "ldr r3, [r5, #4]")):
                self.assertEqual(kinds(start, *steps, "blx r3", "b 100004 <f+0x4>"), [{UNKNOWN}], steps)

    def test_a_pointer_called_on_its_own_object_is_an_errors_drop(self):
        for tag in ("cmp r2, #3", "cmpne r2, #3", "cmp r2, #35"):
            self.assertEqual(kinds(tag, "ldr r1, [r4, #12]", "mov r0, r4", "blx r1"), [{ERROR}], tag)
        for steps in (("add r5, r4, #8",), ("add r5, r4, #4", "add r5, r5, #4")):
            self.assertEqual(kinds("cmp r2, #3", *steps, "ldr r1, [r5, #4]", "mov r0, r4", "blx r1"), [{ERROR}], steps)
        # No tag of an error is asked for.
        for tag in ("nop", "cmp r2, #30", "cmp r2, #0", "add r2, r2, #3"):
            self.assertEqual(kinds(tag, "ldr r1, [r4, #12]", "mov r0, r4", "blx r1"), [{UNKNOWN}], tag)
        self.assertEqual(kinds("ldr r1, [r4, #12]", "mov r0, r5", "blx r1"), [{METHOD}])
        self.assertEqual(kinds("ldr r1, [r4, #16]", "mov r0, r4", "blx r1"), [{METHOD}])

    def test_every_call_through_a_register_counts_and_a_return_does_not(self):
        for call in ("blx r3", "blxne r3", "bx r3", "bxeq r3"):
            self.assertEqual(kinds("ldr r3, [r1, #16]", call), [{METHOD}], call)
        self.assertEqual(kinds("ldr lr, [r1, #16]", "blx lr"), [{METHOD}])
        self.assertEqual(kinds("ldr ip, [r1, #16]", "blx r12"), [{METHOD}])
        self.assertEqual(kinds("bxeq lr", "bx lr"), [])

    def test_an_address_in_the_code_is_named(self):
        funcs = elf_read.parse_disasm(function("ldr r3, [pc, #4]", "blx r3", "bx lr", ".word 0x00100200"))
        self.assertEqual(sites(funcs[0x100000], {0x100200}), [(0x100004, {CODE}, {0x100200})])

    def test_an_address_of_no_function_stays_undecided(self):
        funcs = elf_read.parse_disasm(function("ldr r3, [pc, #4]", "blx r3", "bx lr", ".word 0x00100204"))
        self.assertEqual(sites(funcs[0x100000], {0x100200}), [(0x100004, {CODE, UNKNOWN}, set())])


class Values(unittest.TestCase):
    def test_a_word_kept_on_the_stack_stays_undecided(self):
        load, store, again = "ldr r3, [r1, #12]", "str r3, [sp, #4]", ("ldr r2, [sp, #4]", "blx r2")
        self.assertEqual(kinds(load, store, *again), [{UNKNOWN}])
        self.assertEqual(kinds(load, "stmib sp, {r3, r4}", "ldm sp, {r1, r2}", "blx r2"), [{UNKNOWN}])
        self.assertEqual(kinds(load, "push {r3}", "pop {r2}", "blx r2"), [{UNKNOWN}])

    def test_a_word_read_through_a_pointer_to_the_stack_stays_undecided(self):
        for steps in (
            ("mov r5, sp",), ("add r5, sp, #8",), ("addne r5, sp, #8",), ("sub r5, sp, #8",), ("orr r5, sp, #8",),
            ("add r5, r6, sp",), ("rsb r5, r6, sp",), ("mov r6, sp", "add r5, r6, r7"), ("mov r6, sp", "bic r5, r6, #31"),
            ("mov r5, sp", "str r0, [r5], #-12"), ("mov r5, sp", "stmdb r5!, {r0, r1}"), ("mov r5, sp", "ldrb r0, [r5, #1]!"),
            ("mov r5, r4", "movne r5, sp"),
        ):
            for offset in (4, 12):
                self.assertIn(UNKNOWN, kinds(*steps, f"ldr r3, [r5, #{offset}]", "blx r3")[0], steps)
        # What the stack's words are used for is no pointer to it.
        for steps in (("mov r6, sp", "ldrb r5, [r6]"), ("mov r6, sp", "str r6, [r5]"), ("mov r6, sp", "ldrh r0, [r6, #2]!")):
            self.assertEqual(kinds(*steps, "ldr r3, [r5, #16]", "blx r3"), [{METHOD}], steps)

    # Ways to one word, of which the walk sees two; each ends with it in `{}`.
    COPIES = (
        ("str r4, [sp, #8]", "ldr {}, [sp, #8]"), ("push {{r4}}", "pop {{{}}}"), ("add r7, sp, #8", "str r4, [r7]", "ldr {}, [r7]"),
        ("vmov s16, r4", "vmov {}, s16"), ("mov r0, r4", "bl 100200 <same>", "mov {}, r0"), ("str r4, [r7, r8]", "ldr {}, [r7, r8]"),
        ("str r4, [r7, #8]", "ldr {}, [r7, #8]"), ("str r4, [r7, #8]", "add r8, r7, #4", "ldr {}, [r8, #4]"),
        ("add r7, r4, #8", "sub {}, r7, #8"), ("add r7, r4, #8", "sub r7, r7, #4", "add {}, r7, #-4"),
        ("str r7, [sp, #4]", "str r4, [r7, #8]", "ldr r8, [sp, #4]", "ldr {}, [r8, #8]"),
        ("udf #1", "mov r7, r7", "mov {}, r5"), ("str r4, [r7], #8", "ldr {}, [r7, #-8]"), ("str r4, [r7, #8]!", "ldr {}, [r7]"),
        ("add r8, r7, #16", "str r4, [r7, #8]", "ldr {}, [r8, #-8]!"), ("str r4, [r7, #8]", "ldr {}, [r7, r8, lsl #2]"),
    )

    def test_an_object_under_two_values_may_be_one(self):
        for copy in self.COPIES:
            steps = [line.format("r6") for line in copy]
            for table, data in (("r4", "r6"), ("r6", "r4")):
                call = (f"ldr r1, [{table}, #12]", f"mov r0, {data}", "blx r1")
                for tag, own in (("cmp r2, #3", ERROR), ("cmp r2, #9", UNKNOWN)):
                    # Known to be the same, or taken for either.
                    self.assertIn(kinds(tag, *steps, *call), ([{own}], [{own, METHOD}]), (copy, table))
                callback = (f"ldr r1, [{table}]", f"ldr r2, [{table}, #4]", "cmp r1, #0", f"ldr r0, [{data}, #4]", "blx r1")
                self.assertEqual(kinds(*steps, *callback), [{UNKNOWN}], (copy, table))
        # Both read from the stack, from one place or from two.
        for first, second in ((8, 8), (8, 16)):
            twice = (f"ldr r4, [sp, #{first}]", "ldr r1, [r4, #12]", f"ldr r0, [sp, #{second}]", "blx r1")
            self.assertEqual(kinds("cmp r2, #3", *twice), [{ERROR, METHOD}], second)
            within = (f"ldr r7, [sp, #{first}]", "ldr r4, [r7, #4]", "ldr r1, [r4, #12]", f"ldr r8, [sp, #{second}]", "ldr r0, [r8, #4]", "blx r1")
            self.assertEqual(kinds("cmp r2, #3", *within), [{ERROR, METHOD}], second)

    def test_two_words_of_known_origin_are_two(self):
        for steps in (
            (), ("ldr r4, [r7, #4]", "ldr r6, [r7]"), ("ldr r4, [r7, #4]", "ldr r6, [r8, #8]"), ("ldr r6, [r7]",), ("add r6, r7, r8",),
            ("ldr r4, [r7, #4]", "ldr r6, [r8, #4]"), ("str r5, [r7, #8]", "ldr r6, [r7, #8]"), ("str r4, [r7, #8]", "ldr r6, [r7]"),
            ("ldr r5, [sp, #4]", "str r5, [r7]", "ldr r4, [r7, #4]", "ldr r6, [r7]"),
            ("ldr r4, [sp, #4]", "mov r6, #1"), ("ldr r4, [sp, #4]", "add r6, sp, #32"), ("ldr r4, [sp, #4]", "add r6, r7, #8"), ("ldr r6, [sp, #4]", "ldr r4, [r6, #4]"),
            ("ldr r6, [r7, #-8]!", "ldr r4, [r7, #4]"), ("ldr r6, [r7], #4", "ldr r4, [r7]"), ("ldrd r6, [r8], #8", "ldr r4, [r8]"),
            ("ldr r4, [r7, r8, lsl #2]",), ("str r5, [r7, #8]", "ldr r4, [r7, r8]"), ("str r7, [r8, #4]", "ldr r4, [r8, #8]", "ldr r6, [r8, #4]"),
        ):
            self.assertEqual(kinds("cmp r2, #3", *steps, "ldr r1, [r4, #12]", "mov r0, r6", "blx r1"), [{METHOD}], steps)
        # A callback's data is no result of arithmetic.
        steps = ("ldr r1, [r4]", "ldr r2, [r4, #4]", "cmp r1, #0")
        self.assertEqual(kinds(*steps, "add r0, r6, r2", "blx r1"), [{DROP}])
        self.assertEqual(kinds(*steps, "ldr r0, [sp, #4]", "blx r1"), [{UNKNOWN}])

    def test_a_jump_to_the_first_instruction_keeps_what_the_caller_gave(self):
        self.assertEqual(kinds("blx r3", "ldr r3, [r4, #16]", "b 100000 <f>"), [{METHOD, UNKNOWN}])
        table = ("cmp r1, #0", "mov r0, r5", "blxne r1", "ldr r2, [r4, #4]", "ldr r1, [r4]", "b 100000 <f>")
        self.assertEqual(kinds(*table), [{DROP, UNKNOWN}])

    def test_code_that_ends_a_way_does_not_run_on(self):
        ways = ("ldr r3, [r1, #12]", "cmp r0, #0", "bne 100014 <f+0x14>", "mov r3, #0")
        for last in ("udf #65006", "trap ", "pop {r4, pc}", "bx lr"):
            self.assertEqual(kinds(*ways, last, "blx r3"), [{METHOD}], last)
        self.assertEqual(kinds(*ways, "nop", "blx r3"), [{METHOD, UNKNOWN}])
        # What a return takes off the stack stays unseen after it.
        self.assertEqual(kinds(ways[0], "popne {r3, pc}", "blx r3"), [{METHOD}])

    def test_a_changed_register_is_not_the_loaded_word(self):
        for change in (
            "bl 100200 <g>", "mov r3, #1", "ldrb r3, [r3]", "pop {r3, r4}", "ldrd r2, [r5, r6]", "umull r2, r3, r0, r1",
            "ldrb r0, [r3, #4]!", "ldm r3!, {r0, r1}", "ldr r3, [r5, r6, lsl #2]", "sub r3, r3, #4", "strex r3, r0, [r1]", "vmov r2, r3, d0",
        ):
            self.assertEqual(kinds("ldr r3, [r1, #12]", change, "blx r3"), [{UNKNOWN}], change)
        for reg in ("r0", "r1", "r2", "ip", "lr"):
            self.assertEqual(kinds(f"ldr {reg}, [r4, #12]", "bl 100200 <g>", f"blx {reg}"), [{UNKNOWN}], reg)

    def test_the_kernel_and_a_coprocessor_change_registers_too(self):
        for reg, line, kind in (("r3", "svc 0x00000017", UNKNOWN), ("r4", "mrc 15, 0, r4, cr13, cr0, {3}", UNKNOWN), ("r4", "mcr 15, 0, r4, cr7, cr10, {5}", METHOD)):
            self.assertEqual(kinds(f"ldr {reg}, [r1, #12]", line, f"blx {reg}"), [{kind}], line)

    def test_a_value_is_followed_to_where_it_comes_from(self):
        word = ".word 0x00100200"
        for lines, found in (
            (["mov r3, r1"], {("handed", 1, 0, False)}), (["movs r3, r1"], {("handed", 1, 0, False)}), (["adds r3, r1, #8"], {("handed", 1, 8, False)}), (["subs r3, r1, #8"], {("handed", 1, -8, False)}),
            (["ldr r3, [r1, #4]"], {("handed", 1, 4, True)}), (["ldr r3, [r1, #4]", "add r3, r3, #8"], {("handed", 1, 4, True)}), (["add r3, r1, #8", "ldr r3, [r3, #4]"], {("handed", 1, 12, True)}),
            (["ldm r1!, {r2, r4}", "ldr r3, [r1, #4]"], {("handed", 1, 12, True)}), (["ldmdb r1!, {r2, r4}", "ldr r3, [r1]"], {("handed", 1, -8, True)}),
            (["add r3, r1, #8", "movne r3, r1", "add r3, r3, #4"], {("handed", 1, 12, False), ("handed", 1, 4, False)}),
            (["ldmda r1, {r2, r3}"], {("handed", 1, 0, True)}), (["ldmdb r1!, {r2, r3}"], {("handed", 1, -4, True)}),
            (["ldr r3, [pc, #4]"], {("word", 0x100200, 0, False)}), (["ldr r3, [pc, #4]", "ldrne r3, [r1]"], {("word", 0x100200, 0, False), ("handed", 1, 0, True)}),
            # Under a condition the value of before may stay.
            (["mov r3, r1", "moveq r3, #0"], {("handed", 1, 0, False), ("made", 0x100004, 0, False)}), (["mov r3, r1", "movs r3, #0"], {("made", 0x100004, 0, False)}), (["mov r3, r1", "bics r3, r2, #1"], {("made", 0x100004, 0, False)}),
            (["mov r3, r1", "bicls r3, r2, #1"], {("handed", 1, 0, False), ("made", 0x100004, 0, False)}), (["mov r3, r1", "ldrbne r3, [r2]"], {("handed", 1, 0, False), ("made", 0x100004, 0, False)}),
            # A register tells the place in what the other points to.
            (["ldr r3, [r1, r2, lsl #2]"], {("handed", 1, 0, True)}), (["add r3, r1, #8", "ldr r3, [r3, r2]"], {("handed", 1, 8, True)}), (["ldr r3, [r1, #4]", "ldr r3, [r3, r2]"], {("handed", 1, 4, True)}), (["mov r3, r1", "ldr r3, [r3, r2]", "bne 100004 <f+0x4>"], {("handed", 1, 0, True)}), (["ldrb r3, [r1, r2]"], {("made", 0x100000, 0, False)}),
            (["mov r3, r5"], {("entry", 0x100000, 0, False)}), (["mov r3, #0"], {("made", 0x100000, 0, False)}), (["movs r3, #0"], {("made", 0x100000, 0, False)}),
        ):
            code = [*lines, "blx r3", *["bx lr"] * (2 - len(lines)), word]
            fn = elf_read.parse_disasm(function(*code))[0x100000]
            walk = Walk(fn.code, fn.words)
            ((_, target, _),) = walk.calls
            self.assertEqual(walk.roots([target]), found, lines)

    def test_a_store_at_a_place_that_a_register_tells_can_be_anywhere_near(self):
        for line, exact, near in (("str r1, [r0, #4]", 1, 0), ("str r1, [r0, r2]", 0, 2), ("strex r3, r1, [r0]", 1, 0), ("strd r2, [r0, r4]", 0, 2), ("strb r1, [r0, r2]", 0, 0)):
            fn = elf_read.parse_disasm(function(line, "bx lr"))[0x100000]
            walk = Walk(fn.code, fn.words)
            self.assertEqual((len(walk.stored), len(walk.scattered)), (exact, near), line)

    def test_what_leaves_the_registers_is_told(self):
        for lines, is_gone in (
            (("str r3, [r0]",), True), (("str r3, [r0, r2]",), True), (("str r3, [sp]",), True), (("push {r3}",), True), (("push {r3, r4, lr}",), False), (("stm r0, {r3, r4}",), True), (("stmdb sp!, {r3, lr}",), True), (("mov r0, r3",), True),
            (("vmov s0, r3",), True), (("add r2, r3, r1",), True), (("mov r2, r3",), False), (("cmp r3, #0",), False), (("tst r3, r1",), False), (("strex r3, r1, [r0]",), False), (("mrc 15, 0, r3, cr13, cr0, {3}",), False), (("mcr 15, 0, r3, cr7, cr10, {5}",), True),
        ):
            fn = elf_read.parse_disasm(function(*lines, "bx lr"))[0x100000]
            walk = Walk(fn.code, fn.words)
            self.assertEqual(walk.value("entry", 0x100000, 3) in walk.gone(), is_gone, lines)

    def test_only_what_is_too_small_for_an_address_is_nothing(self):
        for line, is_nothing in (("uxtb r3, r4", True), ("uxtbne r3, r4", True), ("uxth r3, r4", False), ("uxtb r3, r4, ror #8", False), ("mov r3, #0", True), ("movs r3, #0", True), ("movne r3, #0", True), ("mov r3, #4", False), ("mov r3, #0x40", False), ("mvn r3, #0", False), ("eor r3, r3, #0", False)):
            fn = elf_read.parse_disasm(function(line, "blx r3"))[0x100000]
            walk = Walk(fn.code, fn.words)
            self.assertEqual(any(walk.is_nothing(what, of) for what, of, *_ in walk.roots([walk.calls[0][1]])), is_nothing, line)

    def test_two_ways_to_one_call_bring_both_kinds(self):
        ways = ("ldr r2, [r4, #4]", "ldr r1, [r4]", "cmp r1, #0", "beq 100014 <f+0x14>", "ldr r1, [r4, #16]", "blx r1")
        self.assertEqual(kinds(*ways), [{DROP, METHOD}])

    def test_a_conditional_load_leaves_either_value(self):
        self.assertEqual(kinds("ldr r1, [r4, #12]", "ldrne r1, [r4]", "blx r1"), [{METHOD, UNKNOWN}])

    def test_two_opposite_loads_leave_no_value_of_before(self):
        self.assertEqual(kinds("ldr r1, [r4]", "ldrne r1, [r4, #12]", "ldreq r1, [r4, #16]", "blx r1"), [{METHOD}])
        for between in ("cmp r0, #0", "movs r2, r3", "svc 0x00000017", "vmrs APSR_nzcv, fpscr"):
            self.assertEqual(kinds("ldr r5, [r4]", "ldrne r5, [r4, #12]", between, "ldreq r5, [r4, #16]", "blx r5"), [{METHOD, UNKNOWN}], between)
        for first, second in (("ne", "ne"), ("ne", "hi"), ("ge", "gt"), ("gt", "ge")):
            self.assertEqual(kinds("ldr r1, [r4]", f"ldr{first} r1, [r4, #12]", f"ldr{second} r1, [r4, #16]", "blx r1"), [{METHOD, UNKNOWN}], second)

    def test_two_errors_may_share_one_call(self):
        shared = (
            "cmp r6, #3", "beq 100014 <f+0x14>", "ldr r1, [r4, #12]", "mov r0, r4", "b 10001c <f+0x1c>",
            "ldr r0, [sp, #24]", "ldr r1, [r0, #12]", "blx r1",
        )
        self.assertEqual(kinds(*shared), [{ERROR, METHOD}])

    def test_a_loop_brings_its_later_value_back(self):
        loop = ("ldr r1, [r4, #12]", "blx r1", "ldr r1, [r5]", "b 100004 <f+0x4>")
        self.assertEqual(kinds(*loop), [{METHOD, UNKNOWN}])
        steady = ("mov r5, r1", "ldr r3, [r5, #12]", "mov r0, r7", "blx r3", "subs r6, r6, #1", "bne 100004 <f+0x4>")
        self.assertEqual(kinds(*steady), [{METHOD}])

    def test_the_case_of_a_switch_starts_with_nothing_known(self):
        switch = ("ldr r3, [r1, #12]", "ldr pc, [r2, r0, lsl #2]", "blx r3", "bx lr", ".word 0x00100008")
        self.assertEqual(kinds(*switch), [{UNKNOWN}])
        first_case_follows = (switch[0], "ldrls pc, [r2, r0, lsl #2]", *switch[2:])
        self.assertEqual(kinds(*first_case_follows), [{METHOD, UNKNOWN}])

    def test_a_function_starts_with_nothing_known(self):
        funcs = elf_read.parse_disasm(function("ldr r3, [r1, #12]", "blx r3") + function("blx r3", start=0x100100) + function("bx lr", start=0x100200))
        self.assertEqual([[found for _, found, _ in sites(funcs[at], funcs)] for at in sorted(funcs)], [[{METHOD}], [{UNKNOWN}], []])


class Tally(unittest.TestCase):
    ERROR_DROP = ("cmp r2, #3", "ldr r1, [r4, #12]", "mov r0, r4", "blx r1")
    UNDECIDED = ("blx r3",)

    def checked(self, *bodies):
        """What the check prints, and its errors, for functions with `bodies`."""
        code = "".join(function(*lines, start=0x100000 + 0x100 * i) for i, lines in enumerate(bodies))
        out, err = io.StringIO(), io.StringIO()
        with (
            mock.patch("elf_read.read_nm", return_value=({}, {})),
            mock.patch("elf_read.read_objdump", return_value=code),
            mock.patch("elf_read.Elf32", return_value=image()),
            contextlib.redirect_stdout(out),
            contextlib.redirect_stderr(err),
        ):
            check_stacks.main(["--elf", __file__])
        return out.getvalue(), err.getvalue()

    def test_the_kinds_of_all_calls_are_printed(self):
        out, err = self.checked(BOX_DROP, *[self.ERROR_DROP] * 8, self.UNDECIDED)
        self.assertIn("check_stacks: 10 calls through a pointer: 8 error, 1 drop, 1 unknown; 10.0% undecided\n", out)
        self.assertNotIn("% undecided; see", out)
        self.assertNotIn("no call told", err)

    def test_a_greater_share_of_undecided_calls_is_noted(self):
        out, _ = self.checked(BOX_DROP, *[self.ERROR_DROP] * 6, self.UNDECIDED)
        self.assertIn("12.5% undecided\ncheck_stacks: note: more than 12% undecided", out)
        # Undecided on one way is undecided.
        partly = ("ldr r1, [r4, #12]", "ldrne r1, [r4]", "blx r1")
        out, _ = self.checked(BOX_DROP, *[self.ERROR_DROP] * 6, partly)
        self.assertIn("1 method and unknown; 12.5% undecided", out)

    def test_a_kind_that_is_no_longer_found_is_an_error(self):
        for bodies, gone in (([BOX_DROP], "error"), ([self.ERROR_DROP], "drop")):
            _, err = self.checked(*bodies, self.UNDECIDED)
            for kind in ("error", "drop"):
                self.assertEqual(f"no call told to be of kind {kind}" in err, kind == gone, (gone, err))


class Edges(unittest.TestCase):
    METHOD_NAME = "<app::plat::Plat as server::platform::titles::Titles>::tickets"

    def calls(self, *lines, name="server::undo::go", more="", names=()):
        """The callees of every function next to the one of `lines`."""
        funcs = elf_read.parse_disasm(function(*lines) + function("bx lr", start=0x100200) + more)
        _, calls, _, _ = check_stacks.build_callgraph(funcs, {0x100000: name, 0x100200: self.METHOD_NAME, **dict(names)}, {}, set())
        return calls

    def test_an_address_in_the_code_is_a_call(self):
        calls = self.calls("ldr r3, [pc, #4]", "blx r3", "bx lr", ".word 0x00100200", name="core::x")
        self.assertEqual(calls[0x100000], {0x100200})

    def test_an_address_of_no_function_may_be_any_method(self):
        calls = self.calls("ldr r3, [pc, #4]", "blx r3", "bx lr", ".word 0x00100204")
        self.assertEqual(calls[0x100000], {0x100200})

    def test_an_errors_drop_is_what_its_maker_holds(self):
        drop = ("cmp r2, #3", "ldr r1, [r4, #12]", "mov r0, r4", "blx r1")
        maker = function("bx lr", ".word 0x00100400", ".word 0x00100500", start=0x100300)
        outer = function("ldmib r4, {r1, r2}", "blx r2", start=0x100400) + function(*BOX_DROP, start=0x100500)
        calls = self.calls(*drop, more=maker + outer, names={0x100300: PAYLOAD_MAKER})
        self.assertEqual(calls[0x100000], {0x100400, 0x100500})
        self.assertEqual(calls[0x100400], {0x100500})
        self.assertEqual(calls[0x100500], set())
        undecided = self.calls("blx r3", more=maker + outer, names={0x100300: PAYLOAD_MAKER})
        self.assertEqual(undecided[0x100000], {0x100200, 0x100400, 0x100500})
        self.assertEqual(self.calls(*drop)[0x100000], {0x100200})
        # What the maker holds is the code of no function.
        other = function("bx lr", ".word 0x00100404", start=0x100300)
        self.assertEqual(self.calls(*drop, more=other, names={0x100300: PAYLOAD_MAKER})[0x100000], {0x100200})


if __name__ == "__main__":
    unittest.main()
