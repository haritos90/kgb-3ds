"""Tests that the stack check follows the drop of a trait object.

Run: python3 -I -m unittest discover -s tools -p "test_*.py"
"""
import contextlib
import io
import os
import shutil
import sys
import unittest
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import check_stacks
import drops
import elf_read
from call_sites import PAYLOAD_MAKER
from test_call_sites import BOX_DROP, function
from test_tables import image

ROOT, SITE, MAKER, GLUE, WORK, OTHER = 0x100000, 0x100100, 0x100200, 0x100300, 0x100400, 0x100500
METHOD, OUTER, INNER, PAYLOAD = 0x100600, 0x100700, 0x100800, 0x100900
TABLE, WORK_TABLE, PAYLOAD_TABLE, EMPTY_TABLE = 0x500000, 0x500010, 0x500020, 0x500030
TABLES = {TABLE: (GLUE, METHOD), WORK_TABLE: (WORK, ROOT), PAYLOAD_TABLE: (PAYLOAD, METHOD), EMPTY_TABLE: (0, METHOD)}
STANDING = "<<app::platform::standing::Standing>::pass<x>::{closure#0} as core::ops::function::FnOnce<()>>::call_once::{shim:vtable#0}"
BIG = "sub sp, sp, #16384"
MADE = PAYLOAD_MAKER.rpartition("::")[2]


