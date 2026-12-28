"""Tests that the stack check follows what a panic runs on the thread that dies.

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
import libraries
import panics
import stack_rules
from test_call_sites import function
from test_drops import STANDING
from test_tables import image

NAMES = {
    "main": "app::main", "standing": STANDING, "again": STANDING.replace("pass<x>", "pass<y>"), "fmt": "core::panicking::panic_fmt", "hub": stack_rules.PANIC_HUB,
    "raise": "_Unwind_RaiseException", "rust": "__rustc::rust_panic", "resume": "_Unwind_Resume",
    "eh": stack_rules.PERSONALITIES[0], **{f"pr{i}": name for i, name in enumerate(stack_rules.PERSONALITIES[1:])},
    "get": "<x::Payload as alloc::panicking::PanicPayload>::get", "take": "<x::Payload as alloc::panicking::PanicPayload>::take_box", "type_id": "<&str as core::any::Any>::type_id",
    "hook": stack_rules.HOOK, "keep": stack_rules.KEEP, "is_screen": stack_rules.IS_SCREEN, "light": "app::plat::led::clear",
    "ctru": stack_rules.HOOKS[1], "default": stack_rules.HOOKS[2], **{f"shim{i}": f"<{hook}{stack_rules.HOOK_SHIM}" for i, hook in enumerate(stack_rules.HOOKS)},
    "open": "app::plat::bare::open", "files": "<app::plat::fs::Archive as server::platform::fs::Fs>::open", "other": "server::x::f", "drop": "core::ptr::drop_glue::<x>",
    "write": "core::fmt::write", "debug": "<server::x::Fault as core::fmt::Debug>::fmt", "display": "<server::x::Fault as core::fmt::Display>::fmt",
    "escaped": stack_rules.WRITERS[0], "cleanup": "std::panicking::catch_unwind::cleanup",
}
AT = {key: 0x200000 + 0x100 * i for i, key in enumerate(NAMES)}
PAYLOAD, ANY, HOOK_TABLES, OTHER_TABLE, PLAIN, DEBUG = 0x500000, 0x500020, (0x500040, 0x500060, 0x500080), 0x5000A0, 0x5000C0, 0x5000E0
# The program can change what stands here.
STATIC = 0x600000
TABLES = {PAYLOAD: ("get", "take"), ANY: ("type_id",), OTHER_TABLE: ("other",), DEBUG: ("debug",)} | {
    table: (f"shim{i}", f"shim{i}", key) for i, (table, key) in enumerate(zip(HOOK_TABLES, ("hook", "ctru", "default"), strict=True))
}


DATA = {".rodata": elf_read.Section(".rodata", 1, PAYLOAD, 0, 0x1000), ".data": elf_read.Section(".data", 1, STATIC, 0, 0x100)}


def to(key):
    return f"{AT[key]:x} <{key}>"


BODIES = {
    "main": ("sub sp, sp, #16", f"bl {to('fmt')}", f"bl {to('resume')}"),
    "standing": ("sub sp, sp, #16", f"bl {to('fmt')}", f"bl {to('resume')}"),
    "fmt": ("sub sp, sp, #32", f"bl {to('hub')}", f".word 0x{PAYLOAD:08x}"),
    "hub": ("sub sp, sp, #88", "blx r1", f"bl {to('rust')}"),
    "rust": ("sub sp, sp, #40", f"bl {to('raise')}"),
    "raise": ("sub sp, sp, #504", "blx r3"),
    "resume": ("sub sp, sp, #52", "blx r3"),
    "eh": ("sub sp, sp, #72",),
    "get": (f"bl {to('write')}", "bx lr", f".word 0x{ANY:08x}"),
    "write": ("sub sp, sp, #56", "blx r3"),
    "hook": (
        "push {r4, r5, fp, lr}", "mov r5, r0", "mov r0, r1", "mov r4, r1", f"bl {to('keep')}", f"bl {to('is_screen')}", "cmp r0, #0",
        "popeq {r4, r5, fp, pc}", f"bl {to('light')}", "ldrd r0, [r5]", "ldr r2, [r1, #20]", "mov r1, r4", "pop {r4, r5, fp, lr}", "bx r2",
    ),
    "keep": ("sub sp, sp, #608", "mov r8, r0", "ldrd r4, [r8]", "ldr r5, [r5, #12]", "add r0, sp, #24", "mov r1, r4", "blx r5", f"bl {to('open')}"),
    "light": ("sub sp, sp, #1000",),
    "ctru": ("sub sp, sp, #2000",),
    "open": ("sub sp, sp, #32",),
    "files": ("sub sp, sp, #16384",),
}
# On the screen's thread any pointer can be another hook's, that of `keep` too.
ENTRY, HOOK, STD, SCREEN = 32 + 88, 16 + 608 + 32, 40 + 504 + 72, 16 + 608 + 2000
MESSAGE = 56
FREE = 0x3000 // 4


class AfterPanic(unittest.TestCase):
    def verdict(self, names=None, tables=None, ratio=0.75, stack=0x3000, numbers=(), plain=(), symbols=(), **changed):
        """The errors, and the figures of the hook, the rest of std and the screen's hook."""
        names = {at: name for key, at in AT.items() if (name := (NAMES | (names or {}))[key])}
        code = "".join(function(*(BODIES | changed).get(key, ("bx lr",)), start=AT[key]) for key in NAMES if AT[key] in names)
        words = {}
        for table, methods in (TABLES | (tables or {})).items():
            drop = AT["drop"] if table == OTHER_TABLE else 0
            words |= {table + 4 * i: word for i, word in enumerate((drop, 4, 4, *(AT.get(key, key) for key in methods)))}
        words |= {PLAIN + 4 * i: AT.get(key, key) for i, key in enumerate(plain or ("type_id", "other", "type_id"))}
        funcs = elf_read.parse_disasm(code)
        for fn in funcs.values():
            fn.numbers = set(numbers)
        starts = {table: (0, AT[methods[0]]) for table, methods in (TABLES | (tables or {})).items()}
        with mock.patch("panics.check", side_effect=panics.check) as check:
            errors, report = check_stacks.analyze(
                funcs, names, {}, {"Main": 0x40000, "Worker::Standing": stack}, set(),
                max_ratio=ratio, tables=starts, elf=mock.Mock(read_u32=words.get, pointers=words, starts={PLAIN, STATIC, *starts}, sections=DATA, symbols=[*symbols]),
                coders=1,
            )
        # The deepest of each kind stands last.
        self.line, self.threads = report[-1], dict(sorted((line.split()[0], int(line.split()[1])) for line in report if line and line.startswith("  ")))
        if self.line is None:
            return errors, None
        parts = check.call_args.args[0].parts
        (self.message, hook, std), (self.on_screen, screen, _) = ([need for need, _ in parts(label)] for label in ("Standing", "Main"))
        return errors, (hook, std, screen)

    def hook(self, *lines, **changed):
        """What the hook needs beyond the entry, when these lines are its code."""
        errors, figures = self.verdict(hook=lines, **changed)
        self.assertEqual([error for error in errors if "matches nothing" in error], [])
        return figures[0] - ENTRY

    def test_each_part_is_the_deepest_path_through_it(self):
        self.assertEqual(self.verdict(), ([], (ENTRY + HOOK, ENTRY + STD, ENTRY + SCREEN)))
        self.assertEqual((self.message, self.on_screen), (ENTRY + MESSAGE, ENTRY + MESSAGE))
        self.assertEqual(self.line, (
            "check_stacks: after a panic: 176 B to format its message, then 776 B for the hook, then 736 B for the rest of std; "
            f"at most 776 B of the {FREE} B that Standing keeps free, {FREE - 776} B left; on the screen's thread 2744 B of 65536 B"
        ))

    def test_a_deeper_call_in_the_hook_moves_its_figure(self):
        errors, figures = self.verdict(open=("sub sp, sp, #32", f"bl {to('other')}"), other=("sub sp, sp, #64",))
        self.assertEqual((errors, figures), ([], (ENTRY + HOOK + 64, ENTRY + STD, ENTRY + SCREEN)))

    def test_a_hook_over_what_a_thread_keeps_free_fails(self):
        room = FREE - ENTRY - HOOK + 32
        self.assertEqual(self.verdict(open=(f"sub sp, sp, #{room}",))[0], [])
        errors, _ = self.verdict(open=(f"sub sp, sp, #{room + 8}",))
        self.assertEqual(len(errors), 1)
        self.assertTrue(errors[0].startswith(f"the panic hook needs {FREE + 8} B, more than the {FREE} B that Standing keeps free: core::panicking::panic_fmt=32B > "), errors[0])
        self.assertIn(f"app::crash::keep::<app::plat::bare::rest, app::plat::bare::add_panic>=608B > app::plat::bare::open={room + 8}B", errors[0])
        # The room follows the stack and the limit of the threads' own code.
        self.assertEqual(self.verdict(open=(f"sub sp, sp, #{room + 8}",), ratio=0.5)[0], [])
        self.assertEqual(self.verdict(open=(f"sub sp, sp, #{room + 8}",), stack=0x4000)[0], [])

    def test_what_std_or_the_screens_hook_needs_is_held_too(self):
        errors, _ = self.verdict(eh=(f"sub sp, sp, #{FREE}",))
        self.assertEqual([error.split(" B, ")[0] for error in errors], [f"the rest of std after a panic needs {ENTRY + 544 + FREE}"])
        # `_Unwind_Resume` runs without the entry.
        self.assertEqual(self.verdict(resume=("sub sp, sp, #3000", "blx r3"))[1][1], 3000 + 72)
        errors, _ = self.verdict(light=("sub sp, sp, #65536",))
        self.assertIn(f"the panic hook needs {ENTRY + 16 + 65536} B, more than the 65536 B that Main keeps free", "\n".join(errors))

    def test_the_hook_reaches_the_platform_unless_its_pointer_is_the_payloads(self):
        head, tail = ("sub sp, sp, #608",), ("mov r1, r4", "blx r5")
        for lines, cost in (
            (("ldrd r4, [r0]", "ldr r5, [r5, #12]"), 0), (("ldm r0, {r4, r5}", "ldr r5, [r5, #16]"), 0),
            (("ldrd r4, [r1]", "ldr r5, [r5, #12]"), 16384), (("ldr r5, [r0, #8]", "ldr r5, [r5, #12]"), 16384),
            (("ldr r5, [r0, #4]",), 16384), (("ldr r5, [pc, #8]", "ldr r5, [r5]", "ldr r5, [r5, #12]"), 16384),
            (("ldr r5, [r0, #4]", "ldrne r5, [r1, #4]", "ldr r5, [r5, #12]"), 16384),
        ):
            _, figures = self.verdict(keep=(*head, *lines, *tail, f".word 0x{ANY:08x}"))
            self.assertEqual(figures[0] - ENTRY, 16 + 608 + cost, lines)

    def test_a_pointer_goes_to_what_the_path_holds(self):
        # A formatter that `keep` itself hands on.
        lines = (*BODIES["keep"], f".word 0x{AT['other']:08x}")
        self.assertEqual(self.verdict(keep=lines, other=("sub sp, sp, #200",))[1][0], ENTRY + 16 + 608 + 200)
        lines = (*BODIES["keep"], f".word 0x{OTHER_TABLE:08x}")
        self.assertEqual(self.verdict(keep=lines, other=("sub sp, sp, #200",))[1][0], ENTRY + 16 + 608 + 200)
        self.assertEqual(self.verdict(keep=lines, drop=("sub sp, sp, #200",))[1][0], ENTRY + 16 + 608 + 200)
        # So does a plain table of functions.
        errors, figures = self.verdict(keep=(*BODIES["keep"], f".word 0x{PLAIN:08x}"), other=("sub sp, sp, #200",))
        self.assertEqual((errors, figures[0]), ([], ENTRY + 16 + 608 + 200))
        # What only a called function holds counts too.
        lines = ("sub sp, sp, #32", f".word 0x{AT['other']:08x}")
        self.assertEqual(self.verdict(open=lines, other=("sub sp, sp, #200",))[1][0], ENTRY + 16 + 608 + 200)
        # Without a call through a pointer nobody runs it.
        lines = ("sub sp, sp, #608", f"bl {to('open')}", f".word 0x{AT['other']:08x}")
        self.assertEqual(self.verdict(keep=lines, other=("sub sp, sp, #200",))[1][0], ENTRY + HOOK)
        # The payload's methods are the hub's to call.
        self.assertEqual(self.verdict(get=("sub sp, sp, #700", f".word 0x{ANY:08x}"))[1][1], ENTRY + 700)
        self.assertEqual(self.verdict(type_id=("sub sp, sp, #100",))[1][0], ENTRY + 16 + 608 + 100)

    def test_only_the_screens_thread_runs_what_follows_the_question(self):
        keep, asked, light, pops = f"bl {to('keep')}", f"bl {to('is_screen')}", f"bl {to('light')}", "pop {r4, pc}"
        yes, start = 16 + 608 + 32, "push {r4, r5, fp, lr}"
        end = f"{AT['hook'] + 4 * 6:x} <end>"
        for lines, cost in (
            ((keep, asked, "cmp r0, #0", "popeq {r4, pc}", light, pops), yes),
            ((keep, asked, "mov r4, r5", "cmp r0, #0", "bxeq lr", light, pops), yes),
            ((keep, asked, "cmp r0, #0", "blne " + light[3:], "mov r4, r5", pops), yes),
            ((keep, asked, "cmp r0, #0", f"beq {end}", light, pops, pops), yes),
            ((asked, "cmp r0, #0", "mov r4, r5", f"bne {end}", keep, pops, light, pops), yes),
            # Not behind the question, or behind its yes.
            ((keep, light, asked, "cmp r0, #0", "popeq {r4, pc}", pops), 1016), ((keep, asked, "cmp r0, #0", "popne {r4, pc}", light, pops), 1016),
            ((keep, asked, "cmp r0, #0", "bleq " + light[3:], pops), 1016), ((keep, asked, "cmp r0, #0", f"bne {end}", light, pops, pops), 1016),
            # What is asked is another question, or changed since.
            ((asked, keep, "cmp r0, #0", "popeq {r4, pc}", light, pops), 1016), ((keep, asked, "mov r0, r4", "cmp r0, #0", "popeq {r4, pc}", light, pops), 1016),
            ((keep, asked, "cmp r4, #0", "popeq {r4, pc}", light, pops), 1016), ((keep, asked, "cmp r0, #0", "cmp r4, #0", "popeq {r4, pc}", light, pops), 1016),
            ((keep, "cmp r4, #0", "blne " + light[3:], asked, pops), 1016), ((keep, f"b {AT['hook'] + 4 * 4:x} <on>", pops, light, pops), 1016),
            ((keep, asked, "cmp r0, #1", "popeq {r4, pc}", light, pops), 1016), ((keep, asked, "cmp r0, #0", "popls {r4, pc}", light, pops), 1016),
            ((asked, "cmp r0, #0", keep, "popeq {r4, pc}", light, pops), 1016), ((keep, asked, "popeq {r4, pc}", light, pops), 1016),
            ((keep, asked, "cmp r0, #0", "popeq {r4, pc}", "b " + light[3:]), yes), ((keep, "b " + light[3:]), 1016),
            ((keep, asked, "cmp r0, #0", "popeq {r4, pc}", "blls " + light[3:], pops), yes), ((keep, "blls " + light[3:], pops), 1016),
            # A jump through a table is not followed, so nothing is left out.
            ((keep, asked, "cmp r0, #0", "ldrls pc, [pc, r4, lsl #2]", "popeq {r4, pc}", light, pops), 16 + 608 + 2000),
        ):
            self.assertEqual(self.hook(start, *lines), cost, lines)

    def test_the_other_hooks_run_on_the_screens_thread_alone(self):
        self.assertEqual(self.verdict(default=("sub sp, sp, #3000",))[1], (ENTRY + HOOK, ENTRY + STD, ENTRY + 16 + 608 + 3000))
        # Before the question, a pointer is theirs as well.
        ask = BODIES["hook"].index(f"bl {to('is_screen')}")
        early = (*BODIES["hook"][:ask], "ldr r2, [r5, #4]", "ldr r2, [r2, #20]", "blx r2", *BODIES["hook"][ask:])
        self.assertEqual(self.hook(*early), 16 + 608 + 2000)

    def test_a_second_panic_and_the_end_of_the_app_count_nothing(self):
        for name in stack_rules.LAST:
            if name not in (stack_rules.PANIC_HUB, "_Unwind_Resume"):
                figures = self.verdict(names={"other": name}, open=("sub sp, sp, #32", f"bl {to('other')}"), other=("sub sp, sp, #900",))[1]
                self.assertEqual(figures[0], ENTRY + HOOK, name)
                lines = (*BODIES["keep"], f".word 0x{AT['other']:08x}")
                self.assertEqual(self.verdict(names={"other": name}, keep=lines, other=("sub sp, sp, #900",))[1][0], ENTRY + HOOK, name)
        # A longer way into the first panic does count, but for one that calls no hook.
        for name, longer in (("core::panicking::assert_failed", 72), ("alloc::alloc::handle_alloc_error", 0)):
            figures = self.verdict(
                names={"other": name}, main=("sub sp, sp, #16", f"bl {to('other')}", f"bl {to('resume')}"), other=("sub sp, sp, #72", f"bl {to('fmt')}"),
                standing=("sub sp, sp, #16", f"bl {to('other')}", f"bl {to('fmt')}"),
            )[1]
            self.assertEqual(figures[0], ENTRY + HOOK + longer, name)
        # Only for the thread whose code takes it.
        figures = self.verdict(names={"other": "core::panicking::x"}, main=("sub sp, sp, #16", f"bl {to('other')}"), other=("sub sp, sp, #72", f"bl {to('fmt')}"))[1]
        self.assertEqual(figures, (ENTRY + HOOK, ENTRY + STD, ENTRY + SCREEN + 72))

    def test_no_way_to_a_panic_leads_through_the_unwinder(self):
        errors, _ = self.verdict(eh=(*BODIES["eh"], f"bl {to('fmt')}"))
        self.assertEqual((errors, self.message), ([], ENTRY + MESSAGE))
        # Direct calls from the unwinder count after the panic.
        names = {"other": "unwind_phase2", "debug": "abort", "display": "_exit", "again": "__appExit", "files": "aptExit", "cleanup": "app::plat::power::on_apt"}
        chain = {
            "other": ("sub sp, sp, #16", f"bl {to('debug')}"), "debug": ("sub sp, sp, #8", f"bl {to('display')}"),
            "display": ("sub sp, sp, #8", f"bl {to('again')}"), "again": ("sub sp, sp, #8", f"bl {to('files')}"),
            "files": ("sub sp, sp, #88", f"bl {to('cleanup')}"), "cleanup": ("sub sp, sp, #900", f"bl {to('fmt')}"),
            "raise": ("sub sp, sp, #504", f"bl {to('other')}", "blx r3"),
        }
        abort_path = 16 + 8 + 8 + 8 + 88 + 900
        tables, plain = {OTHER_TABLE: ("type_id",), DEBUG: ("type_id",)}, ("type_id",)
        for resume_frame, expected_std in ((52, ENTRY + 40 + 504 + abort_path), (800, 800 + abort_path)):
            errors, figures = self.verdict(
                names, tables=tables, plain=plain, resume=(f"sub sp, sp, #{resume_frame}", f"bl {to('other')}", "blx r3"), **chain,
            )
            self.assertEqual((errors, self.message, figures), ([], ENTRY + MESSAGE, (ENTRY + HOOK, expected_std, ENTRY + SCREEN)), resume_frame)

    def test_a_name_that_is_gone_or_a_hook_that_is_new_is_told(self):
        for key in ("hub", "hook", "keep", "is_screen", "ctru", "default", "eh", "pr0", "pr1", "pr2", "escaped"):
            errors, figures = self.verdict(names={key: f"x::{key}"})
            self.assertIn(f"after a panic, a name matches nothing: {NAMES[key]}", errors)
            self.assertIn(f"after a panic, a name matches two functions: {NAMES[key]}", self.verdict(names={"other": NAMES[key]})[0])
            self.assertIsNone(figures)
        name = f"<app::x::{{closure#0}}{stack_rules.HOOK_SHIM}"
        self.assertEqual(self.verdict(names={"other": name})[0], [f"a panic hook that the check does not follow: {name}"])

    def test_a_function_that_a_library_keeps_counts_wherever_the_library_calls_it(self):
        names = {"files": "aptExit", "display": "aptHook", "cleanup": "app::plat::power::on_apt", "light": "exit"}
        exits = ("ldr r3, [pc, #4]", "ldr r3, [r3]", "blx r3", f".word 0x{STATIC:08x}")
        base = {
            "main": (*BODIES["main"], "ldr r1, [pc, #0]", f"bl {to('display')}", f".word 0x{AT['cleanup']:08x}"),
            "files": exits, "cleanup": ("sub sp, sp, #200",), "light": ("sub sp, sp, #8", f"bl {to('files')}"),
            "display": ("ldr r3, [pc, #4]", "str r1, [r3]", "bx lr", f".word 0x{STATIC:08x}"),
        }
        symbols = [(STATIC, 4, elf_read.STT_OBJECT, "aptFirstHook")]
        calls = f"bl {to('files')}"
        own, hook, std, screen = 2048 + 16, ENTRY + 16 + 608 + 32, ENTRY + STD, ENTRY + SCREEN
        for changed, figures in (
            ({}, (own, hook, std, screen)),
            ({"standing": (*BODIES["standing"], calls)}, (own + 200, hook, std, screen)),
            ({"open": (*BODIES["open"], calls)}, (own, hook + 200, std, screen)),
            ({"eh": (*BODIES["eh"], calls)}, (own, hook, std + 200, screen)),
            ({"ctru": (*BODIES["ctru"], calls)}, (own, hook, std, screen + 200)),
        ):
            errors, found = self.verdict(names=names, symbols=symbols, **(base | changed))
            self.assertEqual((errors, (self.threads["Standing"], *found)), ([], figures), changed)
        # Where cold code calls it and it can panic, it is part of the way there.
        cold = {
            "standing": ("sub sp, sp, #16", f"bl {to('cleanup')}"), "cleanup": (calls,), "debug": ("sub sp, sp, #200", f"bl {to('fmt')}"),
            "main": (*BODIES["main"], "ldr r1, [pc, #0]", f"bl {to('display')}", f".word 0x{AT['debug']:08x}"),
        }
        errors, found = self.verdict(names=names | {"cleanup": NAMES["cleanup"], "debug": names["cleanup"]}, symbols=symbols, **(base | cold))
        self.assertEqual((errors, found), ([], (hook + 200, std + 200, screen)))
        errors, _ = self.verdict(names=names, symbols=symbols, **(base | {"standing": (*BODIES["standing"], f"bl {to('display')}")}))
        self.assertEqual(errors, [f"what aptExit calls through a pointer is not known: {STANDING} keeps one that is not followed"])

    def test_what_a_thread_drops_as_it_ends_counts_where_it_is_deeper_than_the_work(self):
        names = {"cleanup": libraries.ENDS_THREAD, "display": libraries.MAKES_KEY, "open": libraries.RUNS_LIST, "files": libraries.LISTS}
        lists = ("ldr r1, [pc, #8]", f"bl {to('display')}", "ldr r1, [pc, #4]", f"b {to('files')}", f".word 0x{AT['open']:08x}", f".word 0x{AT['other']:08x}")
        base = {"main": (*BODIES["main"], *lists), "cleanup": ("sub sp, sp, #8", "blx r3"), "open": ("sub sp, sp, #32", "blx r3"), "files": ("bx lr",)}
        for size in (2000, 0):
            errors, _ = self.verdict(names=names, **base, other=(f"sub sp, sp, #{size}",))
            self.assertEqual((errors, self.threads["Standing"]), ([], 2048 + 16 + 8 + 32 + size))
        # What it calls by itself counts beside them.
        own = ("sub sp, sp, #32", "blx r3", "ldr r2, [pc, #0]", "blx r2", f".word 0x{AT['ctru']:08x}")
        errors, _ = self.verdict(names=names, **(base | {"open": own}), other=("sub sp, sp, #8",))
        self.assertEqual((errors, self.threads["Standing"]), ([], 2048 + 16 + 8 + 32 + 2000))

    def test_a_librarys_own_thread_is_held_to_the_stack_that_the_library_gives_it(self):
        names = {"files": "aptInit", "display": "threadCreate", "cleanup": "aptEventHandler", "open": stack_rules.THREAD_BASE[0]}
        starts = ("ldr r0, [pc, #4]", "mov r2, #4096", f"bl {to('display')}", f".word 0x{AT['cleanup']:08x}")
        base = {"files": starts, "open": ("sub sp, sp, #8",)}
        for size, wrong in ((3064, []), (3072, ["stack budget exceeded: aptEventHandler needs 3080 B of 4096 B, and a library fixes that stack"])):
            errors, _ = self.verdict(names=names, **(base | {"cleanup": (f"sub sp, sp, #{size}",)}))
            self.assertEqual((errors, self.threads["aptEventHandler"]), (wrong, size + 8))
        errors, _ = self.verdict(names=names, **(base | {"cleanup": (f"bl {to('fmt')}",)}))
        self.assertEqual(errors, ["aptEventHandler can panic, and a library fixes its stack"])

    def test_the_first_thread_runs_the_exit_code_too(self):
        for name in ("exit", "aptExitProcess"):
            errors, _ = self.verdict(names={"light": name}, light=("sub sp, sp, #65536", "sub sp, sp, #65536", "sub sp, sp, #65536"))
            self.assertIn(f"stack budget exceeded: Main ({name}) needs 198656 B (75.8% of 262144 B, limit 196608 B)", "\n".join(errors))

    def test_all_that_a_threads_own_figure_leaves_out_is_held(self):
        standing = (*BODIES["standing"], f"bl {to('cleanup')}")
        for size, wrong in ((FREE, 0), (FREE + 8, 1)):
            errors, figures = self.verdict(standing=standing, cleanup=(f"sub sp, sp, #{size}",))
            self.assertEqual((len(errors), figures[1]), (wrong, size))
        # Where the thread calls it, and only there.
        self.assertEqual(self.verdict(cleanup=("sub sp, sp, #4000",))[1][1], ENTRY + STD)

    def test_a_thread_that_calls_no_cold_code_has_figures_too(self):
        errors, figures = self.verdict(standing=("sub sp, sp, #16",))
        self.assertEqual((errors, figures, self.message), ([], (88 + HOOK, 88 + STD, ENTRY + SCREEN), 88 + MESSAGE))

    def test_a_message_over_what_a_thread_keeps_free_fails(self):
        standing, room = (*BODIES["standing"], f".word 0x{AT['debug']:08x}"), FREE - ENTRY - MESSAGE
        self.assertEqual(self.verdict(standing=standing, debug=(f"sub sp, sp, #{room}",))[0], [])
        self.assertIn(f"then 736 B for the rest of std; at most {FREE} B of the {FREE} B that Standing keeps free, 0 B left;", self.line)
        errors, _ = self.verdict(standing=standing, debug=(f"sub sp, sp, #{room + 8}",))
        self.assertEqual(len(errors), 1)
        self.assertTrue(errors[0].startswith(f"the message of a panic needs {FREE + 8} B, more than the {FREE} B that Standing keeps free: core::panicking::panic_fmt=32B > "), errors[0])
        self.assertTrue(errors[0].endswith(f"> core::fmt::write=56B > <server::x::Fault as core::fmt::Debug>::fmt={room + 8}B"), errors[0])
        self.assertEqual(self.verdict(standing=standing, debug=(f"sub sp, sp, #{room + 8}",), stack=0x4000)[0], [])

    def test_every_thread_of_a_name_counts(self):
        for key in ("standing", "again"):
            self.verdict(**{key: (*BODIES["standing"], f".word 0x{AT['debug']:08x}")}, debug=("sub sp, sp, #200",))
            self.assertEqual(self.message, ENTRY + MESSAGE + 200, key)
            figures = self.verdict(**{key: (*BODIES["standing"], f"bl {to('cleanup')}")}, cleanup=("sub sp, sp, #2000",))[1]
            self.assertEqual(figures[1], 2000, key)

    def test_the_deepest_of_a_payloads_methods_formats_the_message(self):
        for key, other in (("get", "take"), ("take", "get")):
            self.verdict(**{key: ("sub sp, sp, #80", f"bl {to('write')}"), other: ("sub sp, sp, #8", f"bl {to('write')}")})
            self.assertEqual(self.message, ENTRY + MESSAGE + 80, key)

    def test_a_message_is_formatted_with_what_the_thread_holds(self):
        deep = {"debug": ("sub sp, sp, #200",)}
        for held, cost in ((AT["debug"], 200), (AT["light"], 0), (OTHER_TABLE, 0)):
            word = f".word 0x{held:08x}"
            self.verdict(standing=(*BODIES["standing"], word), **deep)
            self.assertEqual((self.message, self.on_screen), (ENTRY + MESSAGE + cost, ENTRY + MESSAGE))
            self.verdict(main=(*BODIES["main"], word), **deep)
            self.assertEqual((self.message, self.on_screen), (ENTRY + MESSAGE, ENTRY + MESSAGE + cost))
        # A function called holds it for the thread, a formatter for the message.
        self.verdict(standing=(*BODIES["standing"], f"bl {to('other')}"), other=("bx lr", f".word 0x{AT['debug']:08x}"), **deep)
        self.assertEqual(self.message, ENTRY + MESSAGE + 200)
        self.verdict(standing=(*BODIES["standing"], f".word 0x{AT['debug']:08x}"), debug=("sub sp, sp, #200", f".word 0x{AT['display']:08x}"), display=("sub sp, sp, #300",))
        self.assertEqual(self.message, ENTRY + MESSAGE + 300)

    def test_an_object_that_code_can_keep_may_be_printed_by_any_thread(self):
        lender, formatter = "core::result::unwrap_failed::<server::x::Fault>", "<server::x::Other as core::fmt::Debug>::fmt"
        for name, is_run, held, costs in (
            ("server::x::make", False, DEBUG, (200, 200)), ("server::x::make", False, PLAIN, (200, 200)), ("server::x::make", False, AT["debug"], (0, 0)),
            # Lent to a panic, only the thread that panics can print it.
            (lender, False, DEBUG, (0, 0)), (lender, True, DEBUG, (200, 0)), ("core::panicking::assert_failed::<u8, u8>", False, DEBUG, (0, 0)),
            (formatter, False, DEBUG, (0, 0)),
        ):
            standing = ("sub sp, sp, #16", f"bl {to('other')}") if is_run else BODIES["standing"]
            other, debug = (f"bl {to('fmt')}", f".word 0x{held:08x}"), ("sub sp, sp, #200",)
            self.verdict({"other": name}, plain=(7, DEBUG), standing=standing, other=other, debug=debug)
            self.assertEqual((self.message, self.on_screen), tuple(ENTRY + MESSAGE + cost for cost in costs), (name, is_run, held))

    def test_a_number_that_equals_a_formatters_address_is_none(self):
        standing, place = (*BODIES["standing"], f".word 0x{AT['debug']:08x}"), AT["standing"] + 4 * len(BODIES["standing"])
        for numbers, cost in ((), 200), ([place], 0):
            self.verdict(standing=standing, debug=("sub sp, sp, #200",), numbers=numbers)
            self.assertEqual(self.message, ENTRY + MESSAGE + cost)

    def test_a_pointer_goes_anywhere_in_an_object_that_the_path_holds(self):
        light = ("sub sp, sp, #1000", f".word 0x{PLAIN:08x}", "ldr r3, [r0, #8]", "blx r3")
        for plain, is_deep in (((7, 0, "other"), True), (("type_id", 7, 7, "other"), True), ((0, 4, 4, 7, "other"), True), ((7, OTHER_TABLE), True), ((7, 0), False)):
            _, (*_, screen) = self.verdict(light=light, plain=plain, other=("sub sp, sp, #40000",))
            self.assertEqual(screen >= 40000, is_deep, plain)

    def test_what_only_the_file_calls_and_std_read_is_kept_from_the_rest(self):
        base = {"light": ("sub sp, sp, #1000", f".word 0x{STATIC:08x}", "ldr r3, [r0, #8]", "blx r3"), "other": ("sub sp, sp, #40000",)}
        for name, is_deep in (("kept", True), ("devoptab_list", False), ("soc_devoptab", False)):
            symbols = [(STATIC, 32, elf_read.STT_OBJECT, name), *([(PLAIN, 4, elf_read.STT_OBJECT, "devoptab_list")] if name == "soc_devoptab" else [])]
            _, (*_, screen) = self.verdict(tables={STATIC: ("other",)}, symbols=symbols, **base)
            self.assertEqual(screen >= 40000, is_deep, name)
        for table, is_deep in ((OTHER_TABLE, True), (HOOK_TABLES[1], False)):
            sets = ("ldr r3, [pc, #8]", "ldr r1, [pc, #8]", "str r1, [r3]", "bx lr", f".word 0x{STATIC:08x}", f".word 0x{table:08x}")
            _, (_, std, _) = self.verdict(eh=base["light"], other=base["other"], cleanup=sets, shim1=base["other"])
            self.assertEqual(std >= 40000, is_deep, table)

    def test_cold_code_on_the_way_to_a_panic_holds_formatters_too(self):
        names = {"other": "core::panicking::assert_failed::<x>", "cleanup": "core::panicking::assert_failed_inner"}
        word, room = f".word 0x{AT['debug']:08x}", FREE - ENTRY - MESSAGE
        # Held by what the thread calls, or by what that calls.
        for bodies in (
            {"other": (f"bl {to('cleanup')}", word), "cleanup": (f"bl {to('fmt')}",)}, {"other": (f"bl {to('cleanup')}",), "cleanup": (f"bl {to('fmt')}", word)},
        ):
            for size, wrong in ((room, 0), (room + 8, 1)):
                errors, _ = self.verdict(names, standing=("sub sp, sp, #16", f"bl {to('other')}"), debug=(f"sub sp, sp, #{size}",), **bodies)
                self.assertEqual((len(errors), self.message, self.on_screen), (wrong, ENTRY + MESSAGE + size, ENTRY + MESSAGE), bodies)

    def test_an_error_made_elsewhere_can_be_in_any_message(self):
        deep = {"debug": ("sub sp, sp, #200",), "display": ("sub sp, sp, #40",)}
        for methods, cost in ((("debug", "display", "other"), 200), (("other", "display", "debug"), 200), (("other", "display"), 40), (("debug",), 0), (("debug", ANY, "other"), 0), (("other", "light"), 0)):
            self.verdict(tables={0x500100: methods}, **deep)
            self.assertEqual((self.message, self.on_screen), (ENTRY + MESSAGE + cost,) * 2, methods)
        # Code of another thread can hold it, but not as a number.
        place = AT["cleanup"] + 4
        for numbers, cost in ((), 200), ([place], 0):
            self.verdict(plain=("debug",), cleanup=("bx lr", f".word 0x{PLAIN:08x}"), numbers=numbers, **deep)
            self.assertEqual(self.message, ENTRY + MESSAGE + cost)
        # What starts the next object is no method.
        self.verdict(tables={PLAIN - 16: ("debug",)}, **deep)
        self.assertEqual(self.message, ENTRY + MESSAGE)

    def formatted(self, *lines):
        """What the message needs beyond its writer, when `lines` are the code of a formatter that the thread holds."""
        self.verdict(standing=(*BODIES["standing"], f".word 0x{AT['debug']:08x}"), debug=lines)
        return self.message - ENTRY - MESSAGE

    def test_a_formatter_reaches_the_platform_unless_its_pointer_is_the_writers(self):
        for lines, cost in (
            (("ldrd r0, [r1]", "ldr r3, [r1, #12]", "blx r3"), 0), (("ldm r1, {r0, r3}", "ldr r3, [r3, #16]", "bx r3"), 0),
            (("mov r4, r1", "ldr r3, [r4, #4]", "ldr r3, [r3, #12]", "blx r3"), 0), (("ldr r3, [r0, #4]", "ldr r3, [r3, #12]", "blx r3"), 16384),
            (("ldr r3, [r1, #8]", "ldr r3, [r3, #12]", "blx r3"), 16384), (("ldr r3, [r1, #4]", "blx r3"), 16384), (("blx r3",), 16384),
            (("ldr r3, [r1, #4]", "ldrne r3, [r0, #4]", "ldr r3, [r3, #12]", "blx r3"), 16384),
        ):
            self.assertEqual(self.formatted(*lines), cost, lines)

    def test_a_switch_leaves_the_writer_where_no_code_before_it_moves_it(self):
        at = AT["debug"]

        def switched(*before, case=("ldr r3, [r1, #4]",), after=("ldr r3, [r3, #12]", "bx r3")):
            """A switch behind `before`, with two cases that join before `after`."""
            first = at + 4 * (len(before) + 4)
            second = first + 4 * (len(case) + 1)
            return self.formatted(
                *before, "add r3, pc, #0", "ldr pc, [r3, r2, lsl #2]", f".word 0x{first:08x}", f".word 0x{second:08x}",
                *case, f"b {second + 4:x} <on>", "ldr r3, [r1, #4]", *after,
            )

        self.assertEqual(switched("ldrb r2, [r0]"), 0)
        self.assertEqual(switched("ldrb r2, [r0]", "mov r1, r0"), 16384)
        self.assertEqual(switched("ldrb r2, [r0]", f"bl {to('light')}"), 16384)
        self.assertEqual(switched("ldrb r2, [r0]", case=("mov r1, r0", "ldr r3, [r1, #4]")), 16384)
        # The code before the switch runs again, or another switch follows.
        self.assertEqual(switched("ldrb r2, [r0]", after=("ldr r3, [r3, #12]", "blx r3", f"b {at:x} <f>")), 16384)
        self.assertEqual(switched("ldrb r2, [r0]", after=("ldr r3, [r3, #12]", "ldrls pc, [pc, r2, lsl #2]", "bx r3")), 16384)

    def test_a_writer_that_the_rules_name_writes_on(self):
        lines = ("push {r4, lr}", "ldr r3, [r0]", "ldr r3, [r3, #4]", "ldr r3, [r3, #12]", "blx r3", "pop {r4, pc}")
        for key, cost in (("escaped", 16), ("other", 16 + 16384)):
            names = {"other": "<server::x::Escaped as core::fmt::Write>::write_str"}
            self.verdict(
                names, standing=(*BODIES["standing"], f".word 0x{AT['debug']:08x}"), debug=("sub sp, sp, #8", f"bl {to(key)}"), **{key: lines},
            )
            self.assertEqual(self.message - ENTRY - MESSAGE, cost, key)

    def test_the_figures_need_no_option(self):
        out = io.StringIO()
        with (
            mock.patch("elf_read.read_nm", return_value=({}, {})),
            mock.patch("elf_read.read_objdump", return_value=""),
            mock.patch("elf_read.Elf32", return_value=image()) as elf,
            mock.patch("check_stacks.analyze", return_value=([], ["a thread", "the deepest drop", "what a panic needs"])) as analyze,
            contextlib.redirect_stdout(out),
            contextlib.redirect_stderr(io.StringIO()),
        ):
            check_stacks.main(["--elf", __file__])
        self.assertIs(analyze.call_args.kwargs["elf"], elf.return_value)
        self.assertEqual(out.getvalue().splitlines()[:2], ["the deepest drop", "what a panic needs"])
        self.assertNotIn("a thread", out.getvalue().splitlines())


if __name__ == "__main__":
    unittest.main()
