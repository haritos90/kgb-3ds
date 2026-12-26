"""Follows the calls that C code makes through pointers."""

import re

import call_sites
import elf_read
import stack_rules

# Where a library keeps a function for later: what hands it over, and in which register.
KEPT = {
    "aptFirstHook": ("aptHook", 1),
    "aptMessageFunc": ("aptSetMessageCallback", 0),
    "dspFirstHook": ("dspHook", 1),
    "gspEventCb": ("gspSetEventCallback", 1),
    "ndspMaster": ("ndspSetCallback", 0),
}
# These call what a function was handed, in the same way.
GIVEN = {
    "__gnu_Unwind_Backtrace": ("_Unwind_Backtrace", 0),
    "_fwalk_sglue": ("_fwalk_sglue", 1),
    "_raise_r": ("_signal_r", 2),
    "do_insert": ("rbtree_init", 1),
    "gspEventThreadMain": KEPT["gspEventCb"],
    "rbtree_find": ("rbtree_init", 1),
    "rbtree_remove": ("rbtree_remove", 2),
    "unwind_phase2_forced": ("_Unwind_ForcedUnwind", 1),
}
# These call what the callers of a function hold, and give in memory.
IN_MEMORY = {"_Unwind_DeleteException": "_Unwind_RaiseException", "bsearch": "bsearch"}
# These call the functions of an object that they are handed: a file, a locale.
FILE, LOCALE = "__sf", "__global_locale"
OBJECTS = {
    **dict.fromkeys(("_fclose_r", "_fseeko_r", "__sflush_r", "__sfvwrite_r", "__srefill_r"), FILE),
    **dict.fromkeys(("get_arg", "_svfprintf_r", "_vfiprintf_r", "_wcrtomb_r", "_wcsnrtombs_l"), LOCALE),
}
# newlib's list of the devices that hold files; each is a table of functions.
DEVICES, ADDS_DEVICE = "devoptab_list", "AddDevice"
DEVICE_RE = re.compile(r"devoptab$|^dotab_", re.IGNORECASE)
# Each adds a table of its own library, or a copy of it.
MAKES_DEVICE = {"_archiveMountDevice": "archive_devoptab", "romfsMountFromFile": "romFS_devoptab", "socInit": "soc_devoptab"}
# These make files and locales with functions of their own.
MAKES_OTHERS = {
    FILE: ("_fmemopen_r", "_fopencookie_r", "_funopen_r", "_open_memstream_r", "_open_wmemstream_r"),
    LOCALE: ("__loadlocale", "_duplocale_r", "_newlocale_r"),
}
# They start or leave the program, or start a thread, which is a root.
APART = ("startup", "main", "__libctru_exit", "_thread_begin", "pthread_create")
# As a thread ends, pthread-3ds calls what the statics of std's keys name, and that calls what std listed.
ENDS_THREAD, MAKES_KEY = stack_rules.THREAD_BASE[2], "<std::sys::thread_local::key::racy::LazyKey>::lazy_init"
RUNS_LIST, LISTS = "std::sys::thread_local::guard::key::enable::run", "std::sys::thread_local::destructors::list::register"
STARTS_THREAD, NUMBER_RE = "threadCreate", re.compile(r"mov \w+, #(\w+)$")


class Unknown(Exception):
    """Tells which pointer is not followed, and why."""


def is_c(name, raw_name):
    return raw_name.startswith("_Z") or "::" not in name and not name.startswith("<")


def number(line):
    """The number that the instruction `line` puts into a register, or None."""
    found = NUMBER_RE.match(line)
    return int(found.group(1), 0) if found else None


def is_told(walk, what, of, *_):
    """Whether a value is an address that the code holds, or nothing."""
    return what == "word" or what == "made" and number(walk.lines[of]) == 0