class Work(unittest.TestCase):
    ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

    def test_the_source_names_a_threads_work_only_where_it_was_read(self):
        self.assertEqual(drops.check_work(self.ROOT), [])

    LATER = "static LATER: Mutex<Vec<{}>> = Mutex::new(Vec::new());\n"

    def told(self, path, change):
        """What the check says once `change` was made to the text of `path`, among the files it knows."""
        root = os.path.join(self.ROOT, "target", "check-drops-unit")
        shutil.rmtree(root, ignore_errors=True)
        self.addCleanup(shutil.rmtree, root, ignore_errors=True)
        for name in {*drops.WORK_FILES, path}:
            os.makedirs(os.path.dirname(os.path.join(root, name)), exist_ok=True)
            if name in drops.WORK_FILES:
                shutil.copy(os.path.join(self.ROOT, name), os.path.join(root, name))
        text = ""
        if path in drops.WORK_FILES:
            with open(os.path.join(root, path), encoding="utf-8") as handle:
                text = handle.read()
        changed = change(text)
        self.assertNotEqual(changed, text)
        with open(os.path.join(root, path), "w", encoding="utf-8") as handle:
            handle.write(changed)
        return drops.check_work(root)

    def test_a_file_that_begins_to_name_work_is_told(self):
        for path in ("app/src/queue.rs", "server/src/deep/er/queue.rs"):
            for text in (
                self.LATER.format("Box<dyn FnOnce() + Send>"), self.LATER.format("Box<dyn Send + FnOnce()>"),
                self.LATER.format("Box<dyn FnOnce()\n    + Send>"), self.LATER.format("Box<dyn (std::ops::FnOnce\n()) + Send>"),
                self.LATER.format("thread::Job"), "use crate::plat::thread::Job;", "use crate::starting::{\n    Job,\n    start,\n};",
                "use crate::starting::*;", "use crate::starting as begin;", "use crate::plat::{self, thread as begin};",
                "use crate::starting::{self as begin};",
            ):
                errors = self.told(path, lambda _, text=text: text)
                self.assertEqual(len(errors), 1, text)
                self.assertIn(path, errors[0])

    def test_code_that_names_no_work_is_not_told(self):
        tests = ("#[cfg(test)]\n", "#[cfg(test)]\npub(crate) ", "#[cfg(all(test, unix))]\n")
        for text in (
            "// Box<dyn FnOnce()>", "use server::state::Job;", "use crate::plat::thread;", "work: Box<dyn FnOnce(u32)>,", "work: impl FnOnce(),",
            "fn land(fs: &dyn Fs, work: impl FnOnce()) {}", "fn land(\n    fs: &dyn Fs,\n    work: impl FnOnce(),\n) {}",
            *(f"{test}mod tests {{\n    work: Box<dyn FnOnce()>,\n}}" for test in tests),
        ):
            self.assertEqual(self.told("app/src/queue.rs", lambda _, text=text: text), [], text)
        self.assertEqual(self.told("app/src/queue/tests.rs", lambda _: "work: Box<dyn FnOnce()>,"), [])
        self.assertEqual(self.told("app/src/tests/queue.rs", lambda _: "work: Box<dyn FnOnce()>,"), [])

    def test_a_change_where_jobs_are_kept_is_told(self):
        for path in ("app/src/starting.rs", "app/src/plat/thread.rs"):
            for more in (self.LATER.format("Job"), "pub fn forget_all() {\n    WAITING.locked().clear();\n}\n"):
                errors = self.told(path, lambda text, more=more: text.replace("\n\n", f"\n\n{more}\n", 1))
                self.assertEqual(len(errors), 1, (path, more))
                self.assertIn(path, errors[0])
            self.assertEqual(self.told(path, lambda text: text.replace("\n\n", "\n\n// A comment.\n\n", 1)), [], path)

    def test_a_change_of_what_names_work_elsewhere_is_told(self):
        later = self.LATER.format("thread::Job")

        def without(text):
            """`text` with its first name of work taken out."""
            names = [m for m in drops.WORK_RE.finditer(text) if "//" not in text[: m.start()].rpartition("\n")[2]]
            return text[: names[0].start()] + "u32" + text[names[0].end() :]

        for path in drops.WORK_FILES.keys() - drops.KEEPS_WORK:
            for change in (without, lambda text: later + text, lambda text: later + without(text)):
                self.assertEqual(len(self.told(path, change)), 1, path)
            self.assertEqual(self.told(path, lambda text: f"fn other() {{}}\n{text}"), [], path)
        with mock.patch.dict(drops.WORK_FILES, {"app/src/gone.rs": "0" * 8}):
            self.assertIn("app/src/gone.rs (gone)", drops.check_work(self.ROOT)[0])

    def test_a_change_of_a_function_that_has_work_is_told(self):
        # A channel's type can be inferred, so nothing but the body tells.
        for path, line in (
            ("app/src/nav/files/work.rs", "    let started = app.plat.spawn(worker, run);\n"),
            ("app/src/plat/camera.rs", "        drop(job);\n"),
            ("app/src/plat/contract.rs", "        let notes = self.notes.clone();\n"),
        ):
            errors = self.told(path, lambda text, line=line: text.replace(line, f"    later.send(run);\n{line}", 1))
            self.assertEqual(len(errors), 1, path)
        takes = "fn keep(key: [u8; 4], work: Box<dyn FnOnce()>) {{\n    if a {{\n        b();\n    }}\n    {}(work);\n}}\nfn next() {{ {}(); }}\n"
        first, body, after = (drops.work_digest("app/src/queue.rs", takes.format(*calls)) for calls in ("cc", "dc", "cd"))
        self.assertNotEqual(first, body)
        self.assertEqual(first, after)

    def test_the_message_says_what_to_look_for_and_what_it_costs(self):
        (error,) = self.told("app/src/queue.rs", lambda _: self.LATER.format("thread::Job"))
        digest = drops.work_digest("app/src/queue.rs", self.LATER.format("thread::Job"))
        for part in (f"app/src/queue.rs ({digest})", "any other thread", "charged", "WORK_FILES", "ANY_THREAD_DROPS_WORK"):
            self.assertIn(part, error)
        with mock.patch.object(drops, "ANY_THREAD_DROPS_WORK", True):
            self.assertEqual(self.told("app/src/queue.rs", lambda _: self.LATER.format("thread::Job")), [])


