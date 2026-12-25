"""Follows what dropping a trait object can run."""

import glob
import os
import re
import struct

import call_sites
import stack_rules

DATA_SECTIONS = (".rodata", ".data", ".data.rel.ro")
MAX_ALIGNMENT = 4096

# Lines that name a thread's work, each read: only its starter drops it unrun.
WORK_NAMES = {
    "app/src/nav/files/work.rs": 2,
    "app/src/plat/camera.rs": 1,
    "app/src/plat/contract.rs": 2,
    "app/src/plat/thread.rs": 1,
    "app/src/starting.rs": 1,
    "server/src/host/system.rs": 1,
    "server/src/platform/threads.rs": 1,
    "server/src/titles/listing/console.rs": 1,
}
WORK_RE = re.compile(r"\bdyn (?:\w+::)*FnOnce\(\)|\b(?:thread|starting)::(?:\{[^}]*\b)?Job\b")
TEST_MODULE_RE = re.compile(r"#\[cfg\((?:all\()?test\b[^\]]*\]\s*(?:pub(?:\(\w+\))? )?mod \w+ \{")


def check_work(root):
    """An error for each file that names a thread's work on more or fewer lines than were read."""
    found = {}
    for path in [path for folder in ("app/src", "server/src") for path in glob.glob(f"{root}/{folder}/**/*.rs", recursive=True)]:
        name = os.path.relpath(path, root)
        if "/tests/" in name or name.endswith("/tests.rs"):
            continue
        with open(path, encoding="utf-8") as handle:
            code = TEST_MODULE_RE.split(handle.read(), maxsplit=1)[0]
        count = sum(WORK_RE.search(line.split("//", 1)[0]) is not None for line in code.splitlines())
        if count != WORK_NAMES.get(name, 0):
            found[name] = count
    gone = {name: 0 for name in WORK_NAMES if not os.path.exists(os.path.join(root, name))}
    return [
        f"{name} names a thread's work on {count} lines, not {WORK_NAMES.get(name, 0)}: see that only its starter can drop it unrun, then count it in drops.WORK_NAMES"
        for name, count in sorted((found | gone).items())
    ]


def starts_table(words, i, funcs, lowest):
    """Whether drop code, a size and an alignment stand at word `i`."""
    drop, size, alignment = words[i : i + 3]
    is_power = 0 < alignment <= MAX_ALIGNMENT and alignment & (alignment - 1) == 0
    return (drop == 0 or drop in funcs) and is_power and size % alignment == 0 and size < lowest


def read_tables(elf, funcs):
    """The drop code, or 0, and the first method of each trait object's table."""
    tables = {}
    # A greater number is an address, not an object's size.
    lowest = min(funcs, default=0)
    for name in DATA_SECTIONS:
        raw = elf.section_bytes(name) or b""
        words = struct.unpack(f"<{len(raw) // 4}I", raw[: len(raw) // 4 * 4])
        for i in range(len(words) - 3):
            drop, size, _, method = words[i : i + 4]
            # The last method of a table can stand before the next one.
            is_method = drop and size == 0 and starts_table(words, i + 1, funcs, lowest)
            if (drop or method in funcs) and starts_table(words, i, funcs, lowest) and not is_method:
                tables[elf.sections[name].addr + 4 * i] = drop, method
    return tables


def _passed(funcs, maker, reg):
    """What each caller of `maker` has in `reg`, or None if one is not seen."""
    found = set()
    for fn in funcs.values():
        if maker in fn.words.values():
            return None
        if maker in fn.direct_calls | fn.tail_branches:
            walk = call_sites.Walk(fn.code, fn.words)
            if not walk.passed[maker]:
                return None
            found |= walk.sources(regs[reg] for regs in walk.passed[maker])
    return found


def payload_tables(funcs, tables, drops):
    """The tables of all that I/O errors hold, or None where one is not known."""
    makers = {addr for addr, fn in funcs.items() if drops & set(fn.words.values())}
    callers = {addr for addr, fn in funcs.items() if (fn.direct_calls | fn.tail_branches) & drops}
    # Whoever makes no error calls code merged with these drops.
    if not makers or callers - makers or drops & {drop for drop, _ in tables.values()}:
        return None
    found = set()
    for maker in makers:
        walk = call_sites.Walk(funcs[maker].code, funcs[maker].words)
        errors = {of for (of, _), put in walk.stored.items() if {("word", drop) for drop in drops} & walk.sources(put)}
        if not errors or not all(walk.stored[of, call_sites.ERROR_TABLE] for of in errors):
            return None
        found |= walk.sources(value for of in errors for value in walk.stored[of, call_sites.ERROR_TABLE])
        for given in [each for each in found if each[:2] == ("entry", maker)]:
            passed = _passed(funcs, maker, given[2])
            if given[2] > 3 or passed is None:
                return None
            found = found - {given} | passed
    if any(what != "word" or addr not in tables for what, addr, *_ in found):
        return None
    return {addr for _, addr in found}


class Drops:
    """The drop code that each thread can reach through a trait object.

    A thread's work is dropped unrun only where it cannot start, so by a
    thread that reaches the code that made it. `check_work` guards that.
    """

    def __init__(self, funcs, names, tables, roots, frames, calls):
        self.names, self.frames, self.calls = names, frames, calls
        works = {addr: {drop} - {0} for addr, (drop, method) in tables.items() if method in roots}
        self.made = {addr: set().union(*(works.get(word, ()) for word in fn.words.values())) for addr, fn in funcs.items()}
        kinds = {addr: set().union(*(kinds for _, kinds, _ in call_sites.sites(fn, funcs))) for addr, fn in funcs.items()}
        error_drops = call_sites.error_drops(funcs, names)
        dropping = {call_sites.DROP, call_sites.UNKNOWN}
        if not error_drops:
            dropping.add(call_sites.ERROR)
        self.droppers = {addr for addr in funcs if kinds[addr] & dropping}
        self.any = {drop for addr, (drop, _) in tables.items() if drop and addr not in works}
        payloads = payload_tables(funcs, tables, error_drops)
        # Only the code that a payload's drop entry is called from.
        inner = self.droppers & error_drops if payloads is not None else ()
        self.known = {addr: {tables[each][0] for each in payloads} - {0} for addr in inner}
        # Any thread may drop work that none is seen to make.
        seen = set().union(*(self.graph(root)[0] for root in roots))
        made = {word for addr in seen for word in funcs[addr].words.values()}
        self.any = self.any.union(*(drop for addr, drop in works.items() if addr not in made))

    def graph(self, root):
        """The frames and calls within reach of `root`, drops included."""
        works = set()
        while True:
            reached, edges, todo = {}, {}, [root]
            while todo:
                addr = todo.pop()
                if addr in reached or addr not in self.frames:
                    continue
                reached[addr], edges[addr] = self.frames[addr], self.calls.get(addr, set())
                if addr in self.droppers:
                    edges[addr] = edges[addr] | self.known.get(addr, self.any | works)
                todo += [each for each in edges[addr] if not stack_rules.is_cold(self.names.get(each, ""))]
            made = works.union(*(self.made[addr] for addr in reached))
            if made == works:
                return reached, edges
            works = made
