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
from test_libraries import program
from test_tables import CODE, GLUE, METHOD, REAL, TABLE, WORK, image

FUNCS = elf_read.parse_disasm("".join(function("bx lr", start=at) for at in (GLUE, WORK, METHOD)))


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


class Put(unittest.TestCase):
    """What the program's code puts into its data."""

    STATIC, NEXT, CONSTANT = TABLE, TABLE + 8, TABLE + 0x100

    def led_to(self, *lines, at=STATIC, name=".data", numbers=(), third=CONSTANT):
        """What the static at `at` leads to where `lines` run with it in `r0`, a function in `r1` and a constant object in `r2`."""
        words = (self.STATIC, METHOD, third)
        load = [f"ldr r{reg}, [pc, #{4 * len(lines) + 8}]" for reg in range(3)]
        funcs = elf_read.parse_disasm(function(*load, *lines, "bx lr", *(f".word 0x{word:08x}" for word in words), start=CODE)) | FUNCS
        funcs[CODE].numbers = {CODE + 4 * (len(load) + len(lines) + 1 + i) for i in numbers}
        sections = {name: elf_read.Section(name, 1, self.STATIC, 0, 16), ".rodata.x": elf_read.Section(".rodata.x", 1, self.CONSTANT, 0, 8)}
        elf = mock.Mock(pointers={self.CONSTANT + 4: WORK}, starts={self.STATIC, self.NEXT, self.CONSTANT}, sections=sections)
        return objects.Objects(elf, funcs).functions(at)

    def test_a_static_leads_to_what_code_puts_there(self):
        for lines, found in (
            (["str r1, [r0]"], {METHOD}), (["str r1, [r0, #4]"], {METHOD}), (["str r2, [r0]"], {WORK}), (["stm r0, {r1, r2}"], {METHOD, WORK}),
            (["cmp r3, #0", "movne r1, r2", "str r1, [r0]"], {METHOD, WORK}), (["add r2, r2, #4", "add r0, r0, #4", "str r2, [r0]"], {WORK}),
            (["cmp r3, #0", "movne r1, r2", "add r1, r1, #4", "str r1, [r0]"], {WORK}),
            (["add r2, r2, #4", "cmp r3, #0", "movne r1, r2", "str r1, [r0]"], {METHOD, WORK}),
            ([], set()), (["str r1, [r3]"], set()), (["str r1, [sp]"], set()), (["str r3, [r0]"], set()), (["ldr r1, [r0]"], set()),
        ):
            self.assertEqual(self.led_to(*lines), found, lines)

    def test_only_the_object_that_is_written_leads_there(self):
        self.assertEqual(self.led_to("str r1, [r0]", at=self.NEXT), set())
        self.assertEqual(self.led_to("str r1, [r0]", at=self.STATIC + 4), {METHOD})

    def test_each_store_counts_for_the_object_where_it_lands(self):
        for lines, here, there in (
            (["str r1, [r0, #8]"], set(), {METHOD}), (["str r1, [r0]", "str r2, [r0, #8]"], {METHOD}, {WORK}), (["str r1, [r0], #8", "str r2, [r0]"], {METHOD}, {WORK}),
            (["stm r0!, {r1, r3}", "str r2, [r0]"], {METHOD}, {WORK}), (["stmib r0, {r1, r2}"], {METHOD}, {WORK}), (["add r0, r0, #8", "stmdb r0, {r1, r2}"], {METHOD, WORK}, set()),
            (["add r0, r0, #8", "stmda r0!, {r1, r2}", "str r1, [r0]"], {METHOD}, {WORK}), (["strex r3, r1, [r0]"], {METHOD}, set()), (["strexd r3, r1, r2, [r0]"], {METHOD, WORK}, set()),
            (["strne r1, [r0]"], {METHOD}, set()), (["str r1, [r0, r3]"], {METHOD}, set()), (["str r1, [r3, r0, lsl #2]"], {METHOD}, set()), (["strb r1, [r0]"], set(), set()),
        ):
            self.assertEqual([self.led_to(*lines, at=at) for at in (self.STATIC, self.NEXT)], [here, there], lines)

    def put(self, code, **data):
        """The functions that each static of `data` leads to in a program of `code`, by name."""
        found, at = program({"on": ("bx lr",), "other": ("bx lr",)} | code, data)
        return [{key for key in ("on", "other") if at[key] in found.data.functions(at[name])} for name in data]

    def test_every_static_that_a_function_writes_counts(self):
        both = ("ldr r0, =a", "ldr r1, =on", "str r1, [r0]", "ldr r2, =b", "ldr r3, =other", "str r3, [r2]")
        self.assertEqual(self.put({"f": both}, a=(), b=()), [{"on"}, {"other"}])
        # One store into either of two, and two into one.
        either = ("ldr r0, =a", "cmp r3, #0", "ldrne r0, =b", "ldr r1, =on", "str r1, [r0]")
        self.assertEqual(self.put({"f": either}, a=(), b=()), [{"on"}, {"on"}])
        self.assertEqual(self.put({"f": ("ldr r0, =a", "ldr r1, =on", "str r1, [r0]", "ldr r1, =other", "str r1, [r0]")}, a=()), [{"on", "other"}])

    def test_what_comes_from_another_object_leads_where_that_does(self):
        for lines in (("ldr r1, [r1]",), ("ldr r1, [r1, #4]",), ("add r1, r1, #4",), ("ldr r1, [r1]", "ldr r1, [r1, #8]")):
            self.assertEqual(self.put({"f": ("ldr r0, =a", "ldr r1, =b", *lines, "str r1, [r0]")}, a=(), b=("on",)), [{"on"}, {"on"}], lines)

    def test_what_is_put_where_a_static_points_to_counts_for_it(self):
        for lines in (("ldr r0, [r0]", "str r1, [r0]"), ("ldr r0, [r0]", "str r1, [r0, #256]"), ("ldr r0, [r0, #4]", "ldr r0, [r0]", "str r1, [r0, r2]")):
            self.assertEqual(self.put({"f": ("ldr r0, =a", "ldr r1, =on", *lines)}, a=(), b=()), [{"on"}, set()], lines)

    def test_what_a_called_function_puts_there_counts(self):
        gives = ("ldr r0, =a", "ldr r1, =b", "bl f")
        for code, is_put in (
            ({"memcpy": gives[:0]}, False), ({"f": ("str r1, [r0, #4]",)}, True), ({"f": ("str r0, [r1]",)}, False), ({"f": ("ldr r1, [r1]", "str r1, [r0]")}, True),
            ({"f": ("str r2, [r0]",)}, False), ({"f": ("str r1, [r2]",)}, False), ({"f": ("str r1, [r0, r3]",)}, True), ({"f": ("b g",), "g": ("str r1, [r0]",)}, True), ({"f": ("mov r2, r0", "mov r0, r1", "mov r1, r2", "bl g"), "g": ("str r1, [r0]",)}, False),
            ({"f": ("blx r3",)}, True), ({"f": ("mov r1, #0", "blx r3")}, False),
            # Each calls the other, and only one puts it there.
            ({"f": ("push {r4, r5, r6, lr}", "mov r4, r0", "mov r5, r1", "bl g", "str r5, [r4]"), "g": ("b f",)}, True), ({"f": ("b g",), "g": ("b f",)}, False),
        ):
            code = {"f": ("bx lr",)} | code
            self.assertEqual(self.put({"app": gives, **code}, a=(), b=("on",)), [{"on"} if is_put else set(), {"on"}], code)
        for into, what in ((0, 3), (3, 0)):
            self.assertEqual(self.put({"app": (f"ldr r{into}, =a", f"ldr r{what}, =on", "bl f"), "f": (f"str r{what}, [r{into}]",)}, a=()), [{"on"}])
        either = ("ldr r0, =a", "cmp r3, #0", "ldrne r0, =b", "ldr r1, =on", "bl f")
        self.assertEqual(self.put({"app": either, "f": ("str r1, [r0]",)}, a=(), b=()), [{"on"}, {"on"}])
        for name, is_copy in (("memcpy", True), ("memmove", True), ("__aeabi_memcpy4", True), ("memcmp", False)):
            for order, found in ((("a", "b"), [{"on"}, {"on"}]), (("b", "a"), [set(), {"on"}])):
                code = {name: ("bx lr",), "app": (f"ldr r0, ={order[0]}", f"ldr r1, ={order[1]}", f"bl {name}")}
                self.assertEqual(self.put(code, a=(), b=("on",)), found if is_copy else [set(), {"on"}], (name, order))

    def test_a_constant_is_never_written(self):
        for name, is_static in ((".bss", True), (".rodata", False), (".data.rel.ro", False)):
            self.assertEqual(self.led_to("str r1, [r0]", name=name), {METHOD} if is_static else set(), name)

    def test_a_number_is_put_nowhere(self):
        for numbers in ([0], [1]):
            self.assertEqual(self.led_to("str r1, [r0]", numbers=numbers), set())
        self.assertEqual(self.led_to("str r1, [r0]", "str r1, [r2]", numbers=[0], third=self.NEXT), set())


