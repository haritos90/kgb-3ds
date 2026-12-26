"""Tests that the stack check follows the pointers that C code calls.

Run: python3 -I -m unittest discover -s tools -p "test_*.py"
"""
import os
import re
import sys
import unittest
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import elf_read
import libraries
import objects
from test_call_sites import function

CODE, DATA, STEP = 0x200000, 0x500000, 0x100
# A word that C code loads from a static, and calls.
CALLS_STATIC = ("ldr r3, =kept", "ldr r3, [r3]", "blx r3")
# A library that keeps a list of hooks, and `f` that calls them.
HOOKS = {
    "f": ("ldr r3, =first", "ldr r3, [r3]", "ldr r3, [r3, #4]", "blx r3"),
    "hook": ("subs ip, r1, #0", "bxeq lr", "ldr r3, =first", "ldm r3, {r1, r2}", "stm r0, {r1, r2}", "str r0, [r3]", "str ip, [r3, #4]", "bx lr"),
}
# A static by its address, and a function.
STATIC_AND_ON = ("ldr r0, =kept", "ldr r1, =on")
CALLS_DEVICE = ("ldr r3, =devoptab_list", "ldr r3, [r3, r0, lsl #2]", "ldr r3, [r3, #8]", "blx r3")


def program(code, data=None, names=None, raw=None):
    """The functions of `code` and the statics of `data`, each at an address; `ldr r0, =x` and `bl x` name one."""
    data = data or {}
    at = {key: start + STEP * i for start, keys in ((CODE, code), (DATA, data)) for i, key in enumerate(keys)}
    listing, pointers = "", {}
    for key, lines in code.items():
        found, pool = [], []
        for i, line in enumerate(lines):
            if wanted := re.fullmatch(r"(ldr\w* \w+), =(\w+)", line):
                pool.append(at[wanted.group(2)])
                line = f"{wanted.group(1)}, [pc, #{4 * (len(lines) + len(pool) - 1 - i) - 8}]"
            found.append(re.sub(r"^(bl?) (\w+)$", lambda called: f"{called.group(1)} {at[called.group(2)]:x} <x>", line))
        pointers |= {at[key] + 4 * (len(lines) + i): word for i, word in enumerate(pool)}
        listing += function(*found, *(f".word 0x{word:08x}" for word in pool), start=at[key], name=raw or key)
    pointers |= {at[key] + 4 * i: at[word] for key, words in data.items() for i, word in enumerate(words) if word}
    elf = mock.Mock(
        pointers=pointers, starts={at[key] for key in data}, sections={".data": elf_read.Section(".data", 1, DATA, 0, STEP * len(data))},
        symbols=[(at[key], STEP, elf_read.STT_OBJECT, key) for key in data],
    )
    funcs = elf_read.parse_disasm(listing)
    for fn in funcs.values():
        fn.numbers = set()
    names = {at[key]: (names or {}).get(key, key) for key in code}
    return libraries.Libraries(funcs, names, elf, objects.Objects(elf, funcs)), at


