"""Follows the calls that C code makes through pointers."""

import functools
import re
from collections import Counter
from itertools import starmap

import call_sites
import elf_read
import stack_rules

# These lead to no function as long as nobody can call what fills them.
FILLED_BY = {"gspEventCb": "gspSetEventCallback", "ndspMaster": "ndspSetCallback"}
# These call what some functions were handed, each in one register.
GIVEN = {
    "__gnu_Unwind_Backtrace": {"_Unwind_Backtrace": 0},
    "_fwalk_sglue": {"_fwalk_sglue": 1},
    # The compiler puts a copy of the first into the second.
    "_raise_r": {"_signal_r": 2, "signal": 1},
    "do_insert": {"rbtree_init": 1},
    "rbtree_find": {"rbtree_init": 1},
    "rbtree_remove": {"rbtree_remove": 2},
    "unwind_phase2_forced": {"_Unwind_ForcedUnwind": 1},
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
    FILE: ("_fmemopen_r", "_fopencookie_r", "_funopen_r", "internal_open_memstream_r"),
    LOCALE: ("__loadlocale", "_duplocale_r", "_newlocale_r"),
}
# They start or leave the program, or start a thread, which is a root.
APART = ("startup", "main", "__libctru_exit", "_thread_begin", "pthread_create")
# As a thread ends, pthread-3ds calls what std gave it with a key, and that calls what std listed.
ENDS_THREAD, MAKES_KEY = stack_rules.THREAD_BASE[2], "pthread_key_create"
RUNS_LIST, LISTS = "std::sys::thread_local::guard::key::enable::run", "std::sys::thread_local::destructors::list::register"
STARTS_THREAD, NUMBER_RE = "threadCreate", re.compile(r"mov\w* \w+, #(\w+)$")
# Each is kept for a caller that is not linked.
UNCALLED = {"cleanup_stdio": "_reclaim_reent", "sdmc_statvfs": "statvfs"}


class Unknown(Exception):
    """Tells which pointer is not followed, and why."""


def is_c(name, raw_name):
    return raw_name.startswith("_Z") or "::" not in name and not name.startswith("<")


def number(line):
    """The number that the instruction `line` puts into a register, or None."""
    found = NUMBER_RE.match(line)
    return int(found.group(1), 0) if found else None


def holds(walk, values, it):
    """Whether one of `values` can be `it`, a word or what the code was handed."""
    return any((what, of) == it and not is_loaded for what, of, _, is_loaded in walk.roots(values))


def passes(walk, it):
    """Each call of `walk` that has `it` in a register for an argument, with the register; where `it` is called itself, none."""
    return {(to, reg) for to, calls in walk.passed.items() for at, regs in calls for reg in range(4) if holds(walk, [regs[reg]], it) and not walk.lines[at].endswith(f" r{reg}")}


