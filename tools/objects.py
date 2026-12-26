"""Tells what a program's data holds."""

import bisect
import functools
import re
from collections import defaultdict
from itertools import permutations, starmap

import call_sites
import drops

# The code, and what only names a place in each thread's own data.
NO_DATA = (".text", ".tbss")
# Only here can the program change its data.
CHANGING = (".data", ".bss")
# These copy what their second argument points to into what the first does.
COPIES_RE = re.compile(r"^(__aeabi_)?mem(cpy|move)[48]?$")


class Objects:
    """The objects of the data, each from one of the compiler's marks to the next."""

    def __init__(self, elf, funcs):
        self.pointers, self.funcs, self.found, self.known = elf.pointers, funcs, {}, {}
        self.places = sorted(elf.pointers)
        spans = {name: (each.addr, each.addr + each.size) for name, each in elf.sections.items() if each.addr and name not in NO_DATA}
        self.spans, self.changing = [*spans.values()], [span for name, span in spans.items() if name in CHANGING]
        self.edges = sorted(elf.starts.union(*self.spans))

    def bounds(self, addr):
        """Where the object around `addr` starts and ends, or None if there is no data."""
        if not any(start <= addr < end for start, end in self.spans):
            return None
        i = bisect.bisect(self.edges, addr)
        return self.edges[i - 1], self.edges[i]

    def changing_at(self, addr):
        """The object around `addr` if the program can change it."""
        return self.bounds(addr) if any(start <= addr < end for start, end in self.changing) else None

    @functools.cached_property
    def walks(self):
        """Every function that holds a changing object."""
        return {addr: call_sites.Walk(fn.code, fn.words) for addr, fn in self.funcs.items() if any(map(self.changing_at, fn.held()))}

    @property
    def put(self):
        """The addresses that the program's code puts into each object."""
        return self.stores[0]

    @property
    def lost(self):
        """Who puts something that is not followed into an object, or into one place of it."""
        return self.stores[1]

    @functools.cached_property
    def stores(self):
        put, lost, keepers = defaultdict(set), defaultdict(set), defaultdict(set)
        for addr, walk in [*self.walks.items()]:
            held = self.funcs[addr].held()
            stores = [(base, offset, values) for (base, offset), values in walk.stored.items()] + [(base, None, values) for base, values in walk.scattered.items()]
            for base, offset, values in stores:
                for at, is_loaded in {(of + step, is_loaded) for what, of, step, is_loaded in walk.roots([base]) if what == "word" and of in held}:
                    # What a static points to counts as a part of it.
                    if not (place := self.changing_at(at + (0 if is_loaded else offset or 0))):
                        continue
                    roots = walk.roots(values)
                    put[place] |= told(roots, held)
                    if not all(what in ("word", "handed") or walk.is_nothing(what, of) for what, of, *_ in roots):
                        lost[place if is_loaded or offset is None else at + offset].add(addr)
                    if any(what == "handed" for what, *_ in roots):
                        keepers[addr].add(place)
            for to, calls in walk.passed.items():
                for _, regs in calls:
                    given = [told(walk.roots([regs[reg]]), held) for reg in range(4)]
                    for into, what in permutations(range(4), 2):
                        if (places := set(filter(None, map(self.changing_at, given[into])))) and given[what] and self.puts(to, into, what):
                            for place in places:
                                put[place] |= given[what]
        self.hand(keepers, put, lost)
        return put, lost

    def puts(self, *call):
        """Whether a function, or one it calls, can put an argument into the object that another points to."""
        if call not in self.known:
            seen, todo = set(), {call}
            while todo and not any(starmap(self.stores_in, todo)):
                seen |= todo
                todo = set().union(*starmap(self.hands_on, todo)) - seen
            self.known[call] = bool(todo)
        return self.known[call]

    def stores_in(self, addr, into, what):
        """Whether the function at `addr` itself puts its argument `what` into what `into` points to."""
        if (fn := self.funcs.get(addr)) is None:
            return True
        if COPIES_RE.match(fn.raw_name):
            return (into, what) == (0, 1)
        walk = self.walk(addr)
        stores = [(base, values) for (base, _), values in walk.stored.items()] + [*walk.scattered.items()]
        return any(into in handed(walk, [base]) and what in handed(walk, values) for base, values in stores)

    def hands_on(self, addr, into, what):
        """The calls that hand on both arguments."""
        walk = self.walk(addr)
        for to, calls in walk.passed.items():
            for _, regs in calls:
                given = [handed(walk, [regs[reg]]) for reg in range(4)]
                yield from ((to, a, b) for a, b in permutations(range(4), 2) if into in given[a] and what in given[b])

    def walk(self, addr):
        if addr not in self.walks:
            self.walks[addr] = call_sites.Walk(self.funcs[addr].code, self.funcs[addr].words)
        return self.walks[addr]

    def hand(self, keepers, put, lost):
        """Adds what `keepers`, which put into objects what they are handed, are handed by their callers."""
        todo, kept = [*keepers], defaultdict(set)
        for addr in keepers:
            walk = self.walks[addr]
            kept[addr] |= set().union(*(handed(walk, values) for values in [*walk.stored.values(), *walk.scattered.values()]))
        while todo:
            keeper = todo.pop()
            if keeper in self.pointers.values():
                for place in keepers[keeper]:
                    lost[place].add(keeper)
            for addr in [addr for addr, fn in self.funcs.items() if keeper in fn.direct_calls | fn.tail_branches]:
                walk = self.walk(addr)
                for _, regs in walk.passed[keeper]:
                    given = [walk.roots([regs[reg]]) for reg in kept[keeper]]
                    is_told = self.is_told(walk, given)
                    for place in keepers[keeper]:
                        put[place] |= told(set().union(*given), self.funcs[addr].held())
                        if not is_told:
                            lost[place].add(addr)
                    # What it is handed itself comes from its own callers.
                    passed = {of for roots in given for what, of, *_ in roots if what == "handed"}
                    if passed and not (keepers[addr] >= keepers[keeper] and kept[addr] >= passed):
                        keepers[addr] |= keepers[keeper]
                        kept[addr] |= passed
                        todo.append(addr)

    def is_told(self, walk, given):
        """Whether a function, or nothing, is seen among what a keeper is handed, or is yet to be handed on."""
        known, later = {"function", "nothing"}, {"handed", "word"}
        kinds = [{"function" if what == "word" and of in self.funcs else "nothing" if walk.is_nothing(what, of) else what for what, of, *_ in roots} for roots in given]
        is_seen, is_later = any(each & known for each in kinds), "handed" in set().union(*kinds) and set().union(*kinds) <= known | later
        return (is_seen or is_later) and not any(each & known and each - known - later for each in kinds)

    def functions(self, addr):
        """Every function that the object around `addr` leads to, through other objects too."""
        first = self.bounds(addr)
        if first not in self.found:
            found, seen, todo = set(), {None}, [first]
            while todo:
                if (bounds := todo.pop()) in seen:
                    continue
                seen.add(bounds)
                start, end = (bisect.bisect_left(self.places, at) for at in bounds)
                addrs = {self.pointers[at] for at in self.places[start:end]} | self.put.get(bounds, set())
                found |= addrs & self.funcs.keys()
                todo += map(self.bounds, addrs - self.funcs.keys())
            self.found[first] = found
        return self.found[first]


