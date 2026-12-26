"""How deep the readers of a 7z archive can stand on one another."""

import re

READ_RE = re.compile(r" as (?:\w+::io::(?:read::)?Read|sevenz_rust2::reader::Pull)>::\w+(?:::<.+>)?$")
SUM_CHECKS = ("sevenz_rust2::reader::Crc32VerifyingReader<", "sevenz_rust2::reader::Crc32VerifyingPassthroughReader<")
# Readers kept behind a pointer, the outermost first; each reads from one of a later group.
# A file's sum is checked above its size, the block's below.
WRAPPERS = (
    ("alloc::boxed::Box<dyn sevenz_rust2::reader::Pull>",),
    SUM_CHECKS,
    ("sevenz_rust2::reader::DeclaredSizeReader<",),
    SUM_CHECKS,
)
CODERS = ("sevenz_rust2::decoder::Decoder<", "sevenz_rust2::reader::Bcj2VerifyingReader<")
SOURCES = ("sevenz_rust2::reader::BoundedReader<", "sevenz_rust2::reader::SharedBoundedReader<")
READERS = (*WRAPPERS, CODERS, SOURCES)
# Code that names one of these may read through such a pointer.
CALLERS = ("server::archive::", "sevenz_rust2::", "lzma_rust2::")
# Calls itself once for each coder in a row.
BUILDER_RE = re.compile(r"<sevenz_rust2::reader::ArchiveReader<.+>>::get_in_stream2?$")
# The copies of a function stand this far apart, past any address.
STEP = 1 << 32


def is_of(name, group):
    return name.startswith(tuple(f"<{each}" for each in group))


def is_reader(name):
    """Whether `name` is a method of a reader kept behind a pointer."""
    return READ_RE.search(name) is not None and any(is_of(name, group) for group in READERS)


def is_caller(name):
    return any(each in name for each in CALLERS)


def unlisted(names, tables):
    """An error for each reader of an archive that has a table and stands in no group."""
    methods = {names.get(method, "") for _, method in tables.values()}
    missed = [name for name in sorted(methods) if READ_RE.search(name) and "_rust2::" in name and not is_reader(name)]
    return [f"a reader of an archive that read_chains.py does not place: {name}" for name in missed]


def unfold(root, frames, calls, direct, names, coders):
    """The graph within reach of `root`, with a copy of a function for each reader that it can work for.

    So `coders` decoders in a row count one by one, and none twice. That is more than can be: the one
    being made comes on top of them, and each counts as the kind that needs most."""
    groups = (*WRAPPERS, *(CODERS,) * coders, SOURCES)
    places = {addr: [i for i, group in enumerate(groups) if is_of(names[addr], group)] for addr in frames if is_reader(names[addr])}
    above = callers_of(places, frames, calls)
    found, edges, called, todo = {}, {}, {}, [(root, -1)]
    while todo:
        addr, place = todo.pop()
        node = addr + STEP * (place + 1)
        if node in found:
            continue
        found[node] = frames[addr] * (coders if BUILDER_RE.match(names[addr]) else 1)
        called[node], edges[node] = names[addr], set()
        for to in calls.get(addr, set()) & frames.keys():
            if to in places and to not in direct.get(addr, ()):
                nexts = [i for i in places[to] if i > place][:1]
            else:
                nexts = [place if to in above else -1]
            edges[node].update(to + STEP * (i + 1) for i in nexts)
            todo += [(to, i) for i in nexts]
    return found, edges, called


def callers_of(readers, frames, calls):
    """Every function that can come to one of `readers`."""
    callers, found, todo = {}, set(), list(readers)
    for addr in frames:
        for to in calls.get(addr, ()):
            callers.setdefault(to, []).append(addr)
    while todo:
        addr = todo.pop()
        if addr not in found:
            found.add(addr)
            todo += callers.get(addr, ())
    return found
