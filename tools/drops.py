"""Follows what dropping a trait object can run."""

import contextlib
import glob
import hashlib
import os
import re
import struct

import call_sites
import stack_rules

DATA_SECTIONS = (".rodata", ".data", ".data.rel.ro")
# Drop code, a size and an alignment, before the methods.
TABLE_BYTES = 12

# Files that handle the work of threads, with a digest of the code read.
# In each, only the thread that starts work can drop it unrun.
WORK_FILES = {
    "app/src/nav/files/work.rs": "9be5c62c",
    "app/src/nav/lane.rs": "04489ca3",
    "app/src/plat/camera.rs": "0bceb003",
    "app/src/plat/contract.rs": "ebf73fe8",
    "app/src/plat/thread.rs": "e6ac1a67",
    "app/src/starting.rs": "0f453760",
    "server/src/host/system.rs": "fbaa1594",
    "server/src/platform/threads.rs": "db1fb6a2",
    "server/src/titles/listing/console.rs": "7cd6dc9d",
}
# Here work is kept, so any change of the code counts.
KEEPS_WORK = {"app/src/starting.rs", "app/src/plat/thread.rs"}
# Set it if another thread can: then every thread is charged for all work.
ANY_THREAD_DROPS_WORK = False
WORK_RE = re.compile(
    r"\bdyn\b[^;,={})]*\bFnOnce\s*\(\)|\b(?:thread|starting)\s*::\s*(?:\*|(?:\{[^}]*\b)?(?:Job\b|self\s+as\b))|\b(?:thread|starting)\s+as\b"
)
TEST_MODULE_RE = re.compile(r"#\[cfg\((?:all\()?test\b[^\]]*\]\s*(?:pub(?:\(\w+\))? )?mod \w+ \{")
WORK_ADVICE = (
    "The drop of work that never ran is charged only to threads that make such work. "
    "Look in these files for a way that any other thread could drop, replace or clear it: a field, a static, a channel, a list. "
    "If there is none, enter each file with its digest in drops.WORK_FILES. "
    "If there is one, that thread's stack has to be charged too: leave the list and set drops.ANY_THREAD_DROPS_WORK, which charges every thread for all work"
)


def _around(code, start, end):
    """The whole function around `code[start:end]`, or else the statement."""
    for function in reversed([*re.finditer(r"\bfn \w", code[:start])]):
        depth = 0
        # A `;` within brackets is an array's.
        for mark in re.finditer(r"[{}]|;(?![^\[\]{};]*\])", code[function.start() :]):
            depth += {"{": 1, "}": -1}.get(mark.group(), 0)
            if depth == 0:
                break
        else:
            return code[function.start() :]
        if function.start() + mark.end() >= end:
            return code[function.start() : function.start() + mark.end()]
    begun = max(code.rfind(mark, 0, start) for mark in ";{}")
    return code[begun + 1 : end] + re.split(r"[;{}]", code[end:], maxsplit=1)[0]


def work_digest(name, text):
    """A digest of the code of the file `name` that names or keeps a thread's work, or None."""
    code = TEST_MODULE_RE.split(re.sub(r"//.*", "", text), maxsplit=1)[0]
    if name not in KEEPS_WORK:
        code = "".join(_around(code, *m.span()) for m in WORK_RE.finditer(code))
    return hashlib.sha256("".join(code.split()).encode()).hexdigest()[:8] if code else None


def check_work(root):
    """An error if a file names or keeps a thread's work and was not read as it stands."""
    if ANY_THREAD_DROPS_WORK:
        return []
    found = {}
    for path in [path for folder in ("app/src", "server/src") for path in glob.glob(f"{root}/{folder}/**/*.rs", recursive=True)]:
        name = os.path.relpath(path, root)
        if "/tests/" not in name and not name.endswith("/tests.rs"):
            with open(path, encoding="utf-8") as handle:
                found[name] = work_digest(name, handle.read())
    files = sorted(name for name in found.keys() | WORK_FILES.keys() if found.get(name) != WORK_FILES.get(name))
    listed = ", ".join(f"{name} ({found.get(name) or 'gone'})" for name in files)
    return [f"threads' work is in files that were not read as they are now: {listed}. {WORK_ADVICE}"] if files else []