class Threads(unittest.TestCase):
    def total(self, bodies, names=(), tables=None, numbers=()):
        """The bytes a standing thread needs that only calls `SITE`; the linker wrote no address at `numbers`."""
        code = {ROOT: ("bl 100100 <site>",), SITE: BOX_DROP} | bodies
        funcs = elf_read.parse_disasm("".join(function(*lines, start=at) for at, lines in code.items()))
        for fn in funcs.values():
            fn.numbers = set(numbers)
        known = {at: f"app::f{at:x}" for at in code} | {ROOT: STANDING} | dict(names)
        budgets = {"Main": 0x40000, "Worker::Standing": 0x3000}
        errors, report = check_stacks.analyze(
            funcs, known, {}, budgets, set(), overhead=0, tables=TABLES if tables is None else tables, coders=1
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

    def test_a_call_that_is_followed_drops_nothing_unknown(self):
        funcs = elf_read.parse_disasm(function(*BOX_DROP, start=SITE) + function("bx lr", start=GLUE))
        for followed, found in ((set(), {GLUE}), ({SITE}, set())):
            dropped = drops.Drops(funcs, dict.fromkeys(funcs, "x"), {TABLE: (GLUE, METHOD)}, set(), dict.fromkeys(funcs, 8), {at: set() for at in funcs}, followed)
            self.assertEqual(dropped.graph(SITE)[1][SITE], found)

    def test_a_dropped_object_may_hold_another(self):
        nested = {GLUE: ("sub sp, sp, #32", "bl 100100 <site>"), PAYLOAD: ("sub sp, sp, #8", "bl 100100 <site>")}
        self.assertEqual(self.total(nested), 16 + 32 + 8)

    def test_the_work_of_a_thread_is_dropped_where_it_was_made(self):
        work = {WORK: (BIG,), MAKER: ("bx lr", ".word 0x00500010")}
        self.assertEqual(self.total(work, {MAKER: "app::main"}), 16)
        self.assertEqual(self.total(work | {ROOT: ("bl 100100 <site>", "bl 100200 <maker>")}), 16 + 16384)
        # The maker is reached only through drop code.
        self.assertEqual(self.total(work | {GLUE: ("bl 100200 <maker>",)}), 16 + 16384)

    def test_every_thread_pays_for_work_that_any_may_drop(self):
        work, other = {WORK: (BIG,), MAKER: ("bx lr", ".word 0x00500010")}, {MAKER: "app::main"}
        for is_any, needed in ((False, 16), (True, 16 + 16384)):
            with mock.patch.object(drops, "ANY_THREAD_DROPS_WORK", is_any):
                self.assertEqual(self.total(work, other), needed)

    # Keeps its caller's `r1` and `r2` as the object and the table.
    KEEPER = (
        "mov r5, r1", "mov r4, r2", "bl 100a00 <malloc>", "cmp r0, #0", "ldrne r1, [pc, #32]", "ldrne r2, [pc, #32]",
        "strne r5, [r0]", "strne r4, [r0, #4]", "strne r1, [r0, #8]", "strne r2, [r0, #12]", "bx lr",
        "mov r0, r5", "mov r1, r4", f"bl 100800 <x_{MADE}_drop>", ".word 0x00100800", ".word 0x00100700",
    )
    # The same code inlined, with a table of its own.
    INLINED = (
        f"bl 100a00 <x_{MADE}_x>", "ldrne r1, [pc, #12]", "ldrne r2, [pc, #12]", "ldrne r3, [pc, #12]",
        "stmibne r0, {r1, r2, r3}", "bx lr",
        ".word 0x00500020", ".word 0x00100800", ".word 0x00100700",
    )
    USER = ("ldr r2, [pc, #0]", f"b 100200 <x_{MADE}>", ".word 0x00500020")

    def error(self, bodies=None, numbers=(), **changed):
        """The bytes needed to drop an I/O error, whose payload costs 64."""
        parts = {
            "root": ("ldr r1, [r4, #12]", "cmp r2, #3", "mov r0, r4", "blx r1"), "maker": self.KEEPER,
            "outer": ("ldmib r4, {r1, r2}", "blx r2"), "inner": BOX_DROP, "user": self.USER,
            "payload": ("sub sp, sp, #64",), "glue": (BIG,), "site": ("bx lr",),
        } | changed
        places = {"root": ROOT, "maker": MAKER, "outer": OUTER, "inner": INNER, "user": OTHER, "payload": PAYLOAD, "glue": GLUE, "site": SITE}
        return self.total({places[part]: lines for part, lines in parts.items()} | (bodies or {}), {MAKER: PAYLOAD_MAKER}, numbers=numbers)

    def test_work_that_no_thread_is_seen_to_make_is_dropped_by_any(self):
        self.assertEqual(self.total({WORK: (BIG,)}), 16 + 16384)
        self.assertEqual(self.total({WORK: (BIG,), MAKER: ("bx lr", ".word 0x00500010")}), 16 + 16384)
        # Another thread is seen to make it.
        other = {MAKER: "app::main"}
        self.assertEqual(self.total({WORK: (BIG,), MAKER: ("bx lr", ".word 0x00500010")}, other), 16)

    def test_a_number_that_equals_an_address_is_none(self):
        work = {WORK: (BIG,), MAKER: ("bx lr", ".word 0x00500010")}
        self.assertEqual(self.total(work, {MAKER: "app::main"}, numbers=[MAKER + 4]), 16 + 16384)
        elsewhere = {ROOT: ("bl 100100 <site>", "bl 100200 <maker>"), 0x100B00: ("bx lr", ".word 0x00500010")}
        found = [self.total(work | elsewhere, {0x100B00: "app::main"}, numbers=at) for at in ((), [MAKER + 4])]
        self.assertEqual(found, [16 + 16384, 16])
        # The drops of an error, its maker, and what that maker holds.
        for number in (INNER, OUTER, MAKER):
            stray = {0x100B00: ("bx lr", f".word 0x{number:08x}")}
            self.assertEqual([self.error(stray, numbers=at) for at in ((), [0x100B04])], [16 + 16384, 16 + 64])
        maker = (*self.KEEPER, ".word 0x00100300")
        self.assertEqual([self.error(maker=maker, numbers=at) for at in ((), [MAKER + 64])], [16 + 16384, 16 + 64])

    def test_the_check_asks_the_linker_which_words_are_addresses(self):
        elf, code = image(), function("bl 100100 <site>", start=ROOT) + function("bx lr", ".word 0x00100300", ".word 0x00100400", start=SITE)
        elf.pointers = {SITE + 4: GLUE}
        with (
            mock.patch("elf_read.read_nm", return_value=({}, {})),
            mock.patch("elf_read.read_objdump", return_value=code),
            mock.patch("elf_read.Elf32", return_value=elf),
            mock.patch("check_stacks.analyze", return_value=([], ["a thread", None, None])) as analyze,
            contextlib.redirect_stdout(io.StringIO()),
            contextlib.redirect_stderr(io.StringIO()),
        ):
            check_stacks.main(["--elf", __file__])
        self.assertEqual(analyze.call_args.kwargs["funcs"][SITE].held(), {GLUE})

    def test_an_error_drops_only_the_payloads_its_makers_store(self):
        self.assertEqual(self.error(), 16 + 64)
        self.assertEqual(self.error(user=(self.USER[0], "b 100200 <any_name>", self.USER[2])), 16 + 64)
        self.assertEqual(self.error(user=("ldr r2, [pc, #0]", f"b 100200 <x_{MADE}>", ".word 0x00500030")), 16)

    def test_a_payload_of_unknown_table_can_be_any_object(self):
        for user in (
            (f"b 100200 <x_{MADE}>",),
            # It holds a table and passes another.
            ("ldr r1, [pc, #4]", "ldr r2, [r1]", f"b 100200 <x_{MADE}>", ".word 0x00500020"),
            ("ldr r2, [pc, #4]", "movne r2, r3", f"b 100200 <x_{MADE}>", ".word 0x00500020"),
            ("bx lr", ".word 0x00100200"),
        ):
            self.assertEqual(self.error(user=user), 16 + 16384, user)
        self.assertEqual(self.error(maker=self.KEEPER[:7] + ("nop",) + self.KEEPER[8:]), 16 + 16384)

    def test_a_maker_inlined_elsewhere_counts_with_its_own_table(self):
        empty = ("ldr r2, [pc, #0]", f"b 100200 <x_{MADE}>", ".word 0x00500030")
        self.assertEqual(self.error(user=empty, site=self.INLINED), 16 + 64)
        self.assertEqual(self.error(user=empty, site=(self.INLINED[0], "mov r1, r7", *self.INLINED[2:])), 16 + 16384)
        # The words are sure only under one and the same condition.
        later = [line.replace("#12", "#16") for line in self.INLINED]
        for between, needed in (
            ("nop", 64), ("cmp r5, #0", 16384), ("subs r5, r5, #1", 16384), ("subsne r5, r5, #1", 16384), ("bl 100a00 <free>", 16384),
            ("cmn r5, #1", 16384), ("tst r5, #1", 16384), ("teq r5, r6", 16384), ("tstne r5, #1", 16384), ("vmrs APSR_nzcv, fpscr", 16384),
        ):
            self.assertEqual(self.error(user=empty, site=(*later[:4], between, *later[4:])), 16 + needed, between)
        # A call keeps these registers, not the flags.
        kept = [line.replace("r1", "r5").replace("r2", "r6").replace("r3", "r7") for line in later]
        for between, needed in (("nop", 64), ("bl 100a00 <free>", 16384)):
            self.assertEqual(self.error(user=empty, site=(*kept[:4], between, *kept[4:])), 16 + needed, between)
        in_blocks = (later[0], "b 100108 <next>", *later[1:4], "b 100118 <next>", *later[4:])
        self.assertEqual(self.error(user=empty, site=in_blocks), 16 + 16384)
        in_one = (later[0], "nop", "nop", *(line.replace("#16", "#12") for line in later[1:4]), *later[4:])
        self.assertEqual(self.error(user=empty, site=in_one), 16 + 64)
        self.assertEqual(self.error(user=empty, site=[line.replace("stmibne", "stmibeq") for line in self.INLINED]), 16 + 16384)

    LOADED = ("ldr r1, =0x500020", "ldr r2, =0x100800", "ldr r3, =0x100700")

    def second(self, *lines, bodies=None):
        """The error with this second maker; `=address` stands after its code."""
        code, words = [], []
        for i, line in enumerate(lines):
            start, _, word = line.partition("=")
            code.append(f"{start}[pc, #{4 * (len(lines) + 1 + len(words) - i) - 8}]" if word else line)
            words += [f".word {word}"] if word else []
        empty = ("ldr r2, [pc, #0]", f"b 100200 <x_{MADE}>", ".word 0x00500030")
        return self.error(user=empty, site=(*code, "bx lr", *words), bodies=bodies)

    def test_a_maker_whose_every_error_is_not_seen_can_hold_any_object(self):
        maker, (small, inner, outer), other = self.second, self.LOADED, "ldr r1, =0x500000"
        new, fill, done = f"bl 100a00 <x_{MADE}_x>", "stmib r0, {r1, r2, r3}", ("mov r2, #0", "mov r3, #0")
        one = (new, small, inner, outer, fill, *done)
        for lines in (one, (*one, *one), (*one, new, "ldr r1, =0x500030", inner, outer, fill), (*one, small, "bl 100800 <inner>")):
            self.assertEqual(maker(*lines), 16 + 64)
        kept = (inner, "str r2, [sp, #8]", outer, "str r3, [sp, #12]")
        for why, second in {
            "kept on the stack": (*kept, new, other, "ldr r2, [sp, #8]", "ldr r3, [sp, #12]", fill),
            "moved by another register": (new, other, "str r1, [r0, #4]", inner, outer, "vmov d0, r2, r3", "vstr d0, [r0, #8]"),
            "built on the stack": (other, inner, outer, "stmib sp, {r1, r2, r3}", "bl 100a00 <memcpy>"),
            "built with another shape": (new, other, inner, outer, "stm r0, {r1, r2, r3}"),
            "half of it seen": (new, other, inner, "str r1, [r0, #4]", "str r2, [r0, #8]"),
            "filled elsewhere": (new, other, inner, outer, "bl 100a00 <fill>"),
            "filled through a pointer": (new, other, inner, outer, "blx r7"),
            "loaded and forgotten": (inner, *done),
            "read as other data": ("ldrb r5, [pc, #40]",),
            "reached by a switch": ("ldr pc, [r7, r8, lsl #2]",),
            "one register for both": (new, other, "str r1, [r0, #4]", inner, "eor r3, r2, r7", "str r3, [r0, #8]"),
            "a box of its own dropped": ("mov r0, r7", "mov r1, r8", "bl 100800 <inner>"),
            "a box of another kind dropped": ("mov r0, r7", other, "bl 100800 <inner>"),
        }.items():
            for lines in ((*one, *second), (*second, *one)):
                with self.subTest(why, first=lines[:2]):
                    self.assertEqual(maker(*lines), 16 + 16384)
        # After a panic the first maker drops what it was given.
        for reg, needed in (("r4", 64), ("r5", 16384), ("r8", 16384), ("r2", 16384)):
            self.assertEqual(self.error(maker=(*self.KEEPER[:12], f"mov r1, {reg}", *self.KEEPER[13:])), 16 + needed, reg)
        drop = f"bl 100800 <x_{MADE}_drop>"
        for second, needed in (("mov r1, r4", drop), 64), (("mov r1, r5", drop), 16384), (("nop", "bl 100a00 <free>"), 64):
            twice = (*self.KEEPER[:11], "mov r1, r4", drop, "udf #1", *self.KEEPER[14:], *second)
            self.assertEqual(self.error(maker=twice), 16 + needed, second)
        # One load, for one error that is seen and one that is not.
        again = {
            "on the stack": ("str r2, [sp, #8]", "str r3, [sp, #12]"), "elsewhere": ("bl 100a00 <fill>",), "in a pair": ("vmov d0, r2, r3",),
            "through a pointer": ("blx r7",), "in another place of the object": ("str r2, [r0, #16]",),
        }
        for why, use in again.items():
            self.assertEqual(maker(*one[:5], *use, *done), 16 + 16384, why)
        self.assertEqual(maker(*one[:5], "nop", *done), 16 + 64)
        # The offsets count from the object, not from a pointer into it.
        for store, needed in (("stm r5, {r1, r2, r3}", 64), ("stmib r5, {r1, r2, r3}", 16384)):
            self.assertEqual(maker(*one[:4], "add r5, r0, #4", store, *done), 16 + needed, store)
        # A jump within the maker hands nothing on; one out of it does.
        for jump, needed in (("b 100114 <next>", 64), ("bne 100114 <next>", 64), ("bne 100a00 <fill>", 16384)):
            self.assertEqual(maker(*one[:4], jump, *one[4:]), 16 + needed, jump)

    def test_an_address_left_over_at_a_call_is_handed_to_nobody(self):
        def needed(*callee, more=(), after=(), **others):
            """The error with a second maker that calls `callee` right after the first drop is stored."""
            lines = (f"bl 100a00 <x_{MADE}_x>", *self.LOADED, "stmib r0, {r1, r2, r3}", *more, "bl 100b00 <next>", *after)
            bodies = {0x100B00: callee} if callee else {}
            return self.second(*lines, bodies=bodies | {int(at, 16): body for at, body in others.items()}) - 16

        back = "bx lr"
        for callee in (
            ("mov r2, r0", "mov r3, #0", back), ("cmp r0, #0", "bxeq lr", "mov r2, #1", "mov r3, r2", back), ("push {r4, lr}", "ldr r3, [r0]", "ldrd r2, [r0]", "pop {r4, pc}"),
            ("cmp r0, #0", "beq 100b14 <next+0x14>", "ldr r2, [r0]", "ldr r3, [r2]", "b 100b00 <next>", back), ("udf #1",),
        ):
            self.assertEqual(needed(*callee), 64, callee)
        for callee in (
            ("mov r4, r2", back), ("str r3, [r0]", back), ("push {r1, r2, r3, lr}", back), ("stm r0, {r1-r3}", back), ("ldr r0, [r2, #4]", back), ("ldr r0, [r0, r3]", back),
            ("movne r2, r0", "movne r3, r0", "add r0, r2, r3", back), ("cmp r0, #0", "beq 100b10 <next+0x10>", "mov r2, #0", back, "mov r0, r2", back), ("ldm r2, {r0, r1}", back),
            ("mov r2, #0", "blx r0", back), ("ldr pc, [r0]",), ("svc 0x00000032", back), ("bl 200000 <gone>", back), ("vmov s0, r3", back), ("movt r2, #1", back), ("mov r2, #0",), (),
        ):
            self.assertEqual(needed(*callee), 16384, callee)
        # What the callee calls, or jumps to, may read it.
        for body, cost in ((("mov r0, r3", back), 16384), (("mov r2, #0", "mov r3, #0", back), 64), (("cmp r0, #0", "bne 100c00 <f>", back), 64)):
            for call in (("bl 100c00 <f>", back), ("b 100c00 <f>",), ("bne 100c00 <f>", back)):
                self.assertEqual(needed(*call, **{"100c00": body}), cost, (call, body))
        # It can come back as it went, and be used then.
        for callee, after, cost in (
            ((back,), ("str r2, [r7, #8]",), 16384), ((back,), ("mov r0, r2", "str r0, [sp]"), 16384), ((back,), ("bl 100b00 <next>", "vmov s0, r3"), 16384),
            ((back,), ("bl 100b00 <next>", "mov r2, #0"), 64), (("mov r2, #0", "mov r3, #0", back), ("str r2, [r7, #8]", "str r3, [sp]"), 64),
        ):
            self.assertEqual(needed(*callee, after=after), cost, (callee, after))
        # So it can when the maker ends in the callee, or returns.
        made = (f"bl 100a00 <x_{MADE}_x>", *self.LOADED, "stmib r0, {r1, r2, r3}")
        for end, callee, cost in (
            (("b 100b00 <next>",), (back,), 64), (("mov r0, r2", "b 100b00 <next>"), (back,), 16384), (("mov r0, r2", "b 100b00 <next>"), ("mov r0, #0", back), 64),
            (("mov r0, r2", "bne 100b00 <next>", "mov r0, #0"), (back,), 16384), (("mov r0, r2", "bx lr"), (back,), 16384), (("mov r0, r3", "pop {r4, pc}"), (back,), 16384),
            (("mov r0, r2", "bxeq lr", "mov r0, #0"), (back,), 16384), (("mov r0, #0", "bx lr"), (back,), 64),
        ):
            self.assertEqual(self.second(*made, *end, bodies={0x100B00: callee}) - 16, cost, (end, callee))
        # A panic hands on what these registers hold.
        self.assertEqual(needed(back, more=("mov r6, r2",)), 64)
        self.assertEqual(needed(back, more=("mov r6, r2",), after=("udf #1", "str r6, [r7, #8]")), 16384)

    def test_a_proof_that_fails_is_told_with_the_function(self):
        site = (f"bl 100a00 <x_{MADE}_x>", "ldr r1, [pc, #4]", "blx r3", "bx lr", ".word 0x00100800")
        for bodies, names, told in (
            ({}, {}, []), ({SITE: site}, {}, ["app::f100100"]), ({}, {MAKER: "app::gone"}, [PAYLOAD_MAKER]),
            ({GLUE: ("bl 100800 <inner>",)}, {}, ["app::f100300"]), ({OTHER: ("bx lr", ".word 0x00100200")}, {}, ["app::f100500"]),
        ):
            with mock.patch.object(self, "total", side_effect=lambda code, known, **_: (code, known)):
                code, known = self.error()
            code |= bodies
            known = {at: f"app::f{at:x}" for at in code} | known | names
            funcs = elf_read.parse_disasm("".join(function(*lines, start=at) for at, lines in code.items()))
            self.assertEqual(drops.unproved(funcs, known, TABLES), told, (bodies, names))
            if not told:
                # A caller whose call is not found in its code.
                funcs[OTHER].code = []
                self.assertEqual(drops.unproved(funcs, known, TABLES), [f"app::f{OTHER:x}"])
            out, elf = io.StringIO(), image()
            elf.pointers = {at: word for fn in funcs.values() for at, word in fn.words.items()}
            with (
                mock.patch("elf_read.read_nm", return_value=(known, {})),
                mock.patch("elf_read.read_objdump", return_value="".join(function(*lines, start=at) for at, lines in code.items())),
                mock.patch("elf_read.Elf32", return_value=elf),
                mock.patch("drops.read_tables", return_value=TABLES),
                contextlib.redirect_stdout(out),
                contextlib.redirect_stderr(io.StringIO()),
            ):
                check_stacks.main(["--elf", __file__])
            notes = [line for line in out.getvalue().splitlines() if "I/O error" in line]
            self.assertEqual([name in note for name, note in zip(told, notes, strict=True)], [True] * len(told), notes)

    def test_an_errors_drop_that_others_share_can_drop_any_object(self):
        # Merged with the drop of a box, it has that box's callers.
        self.assertEqual(self.error(glue=(BIG, "bl 100800 <inner>")), 16 + 16384 + 64)
        self.assertEqual(self.error(glue=(BIG, "bx lr", ".word 0x00100800")), 16 + 16384)
        merged = TABLES | {0x500040: (INNER, METHOD)}
        with mock.patch.dict(TABLES, merged):
            self.assertEqual(self.error(), 16 + 16384)

    def test_an_error_nobody_is_seen_to_make_drops_any_object(self):
        self.assertEqual(self.total({ROOT: ("ldr r1, [r4, #12]", "cmp r2, #3", "mov r0, r4", "blx r1"), GLUE: (BIG,)}), 16384)

    def test_the_check_follows_the_tables_of_the_file(self):
        code = function("bl 100100 <site>", start=ROOT) + function(*BOX_DROP, start=SITE) + function(BIG, start=GLUE)
        for table, exceeded in (((GLUE, 12, 4, METHOD), True), ((0, 12, 4, GLUE), False)):
            err = io.StringIO()
            with (
                mock.patch("elf_read.read_nm", return_value=({ROOT: STANDING, SITE: "x", GLUE: "y"}, {})),
                mock.patch("elf_read.read_objdump", return_value=code),
                mock.patch("elf_read.Elf32", return_value=image(*table)),
                mock.patch("drops.check_work", return_value=["work is named elsewhere"]),
                contextlib.redirect_stdout(io.StringIO()),
                contextlib.redirect_stderr(err),
            ):
                self.assertEqual(check_stacks.main(["--elf", __file__]), 1)
            self.assertIn("work is named elsewhere", err.getvalue())
            self.assertEqual("stack budget exceeded: Standing" in err.getvalue(), exceeded, err.getvalue())

    def test_a_binary_with_no_table_is_refused(self):
        for tables, refused in ((TABLES, False), ({}, True)):
            err = io.StringIO()
            with (
                mock.patch("elf_read.read_nm", return_value=({}, {})),
                mock.patch("elf_read.read_objdump", return_value=""),
                mock.patch("elf_read.Elf32", return_value=image()),
                mock.patch("drops.read_tables", return_value=tables),
                contextlib.redirect_stdout(io.StringIO()),
                contextlib.redirect_stderr(err),
            ):
                self.assertEqual(check_stacks.main(["--elf", __file__]), 1)
            self.assertEqual("no trait object's table found" in err.getvalue(), refused)


class Deepest(unittest.TestCase):
    """The line that tells which table makes the drop of an unknown object cost most."""

    def lines(self, *words, **told):
        """What the check prints of a program with the data `words`."""
        out, bodies = io.StringIO(), {
            ROOT: ("bl 100100 <site>",), SITE: BOX_DROP, GLUE: ("sub sp, sp, #64",), WORK: ("sub sp, sp, #32", "bl 100600 <x>"), METHOD: ("sub sp, sp, #4096",),
        }
        with (
            mock.patch("elf_read.read_nm", return_value=({at: f"app::f{at:x}" for at in bodies}, {})),
            mock.patch("elf_read.read_objdump", return_value="".join(function(*lines, start=at) for at, lines in bodies.items())),
            mock.patch("elf_read.Elf32", return_value=image(*words, **told)),
            contextlib.redirect_stdout(out),
            contextlib.redirect_stderr(io.StringIO()),
        ):
            check_stacks.main(["--elf", __file__])
        return [line for line in out.getvalue().splitlines() if "unknown object:" in line]

    def test_the_line_names_the_table_and_its_object(self):
        two = (GLUE, 12, 4, METHOD, WORK, 24, 8, METHOD, 7)
        line = (
            "check_stacks: dropping an unknown object: at most 4128 B, by app::f100400; "
            "its table at 0x500010 (size 24, alignment 8) is byte 0 of a nameless object of 20 B at 0x500010"
        )
        self.assertEqual(self.lines(*two, 7, starts=(0, 4, 9)), [line])
        # The pixels that a pointer leads to lie deep within an object.
        held = self.lines(*two, TABLE + 16, 7, starts=(0, 10))
        self.assertEqual([told.partition(" is ")[2] for told in held], ["byte 16 of a nameless object of 40 B at 0x500000"])
        named = self.lines(*two, starts=(0, 4), named=[(4, 20, "ui::font::REGULAR_13")])
        self.assertEqual([told.partition(" is ")[2] for told in named], ["byte 0 of ui::font::REGULAR_13, an object of 20 B at 0x500010"])

    def test_a_drop_that_no_unknown_object_can_have_is_not_named(self):
        # A thread's own work is dropped by its maker alone.
        dropped = mock.Mock(any={GLUE}, frames={GLUE: 64, WORK: 4096}, calls={GLUE: set(), WORK: set()}, names={GLUE: "x::glue", WORK: "x::work"})
        tables = {TABLE: (GLUE, METHOD), TABLE + 16: (WORK, METHOD)}
        line = check_stacks.deepest_drop(dropped, tables, image(GLUE, 12, 4, METHOD, WORK, 24, 8, METHOD, starts=(0, 4)))
        self.assertIn("at most 64 B, by x::glue; its table at 0x500000", line)

    def test_a_program_without_drop_code_has_no_line(self):
        self.assertEqual(self.lines(0, 12, 4, METHOD), [])


if __name__ == "__main__":
    unittest.main()