class Follows(unittest.TestCase):
    def follow(self, code, data=None, of="f", names=None, more=False):
        """What the function `of` calls through its pointers, by name."""
        found, at = program(code, data, names)
        self.assertEqual(found.errors, [])
        return {key for key in code if at[key] in (found.more if more else found.calls)[at[of]]}

    def refuse(self, code, data=None, names=None):
        """Why the one call that is not followed is not."""
        found, _ = program(code, data, names)
        self.assertEqual(len(found.errors), 1, found.errors)
        return found.errors[0]

    def test_a_function_goes_where_the_library_that_was_handed_it_calls(self):
        end = ("bx lr",)
        base, data = HOOKS | {"on": end, "other": end}, {"first": (), "node": ()}
        self.assertEqual(self.follow(base | {"app": ("ldr r1, =on", "bl hook")}, data), {"on"})
        self.assertEqual(self.follow(base | {"app": ("ldr r1, =on", "b hook"), "too": ("ldr r1, =other", "bl hook")}, data), {"on", "other"})
        self.assertEqual(self.follow(base | {"app": ("cmp r0, #0", "ldrne r1, =on", "ldreq r1, =other", "bl hook")}, data), {"on", "other"})
        # Through one that hands it on.
        self.assertEqual(self.follow(base | {"app": ("ldr r0, =on", "bl on_to"), "on_to": ("mov r1, r0", "ldr r0, =node", "bl hook")}, data), {"on"})
        # One that is taken back adds nothing.
        self.assertEqual(self.follow(base | {"app": ("ldr r1, =on", "bl hook"), "too": ("mov r1, #0", "bl hook")}, data), {"on"})

    def test_a_function_that_is_not_seen_is_refused(self):
        base, data = HOOKS | {"on": ("bx lr",), "too": ("ldr r1, =on", "bl hook")}, {"first": ()}
        for lines in (("mov r1, #4", "bl hook"), ("cmp r0, #0", "mov r1, r5", "ldrne r1, =on", "bl hook"), ("ldr r1, [sp]", "bl hook")):
            self.assertEqual(self.refuse(base | {"app": lines}, data), "what f calls through a pointer is not known: app keeps one that is not followed", lines)
        # That another argument is 0 says nothing of the function.
        keeps = {"f": CALLS_STATIC, "keeps": ("ldr r3, =kept", "str r1, [r3]", "str r2, [r3, #4]"), "on": ("bx lr",)}
        self.assertIn("app keeps one", self.refuse(keeps | {"app": ("ldr r1, [sp]", "mov r2, #0", "bl keeps")}, {"kept": ("on",)}))
        for lines in (("ldr r1, =on", "ldr r2, [sp]"), ("ldr r1, =on", "mov r2, #0"), ("mov r1, #0", "mov r2, #0"), ("mov r1, #0",)):
            self.assertEqual(self.follow(keeps | {"app": (*lines, "bl keeps")}, {"kept": ("on",)}), {"on"}, lines)
        # One that is handed in memory is not looked for.
        code = {"f": CALLS_STATIC, "keeps": ("ldr r1, [r1]", "ldr r0, =kept", "str r1, [r0]"), "app": ("ldr r1, =table", "bl keeps")}
        self.assertIn("app keeps one that is not followed", self.refuse(code, {"kept": ("f",), "table": ("f",)}))
        # Someone who holds the library's function can hand it anything.
        for name in ("hook", "too"):
            told = self.refuse(base | {"too": ("bl hook",), "app": (f"ldr r3, ={name}",)}, data)
            self.assertIn(f"{name} keeps one that is not followed", told)
        self.assertIn("nothing puts a function into first", self.refuse(HOOKS, data))
        # One that hands on two of its arguments.
        twice = {"on_to": ("mov r4, r2", "mov r1, r0", "bl hook", "mov r1, r4", "mov r0, r4", "bl hook"), "app": ("ldr r0, =on", "ldr r2, =other", "bl on_to")}
        self.assertEqual(self.follow(HOOKS | {"on": ("bx lr",), "other": ("bx lr",)} | twice, data), {"on", "other"})
        # What stays of before a condition is not 0.
        self.assertIn("app keeps one", self.refuse(base | {"app": ("ldr r1, [sp]", "cmp r0, #0", "moveq r1, #0", "bl hook")}, data))

    def test_a_function_that_is_handed_on_is_followed_by_register(self):
        base = {"f": ("blx r1",), "g": ("ldr r1, =on", "bl f"), "on": ("bx lr",)}
        names = {"f": "_fwalk_sglue"}
        self.assertEqual(self.follow(base, names=names), {"on"})
        self.assertEqual(self.follow(base | {"h": ("mov r1, #0", "b f")}, names=names), {"on"})
        self.assertEqual(self.follow(base | {"g": ("ldr r1, =kept", "ldr r1, [r1]", "bl f")}, {"kept": ("on",)}, names=names), {"on"})
        self.assertEqual(self.follow(base | {"g": ("ldr r1, =next", "ldr r1, [r1, #-4]", "bl f")}, {"kept": (*[None] * 63, "on"), "next": ()}, names=names), {"on"})
        for lines in (("mov r1, r5", "bl f"), ("mov r1, #4", "bl f"), ("ldr r1, =kept", "bl f")):
            self.assertIn("g gives _fwalk_sglue one that is not followed", self.refuse(base | {"g": lines}, {"kept": ("on",)}, names=names), lines)
        self.assertIn("more than one function is named _fwalk_sglue", self.refuse(base | {"h": ("bx lr",)}, names=names | {"h": "_fwalk_sglue"}))
        self.assertIn("_fwalk_sglue is called through a pointer too", self.refuse(base | {"g": ("ldr r3, =f",)}, names=names))
        found, at = program(base, names=names)
        found.funcs[at["on"]].direct_calls.add(at["f"])
        # The walk did not come by this call.
        self.assertRaisesRegex(libraries.Unknown, "on gives _fwalk_sglue one", found.handed, "_fwalk_sglue", 1)

    def test_each_caller_of_a_pointer_is_known_with_all_that_fill_it(self):
        end = ("bx lr",)
        for name, *fillers in (
            ("__gnu_Unwind_Backtrace", ("_Unwind_Backtrace", 0)), ("unwind_phase2_forced", ("_Unwind_ForcedUnwind", 1)), ("_raise_r", ("signal", 1), ("_signal_r", 2)),
            ("do_insert", ("rbtree_init", 1)), ("rbtree_find", ("rbtree_init", 1)), ("rbtree_remove", ("rbtree_remove", 2)),
        ):
            for filler, reg in fillers:
                for given, said in ((reg, {"on"}), ((reg + 1) % 3, None)):
                    code = {"f": ("ldr r3, [r0]", "blx r3"), "fills": end, "on": end, "app": (f"ldr r{given}, =on", "bl fills" if filler != name else "bl f")}
                    names = {"f": name} | ({"fills": filler} if filler != name else {})
                    if said:
                        self.assertEqual(self.follow(code, names=names), said, filler)
                    else:
                        self.assertIn(f"app gives {filler} one that is not followed", self.refuse(code, names=names))
        # A callback for each event, whoever puts it there.
        events = {"f": ("ldr r3, =gspEventCb", "ldr r3, [r3, r4, lsl #2]", "uxtb r5, r5", "strne r5, [r2, r4, lsl #2]", "blx r3"), "on": end}
        for code in ({"app": ("ldr r2, =gspEventCb", "ldr r1, =on", "str r1, [r2, r0, lsl #2]")}, {"app": ("ldr r1, =on", "b sets"), "sets": ("ldr ip, =gspEventCb", "str r1, [ip, r0, lsl #2]")}):
            self.assertEqual(self.follow(events | code, {"gspEventCb": ()}), {"on"})
        self.assertIn("app keeps one", self.refuse(events | {"app": ("ldr r2, =gspEventCb", "ldr r1, [sp]", "str r1, [r2, r0, lsl #2]")}, {"gspEventCb": ("on",)}))

    def test_a_static_leads_to_what_is_put_there(self):
        end = ("bx lr",)
        base = {"f": CALLS_STATIC, "on": end, "other": end}
        self.assertEqual(self.follow(base, {"kept": ("on",)}), {"on"})
        self.assertEqual(self.follow(base | {"app": ("ldr r0, =kept", "ldr r1, =other", "str r1, [r0]")}, {"kept": ("on",)}), {"on", "other"})
        self.assertEqual(self.follow({"f": ("ldr r3, =on", "blx r3"), "on": end}), {"on"})
        # A list that is read from its end, up to the next object.
        self.assertEqual(self.follow(base | {"f": ("ldr r4, =next", "ldr r3, [r4, #-4]", "blx r3")}, {"kept": (*[None] * 63, "on"), "next": ()}), {"on"})
        self.assertIn("nothing puts a function into kept", self.refuse(base, {"kept": ()}))
        for lines in (("ldr r1, [sp]", "str r1, [r0]"), ("bl other", "ldr r3, =kept", "str r0, [r3]"), ("ldr r1, [sp]", "cmp r2, #0", "ldrne r1, =other", "str r1, [r0]"), ("ldr r0, [r0]", "ldr r1, [sp]", "str r1, [r0, #4]")):
            self.assertIn("app keeps one that is not followed", self.refuse(base | {"app": ("ldr r0, =kept", *lines)}, {"kept": ("on",)}), lines)
        # Beside it anything may stand.
        self.assertEqual(self.follow(base | {"app": ("ldr r0, =kept", "ldr r1, [sp]", "str r1, [r0, #4]")}, {"kept": ("on",)}), {"on"})
        self.assertEqual(self.follow(base | {"app": ("ldr r0, =kept", "mov r1, #0", "str r1, [r0]")}, {"kept": ("on",)}), {"on"})
        # What nobody can fill is empty.
        event = {"f": tuple(line.replace("kept", "gspEventCb") for line in CALLS_STATIC)}
        self.assertEqual(self.follow(event, {"gspEventCb": ()}), set())
        self.assertIn("nothing puts a function into gspEventCb", self.refuse(event | {"gspSetEventCallback": ("bx lr",)}, {"gspEventCb": ()}))

    def test_a_pointer_from_elsewhere_is_refused(self):
        for lines in (("blx r0",), ("ldr r3, [r0, #4]", "blx r3"), ("ldr r3, [sp, #4]", "blx r3"), ("ldr r3, =kept", "cmp r1, #0", "moveq r3, r0", "blx r3")):
            self.assertIn("what f calls through a pointer is not known: it does not come from the program's data", self.refuse({"f": lines}, {"kept": ("f",)}), lines)
        # The code of the program itself is followed elsewhere.
        for name in ("app::f", "<x as y>::f", "_thread_begin"):
            found, _ = program({"f": ("blx r0",)}, names={"f": name})
            self.assertEqual((found.calls, found.errors), ({}, []))
        # But where it calls what a static keeps, something must put it there, and no device.
        rust, names = {"f": CALLS_STATIC, "on": ("bx lr",)}, {"f": "app::f", "on": "app::on"}
        for data, why in (({"kept": ("on",)}, []), ({"kept": ()}, ["nothing puts a function into 0x500000"]), ({"kept": ("on",), "devoptab_list": ("kept",), "dotab_x": ("on",)}, [])):
            self.assertEqual(program(rust, data, names=names)[0].errors, [f"what app::f calls through a pointer is not known: {each}" for each in why])
        self.assertEqual(program({"f": ("ldr r2, =kept", "ldr r3, =on", "blx r3"), "on": ("bx lr",)}, {"kept": ()}, names=names)[0].errors, [])
        code = {"on": ("bx lr",), "app": ("ldr r0, =mine", "ldr r1, =dotab_x", "str r1, [r0]")}
        for lines in (("ldr r3, =dotab_x", "ldr r3, [r3]", "blx r3"), ("ldr r3, =mine", "ldr r3, [r3]", "ldr r3, [r3, #8]", "blx r3"), ("ldr r3, =devoptab_list", "ldr r3, [r3]", "blx r3")):
            device = program(code | {"f": lines}, {"dotab_x": ("on",), "devoptab_list": ("dotab_x",), "mine": ()}, names={"f": "app::f"})[0]
            self.assertEqual(device.errors, ["what app::f calls through a pointer is not known: it calls a device without the file calls"], lines)
        # C++ has names with `::` too.
        self.assertEqual(len(program({"f": ("blx r0",)}, names={"f": "x::f()"}, raw="_ZN1x1fEv")[0].errors), 1)

    def test_a_file_call_runs_one_field_of_each_device(self):
        end, null = ("bx lr",), ("dotab_stdnull",)
        base = {"f": CALLS_DEVICE, "AddDevice": end, "socInit": ("ldr r0, =soc_devoptab", "bl AddDevice"), "open": end, "close": end, "sock": end}
        data = {"devoptab_list": null, "dotab_stdnull": (None, None, "open", "close"), "soc_devoptab": (None, None, "sock", "close")}
        self.assertEqual(self.follow(base, data), {"open", "sock"})
        # The code sets a number and jumps past the call.
        some = ("ldr r3, =devoptab_list", "ldr r3, [r3, r0, lsl #2]", "ldr r2, [r3, #12]", "cmp r2, #0", "moveq r2, #88", "streq r2, [r5]", "beq 200024 <f+0x24>", "ldr r3, [r3, #20]", "blx r2")
        self.assertEqual(self.follow(base | {"f": some}, data), {"close"})
        # A place that is not seen, or none.
        for lines in (
            ("ldr r3, [r3, r1]", "blx r3"), ("ldr r2, [r3, #8]", "ldr r3, [r3, r1]", "blx r3"), ("add r3, r3, r1", "ldr r3, [r3, #8]", "blx r3"), ("ldr r3, [r3, #8]", "ldr r3, [r3, #8]", "blx r3"),
            ("ldr r3, =mine", "ldr r3, [r3]", "ldr r3, [r3, #8]", "blx r3"), (*some[2:4], "moveq r2, r1", "blx r2"), (some[2], "push {r2}", "pop {r2}", "blx r2"), (some[2], "ldr r3, =on", "ldr r3, [r3, #8]", "blx r3"), ("blx r3",), ("mov r3, #8", "blx r3"),
        ):
            self.assertIn("a device's table", self.refuse(base | {"on": end, "f": (*some[:2], *lines)}, data | {"mine": ()}), lines)
        # A field that is only looked at is not called.
        self.assertEqual(self.follow(base | {"f": (*some[:4], "ldr r3, [r3, #8]", "blx r3")}, data), {"open", "sock"})
        self.assertIn("app adds a device that is not known", self.refuse(base | {"app": ("bl AddDevice",)}, data))
        self.assertIn("socInit adds a device that is not known", self.refuse(base | {"socInit": ("bl AddDevice",)}, {key: data[key] for key in ("devoptab_list", "dotab_stdnull")}))
        self.assertIn("devoptab_list starts with a device that is not known", self.refuse(base, data | {"devoptab_list": (*null, "mine"), "mine": ("open",)}))
        # A device can be changed.
        self.assertEqual(self.follow(base | {"app": ("ldr r0, =soc_devoptab", "ldr r1, =close", "str r1, [r0, #8]")}, data), {"open", "sock", "close"})

    def test_a_file_and_a_locale_lead_to_what_they_hold(self):
        end = ("bx lr",)
        for name, static, maker in (("__srefill_r", "__sf", "_funopen_r"), ("_wcrtomb_r", "__global_locale", "__loadlocale")):
            code = {"f": ("ldr r3, [r0, #32]", "blx r3"), "read": end}
            self.assertEqual(self.follow(code, {static: ("read",)}, names={"f": name}), {"read"})
            self.assertIn(f"the program has no {static}", self.refuse(code, names={"f": name}))
            self.assertIn(f"{maker} makes others like {static}", self.refuse(code | {maker: end}, {static: ("read",)}, names={"f": name}))
        for static, known in (("__sf", ("_fclose_r", "_fseeko_r", "__sflush_r", "__sfvwrite_r")), ("__global_locale", ("get_arg", "_svfprintf_r", "_vfiprintf_r", "_wcsnrtombs_l"))):
            for name in known:
                self.assertEqual(self.follow(code, {static: ("read",)}, names={"f": name}), {"read"}, name)
        for maker in ("_fmemopen_r", "_fopencookie_r", "_funopen_r", "internal_open_memstream_r"):
            self.assertIn(maker, self.refuse(code | {maker: end}, {"__sf": ("read",)}, names={"f": "_fclose_r"}))
        for maker in ("_duplocale_r", "_newlocale_r"):
            self.assertIn(maker, self.refuse(code | {maker: end}, {"__global_locale": ("read",)}, names={"f": "get_arg"}))

    def test_a_function_handed_in_memory_is_one_that_the_caller_holds(self):
        code = {"f": ("ldr r3, [sp, #32]", "blx r3"), "app": ("ldr r3, =compare", "str r3, [sp]", "bl f"), "compare": ("bx lr",)}
        self.assertEqual(self.follow(code, names={"f": "bsearch"}), {"compare"})
        self.assertIn("app gives bsearch one that is not followed", self.refuse(code | {"app": ("bl f",)}, names={"f": "bsearch"}))
        # The unwinder calls what stands in an exception as it is deleted.
        code |= {"app": ("ldr r3, =compare", "str r3, [r0, #8]", "bl raises"), "raises": ("bx lr",)}
        self.assertEqual(self.follow(code, names={"f": "_Unwind_DeleteException", "raises": "_Unwind_RaiseException"}), {"compare"})

    def test_a_function_that_is_kept_must_be_called_by_one_that_is_followed(self):
        end, names = ("bx lr",), {"app": "app::app", "to": "app::to"}
        base, data = {"f": CALLS_STATIC, "on": end, "other": end, "app": end}, {"kept": ("other",), "node": ()}
        for lines in (
            # Each hides the static or the function from the walk.
            (*STATIC_AND_ON, "strb r1, [r0]"), (*STATIC_AND_ON, "vmov s0, r1", "vstr s0, [r0]"), (*STATIC_AND_ON, "swp r2, r1, [r0]"), (*STATIC_AND_ON, "str r0, [sp]", "ldr r0, [sp]", "str r1, [r0]"),
            (*STATIC_AND_ON, "add r0, r0, r2", "str r1, [r0]"), ("ldr r4, =on", "bl other", "str r4, [r0]"), (*STATIC_AND_ON, "strd r0, [sp]", "mov r0, sp", "bl other"),
            ("ldr r1, =on", "push {r1}"), ("ldr r0, =on", "bx lr"), ("ldr r1, =on", "str r1, [r2]"), ("ldr r1, =on", "add r1, r1, #4", "str r1, [r2, r3]"), ("ldr r1, =on", "bl 300000 <x>"),
        ):
            for by in ({}, names):
                self.assertEqual(self.refuse(base | {"app": lines}, data, by), f"nobody is seen to call on, which {by.get('app', 'app')} keeps", lines)
        self.assertIn("app::app keeps", self.refuse(base | {"app": ("ldr r1, =on", "blx r3")}, data, names))
        self.assertEqual(self.refuse(base, data | {"node": ("on",)}), "nobody is seen to call on, which node keeps")
        # A device's functions are followed by their places.
        self.follow(base, data | {"dotab_x": ("on",), "devoptab_list": ("dotab_x",)})
        self.assertIn("node keeps", self.refuse(base, data | {"dotab_x": ("on",), "devoptab_list": ("dotab_x",), "node": ("on",)}))

    def test_a_function_that_is_only_asked_for_or_run_is_no_kept_one(self):
        end, data = ("bx lr",), {"kept": ("other",)}
        base = {"f": CALLS_STATIC, "on": end, "other": end}
        for code in (
            # One that may be missing is called by its name.
            {"app": ("ldr r3, =on", "cmp r3, #0", "bxeq lr", "bl on")}, {"app": ("ldr r3, =on", "cmp r3, #0", "bl reads", "b on"), "reads": ("push {r4, lr}", "bl sets", "pop {r4, pc}"), "sets": ("strex r3, r1, [r0]", "uxtb r3, r3")},
            {"app": ("ldr r2, =on", "bl reads"), "reads": ("mrc 15, 0, r2, cr13, cr0, {3}", "str r2, [r0]")}, {"app": ("ldr r2, =on", "bl reads"), "reads": ("b again",), "again": ("b reads",)},
            {"app": ("ldr r3, =on", "cmp r3, #0", "bxeq lr", "bl on"), "on": ("str r3, [r0]", "bx lr")},
            # Beside a saved register it is only room.
            {"app": ("ldr r2, =on", "bl reads"), "reads": ("push {r2, r3, r4, lr}", "mov r2, #0", "str r2, [r0]")},
            {"app": ("ldr r3, =word", "str r3, [r0]"), "word": (".word 0x00000001",)},
        ):
            self.assertEqual(self.follow(base | code, data), {"other"}, code)
        self.assertIn("nobody is seen to call on", self.refuse(base | {"app": ("ldr r2, =on", "bl reads"), "reads": ("push {r2, r3}", "bx lr")}, data))
        # The program's own code runs it.
        starts = {"app": ("ldr r2, =on", "bl to"), "to": ("push {r2, r3, r4, lr}", "mov r4, r0", "blx r2")}
        self.assertEqual(self.follow(base | starts, data, of="to", names={"app": "app::app", "to": "app::to"}, more=True), {"on"})
        self.assertEqual(self.follow(base | starts | {"app": ("ldr r1, =on", "b by"), "by": ("mov r2, r1", "mov r1, #0", "b to")}, data, of="to", names={"to": "app::to"}, more=True), {"on"})
        self.assertIn("nobody is seen to call on", self.refuse(base | starts | {"to": ("str r2, [r0]", "blx r2")}, data, names={"to": "app::to"}))
        self.assertEqual(program(base | starts | {"to": ("ldr r3, [r2]", "mov r2, #0", "blx r3")}, data, names={"app": "app::app", "to": "app::to"})[0].more, {})
        # What C code runs must be known by its name.
        self.assertIn("nobody is seen to call on", self.refuse({"f": ("blx r1",), "app": ("ldr r1, =on", "bl f"), "on": end}, names={"f": "do_insert"}))
        # The caller of each is not linked.
        for name, by in (("cleanup_stdio", "_reclaim_reent"), ("sdmc_statvfs", "statvfs")):
            code = base | {"app": ("ldr r3, =on", "str r3, [r0, #52]"), "by": end}
            self.assertEqual(self.follow(code, data, names={"on": name}), {"other"})
            self.assertIn(f"nobody is seen to call {name}, which app keeps", self.refuse(code, data, names={"on": name, "by": by}))
        for name in ("main", "exit", "aptExitProcess", "_thread_begin"):
            self.assertEqual(self.follow(base | {"app": ("ldr r3, =on", "str r3, [r0, #52]")}, data, names={"on": name}), {"other"})

    def test_the_programs_own_function_that_c_code_is_handed_must_be_called_too(self):
        end, data = ("bx lr",), {"kept": ("other",)}
        names = {name: f"app::{name}" for name in ("on", "app", "by", "keeps")}
        base = {"f": CALLS_STATIC, "on": end, "other": end, "sets": ("ldr r3, [r0, #504]", "str r1, [r3, r2, lsl #2]"), "by": ("mov r1, r2", "b sets"), "keeps": ("str r1, [r0]",)}
        for lines in (("ldr r1, =on", "bl sets"), ("ldr r2, =on", "bl by")):
            self.assertEqual(self.refuse(base | {"app": lines}, data, names), "nobody is seen to call app::on, which app::app keeps", lines)
        for lines in (
            ("ldr r3, =on", "bl sets"), ("ldr r1, =on", "bl by"), ("ldr r1, =on", "bl keeps"), ("ldr r1, =on", "str r1, [sp]"), ("ldr r1, =on", "blx r3"), (*STATIC_AND_ON, "str r1, [r0]", "b sets"),
        ):
            self.assertLessEqual({"other"}, self.follow(base | {"app": lines}, data, names=names), lines)
        self.follow(base | {"app": ("ldr r1, =on", "bl sets")}, data, names=names | {"sets": "pthread_create"})
        self.follow(base | {"app": ("ldr r1, =on", "bl sets")}, data, names=names | {"on": libraries.stack_rules.THREAD_BASE[1]})

    def test_the_unwinder_calls_the_personalities(self):
        code = {"f": ("ldr r3, [r0]", "blx r3"), "eh": ("bx lr",), "other": ("bx lr",)}
        self.assertEqual(self.follow(code, names={"f": "unwind_phase2", "eh": "rust_eh_personality"}), {"eh"})
        code |= {"walks": ("bx lr",), "app": ("ldr r0, =other", "bl walks")}
        self.assertEqual(self.follow(code, names={"f": "__gnu_Unwind_Backtrace", "walks": "_Unwind_Backtrace", "eh": "rust_eh_personality"}), {"eh", "other"})

    def test_the_end_of_a_thread_runs_what_std_listed_for_it(self):
        end, names = ("bx lr",), {"f": libraries.ENDS_THREAD, "key": libraries.MAKES_KEY, "run": libraries.RUNS_LIST, "list": libraries.LISTS}
        code = {"f": ("blx r3",), "key": end, "run": end, "list": end, "destroy": end, "app": ("ldr r0, =static", "ldr r1, [r0, #4]", "bl key"), "local": ("ldr r1, =destroy", "bl list")}
        self.assertEqual(self.follow(code, {"static": (None, "run")}, names=names, more=True), {"run"})
        self.assertEqual(self.follow(code, {"static": (None, "run")}, of="run", names=names, more=True), {"destroy"})
        self.assertIn("app gives pthread_key_create one", self.refuse(code | {"app": ("bl key",)}, {"static": (None, "run")}, names=names))
        self.assertIn("local gives std::", self.refuse(code | {"local": ("bl list",)}, {"static": (None, "run")}, names=names))

    def test_a_librarys_own_thread_is_found_with_its_stack(self):
        code = {"run": ("bx lr",), "threadCreate": ("bx lr",), "f": ("ldr r0, =run", "mov r2, #4096", "bl threadCreate")}
        found, at = program(code)
        self.assertEqual((found.threads, found.errors), ({at["run"]: 4096}, []))
        self.assertEqual(program(code | {"f": ("ldr r0, =run", "mov r2, #4096", "b threadCreate")})[0].threads, {at["run"]: 4096})
        self.assertEqual(program(code, names={"f": "pthread_create"})[0].threads, {})
        self.assertEqual(program(code | {"f": ("ldr r0, =run", "mov r2, #4096", "movne r2, #8192", "bl threadCreate")})[0].threads, {at["run"]: 4096})
        for lines in (("ldr r0, =run", "mov r2, #4096", "ldrne r2, [sp]", "bl threadCreate"), ("ldr r0, =run", "bl threadCreate"), ("ldr r0, =run", "mov r2, #0", "bl threadCreate"), ("mov r2, #4096", "bl threadCreate")):
            self.assertIn("it starts a thread that is not followed", self.refuse(code | {"f": lines}))


if __name__ == "__main__":
    unittest.main()
