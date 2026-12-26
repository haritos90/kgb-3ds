"""Tells what a program's data holds."""

import bisect

import drops

# The code, and what only names a place in each thread's own data.
NO_DATA = (".text", ".tbss")


class Objects:
    """The objects of the data, each from one of the compiler's marks to the next."""

    def __init__(self, elf, funcs):
        self.pointers, self.funcs, self.found = elf.pointers, funcs, {}
        self.places = sorted(elf.pointers)
        self.spans = [(each.addr, each.addr + each.size) for name, each in elf.sections.items() if each.addr and name not in NO_DATA]
        self.edges = sorted(elf.starts.union(*self.spans))

    def bounds(self, addr):
        """Where the object around `addr` starts and ends, or None if there is no data."""
        if not any(start <= addr < end for start, end in self.spans):
            return None
        i = bisect.bisect(self.edges, addr)
        return self.edges[i - 1], self.edges[i]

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
                addrs = {self.pointers[at] for at in self.places[start:end]}
                found |= addrs & self.funcs.keys()
                todo += map(self.bounds, addrs - self.funcs.keys())
            self.found[first] = found
        return self.found[first]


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