class Strays(unittest.TestCase):
    """Addresses in the code that name no function."""

    def test_an_address_where_no_function_starts_is_told(self):
        for pointers, found in (
            ({TABLE: METHOD, CODE: WORK}, {}), ({TABLE: METHOD + 4}, {METHOD + 4: TABLE}), ({TABLE + 4: GLUE + 1, TABLE: GLUE + 1, TABLE + 8: GLUE + 1}, {GLUE + 1: TABLE}), ({GLUE: METHOD + 4}, {METHOD + 4: GLUE}),
            # A switch goes to its own function's code.
            ({METHOD + 8: METHOD + 4}, {}), ({TABLE: TABLE + 4, TABLE + 4: 0, TABLE + 8: CODE + 0x1000}, {}),
        ):
            sections = {".text": elf_read.Section(".text", 1, CODE, 0, 0x1000)}
            self.assertEqual(objects.strays(mock.Mock(pointers=pointers, sections=sections), FUNCS), found, pointers)
        self.assertEqual(objects.strays(mock.Mock(pointers={TABLE: METHOD + 4}, sections={}), FUNCS), {})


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

    def test_each_section_needs_both(self):
        sections = {name: elf_read.Section(name, 1, at, 0, size) for name, at, size in ((".text", CODE, 8), (".rodata", TABLE, 8), (".data", TABLE + 8, 8), (".init_array", TABLE + 16, 0))}
        every = {CODE, TABLE, TABLE + 8}
        for pointers, starts, told in (
            (every, every, []), (every, {TABLE}, ["$d symbol marks an object in .data:"]), (every, {TABLE + 8}, ["$d symbol marks an object in .rodata:"]),
            ({CODE, TABLE}, every, ["no address in .data:"]), ({TABLE + 8}, {TABLE}, ["no address in .text, .rodata:", "in .data:"]),
        ):
            found = objects.untold(mock.Mock(sections=sections, pointers=dict.fromkeys(pointers), starts=starts))
            self.assertEqual([part in error for part, error in zip(told, found, strict=True)], [True] * len(told), found)

    def test_an_address_that_names_no_function_fails_the_check(self):
        for word, is_told in ((METHOD + 4, True), (METHOD, False)):
            errors, _ = self.printed(image(*REAL, word))
            self.assertEqual([error.partition("the first ")[2] for error in errors if "where no function starts" in error], [f"is {METHOD + 4:#x}, held at {TABLE + 16:#x}"] if is_told else [])

    def test_a_file_that_tells_both_is_checked(self):
        for elf in (image(*REAL), image()):
            errors, is_checked = self.printed(elf)
            self.assertTrue(is_checked)
            self.assertEqual([error for error in errors if "--emit-relocs" in error or "$d" in error], [])


if __name__ == "__main__":
    unittest.main()