class Libraries:
    """What each C function calls through its pointers, in `calls`; those not followed, in `errors`.

    `more` holds a part of what some of the program's own functions call, `threads` the libraries' own threads.
    """

    def __init__(self, funcs, names, elf, data):
        self.funcs, self.names, self.elf, self.data = funcs, names, elf, data
        self.by_name = {names[addr]: addr for addr in funcs}
        self.named = Counter(names[addr] for addr in funcs)
        self.statics = {name: (addr, size) for addr, size, kind, name in elf.symbols if kind == elf_read.STT_OBJECT}
        self.calls, self.more, self.threads, self.errors, self.taken = {}, {}, {}, [], {}
        self.tables = {addr for name, (addr, _) in self.statics.items() if DEVICE_RE.search(name)}
        for addr, fn in funcs.items():
            try:
                if names[addr] == ENDS_THREAD:
                    self.more[addr] = self.handed(MAKES_KEY, 1)
                elif names[addr] == RUNS_LIST:
                    self.more[addr] = self.handed(LISTS, 1)
                elif fn.has_pointer_call and is_c(names[addr], fn.raw_name) and names[addr] not in APART:
                    self.calls[addr] = self.called(addr)
                elif fn.has_pointer_call and addr in data.walks:
                    self.check_statics(addr, data.walks[addr])
                if names[addr] not in APART and self.by_name.get(STARTS_THREAD) in fn.direct_calls | fn.tail_branches:
                    self.threads.update(self.started(addr))
            except Unknown as why:
                self.errors.append(f"what {names[addr]} calls through a pointer is not known: {why}")
        # Where one call is not followed, others look left over.
        if not self.errors:
            self.errors = [f"nobody is seen to call {names[addr]}, which {by} keeps" for addr, by in sorted(self.left())]

    def called(self, addr):
        """Every function that the pointers of `addr` lead to."""
        name, walk = self.names[addr], call_sites.Walk(self.funcs[addr].code, self.funcs[addr].words)
        found = set().union(*starmap(self.handed, GIVEN.get(name, {}).items()))
        found |= self.held_by_callers(IN_MEMORY[name]) if name in IN_MEMORY else set()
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

    def places(self, walk, targets):
        """Each function that `targets` are, or place of the data through which they were read."""
        roots = walk.roots(targets)
        if any(what != "word" for what, *_ in roots):
            raise Unknown("it does not come from the program's data")
        return {of + step for _, of, step, _ in roots}

    def at(self, place):
        """The functions that the object around `place` leads to, or the one that is there."""
        if place in self.funcs:
            return {place}
        if who := self.data.lost.get(place, set()) | self.data.lost.get(self.data.bounds(place), set()):
            raise Unknown(f"{self.names[min(who)]} keeps one that is not followed")
        found, name = self.data.functions(place), self.static_at(place)
        if not found and (name not in FILLED_BY or FILLED_BY[name] in self.by_name):
            raise Unknown(f"nothing puts a function into {name}")
        return found

    def static_at(self, place):
        return next((name for name, (addr, size) in self.statics.items() if addr <= place < addr + size), hex(place))

    def check_statics(self, addr, walk):
        """Raises `Unknown` if a static that the program changes leads the code at `addr` to no function, or to a device's."""
        for what, of, step, _ in walk.roots(target for _, target, _ in walk.calls):
            if what != "word" or of not in self.funcs[addr].held():
                continue
            if self.data.changing_at(of + step) and not self.data.functions(of + step):
                raise Unknown(f"nothing puts a function into {of + step:#x}")
            if self.data.bounds(of + step) in self.devices:
                raise Unknown("it calls a device without the file calls")

    def callers(self, name):
        """The code that calls the function `name`, which nobody may call through a pointer."""
        if self.named[name] > 1:
            raise Unknown(f"more than one function is named {name}")
        to = self.by_name.get(name)
        if to is not None and to in self.elf.pointers.values():
            raise Unknown(f"{name} is called through a pointer too")
        return [addr for addr, fn in self.funcs.items() if to in fn.direct_calls | fn.tail_branches]

    def handed(self, name, reg):
        """The functions that the callers of `name` give it in the register `reg`."""
        found = set()
        for addr in self.callers(name):
            walk = call_sites.Walk(self.funcs[addr].code, self.funcs[addr].words)
            given = walk.roots(regs[reg] for _, regs in walk.passed[self.by_name[name]])
            if not given or not all(what == "word" and (is_loaded or of in self.funcs) or walk.is_nothing(what, of) for what, of, _, is_loaded in given):
                raise Unknown(f"{self.names[addr]} gives {name} one that is not followed")
            found = found.union(*(self.at(of + step) for what, of, step, _ in given if what == "word"))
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

    def held_by_callers(self, name):
        """The functions whose addresses the callers of `name` hold."""
        held = {addr: self.funcs[addr].held() & self.funcs.keys() for addr in self.callers(name)}
        if empty := [addr for addr, found in held.items() if not found]:
            raise Unknown(f"{self.names[empty[0]]} gives {name} one that is not followed")
        return set().union(*held.values())

    def of_object(self, name):
        """The functions of the object `name` and of all others like it."""
        if others := [other for other in MAKES_OTHERS[name] if other in self.by_name]:
            raise Unknown(f"{others[0]} makes others like {name}")
        if name not in self.statics:
            raise Unknown(f"the program has no {name}")
        return self.data.functions(self.statics[name][0])

    def of_devices(self, walk, targets):
        """The functions that `targets` can be, each a field of a device's table."""
        if others := [name for addr in self.callers(ADDS_DEVICE) if MAKES_DEVICE.get(name := self.names[addr]) not in self.statics]:
            raise Unknown(f"{others[0]} adds a device that is not known")
        start, size = self.statics[DEVICES]
        if {to for at, to in self.elf.pointers.items() if start <= at < start + size} - self.tables:
            raise Unknown(f"{DEVICES} starts with a device that is not known")
        fields = set()
        for what, of, *at in walk.sources(targets):
            if what == "load" and self.is_device(walk, of):
                fields.update(at)
            # A number stands there where the code jumps past the call.
            elif what != "made" or number(walk.lines[of]) is None:
                raise Unknown("its place in a device's table is not seen")
        if not fields:
            raise Unknown("it calls no place of a device's table")
        found = {self.elf.pointers.get(table + field) for table in self.tables for field in fields}
        return found.union(*(self.data.put.get(self.data.bounds(table), ()) for table in self.tables)) & self.funcs.keys()

    def is_device(self, walk, value):
        """Whether `value` was read from newlib's list of the devices."""
        bases = [walk.indexed.get(of) if what == "made" else of if what == "load" else None for what, of, *_ in walk.sources([value])]
        return None not in bases and all(what == "word" and of == self.statics[DEVICES][0] and not is_loaded for what, of, _, is_loaded in walk.roots(bases))

    def left(self):
        """Each function that is kept where C code could call it, though no call is followed to it, and who keeps it."""
        stand = {*APART, *stack_rules.THREAD_BASE, *stack_rules.ON_MAIN} | {name for name, by in UNCALLED.items() if by not in self.by_name}
        known = set().union(*self.calls.values(), *self.more.values(), self.threads)
        # Some of the libraries' data stands in the code.
        unseen = {addr for addr, fn in self.funcs.items() if fn.code and addr not in known and self.names[addr] not in stand}
        for at, addr in self.elf.pointers.items():
            # The file calls are followed to each place of a device's table.
            if addr in unseen and self.is_c(addr) and self.data.bounds(at) not in (None, *self.devices):
                yield addr, self.static_at(at)
        for by, fn in self.funcs.items():
            yield from ((addr, self.names[by]) for addr in fn.held() & unseen if not self.is_told(by, addr))

    def is_c(self, addr):
        return is_c(self.names[addr], self.funcs[addr].raw_name)

    def is_told(self, by, addr):
        """Whether all that the code at `by` hands the function `addr` to is known; each that runs it is counted so."""
        walk = self.data.walk(by)
        takers = set().union(*(self.takers(to, reg) for to, reg in passes(walk, ("word", addr)) if to != addr))
        if not self.is_c(addr):
            # Among themselves the program's own functions are followed elsewhere.
            return not any(to is not None and self.is_c(to) and self.names[to] not in APART for to, _ in takers)
        if holds(walk, walk.gone(), ("word", addr)) or not all(is_run and not self.is_c(to) for to, is_run in takers):
            return False
        for to, _ in takers:
            self.more.setdefault(to, set()).add(addr)
        return True

    def takers(self, *call):
        """The functions that use what one is handed in a register, each with whether it only runs it."""
        if call not in self.taken:
            found, seen, todo = set(), set(), {call}
            while todo:
                seen |= todo
                into, todo = todo, set()
                for to, reg in into:
                    if to not in self.funcs:
                        found.add((None, False))
                        continue
                    walk, it = self.data.walk(to), ("handed", reg)
                    if (is_gone := holds(walk, walk.gone(), it)) or holds(walk, [target for _, target, _ in walk.calls], it):
                        found.add((to, not is_gone))
                    todo |= passes(walk, it) - seen
            self.taken[call] = found
        return self.taken[call]

    @functools.cached_property
    def devices(self):
        """The objects that hold devices, whose functions only the file calls run."""
        if DEVICES not in self.statics:
            return set()
        return {self.data.bounds(at) for at in (*self.tables, self.statics[DEVICES][0])} | {place for place, words in self.data.put.items() if words & self.tables}