def read_tables(elf, funcs):
    """The drop code, or 0, and the first method of each trait object's table.

    A table is an object of its own, so a mark or a pointer tells where it starts."""
    tables, starts, pointers = {}, elf.starts, elf.pointers
    spans = [(each.addr, each.addr + each.size) for name in DATA_SECTIONS if (each := elf.sections.get(name))]
    for at in sorted(starts.union(pointers.values())):
        is_data = any(start <= at <= end - TABLE_BYTES for start, end in spans)
        # The next object starts within these words.
        is_short = at in starts and not starts.isdisjoint((at + 4, at + 8))
        if not is_data or is_short or at + 4 in pointers or at + 8 in pointers:
            continue
        drop, size, alignment = struct.unpack("<3I", elf.read_bytes(at, TABLE_BYTES))
        method = None if at + TABLE_BYTES in starts else pointers.get(at + TABLE_BYTES)
        is_code = pointers.get(at) in funcs or drop == 0 and method in funcs
        if is_code and alignment.bit_count() == 1 and size % alignment == 0:
            tables[at] = drop, method
    return tables


class Unproved(Exception):
    """Raised with the function whose use of an I/O error's drops is not followed."""


def left_over(funcs, called, reg):
    """Whether `called` may read what `reg` holds at the call, and whether it may return with it."""
    places, seen, todo, is_back = {}, set(), [(called, called)], False
    while todo:
        start, addr = todo.pop()
        if (start, addr) in seen:
            continue
        seen.add((start, addr))
        if start not in places:
            code = funcs[start].code if start in funcs else []
            places[start] = {at: (op, args, code[i + 1][0] if i + 1 < len(code) else None) for i, (at, op, args) in enumerate(code)}
        if addr not in places[start]:
            return True, True
        op, args, following = places[start][addr]
        is_call = call_sites.CALL_RE.match(op)
        is_return = op.startswith("bx") and args == "lr" or op.startswith(("pop", "ldm")) and "pc}" in args
        target = call_sites.TARGET_RE.match(args) if op.startswith("b") and args not in call_sites.REGS else None
        if target:
            to = int(target.group(1), 16)
            todo.append((start, to) if to in places[start] and not is_call else (to, to))
        elif not is_return:
            changed = call_sites.changed(op, args)
            # Code that is not seen may read any register.
            if is_call or op == "svc" or call_sites.PC in changed or reg in call_sites.used(op, args):
                return True, True
            if reg in changed and not call_sites.CONDITION_RE.search(op):
                continue
        is_back |= is_return
        # After a call the register can still hold it.
        if not call_sites.ends(op, args):
            todo.append((start, following))
    return False, is_back


def _spread(funcs, names, maker, walk, loads, drops):
    """`loads`, and each value that can be one of them after a call left it alone."""
    loads = set(loads)
    calls = [(called, at, regs) for called, each in walk.passed.items() for at, regs in each if not stack_rules.is_cold(names.get(called, ""))]
    known = None
    while known != loads:
        known = set(loads)
        for called, at, regs in calls:
            for reg in [reg for reg in range(4) if walk.origins(regs[reg]) & known]:
                is_read, is_back = (False, True) if called in drops else left_over(funcs, called, reg)
                # After a jump out, `r0` goes to the maker's caller.
                back = walk.ids.get(("made", at, reg))
                if is_read or is_back and back is None and reg == 0:
                    raise Unproved(maker)
                if is_back and back is not None:
                    loads.add(back)
    return loads


def _passed(funcs, maker, reg):
    """What each caller of `maker` has in `reg`."""
    found = set()
    for addr, fn in funcs.items():
        is_caller = maker in fn.direct_calls | fn.tail_branches
        walk = call_sites.Walk(fn.code, fn.words) if is_caller else None
        if maker in fn.held() or is_caller and not walk.passed[maker]:
            raise Unproved(addr)
        if is_caller:
            found |= walk.sources(regs[reg] for _, regs in walk.passed[maker])
    return found