def told(roots, held):
    """The addresses among `roots`, or where what was read from them stands."""
    return {of + step for what, of, step, _ in roots if what == "word" and of in held}


def handed(walk, values):
    """The function's own arguments among `values`, or what was read from them."""
    return {of for what, of, *_ in walk.roots(values) if what == "handed"}


def strays(elf, funcs):
    """The addresses in the code where no function starts, each with the first place that holds it, but for a function's own."""
    code, starts = elf.sections.get(".text"), sorted(funcs)
    if not code or not starts:
        return {}
    inside = {at: to for at, to in sorted(elf.pointers.items(), reverse=True) if code.addr <= to < code.addr + code.size and to not in funcs}
    return {to: at for at, to in inside.items() if bisect.bisect(starts, at) != bisect.bisect(starts, to) or at >= code.addr + code.size}


def untold(elf):
    """What the file does not tell of its addresses and its data."""
    data = [name for name in drops.DATA_SECTIONS if name in elf.sections]

    def silent(places, names):
        spans = {name: range(each.addr, each.addr + each.size) for name in names if (each := elf.sections.get(name)) and each.size}
        return ", ".join(name for name, span in spans.items() if not any(at in span for at in places))

    errors = []
    if names := silent(elf.pointers, [".text", *data]):
        errors.append(f"the linker lists no address in {names}: link with --emit-relocs")
    if names := silent(elf.starts, data):
        errors.append(f"no $d symbol marks an object in {names}: do not strip the file")
    return errors
