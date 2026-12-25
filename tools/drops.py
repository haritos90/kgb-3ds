"""Follows what dropping a trait object can run."""

import struct

import call_sites
import stack_rules

DATA_SECTIONS = (".rodata", ".data", ".data.rel.ro")
MAX_ALIGNMENT = 64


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


class Drops:
    """The drop code that each thread can reach through a trait object.

    A thread's work is dropped unrun only where it cannot start, so by a
    thread that reaches the code that made it.
    """

    def __init__(self, funcs, names, tables, roots):
        self.names = names
        works = {addr: {drop} - {0} for addr, (drop, method) in tables.items() if method in roots}
        self.made = {addr: set().union(*(works.get(word, ()) for word in fn.words.values())) for addr, fn in funcs.items()}
        kinds = {addr: set().union(*(kinds for _, kinds, _ in call_sites.sites(fn))) for addr, fn in funcs.items()}
        dropping = {call_sites.DROP, call_sites.UNKNOWN}
        if not call_sites.error_drops(funcs, names):
            dropping.add(call_sites.ERROR)
        self.droppers = {addr for addr in funcs if kinds[addr] & dropping}
        self.any = {drop for addr, (drop, _) in tables.items() if drop and addr not in works}
        self.known = self._payloads(funcs, tables)

    def _payloads(self, funcs, tables):
        """The drop code of an I/O error's payload, by the function that calls it."""
        makers = {addr for addr in funcs if self.names.get(addr) == call_sites.PAYLOAD_MAKER}
        users = [fn for fn in funcs.values() if (fn.direct_calls | fn.tail_branches) & makers]
        held = [tables.keys() & set(fn.words.values()) for fn in users]
        # One whose table comes from elsewhere could bring any.
        if not held or not all(held):
            return {}
        payloads = {tables[addr][0] for each in held for addr in each} - {0}
        return {addr: payloads for addr in self.droppers & call_sites.error_drops(funcs, self.names)}

    def graph(self, root, frames, calls):
        """The frames and calls within reach of `root`, drops included."""
        works = set()
        while True:
            reached, edges, todo = {}, {}, [root]
            while todo:
                addr = todo.pop()
                if addr in reached or addr not in frames:
                    continue
                reached[addr], edges[addr] = frames[addr], calls.get(addr, set())
                if addr in self.droppers:
                    edges[addr] = edges[addr] | self.known.get(addr, self.any | works)
                todo += [each for each in edges[addr] if not stack_rules.is_cold(self.names.get(each, ""))]
            made = works.union(*(self.made[addr] for addr in reached))
            if made == works:
                return reached, edges
            works = made