class Libraries:
    """What each C function calls through its pointers, in `calls`; those not followed, in `errors`.

    `more` holds a part of what two functions of a thread's end call, `threads` the libraries' own threads.
    """

    def __init__(self, funcs, names, elf, data):
        self.funcs, self.names, self.elf, self.data = funcs, names, elf, data
        self.by_name = {names[addr]: addr for addr in funcs}
        self.statics = {name: (addr, size) for addr, size, kind, name in elf.symbols if kind == elf_read.STT_OBJECT}
        self.calls, self.more, self.threads, self.errors = {}, {}, {}, []
        for addr, fn in funcs.items():
            try:
                if names[addr] == ENDS_THREAD:
                    self.more[addr] = self.held_by_callers(MAKES_KEY, in_data=True)
                elif names[addr] == RUNS_LIST:
                    self.more[addr] = self.handed(LISTS, 1)
                elif fn.has_pointer_call and is_c(names[addr], fn.raw_name) and names[addr] not in APART:
                    self.calls[addr] = self.called(addr)
                if names[addr] not in APART and self.by_name.get(STARTS_THREAD) in fn.direct_calls | fn.tail_branches:
                    self.threads.update(self.started(addr))
            except Unknown as why:
                self.errors.append(f"what {names[addr]} calls through a pointer is not known: {why}")

    def called(self, addr):
        """Every function that the pointers of `addr` lead to."""
        name, walk = self.names[addr], call_sites.Walk(self.funcs[addr].code, self.funcs[addr].words)
        found = self.handed(*GIVEN[name]) if name in GIVEN else self.held_by_callers(IN_MEMORY[name]) if name in IN_MEMORY else set()
        if name.startswith(stack_rules.UNWINDER):
            return found | {self.by_name[each] for each in stack_rules.PERSONALITIES if each in self.by_name}
        if name in GIVEN or name in IN_MEMORY:
            return found
        if name in OBJECTS:
            return self.of_object(OBJECTS[name])
        targets = [target for _, target, _ in walk.calls]
        if DEVICES in self.statics and self.statics[DEVICES][0] in self.funcs[addr].held():
            return self.of_devices(walk, targets)
        return found.union(*map(self.at, self.places(walk, targets)))

    def places(self, walk, values):
        """Each word of the code through which `values` were read, with the last step from it."""
        found, seen, todo = set(), set(), {(part, 0) for part in walk.sources(values)}
        while todo:
            seen |= todo
            if any(what not in ("word", "load", "sum") for (what, *_), _ in todo):
                raise Unknown("it does not come from the program's data")
            found |= {(of, step) for (what, of, *_), step in todo if what == "word"}
            todo = {(part, step) for (what, of, *at), _ in todo if what != "word" for step in at for part in walk.sources([of])} - seen
        return found

    def at(self, place):
        """The functions that the static around a word holds, or the one a step from it."""
        word, step = place
        if word in self.funcs:
            return {word}
        name = next((name for name, (addr, size) in self.statics.items() if addr <= word < addr + size), None)
        if name in KEPT:
            return self.handed(*KEPT[name])
        self.check_stores(word, word + step)
        # A list can be read from its end.
        if not (found := self.data.functions(word) | self.data.functions(word + step)):
            raise Unknown(f"nothing puts a function into {name or hex(word)}")
        return found

    def check_stores(self, word, place):
        """Raises `Unknown` if the code puts anything into `place`, near `word`, that is not followed."""
        around = self.data.bounds(word)
        for addr, fn in self.funcs.items():
            if not any(self.data.bounds(each) == around for each in fn.held()):
                continue
            walk = call_sites.Walk(fn.code, fn.words)
            for (base, offset), values in walk.stored.items():
                if place - offset in walk.constants([base]) and not all(is_told(walk, *part) for part in walk.sources(values)):
                    raise Unknown(f"{self.names[addr]} keeps one that is not followed")

    def callers(self, name):
        """The code that calls the function `name`, which nobody may call through a pointer."""
        to = self.by_name.get(name)
        if to is not None and to in self.elf.pointers.values():
            raise Unknown(f"{name} is called through a pointer too")
        return [addr for addr, fn in self.funcs.items() if to in fn.direct_calls | fn.tail_branches]

    def handed(self, name, reg):
        """The functions that the callers of `name` give it in the register `reg`."""
        found = set()
        for addr in self.callers(name):
            walk = call_sites.Walk(self.funcs[addr].code, self.funcs[addr].words)
            given = walk.sources(regs[reg] for _, regs in walk.passed[self.by_name[name]])
            words = {of for what, of, *_ in given if what == "word"}
            if not given or not all(is_told(walk, *part) for part in given) or words - self.funcs.keys():
                raise Unknown(f"{self.names[addr]} gives {name} one that is not followed")
            found |= words
        return found

    def started(self, addr):
        """`{function: its stack}` for the threads that `addr` starts."""
        found, walk = {}, call_sites.Walk(self.funcs[addr].code, self.funcs[addr].words)
        for _, regs in walk.passed[self.by_name[STARTS_THREAD]]:
            runs, sizes = (walk.sources([regs[reg]]) for reg in (0, 2))
            stacks = {what == "made" and number(walk.lines[of]) for what, of, *_ in sizes}
            if any(what != "word" or of not in self.funcs for what, of, *_ in runs) or not all(stacks):
                raise Unknown("it starts a thread that is not followed")
            found.update({of: min(stacks) for _, of, *_ in runs})
        return found

    def held_by_callers(self, name, in_data=False):
        """The functions whose addresses the callers of `name` hold, or their data."""
        held = {addr: self.funcs[addr].held() for addr in self.callers(name)}
        for addr, words in held.items():
            held[addr] = set().union(*map(self.data.functions, words - self.funcs.keys())) if in_data else words & self.funcs.keys()
        if empty := [addr for addr, found in held.items() if not found]:
            raise Unknown(f"{self.names[empty[0]]} gives {name} one that is not followed")
        return set().union(*held.values())

    def of_object(self, name):
        """The functions of the object `name` and of all others like it."""
        if others := [other for other in MAKES_OTHERS[name] if other in self.by_name]:
            raise Unknown(f"{others[0]} makes others like {name}")
        return self.data.functions(self.statics[name][0]) if name in self.statics else set()

    def of_devices(self, walk, targets):
        """The functions that `targets` can be, each a field of a device's table."""
        if others := [name for addr in self.callers(ADDS_DEVICE) if MAKES_DEVICE.get(name := self.names[addr]) not in self.statics]:
            raise Unknown(f"{others[0]} adds a device that is not known")
        tables = {addr for name, (addr, _) in self.statics.items() if DEVICE_RE.search(name)}
        start, size = self.statics[DEVICES]
        if {to for at, to in self.elf.pointers.items() if start <= at < start + size} - tables:
            raise Unknown(f"{DEVICES} starts with a device that is not known")
        fields = set()
        for what, _, *at in walk.sources(targets):
            # The walker loses a field that is loaded under a condition.
            fields.update(at if what == "load" else set().union(*walk.reads.values()))
        found = {self.elf.pointers.get(table + field) for table in tables for field in fields}
        return found.union(*(self.data.put.get(self.data.bounds(table), ()) for table in tables)) & self.funcs.keys()