def _held(funcs, names, maker, drops):
    """The sources of each table that `maker` gives to an error or a drop."""
    fn = funcs[maker]
    walk = call_sites.Walk(fn.code, fn.words)
    # Each load of a drop's address is a value of its own.
    loads = {value for value, (what, *of) in walk.parts.items() if what == "word" and of[0] in drops}
    copies = _spread(funcs, names, maker, walk, loads, drops)
    states = [regs for calls in walk.passed.values() for _, regs in calls]
    # A block that no jump leads to runs after a panic, with r4 to r11 kept.
    kept = {("entry", start, reg) for start in walk.blocks if start != maker for reg in range(4, 12)}
    # What a return leaves in `r1` is not followed: an error is one word.
    seen, errors, lost = set(), set(), [*walk.lost, *walk.returned, *(regs[reg] for regs in states for reg in range(4, 12) if kept)]
    for (of, offset), put in walk.stored.items():
        held = copies & set().union(*map(walk.origins, put))
        if offset not in (call_sites.ERROR_INNER, call_sites.ERROR_DROP):
            lost += put
        seen |= held
        errors |= {of} if held else set()
    places = [(of, offset) for of in errors for offset in (call_sites.ERROR_TABLE, call_sites.ERROR_INNER, call_sites.ERROR_DROP)]
    is_seen = loads and loads <= seen and all(walk.stored[place] for place in places)
    is_called_unseen = (fn.direct_calls | fn.tail_branches) & drops - walk.passed.keys()
    if not is_seen or is_called_unseen or walk.uses_pc or copies & set().union(*map(walk.origins, lost)):
        raise Unproved(maker)
    found = {value for of in errors for value in walk.stored[of, call_sites.ERROR_TABLE]}
    found, done = walk.sources(found | {regs[1] for drop in drops for _, regs in walk.passed[drop]}), set()
    while given := found & kept:
        done |= given
        found = (found | walk.sources(regs[reg] for _, _, reg in given for regs in states)) - done
    return found


def payload_tables(funcs, names, tables, drops):
    """The tables of all that I/O errors hold."""
    makers = {addr for addr, fn in funcs.items() if drops & fn.held()}
    callers = {addr for addr, fn in funcs.items() if (fn.direct_calls | fn.tail_branches) & drops}
    # Whoever makes no error calls code merged with these drops.
    merged = callers - makers | drops & {drop for drop, _ in tables.values()}
    if not makers or merged:
        raise Unproved(min(merged, default=None))
    found = set()
    for maker in makers:
        held = _held(funcs, names, maker, drops)
        for given in [each for each in held if each[:2] == ("entry", maker) and each[2] <= 3]:
            held = held - {given} | _passed(funcs, maker, given[2])
        if any(what != "word" or addr not in tables for what, addr, *_ in held):
            raise Unproved(maker)
        found |= {addr for _, addr, _ in held}
    return found


def unproved(funcs, names, tables):
    """The function for which any object counts as an I/O error's payload, if there is one."""
    try:
        payload_tables(funcs, names, tables, call_sites.error_drops(funcs, names))
    except Unproved as error:
        return [names.get(error.args[0], call_sites.PAYLOAD_MAKER)]
    return []


class Drops:
    """The drop code that each thread can reach through a trait object.

    A thread's work is dropped unrun only where it cannot start, so by a
    thread that reaches the code that made it. `check_work` guards that.
    """

    def __init__(self, funcs, names, tables, roots, frames, calls, followed=frozenset()):
        self.names, self.frames, self.calls = names, frames, calls
        works = {addr: {drop} - {0} for addr, (drop, method) in tables.items() if method in roots}
        self.made = {addr: set().union(*(works.get(word, ()) for word in fn.held())) for addr, fn in funcs.items()}
        kinds = {addr: set().union(*(kinds for _, kinds, _ in call_sites.sites(fn, funcs))) for addr, fn in funcs.items()}
        error_drops = call_sites.error_drops(funcs, names)
        dropping = {call_sites.DROP, call_sites.UNKNOWN}
        if not error_drops:
            dropping.add(call_sites.ERROR)
        # What `followed` calls stands in `calls`.
        self.droppers = {addr for addr in funcs if kinds[addr] & dropping} - followed
        self.any = {drop for addr, (drop, _) in tables.items() if drop and (ANY_THREAD_DROPS_WORK or addr not in works)}
        self.known = {}
        with contextlib.suppress(Unproved):
            payloads = {tables[each][0] for each in payload_tables(funcs, names, tables, error_drops)} - {0}
            # Only the code that calls a payload's drop entry.
            self.known = dict.fromkeys(self.droppers & error_drops, payloads)
        # Any thread may drop work that none seems to make.
        seen = set().union(*(self.graph(root)[0] for root in roots))
        made = {word for addr in seen for word in funcs[addr].held()}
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
